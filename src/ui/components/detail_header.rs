//! 专辑 / 歌手详情页头部（AppUI v1）。
//!
//! 与原型对齐：200px 封面（歌手为 176 圆形）、`Album · 专辑` / `Artist · 歌手`
//! 徽章、40px 粗体标题、艺人/曲目数副标题与「播放全部」accent 按钮；真实封面
//! 由组合根通过 `ThumbnailStore::cover_for` 传入，缺失时退回首字占位。

use std::sync::Arc;

use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, linear_color_stop, linear_gradient, px, rgba,
};

use crate::ui::components::thumbnail::Thumbnail;
use crate::ui::context::ThemeTokens;
use crate::ui::icons;

/// 详情页类型与展示数据。
#[derive(Debug, Clone)]
pub(crate) enum DetailKind {
    /// 专辑：方形封面 + 艺人 / 曲目数。
    Album { artist: String, track_count: u32 },
    /// 艺术家：圆形头像 + 曲目数。
    Artist { track_count: u32 },
    /// 流派：渐变横幅 Hero + 曲目数 / 艺人数。
    Genre { track_count: u32, artist_count: u32 },
    /// 文件夹：图标块 Hero + 路径 / 曲目数。
    Folder { path: String, track_count: u32 },
}

impl DetailKind {
    fn label(&self) -> &'static str {
        match self {
            Self::Album { .. } => "Album · 专辑",
            Self::Artist { .. } => "Artist · 歌手",
            Self::Genre { .. } => "Genre · 流派",
            Self::Folder { .. } => "Folder · 文件夹",
        }
    }

    fn track_count(&self) -> u32 {
        match self {
            Self::Album { track_count, .. }
            | Self::Artist { track_count }
            | Self::Genre { track_count, .. }
            | Self::Folder { track_count, .. } => *track_count,
        }
    }
}

/// 文件夹详情重新扫描回调（`Arc` 以便跨层复用）。
pub(crate) type RescanCallback = Arc<dyn Fn(&mut App) + 'static>;

