//! 专辑 / 艺术家网格。
//!
//! 严格对齐设计稿 `02-albums`：
//!
//! ```css
//! .grid--5     { grid-template-columns:repeat(5,minmax(0,1fr)); }
//! .album-card  { display:flex; flex-direction:column; gap:12px;
//!                padding:8px; border-radius:14px; }
//! .album-card .t { font-size:14px; font-weight:600; }
//! .album-card .a { font-size:13px; color:text-2; margin-top:1px; }
//! ```
//!
//! # 封面来源
//!
//! 专辑与歌手本身都没有图片，封面存在各自曲目的内嵌图里。组合根先用
//! `ThumbnailStore::cover_for` 按组内 `MIN(id)` 取好封面实体，再按顺序传进来
//! （`covers[i]` 对应 `albums[i]`）。这样网格函数是纯渲染，不碰解码管线。

use std::sync::Arc;

use gpui_kit::{
    App, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px,
};

use crate::domain::track::{AlbumEntry, ArtistEntry, UNKNOWN_ALBUM, UNKNOWN_ARTIST};
use crate::ui::components::thumbnail::Thumbnail;
use crate::ui::context::ThemeTokens;
use crate::ui::icons;

/// 每行卡片数（设计稿 `.grid--5`）。
const COLUMNS: f32 = 5.0;
/// 卡片间距。设计稿 `.grid` gap 是 24。
const GAP: f32 = 24.0;
/// 卡片内边距（`.album-card { padding:8px }`）。
const CARD_PADDING: f32 = 8.0;
/// 卡片圆角（`.album-card { border-radius:14px }`）。
const CARD_RADIUS: f32 = 14.0;
/// 封面高度。GPUI 没有 aspect-ratio，固定高度在 5 列下比例接近正方形。
const COVER_HEIGHT: f32 = 170.0;
/// 页面左右留白（设计稿 `.pad` 32px）。
const PAGE_PAD: f32 = 32.0;

/// 下钻回调。
type OpenCallback = Arc<dyn Fn(String, &mut App) + 'static>;

/// 卡片类型：决定封面形状。
#[derive(Clone, Copy, PartialEq, Eq)]
enum GridKind {
    Album,
    Artist,
}

