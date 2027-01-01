//! 首页顶部：编辑精选 Hero + 最近添加专辑（AppUI v1）。
//!
//! 纯渲染组件：专辑聚合与封面 Entity 由组合根传入，点击回调回到 `UiState`。
//! 目标只有「发现音乐」首页使用；搜索 / 下载钻 / 收藏页不渲染这段内容。

use std::sync::Arc;

use gpui_kit::component::Sizable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, div, linear_color_stop, linear_gradient, px,
    relative, rgba,
};

use crate::domain::track::AlbumEntry;
use crate::ui::components::thumbnail::Thumbnail;
use crate::ui::context::ThemeTokens;
use crate::ui::format::format_count;
use crate::ui::icons;

type ActionCallback = Arc<dyn Fn(&mut App) + 'static>;
type OpenAlbumCallback = Arc<dyn Fn(String, &mut App) + 'static>;

fn cover_box(
    cover: Option<Entity<Thumbnail>>,
    size: f32,
    radius: f32,
    fallback: &str,
) -> AnyElement {
    div()
        .w(px(size))
        .h(px(size))
        .flex_none()
        .rounded(px(radius))
        .overflow_hidden()
        .bg(rgba(0xFFFFFFFF).opacity(0.12))
        .flex()
        .items_center()
        .justify_center()
        .child(match cover {
            Some(entity) => entity.into_any_element(),
            None => div()
                .text_size(px(size * 0.34))
                .font_weight(FontWeight::BOLD)
                .text_color(rgba(0xFFFFFFFF).opacity(0.7))
                .child(fallback.to_owned())
                .into_any_element(),
        })
        .into_any_element()
}

