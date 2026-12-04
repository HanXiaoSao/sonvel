//! 共享 UI 组件。
//!
//! 只有**确实被多处复用**的东西才放这里；只被一个 View 用的样式留在那个 View 内，
//! 避免堆出一个"看起来封装了其实没人复用"的空壳层。

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Hsla, InteractiveElement, IntoElement, Keystroke, ParentElement, Pixels, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::ui::context::ThemeTokens;

/// 顶栏 / 面板头通用的文字按钮。
///
/// 不依赖 SVG/字体图标资源；始终显示文字，并用 `tokens.hover` 给出悬停反馈。
pub fn text_button(
    id: &'static str,
    label: &'static str,
    tokens: &ThemeTokens,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    div()
        .id(id)
        .h(px(26.0))
        .min_w(px(28.0))
        .px_1()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.0))
        .border(px(1.0))
        .border_color(tokens.border)
        .bg(tokens.surface)
        .text_size(px(12.0 * tokens.font_scale))
        .text_color(tokens.foreground)
        .hover(move |style| style.bg(tokens.hover))
        .on_click(move |_, _, app| on_click(app))
        .child(label)
}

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
            hit_size: 28.0,
            icon_size: 15.0,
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
            hit_size: 28.0,
            icon_size: 15.0,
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
/// 这是后续所有图标入口（侧栏折叠、播放模式、音量、播放控制）的唯一实现，
/// 不要在别处重复拼装图标 + tooltip。
pub fn icon_button(
    tokens: &ThemeTokens,
    spec: IconButtonSpec<'_>,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    let enabled = spec.enabled;
    let idle_foreground = tokens.muted_foreground;
    let hover_background = tokens.hover;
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

/// 顶部栏 / 面板头的统一按钮。样式收敛在这里，换皮肤只改一处。
pub fn toolbar_button(
    _cx: &App,
    label: &'static str,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    Button::new(label)
        .label(label)
        .compact()
        .on_click(move |_, _, app| on_click(app))
}

pub fn panel_header(
    cx: &App,
    tokens: &ThemeTokens,
    title: &'static str,
    on_close: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let text_size = px(13.0 * tokens.font_scale);

    div()
        .h(px(40.0))
        .flex()
        .items_center()
        .justify_between()
        .px_3()
        .border_b(px(1.0))
        .border_color(tokens.border)
        .child(
            div()
                .text_size(text_size)
                .text_color(tokens.foreground)
                .child(title),
        )
        .child(toolbar_button(cx, "隐藏", on_close))
}

pub fn cover_placeholder(tokens: &ThemeTokens, size: f32) -> impl IntoElement {
    div()
        .w(px(size))
        .h(px(size))
        .flex_none()
        .bg(tokens.surface)
        .border(px(1.0))
        .border_color(tokens.border)
        .rounded(px(6.0))
        .overflow_hidden()
}

pub fn track_row(_cx: &App, tokens: ThemeTokens, height: Pixels, index: usize) -> impl IntoElement {
    let text_size = px(12.0 * tokens.font_scale);
    let muted_size = px(11.0 * tokens.font_scale);

    div()
        .h(height)
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .border_b(px(1.0))
        .border_color(tokens.border)
        .child(
            div()
                .w(px(28.0))
                .text_size(text_size)
                .text_color(tokens.muted_foreground)
                .child(index_label(index)),
        )
        .child(cover_placeholder(&tokens, 36.0))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .child(
                    div()
                        .text_size(text_size)
                        .text_color(tokens.foreground)
                        .child("曲目占位"),
                )
                .child(
                    div()
                        .text_size(muted_size)
                        .text_color(tokens.muted_foreground)
                        .child("艺人占位"),
                ),
        )
        .child(
            div()
                .w(px(140.0))
                .text_size(text_size)
                .text_color(tokens.muted_foreground)
                .child("专辑占位"),
        )
        .child(
            div()
                .w(px(44.0))
                .text_size(text_size)
                .text_color(tokens.muted_foreground)
                .child("3:45"),
        )
}

/// 行号标签。只在列表真正接上数据前使用，接真数据时由虚拟列表直接渲染序号。
fn index_label(index: usize) -> String {
    let mut label = String::with_capacity(2);
    if index < 10 {
        label.push('0');
    }
    label.push_str(&index.to_string());
    label
}

/// 窗口四周的内侧柔和暗边。
///
/// 客户区铺满窗口后没有系统阴影可借，窗口看起来像「贴」在桌面上。
/// 这里在最外圈叠几层透明度递减的 1px 线，用极低的代价换回一点厚度感；
/// 不引入窗口透明，避免合成开销与阴影区点击穿透的问题。
///
/// 覆盖层不带 `id` 与事件，不参与命中测试，不会挡住下面的按钮。
pub fn window_edge_shadow(tokens: &ThemeTokens) -> impl IntoElement {
    const THICKNESS: usize = 6;

    let base = tokens.shadow;
    let line = move |index: usize| Hsla {
        a: base.a * (THICKNESS - index) as f32 / (THICKNESS as f32 * 1.7),
        ..base
    };

    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .flex()
                .flex_col()
                .children((0..THICKNESS).map(move |i| div().h(px(1.0)).w_full().bg(line(i)))),
        )
        .child(
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .flex()
                .flex_col()
                .children(
                    (0..THICKNESS)
                        .rev()
                        .map(move |i| div().h(px(1.0)).w_full().bg(line(i))),
                ),
        )
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .bottom_0()
                .flex()
                .children((0..THICKNESS).map(move |i| div().w(px(1.0)).h_full().bg(line(i)))),
        )
        .child(
            div()
                .absolute()
                .top_0()
                .right_0()
                .bottom_0()
                .flex()
                .children(
                    (0..THICKNESS)
                        .rev()
                        .map(move |i| div().w(px(1.0)).h_full().bg(line(i))),
                ),
        )
}