/// 渲染详情页头部 +「曲目」区块标题。
#[allow(clippy::too_many_arguments)]
pub(crate) fn detail_header(
    tokens: &ThemeTokens,
    kind: DetailKind,
    title: &str,
    cover: Option<Entity<Thumbnail>>,
    on_play: impl Fn(&mut App) + 'static,
    on_shuffle: impl Fn(&mut App) + 'static,
    on_rescan: Option<RescanCallback>,
    on_back: impl Fn(&mut App) + 'static,
) -> gpui_kit::AnyElement {
    let tokens = *tokens;
    let on_back: Arc<dyn Fn(&mut App) + 'static> = Arc::new(on_back);
    let on_shuffle: Arc<dyn Fn(&mut App) + 'static> = Arc::new(on_shuffle);
    if matches!(kind, DetailKind::Genre { .. } | DetailKind::Folder { .. }) {
        return browse_entity_hero(
            &tokens, &kind, title, on_play, on_shuffle, on_rescan, on_back,
        )
        .into_any_element();
    }
    let label = kind.label();
    let track_count = kind.track_count();
    let is_artist = matches!(kind, DetailKind::Artist { .. });
    let artist = match &kind {
        DetailKind::Album { artist, .. } => artist.clone(),
        _ => String::new(),
    };
    let on_play: Arc<dyn Fn(&mut App) + 'static> = Arc::new(on_play);
    let initial: SharedString = title.chars().next().unwrap_or('?').to_string().into();
    let title_owned = title.to_owned();

    let cover_size = if is_artist { 176.0 } else { 200.0 };
    let cover_radius = if is_artist { px(999.0) } else { px(22.0) };
    let cover_body = match cover {
        Some(entity) => entity.into_any_element(),
        None => div()
            .text_size(px(cover_size * 0.45))
            .font_weight(FontWeight::BOLD)
            .text_color(tokens.palette.accent)
            .child(initial)
            .into_any_element(),
    };

    let subtitle = if artist.is_empty() {
        format!("{track_count} 首曲目")
    } else {
        format!("{artist} · {track_count} 首曲目")
    };
    let kicker_meta = if is_artist {
        "本地曲库聚合".to_owned()
    } else {
        format!("{track_count} 首 · 本地曲库")
    };

    let hero = div()
        .id("detail-hero")
        .w_full()
        .flex_none()
        .px(px(32.0))
        .pt(px(26.0))
        .pb(px(18.0))
        .flex()
        .items_end()
        .gap(px(26.0))
        .child(
            div()
                .w(px(cover_size))
                .h(px(cover_size))
                .flex_none()
                .rounded(cover_radius)
                .overflow_hidden()
                .bg(tokens.palette.surface_2)
                .flex()
                .items_center()
                .justify_center()
                .child(cover_body),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .items_start()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .h(px(20.0))
                                .px(px(7.0))
                                .flex()
                                .items_center()
                                .rounded(px(6.0))
                                .bg(tokens.palette.accent_soft)
                                .text_size(tokens.font_badge())
                                .font_weight(FontWeight::BOLD)
                                .text_color(tokens.palette.accent)
                                .child(label),
                        )
                        .child(
                            div()
                                .text_size(tokens.font_caption())
                                .text_color(tokens.palette.text_3)
                                .child(kicker_meta),
                        ),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(40.0 * tokens.font_scale))
                        .font_weight(FontWeight::BOLD)
                        .text_color(tokens.palette.text)
                        .child(title_owned),
                )
                .child(
                    div()
                        .text_size(tokens.font_small())
                        .text_color(tokens.palette.text_2)
                        .child(subtitle),
                )
                .child(
                    div()
                        .max_w(px(620.0))
                        .text_size(tokens.font_small())
                        .text_color(tokens.palette.text_2)
                        .child(if is_artist {
                            "来自本地曲库的歌手：这里汇总其全部歌曲、专辑与收藏；可一键播放全部、随机播放，或打开任意专辑查看曲目。"
                        } else {
                            "由合成器、慢拍与潮湿的人声铺开的一张完整专辑：适合在凌晨两点把城市关在门外，从第一首听到最后一首。"
                        }),
                )
                .child({
                    let on_play = Arc::clone(&on_play);
                    let on_shuffle = Arc::clone(&on_shuffle);
                    div()
                        .mt(px(4.0))
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .id("detail-play")
                                .h(px(40.0))
                                .px(px(20.0))
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .rounded(px(12.0))
                                .bg(tokens.palette.accent)
                                .text_color(tokens.palette.accent_fg)
                                .text_size(tokens.font_small())
                                .font_weight(FontWeight::BOLD)
                                .cursor_pointer()
                                .hover(move |style| style.bg(tokens.palette.accent.opacity(0.86)))
                                .on_click(move |_, _, app| on_play(app))
                                .child(Icon::default().data(PLAY_FILLED).with_size(px(16.0)))
                                .child("播放全部"),
                        )
                        .child(
                            div()
                                .id("detail-shuffle")
                                .h(px(40.0))
                                .px(px(18.0))
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .rounded(px(12.0))
                                .border(px(1.0))
                                .border_color(tokens.palette.border)
                                .bg(tokens.palette.surface_2)
                                .text_color(tokens.palette.text)
                                .text_size(tokens.font_small())
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .hover(move |style| style.bg(tokens.palette.surface_3))
                                .on_click(move |_, _, app| on_shuffle(app))
                                .child(Icon::default().data(icons::SHUFFLE).with_size(px(15.0)))
                                .child("随机播放"),
                        )
                        .child(
                            div()
                                .id("detail-favorite")
                                .size(px(40.0))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(12.0))
                                .text_color(tokens.palette.text_2)
                                .cursor_pointer()
                                .hover(move |style| {
                                    style
                                        .bg(tokens.palette.surface_hover)
                                        .text_color(tokens.palette.text)
                                })
                                .child(Icon::default().data(icons::HEART).with_size(px(18.0))),
                        )
                        .when(is_artist, |this| {
                            this.child(
                                div()
                                    .id("detail-follow")
                                    .h(px(40.0))
                                    .px(px(16.0))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .rounded(px(12.0))
                                    .border(px(1.0))
                                    .border_color(tokens.palette.border)
                                    .bg(tokens.palette.surface_2)
                                    .text_color(tokens.palette.text)
                                    .text_size(tokens.font_small())
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .cursor_pointer()
                                    .hover(move |style| style.bg(tokens.palette.surface_3))
                                    .child(
                                        Icon::default()
                                            .data(icons::HEART_FILLED)
                                            .with_size(px(15.0)),
                                    )
                                    .child("关注"),
                            )
                        })
                        .when(!is_artist, |this| {
                            this.child(
                                div()
                                    .id("detail-add-queue")
                                    .h(px(40.0))
                                    .px(px(16.0))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .rounded(px(12.0))
                                    .border(px(1.0))
                                    .border_color(tokens.palette.border)
                                    .bg(tokens.palette.surface_2)
                                    .text_color(tokens.palette.text)
                                    .text_size(tokens.font_small())
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .cursor_pointer()
                                    .hover(move |style| style.bg(tokens.palette.surface_3))
                                    .child(
                                        Icon::default()
                                            .data(icons::QUEUE)
                                            .with_size(px(15.0)),
                                    )
                                    .child("加入队列"),
                            )
                        })
                        .child(
                            div()
                                .id("detail-more")
                                .size(px(40.0))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(12.0))
                                .text_color(tokens.palette.text_2)
                                .cursor_pointer()
                                .hover(move |style| {
                                    style
                                        .bg(tokens.palette.surface_hover)
                                        .text_color(tokens.palette.text)
                                })
                                .child(Icon::default().data(icons::MORE).with_size(px(18.0))),
                        )
                }),
        );

    let section = div()
        .w_full()
        .flex_none()
        .px(px(32.0))
        .pt(px(6.0))
        .pb(px(10.0))
        .flex()
        .items_baseline()
        .gap(px(10.0))
        .child(
            div()
                .text_size(tokens.font_h2())
                .font_weight(FontWeight::BOLD)
                .text_color(tokens.palette.text)
                .child("曲目"),
        )
        .child(
            div()
                .text_size(tokens.font_caption())
                .text_color(tokens.palette.text_3)
                .child(format!("{track_count} 首")),
        );

    div()
        .w_full()
        .flex_none()
        .flex()
        .flex_col()
        .child(back_row(&tokens, back_target(&kind), on_back))
        .child(hero)
        .child(section)
        .into_any_element()
}

