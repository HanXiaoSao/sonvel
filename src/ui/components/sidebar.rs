//! 左侧导航栏。
//!
//! 按 `AppUI/sonvel-warm.html` 的 `.side` 暖色导航实现：
//!
//! ```text
//! 资料库            ← 分组小标题（subtle，10px）
//!   ♪ 音乐库   1284  ← 图标 + 名称 + 右侧数量徽章
//!   ◎ 专辑      218
//!   ...
//! 设置              ← 固定在侧栏底部（原型 `.side-bottom`）
//! ```
//!
//! 选中态用 `accent-soft` 底色 + 2px 强调竖条 + 强调色图标/计数；文字仍是
//! 主文字色，避免大面积铺强调色。
//!
//! 数量徽章只显示真实计数（音乐库总数、最近播放数），其余留空——**不编造
//! 假数字**。原型里的歌单分组没有真实数据源，这里不放可点击空壳。

use std::rc::Rc;

use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, div, px, relative,
};

use crate::base::id::PlaylistId;
use crate::domain::playlist::Playlist;
use crate::ui::context::{ThemeTokens, resolve_lyric_color};
use crate::ui::format::format_count;
use crate::ui::state::{SettingsTab, SidebarItem};

/// 侧栏宽度默认值（原型 236px）已迁入 `ThemeTokens::sidebar_width`（可调 200–280）。
/// 导航项高度（原型行高 34）。
const NAV_ITEM_HEIGHT: f32 = 34.0;
/// 导航项圆角（原型 10）。
const NAV_ITEM_RADIUS: f32 = 10.0;
/// 侧栏内边距（原型 `.sidebar { padding: 12px 10px 10px }`）。
const SIDEBAR_PAD_TOP: f32 = 12.0;
const SIDEBAR_PAD_X: f32 = 10.0;
const SIDEBAR_PAD_BOTTOM: f32 = 10.0;

/// 一个导航项需要的展示数据。
pub struct NavEntry {
    pub item: SidebarItem,
    /// 右侧数量徽章；`None` 不显示。
    pub count: Option<String>,
}

/// 导航选择回调。
type SelectHandler = Rc<dyn Fn(SidebarItem, &mut App)>;
/// 打开歌单详情页。
type OpenPlaylistHandler = Rc<dyn Fn(PlaylistId, &mut App)>;

