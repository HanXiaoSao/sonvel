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

/// 歌单封面块边长（原型 `.pl-cover { 196px }`）。
const SLEEVE_SIZE: f32 = 196.0;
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
                .rounded(px(22.0))
                .p(px(3.0))
                .bg(tokens.palette.surface_2)
                .child(
                    div()
                        .w_full()
                        .h_full()
                        .rounded(px(19.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(tone_color.opacity(0.88))
                        .text_color(tokens.palette.tone_ink)
                        .child(
                            div()
                                .text_size(px(104.0))
                                .font_weight(FontWeight::BOLD)
                                .child(name.chars().next().unwrap_or('歌').to_string()),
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
                    // 眉题：Playlist + 由你创建徽章（原型 `.pl-kicker`）。
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(tokens.font_badge())
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.palette.text_3)
                                .child("Playlist"),
                        )
                        .child(
                            div()
                                .h(px(20.0))
                                .px(px(7.0))
                                .flex()
                                .items_center()
                                .rounded(px(6.0))
                                .bg(tokens.palette.surface_2)
                                .text_size(tokens.font_badge())
                                .text_color(tokens.palette.text_2)
                                .child("由你创建"),
                        ),
                )
                .child(
                    div()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(px(38.0 * tokens.font_scale))
                        .font_weight(FontWeight::BOLD)
                        .text_color(tokens.palette.text)
                        .child(name.to_owned()),
                )
                .child(
                    div()
                        .max_w(px(600.0))
                        .text_size(tokens.font_body())
                        .text_color(tokens.palette.text_2)
                        .child("给还不想睡的耳朵：自己挑的声音，按喜欢的顺序放在一起。右键歌单可重命名或删除，右键歌曲更多操作。"),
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
                            "播放",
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
/// 歌单工具栏：筛选胶囊（全部 / 未匹配 / 最近添加）+ 批量管理 + 导入 / 同步。
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn playlist_chip_bar(
    tokens: &ThemeTokens,
    count: usize,
    minutes: u64,
    chip: crate::ui::state::PlaylistChip,
    batch: bool,
    on_chip: std::sync::Arc<dyn Fn(crate::ui::state::PlaylistChip, &mut App) + 'static>,
    on_batch: std::sync::Arc<dyn Fn(&mut App) + 'static>,
    on_import: std::sync::Arc<dyn Fn(&mut App) + 'static>,
) -> impl IntoElement {
    let tokens = *tokens;
    let chips = [
        (crate::ui::state::PlaylistChip::All, "全部"),
        (crate::ui::state::PlaylistChip::Unmatched, "未匹配"),
        (crate::ui::state::PlaylistChip::Recent, "最近添加"),
    ]
    .into_iter()
    .map(|(value, label)| {
        let active = chip == value;
        let cb = std::sync::Arc::clone(&on_chip);
        div()
            .id(gpui_kit::SharedString::from(format!(
                "playlist-chip-{label}"
            )))
            .h(px(28.0))
            .px(px(11.0))
            .flex()
            .items_center()
            .rounded_full()
            .border(px(1.0))
            .border_color(if active {
                tokens.palette.accent_line
            } else {
                tokens.palette.border
            })
            .bg(if active {
                tokens.palette.accent_soft
            } else {
                tokens.palette.surface_2
            })
            .text_size(tokens.font_caption())
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(if active {
                tokens.palette.accent
            } else {
                tokens.palette.text_2
            })
            .cursor_pointer()
            .on_click(move |_, _, app| cb(value, app))
            .child(label)
    });
    div()
        .w_full()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(8.0))
        .px(px(PAGE_PAD_X))
        .pt(px(10.0))
        .pb(px(4.0))
        .child(div().flex().items_center().gap(px(8.0)).children(chips))
        .child(
            div()
                .flex_1()
                .text_size(tokens.font_caption())
                .text_color(tokens.palette.text_3)
                .child(format!("{count} 首 · {minutes} 分钟")),
        )
        .child({
            let cb = std::sync::Arc::clone(&on_import);
            text_action(
                &tokens,
                "playlist-import-open",
                icons::PLUS,
                "导入 / 同步",
                cb,
            )
        })
        .child({
            let cb = std::sync::Arc::clone(&on_batch);
            text_action(
                &tokens,
                "playlist-batch-toggle",
                icons::CHECK,
                if batch {
                    "退出批量"
                } else {
                    "批量管理"
                },
                cb,
            )
        })
}

fn text_action(
    tokens: &ThemeTokens,
    id: &'static str,
    icon: &'static [u8],
    label: &'static str,
    on_click: std::sync::Arc<dyn Fn(&mut App) + 'static>,
) -> impl IntoElement {
    let tokens = *tokens;
    div()
        .id(id)
        .h(px(30.0))
        .px(px(10.0))
        .flex()
        .items_center()
        .gap(px(6.0))
        .rounded(px(9.0))
        .border(px(1.0))
        .border_color(tokens.palette.border)
        .bg(tokens.palette.surface_2)
        .text_size(tokens.font_caption())
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens.palette.text)
        .cursor_pointer()
        .hover(move |style| style.bg(tokens.palette.surface_3))
        .on_click(move |_, _, app| on_click(app))
        .child(Icon::default().data(icon).with_size(px(13.0)))
        .child(label)
}

