use gpui_kit::{App, Entity, IntoElement, ParentElement, Styled, div, px};

use crate::ui::components::common::{toolbar_button, toolbar_button_with_window};
use crate::ui::components::search_box::SearchBoxState;
use crate::ui::context::ThemeTokens;

pub(crate) fn top_bar(
    cx: &App,
    tokens: &ThemeTokens,
    on_back: impl Fn(&mut gpui_kit::Window, &mut App) + 'static,
    on_skin: impl Fn(&mut App) + 'static,
    on_toggle_panel: impl Fn(&mut App) + 'static,
    search_box: Entity<SearchBoxState>,
) -> impl IntoElement {
    let text_size = px(13.0 * tokens.font_scale);

    div()
        .h(px(52.0))
        .w_full()
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .bg(tokens.title_bar)
        .border_b(px(1.0))
        .border_color(tokens.title_bar_border)
        .child(toolbar_button_with_window("返回", on_back))
        .child(
            div()
                .text_size(text_size)
                .text_color(tokens.foreground)
                .child("sonvel"),
        )
        .child(search_box)
        .child(toolbar_button(cx, "皮肤", on_skin))
        .child(toolbar_button(cx, "面板", on_toggle_panel))
}
