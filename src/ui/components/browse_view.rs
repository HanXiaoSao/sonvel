//! 歌手页。
//!
//! 两层共用一个组件：列表层是聚合结果（分组 + 曲目数），下钻层就是普通的
//! 曲目列表（由 `track_list` 渲染）。这里只负责列表层，下钻交给调用方渲染。
//!
//! 专辑页已改为网格视图（见 [`crate::ui::components::album_grid`]），
//! 因此这里只服务歌手。

use std::sync::Arc;

use gpui_kit::{
    App, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, div, px, uniform_list,
};

use crate::domain::track::{ArtistEntry, UNKNOWN_ARTIST};
use crate::ui::context::ThemeTokens;

/// 下钻回调：把某个歌手的原始名字交回状态层。
pub(crate) type OpenCallback = Arc<dyn Fn(String, &mut App) + 'static>;

/// 聚合列表的一行。
pub(crate) struct BrowseRow {
    /// 下钻时传给 `TrackFilter::Artist` 的原始名字。
    ///
    /// 注意这里保留标签里的原值（可能是空串），而不是展示用的「未知艺人」：
    /// 过滤条件必须和数据库里存的值一致，否则查不到。
    name: String,
    title: String,
    count: u32,
    /// 所属分组（首字母 / 数字 / 其他符号）。
    group: &'static str,
}

/// 给一个名字算出分组标签。
///
/// 优先级：
/// 1. ASCII 字母 → 该字母的大写；
/// 2. 汉字 → 拼音首字母（「周杰伦」→ Z，「林俊杰」→ L）；
/// 3. 数字 → `#`；
/// 4. 其余（符号、假名、无法转写的字符）→ `…`。
///
/// 汉字必须走拼音：直接把所有中文归进 `…` 会让中文曲库的索引条几乎不可用。
///
/// # 与数据库排序保持一致
///
/// 列表在 SQL 里按 `*_pinyin` 排序，这里必须用**同一种转换**算分组，
/// 否则会出现「分组说在 Z、实际排在 Y 中间」的错位。`pinyin` crate 的
/// `ToPinyin` 与入库时生成拼音列用的是同一套数据，因此两边结果一致。
pub(crate) fn group_of(name: &str) -> &'static str {
    use pinyin::ToPinyin;

    let Some(first) = name.chars().next() else {
        return "…";
    };

    if first.is_ascii_alphabetic() {
        return letter_group(first.to_ascii_uppercase());
    }
    if first.is_ascii_digit() {
        return "#";
    }

    // 汉字取拼音首字母。`to_pinyin` 只对汉字返回 Some，
    // 假名 / 西里尔等会落到下面的 `…`。
    if let Some(pinyin) = first.to_pinyin() {
        let initial = pinyin.first_letter().chars().next().unwrap_or_default();
        if initial.is_ascii_alphabetic() {
            return letter_group(initial.to_ascii_uppercase());
        }
    }

    "…"
}

/// 把一个 ASCII 字母映射到静态分组标签。
fn letter_group(upper: char) -> &'static str {
    const LETTERS: [&str; 26] = [
        "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R",
        "S", "T", "U", "V", "W", "X", "Y", "Z",
    ];
    let index = usize::from(upper as u8 - b'A');
    LETTERS.get(index).copied().unwrap_or("…")
}

/// 把运行时字符串形式的字母还原成静态标签。
///
/// 仓储返回的是 `String`，而渲染层希望拿 `&'static str` 以免每次重绘都分配。
/// 分组只可能是 A-Z / `#` / `…` 这 28 个值，映射表覆盖全部情况。
pub(crate) fn static_group(label: &str) -> &'static str {
    const ALL: [&str; 28] = [
        "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R",
        "S", "T", "U", "V", "W", "X", "Y", "Z", "#", "…",
    ];
    ALL.iter()
        .copied()
        .find(|item| *item == label)
        .unwrap_or("…")
}

