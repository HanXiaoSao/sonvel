//! 下钻详情页头部（专辑 / 艺术家）。
//!
//! 设计稿 `03-album-detail` / `04-artist`：大封面或圆形头像 + 元信息 +
//! 统计 + 播放按钮。当前项目的下钻是「曲目列表 + 面包屑」，这里在列表上方
//! 补一块头部，让下钻层从纯列表变成真正的详情页。
//!
//! # 封面策略
//!
//! `ThumbnailStore` 只按 `TrackId` 缓存 64px 缩略图，没有「按专辑名取 512px
//! 封面」的接口。为了避免为此改动缓存层，这里用**渐变色块 + 首字**做封面占位
//! （设计稿的示意图也是抽象封面）。列表行里的真实封面保持不变。

use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px,
};

use crate::ui::context::ThemeTokens;

/// 详情头部的高度档位（大封面 196px 见设计稿 `renderAlbum`）。
const COVER_SIZE: f32 = 132.0;

/// 详情页类型与展示数据。
///
/// 用同一个枚举而不是两套函数：两者结构几乎一样，只是封面形状与统计项不同。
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
            Self::Album { .. } => "专辑",
            Self::Artist { .. } => "艺术家",
        }
    }

    fn track_count(&self) -> u32 {
        match self {
            Self::Album { track_count, .. } | Self::Artist { track_count } => *track_count,
        }
    }
}

/// 渲染详情页头部。
///
/// `on_play` 只负责「播放该对象的第一首」，具体编排由组合根持有。
pub(crate) fn detail_header(
    tokens: &ThemeTokens,
    kind: DetailKind,
    title: &str,
    on_play: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    let label = kind.label();
    let track_count = kind.track_count();
    let is_artist = matches!(kind, DetailKind::Artist { .. });
    let artist = match kind {
        DetailKind::Album { artist, .. } => artist,
        DetailKind::Artist { .. } => String::new(),
    };
    let on_play = std::rc::Rc::new(on_play);
    let first_char: SharedString = title.chars().next().unwrap_or('?').to_string().into();
    let title_owned = title.to_owned();

    div()
        .id("detail-header")
        .w_full()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(20.0))
        .px(px(32.0))
        .py(px(20.0))
        .border_b(px(1.0))
        .border_color(tokens.palette.border)
        // 封面占位：渐变色块 + 首字，圆/方按类型区分。
        .child(
            div()
                .w(px(COVER_SIZE))
                .h(px(COVER_SIZE))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .when(is_artist, |this| this.rounded_full())
                .when(!is_artist, |this| this.rounded(px(14.0)))
                .bg(tokens.palette.accent_soft)
                .text_color(tokens.accent)
                .text_size(tokens.font_display())
                .font_weight(FontWeight::BOLD)
                .child(first_char),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                // 类型徽章。
                .child(
                    div()
                        .flex_none()
                        .px(px(7.0))
                        .rounded(px(5.0))
                        .bg(tokens.palette.accent_soft)
                        .text_size(tokens.font_micro())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.accent)
                        .child(label),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(30.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(tokens.palette.text)
                        .child(title_owned),
                )
                // 元信息：艺人或曲目数。
                .child(
                    div()
                        .text_size(tokens.font_small())
                        .text_color(tokens.palette.text_2)
                        .child(if artist.is_empty() {
                            format!("{track_count} 首曲目")
                        } else {
                            format!("{artist} · {track_count} 首曲目")
                        }),
                )
                // 播放按钮：设计稿的主操作。
                .child({
                    let on_play = std::rc::Rc::clone(&on_play);
                    div()
                        .id("detail-play")
                        .mt(px(4.0))
                        .flex_none()
                        .h(px(34.0))
                        .px(px(16.0))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .rounded(px(6.0))
                        .bg(tokens.accent)
                        .text_color(tokens.palette.accent_fg)
                        .text_size(tokens.font_small())
                        .font_weight(FontWeight::BOLD)
                        .cursor_pointer()
                        .hover(move |style| style.bg(tokens.accent.opacity(0.85)))
                        .on_click(move |_, _, app| on_play(app))
                        .child(Icon::default().data(PLAY_FILLED).with_size(px(16.0)))
                        .child("播放")
                }),
        )
}

/// 播放图标（实心三角）。设计稿 `.tp-play .ico { fill:currentColor; stroke:none }`。
pub(crate) const PLAY_FILLED: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="currentColor" stroke="none"><path d="M7 4.5v15l12-7.5Z"/></svg>"#;
