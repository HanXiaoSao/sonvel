use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::{App, IntoElement, ParentElement, Styled, div, px};
use std::rc::Rc;

use crate::ui::context::ThemeTokens;
use crate::ui::state::SidebarItem;

pub fn sidebar(
    _cx: &App,
    tokens: &ThemeTokens,
    selected: SidebarItem,
    on_select: impl Fn(SidebarItem, &mut App) + 'static,
) -> impl IntoElement {
    let text_size = px(13.0 * tokens.font_scale);
    let on_select = Rc::new(on_select);

    let mut column = div()
        .w(px(224.0))
        .h_full()
        .flex()
        .flex_col()
        .gap_1()
        .bg(tokens.sidebar)
        .border_r(px(1.0))
        .border_color(tokens.sidebar_border)
        .p_2()
        .child(
            div()
                .text_size(text_size)
                .text_color(tokens.sidebar_foreground)
                .child("sonvel"),
        );

    for item in SidebarItem::ALL {
        let on_select = Rc::clone(&on_select);
        column = column.child(nav_button(item.label(), selected == item, move |app| {
            on_select(item, app);
        }));
    }

    let on_select = Rc::clone(&on_select);
    column
        .child(div().flex_1())
        .child(nav_button(
            SidebarItem::Settings.label(),
            selected == SidebarItem::Settings,
            move |app| on_select(SidebarItem::Settings, app),
        ))
}

/// 导航项：选中态映射为主色按钮。
///
/// 这是唯一的"选中 = 主色"策略定义处，侧栏与以后任何导航组都复用它。
fn nav_button(
    label: &'static str,
    selected: bool,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let button = Button::new(label).label(label);
    let button = if selected { button.primary() } else { button };
    button.on_click(move |_, _, app| on_click(app))
}
