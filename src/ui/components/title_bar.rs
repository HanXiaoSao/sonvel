//! 自绘窗口标题栏（第一行）。
//!
//! 只放「折叠左栏」与窗口控制按钮，应用自己的 `top_bar` 仍在下一行。
//! 这样搜索框的窗口级居中、右栏按钮的位置都不用为自绘窗口重新布局。
//!
//! 拖动、双击最大化、Aero Snap 与三个窗口按钮的点击都由系统处理：
//! 给元素标注 [`WindowControlArea`] 后，GPUI 在 Windows 上把它翻译成
//! `WM_NCHITTEST` 的命中结果（`HTCAPTION` / `HTMINBUTTON` / ...），
//! 不需要自己写 Win32。

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::{
    App, InteractiveElement, IntoElement, ParentElement, Styled, WindowControlArea, div, px,
};

use crate::ui::components::common::{IconButtonSpec, icon_button};
use crate::ui::context::ThemeTokens;

/// 标题栏高度：比原生 32px 略高，保证 26px 的折叠按钮不贴边。
const TITLE_BAR_HEIGHT: f32 = 34.0;
/// Windows 10/11 窗口按钮的固定宽度。
const WINDOW_BUTTON_WIDTH: f32 = 46.0;
const WINDOW_BUTTON_ICON_SIZE: f32 = 14.0;

/// 「还原」图标：默认图标清单里没有 restore，内联 Lucide 的 copy 路径。
const RESTORE_ICON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="14" height="14" x="8" y="8" rx="2" ry="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/></svg>"#;
/// 「关闭」图标：`x.svg` 不在默认打包清单里，内联同一套 Lucide 路径。
const CLOSE_ICON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M18 6 6 18"/><path d="m6 6 12 12"/></svg>"#;

pub(crate) fn title_bar(
    tokens: &ThemeTokens,
    show_left_sidebar: bool,
    is_maximized: bool,
    on_toggle_left_sidebar: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let (left_icon, left_label) = if show_left_sidebar {
        (IconName::PanelLeftClose, "收起侧边栏")
    } else {
        (IconName::PanelLeftOpen, "展开侧边栏")
    };
    let maximize_icon = if is_maximized {
        Icon::default()
            .data(RESTORE_ICON)
            .with_size(px(WINDOW_BUTTON_ICON_SIZE))
    } else {
        Icon::new(IconName::Square).with_size(px(WINDOW_BUTTON_ICON_SIZE))
    };

    div()
        .h(px(TITLE_BAR_HEIGHT))
        .w_full()
        .flex()
        .items_center()
        .bg(tokens.title_bar)
        .border_b(px(1.0))
        .border_color(tokens.title_bar_border)
        .child(
            div().pl(px(6.0)).child(icon_button(
                tokens,
                IconButtonSpec::new("title-bar-toggle-left-sidebar", left_icon, left_label)
                    .hit_size(26.0)
                    .icon_size(15.0),
                move |_, app| on_toggle_left_sidebar(app),
            )),
        )
        // 拖拽区：只覆盖按钮之间的空白，按钮本身不参与拖动窗口。
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .h_full()
                .window_control_area(WindowControlArea::Drag),
        )
        .child(
            div()
                .flex()
                .items_center()
                .h_full()
                .child(window_button(
                    tokens,
                    "window-minimize",
                    Icon::new(IconName::Minus).with_size(px(WINDOW_BUTTON_ICON_SIZE)),
                    WindowControlArea::Min,
                    false,
                ))
                .child(window_button(
                    tokens,
                    "window-maximize",
                    maximize_icon,
                    WindowControlArea::Max,
                    false,
                ))
                .child(window_button(
                    tokens,
                    "window-close",
                    Icon::default()
                        .data(CLOSE_ICON)
                        .with_size(px(WINDOW_BUTTON_ICON_SIZE)),
                    WindowControlArea::Close,
                    true,
                )),
        )
}

/// 窗口控制按钮。
///
/// 点击不需要回调：命中区交给系统后，最小化 / 最大化 / 关闭由 Windows 直接执行。
fn window_button(
    tokens: &ThemeTokens,
    id: &'static str,
    icon: Icon,
    area: WindowControlArea,
    danger: bool,
) -> impl IntoElement {
    let tokens = *tokens;
    let hover_background = if danger {
        tokens.danger.opacity(0.16)
    } else {
        tokens.hover
    };
    let hover_foreground = if danger {
        tokens.danger
    } else {
        tokens.foreground
    };

    div()
        .id(id)
        .flex_none()
        .w(px(WINDOW_BUTTON_WIDTH))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .text_color(tokens.muted_foreground)
        .hover(move |style| style.bg(hover_background).text_color(hover_foreground))
        .window_control_area(area)
        .child(icon)
}
