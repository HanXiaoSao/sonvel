//! 共享 UI 组件。
//!
//! 只有**确实被多处复用**的东西才放这里；只被一个 View 用的样式留在那个 View 内，
//! 避免堆出一个"看起来封装了其实没人复用"的空壳层。

use gpui_kit::component::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::{App, IntoElement, ParentElement, Pixels, Styled, Window, div, px};

use crate::ui::context::ThemeTokens;

/// 顶栏 / 面板头通用的紧凑图标按钮。
pub fn icon_button(
    id: &'static str,
    icon: IconName,
    tooltip: &'static str,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    Button::new(id)
        .icon(icon)
        .compact()
        .ghost()
        .tooltip(tooltip)
        .on_click(move |_, _, app| on_click(app))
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

pub(crate) fn toolbar_button_with_window(
    label: &'static str,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    Button::new(label)
        .label(label)
        .compact()
        .on_click(move |_, window, app| on_click(window, app))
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
