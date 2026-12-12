//! 下钻详情页头部（专辑 / 艺术家）。
//!
//! 严格对齐设计稿 `04-artist` / `03-album-detail` 的实测 CSS：
//!
//! ```css
//! .artist-hero  { display:flex; gap:24px; align-items:flex-end; }
//! .artist-hero .cover--artist { width:132px; height:132px; }
//! .artist-stats { display:flex; gap:24px; margin-top:12px; }
//! .stat-v { font-size:15px; font-weight:700; }
//! .stat-k { font-size:12px; color:text-2; margin-top:1px; }
//! .badge  { display:inline-flex; height:20px; padding:0 7px; }
//! .btn--lg{ height:42px; padding:0 20px; font-size:15px; }
//! ```
//!
//! # 易错点（上一版就是错在这里）
//!
//! 1. 右侧信息列必须 `items_start`——否则 flex 列会把徽章、按钮**拉满整行**，
//!    设计稿里它们是内容宽度。
//! 2. hero 是 `align-items:flex-end`（底部对齐），不是垂直居中。
//! 3. 详情页**不需要额外的面包屑**：hero 自己的返回箭头就是导航。

use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px,
};

use crate::ui::context::ThemeTokens;
use crate::ui::icons;

/// 封面边长（设计稿 `.artist-hero .cover--artist { width:132px }`）。
const COVER_SIZE: f32 = 132.0;
/// 大按钮高度（设计稿 `.btn--lg { height:42px }`）。
const BTN_LG_HEIGHT: f32 = 42.0;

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
pub(crate) fn detail_header(
    tokens: &ThemeTokens,
    kind: DetailKind,
    title: &str,
    on_play: impl Fn(&mut App) + 'static,
    on_back: impl Fn(&mut App) + 'static,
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
    let on_back = std::rc::Rc::new(on_back);
    let initial: SharedString = title.chars().next().unwrap_or('?').to_string().into();
    let title_owned = title.to_owned();

    // 副标题：专辑显示「艺人 · N 首曲目」，艺术家显示「N 首曲目」。
    let subtitle = if artist.is_empty() {
        format!("{track_count} 首曲目")
    } else {
        format!("{artist} · {track_count} 首曲目")
    };

    let hero = div()
        .id("detail-hero")
        .w_full()
        .flex_none()
        // 设计稿 `.pad` 的左右留白。
        .px(px(32.0))
        .pt(px(24.0))
        .pb(px(20.0))
        .flex()
        // 设计稿 `align-items:flex-end`：封面与右侧信息底部对齐。
        .items_end()
        .gap(px(24.0))
        // 返回箭头：设计稿在 hero 左侧，是详情页唯一的返回入口。
        .child({
            let on_back = std::rc::Rc::clone(&on_back);
            div()
                .id("detail-back")
                .flex_none()
                .w(px(30.0))
                .h(px(30.0))
                .mb(px(4.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.0))
                .text_color(tokens.palette.text_2)
                .cursor_pointer()
                .hover(move |style| style.bg(tokens.palette.surface_hover))
                .on_click(move |_, _, app| on_back(app))
                .child(Icon::default().data(icons::ARROW_LEFT).with_size(px(18.0)))
        })
        // 封面占位：圆形（艺术家）或方形（专辑）。设计稿是抽象渐变封面，
        // 本项目用 accent-soft 底 + 首字，不假装有真实封面图。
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
                .text_size(px(44.0))
                .font_weight(FontWeight::BOLD)
                .child(initial),
        )
        // 右侧信息列。关键：`items_start` —— 否则子元素会被拉满整行。
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .items_start()
                .gap(px(10.0))
                // 类型徽章：inline，内容宽度。
                .child(
                    div()
                        .flex_none()
                        .h(px(20.0))
                        .px(px(7.0))
                        .flex()
                        .items_center()
                        .rounded(px(5.0))
                        .bg(tokens.palette.accent_soft)
                        .text_size(tokens.font_micro())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.accent)
                        .child(label),
                )
                // 标题：设计稿艺术家页 36px，专辑页 34px。
                .child(
                    div()
                        .truncate()
                        .text_size(px(if is_artist { 36.0 } else { 34.0 }))
                        .font_weight(FontWeight::BOLD)
                        .text_color(tokens.palette.text)
                        .child(title_owned),
                )
                // 副标题：艺人 · 曲目数。
                .child(
                    div()
                        .text_size(tokens.font_body())
                        .text_color(tokens.palette.text_2)
                        .child(subtitle),
                )
                // 操作行：播放 + 随机播放。
                .child({
                    let on_play = std::rc::Rc::clone(&on_play);
                    div()
                        .mt(px(8.0))
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        // 主按钮：accent 实心，内容宽度（不拉伸）。
                        .child(
                            div()
                                .id("detail-play")
                                .h(px(BTN_LG_HEIGHT))
                                .px(px(20.0))
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .rounded(px(6.0))
                                .bg(tokens.accent)
                                .text_color(tokens.palette.accent_fg)
                                .text_size(tokens.font_h3())
                                .font_weight(FontWeight::BOLD)
                                .cursor_pointer()
                                .hover(move |style| style.bg(tokens.accent.opacity(0.85)))
                                .on_click(move |_, _, app| on_play(app))
                                .child(Icon::default().data(PLAY_FILLED).with_size(px(16.0)))
                                .child("播放"),
                        )
                        // 次级按钮：描边，内容宽度。
                        .child(
                            div()
                                .id("detail-shuffle")
                                .h(px(BTN_LG_HEIGHT))
                                .px(px(20.0))
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .rounded(px(6.0))
                                .border(px(1.0))
                                .border_color(tokens.palette.border_strong)
                                .text_size(tokens.font_h3())
                                .font_weight(FontWeight::BOLD)
                                .text_color(tokens.palette.text)
                                .cursor_pointer()
                                .hover(move |style| style.bg(tokens.palette.surface_hover))
                                .child(Icon::default().data(icons::SHUFFLE).with_size(px(16.0)))
                                .child("随机播放"),
                        )
                }),
        );

    // Tab 栏（设计稿 `.tabs`）：下方 1px 分隔线，选中项 2px accent 下划线。
    // 当前只有「曲目」有真实内容，其余 Tab 不提供点击，避免做成点不动的假控件。
    let tabs = div()
        .id("detail-tabs")
        .w_full()
        .flex_none()
        .px(px(32.0))
        .flex()
        .items_center()
        .gap(px(20.0))
        .border_b(px(1.0))
        .border_color(tokens.palette.border)
        .child(
            div()
                .pb(px(12.0))
                .text_size(tokens.font_body())
                .font_weight(FontWeight::BOLD)
                .text_color(tokens.palette.text)
                .border_b(px(2.0))
                .border_color(tokens.accent)
                .child(format!("曲目 {track_count}")),
        );

    div()
        .w_full()
        .flex_none()
        .flex()
        .flex_col()
        .child(hero)
        .child(tabs)
}

/// 播放图标（实心三角）。设计稿 `.tp-play .ico { fill:currentColor; stroke:none }`。
pub(crate) const PLAY_FILLED: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="currentColor" stroke="none"><path d="M7 4.5v15l12-7.5Z"/></svg>"#;
