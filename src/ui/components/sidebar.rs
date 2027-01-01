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
    Styled, div, px,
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
/// 打开歌单条目「更多操作」菜单（窗口坐标 + 窗口尺寸）。
type PlaylistMoreHandler = Rc<
    dyn Fn(
        PlaylistId,
        gpui_kit::Point<gpui_kit::Pixels>,
        gpui_kit::Size<gpui_kit::Pixels>,
        &mut App,
    ),
>;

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
) -> impl IntoElement {
    let tokens = *tokens;
    let on_select: SelectHandler = Rc::new(on_select);
    let on_open_playlist: OpenPlaylistHandler = Rc::new(on_open_playlist);
    let on_playlist_more: PlaylistMoreHandler = Rc::new(on_playlist_more);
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
        .px(px(SIDEBAR_PAD_X))
        .gap(px(2.0));

    column = column.child(group_label(tokens, "发现", "Discover"));

    let mut showing_library_group = false;
    for item in SidebarItem::ALL {
        if !item.is_discover() && !showing_library_group {
            column = column.child(group_label(tokens, "资料库", "Library"));
            showing_library_group = true;
        }
        let handler = Rc::clone(&on_select);
        // 歌单页时主入口不高亮（原型 `active` 为空）。
        let is_selected = active_playlist.is_none() && selected == item;
        column = column.child(nav_item(
            tokens,
            item,
            is_selected,
            count_of(item),
            move |app| handler(item, app),
        ));
    }

    // 歌单分组（原型 `.side-sep` + `.playlist-section`）：可滚动，底部固定设置入口。
    column = column.child(
        div()
            .h(px(1.0))
            .mx(px(12.0))
            .my(px(15.0))
            .flex_none()
            .bg(tokens.palette.line_soft),
    );
    column = column.child(group_label(tokens, "歌单", "Playlists"));

    let mut playlist_area = div()
        .id("sidebar-playlists")
        .flex_1()
        .min_h(px(0.0))
        .flex()
        .flex_col()
        .gap(px(1.0))
        .overflow_y_scroll();

    for playlist in playlists {
        let open_handler = Rc::clone(&on_open_playlist);
        let more_handler = Rc::clone(&on_playlist_more);
        let id = playlist.id;
        playlist_area = playlist_area.child(playlist_entry(
            tokens,
            playlist,
            active_playlist == Some(id),
            move |app| open_handler(id, app),
            move |position, viewport, app| more_handler(id, position, viewport, app),
        ));
    }
    playlist_area = playlist_area.child(new_playlist_entry(tokens, on_new_playlist));
    column = column.child(playlist_area);

    // 设置固定在侧栏底部（原型 `.side-bottom`）。
    let settings_handler = Rc::clone(&on_select);
    column
        .child(
            div()
                .h(px(1.0))
                .mx(px(12.0))
                .my(px(15.0))
                .flex_none()
                .bg(tokens.palette.line_soft),
        )
        .child(nav_item(
            tokens,
            SidebarItem::Settings,
            active_playlist.is_none() && selected == SidebarItem::Settings,
            None,
            move |app| settings_handler(SidebarItem::Settings, app),
        ))
}

/// 侧栏歌单条目：色点 + 名称 + 数量 + 更多按钮（原型 `.playlist-entry`）。
fn playlist_entry(
    tokens: ThemeTokens,
    playlist: &Playlist,
    active: bool,
    on_open: impl Fn(&mut App) + 'static,
    on_more: impl Fn(gpui_kit::Point<gpui_kit::Pixels>, gpui_kit::Size<gpui_kit::Pixels>, &mut App)
    + 'static,
) -> impl IntoElement {
    let tone = resolve_lyric_color(Some(&playlist.tone), tokens.palette.accent);
    let name_color = if active {
        tokens.palette.accent
    } else {
        tokens.palette.text_2
    };
    let playlist_id = playlist.id;
    let playlist_name = playlist.name.clone();
    let track_count = playlist.track_count();
    let more = Rc::new(on_more);

    div()
        .id(SharedString::from(format!(
            "playlist-row-{}",
            playlist_id.raw()
        )))
        .relative()
        .flex_none()
        .h(px(30.0))
        .w_full()
        .flex()
        .items_center()
        .rounded(px(8.0))
        .when(active, |this| this.bg(tokens.palette.accent_soft))
        .when(!active, |this| {
            this.hover(move |style| style.bg(tokens.palette.surface_hover))
        })
        .child(
            div()
                .id(SharedString::from(format!(
                    "playlist-open-{}",
                    playlist_id.raw()
                )))
                .flex_1()
                .min_w(px(0.0))
                .h_full()
                .flex()
                .items_center()
                .gap(px(7.0))
                .pl(px(12.0))
                .cursor_pointer()
                .on_click(move |_, _, app| on_open(app))
                .child(
                    // 色点：10×10 圆角 3，取自歌单主题色（原型 `.playlist-dot`）。
                    div()
                        .w(px(10.0))
                        .h(px(10.0))
                        .flex_none()
                        .rounded(px(3.0))
                        .bg(tone.opacity(0.82)),
                )
                .child(
                    div()
                        .min_w(px(0.0))
                        .flex_1()
                        .truncate()
                        .text_size(tokens.font_micro())
                        .when(active, |this| {
                            this.font_weight(gpui_kit::FontWeight::MEDIUM)
                        })
                        .text_color(name_color)
                        .child(playlist_name),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(tokens.font_badge())
                        .when_some(tokens.font_mono, |this, mono| this.font_family(mono))
                        .text_color(tokens.palette.text_3)
                        .child(format_count(track_count as u64)),
                ),
        )
        .child({
            let more_click = Rc::clone(&more);
            div()
                .id(SharedString::from(format!(
                    "playlist-more-{}",
                    playlist_id.raw()
                )))
                .flex_none()
                .w(px(22.0))
                .h(px(23.0))
                .mr(px(3.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.0))
                .opacity(0.55)
                .text_color(tokens.palette.text_3)
                .cursor_pointer()
                .hover(move |style| {
                    style
                        .bg(tokens.palette.surface_2)
                        .text_color(tokens.palette.text)
                })
                .on_mouse_down(gpui_kit::MouseButton::Left, move |event, window, app| {
                    app.stop_propagation();
                    more_click(event.position, window.viewport_size(), app);
                })
                .child(
                    Icon::default()
                        .data(crate::ui::icons::MORE)
                        .with_size(px(12.0)),
                )
        })
}

/// 「新建歌单」入口（原型 `.playlist-new`）。
fn new_playlist_entry(
    tokens: ThemeTokens,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .id("new-playlist")
        .flex_none()
        .h(px(29.0))
        .mt(px(1.0))
        .px(px(11.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .rounded(px(7.0))
        .text_size(tokens.font_badge())
        .text_color(tokens.palette.text_3)
        .cursor_pointer()
        .hover(move |style| {
            style
                .bg(tokens.palette.surface_hover)
                .text_color(tokens.palette.text)
        })
        .on_click(move |_, _, app| on_click(app))
        .child(
            Icon::default()
                .data(crate::ui::icons::PLUS)
                .with_size(px(12.0)),
        )
        .child("新建歌单")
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
        .px(px(12.0))
        .pt(px(8.0))
        .pb(px(6.0))
        .text_size(tokens.font_micro())
        .text_color(tokens.palette.text_3)
        .child(div().child(label))
        .child(
            div()
                .text_size(tokens.font_micro())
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
        .gap(px(12.0))
        .px(px(12.0))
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
                .with_size(px(18.0))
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
