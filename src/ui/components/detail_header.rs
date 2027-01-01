//! 专辑 / 歌手详情页头部（AppUI v1）。
//!
//! 与原型对齐：200px 封面（歌手为 176 圆形）、`Album · 专辑` / `Artist · 歌手`
//! 徽章、40px 粗体标题、艺人/曲目数副标题与「播放全部」accent 按钮；真实封面
//! 由组合根通过 `ThumbnailStore::cover_for` 传入，缺失时退回首字占位。

use std::sync::Arc;

use gpui_kit::component::{Icon, Sizable};
use gpui_kit::{
    App, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px,
};

use crate::ui::components::thumbnail::Thumbnail;
use crate::ui::context::ThemeTokens;

/// 详情页类型与展示数据。
#[derive(Debug, Clone)]
pub(crate) enum DetailKind {
    /// 专辑：方形封面 + 艺人 / 曲目数。
    Album { artist: String, track_count: u32 },
    /// 艺术家：圆形头像 + 曲目数。
    Artist { track_count: u32 },
}

impl DetailKind {
    fn label(&self) -> &'static str {
        match self {
            Self::Album { .. } => "Album · 专辑",
            Self::Artist { .. } => "Artist · 歌手",
        }
    }

    fn track_count(&self) -> u32 {
        match self {
            Self::Album { track_count, .. } | Self::Artist { track_count } => *track_count,
        }
    }
}

/// 渲染详情页头部 +「曲目」区块标题。
pub(crate) fn detail_header(
    tokens: &ThemeTokens,
    kind: DetailKind,
    title: &str,
    cover: Option<Entity<Thumbnail>>,
    on_play: impl Fn(&mut App) + 'static,
    _on_back: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    let label = kind.label();
    let track_count = kind.track_count();
    let is_artist = matches!(kind, DetailKind::Artist { .. });
    let artist = match &kind {
        DetailKind::Album { artist, .. } => artist.clone(),
        DetailKind::Artist { .. } => String::new(),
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
                            "来自本地曲库的歌手：汇总其全部曲目，可按标题或专辑继续筛选。"
                        } else {
                            "来自本地曲库的专辑：以下曲目按专辑标签聚合，可按标题或艺人筛选。"
                        }),
                )
                .child({
                    let on_play = Arc::clone(&on_play);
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
                                .text_size(tokens.font_caption())
                                .text_color(tokens.palette.text_3)
                                .child("列表支持按标题 / 歌手筛选与收藏"),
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
        .child(hero)
        .child(section)
}

/// 播放图标（实心三角）。
pub(crate) const PLAY_FILLED: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="currentColor" stroke="none"><path d="M7 4.5v15l12-7.5Z"/></svg>"#;
