//! 歌单详情页头部与信息行（对齐原型 `.playlist-hero` / `.playlist-meta-line`）。
//!
//! 歌单页的曲目列表继续复用 `track_list`，这里只负责歌单独有的封面渐变块、
//! 标题层级、操作按钮与「N 首曲目 · 约 M 分钟 / 筛选歌单」信息行。

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::ui::context::{ThemeTokens, resolve_lyric_color};
use crate::ui::icons;

/// 歌单封面块边长（原型 `.playlist-sleeve { 166px }`）。
const SLEEVE_SIZE: f32 = 166.0;
/// 歌单页左右留白（与曲目列表的页面留白一致）。
const PAGE_PAD_X: f32 = 32.0;

/// 歌单详情页头部：封面渐变块 + 标题 + 操作按钮。
#[allow(clippy::too_many_arguments)]
pub(crate) fn playlist_hero(
    tokens: &ThemeTokens,
    name: &str,
    tone: &str,
    on_play: impl Fn(&mut App) + 'static,
    on_shuffle: impl Fn(&mut App) + 'static,
    on_rename: impl Fn(&mut App) + 'static,
    on_delete: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    // 歌单主题色是用户数据（原型 5 色列表之一），解析失败回退到强调色。
    let tone_color = resolve_lyric_color(Some(tone), tokens.palette.accent);

    div()
        .w_full()
        .flex_none()
        .flex()
        .items_end()
        .gap(px(24.0))
        .px(px(PAGE_PAD_X))
        .pt(px(27.0))
        .pb(px(21.0))
        // 左侧封面块：外框 4px 留白 + 圆角 15，内部色块圆角 12（原型 `.playlist-sleeve`）。
        .child(
            div()
                .w(px(SLEEVE_SIZE))
                .h(px(SLEEVE_SIZE))
                .flex_none()
                .rounded(px(15.0))
                .p(px(4.0))
                .bg(tokens.palette.surface_2)
                .child(
                    div()
                        .w_full()
                        .h_full()
                        .rounded(px(12.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(tone_color.opacity(0.88))
                        .text_color(tokens.palette.tone_ink)
                        .child(
                            Icon::default()
                                .data(icons::MUSIC)
                                .with_size(px(55.0)),
                        ),
                ),
        )
        // 右侧文案与操作列。
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .items_start()
                .gap(px(8.0))
                .child(
                    // 眉题：细线 + PLAYLIST + 衬线斜体中文（原型 `.eyebrow`）。
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.0))
                        .child(
                            div()
                                .w(px(18.0))
                                .h(px(1.0))
                                .flex_none()
                                .bg(tokens.palette.border),
                        )
                        .child(
                            div()
                                .text_size(tokens.font_badge())
                                .when_some(tokens.font_mono, |this, mono| this.font_family(mono))
                                .text_color(tokens.palette.text_3)
                                .child("PLAYLIST"),
                        )
                        .child(
                            div()
                                .text_size(tokens.font_badge())
                                .when_some(tokens.font_serif, |this, family| {
                                    this.font_family(family)
                                })
                                .italic()
                                .text_color(tokens.palette.text_3)
                                .child("/ 我的歌单"),
                        ),
                )
                .child(
                    // 标题：中文主标题 + 英文衬线斜体副标题。
                    div()
                        .flex()
                        .items_end()
                        .gap(px(12.0))
                        .min_w(px(0.0))
                        .child(
                            div()
                                .min_w(px(0.0))
                                .truncate()
                                .text_size(tokens.font_display())
                                .font_weight(FontWeight::BOLD)
                                .text_color(tokens.palette.text)
                                .child(name.to_owned()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(tokens.font_h1())
                                .font_weight(FontWeight::NORMAL)
                                .when_some(tokens.font_serif, |this, family| {
                                    this.font_family(family)
                                })
                                .italic()
                                .text_color(tokens.palette.text_2)
                                .child("For this moment"),
                        ),
                )
                .child(
                    div()
                        .text_size(tokens.font_micro())
                        .text_color(tokens.palette.text_2)
                        .child("自己挑的声音，按喜欢的顺序放在一起。右键歌单可重命名或删除，右键歌曲更多操作。"),
                )
                .child(
                    div()
                        .mt(px(5.0))
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(playlist_button(
                            tokens,
                            "playlist-play",
                            icons::PLAY,
                            "播放歌单",
                            PlaylistButtonStyle::Primary,
                            on_play,
                        ))
                        .child(playlist_button(
                            tokens,
                            "playlist-shuffle",
                            icons::SHUFFLE,
                            "随机播放",
                            PlaylistButtonStyle::Ghost,
                            on_shuffle,
                        ))
                        .child(playlist_button(
                            tokens,
                            "playlist-rename",
                            icons::EDIT,
                            "重命名",
                            PlaylistButtonStyle::Text,
                            on_rename,
                        ))
                        .child(playlist_button(
                            tokens,
                            "playlist-delete",
                            icons::TRASH,
                            "删除",
                            PlaylistButtonStyle::DangerText,
                            on_delete,
                        )),
                ),
        )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlaylistButtonStyle {
    Primary,
    Ghost,
    Text,
    DangerText,
}

fn playlist_button(
    tokens: ThemeTokens,
    id: &'static str,
    icon: &'static [u8],
    label: &'static str,
    style: PlaylistButtonStyle,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let button = div()
        .id(id)
        .h(px(32.0))
        .flex()
        .items_center()
        .gap(px(6.0))
        .rounded(px(8.0))
        .text_size(tokens.font_micro())
        .cursor_pointer()
        .on_click(move |_, _, app| on_click(app))
        .child(Icon::default().data(icon).with_size(px(14.0)))
        .child(label);

    match style {
        PlaylistButtonStyle::Primary => button
            .px(px(12.0))
            .bg(tokens.palette.accent)
            .text_color(tokens.palette.accent_fg)
            .font_weight(FontWeight::SEMIBOLD)
            .hover(move |style| style.bg(tokens.palette.accent.opacity(0.9))),
        PlaylistButtonStyle::Ghost => button
            .px(px(12.0))
            .border(px(1.0))
            .border_color(tokens.palette.border_strong)
            .text_color(tokens.palette.text)
            .font_weight(FontWeight::MEDIUM)
            .hover(move |style| style.bg(tokens.palette.surface_hover)),
        PlaylistButtonStyle::Text => button
            .px(px(8.0))
            .text_color(tokens.palette.text_2)
            .hover(move |style| style.bg(tokens.palette.surface_hover)),
        PlaylistButtonStyle::DangerText => button
            .px(px(8.0))
            .text_color(tokens.palette.danger)
            .hover(move |style| style.bg(tokens.palette.danger.opacity(0.1))),
    }
}

/// 歌单信息行：「N 首曲目 · 约 M 分钟」+ 右侧「筛选歌单」输入框与清除按钮。
pub(crate) fn playlist_meta_line(
    tokens: &ThemeTokens,
    track_count: usize,
    minutes: u64,
    filter_query: &str,
    filter_input: Entity<InputState>,
    on_clear_filter: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;

    div()
        .w_full()
        .flex_none()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(13.0))
        .pl(px(PAGE_PAD_X + 12.0))
        .pr(px(PAGE_PAD_X + 28.0))
        .pt(px(11.0))
        .pb(px(9.0))
        .border_t(px(1.0))
        .border_b(px(1.0))
        .border_color(tokens.palette.line_soft)
        .child(
            div()
                .text_size(tokens.font_micro())
                .text_color(tokens.palette.text_3)
                .child(format!("{track_count} 首曲目 · 约 {minutes} 分钟")),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(tokens.font_badge())
                        .text_color(tokens.palette.text_3)
                        .child("筛选歌单"),
                )
                .child(
                    div()
                        .w(px(140.0))
                        .h(px(26.0))
                        .px(px(7.0))
                        .flex()
                        .items_center()
                        .rounded(px(6.0))
                        .border(px(1.0))
                        .border_color(tokens.palette.line_soft)
                        .bg(tokens.palette.field)
                        .child(
                            Input::new(&filter_input)
                                .id("playlist-filter")
                                .aria_label("筛选歌单")
                                .appearance(false)
                                .bordered(false)
                                .focus_bordered(false)
                                .w_full()
                                .text_size(tokens.font_micro())
                                .text_color(tokens.palette.text),
                        ),
                )
                .when(!filter_query.is_empty(), |this| {
                    this.child(
                        div()
                            .id("playlist-filter-clear")
                            .w(px(21.0))
                            .h(px(22.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(5.0))
                            .text_color(tokens.palette.text_3)
                            .cursor_pointer()
                            .hover(move |style| {
                                style
                                    .bg(tokens.palette.surface_hover)
                                    .text_color(tokens.palette.text)
                            })
                            .on_click(move |_, window, app| on_clear_filter(window, app))
                            .child(Icon::default().data(icons::X).with_size(px(11.0))),
                    )
                }),
        )
}