/// 歌单批量管理面板：逐行勾选 + 全选 / 取消全选 / 移除所选 / 完成。
#[allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::arc_with_non_send_sync
)]
pub(crate) fn playlist_batch_panel(
    tokens: &ThemeTokens,
    tracks: &[crate::domain::track::TrackSummary],
    selected: &std::collections::HashSet<crate::base::id::TrackId>,
    on_toggle: std::sync::Arc<dyn Fn(crate::base::id::TrackId, &mut App) + 'static>,
    on_select_all: std::sync::Arc<dyn Fn(&[crate::base::id::TrackId], bool, &mut App) + 'static>,
    on_remove: std::sync::Arc<dyn Fn(&mut App) + 'static>,
    on_exit: std::sync::Arc<dyn Fn(&mut App) + 'static>,
) -> gpui_kit::AnyElement {
    let tokens = *tokens;
    let selected_count = selected.len();
    let action = |id: &'static str,
                  label: &'static str,
                  primary: bool,
                  danger: bool,
                  cb: std::sync::Arc<dyn Fn(&mut App) + 'static>| {
        div()
            .id(id)
            .h(px(32.0))
            .px(px(12.0))
            .flex()
            .items_center()
            .rounded(px(9.0))
            .border(px(1.0))
            .border_color(if primary {
                tokens.palette.accent_line
            } else {
                tokens.palette.border
            })
            .bg(if primary {
                tokens.palette.accent_soft
            } else {
                tokens.palette.surface_2
            })
            .text_size(tokens.font_caption())
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(if danger {
                tokens.palette.danger
            } else if primary {
                tokens.palette.accent
            } else {
                tokens.palette.text
            })
            .cursor_pointer()
            .on_click(move |_, _, app| cb(app))
            .child(label)
    };
    let rows = tracks.iter().map(|track| {
        let is_selected = selected.contains(&track.id);
        let cb = std::sync::Arc::clone(&on_toggle);
        let id = track.id;
        div()
            .id(gpui_kit::SharedString::from(format!(
                "playlist-batch-row-{}",
                id.raw()
            )))
            .w_full()
            .h(px(48.0))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.0))
            .px(px(10.0))
            .rounded(px(10.0))
            .cursor_pointer()
            .when(is_selected, |this| this.bg(tokens.palette.accent_soft))
            .when(!is_selected, |this| {
                this.hover(move |style| style.bg(tokens.palette.surface_hover))
            })
            .on_click(move |_, _, app| cb(id, app))
            .child(
                div()
                    .size(px(16.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.0))
                    .border(px(1.5))
                    .border_color(if is_selected {
                        tokens.palette.accent
                    } else {
                        tokens.palette.border_strong
                    })
                    .bg(if is_selected {
                        tokens.palette.accent
                    } else {
                        tokens.palette.surface
                    })
                    .text_color(tokens.palette.accent_fg)
                    .when(is_selected, |this| {
                        this.child(Icon::default().data(icons::CHECK).with_size(px(11.0)))
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .truncate()
                            .text_size(tokens.font_small())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.palette.text)
                            .child(track.title.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(tokens.font_caption())
                            .text_color(tokens.palette.text_3)
                            .child(track.artist.clone()),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(tokens.font_caption())
                    .text_color(tokens.palette.text_3)
                    .child(crate::ui::format::format_time(track.duration)),
            )
    });
    let all_ids: Vec<_> = tracks.iter().map(|track| track.id).collect();
    let ids_for_select = std::sync::Arc::new(all_ids);
    div()
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .px(px(PAGE_PAD_X))
        .pt(px(12.0))
        .pb(px(16.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .text_size(tokens.font_small())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.palette.text)
                        .child(format!(
                            "批量管理 · 已选 {selected_count} / {} 首",
                            tracks.len()
                        )),
                )
                .child(action("playlist-batch-all", "全选", false, false, {
                    let cb = std::sync::Arc::clone(&on_select_all);
                    let ids = std::sync::Arc::clone(&ids_for_select);
                    std::sync::Arc::new(move |app: &mut App| cb(&ids, true, app))
                }))
                .child(action(
                    "playlist-batch-none",
                    "取消全选",
                    false,
                    false,
                    {
                        let cb = std::sync::Arc::clone(&on_select_all);
                        let ids = std::sync::Arc::clone(&ids_for_select);
                        std::sync::Arc::new(move |app: &mut App| cb(&ids, false, app))
                    },
                ))
                .child(action(
                    "playlist-batch-remove",
                    "移除所选",
                    false,
                    selected_count > 0,
                    on_remove,
                ))
                .child(action("playlist-batch-exit", "完成", true, false, on_exit)),
        )
        .child(
            div()
                .id("playlist-batch-scroll")
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(tokens.font_caption())
                        .text_color(tokens.palette.text_3)
                        .pb(px(4.0))
                        .child("点击歌曲行勾选 / 取消勾选；全选作用于当前筛选结果。"),
                )
                .children(rows),
        )
        .into_any_element()
}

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
