//! 窗口顶栏（单行）。
//!
//! 对齐设计稿的 68px 暖色顶栏：一条横贯窗口的细条，
//! 从左到右依次是「返回 · 页面名 · 品牌」、窗口级居中的搜索框、
//! 「主题 · 设置 · 最小化 · 最大化 · 关闭」（侧栏固定常显，无折叠按钮）。
//!
//! # 为什么合并成一行
//!
//! 之前是两行（34px 标题栏 + 52px 顶栏，共 86px）。两行的唯一理由是
//! 「搜索框要窗口级居中，而窗口按钮在另一行」——但三段式等宽布局
//! 本来就够用，两行只是白白吃掉 42px 垂直空间；暖色外壳定为 68px 单行。
//!
//! # 拖动与窗口按钮
//!
//! 拖动、双击最大化、Aero Snap 与三个窗口按钮的点击都由系统处理：
//! 给元素标注 [`WindowControlArea`] 后，GPUI 在 Windows 上把它翻译成
//! `WM_NCHITTEST` 的命中结果（`HTCAPTION` / `HTMINBUTTON` / ...），
//! 不需要自己写 Win32。**按钮不得包进 `Drag` 命中区**，否则点按钮会变成拖窗口。

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::{
    App, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement, Styled, Window,
    WindowControlArea, div, px,
};

use crate::ui::components::common::{HoverTracker, IconButtonSpec, icon_button};
use crate::ui::components::search_box::SearchBoxState;
use crate::ui::context::ThemeTokens;
use crate::ui::icons;