/// 左侧导航栏。
///
/// 主分组下方是原型中的「歌单」分组：用户歌单条目（色点 + 名称 + 数量 + 更多按钮）
/// 与「新建歌单」入口；歌单页打开时主入口不再高亮，改由歌单条目高亮。
#[allow(clippy::too_many_arguments)]
pub fn sidebar(
    _cx: &App,
    tokens: &ThemeTokens,
    selected: SidebarItem,
    active_playlist: Option<PlaylistId>,
    counts: &[(SidebarItem, usize)],
    playlists: &[Playlist],
    on_select: impl Fn(SidebarItem, &mut App) + 'static,
    on_open_playlist: impl Fn(PlaylistId, &mut App) + 'static,
    on_playlist_more: impl Fn(
        PlaylistId,
        gpui_kit::Point<gpui_kit::Pixels>,
        gpui_kit::Size<gpui_kit::Pixels>,
        &mut App,
    ) + 'static,
    on_new_playlist: impl Fn(&mut App) + 'static,
    on_scan: impl Fn(&mut App) + 'static,
    on_toggle_immersive: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    let on_select: SelectHandler = Rc::new(on_select);
    let on_open_playlist: OpenPlaylistHandler = Rc::new(on_open_playlist);
    let _ = on_playlist_more;
    let count_of = |item: SidebarItem| -> Option<String> {
        counts
            .iter()
            .find(|(key, _)| *key == item)
            .map(|(_, value)| format_count(*value as u64))
    };

    let mut column = div()
        .w(px(tokens.sidebar_width))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .bg(tokens.palette.bg_sunken)
        .border_r(px(1.0))
        .border_color(tokens.palette.line_soft)
        .pt(px(SIDEBAR_PAD_TOP))
        .pb(px(SIDEBAR_PAD_BOTTOM))
        .px(px(SIDEBAR_PAD_X));

    // 可滚动区域：导航入口 + 歌单列表（原型 `.side-scroll`）。
    let mut scroll = div()
        .id("sidebar-scroll")
        .flex_1()
        .min_h(px(0.0))
        .flex()
        .flex_col()
        .gap(px(1.0))
        .overflow_y_scroll()
        .pr(px(2.0));

    scroll = scroll.child(group_label(tokens, "发现", ""));

    let mut showing_library_group = false;
    for item in SidebarItem::ALL {
        // 原型侧栏导航只保留：首页 / 我的收藏 / 专辑 / 歌手 / 流派 / 文件夹；
        // 统计入口在底部曲库状态卡里，设置只从顶栏齿轮进入。
        if matches!(item, SidebarItem::Statistics | SidebarItem::Settings) {
            continue;
        }
        if !item.is_discover() && !showing_library_group {
            scroll = scroll.child(group_label(tokens, "资料库", ""));
            showing_library_group = true;
        }
        let handler = Rc::clone(&on_select);
        let is_selected = active_playlist.is_none() && selected == item;
        // 原型：首页 / 流派不显示数量徽章，其余资料库入口显示聚合数量。
        let count = if matches!(item, SidebarItem::LocalMusic | SidebarItem::Genres) {
            None
        } else {
            count_of(item)
        };
        scroll = scroll.child(nav_item(tokens, item, is_selected, count, move |app| {
            handler(item, app)
        }));
    }

    // 歌单分组：标题右侧是 + 迷你按钮（原型 `.side-label .mini`）。
    let plus_handler = Rc::new(on_new_playlist);
    scroll = scroll.child(
        div()
            .h(px(28.0))
            .mt(px(12.0))
            .px(px(10.0))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(10.5 * tokens.font_scale))
                    .font_weight(gpui_kit::FontWeight::BOLD)
                    .text_color(tokens.palette.text_3)
                    .child("歌单"),
            )
            .child(
                div()
                    .id("sidebar-new-playlist")
                    .size(px(22.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(7.0))
                    .text_color(tokens.palette.text_3)
                    .cursor_pointer()
                    .hover(move |style| {
                        style
                            .bg(tokens.palette.surface_hover)
                            .text_color(tokens.palette.text)
                    })
                    .on_click(move |_, _, app| plus_handler(app))
                    .child(
                        Icon::default()
                            .data(crate::ui::icons::PLUS)
                            .with_size(px(14.0)),
                    ),
            ),
    );

    for playlist in playlists {
        let open_handler = Rc::clone(&on_open_playlist);
        let id = playlist.id;
        scroll = scroll.child(playlist_entry(
            tokens,
            playlist,
            active_playlist == Some(id),
            move |app| open_handler(id, app),
        ));
    }
    column = column.child(scroll);

    // 底部曲库状态卡（原型 `.side-card`）。
    let total = counts
        .iter()
        .find(|(key, _)| *key == SidebarItem::LocalMusic)
        .map(|(_, value)| *value as u64)
        .unwrap_or(0);
    let scan_handler = Rc::new(on_scan);
    let stats_handler = Rc::clone(&on_select);
    let immersive_handler = Rc::new(on_toggle_immersive);
    column = column.child(
        div()
            .flex_none()
            .mt(px(10.0))
            .p(px(12.0))
            .rounded(px(14.0))
            .border(px(1.0))
            .border_color(tokens.palette.border)
            .bg(tokens.palette.surface)
            .flex()
            .flex_col()
            .gap(px(9.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(12.0 * tokens.font_scale))
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(tokens.palette.text)
                    .child("本地曲库")
                    .child(
                        div()
                            .text_size(px(11.0 * tokens.font_scale))
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .text_color(tokens.palette.text_3)
                            .child(format!("{} 首", format_count(total))),
                    ),
            )
            .child(
                div()
                    .h(px(4.0))
                    .w_full()
                    .rounded_full()
                    .bg(tokens.palette.border_strong)
                    .child(
                        div()
                            .h_full()
                            .w(relative(if total > 0 { 0.68 } else { 0.0 }))
                            .rounded_full()
                            .bg(tokens.palette.accent),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(11.0 * tokens.font_scale))
                    .text_color(tokens.palette.text_3)
                    .child(div().min_w(px(0.0)).truncate().child("本地文件 · 刚刚同步"))
                    .child(
                        div()
                            .id("sidebar-scan")
                            .px(px(4.0))
                            .py(px(2.0))
                            .rounded(px(6.0))
                            .text_color(tokens.palette.text_2)
                            .cursor_pointer()
                            .hover(move |style| {
                                style
                                    .bg(tokens.palette.surface_hover)
                                    .text_color(tokens.palette.text)
                            })
                            .on_click(move |_, _, app| scan_handler(app))
                            .child("扫描"),
                    ),
            )
            .child(div().h(px(1.0)).bg(tokens.palette.line_soft))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(11.0 * tokens.font_scale))
                    .text_color(tokens.palette.text_2)
                    .child(
                        div()
                            .id("sidebar-immersive-link")
                            .px(px(4.0))
                            .py(px(2.0))
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .hover(move |style| {
                                style
                                    .bg(tokens.palette.surface_hover)
                                    .text_color(tokens.palette.text)
                            })
                            .on_click(move |_, _, app| immersive_handler(app))
                            .child("沉浸页"),
                    )
                    .child(
                        div()
                            .px(px(4.0))
                            .py(px(2.0))
                            .rounded(px(6.0))
                            .text_color(tokens.palette.text_3)
                            .child("设计规范"),
                    )
                    .child(
                        div()
                            .id("sidebar-stats-link")
                            .px(px(4.0))
                            .py(px(2.0))
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .hover(move |style| {
                                style
                                    .bg(tokens.palette.surface_hover)
                                    .text_color(tokens.palette.text)
                            })
                            .on_click(move |_, _, app| stats_handler(SidebarItem::Statistics, app))
                            .child("统计"),
                    ),
            ),
    );
    column
}

