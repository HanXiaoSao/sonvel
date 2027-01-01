//! 右侧「播放队列」抽屉（AppUI v1 `.queue-drawer` 1:1 视觉）。
//!
//! 结构：标题行（播放队列 + 接下来 N 首 + 关闭）+ 操作行（清空 / 保存为歌单）+
//! 52px 队列行（序号 / 歌名 + 歌手 / 时长 / 移除）+ 底部统计与「拖拽可排序」提示。
//! 数据仍来自 `UiState.play_queue`，不维护第二份队列。

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, div, px,
};

use crate::base::id::TrackId;
use crate::domain::track::TrackSummary;
use crate::ui::context::ThemeTokens;
use crate::ui::format::format_time;
use crate::ui::icons;

/// 点击队列行时的切歌回调。
pub type QueuePlayCallback = Arc<dyn Fn(TrackId, &mut App) + 'static>;
type AppCallback = Arc<dyn Fn(&mut App) + 'static>;

/// 队列面板需要的数据与回调。
pub struct QueueData {
    pub tracks: Vec<TrackSummary>,
    pub current: Option<TrackId>,
    pub on_play: QueuePlayCallback,
    pub on_close: AppCallback,
    pub on_clear: AppCallback,
    pub on_save: AppCallback,
    pub on_remove: QueuePlayCallback,
}

pub fn queue_panel(tokens: &ThemeTokens, data: QueueData) -> gpui_kit::AnyElement {
    let tokens = *tokens;
    let palette = tokens.palette;
    let count = data.tracks.len();
    let upcoming = count.saturating_sub(1);
    let total: Duration = data.tracks.iter().map(|track| track.duration).sum();
    let total_minutes = (total.as_secs() + 30) / 60;

    // ---- 头部：标题行 + 操作行 ----
    let on_close = Arc::clone(&data.on_close);
    let header = div()
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .px(px(16.0))
        .pt(px(16.0))
        .pb(px(12.0))
        .border_b(px(1.0))
        .border_color(palette.border)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(15.0 * tokens.font_scale))
                                .font_weight(gpui_kit::FontWeight::BOLD)
                                .text_color(palette.text)
                                .child("播放队列"),
                        )
                        .child(
                            div()
                                .text_size(px(11.5 * tokens.font_scale))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .text_color(palette.text_3)
                                .child(format!("接下来 {upcoming} 首")),
                        ),
                )
                .child(
                    div()
                        .id("queue-drawer-close")
                        .size(px(26.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(7.0))
                        .text_color(palette.text_3)
                        .cursor_pointer()
                        .hover(move |style| {
                            style.bg(palette.surface_hover).text_color(palette.text)
                        })
                        .on_click(move |_, _, app| on_close(app))
                        .child(Icon::default().data(icons::X).with_size(px(14.0))),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(queue_action_button(
                    &tokens,
                    "queue-clear",
                    icons::TRASH,
                    "清空",
                    false,
                    Arc::clone(&data.on_clear),
                ))
                .child(queue_action_button(
                    &tokens,
                    "queue-save-playlist",
                    icons::PLUS,
                    "保存为歌单",
                    true,
                    Arc::clone(&data.on_save),
                )),
        );

    // ---- 列表 ----
    let remove_callback = Arc::clone(&data.on_remove);
    let rows = data.tracks.iter().enumerate().map(|(index, track)| {
        let is_current = data.current == Some(track.id);
        let on_play = Arc::clone(&data.on_play);
        let on_remove_row = Arc::clone(&remove_callback);
        let id = track.id;
        let name_color = if is_current {
            palette.accent
        } else {
            palette.text
        };
        let index_el = if is_current {
            Icon::default()
                .data(icons::PLAY)
                .with_size(px(11.0))
                .text_color(palette.accent)
                .into_any_element()
        } else {
            div()
                .text_size(px(11.0 * tokens.font_scale))
                .text_color(palette.text_3)
                .when_some(tokens.font_mono, |this, mono| this.font_family(mono))
                .child(format!("{}", index + 1))
                .into_any_element()
        };
        div()
            .id(SharedString::from(format!("queue-row-{}", id.raw())))
            .w_full()
            .h(px(52.0))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.0))
            .px(px(8.0))
            .rounded(px(10.0))
            .cursor_pointer()
            .when(is_current, |this| this.bg(palette.accent_soft))
            .when(!is_current, |this| {
                this.hover(move |style| style.bg(palette.surface_hover))
            })
            .on_click(move |_, _, app| on_play(id, app))
            .child(
                div()
                    .w(px(18.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(index_el),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.0 * tokens.font_scale))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(name_color)
                            .child(track.title.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(11.5 * tokens.font_scale))
                            .text_color(palette.text_3)
                            .child(track.artist.clone()),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(11.5 * tokens.font_scale))
                    .text_color(palette.text_3)
                    .when_some(tokens.font_mono, |this, mono| this.font_family(mono))
                    .child(format_time(track.duration)),
            )
            .child(
                div()
                    .id(SharedString::from(format!("queue-remove-{}", id.raw())))
                    .size(px(22.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.0))
                    .text_color(palette.text_3.opacity(0.45))
                    .cursor_pointer()
                    .hover(move |style| style.bg(palette.surface_2).text_color(palette.text))
                    .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, app| {
                        app.stop_propagation();
                    })
                    .on_click(move |_, _, app| {
                        on_remove_row(id, app);
                    })
                    .child(Icon::default().data(icons::X).with_size(px(12.0))),
            )
    });

    let list_body: gpui_kit::AnyElement = if count == 0 {
        div()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .items_center()
            .justify_center()
            .text_size(tokens.font_small())
            .text_color(palette.text_3)
            .child("队列为空")
            .into_any_element()
    } else {
        div()
            .id("queue-scroll")
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(1.0))
            .p(px(8.0))
            .children(rows)
            .into_any_element()
    };

    // ---- 底部统计 ----
    let footer = div()
        .flex_none()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .px(px(12.0))
        .py(px(10.0))
        .border_t(px(1.0))
        .border_color(palette.border)
        .child(
            div()
                .text_size(px(11.5 * tokens.font_scale))
                .text_color(palette.text_3)
                .child(format!("队列共 {count} 首 · {total_minutes} 分钟")),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(5.0))
                .text_size(px(11.5 * tokens.font_scale))
                .text_color(palette.text_3)
                .child(Icon::default().data(icons::GRIP).with_size(px(12.0)))
                .child("拖拽可排序"),
        );

    div()
        .size_full()
        .flex()
        .flex_col()
        .bg(palette.surface)
        .child(header)
        .child(list_body)
        .child(footer)
        .into_any_element()
}

fn queue_action_button(
    tokens: &ThemeTokens,
    id: &'static str,
    icon: &'static [u8],
    label: &'static str,
    secondary: bool,
    on_click: AppCallback,
) -> impl IntoElement {
    let palette = tokens.palette;
    let base = div()
        .id(id)
        .h(px(30.0))
        .px(px(10.0))
        .flex()
        .items_center()
        .gap(px(6.0))
        .rounded(px(9.0))
        .text_size(px(12.0 * tokens.font_scale))
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        .cursor_pointer()
        .on_click(move |_, _, app| on_click(app))
        .child(Icon::default().data(icon).with_size(px(13.0)))
        .child(label);
    if secondary {
        base.border(px(1.0))
            .border_color(palette.border)
            .bg(palette.surface_2)
            .text_color(palette.text)
            .hover(move |style| style.bg(palette.surface_3))
    } else {
        base.text_color(palette.text_2)
            .hover(move |style| style.bg(palette.surface_hover).text_color(palette.text))
    }
}