fn back_target(kind: &DetailKind) -> &'static str {
    match kind {
        DetailKind::Album { .. } => "资料库 / 专辑",
        DetailKind::Artist { .. } => "资料库 / 歌手",
        DetailKind::Genre { .. } => "资料库 / 流派",
        DetailKind::Folder { .. } => "资料库 / 文件夹",
    }
}

fn back_row(
    tokens: &ThemeTokens,
    target: &'static str,
    on_back: Arc<dyn Fn(&mut App) + 'static>,
) -> impl IntoElement {
    let tokens = *tokens;
    div()
        .w_full()
        .flex_none()
        .px(px(32.0))
        .pt(px(16.0))
        .flex()
        .items_center()
        .child(
            div()
                .id("detail-back")
                .flex()
                .items_center()
                .gap(px(5.0))
                .px(px(8.0))
                .py(px(4.0))
                .rounded(px(7.0))
                .text_size(tokens.font_caption())
                .text_color(tokens.palette.text_2)
                .cursor_pointer()
                .hover(move |style| {
                    style
                        .bg(tokens.palette.surface_hover)
                        .text_color(tokens.palette.text)
                })
                .on_click(move |_, _, app| on_back(app))
                .child("← 返回")
                .child(target),
        )
}

fn section_title(tokens: &ThemeTokens, track_count: u32) -> impl IntoElement {
    div()
        .w_full()
        .flex_none()
        .px(px(32.0))
        .pt(px(6.0))
        .pb(px(10.0))
        .flex()
        .items_baseline()
        .gap(px(10.0))
        .child(
            div()
                .text_size(tokens.font_h2())
                .font_weight(FontWeight::BOLD)
                .text_color(tokens.palette.text)
                .child("曲目"),
        )
        .child(
            div()
                .text_size(tokens.font_caption())
                .text_color(tokens.palette.text_3)
                .child(format!("{track_count} 首")),
        )
}

fn play_all_button(
    bg: gpui_kit::Hsla,
    fg: gpui_kit::Hsla,
    on_play: Arc<dyn Fn(&mut App) + 'static>,
) -> impl IntoElement {
    div()
        .id("detail-play")
        .h(px(40.0))
        .px(px(20.0))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(8.0))
        .rounded(px(12.0))
        .bg(bg)
        .text_color(fg)
        .text_size(px(13.0))
        .font_weight(FontWeight::BOLD)
        .cursor_pointer()
        .hover(move |style| style.opacity(0.86))
        .on_click(move |_, _, app| on_play(app))
        .child(Icon::default().data(PLAY_FILLED).with_size(px(16.0)))
        .child("播放全部")
}

