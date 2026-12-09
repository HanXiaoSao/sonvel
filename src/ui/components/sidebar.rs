//! 左侧导航栏。
//!
//! 结构照设计稿 `01-home` / `13-design-system`：
//!
//! ```text
//! 资料库            ← 分组小标题（text-3，11px）
//!   ♪ 音乐库   1284  ← 图标 + 名称 + 右侧数量徽章
//!   ◎ 专辑      218
//!   ...
//! 我的歌单
//!   ▪ 深夜驾驶
//! ```
//!
//! 选中态用 `accent-soft` 底色 + `accent` 前景色，这是设计稿里强调色的
//! 四类语义之一（当前播放 / 选中 / 主操作 / 焦点环）。
//!
//! 数量徽章（1284 / 218 / 37）是设计稿很重要的一层信息：它让用户在不切换
//! 页面的前提下知道每类有多少内容。当前只有「音乐库 / 收藏 / 最近播放」
//! 有真实计数，其余留空——**不编造假数字**。

use std::rc::Rc;

use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div,
    px,
};

use crate::ui::context::ThemeTokens;
use crate::ui::icons;
use crate::ui::state::{SettingsTab, SidebarItem};

/// 侧栏宽度（设计稿 `--sidebar-w`）。
const SIDEBAR_WIDTH: f32 = 236.0;
/// 导航项高度。
const NAV_ITEM_HEIGHT: f32 = 34.0;
/// 导航项圆角。
const NAV_ITEM_RADIUS: f32 = 8.0;

/// 一个导航项需要的展示数据。
pub struct NavEntry {
    pub item: SidebarItem,
    /// 右侧数量徽章；`None` 不显示。
    pub count: Option<String>,
}

/// 导航选择回调。
type SelectHandler = Rc<dyn Fn(SidebarItem, &mut App)>;

/// 设计稿 `01-home` 侧栏「我的歌单」分组的静态展示项。
///
/// 项目当前没有持久化歌单，这一组只做视觉占位（对应设计稿的 5 个色块圆点），
/// 点击暂无动作。等歌单数据落地后再把这里换成真实入口——不要在 UI 上假装有数据。
/// 色值与设计稿封面卡片一致。
const STATIC_PLAYLISTS: [(&str, u32, u32); 5] = [
    ("深夜驾驶", 0x3A3D42, 0x23262B),
    ("专注编码", 0x9A9BA1, 0x6E6F76),
    ("雨天散步", 0xC2B49B, 0x8E8271),
    ("周末厨房", 0xE14A1B, 0xB23A14),
    ("通勤 40 分钟", 0x4A4C52, 0x2A2C31),
];

