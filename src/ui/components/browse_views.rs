//! 流派与文件夹浏览页（AppUI v1）。
//!
//! 两个页面独立于曲目列表：流派用渐变语义色卡片网格，文件夹用面板行列表；
//! 点击卡片 / 行进入对应的曲目列表（由 `UiState::open_genre` / `open_folder`）。
//! 数据来自 `LibraryService::genres()` / `folders()`，这里只做排版与回调。

use std::rc::Rc;

use gpui_kit::component::Sizable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px, relative,
};

use crate::domain::track::{FolderEntry, GenreEntry};
use crate::ui::components::empty_state::empty_state;
use crate::ui::context::ThemeTokens;
use crate::ui::format::format_count;
use crate::ui::icons;

pub(crate) fn page_head(
    tokens: &ThemeTokens,
    eyebrow: &'static str,
    title: &'static str,
    subtitle: String,
) -> impl IntoElement {
    let _ = (tokens, eyebrow, title, subtitle);
    div()
}

fn genre_tone(tokens: &ThemeTokens, index: usize) -> Hsla {
    match index % 5 {
        0 => tokens.palette.accent,
        1 => tokens.palette.blue,
        2 => tokens.palette.coral,
        3 => tokens.palette.violet,
        _ => tokens.palette.gold,
    }
}

/// 流派页：标题 + 三列渐变语义色卡片。
pub(crate) fn genre_page(
    tokens: &ThemeTokens,
    genres: &[GenreEntry],
    on_open: impl Fn(String, &mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    let on_open = Rc::new(on_open);
    let total: u32 = genres.iter().map(|genre| genre.track_count).sum();
    let mut body = div().w_full().flex().flex_col();

    if genres.is_empty() {
        body = body.child(empty_state(
            &tokens,
            Some(icons::GENRE),
            "还没有流派信息",
            "扫描曲库后，带风格标签的歌曲会自动归类。",
        ));
    } else {
        let mut grid = div().w_full().flex().flex_wrap().gap(px(12.0));
        for (index, genre) in genres.iter().enumerate() {
            let tone = genre_tone(&tokens, index);
            let handler = Rc::clone(&on_open);
            let name = genre.name.clone();
            let glyph = genre.name.chars().next().unwrap_or('音').to_string();
            let meta = format!(
                "{} 首 · {} 位艺人",
                format_count(u64::from(genre.track_count)),
                format_count(u64::from(genre.artist_count))
            );
            grid = grid.child(
                div()
                    .id(SharedString::from(format!("genre-card-{}", genre.name)))
                    .relative()
                    .w(relative(0.32))
                    .min_w(px(210.0))
                    .h(px(112.0))
                    .flex_none()
                    .overflow_hidden()
                    .rounded(px(18.0))
                    .border(px(1.0))
                    .border_color(tone.opacity(0.30))
                    .bg(tone.opacity(0.14))
                    .p(px(18.0))
                    .flex()
                    .flex_col()
                    .justify_between()
                    .cursor_pointer()
                    .hover(move |style| {
                        style.bg(tone.opacity(0.22)).border_color(tone.opacity(0.5))
                    })
                    .on_click(move |_, _, app| handler(name.clone(), app))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .text_size(tokens.font_h2())
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(tokens.palette.text)
                                    .child(genre.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(tokens.font_caption())
                                    .text_color(tokens.palette.text_2)
                                    .child(meta),
                            ),
                    )
                    .child(
                        div()
                            .absolute()
                            .right(px(14.0))
                            .bottom(px(-12.0))
                            .text_size(px(84.0))
                            .font_weight(FontWeight::BOLD)
                            .italic()
                            .text_color(tone.opacity(0.30))
                            .child(glyph),
                    ),
            );
        }
        body = body.child(div().w_full().px(px(32.0)).pb(px(32.0)).child(grid));
    }

    div()
        .w_full()
        .h_full()
        .flex()
        .flex_col()
        .bg(tokens.palette.bg)
        .child(page_head(
            &tokens,
            "GENRES · 流派",
            "流派",
            format!(
                "{} 个流派 · {} 首歌曲 · 按曲库标签自动聚合",
                format_count(genres.len() as u64),
                format_count(u64::from(total))
            ),
        ))
        .child(div().flex_1().min_h(px(0.0)).child(body))
}

fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let value = bytes as f64;
    if value >= GB {
        format!("{:.1} GB", value / GB)
    } else if value >= MB {
        format!("{:.1} MB", value / MB)
    } else if value >= KB {
        format!("{:.0} KB", value / KB)
    } else {
        format!("{bytes} B")
    }
}

fn folder_leaf(path: &str) -> &str {
    path.rsplit(['\\', '/'])
        .find(|part| !part.is_empty())
        .unwrap_or(path)
}

/// 文件夹页：标题 + 目录列表（名称 / 路径 / 曲目数 / 大小）。
pub(crate) fn folder_page(
    tokens: &ThemeTokens,
    folders: &[FolderEntry],
    on_open: impl Fn(String, &mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    let on_open = Rc::new(on_open);
    let mut body = div().w_full().flex().flex_col();

    if folders.is_empty() {
        body = body.child(empty_state(
            &tokens,
            Some(icons::FOLDER),
            "还没有文件夹信息",
            "在设置里添加音乐目录并扫描后，这里会按目录聚合。",
        ));
    } else {
        let mut list = div()
            .w_full()
            .flex()
            .flex_col()
            .rounded(px(18.0))
            .border(px(1.0))
            .border_color(tokens.palette.border)
            .bg(tokens.palette.surface)
            .overflow_hidden();
        for (index, folder) in folders.iter().enumerate() {
            let handler = Rc::clone(&on_open);
            let path = folder.path.clone();
            let leaf = folder_leaf(&folder.path).to_owned();
            let icon_color = match index % 4 {
                0 => tokens.palette.accent,
                1 => tokens.palette.blue,
                2 => tokens.palette.coral,
                _ => tokens.palette.violet,
            };
            let meta = format!(
                "{} 首歌曲 · {}",
                format_count(u64::from(folder.track_count)),
                format_bytes(folder.total_bytes)
            );
            list = list.child(
                div()
                    .id(SharedString::from(format!("folder-row-{}", folder.path)))
                    .w_full()
                    .h(px(68.0))
                    .flex()
                    .items_center()
                    .gap(px(14.0))
                    .px(px(16.0))
                    .when(index > 0, |this| {
                        this.border_t(px(1.0))
                            .border_color(tokens.palette.line_soft)
                    })
                    .cursor_pointer()
                    .hover(move |style| style.bg(tokens.palette.surface_hover))
                    .on_click(move |_, _, app| handler(path.clone(), app))
                    .child(
                        div()
                            .w(px(40.0))
                            .h(px(40.0))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(11.0))
                            .bg(icon_color.opacity(0.12))
                            .text_color(icon_color)
                            .child(
                                gpui_kit::component::Icon::default()
                                    .data(icons::FOLDER)
                                    .with_size(px(18.0)),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(tokens.font_body())
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tokens.palette.text)
                                    .child(leaf),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(tokens.font_caption())
                                    .text_color(tokens.palette.text_3)
                                    .when_some(tokens.font_mono, |this, mono| {
                                        this.font_family(mono)
                                    })
                                    .child(folder.path.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(tokens.font_caption())
                            .text_color(tokens.palette.text_2)
                            .child(meta),
                    ),
            );
        }
        body = body.child(div().w_full().px(px(32.0)).pb(px(32.0)).child(list));
    }

    div()
        .w_full()
        .h_full()
        .flex()
        .flex_col()
        .bg(tokens.palette.bg)
        .child(page_head(
            &tokens,
            "FOLDERS · 文件夹",
            "文件夹",
            format!(
                "{} 个目录 · 按曲库文件所在文件夹聚合",
                format_count(folders.len() as u64)
            ),
        ))
        .child(div().flex_1().min_h(px(0.0)).child(body))
}

/// 资料库统一页头（原型 `.page-head`）：Library · 资料库 / 资料库 / 统计 + 导入文件夹 + 重新扫描。
#[allow(clippy::too_many_arguments)]
pub(crate) fn library_page_head(
    tokens: &ThemeTokens,
    total_tracks: u64,
    album_count: usize,
    artist_count: usize,
    folder_count: usize,
    on_import: impl Fn(&mut App) + 'static,
    on_scan: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    let subtitle = format!(
        "{} 首歌曲 · {} 张专辑 · {} 位艺人 · {} 个文件夹",
        format_count(total_tracks),
        format_count(album_count as u64),
        format_count(artist_count as u64),
        format_count(folder_count as u64)
    );
    let primary = div()
        .id("library-rescan")
        .h(px(36.0))
        .px(px(15.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .rounded(px(11.0))
        .bg(tokens.palette.accent)
        .text_color(tokens.palette.accent_fg)
        .text_size(tokens.font_small())
        .font_weight(FontWeight::SEMIBOLD)
        .cursor_pointer()
        .hover(move |style| style.bg(tokens.palette.accent.opacity(0.88)))
        .on_click(move |_, _, app| on_scan(app))
        .child(
            gpui_kit::component::Icon::default()
                .data(icons::REFRESH)
                .with_size(px(15.0)),
        )
        .child("重新扫描");
    let secondary = div()
        .id("library-import-folder")
        .h(px(36.0))
        .px(px(15.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .rounded(px(11.0))
        .border(px(1.0))
        .border_color(tokens.palette.border)
        .bg(tokens.palette.surface_2)
        .text_color(tokens.palette.text)
        .text_size(tokens.font_small())
        .font_weight(FontWeight::SEMIBOLD)
        .cursor_pointer()
        .hover(move |style| style.bg(tokens.palette.surface_3))
        .on_click(move |_, _, app| on_import(app))
        .child(
            gpui_kit::component::Icon::default()
                .data(icons::FOLDER)
                .with_size(px(15.0)),
        )
        .child("导入文件夹");
    div()
        .w_full()
        .flex_none()
        .flex()
        .items_end()
        .justify_between()
        .gap(px(20.0))
        .px(px(32.0))
        .pt(px(26.0))
        .pb(px(16.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(5.0))
                .min_w(px(0.0))
                .child(
                    div()
                        .text_size(tokens.font_micro())
                        .font_weight(FontWeight::BOLD)
                        .text_color(tokens.palette.accent)
                        .child("Library · 资料库"),
                )
                .child(
                    div()
                        .text_size(tokens.font_page_title())
                        .font_weight(FontWeight::BOLD)
                        .text_color(tokens.palette.text)
                        .child("资料库"),
                )
                .child(
                    div()
                        .text_size(tokens.font_caption())
                        .text_color(tokens.palette.text_2)
                        .child(subtitle),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(secondary)
                .child(primary),
        )
}

/// 资料库四视图标签（专辑 / 歌手 / 流派 / 文件夹），位于统一页头下方。
/// 选中项使用  底与主文字，与 AppUI v1 分段控件一致。
pub(crate) fn library_tabs(
    tokens: &ThemeTokens,
    selected: crate::ui::state::SidebarItem,
    on_select: impl Fn(crate::ui::state::SidebarItem, &mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    let on_select = Rc::new(on_select);
    let items = [
        (crate::ui::state::SidebarItem::Albums, "专辑", icons::DISC),
        (crate::ui::state::SidebarItem::Artists, "歌手", icons::USER),
        (crate::ui::state::SidebarItem::Genres, "流派", icons::GENRE),
        (
            crate::ui::state::SidebarItem::Folders,
            "文件夹",
            icons::FOLDER,
        ),
    ];
    let mut segmented = div()
        .flex()
        .items_center()
        .gap(px(2.0))
        .p(px(3.0))
        .rounded(px(11.0))
        .border(px(1.0))
        .border_color(tokens.palette.border)
        .bg(tokens.palette.surface_2);
    for (item, label, icon) in items {
        let active = selected == item;
        let handler = Rc::clone(&on_select);
        segmented = segmented.child(
            div()
                .id(SharedString::from(format!("library-tab-{label}")))
                .h(px(32.0))
                .px(px(14.0))
                .flex()
                .items_center()
                .gap(px(6.0))
                .rounded(px(8.0))
                .text_size(tokens.font_small())
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if active {
                    tokens.palette.text
                } else {
                    tokens.palette.text_2
                })
                .when(active, |this| this.bg(tokens.palette.surface_3))
                .when(!active, |this| {
                    this.hover(move |style| {
                        style
                            .bg(tokens.palette.surface_hover)
                            .text_color(tokens.palette.text)
                    })
                })
                .cursor_pointer()
                .on_click(move |_, _, app| handler(item, app))
                .child(
                    gpui_kit::component::Icon::default()
                        .data(icon)
                        .with_size(px(15.0)),
                )
                .child(label),
        );
    }
    div()
        .w_full()
        .flex_none()
        .px(px(32.0))
        .pt(px(18.0))
        .pb(px(2.0))
        .child(segmented)
}