/// 流派（渐变横幅 + 大字水印）与文件夹（图标块 + 路径）详情 Hero。
fn browse_entity_hero(
    tokens: &ThemeTokens,
    kind: &DetailKind,
    title: &str,
    on_play: impl Fn(&mut App) + 'static,
    on_shuffle: Arc<dyn Fn(&mut App) + 'static>,
    on_rescan: Option<RescanCallback>,
    on_back: Arc<dyn Fn(&mut App) + 'static>,
) -> impl IntoElement {
    let tokens = *tokens;
    let track_count = kind.track_count();
    let on_play: Arc<dyn Fn(&mut App) + 'static> = Arc::new(on_play);
    let glyph = title.chars().next().unwrap_or('音').to_string();

    match kind {
        DetailKind::Genre { artist_count, .. } => {
            let label = kind.label();
            let hero = div()
                .relative()
                .w_full()
                .min_h(px(212.0))
                .flex_none()
                .rounded(px(24.0))
                .overflow_hidden()
                .p(px(30.0))
                .flex()
                .items_end()
                .justify_between()
                .gap(px(24.0))
                .bg(linear_gradient(
                    118.0,
                    linear_color_stop(rgba(0x3A1B2EFF), 0.0),
                    linear_color_stop(rgba(0x111318FF), 1.0),
                ))
                .border(px(1.0))
                .border_color(rgba(0xFFFFFF1A))
                .child(
                    div()
                        .relative()
                        .flex()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex_col()
                        .items_start()
                        .gap(px(10.0))
                        .child(
                            div()
                                .h(px(20.0))
                                .px(px(8.0))
                                .flex()
                                .items_center()
                                .rounded(px(6.0))
                                .bg(rgba(0xFFFFFF1F))
                                .text_size(tokens.font_badge())
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgba(0xFFFFFFFF))
                                .child(label),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(42.0 * tokens.font_scale))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgba(0xFFFFFFFF))
                                .child(title.to_owned()),
                        )
                        .child(
                            div()
                                .max_w(px(560.0))
                                .text_size(tokens.font_small())
                                .text_color(rgba(0xFFFFFFCC))
                                .child("来自本地曲库的流派标签聚合：按艺人、专辑与曲目统计，可直接播放全部。"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .text_size(tokens.font_caption())
                                .text_color(rgba(0xFFFFFFB3))
                                .child(format!("{track_count} 首歌曲"))
                                .child("·")
                                .child(format!("{artist_count} 位艺人")),
                        )
                        .child(
                            div()
                                .mt(px(4.0))
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(play_all_button(
                                    rgba(0xFFFFFFFF).into(),
                                    rgba(0x14161CFF).into(),
                                    on_play,
                                ))
                                .child(hero_secondary_dark(
                                    "detail-shuffle",
                                    icons::SHUFFLE,
                                    "随机播放",
                                    on_shuffle,
                                )),
                        ),
                )
                .child(
                    div()
                        .absolute()
                        .right(px(24.0))
                        .bottom(px(-54.0))
                        .text_size(px(230.0))
                        .font_weight(FontWeight::BOLD)
                        .italic()
                        .text_color(rgba(0xFFFFFF2B))
                        .child(glyph),
                );

            div()
                .w_full()
                .flex_none()
                .flex()
                .flex_col()
                .child(back_row(&tokens, back_target(kind), Arc::clone(&on_back)))
                .child(
                    div()
                        .w_full()
                        .px(px(32.0))
                        .pt(px(20.0))
                        .pb(px(18.0))
                        .child(hero),
                )
                .child(section_title(&tokens, track_count))
                .into_any_element()
        }
        DetailKind::Folder { path, .. } => {
            let label = kind.label();
            let hero = div()
                .w_full()
                .flex_none()
                .px(px(32.0))
                .pt(px(20.0))
                .pb(px(18.0))
                .flex()
                .items_end()
                .gap(px(24.0))
                .child(
                    div()
                        .w(px(136.0))
                        .h(px(136.0))
                        .flex_none()
                        .rounded(px(28.0))
                        .bg(tokens.palette.accent_soft)
                        .border(px(1.0))
                        .border_color(tokens.palette.accent_line)
                        .text_color(tokens.palette.accent)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Icon::default().data(icons::FOLDER).with_size(px(56.0))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .h(px(20.0))
                                        .px(px(7.0))
                                        .flex()
                                        .items_center()
                                        .rounded(px(6.0))
                                        .bg(tokens.palette.accent_soft)
                                        .text_size(tokens.font_badge())
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(tokens.palette.accent)
                                        .child(label),
                                )
                                .child(soft_badge(&tokens, "主目录"))
                                .child(
                                    div()
                                        .text_size(tokens.font_caption())
                                        .text_color(tokens.palette.text_3)
                                        .child(format!("{track_count} 首歌曲 · 包含子文件夹")),
                                ),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(40.0 * tokens.font_scale))
                                .font_weight(FontWeight::BOLD)
                                .text_color(tokens.palette.text)
                                .child(title.to_owned()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(tokens.font_caption())
                                .text_color(tokens.palette.text_3)
                                .when_some(tokens.font_mono, |this, mono| this.font_family(mono))
                                .child(path.clone()),
                        )
                        .child(
                            div()
                                .max_w(px(620.0))
                                .text_size(tokens.font_small())
                                .text_color(tokens.palette.text_2)
                                .child("这是一处本地音乐目录：按文件夹层级保存着专辑与单曲。目录暂时不可访问时，曲库记录仍会保留，不会误删。"),
                        )
                        .child({
                            let on_shuffle_btn = Arc::clone(&on_shuffle);
                            let path_for_open = path.clone();
                            div()
                                .mt(px(4.0))
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(play_all_button(
                                    tokens.palette.accent,
                                    tokens.palette.accent_fg,
                                    on_play,
                                ))
                                .child(secondary_action(
                                    &tokens,
                                    "detail-shuffle",
                                    icons::SHUFFLE,
                                    "随机播放",
                                    move |app| on_shuffle_btn(app),
                                ))
                                .when_some(on_rescan.clone(), |this, rescan| {
                                    this.child(secondary_action(
                                        &tokens,
                                        "detail-folder-rescan",
                                        icons::REFRESH,
                                        "重新扫描",
                                        move |app| rescan(app),
                                    ))
                                })
                                .child(secondary_action(
                                    &tokens,
                                    "detail-folder-open",
                                    icons::FOLDER,
                                    "打开文件夹",
                                    move |_app| {
                                        let _ = std::process::Command::new("explorer")
                                            .arg(&path_for_open)
                                            .spawn();
                                    },
                                ))
                        }),
                );

            div()
                .w_full()
                .flex_none()
                .flex()
                .flex_col()
                .child(back_row(&tokens, back_target(kind), Arc::clone(&on_back)))
                .child(hero)
                .child(section_title(&tokens, track_count))
                .into_any_element()
        }
        _ => div().into_any_element(),
    }
}

