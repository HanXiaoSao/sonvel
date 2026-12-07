//! 右侧「播放队列」面板。
//!
//! 数据来自 `UiState.play_queue`（真实播放顺序，随机模式在生成队列时就已打乱），
//! 不额外维护第二份队列，避免两处状态不一致。排版刻意轻量：纯文本行、不解码封面、
//! 不做虚拟化——队列有 `MAX_PLAY_QUEUE = 1000` 上限，实际长度通常只有几十条。

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, div, px,
};

use crate::base::id::TrackId;
use crate::domain::track::TrackSummary;
use crate::ui::context::ThemeTokens;

/// 点击队列行时的切歌回调。
pub type QueuePlayCallback = Arc<dyn Fn(TrackId, &mut App) + 'static>;

/// 队列面板需要的数据与回调。
pub struct QueueData {
    pub tracks: Vec<TrackSummary>,
    pub current: Option<TrackId>,
    pub on_play: QueuePlayCallback,
}

pub fn queue_panel(tokens: &ThemeTokens, data: QueueData) -> gpui_kit::AnyElement {
    let text_size = px(12.0 * tokens.font_scale);
    let tokens = *tokens;

    if data.tracks.is_empty() {
        return div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .text_size(text_size)
            .text_color(tokens.muted_foreground)
            .child("队列为空")
            .into_any_element();
    }

    let rows = data.tracks.iter().enumerate().map(|(index, track)| {
        let is_current = data.current == Some(track.id);
        let on_play = Arc::clone(&data.on_play);
        let id = track.id;
        let title = track.title.clone();
        let artist = track.artist.clone();

        div()
            .id(SharedString::from(format!("queue-row-{}", id.raw())))
            .w_full()
            .h(px(tokens.row_height))
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .cursor_pointer()
            .when(is_current, |this| this.bg(tokens.accent.opacity(0.12)))
            .hover(move |style| style.bg(tokens.hover))
            .on_click(move |_, _, app| on_play(id, app))
            .child(
                div()
                    .w(px(24.0))
                    .flex_none()
                    .text_size(px(11.0 * tokens.font_scale))
                    .text_color(tokens.muted_foreground)
                    .text_right()
                    .child(format!("{}", index + 1)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .text_size(text_size)
                    .text_color(if is_current {
                        tokens.accent
                    } else {
                        tokens.foreground
                    })
                    .child(title),
            )
            .child(
                div()
                    .w(px(96.0))
                    .flex_none()
                    .truncate()
                    .text_size(px(11.0 * tokens.font_scale))
                    .text_color(tokens.muted_foreground)
                    .child(artist),
            )
            .child(
                div()
                    .w(px(40.0))
                    .flex_none()
                    .text_size(px(11.0 * tokens.font_scale))
                    .text_color(tokens.muted_foreground)
                    .text_right()
                    .child(format_duration(track.duration)),
            )
    });

    div()
        .id("queue-scroll")
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .children(rows)
        .into_any_element()
}

fn format_duration(duration: Duration) -> String {
    let seconds = duration.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}