/// 歌手列表。
pub(crate) fn artist_list(
    tokens: &ThemeTokens,
    artists: Arc<Vec<ArtistEntry>>,
    on_open: impl Fn(String, &mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    let on_open: OpenCallback = Arc::new(on_open);
    let rows: Vec<BrowseRow> = artists
        .iter()
        .map(|entry| {
            let title = if entry.name.trim().is_empty() {
                UNKNOWN_ARTIST.to_owned()
            } else {
                entry.name.clone()
            };
            BrowseRow {
                group: group_of(&title),
                name: entry.name.clone(),
                title,
                count: entry.track_count,
            }
        })
        .collect();

    let item_count = rows.len();
    let rows = Arc::new(rows);
    let header = browse_header(tokens, item_count);

    if item_count == 0 {
        return div()
            .flex()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .flex_col()
            .bg(tokens.palette.bg)
            .child(header)
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(15.0 * tokens.font_scale))
                            .text_color(tokens.palette.text)
                            .child("暂无歌手"),
                    )
                    .child(
                        div()
                            .text_size(px(12.0 * tokens.font_scale))
                            .text_color(tokens.palette.text_3)
                            .child("曲库里还没有识别到歌手信息"),
                    ),
            );
    }

    div()
        .flex()
        .flex_1()
        .min_w(px(0.0))
        .h_full()
        .flex_col()
        .bg(tokens.palette.bg)
        .child(header)
        .child(
            uniform_list("artist-entry-list", item_count, move |range, _, _app| {
                range
                    .map(|index| {
                        let on_open = Arc::clone(&on_open);
                        let row = &rows[index];
                        // `uniform_list` 要求所有行等高，所以分组标题**不能**另外
                        // 插一行（那会让这一行比别的行高，虚拟滚动的高度估算失准）。
                        // 改为把字母叠在行首那一段留白里。
                        let is_group_start = index == 0 || rows[index - 1].group != row.group;
                        artist_row(
                            tokens,
                            row.name.clone(),
                            row.title.clone(),
                            row.count,
                            row.group,
                            is_group_start,
                            on_open,
                        )
                        .into_any_element()
                    })
                    .collect()
            })
            .flex_1(),
        )
}

/// 分组字母：叠在行首左侧的窄条里，只有组首那一行显示。
fn group_badge(tokens: ThemeTokens, group: &'static str) -> impl IntoElement {
    div()
        .flex_none()
        .w(px(18.0))
        .text_size(px(11.0 * tokens.font_scale))
        .text_color(tokens.palette.text_3)
        .child(group)
}

fn browse_header(tokens: ThemeTokens, count: usize) -> impl IntoElement {
    div()
        .w_full()
        .h(px(52.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_between()
        .px(px(24.0))
        .child(
            div()
                .text_size(px(22.0 * tokens.font_scale))
                .text_color(tokens.palette.text)
                .child("歌手"),
        )
        .child(
            div()
                .text_size(px(12.0 * tokens.font_scale))
                .text_color(tokens.palette.text_3)
                .child(format!("共 {count} 位")),
        )
}

#[allow(clippy::too_many_arguments)]
fn artist_row(
    tokens: ThemeTokens,
    name: String,
    title: String,
    track_count: u32,
    group: &'static str,
    show_group: bool,
    on_open: OpenCallback,
) -> impl IntoElement {
    div()
        .id(SharedString::from(format!("artist-row-{name}")))
        .w_full()
        .h(px(tokens.row_height))
        .flex()
        .items_center()
        .gap_3()
        .px(px(24.0))
        .cursor_pointer()
        .hover(move |style| style.bg(tokens.palette.surface_hover))
        .on_click(move |_, _, app| on_open(name.clone(), app))
        // 分组字母只在该组第一行出现，其余行留同样宽度的空白保持对齐。
        .child(if show_group {
            group_badge(tokens, group).into_any_element()
        } else {
            div().flex_none().w(px(18.0)).into_any_element()
        })
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_size(px(13.0 * tokens.font_scale))
                .text_color(tokens.palette.text)
                .child(title),
        )
        .child(
            div()
                .flex_none()
                .text_size(px(11.0 * tokens.font_scale))
                .text_color(tokens.palette.text_3)
                .child(format!("{track_count} 首")),
        )
}

#[cfg(test)]
mod tests {
    use super::{group_of, static_group};

    #[test]
    fn ascii_letters_group_by_uppercase_initial() {
        assert_eq!(group_of("Adele"), "A");
        assert_eq!(group_of("adele"), "A");
        assert_eq!(group_of("Zebra"), "Z");
    }

    #[test]
    fn chinese_names_group_by_pinyin_initial() {
        // 这是索引条对中文曲库可用与否的关键：全部落进 `…` 等于没有索引。
        assert_eq!(group_of("周杰伦"), "Z");
        assert_eq!(group_of("林俊杰"), "L");
        assert_eq!(group_of("陈奕迅"), "C");
        assert_eq!(group_of("阿信"), "A");
    }

    #[test]
    fn digits_and_symbols_keep_their_own_buckets() {
        assert_eq!(group_of("1975"), "#");
        assert_eq!(group_of("☆星"), "…");
        assert_eq!(group_of(""), "…");
        // 假名不在拼音表里，归入「其他」而不是误判成某个字母。
        assert_eq!(group_of("あいみょん"), "…");
    }

    #[test]
    fn mixed_start_prefers_the_leading_character() {
        // 首字符决定分组，后面的汉字不参与。
        assert_eq!(group_of("A-Lin 黄丽玲"), "A");
        assert_eq!(group_of("邓紫棋 G.E.M."), "D");
    }

    #[test]
    fn runtime_labels_map_back_to_static_ones() {
        assert_eq!(static_group("A"), "A");
        assert_eq!(static_group("Z"), "Z");
        assert_eq!(static_group("#"), "#");
        assert_eq!(static_group("…"), "…");
        // 未知输入回退到「其他」，不 panic。
        assert_eq!(static_group("??"), "…");
    }
}