/// 专辑网格。
pub(crate) fn album_grid(
    tokens: &ThemeTokens,
    albums: Arc<Vec<AlbumEntry>>,
    covers: Vec<Option<Entity<Thumbnail>>>,
    on_open: impl Fn(String, &mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    let on_open: OpenCallback = Arc::new(on_open);
    let count = albums.len();
    let header = page_header(tokens, "专辑", format!("共 {count} 张"));

    if albums.is_empty() {
        return empty_page(
            tokens,
            header,
            "暂无专辑",
            "曲库里还没有识别到专辑信息。",
            icons::DISC,
        );
    }

    let mut grid = grid_container("album-grid-scroll");
    for (index, entry) in albums.iter().enumerate() {
        let title = if entry.name.trim().is_empty() {
            UNKNOWN_ALBUM.to_owned()
        } else {
            entry.name.clone()
        };
        let subtitle = if entry.artist.trim().is_empty() {
            UNKNOWN_ARTIST.to_owned()
        } else {
            format!("{} · {} 首", entry.artist, entry.track_count)
        };
        let cover = covers.get(index).cloned().flatten();
        let click_name = entry.name.clone();
        let handler = Arc::clone(&on_open);
        grid = grid.child(grid_card(
            tokens,
            entry.name.clone(),
            title,
            subtitle,
            cover,
            GridKind::Album,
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

/// 艺术家网格（卡片形式与专辑一致，封面为圆形）。
pub(crate) fn artist_grid(
    tokens: &ThemeTokens,
    artists: Arc<Vec<ArtistEntry>>,
    covers: Vec<Option<Entity<Thumbnail>>>,
    on_open: impl Fn(String, &mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    let on_open: OpenCallback = Arc::new(on_open);
    let count = artists.len();
    let header = page_header(tokens, "艺术家", format!("共 {count} 位"));

    if artists.is_empty() {
        return empty_page(
            tokens,
            header,
            "暂无艺术家",
            "曲库里还没有识别到艺术家信息。",
            icons::USER,
        );
    }

    let mut grid = grid_container("artist-grid-scroll");
    for (index, entry) in artists.iter().enumerate() {
        let cover = covers.get(index).cloned().flatten();
        let click_name = entry.name.clone();
        let handler = Arc::clone(&on_open);
        grid = grid.child(grid_card(
            tokens,
            entry.name.clone(),
            entry.name.clone(),
            format!("{} 首曲目", entry.track_count),
            cover,
            GridKind::Artist,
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

/// 5 列卡片网格容器。
fn grid_container(id: &'static str) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .w_full()
        .flex_1()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .flex()
        .flex_wrap()
        .gap(px(GAP))
        .px(px(PAGE_PAD))
        .pb(px(PAGE_PAD))
}

/// 空状态页：保留页头，下面接统一空状态。
fn empty_page(
    tokens: ThemeTokens,
    header: impl IntoElement,
    title: &'static str,
    description: &'static str,
    icon: &'static [u8],
) -> gpui_kit::Div {
    div()
        .w_full()
        .h_full()
        .flex()
        .flex_col()
        .bg(tokens.palette.bg)
        .child(header)
        .child(crate::ui::components::empty_state::empty_state(
            &tokens,
            Some(icon),
            title,
            description,
        ))
}

/// 设计稿 `.page-head`：标题 28px/700，右侧副标题 13px。
fn page_header(tokens: ThemeTokens, title: &'static str, sub: String) -> impl IntoElement {
    div()
        .w_full()
        .flex_none()
        .flex()
        .items_end()
        .justify_between()
        .px(px(PAGE_PAD))
        .pt(px(24.0))
        .pb(px(20.0))
        .child(
            div()
                .text_size(tokens.font_display())
                .font_weight(FontWeight::BOLD)
                .text_color(tokens.palette.text)
                .child(title),
        )
        .child(
            div()
                .text_size(tokens.font_small())
                .text_color(tokens.palette.text_2)
                .child(sub),
        )
}

/// 一张网格卡片（专辑 / 歌手共用）。
fn grid_card(
    tokens: ThemeTokens,
    id: String,
    title: String,
    subtitle: String,
    cover: Option<Entity<Thumbnail>>,
    kind: GridKind,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let is_artist = kind == GridKind::Artist;
    let initial: SharedString = title.chars().next().unwrap_or('?').to_string().into();
    let cover_radius = if is_artist { 999.0 } else { 10.0 };

    div()
        .id(SharedString::from(format!("grid-card-{id}")))
        // 每列 1/5 宽：窗口变宽卡片跟着变宽，始终保持 5 列（设计稿 `.grid--5`）。
        .w(gpui_kit::relative(1.0 / COLUMNS))
        .flex_none()
        // 左右各让出半格间距，抵消 `gap` 在行首尾留下的空档。
        .px(px(GAP / 2.0))
        .cursor_pointer()
        .on_click(move |_, _, app| on_click(app))
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .p(px(CARD_PADDING))
                .rounded(px(CARD_RADIUS))
                .hover(move |style| style.bg(tokens.palette.surface_hover))
                // 封面：专辑方形、歌手圆形。
                .child(
                    div()
                        .w_full()
                        .h(px(COVER_HEIGHT))
                        .flex_none()
                        .rounded(px(cover_radius))
                        .overflow_hidden()
                        .bg(tokens.palette.surface_2)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(match cover {
                            // 有封面来源：直接渲染解码后的图片。
                            Some(entity) => entity.into_any_element(),
                            // 该曲目没有内嵌封面：用首字色块，比空白更有信息量。
                            None => div()
                                .text_size(tokens.font_display())
                                .font_weight(FontWeight::BOLD)
                                .text_color(tokens.accent)
                                .child(initial)
                                .into_any_element(),
                        }),
                )
                .child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(tokens.font_body())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.palette.text)
                        .child(title),
                )
                .child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(tokens.font_small())
                        .text_color(tokens.palette.text_2)
                        .child(subtitle),
                ),
        )
}
