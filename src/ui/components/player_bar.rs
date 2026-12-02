use gpui_kit::{App, Entity, IntoElement, ParentElement, Styled, div, px};

use crate::ui::components::common::time_label;
use crate::ui::context::ThemeTokens;
use crate::ui::components::progress_bar::{ProgressBarState, ProgressBarView};

pub(crate) fn player_bar(
    _cx: &App,
    tokens: &ThemeTokens,
    _progress_state: Entity<ProgressBarState>,
    progress_bar: Entity<ProgressBarView>,
) -> impl IntoElement {
    let text_size = px(12.0 * tokens.font_scale);

    div()
        .h(px(76.0))
        .w_full()
        .flex()
        .flex_col()
        .justify_center()
        .bg(tokens.status_bar)
        .border_t(px(1.0))
        .border_color(tokens.status_bar_border)
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .gap_3()
                .text_size(text_size)
                .child(
                    div()
                        .text_color(tokens.muted_foreground)
                        .child("上一首"),
                )
                .child(
                    div()
                        .text_color(tokens.primary)
                        .child("播放"),
                )
                .child(
                    div()
                        .text_color(tokens.muted_foreground)
                        .child("下一首"),
                ),
        )
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .child(time_label(tokens, "0:00"))
                .child(div().flex_1().min_w(px(0.0)).child(progress_bar))
                .child(time_label(tokens, "0:00")),
        )
}