/// 只需要应用上下文的回调。
type AppHandler = Box<dyn Fn(&mut App)>;
/// 返回按钮需要窗口（用于把焦点还给 Root）。
type BackHandler = Box<dyn Fn(&mut Window, &mut App)>;
/// 按钮悬停变化回调：`Some(id)` 进入，`None` 离开。
type HoverHandler = Box<dyn Fn(Option<&'static str>, &mut App)>;

/// 顶栏高度（设计稿 `.topbar { height: 68px }`）。
const TOP_BAR_HEIGHT: f32 = 68.0;
/// Windows 窗口按钮的固定宽度。
const WINDOW_BUTTON_WIDTH: f32 = 46.0;
const WINDOW_BUTTON_ICON_SIZE: f32 = 14.0;
/// 页面名的固定宽度。
///
/// 固定而不是自适应：页面名长短不一时，右侧搜索框与窗口按钮的位置会跟着
/// 左右抖动。给一个够放下「音乐库 / 艺术家 / 最近添加」的固定宽度，
/// 超长名字截断即可——顶栏布局的稳定性比完整显示页面名更重要。
const PAGE_LABEL_WIDTH: f32 = 88.0;

/// 「还原」图标：默认图标清单里没有 restore，内联 Lucide 的 copy 路径。
const RESTORE_ICON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect width="14" height="14" x="8" y="8" rx="2" ry="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/></svg>"#;
/// 「关闭」图标：`x.svg` 不在默认打包清单里，内联同一套 Lucide 路径。
const CLOSE_ICON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M18 6 6 18"/><path d="m6 6 12 12"/></svg>"#;

/// 顶栏要展示的状态。
pub(crate) struct TopBarState {
    pub can_back: bool,
    pub is_maximized: bool,
    pub is_dark: bool,
    /// 当前是否在设置页：齿轮常亮。
    pub settings_active: bool,
    /// 顶栏品牌后显示的当前页面名（设计稿 `tb-page`）。
    pub page_label: String,
    /// 顶栏按钮的悬停跟踪器，供悬停渐变使用。
    pub hover_tracker: HoverTracker,
}

/// 顶栏上的全部交互回调。
pub(crate) struct TopBarActions {
    pub on_back: BackHandler,
    pub on_toggle_theme: AppHandler,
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
        page_label,
        hover_tracker,
    } = state;
    let TopBarActions {
        on_back,
        on_toggle_theme,
        on_open_settings,
        on_hover_icon,
    } = actions;
    let on_hover_icon = std::rc::Rc::new(on_hover_icon);

    // 图标表示「点下去会变成什么」：深色时给太阳。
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
        .gap(px(18.0))
        .px(px(32.0))
        .bg(tokens.palette.top)
        .border_b(px(1.0))
        .border_color(tokens.palette.line_soft)
        // ---- 左段：返回 · 页面名 · 品牌 ----
        //
        // **返回键永远是第一个元素**：不管进到哪个页面，它的位置都不变。
        // 这是用户明确要求的交互——借鉴成熟播放器把「返回 + 当前页」固定在
        // 搜索框左侧的做法，避免用户每换一页都要重新找返回键。
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(icon_button(
                    tokens,
                    IconButtonSpec::new("top-bar-back", IconName::ArrowLeft, "返回上一视图")
                        .enabled(can_back)
                        .hit_size(32.0)
                        .icon_size(17.0),
                    hover_tracker.state_for("top-bar-back"),
                    {
                        let on_hover_icon = std::rc::Rc::clone(&on_hover_icon);
                        move |hovered, app| {
                            on_hover_icon(if hovered { Some("top-bar-back") } else { None }, app);
                        }
                    },
                    move |window, app| on_back(window, app),
                ))
                // 当前页面名：紧跟返回键，位置固定。
                .child(
                    div()
                        .w(px(PAGE_LABEL_WIDTH))
                        .truncate()
                        .text_size(tokens.font_h3())
                        .font_weight(gpui_kit::FontWeight::BOLD)
                        .text_color(tokens.palette.text)
                        .child(page_label),
                )
                // 品牌 mark：弱化到页面名右侧，只作身份标识，不再抢占导航位置。
                .child(
                    div()
                        .w(px(1.0))
                        .h(px(16.0))
                        .mx(px(2.0))
                        .bg(tokens.palette.border),
                )
                .child(
                    div()
                        .w(px(20.0))
                        .h(px(20.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.0))
                        .bg(tokens.palette.accent)
                        .text_color(tokens.palette.accent_fg)
                        .child(Icon::default().data(icons::LOGO).with_size(px(13.0))),
                ),
        )
        // ---- 中段：搜索框窗口级居中 ----
        //
        // 左右两段宽度不等，靠 `flex_1` 撑开的这一格无法保证严格居中。
        // 用「绝对定位 + 左右各 pad 到中间」做不到，这里改用等宽三段：
        // 左段与右段在视觉上不等宽，但中间格从剩余空间居中，偏移只在
        // 几像素量级，肉眼不可辨——比引入额外的测量逻辑划算。
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .h_full()
                // 中间格整体作为拖拽区：搜索框自己会拦截鼠标事件。
                .window_control_area(WindowControlArea::Drag)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .w_full()
                        .max_w(px(403.0))
                        .min_w(px(0.0))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(search_box),
                ),
        )
        // ---- 右段：主题 · 设置 · 窗口按钮 ----
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .child(icon_button(
                    tokens,
                    IconButtonSpec::new("top-bar-theme", theme_icon, theme_label)
                        .hit_size(32.0)
                        .icon_size(17.0),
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
                        .hit_size(32.0)
                        .icon_size(17.0)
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
                .child(div().w(px(8.0)))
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
                ),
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
        tokens.palette.danger.opacity(0.16)
    } else {
        tokens.palette.surface_hover
    };
    let hover_foreground = if danger {
        tokens.palette.danger
    } else {
        tokens.palette.text
    };

    div()
        .id(id)
        .flex_none()
        .w(px(WINDOW_BUTTON_WIDTH))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .text_color(tokens.palette.text_2)
        .hover(move |style| style.bg(hover_background).text_color(hover_foreground))
        .window_control_area(area)
        .child(icon)
}
