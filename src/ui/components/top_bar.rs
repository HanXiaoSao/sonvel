//! 窗口顶栏（AppUI v1：高 52、品牌区 236、居中搜索 460、右侧主题 / 沉浸 / 设置 + 窗口控制）。
//!
//! 拖动、双击最大化、Aero Snap 与三个窗口按钮沿用系统语义：给元素标注
//! [`WindowControlArea`] 后由 Windows 直接处理 `WM_NCHITTEST`，不需要自写 Win32。

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::{
    App, Entity, Hsla, InteractiveElement, IntoElement, MouseButton, ParentElement, Styled, Window,
    WindowControlArea, div, px, rgba,
};

use crate::ui::components::common::{HoverTracker, IconButtonSpec, icon_button};
use crate::ui::components::search_box::SearchBoxState;
use crate::ui::context::ThemeTokens;
use crate::ui::icons;

type AppHandler = Box<dyn Fn(&mut App)>;
type BackHandler = Box<dyn Fn(&mut Window, &mut App)>;
type HoverHandler = Box<dyn Fn(Option<&'static str>, &mut App)>;

/// 顶栏高度：与原型 `.titlebar { height: 52px }` 一致。
const TOP_BAR_HEIGHT: f32 = 52.0;
/// 品牌区宽度：与侧栏同宽，保证品牌与侧栏左边缘对齐。
const BRAND_WIDTH: f32 = 236.0;
/// 窗口按钮固定宽度（原型 44×52）。
const WINDOW_BUTTON_WIDTH: f32 = 44.0;
const WINDOW_BUTTON_ICON_SIZE: f32 = 15.0;
/// 搜索框最大宽度（原型 460）。
const SEARCH_MAX_WIDTH: f32 = 460.0;

/// 「还原」图标：默认图标清单没有 restore，内联 Lucide copy 路径。
const RESTORE_ICON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect width="14" height="14" x="8" y="8" rx="2" ry="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/></svg>"#;
/// 「关闭」图标。
const CLOSE_ICON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M18 6 6 18"/><path d="m6 6 12 12"/></svg>"#;
/// 沉浸页入口（Lucide monitor-play）。
const IMMERSIVE_ICON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="4" width="20" height="13" rx="2"/><path d="M8 21h8M12 17v4M10 8.5v4l3.5-2z"/></svg>"#;

/// 顶栏要展示的状态。
pub(crate) struct TopBarState {
    pub can_back: bool,
    pub is_maximized: bool,
    pub is_dark: bool,
    /// 当前在设置页：齿轮常亮。
    pub settings_active: bool,
    /// 当前在沉浸页：沉浸入口常亮。
    pub immersive_active: bool,
    pub hover_tracker: HoverTracker,
}

/// 顶栏交互回调。
pub(crate) struct TopBarActions {
    pub on_back: BackHandler,
    pub on_toggle_theme: AppHandler,
    pub on_toggle_immersive: AppHandler,
    pub on_open_settings: AppHandler,
    pub on_hover_icon: HoverHandler,
}

pub(crate) fn top_bar(
    tokens: &ThemeTokens,
    state: TopBarState,
    actions: TopBarActions,
    search_box: Entity<SearchBoxState>,
) -> impl IntoElement {
    let TopBarState {
        can_back,
        is_maximized,
        is_dark,
        settings_active,
        immersive_active,
        hover_tracker,
    } = state;
    let TopBarActions {
        on_back,
        on_toggle_theme,
        on_toggle_immersive,
        on_open_settings,
        on_hover_icon,
    } = actions;
    let on_hover_icon = std::rc::Rc::new(on_hover_icon);

    let (theme_icon, theme_label) = if is_dark {
        (IconName::Sun, "切换到浅色主题")
    } else {
        (IconName::Moon, "切换到深色主题")
    };
    let maximize_icon = if is_maximized {
        Icon::default()
            .data(RESTORE_ICON)
            .with_size(px(WINDOW_BUTTON_ICON_SIZE))
    } else {
        Icon::new(IconName::Square).with_size(px(WINDOW_BUTTON_ICON_SIZE))
    };

    div()
        .h(px(TOP_BAR_HEIGHT))
        .w_full()
        .flex_none()
        .flex()
        .items_center()
        .bg(tokens.palette.bg)
        .border_b(px(1.0))
        .border_color(tokens.palette.line_soft)
        // ---- 品牌区（与侧栏同宽） ----
        .child(
            div()
                .w(px(BRAND_WIDTH))
                .h_full()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(10.0))
                .pl(px(20.0))
                .child(
                    div()
                        .w(px(28.0))
                        .h(px(28.0))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(9.0))
                        .bg(tokens.palette.accent)
                        .text_color(tokens.palette.accent_fg)
                        .child(Icon::default().data(icons::LOGO).with_size(px(16.0))),
                )
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(1.0))
                        .text_size(px(17.0))
                        .font_weight(gpui_kit::FontWeight::BOLD)
                        .text_color(tokens.palette.text)
                        .child("sonvel")
                        .child(div().text_color(tokens.palette.accent).child(".")),
                )
                .child(
                    div()
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded(px(5.0))
                        .border(px(1.0))
                        .border_color(tokens.palette.border)
                        .text_size(px(9.5))
                        .font_weight(gpui_kit::FontWeight::BOLD)
                        .text_color(tokens.palette.text_3)
                        .child("LOCAL"),
                ),
        )
        // ---- 中段：返回 + 居中搜索 ----
        .child(
            div()
                .relative()
                .flex_1()
                .min_w(px(0.0))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .window_control_area(WindowControlArea::Drag)
                .child(
                    div()
                        .absolute()
                        .left(px(8.0))
                        .top(px(0.0))
                        .h_full()
                        .flex()
                        .items_center()
                        .gap(px(2.0))
                        .child(icon_button(
                            tokens,
                            IconButtonSpec::new_data("top-bar-back", icons::CHEVRON_LEFT, "后退")
                                .enabled(can_back)
                                .hit_size(34.0)
                                .icon_size(18.0),
                            hover_tracker.state_for("top-bar-back"),
                            {
                                let on_hover_icon = std::rc::Rc::clone(&on_hover_icon);
                                move |hovered, app| {
                                    on_hover_icon(
                                        if hovered { Some("top-bar-back") } else { None },
                                        app,
                                    );
                                }
                            },
                            move |window, app| on_back(window, app),
                        ))
                        .child(icon_button(
                            tokens,
                            IconButtonSpec::new_data(
                                "top-bar-forward",
                                icons::CHEVRON_RIGHT,
                                "前进",
                            )
                            .enabled(false)
                            .hit_size(34.0)
                            .icon_size(18.0),
                            hover_tracker.state_for("top-bar-forward"),
                            {
                                let on_hover_icon = std::rc::Rc::clone(&on_hover_icon);
                                move |hovered, app| {
                                    on_hover_icon(
                                        if hovered {
                                            Some("top-bar-forward")
                                        } else {
                                            None
                                        },
                                        app,
                                    );
                                }
                            },
                            move |_, _app| {},
                        )),
                )
                .child(
                    div()
                        .w_full()
                        .max_w(px(SEARCH_MAX_WIDTH))
                        .min_w(px(0.0))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(search_box),
                ),
        )
        // ---- 右侧：沉浸 · 主题 · 设置 + 窗口按钮 ----
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .pr(px(4.0))
                .child(icon_button(
                    tokens,
                    IconButtonSpec::new_data("top-bar-immersive", IMMERSIVE_ICON, "沉浸播放页")
                        .hit_size(34.0)
                        .icon_size(18.0)
                        .active(immersive_active),
                    hover_tracker.state_for("top-bar-immersive"),
                    {
                        let on_hover_icon = std::rc::Rc::clone(&on_hover_icon);
                        move |hovered, app| {
                            on_hover_icon(
                                if hovered {
                                    Some("top-bar-immersive")
                                } else {
                                    None
                                },
                                app,
                            );
                        }
                    },
                    move |_, app| on_toggle_immersive(app),
                ))
                .child(icon_button(
                    tokens,
                    IconButtonSpec::new("top-bar-theme", theme_icon, theme_label)
                        .hit_size(34.0)
                        .icon_size(18.0),
                    hover_tracker.state_for("top-bar-theme"),
                    {
                        let on_hover_icon = std::rc::Rc::clone(&on_hover_icon);
                        move |hovered, app| {
                            on_hover_icon(if hovered { Some("top-bar-theme") } else { None }, app);
                        }
                    },
                    move |_, app| on_toggle_theme(app),
                ))
                .child(icon_button(
                    tokens,
                    IconButtonSpec::new("top-bar-settings", IconName::Settings, "设置")
                        .hit_size(34.0)
                        .icon_size(18.0)
                        .active(settings_active),
                    hover_tracker.state_for("top-bar-settings"),
                    {
                        let on_hover_icon = std::rc::Rc::clone(&on_hover_icon);
                        move |hovered, app| {
                            on_hover_icon(
                                if hovered {
                                    Some("top-bar-settings")
                                } else {
                                    None
                                },
                                app,
                            );
                        }
                    },
                    move |_, app| on_open_settings(app),
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .h_full()
                        .ml(px(6.0))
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
                ),
        )
}

fn window_button(
    tokens: &ThemeTokens,
    id: &'static str,
    icon: Icon,
    area: WindowControlArea,
    danger: bool,
) -> impl IntoElement {
    let tokens = *tokens;
    let hover_background = if danger {
        tokens.palette.danger
    } else {
        tokens.palette.surface_hover
    };
    let hover_foreground = if danger { white() } else { tokens.palette.text };

    div()
        .id(id)
        .flex_none()
        .w(px(WINDOW_BUTTON_WIDTH))
        .h(px(TOP_BAR_HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .text_color(tokens.palette.text_2)
        .hover(move |style| style.bg(hover_background).text_color(hover_foreground))
        .window_control_area(area)
        .child(icon)
}

/// 关闭按钮悬停时的白色图标。
fn white() -> Hsla {
    Hsla::from(rgba(0xFFFFFFFF))
}