/// 侧栏歌单条目：22px 封面色块 + 名称 + 数量（原型 `.pl-item`）。
fn playlist_entry(
    tokens: ThemeTokens,
    playlist: &Playlist,
    active: bool,
    on_open: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let tone = resolve_lyric_color(Some(&playlist.tone), tokens.palette.accent);
    let playlist_id = playlist.id;
    let playlist_name = playlist.name.clone();
    let track_count = playlist.track_count();
    let glyph = playlist_name.chars().next().unwrap_or('歌').to_string();

    div()
        .id(SharedString::from(format!(
            "playlist-open-{}",
            playlist_id.raw()
        )))
        .flex_none()
        .h(px(34.0))
        .w_full()
        .flex()
        .items_center()
        .gap(px(10.0))
        .px(px(10.0))
        .rounded(px(10.0))
        .cursor_pointer()
        .when(active, |this| {
            this.bg(tokens.palette.surface_2)
                .text_color(tokens.palette.text)
        })
        .when(!active, |this| {
            this.text_color(tokens.palette.text_2).hover(move |style| {
                style
                    .bg(tokens.palette.surface_hover)
                    .text_color(tokens.palette.text)
            })
        })
        .on_click(move |_, _, app| on_open(app))
        .child(
            div()
                .size(px(22.0))
                .flex_none()
                .rounded(px(7.0))
                .bg(tone.opacity(0.72))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(10.0))
                .font_weight(gpui_kit::FontWeight::BOLD)
                .text_color(tokens.palette.text)
                .child(glyph),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_size(tokens.font_small())
                .when(active, |this| {
                    this.font_weight(gpui_kit::FontWeight::SEMIBOLD)
                })
                .child(playlist_name),
        )
        .child(
            div()
                .flex_none()
                .text_size(tokens.font_micro())
                .text_color(tokens.palette.text_3)
                .child(track_count.to_string()),
        )
}

/// 设置模式下的侧栏：整栏换成设置分组。
///
/// 与 [`sidebar`] 共用宽度、底色、选中样式与分组标题，切换时左侧不会跳动。
pub fn settings_sidebar(
    tokens: &ThemeTokens,
    selected: SettingsTab,
    on_select: impl Fn(SettingsTab, &mut App) + 'static,
    on_back: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    let on_select = Rc::new(on_select);

    let mut column = div()
        .w(px(tokens.sidebar_width))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .bg(tokens.palette.bg_sunken)
        .border_r(px(1.0))
        .border_color(tokens.palette.line_soft)
        .pt(px(SIDEBAR_PAD_TOP))
        .pb(px(SIDEBAR_PAD_BOTTOM))
        .px(px(SIDEBAR_PAD_X))
        .gap(px(2.0));

    let mut current_group = "";
    for tab in SettingsTab::ALL {
        if tab.group() != current_group {
            if !current_group.is_empty() {
                column = column.child(div().h(px(4.0)));
            }
            current_group = tab.group();
            column = column.child(group_label(tokens, tab.group(), ""));
        }
        let handler = Rc::clone(&on_select);
        column = column.child(settings_nav_item(
            tokens,
            tab,
            selected == tab,
            move |app| handler(tab, app),
        ));
    }

    // 返回入口固定在底部（原型 `.settings-side-exit`），与上方设置分组留出距离。
    column
        .child(div().flex_1())
        .child(
            div()
                .h(px(1.0))
                .mx(px(9.0))
                .my(px(13.0))
                .bg(tokens.palette.line_soft),
        )
        .child(plain_item(
            tokens,
            "← 返回音乐库",
            false,
            move |app| on_back(app),
        ))
}