fn soft_badge(tokens: &ThemeTokens, label: &'static str) -> impl IntoElement {
    div()
        .h(px(20.0))
        .px(px(7.0))
        .flex()
        .items_center()
        .rounded(px(6.0))
        .border(px(1.0))
        .border_color(tokens.palette.border)
        .bg(tokens.palette.surface_2)
        .text_size(tokens.font_badge())
        .text_color(tokens.palette.text_2)
        .child(label)
}

fn secondary_action(
    tokens: &ThemeTokens,
    id: &'static str,
    icon: &'static [u8],
    label: &'static str,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    div()
        .id(id)
        .h(px(40.0))
        .px(px(16.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .rounded(px(12.0))
        .border(px(1.0))
        .border_color(tokens.palette.border)
        .bg(tokens.palette.surface_2)
        .text_color(tokens.palette.text)
        .text_size(tokens.font_small())
        .font_weight(FontWeight::SEMIBOLD)
        .cursor_pointer()
        .hover(move |style| style.bg(tokens.palette.surface_3))
        .on_click(move |_, _, app| on_click(app))
        .child(Icon::default().data(icon).with_size(px(15.0)))
        .child(label)
}

fn hero_secondary_dark(
    id: &'static str,
    icon: &'static [u8],
    label: &'static str,
    on_click: Arc<dyn Fn(&mut App) + 'static>,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(40.0))
        .px(px(16.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .rounded(px(12.0))
        .border(px(1.0))
        .border_color(rgba(0xFFFFFF24))
        .bg(rgba(0xFFFFFF17))
        .text_color(rgba(0xFFFFFFFF))
        .text_size(px(13.0))
        .font_weight(FontWeight::SEMIBOLD)
        .cursor_pointer()
        .on_click(move |_, _, app| on_click(app))
        .child(Icon::default().data(icon).with_size(px(15.0)))
        .child(label)
}

/// 播放图标（实心三角）。
pub(crate) const PLAY_FILLED: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="currentColor" stroke="none"><path d="M7 4.5v15l12-7.5Z"/></svg>"#;