fn hero_button(
    id: &'static str,
    label: &'static str,
    icon: &'static [u8],
    primary: bool,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let base = div()
        .id(id)
        .h(px(36.0))
        .px(px(15.0))
        .rounded(px(11.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .text_size(px(13.0))
        .font_weight(FontWeight::SEMIBOLD)
        .cursor_pointer()
        .on_click(move |_, _, app| on_click(app))
        .child(
            gpui_kit::component::Icon::default()
                .data(icon)
                .with_size(px(15.0)),
        )
        .child(label);
    if primary {
        base.bg(rgba(0xD6F26BFF))
            .text_color(rgba(0x13180AFF))
            .hover(|style| style.bg(rgba(0xE2F88BFF)))
    } else {
        base.bg(rgba(0xFFFFFF1F))
            .text_color(rgba(0xFFFFFFFF))
            .border(px(1.0))
            .border_color(rgba(0xFFFFFF29))
            .hover(|style| style.bg(rgba(0xFFFFFF33)))
    }
}

/// 首页顶部：Hero + 最近添加。
#[allow(clippy::too_many_arguments)]
pub(crate) fn home_leading(
    tokens: &ThemeTokens,
    total_tracks: u64,
    recent_albums: &[AlbumEntry],
    recent_covers: &[Option<Entity<Thumbnail>>],
    show_hero: bool,
    show_recent: bool,
    on_play_all: impl Fn(&mut App) + 'static,
    on_shuffle: impl Fn(&mut App) + 'static,
    on_view_all_albums: impl Fn(&mut App) + 'static,
    on_open_album: impl Fn(String, &mut App) + 'static,
) -> AnyElement {
    let tokens = *tokens;
    let on_play_all: ActionCallback = Arc::new(on_play_all);
    let on_shuffle: ActionCallback = Arc::new(on_shuffle);
    let on_view_all_albums: ActionCallback = Arc::new(on_view_all_albums);
    let on_open_album: OpenAlbumCallback = Arc::new(on_open_album);

    // ---- Hero ----
    let hero_covers: Vec<AnyElement> = recent_albums
        .iter()
        .take(3)
        .enumerate()
        .map(|(index, album)| {
            let cover = recent_covers.get(index).cloned().flatten();
            div()
                .relative()
                .when(index > 0, |this| this.ml(px(-38.0)))
                .when(index == 1, |this| this.top(px(-10.0)))
                .when(index == 2, |this| this.ml(px(-38.0)).top(px(4.0)))
                .child(cover_box(
                    cover,
                    150.0,
                    18.0,
                    &album.name.chars().take(1).collect::<String>(),
                ))
                .into_any_element()
        })
        .collect();

    let hero = div()
        .w_full()
        .h(px(236.0))
        .flex_none()
        .relative()
        .overflow_hidden()
        .rounded(px(24.0))
        .border(px(1.0))
        .border_color(rgba(0xFFFFFF14))
        .bg(linear_gradient(
            118.0,
            linear_color_stop(rgba(0x2C1626FF), 0.0),
            linear_color_stop(rgba(0x0F1116FF), 1.0),
        ))
        // 原型三颗光晕球：右上一颗珊瑚、右下偏左一颗紫、顶部中间一颗白色微光。
        .child(
            div()
                .absolute()
                .right(px(64.0))
                .top(px(-128.0))
                .size(px(240.0))
                .rounded_full()
                .bg(rgba(0xFF8A5B57)),
        )
        .child(
            div()
                .absolute()
                .right(px(320.0))
                .bottom(px(-170.0))
                .size(px(220.0))
                .rounded_full()
                .bg(rgba(0x8B5CF657)),
        )
        .child(
            div()
                .absolute()
                .left(relative(0.38))
                .top(px(-60.0))
                .size(px(120.0))
                .rounded_full()
                .bg(rgba(0xFFFFFF0D)),
        )
        .px(px(34.0))
        .py(px(28.0))
        .flex()
        .items_center()
        .gap(px(24.0))
        .child(
            div()
                .relative()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .items_start()
                .gap(px(12.0))
                .child(
                    div()
                        .h(px(24.0))
                        .px(px(9.0))
                        .rounded(px(7.0))
                        .bg(rgba(0xFFFFFF1A))
                        .border(px(1.0))
                        .border_color(rgba(0xFFFFFF1F))
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(px(10.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgba(0xFFE2D2FF))
                        .child(
                            gpui_kit::component::Icon::default()
                                .data(icons::SPARKLES)
                                .with_size(px(12.0)),
                        )
                        .child("Editor's Pick · 本周精选"),
                )
                .child(
                    div()
                        .text_size(px(31.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgba(0xFFFFFFFF))
                        .child("把夜晚调成中频"),
                )
                .child(
                    div()
                        .max_w(px(460.0))
                        .text_size(px(13.0))
                        .text_color(rgba(0xFFFFFFAD))
                        .child("从适合深夜的声音里，挑出《玻璃海》《霓虹雨》与《慢速列车》。不急着抵达，让耳朵先慢下来。"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .text_size(px(12.0))
                        .text_color(rgba(0xFFFFFF94))
                        .child(format!("{} 首歌曲", format_count(total_tracks)))
                        .child(div().size(px(3.0)).rounded_full().bg(rgba(0xFFFFFF66)))
                        .child("2 小时 08 分")
                        .child(div().size(px(3.0)).rounded_full().bg(rgba(0xFFFFFF66)))
                        .child("更新于 2 天前"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .mt(px(4.0))
                        .child(hero_button(
                            "home-hero-play",
                            "播放",
                            icons::PLAY,
                            true,
                            {
                                let callback = Arc::clone(&on_play_all);
                                move |app| callback(app)
                            },
                        ))
                        .child(hero_button(
                            "home-hero-shuffle",
                            "随机播放",
                            icons::SHUFFLE,
                            false,
                            {
                                let callback = Arc::clone(&on_shuffle);
                                move |app| callback(app)
                            },
                        ))
                        .child(
                            div()
                                .id("home-hero-favorite")
                                .size(px(36.0))
                                .rounded(px(11.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(rgba(0xFFFFFFBF))
                                .cursor_pointer()
                                .hover(|style| style.bg(rgba(0xFFFFFF1F)).text_color(rgba(0xFFFFFFFF)))
                                .child(
                                    gpui_kit::component::Icon::default()
                                        .data(icons::HEART)
                                        .with_size(px(15.0)),
                                ),
                        ),
                ),
        )
        .child(
            div()
                .relative()
                .flex_none()
                .flex()
                .items_center()
                .when(!hero_covers.is_empty(), |this| {
                    this.child(
                        div()
                            .relative()
                            .w(px(330.0))
                            .h(px(150.0))
                            .flex()
                            .items_center()
                            .children(hero_covers),
                    )
                }),
        );

    // ---- 最近添加 ----
    let mut recent_row = div().w_full().flex().gap(px(12.0)).pt(px(14.0));
    for (index, album) in recent_albums.iter().enumerate() {
        let cover = recent_covers.get(index).cloned().flatten();
        let open = Arc::clone(&on_open_album);
        let name = album.name.clone();
        let meta = if album.year.map(|y| y > 0).unwrap_or(false) {
            format!("{} · {}", album.artist, album.year.unwrap_or_default())
        } else {
            album.artist.clone()
        };
        let glyph = album.name.chars().take(1).collect::<String>();
        recent_row = recent_row.child(
            div()
                .id(SharedString::from(format!("home-recent-{}", album.name)))
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .p(px(8.0))
                .rounded(px(16.0))
                .cursor_pointer()
                .hover(move |style| style.bg(tokens.palette.surface_hover))
                .on_click(move |_, _, app| open(name.clone(), app))
                .child(
                    div()
                        .w_full()
                        .h(px(196.0))
                        .rounded(px(14.0))
                        .overflow_hidden()
                        .bg(tokens.palette.surface_2)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(match cover {
                            Some(entity) => entity.into_any_element(),
                            None => div()
                                .text_size(px(76.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(tokens.palette.accent)
                                .child(glyph)
                                .into_any_element(),
                        }),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(tokens.font_small())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.palette.text)
                        .child(album.name.clone()),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(tokens.font_caption())
                        .text_color(tokens.palette.text_3)
                        .child(meta),
                ),
        );
    }

    let leading = div()
        .w_full()
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .px(px(32.0))
        .when(show_hero, |this| this.child(hero))
        .when(show_recent && !recent_albums.is_empty(), |this| {
            let view_all = Arc::clone(&on_view_all_albums);
            this.child(
                div()
                    .pt(px(14.0))
                    .flex()
                    .items_end()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .text_size(tokens.font_h2())
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(tokens.palette.text)
                                    .child("最近添加"),
                            )
                            .child(
                                div()
                                    .text_size(tokens.font_caption())
                                    .text_color(tokens.palette.text_3)
                                    .child(format!("{} 张新专辑", recent_albums.len())),
                            ),
                    )
                    .child(
                        div()
                            .id("home-recent-view-all")
                            .flex()
                            .items_center()
                            .gap(px(3.0))
                            .text_size(tokens.font_caption())
                            .text_color(tokens.palette.text_2)
                            .cursor_pointer()
                            .hover(move |style| style.text_color(tokens.palette.text))
                            .on_click(move |_, _, app| view_all(app))
                            .child("查看全部")
                            .child(
                                gpui_kit::component::Icon::default()
                                    .data(icons::CHEVRON_RIGHT)
                                    .with_size(px(13.0)),
                            ),
                    ),
            )
            .child(recent_row)
        })
        .child(div().h(px(10.0)));

    leading.into_any_element()
}