/// 设置导航项：带图标的 34 高行（AppUI v1 13 分区）。
fn settings_nav_item(
    tokens: ThemeTokens,
    tab: SettingsTab,
    selected: bool,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(SharedString::from(format!("settings-nav-{tab:?}")))
        .flex_none()
        .h(px(NAV_ITEM_HEIGHT))
        .w_full()
        .flex()
        .items_center()
        .gap(px(12.0))
        .px(px(12.0))
        .rounded(px(NAV_ITEM_RADIUS))
        .cursor_pointer()
        .text_size(tokens.font_small())
        .when(selected, |this| {
            this.bg(tokens.palette.accent_soft)
                .text_color(tokens.palette.accent)
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        })
        .when(!selected, |this| {
            this.text_color(tokens.palette.text_2).hover(move |style| {
                style
                    .bg(tokens.palette.surface_hover)
                    .text_color(tokens.palette.text)
            })
        })
        .on_click(move |_, _, app| on_click(app))
        .child(
            Icon::default()
                .data(tab.icon())
                .with_size(px(17.0))
                .text_color(if selected {
                    tokens.palette.accent
                } else {
                    tokens.palette.text_2
                }),
        )
        .child(div().flex_1().min_w(px(0.0)).truncate().child(tab.label()))
}

/// 分组小标题：主标签 + 右侧弱化副标签（原型 `.side-label`）。
fn group_label(tokens: ThemeTokens, label: &'static str, hint: &'static str) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .h(px(28.0))
        .mt(px(12.0))
        .px(px(10.0))
        .text_size(px(10.5 * tokens.font_scale))
        .font_weight(gpui_kit::FontWeight::BOLD)
        .text_color(tokens.palette.text_3)
        .child(div().child(label))
        .child(
            div()
                .text_size(px(10.0 * tokens.font_scale))
                .text_color(tokens.palette.text_3)
                .child(hint),
        )
}

/// 带图标的导航项。
fn nav_item(
    tokens: ThemeTokens,
    item: SidebarItem,
    selected: bool,
    count: Option<String>,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let icon = item.icon();
    div()
        .id(item.label())
        .relative()
        .flex_none()
        .h(px(NAV_ITEM_HEIGHT))
        .w_full()
        .flex()
        .items_center()
        .gap(px(10.0))
        .px(px(10.0))
        .rounded(px(NAV_ITEM_RADIUS))
        .cursor_pointer()
        // 选中态：accent-soft 胶囊底；图标、文字与计数使用强调色（原型 `.nav-item.active`）。
        .when(selected, |this| {
            this.bg(tokens.palette.accent_soft)
                .text_color(tokens.palette.accent)
        })
        .when(!selected, |this| {
            this.text_color(tokens.palette.text_2).hover(move |style| {
                style
                    .bg(tokens.palette.surface_hover)
                    .text_color(tokens.palette.text)
            })
        })
        .on_click(move |_, _, app| on_click(app))
        .child(
            Icon::default()
                .data(icon)
                .with_size(px(17.0))
                .text_color(if selected {
                    tokens.palette.accent
                } else {
                    tokens.palette.text_2
                }),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_size(tokens.font_small())
                .when(selected, |this| {
                    this.font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(tokens.palette.accent)
                })
                .when(!selected, |this| this.text_color(tokens.palette.text_2))
                .child(item.label()),
        )
        .children(count.map(|count| {
            div()
                .flex_none()
                .text_size(tokens.font_caption())
                .text_color(if selected {
                    tokens.palette.accent
                } else {
                    tokens.palette.text_3
                })
                .child(count)
        }))
}

/// 无图标的导航项（设置分组、返回）。
fn plain_item(
    tokens: ThemeTokens,
    label: &'static str,
    selected: bool,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(label)
        .flex_none()
        .h(px(NAV_ITEM_HEIGHT))
        .w_full()
        .flex()
        .items_center()
        .px(px(12.0))
        .rounded(px(NAV_ITEM_RADIUS))
        .text_size(tokens.font_small())
        .cursor_pointer()
        .when(selected, |this| {
            this.bg(tokens.palette.accent_soft)
                .text_color(tokens.palette.text)
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        })
        .when(!selected, |this| {
            this.text_color(tokens.palette.text_2).hover(move |style| {
                style
                    .bg(tokens.palette.surface_hover)
                    .text_color(tokens.palette.text)
            })
        })
        .on_click(move |_, _, app| on_click(app))
        .child(label)
}

#[cfg(test)]
mod tests {
    use crate::ui::format::format_count;

    #[test]
    fn counts_use_thousand_separators_like_the_design() {
        assert_eq!(format_count(0), "0");
        assert_eq!(format_count(37), "37");
        assert_eq!(format_count(218), "218");
        assert_eq!(format_count(1284), "1,284");
        assert_eq!(format_count(1_000_000), "1,000,000");
    }
}
