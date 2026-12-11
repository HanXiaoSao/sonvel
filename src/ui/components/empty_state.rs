//! 空状态。
//!
//! 设计稿 `.empty`：56px 圆形图标底 + H2 标题 + Small 说明，居中，`padding 48 24`。
//! 之前曲库列表、专辑页、歌手页各写一套，字号与留白都不一样；这里收成一个函数，
//! 改规格只改一处。
//!
//! # 为什么图标放在圆形底上
//!
//! 空状态没有内容，只剩文字会显得"页面坏了"。一个中性色的圆形图标既表明
//! 「这里是空的、不是没加载」，又不会像插画那样抢注意力。

use gpui_kit::component::{Icon, Sizable};
use gpui_kit::{IntoElement, ParentElement, Styled, div, px};

use crate::ui::context::ThemeTokens;
use crate::ui::icons;

/// 圆形图标底的边长（设计稿 `.empty .ring { width:56px }`）。
const RING_SIZE: f32 = 56.0;
/// 图标在圆内的尺寸。
const ICON_SIZE: f32 = 22.0;

/// 渲染一个空状态。
///
/// - `title`：主标题，H2 字号加粗。
/// - `description`：一行说明，Small 字号、次级色。
/// - `icon`：圆形底上的图标；传 `None` 时只显示文字（例如「正在加载」这种瞬态）。
pub(crate) fn empty_state(
    tokens: &ThemeTokens,
    icon: Option<&'static [u8]>,
    title: &str,
    description: &str,
) -> impl IntoElement {
    let tokens = *tokens;

    div()
        .flex_1()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(12.0))
        .px(px(24.0))
        .py(px(48.0))
        // `children` 接受 Option：没有图标时整块不占位。
        .children(icon.map(|data| {
            div()
                .w(px(RING_SIZE))
                .h(px(RING_SIZE))
                .flex_none()
                .rounded_full()
                .bg(tokens.palette.surface_2)
                .text_color(tokens.palette.text_3)
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::default().data(data).with_size(px(ICON_SIZE)))
        }))
        .child(
            div()
                .text_size(tokens.font_h2())
                .font_weight(gpui_kit::FontWeight::BOLD)
                .text_color(tokens.palette.text)
                .child(title.to_owned()),
        )
        .child(
            div()
                .max_w(px(340.0))
                .text_size(tokens.font_small())
                .text_color(tokens.palette.text_2)
                .child(description.to_owned()),
        )
}

/// 曲库列表的空状态：按「加载中 / 曲库为空 / 搜索无结果」三种语义选文案。
pub(crate) fn library_empty_state(
    tokens: &ThemeTokens,
    is_loading: bool,
    search_query: &str,
) -> impl IntoElement {
    if is_loading {
        return empty_state(tokens, None, "正在加载曲库…", "正在读取已索引的音乐。")
            .into_any_element();
    }
    if search_query.trim().is_empty() {
        return empty_state(
            tokens,
            Some(icons::MUSIC),
            "音乐库为空",
            "请前往左侧栏的【设置】扫描本地音乐。",
        )
        .into_any_element();
    }
    empty_state(
        tokens,
        Some(icons::SEARCH),
        &format!("未找到「{search_query}」相关的内容"),
        "换个关键词，或检查是否已扫描该目录。",
    )
    .into_any_element()
}
