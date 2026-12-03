use gpui_kit::component::IconName;
use gpui_kit::{App, Entity, IntoElement, ParentElement, Styled, div, px};

use crate::ui::components::common::{icon_button, toolbar_button_with_window};
use crate::ui::components::search_box::SearchBoxState;
use crate::ui::context::ThemeTokens;

#[allow(clippy::too_many_arguments)]
pub(crate) fn top_bar(
    tokens: &ThemeTokens,
    show_left_sidebar: bool,
    show_right_panel: bool,
    on_back: impl Fn(&mut gpui_kit::Window, &mut App) + 'static,
    on_toggle_left_sidebar: impl Fn(&mut App) + 'static,
    on_toggle_right_panel: impl Fn(&mut App) + 'static,
    search_box: Entity<SearchBoxState>,
) -> impl IntoElement {
    let text_size = px(13.0 * tokens.font_scale);
    let (left_icon, left_tooltip) = if show_left_sidebar {
        (IconName::PanelLeftClose, "收起左栏")
    } else {
        (IconName::PanelLeftOpen, "展开左栏")
    };
    let (right_icon, right_tooltip) = if show_right_panel {
        (IconName::PanelRightClose, "收起右栏")
    } else {
        (IconName::PanelRightOpen, "展开右栏")
    };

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
        .child(icon_button(
            "toggle-left-sidebar",
            left_icon,
            left_tooltip,
            on_toggle_left_sidebar,
        ))
        .child(toolbar_button_with_window("返回", on_back))
        .child(
            div()
                .text_size(text_size)
                .text_color(tokens.foreground)
                .child("sonvel"),
        )
        .child(search_box)
        .child(icon_button(
            "toggle-right-panel",
            right_icon,
            right_tooltip,
            on_toggle_right_panel,
        ))
}
