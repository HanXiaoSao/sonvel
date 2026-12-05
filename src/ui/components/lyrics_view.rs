//! 歌词视图（逐行 / 逐字 × 原文 / 双语 / 翻译），当前行恒定居中。
//!
//! 三条关键约束：
//! 1. **行高固定**（原文/翻译 40px，双语 56px），单行截断，不允许换行撑高。
//!    居中偏移用**预计算的行首位置** `line_tops` 直接查表，不在渲染里做累加。
//! 2. **高频隔离**：播放进度每秒多次到达，只有当前行 / 当前词变化时才 `notify`。
//! 3. **配置订阅隔离**：自己订阅 `Config`，只关心 `lyrics_mode` 与 `lyrics_display_mode`，
//!    重绘范围限制在本组件，Root 不做全局订阅。
//!
//! 颜色只取 `ThemeTokens`：已唱 `lyric_active`、未唱 `lyric_inactive`。

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{
    App, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, ScrollHandle,
    StatefulInteractiveElement, Styled, Window, div, point, px,
};

use crate::base::config::{Config, LyricsDisplayMode, LyricsMode};
use crate::domain::lyrics::Lyrics;
use crate::ui::components::common::{IconButtonSpec, icon_button};
use crate::ui::context::ThemeTokens;
use crate::ui::icons;

/// 单行模式的行高。
const LINE_HEIGHT_SINGLE: f32 = 40.0;
/// 双语模式的行高（主行 + 副行）。
const LINE_HEIGHT_BILINGUAL: f32 = 56.0;
/// 用户手动滚动后暂停自动居中多久。
const MANUAL_SCROLL_PAUSE: Duration = Duration::from_secs(2);

type SeekCallback = Arc<dyn Fn(Duration, &mut App) + 'static>;
type ToggleCallback = Arc<dyn Fn(&mut App) + 'static>;

pub(crate) struct LyricsView {
    lyrics: Option<Lyrics>,
    /// 切歌后到解析完成之间为 `true`，避免出现"没有歌词"的误导性空态。
    is_loading: bool,
    mode: LyricsMode,
    display_mode: LyricsDisplayMode,
    /// 当前模式下的固定行高。
    line_height: f32,
    /// 每行首部的 y 偏移（前缀和，预计算，渲染时直接查表）。
    line_tops: Vec<f32>,
    active_line: Option<usize>,
    active_word: Option<usize>,
    scroll: ScrollHandle,
    tokens: ThemeTokens,
    manual_scroll_until: Option<Instant>,
    on_toggle_mode: ToggleCallback,
    on_toggle_display: ToggleCallback,
    on_seek: SeekCallback,
}

impl LyricsView {
    pub(crate) fn new(
        tokens: ThemeTokens,
        on_seek: impl Fn(Duration, &mut App) + 'static,
        on_toggle_mode: impl Fn(&mut App) + 'static,
        on_toggle_display: impl Fn(&mut App) + 'static,
    ) -> Self {
        Self {
            lyrics: None,
            is_loading: false,
            mode: tokens.lyrics_mode,
            display_mode: tokens.lyrics_display_mode,
            line_height: LINE_HEIGHT_SINGLE,
            line_tops: Vec::new(),
            active_line: None,
            active_word: None,
            scroll: ScrollHandle::new(),
            tokens,
            manual_scroll_until: None,
            on_toggle_mode: Arc::new(on_toggle_mode),
            on_toggle_display: Arc::new(on_toggle_display),
            on_seek: Arc::new(on_seek),
        }
    }

