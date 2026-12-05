//! 歌词视图（逐行 / 逐字）。
//!
//! 高频隔离是这个组件的核心：播放进度每秒到达多次，但只有
//! **当前行或当前词发生变化**时才 `notify`，避免整块歌词每帧重排。
//!
//! 颜色只取 `ThemeTokens`：已唱 `accent`、未唱 `muted_foreground`，
//! 不做自定义配色（后续再开放）。

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{
    App, Context, InteractiveElement, IntoElement, ParentElement, Render, ScrollHandle,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::base::config::LyricsMode;
use crate::domain::lyrics::Lyrics;
use crate::ui::components::common::{IconButtonSpec, icon_button};
use crate::ui::context::ThemeTokens;
use crate::ui::icons;

/// 单行基准高度：用于滚动估算，实际高度由文本换行决定。
const LINE_HEIGHT: f32 = 38.0;

pub(crate) struct LyricsView {
    lyrics: Option<Lyrics>,
    active_line: Option<usize>,
    active_word: Option<usize>,
    scroll: ScrollHandle,
    tokens: ThemeTokens,
    on_toggle_mode: Arc<dyn Fn(&mut App) + 'static>,
}

impl LyricsView {
    pub(crate) fn new(tokens: ThemeTokens, on_toggle_mode: impl Fn(&mut App) + 'static) -> Self {
        Self {
            lyrics: None,
            active_line: None,
            active_word: None,
            scroll: ScrollHandle::new(),
            tokens,
            on_toggle_mode: Arc::new(on_toggle_mode),
        }
    }

    pub(crate) fn update_tokens(&mut self, tokens: ThemeTokens, cx: &mut Context<Self>) {
        let changed = self.tokens.lyrics_mode != tokens.lyrics_mode
            || self.tokens.accent != tokens.accent
            || self.tokens.muted_foreground != tokens.muted_foreground
            || self.tokens.foreground != tokens.foreground
            || self.tokens.font_scale != tokens.font_scale;
        if changed {
            self.tokens = tokens;
            cx.notify();
        }
    }

    /// 换歌时替换歌词；`None` 表示这首歌没有歌词。
    pub(crate) fn set_lyrics(&mut self, lyrics: Option<Lyrics>, cx: &mut Context<Self>) {
        self.lyrics = lyrics;
        self.active_line = None;
        self.active_word = None;
        self.scroll.set_offset(Default::default());
        cx.notify();
    }

    /// 播放进度更新。只有索引变化才重绘，这是高频隔离的关键。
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
        if line_changed && let Some(line) = line {
            // 滚动到当前行：只保证可见，不做精确居中（居中需要布局后的实际高度）。
            self.scroll.scroll_to_item(line);
        }
        cx.notify();
    }
}

impl Render for LyricsView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.tokens;
        let mode = tokens.lyrics_mode;
        let text_size = px(15.0 * tokens.font_scale);
        let (icon, label) = match mode {
            LyricsMode::Line => (icons::LYRICS_WORD, "切换到逐字"),
            LyricsMode::Word => (icons::LYRICS_LINE, "切换到逐行"),
        };
        let on_toggle = Arc::clone(&self.on_toggle_mode);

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
                        .child("暂无歌词"),
                )
                .into_any_element(),
            Some(lyrics) => {
                let active_line = self.active_line;
                let active_word = self.active_word;
                div()
                    .id("lyrics-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(lyrics.lines.iter().enumerate().map(|(index, line)| {
                        let is_active = active_line == Some(index);
                        let line_style = if is_active {
                            tokens.foreground
                        } else {
                            tokens.muted_foreground
                        };

                        let content = match mode {
                            LyricsMode::Line => div()
                                .text_size(text_size)
                                .text_color(if is_active {
                                    tokens.accent
                                } else {
                                    tokens.muted_foreground
                                })
                                .child(line.text())
                                .into_any_element(),
                            LyricsMode::Word => {
                                let span = div().text_size(text_size).flex().flex_wrap();
                                let words =
                                    line.words.iter().enumerate().map(|(word_index, word)| {
                                        let colour = if !is_active {
                                            tokens.muted_foreground
                                        } else if active_word == Some(word_index) {
                                            tokens.accent
                                        } else if active_word
                                            .is_some_and(|active| word_index < active)
                                        {
                                            tokens.accent.opacity(0.85)
                                        } else {
                                            tokens.muted_foreground
                                        };
                                        div()
                                            .text_color(colour)
                                            .child(word.text.clone())
                                            .into_any_element()
                                    });
                                span.children(words).into_any_element()
                            }
                        };

                        div()
                            .flex_none()
                            .min_h(px(LINE_HEIGHT))
                            .flex()
                            .items_center()
                            .text_color(line_style)
                            .child(content)
                            .into_any_element()
                    }))
                    .into_any_element()
            }
        };

        div()
            .w_full()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(36.0))
                    .flex_none()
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
                            .icon_size(15.0),
                        move |_, app| on_toggle(app),
                    )),
            )
            .child(body)
    }
}
