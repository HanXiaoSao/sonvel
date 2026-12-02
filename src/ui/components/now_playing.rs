use gpui_kit::{App, IntoElement, ParentElement, Styled, div, px};

use crate::ui::components::common::cover_placeholder;
use crate::ui::context::ThemeTokens;

pub fn now_playing(_cx: &App, tokens: &ThemeTokens) -> impl IntoElement {
    let text_size = px(13.0 * tokens.font_scale);

    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_3()
        .child(cover_placeholder(tokens, 200.0))
        .child(
            div()
                .text_size(text_size)
                .text_color(tokens.foreground)
                .child("正在播放"),
        )
        .child(
            div()
                .text_size(text_size)
                .text_color(tokens.muted_foreground)
                .child("艺人 / 专辑"),
        )
}
