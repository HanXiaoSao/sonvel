//! 搜索结果分类头部。
//!
//! 设计稿 `09-search`：搜索结果按「歌曲 / 专辑 / 艺术家 / 歌单」分组展示。
//! 当前项目搜索只有曲目列表，这里在列表上方补「专辑」与「艺术家」两组匹配项，
//! 点击后走已有的 `open_album` / `open_artist` 下钻。
//!
//! 数据源用 `UiState` 里已有的聚合结果（`albums` / `artists`），不新增查询；
//! 歌单没有真实数据源，按项目约定不放假入口。

use gpui_kit::component::{Icon, Sizable};
use gpui_kit::{
    App, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px,
};

use crate::domain::track::{AlbumEntry, ArtistEntry};
use crate::ui::context::ThemeTokens;
use crate::ui::icons;

/// 最多展示的匹配条数，避免搜索词很短时刷满屏。
const MAX_MATCHES: usize = 4;

/// 渲染搜索分类结果。没有匹配时返回空元素（不占空间）。
pub(crate) fn search_groups(
    tokens: &ThemeTokens,
    query: &str,
    albums: &[AlbumEntry],
    artists: &[ArtistEntry],
    on_album: impl Fn(String, &mut App) + 'static + Clone,
    on_artist: impl Fn(String, &mut App) + 'static + Clone,
) -> impl IntoElement {
    let tokens = *tokens;
    let query = query.trim().to_lowercase();
    let mut root = div()
        .id("search-groups")
        .w_full()
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(20.0))
        .px(px(32.0))
        .py(px(20.0));

    if query.is_empty() {
        return root;
    }

    // 专辑匹配：名称或艺人命中关键词。
    let album_hits: Vec<&AlbumEntry> = albums
        .iter()
        .filter(|entry| {
            entry.name.to_lowercase().contains(&query)
                || entry.artist.to_lowercase().contains(&query)
        })
        .take(MAX_MATCHES)
        .collect();

    if !album_hits.is_empty() {
        root = root.child(group_title(tokens, "专辑", icons::DISC));
        let mut grid = div().flex().flex_wrap().gap(px(12.0));
        for entry in album_hits {
            let name = entry.name.clone();
            let on_album = on_album.clone();
            let initial: SharedString = name.chars().next().unwrap_or('?').to_string().into();
            grid = grid.child(
                div()
                    .id(SharedString::from(format!("search-album-{name}")))
                    .w(px(180.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded(px(6.0))
                    .border(px(1.0))
                    .border_color(tokens.palette.border)
                    .cursor_pointer()
                    .hover(move |style| style.bg(tokens.palette.surface_hover))
                    .on_click(move |_, _, app| on_album(name.clone(), app))
                    .child(
                        div()
                            .w(px(36.0))
                            .h(px(36.0))
                            .flex_none()
                            .rounded(px(6.0))
                            .bg(tokens.palette.accent_soft)
                            .text_color(tokens.accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(tokens.font_h3())
                            .font_weight(FontWeight::BOLD)
                            .child(initial),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(tokens.font_small())
                                    .text_color(tokens.palette.text)
                                    .child(entry.name.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(tokens.font_micro())
                                    .text_color(tokens.palette.text_2)
                                    .child(entry.artist.clone()),
                            ),
                    ),
            );
        }
        root = root.child(grid);
    }

    // 艺术家匹配。
    let artist_hits: Vec<&ArtistEntry> = artists
        .iter()
        .filter(|entry| entry.name.to_lowercase().contains(&query))
        .take(MAX_MATCHES)
        .collect();

    if !artist_hits.is_empty() {
        root = root.child(group_title(tokens, "艺术家", icons::USER));
        let mut grid = div().flex().flex_wrap().gap(px(12.0));
        for entry in artist_hits {
            let name = entry.name.clone();
            let on_artist = on_artist.clone();
            let initial: SharedString = name.chars().next().unwrap_or('?').to_string().into();
            grid = grid.child(
                div()
                    .id(SharedString::from(format!("search-artist-{name}")))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded_full()
                    .border(px(1.0))
                    .border_color(tokens.palette.border)
                    .cursor_pointer()
                    .hover(move |style| style.bg(tokens.palette.surface_hover))
                    .on_click(move |_, _, app| on_artist(name.clone(), app))
                    .child(
                        div()
                            .w(px(32.0))
                            .h(px(32.0))
                            .flex_none()
                            .rounded_full()
                            .bg(tokens.palette.accent_soft)
                            .text_color(tokens.accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(tokens.font_small())
                            .font_weight(FontWeight::BOLD)
                            .child(initial),
                    )
                    .child(
                        div()
                            .text_size(tokens.font_small())
                            .text_color(tokens.palette.text)
                            .child(entry.name.clone()),
                    ),
            );
        }
        root = root.child(grid);
    }

    root
}

/// 分组标题：图标 + 名称，与设计稿 `.sec-title` 一致。
fn group_title(tokens: ThemeTokens, label: &'static str, icon: &'static [u8]) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .text_size(tokens.font_h2())
        .font_weight(FontWeight::BOLD)
        .text_color(tokens.palette.text)
        .child(
            Icon::default()
                .data(icon)
                .with_size(px(16.0))
                .text_color(tokens.accent),
        )
        .child(label)
}
