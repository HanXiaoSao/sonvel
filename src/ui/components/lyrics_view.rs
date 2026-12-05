//! 歌词视图（逐行 / 逐字），当前行恒定居中。
//!
//! 两个关键约束：
//! 1. **固定行高**：每行 `40px`、单行截断，不允许换行撑高——这样滚动偏移可以
//!    直接用 `index * LINE_HEIGHT + LINE_HEIGHT / 2 - viewport / 2` 算出来，
//!    瞬移到位，不会有"估高度→再修正"造成的抖动。
//! 2. **高频隔离**：播放进度每秒到达多次，只有当前行 / 当前词变化时才 `notify`。
//!
//! 模式切换的重绘也隔离在这一层：视图自己订阅 `Config`，只比较 `lyrics_mode`，
//! 不需要 Root 参与（Root 全局订阅 `UiState` 会让整棵虚拟列表跟着重绘）。
//!
//! 颜色只取 `ThemeTokens`：已唱 `accent`、未唱 `muted_foreground`。

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{
    App, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, ScrollHandle,
    StatefulInteractiveElement, Styled, Window, div, point, px,
};

use crate::base::config::{Config, LyricsMode};
use crate::domain::lyrics::Lyrics;
use crate::ui::components::common::{IconButtonSpec, icon_button};
use crate::ui::context::ThemeTokens;
use crate::ui::icons;

/// 固定行高：整个居中算法都建立在它之上，必须是常量。
const LINE_HEIGHT: f32 = 40.0;

/// 点击歌词行时的时间跳转回调。
type SeekCallback = Arc<dyn Fn(Duration, &mut App) + 'static>;
/// 用户手动滚动后暂停自动居中多久。
const MANUAL_SCROLL_PAUSE: Duration = Duration::from_secs(2);

pub(crate) struct LyricsView {
    lyrics: Option<Lyrics>,
    /// 切歌后到解析完成之间为 `true`，避免出现"没有歌词"的误导性空态。
    is_loading: bool,
    mode: LyricsMode,
    active_line: Option<usize>,
    active_word: Option<usize>,
    scroll: ScrollHandle,
    tokens: ThemeTokens,
    /// 手动滚动后的静默截止时间；期间只更新高亮，不抢滚动条。
    manual_scroll_until: Option<Instant>,
    on_toggle_mode: Arc<dyn Fn(&mut App) + 'static>,
    /// 点击某一行时跳转到该行起点。
    on_seek: SeekCallback,
}

impl LyricsView {
    pub(crate) fn new(
        tokens: ThemeTokens,
        on_seek: impl Fn(Duration, &mut App) + 'static,
        on_toggle_mode: impl Fn(&mut App) + 'static,
    ) -> Self {
        Self {
            lyrics: None,
            is_loading: false,
            mode: tokens.lyrics_mode,
            active_line: None,
            active_word: None,
            scroll: ScrollHandle::new(),
            tokens,
            manual_scroll_until: None,
            on_toggle_mode: Arc::new(on_toggle_mode),
            on_seek: Arc::new(on_seek),
        }
    }

    /// 只订阅 `Config`，且只在 `lyrics_mode` 真的变化时重绘自己。
    pub(crate) fn watch_config(&mut self, config: Entity<Config>, cx: &mut Context<Self>) {
        cx.observe(&config, |view, config, cx| {
            let mode = config.read(cx).lyrics_mode;
            if view.mode != mode {
                view.mode = mode;
                cx.notify();
            }
        })
        .detach();
    }

    pub(crate) fn update_tokens(&mut self, tokens: ThemeTokens, cx: &mut Context<Self>) {
        let changed = self.tokens.accent != tokens.accent
            || self.tokens.lyric_active != tokens.lyric_active
            || self.tokens.lyric_inactive != tokens.lyric_inactive
            || self.tokens.muted_foreground != tokens.muted_foreground
            || self.tokens.foreground != tokens.foreground
            || self.tokens.font_scale != tokens.font_scale;
        if changed {
            self.tokens = tokens;
            cx.notify();
        }
    }

    /// 切歌瞬间调用：显示「歌词加载中…」，而不是直接清空成"暂无歌词"。
    pub(crate) fn begin_loading(&mut self, cx: &mut Context<Self>) {
        self.lyrics = None;
        self.is_loading = true;
        self.active_line = None;
        self.active_word = None;
        self.manual_scroll_until = None;
        self.scroll.set_offset(point(px(0.0), px(0.0)));
        cx.notify();
    }

    pub(crate) fn set_lyrics(&mut self, lyrics: Option<Lyrics>, cx: &mut Context<Self>) {
        self.is_loading = false;
        self.lyrics = lyrics;
        self.active_line = None;
        self.active_word = None;
        self.manual_scroll_until = None;
        self.scroll.set_offset(point(px(0.0), px(0.0)));
        cx.notify();
    }

    /// 播放进度更新：只在索引变化时重绘，并让当前行保持居中。
    pub(crate) fn set_position(&mut self, position: Duration, cx: &mut Context<Self>) {
        let Some(lyrics) = &self.lyrics else {
            return;
        };
        let line = lyrics.index_at(position);
        let word = line.and_then(|index| lyrics.word_index_at(index, position));

        if line == self.active_line && word == self.active_word {
            return;
        }
        let line_changed = line != self.active_line;
        self.active_line = line;
        self.active_word = word;

        if line_changed {
            self.center_on_active_line(cx);
        }
        cx.notify();
    }

