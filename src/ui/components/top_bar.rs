use gpui_kit::component::Disableable;
use gpui_kit::component::button::Button;
use gpui_kit::{
    App, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement, Styled, Window, div,
    px,
};

use crate::ui::components::common::text_button;
use crate::ui::components::search_box::SearchBoxState;
use crate::ui::context::ThemeTokens;

#[allow(clippy::too_many_arguments)]
pub(crate) fn top_bar(
    tokens: &ThemeTokens,
    show_left_sidebar: bool,
    show_right_panel: bool,
    can_back: bool,
    on_back: impl Fn(&mut Window, &mut App) + 'static,
    on_toggle_left_sidebar: impl Fn(&mut App) + 'static,
    on_toggle_right_panel: impl Fn(&mut App) + 'static,
    search_box: Entity<SearchBoxState>,
) -> impl IntoElement {
    let text_size = px(13.0 * tokens.font_scale);
    let left_label = if show_left_sidebar {
        "折叠左栏"
    } else {
        "展开左栏"
    };
    let right_label = if show_right_panel {
        "折叠右栏"
    } else {
        "展开右栏"
    };

    div()
        .h(px(52.0))
        .w_full()
        .flex()
        .items_center()
        .px_3()
        .bg(tokens.title_bar)
        .border_b(px(1.0))
        .border_color(tokens.title_bar_border)
        // 左：等宽 1/3，按钮从最左侧开始。
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .items_center()
                .gap_2()
                .child(text_button(
                    "toggle-left-sidebar",
                    left_label,
                    tokens,
                    on_toggle_left_sidebar,
                ))
                .child(
                    Button::new("top-bar-back")
                        .label("[<]")
                        .compact()
                        .disabled(!can_back)
                        .on_click(move |_, window, app| on_back(window, app)),
                )
                .child(
                    div()
                        .text_size(text_size)
                        .text_color(tokens.foreground)
                        .child("sonvel"),
                ),
        )
        // 中：等宽 1/3，搜索框在窗口内水平居中。
        .child(
            div().flex_1().min_w(px(0.0)).flex().justify_center().child(
                div()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(search_box),
            ),
        )
        // 右：等宽 1/3，右栏按钮贴顶栏最右侧。
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .justify_end()
                .child(text_button(
                    "toggle-right-panel",
                    right_label,
                    tokens,
                    on_toggle_right_panel,
                )),
        )
}