/// 左侧导航栏。
pub fn sidebar(
    _cx: &App,
    tokens: &ThemeTokens,
    selected: SidebarItem,
    counts: &[(SidebarItem, usize)],
    on_select: impl Fn(SidebarItem, &mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    let on_select: SelectHandler = Rc::new(on_select);
    let count_of = |item: SidebarItem| -> Option<String> {
        counts
            .iter()
            .find(|(key, _)| *key == item)
            .map(|(_, value)| format_count(*value))
    };

    let mut column = div()
        .w(px(SIDEBAR_WIDTH))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .bg(tokens.palette.bg)
        .border_r(px(1.0))
        .border_color(tokens.palette.border)
        .py(px(12.0))
        .px(px(10.0))
        .gap(px(2.0));

    column = column.child(group_label(tokens, "资料库"));

    for item in SidebarItem::ALL {
        let handler = Rc::clone(&on_select);
        column = column.child(nav_item(
            tokens,
            item,
            selected == item,
            count_of(item),
            move |app| handler(item, app),
        ));
    }

    // ---- 我的歌单（静态展示）----
    column = column.child(group_label(tokens, "我的歌单"));
    for (name, from, to) in STATIC_PLAYLISTS {
        column = column.child(playlist_item(tokens, name, from, to));
    }
    column = column.child(new_playlist_item(tokens));

    // 弹性撑开，让导航项靠上排列；侧栏底部不再有卡片。
    column.child(div().flex_1())
}

/// 歌单项：渐变色块圆点 + 名称。对应设计稿 `.pl-item`。
fn playlist_item(tokens: ThemeTokens, name: &'static str, from: u32, to: u32) -> impl IntoElement {
    let from = gpui_kit::rgb(from);
    let to = gpui_kit::rgb(to);
    div()
        .flex_none()
        .h(px(30.0))
        .w_full()
        .flex()
        .items_center()
        .gap(px(10.0))
        .px(px(10.0))
        .rounded(px(NAV_ITEM_RADIUS))
        .text_size(px(13.0 * tokens.font_scale))
        .text_color(tokens.palette.text_2)
        .hover(move |style| {
            style
                .bg(tokens.palette.surface_hover)
                .text_color(tokens.palette.text)
        })
        .child(
            div()
                .flex_none()
                .w(px(10.0))
                .h(px(10.0))
                .rounded(px(3.0))
                .bg(from)
                // 用叠加的半透明层做出从 `from` 到 `to` 的斜向渐变感。
                .child(
                    div()
                        .w_full()
                        .h_full()
                        .rounded(px(3.0))
                        .bg(to)
                        .opacity(0.55),
                ),
        )
        .child(div().flex_1().min_w(px(0.0)).truncate().child(name))
}

/// 「新建歌单」行：加号图标 + 弱化文字，对应设计稿 `.pl-item`。
/// 暂无歌单数据，点击不产生动作。
fn new_playlist_item(tokens: ThemeTokens) -> impl IntoElement {
    div()
        .flex_none()
        .h(px(30.0))
        .w_full()
        .flex()
        .items_center()
        .gap(px(10.0))
        .px(px(10.0))
        .rounded(px(NAV_ITEM_RADIUS))
        .text_size(px(13.0 * tokens.font_scale))
        .text_color(tokens.palette.text_3)
        .hover(move |style| {
            style
                .bg(tokens.palette.surface_hover)
                .text_color(tokens.palette.text)
        })
        .child(Icon::default().data(icons::PLUS).with_size(px(16.0)))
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
        .w(px(SIDEBAR_WIDTH))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .bg(tokens.palette.bg)
        .border_r(px(1.0))
        .border_color(tokens.palette.border)
        .py(px(12.0))
        .px(px(10.0))
        .gap(px(2.0))
        .child(plain_item(
            tokens,
            "← 返回音乐库",
            false,
            move |app| on_back(app),
        ))
        .child(group_label(tokens, "设置"));

    for tab in SettingsTab::ALL {
        let handler = Rc::clone(&on_select);
        column = column.child(plain_item(
            tokens,
            tab.label(),
            selected == tab,
            move |app| handler(tab, app),
        ));
    }

    column.child(div().flex_1())
}

/// 分组小标题。设计稿里是 11px、text-3、字重 600。
fn group_label(tokens: ThemeTokens, label: &'static str) -> impl IntoElement {
    div()
        .px(px(10.0))
        .pt(px(12.0))
        .pb(px(6.0))
        .text_size(px(11.0 * tokens.font_scale))
        .text_color(tokens.palette.text_3)
        .child(label)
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
        .flex_none()
        .h(px(NAV_ITEM_HEIGHT))
        .w_full()
        .flex()
        .items_center()
        .gap(px(10.0))
        .px(px(10.0))
        .rounded(px(NAV_ITEM_RADIUS))
        .cursor_pointer()
        // 选中态：accent-soft 底 + accent 前景，是设计稿唯一的导航选中样式。
        .when(selected, |this| {
            this.bg(tokens.palette.accent_soft)
                .text_color(tokens.palette.accent)
        })
        .when(!selected, |this| {
            this.text_color(tokens.palette.text_2)
                .hover(move |style| style.bg(tokens.palette.surface_hover))
        })
        .on_click(move |_, _, app| on_click(app))
        .child(Icon::default().data(icon).with_size(px(16.0)))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_size(px(13.0 * tokens.font_scale))
                // 选中时文字用前景色（accent），未选中时用主文字色。
                .text_color(if selected {
                    tokens.palette.accent
                } else {
                    tokens.palette.text
                })
                .child(item.label()),
        )
        .children(count.map(|count| {
            div()
                .flex_none()
                .text_size(px(12.0 * tokens.font_scale))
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
        .px(px(10.0))
        .rounded(px(NAV_ITEM_RADIUS))
        .text_size(px(13.0 * tokens.font_scale))
        .cursor_pointer()
        .when(selected, |this| {
            this.bg(tokens.palette.accent_soft)
                .text_color(tokens.palette.accent)
        })
        .when(!selected, |this| {
            this.text_color(tokens.palette.text_2)
                .hover(move |style| style.bg(tokens.palette.surface_hover))
        })
        .on_click(move |_, _, app| on_click(app))
        .child(label)
}

/// 千分位分隔：1284 → 1,284，与设计稿的数量徽章一致。
fn format_count(value: usize) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, character) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(character);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::format_count;

    #[test]
    fn counts_use_thousand_separators_like_the_design() {
        assert_eq!(format_count(0), "0");
        assert_eq!(format_count(37), "37");
        assert_eq!(format_count(218), "218");
        assert_eq!(format_count(1284), "1,284");
        assert_eq!(format_count(1_000_000), "1,000,000");
    }
}
