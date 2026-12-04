use gpui_kit::{App, IntoElement, ParentElement, Styled, div, px};

use crate::ui::context::ThemeTokens;

pub fn queue_panel(_cx: &App, tokens: &ThemeTokens) -> impl IntoElement {
    let text_size = px(12.0 * tokens.font_scale);

    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .text_size(text_size)
        .text_color(tokens.muted_foreground)
        .child("播放队列占位")
}