    /// 精确居中：固定行高让偏移量可以直接算出来，不需要二次修正。
    fn center_on_active_line(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.active_line else {
            return;
        };
        // 用户刚手动滚过：只恢复高亮，不抢滚动条。
        if self
            .manual_scroll_until
            .is_some_and(|until| Instant::now() < until)
        {
            return;
        }

        let viewport = self.scroll.bounds().size.height.as_f32();
        if viewport <= 0.0 {
            // 首帧还没有布局尺寸，等下一次行变化再居中。
            return;
        }

        let line_count = self.lyrics.as_ref().map_or(0, |lyrics| lyrics.lines.len());
        let content = line_count as f32 * LINE_HEIGHT;
        let max_scroll = (content - viewport).max(0.0);

        // 让当前行中心对齐视口中心。
        let target = index as f32 * LINE_HEIGHT + LINE_HEIGHT / 2.0 - viewport / 2.0;
        let offset = -target.clamp(0.0, max_scroll);
        self.scroll.set_offset(point(px(0.0), px(offset)));
        let _ = cx;
    }
}

impl Render for LyricsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.tokens;
        let mode = self.mode;
        let text_size = px(15.0 * tokens.font_scale);

        let (icon, label) = match mode {
            LyricsMode::Line => (icons::LYRICS_WORD, "切换到逐字"),
            LyricsMode::Word => (icons::LYRICS_LINE, "切换到逐行"),
        };
        let on_toggle = Arc::clone(&self.on_toggle_mode);

        let empty_text = if self.is_loading {
            "歌词加载中…"
        } else {
            "暂无歌词"
        };
        let body = match &self.lyrics {
            None => div()
                .flex_1()
                .min_h(px(0.0))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_size(px(13.0 * tokens.font_scale))
                        .text_color(tokens.muted_foreground)
                        .child(empty_text),
                )
                .into_any_element(),
            Some(lyrics) => {
                let active_line = self.active_line;
                let active_word = self.active_word;
                let mut rows: Vec<gpui_kit::AnyElement> = Vec::with_capacity(lyrics.lines.len());
                for (index, line) in lyrics.lines.iter().enumerate() {
                    let is_active = active_line == Some(index);

                    let content = match mode {
                        LyricsMode::Line => div()
                            .text_size(text_size)
                            .truncate()
                            .text_color(if is_active {
                                tokens.lyric_active
                            } else {
                                tokens.lyric_inactive
                            })
                            .child(line.text())
                            .into_any_element(),
                        LyricsMode::Word => {
                            let words = line.words.iter().enumerate().map(|(word_index, word)| {
                                let colour = if !is_active {
                                    tokens.lyric_inactive
                                } else if active_word == Some(word_index) {
                                    tokens.lyric_active
                                } else if active_word.is_some_and(|active| word_index < active) {
                                    tokens.lyric_active.opacity(0.85)
                                } else {
                                    tokens.lyric_inactive
                                };
                                div()
                                    .flex_none()
                                    .text_size(text_size)
                                    .text_color(colour)
                                    .child(word.text.clone())
                                    .into_any_element()
                            });
                            div()
                                .flex()
                                .flex_nowrap()
                                .truncate()
                                .children(words)
                                .into_any_element()
                        }
                    };

                    // 点击整行跳转到该行起点；同时让自动居中让位 2 秒，
                    // 否则用户刚点完就被拉回原位置。
                    let seek_at = line.start;
                    let on_seek = Arc::clone(&self.on_seek);
                    let on_click = cx.listener(move |view, _: &gpui_kit::ClickEvent, _, app| {
                        view.manual_scroll_until = Some(Instant::now() + MANUAL_SCROLL_PAUSE);
                        on_seek(seek_at, app);
                    });

                    // 固定高度 + 单行截断：这是居中算法成立的前提。
                    rows.push(
                        div()
                            .id(gpui_kit::SharedString::from(format!("lyric-line-{index}")))
                            .flex_none()
                            .h(px(LINE_HEIGHT))
                            .w_full()
                            .flex()
                            .items_center()
                            .overflow_hidden()
                            .cursor_pointer()
                            .on_click(on_click)
                            .child(content)
                            .into_any_element(),
                    );
                }

                let manual_stop = cx.listener(|view, _: &gpui_kit::ScrollEvent, _, _| {
                    view.manual_scroll_until = Some(Instant::now() + MANUAL_SCROLL_PAUSE);
                });

                div()
                    .id("lyrics-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .on_scroll(manual_stop)
                    .flex()
                    .flex_col()
                    .children(rows)
                    .into_any_element()
            }
        };

        div()
            .w_full()
            .h_full()
            .flex()
            .flex_col()
            // 头部：包一层并 occlude，确保点按钮不会穿透到下边的歌词行。
            .child(
                div()
                    .h(px(36.0))
                    .w_full()
                    .flex_none()
                    .occlude()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(12.0 * tokens.font_scale))
                            .text_color(tokens.muted_foreground)
                            .child(format!("歌词 · {}", mode.label())),
                    )
                    .child(icon_button(
                        &tokens,
                        IconButtonSpec::new_data("lyrics-mode-toggle", icon, label)
                            .hit_size(28.0)
                            .icon_size(16.0),
                        move |_, app| on_toggle(app),
                    )),
            )
            .child(body)
    }
}