    /// 只订阅 `Config`，且只在确实相关的字段变化时重绘自己。
    pub(crate) fn watch_config(&mut self, config: Entity<Config>, cx: &mut Context<Self>) {
        cx.observe(&config, |view, config, cx| {
            let config = config.read(cx);
            let mode = config.lyrics_mode;
            let display = config.lyrics_display_mode;
            if view.mode != mode || view.display_mode != display {
                view.mode = mode;
                view.display_mode = display;
                view.refresh_layout();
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

    /// 切歌瞬间调用：显示「歌词加载中…」。
    pub(crate) fn begin_loading(&mut self, cx: &mut Context<Self>) {
        self.lyrics = None;
        self.is_loading = true;
        self.active_line = None;
        self.active_word = None;
        self.manual_scroll_until = None;
        self.refresh_layout();
        self.scroll.set_offset(point(px(0.0), px(0.0)));
        cx.notify();
    }

    pub(crate) fn set_lyrics(&mut self, lyrics: Option<Lyrics>, cx: &mut Context<Self>) {
        self.is_loading = false;
        self.lyrics = lyrics;
        self.active_line = None;
        self.active_word = None;
        self.manual_scroll_until = None;
        self.refresh_layout();
        self.scroll.set_offset(point(px(0.0), px(0.0)));
        cx.notify();
    }

    /// 预计算行高与行首偏移：渲染与居中都不再做累加。
    fn refresh_layout(&mut self) {
        self.line_height = match self.display_mode {
            LyricsDisplayMode::Bilingual => LINE_HEIGHT_BILINGUAL,
            _ => LINE_HEIGHT_SINGLE,
        };
        let count = self.lyrics.as_ref().map_or(0, |lyrics| lyrics.lines.len());
        self.line_tops = (0..count)
            .map(|index| index as f32 * self.line_height)
            .collect();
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
            self.center_on_active_line();
        }
        cx.notify();
    }

    /// 精确居中：行首位置查表 + 固定行高，偏移量一次算准，不存在二次修正。
    fn center_on_active_line(&mut self) {
        let Some(index) = self.active_line else {
            return;
        };
        if self
            .manual_scroll_until
            .is_some_and(|until| Instant::now() < until)
        {
            return;
        }

        let viewport = self.scroll.bounds().size.height.as_f32();
        if viewport <= 0.0 {
            return;
        }
        let Some(line_top) = self.line_tops.get(index).copied() else {
            return;
        };

        let content = self.line_tops.len() as f32 * self.line_height;
        let max_scroll = (content - viewport).max(0.0);
        let target = line_top + self.line_height / 2.0 - viewport / 2.0;
        let offset = -target.clamp(0.0, max_scroll);
        self.scroll.set_offset(point(px(0.0), px(offset)));
    }
}

impl Render for LyricsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.tokens;
        let mode = self.mode;
        let display_mode = self.display_mode;
        let text_size = px(15.0 * tokens.font_scale);
        let sub_size = px(13.0 * tokens.font_scale);

        let (mode_icon, mode_label) = match mode {
            LyricsMode::Line => (icons::LYRICS_WORD, "切换到逐字"),
            LyricsMode::Word => (icons::LYRICS_LINE, "切换到逐行"),
        };
        let display_label = match display_mode {
            LyricsDisplayMode::Original => "切换到双语",
            LyricsDisplayMode::Bilingual => "切换到仅翻译",
            LyricsDisplayMode::Translation => "切换到仅原文",
        };
        let on_toggle_mode = Arc::clone(&self.on_toggle_mode);
        let on_toggle_display = Arc::clone(&self.on_toggle_display);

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
                    let main_color = if is_active {
                        tokens.lyric_active
                    } else {
                        tokens.lyric_inactive
                    };

                    // 内容按显示模式选取（解析阶段已完成拆行，渲染不做字符串处理）。
                    let main = match display_mode {
                        LyricsDisplayMode::Original => line.text(),
                        LyricsDisplayMode::Translation => line
                            .translated_content
                            .clone()
                            .unwrap_or_else(|| line.text()),
                        LyricsDisplayMode::Bilingual => line.text(),
                    };

                    let main_element = match (display_mode, mode) {
                        (LyricsDisplayMode::Bilingual, _) | (_, LyricsMode::Line) => div()
                            .truncate()
                            .text_size(text_size)
                            .text_color(main_color)
                            .child(main)
                            .into_any_element(),
                        (_, LyricsMode::Word) => {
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

                    let sub_element = (display_mode == LyricsDisplayMode::Bilingual)
                        .then(|| line.translated_content.clone())
                        .flatten()
                        .map(|translation| {
                            div()
                                .truncate()
                                .text_size(sub_size)
                                .text_color(main_color.opacity(0.8))
                                .child(translation)
                                .into_any_element()
                        });

                    let seek_at = line.start;
                    let on_seek = Arc::clone(&self.on_seek);
                    let on_click = cx.listener(move |view, _: &gpui_kit::ClickEvent, _, app| {
                        view.manual_scroll_until = Some(Instant::now() + MANUAL_SCROLL_PAUSE);
                        on_seek(seek_at, app);
                    });

                    rows.push(
                        div()
                            .id(gpui_kit::SharedString::from(format!("lyric-line-{index}")))
                            .flex_none()
                            .h(px(self.line_height))
                            .w_full()
                            .flex()
                            .flex_col()
                            .justify_center()
                            .overflow_hidden()
                            .cursor_pointer()
                            .on_click(on_click)
                            .child(main_element)
                            .children(sub_element)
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
            // 头部：独立容器 + occlude，点按钮不会穿透到歌词行。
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
                            .child(format!(
                                "歌词 · {} · {}",
                                mode.label(),
                                display_mode.label()
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(icon_button(
                                &tokens,
                                IconButtonSpec::new_data(
                                    "lyrics-display-toggle",
                                    icons::TRANSLATE,
                                    display_label,
                                )
                                .hit_size(28.0)
                                .icon_size(16.0),
                                move |_, app| on_toggle_display(app),
                            ))
                            .child(icon_button(
                                &tokens,
                                IconButtonSpec::new_data(
                                    "lyrics-mode-toggle",
                                    mode_icon,
                                    mode_label,
                                )
                                .hit_size(28.0)
                                .icon_size(16.0),
                                move |_, app| on_toggle_mode(app),
                            )),
                    ),
            )
            .child(body)
    }
}
