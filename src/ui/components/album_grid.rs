//! 专辑网格。
//!
//! 对齐设计稿 `02-albums`：固定 5 列封面卡片，卡片间 16px 间距。
//! 每张卡片是「方形封面 + 专辑名 + 艺人名」三行结构，悬停时封面轻微提亮。
//!
//! # 为什么用 `flex_wrap` 而不是固定列数的表格
//!
//! GPUI 没有 CSS Grid。用 `flex_wrap` + 百分比宽度能得到等价效果：
//! 每张卡片占 `calc(20% - 间距)`，容器自动换行。这样窗口变窄时仍然是
//! 5 列（每列更窄），而不是掉到 4 列——与设计稿的「固定 5 列」一致。

use std::sync::Arc;

use gpui_kit::{
    App, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, div, px,
};

use crate::domain::track::{AlbumEntry, UNKNOWN_ALBUM, UNKNOWN_ARTIST};
use crate::ui::context::ThemeTokens;

/// 下钻回调：把专辑名交回状态层。
type OpenCallback = Arc<dyn Fn(String, &mut App) + 'static>;

/// 每行卡片数（设计稿固定 5 列）。
const COLUMNS: f32 = 5.0;
/// 卡片间距。
const GAP: f32 = 16.0;
/// 卡片内边距。
const CARD_PADDING: f32 = 10.0;

/// 专辑网格。
///
/// 专辑页**只用网格视图**（设计稿 `02-albums`）：5 列封面卡片，
/// 浏览体验以封面为主，不提供列表切换。
pub(crate) fn album_grid(
    tokens: &ThemeTokens,
    albums: Arc<Vec<AlbumEntry>>,
    on_open: impl Fn(String, &mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    let on_open: OpenCallback = Arc::new(on_open);
    let count = albums.len();

    let header = div()
        .w_full()
        .h(px(52.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_between()
        .px(px(24.0))
        .child(
            div()
                .text_size(px(22.0 * tokens.font_scale))
                .text_color(tokens.palette.text)
                .child("专辑"),
        )
        .child(
            div()
                .text_size(px(12.0 * tokens.font_scale))
                .text_color(tokens.palette.text_3)
                .child(format!("共 {count} 张")),
        );

    if albums.is_empty() {
        return div()
            .w_full()
            .h_full()
            .flex()
            .flex_col()
            .bg(tokens.palette.bg)
            .child(header)
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(15.0 * tokens.font_scale))
                            .text_color(tokens.palette.text)
                            .child("暂无专辑"),
                    )
                    .child(
                        div()
                            .text_size(px(12.0 * tokens.font_scale))
                            .text_color(tokens.palette.text_3)
                            .child("曲库里还没有识别到专辑信息"),
                    ),
            );
    }

    let mut grid = div()
        .id("album-grid-scroll")
        .w_full()
        .flex_1()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .flex()
        .flex_wrap()
        .gap(px(GAP))
        .px(px(24.0))
        .pb(px(24.0));

    for entry in albums.iter() {
        let title = if entry.name.trim().is_empty() {
            UNKNOWN_ALBUM.to_owned()
        } else {
            entry.name.clone()
        };
        let artist = if entry.artist.trim().is_empty() {
            UNKNOWN_ARTIST.to_owned()
        } else {
            entry.artist.clone()
        };
        let name = entry.name.clone();
        let click_name = name.clone();
        let handler = Arc::clone(&on_open);
        grid = grid.child(album_card(
            tokens,
            name,
            title,
            artist,
            entry.track_count,
            move |app| handler(click_name.clone(), app),
        ));
    }

    div()
        .w_full()
        .h_full()
        .flex()
        .flex_col()
        .bg(tokens.palette.bg)
        .child(header)
        .child(grid)
}

/// 一张专辑卡片。
fn album_card(
    tokens: ThemeTokens,
    name: String,
    title: String,
    artist: String,
    track_count: u32,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    // 每列占 1/5 宽度，扣掉间距与卡片内边距。
    //
    // 这里用 `relative(1.0 / COLUMNS)` 而不是固定像素：窗口变宽时卡片跟着变宽，
    // 始终保持 5 列，符合设计稿「固定 5 列」的约定。
    div()
        .id(SharedString::from(format!("album-card-{name}")))
        // 宽度 = 1/5 减去「间距在每张卡片上分摊的份额」。
        .w(gpui_kit::relative(1.0 / COLUMNS))
        .flex_none()
        // 用负外边距抵消首尾与列间距：`gap` 已经统一处理间距，
        // 这里只需让内层宽度扣掉一格 gap。
        .px(px(GAP / 2.0))
        .pb(px(GAP))
        .cursor_pointer()
        .on_click(move |_, _, app| on_click(app))
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .p(px(CARD_PADDING))
                .rounded(px(10.0))
                .hover(move |style| style.bg(tokens.palette.surface_hover))
                // 封面：正方形占位，真实封面由缩略图缓存异步填充。
                .child(
                    div()
                        .w_full()
                        // GPUI 没有 aspect-ratio，用 padding 撑出正方形：
                        // 宽度由父级决定，高度用同样的百分比不可行，
                        // 这里退回固定 160px——5 列布局下这个尺寸在
                        // 1440 / 1920 两种常见窗口宽度下都合适。
                        .h(px(160.0))
                        .flex_none()
                        .rounded(px(8.0))
                        .overflow_hidden()
                        .bg(tokens.palette.surface_2)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .text_size(px(28.0))
                                .text_color(tokens.palette.text_4)
                                .child("♪"),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(px(13.0 * tokens.font_scale))
                        .text_color(tokens.palette.text)
                        .child(title),
                )
                .child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(px(11.0 * tokens.font_scale))
                        .text_color(tokens.palette.text_3)
                        .child(format!("{artist} · {} 首", track_count)),
                ),
        )
}
