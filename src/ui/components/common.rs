//! 共享 UI 组件。
//!
//! 只有**确实被多处复用**的东西才放这里；只被一个 View 用的样式留在那个 View 内，
//! 避免堆出一个"看起来封装了其实没人复用"的空壳层。
//!
//! 目前只剩图标按钮：标题栏、顶栏、播放条、右面板、沉浸页五处共用。

use gpui_kit::assets::IconName;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, InteractiveElement, IntoElement, Keystroke, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::ui::context::ThemeTokens;

/// 图标按钮的构造参数。
///
/// 用 builder 而不是一长串位置参数：调用点写得出「这个按钮是干什么的」，
/// 后加参数（如禁用态、快捷键）也不会波及已有调用。
pub struct IconButtonSpec<'a> {
    id: &'static str,
    icon: IconSource,
    label: &'a str,
    shortcut: Option<&'static str>,
    enabled: bool,
    hit_size: f32,
    icon_size: f32,
}

impl<'a> IconButtonSpec<'a> {
    /// `id` 只用于事件标识，同一窗口内必须唯一。
    pub fn new(id: &'static str, icon: IconName, label: &'a str) -> Self {
        Self {
            id,
            icon: IconSource::Named(icon),
            label,
            shortcut: None,
            enabled: true,
            hit_size: 30.0,
            icon_size: 16.0,
        }
    }

    /// 用内联 SVG 数据代替资源库图标。
    ///
    /// 默认只打包了 106 个常用图标；窗口「还原」等少数缺口用内联数据补齐，
    /// 避免为了几个图标把 1800 多个资源全部塞进二进制。
    pub fn new_data(id: &'static str, data: &'static [u8], label: &'a str) -> Self {
        Self {
            id,
            icon: IconSource::Data(data),
            label,
            shortcut: None,
            enabled: true,
            hit_size: 30.0,
            icon_size: 16.0,
        }
    }

    /// 悬浮提示里追加的快捷键徽章，按 GPUI 语法书写，如 `"ctrl-b"`。
    ///
    /// 只有快捷键**确实已绑定**时才传，否则提示会骗用户。
    pub fn shortcut(mut self, shortcut: &'static str) -> Self {
        self.shortcut = Some(shortcut);
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// 命中区边长（像素）。标题栏按钮建议 32，面板内按钮 26~28。
    pub fn hit_size(mut self, hit_size: f32) -> Self {
        self.hit_size = hit_size;
        self
    }

    pub fn icon_size(mut self, icon_size: f32) -> Self {
        self.icon_size = icon_size;
        self
    }
}

/// 图标来源：资源库里的命名图标，或一段内联 SVG。
enum IconSource {
    Named(IconName),
    Data(&'static [u8]),
}

/// 通用图标按钮：矢量图标 + 悬停反馈 + 悬浮提示。
///
/// 图标颜色继承容器的 `text_color`，因此只需要传 `ThemeTokens`，不需要
/// 在组件里读全局主题；禁用态降低透明度且不响应点击。
///
/// 这是所有图标入口（侧栏折叠、播放模式、音量、播放控制）的唯一实现，
/// 不要在别处重复拼装图标 + tooltip。
pub fn icon_button(
    tokens: &ThemeTokens,
    spec: IconButtonSpec<'_>,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    let enabled = spec.enabled;
    let idle_foreground = tokens.muted_foreground;
    // 底色用前景色叠加：浅色主题变淡灰、深色主题变淡白，避免依赖各主题的 hover 色。
    let hover_background = tokens.foreground.opacity(0.10);
    let active_background = tokens.foreground.opacity(0.18);
    let active_foreground = tokens.foreground;
    let label = SharedString::from(spec.label.to_owned());
    let shortcut = spec.shortcut;

    div()
        .id(spec.id)
        .flex_none()
        .w(px(spec.hit_size))
        .h(px(spec.hit_size))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.0))
        .text_color(if enabled {
            idle_foreground
        } else {
            idle_foreground.opacity(0.35)
        })
        .when(enabled, move |this| {
            this.cursor_pointer()
                .hover(move |style| style.bg(hover_background).text_color(active_foreground))
                .active(move |style| style.bg(active_background))
                .on_click(move |_, window, app| on_click(window, app))
        })
        .tooltip(move |window, cx| {
            let mut tooltip = Tooltip::new(label.clone());
            if let Some(shortcut) = shortcut
                && let Ok(keystroke) = Keystroke::parse(shortcut)
            {
                tooltip = tooltip.key_binding(Some(Kbd::new(keystroke)));
            }
            tooltip.build(window, cx)
        })
        .child(match spec.icon {
            IconSource::Named(icon) => Icon::new(icon).with_size(px(spec.icon_size)),
            IconSource::Data(data) => Icon::default().data(data).with_size(px(spec.icon_size)),
        })
}
