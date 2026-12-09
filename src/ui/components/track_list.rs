use std::sync::Arc;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::{
    App, Entity, InteractiveElement, IntoElement, ParentElement, ScrollStrategy,
    StatefulInteractiveElement, Styled, UniformListScrollHandle, Window, div, px, relative,
    uniform_list,
};

use crate::base::id::TrackId;
use crate::domain::track::TrackSummary;
use crate::ui::components::thumbnail::{
    ContextCallback, FavoriteCallback, RowCallbacks, ThumbnailStore,
};
use crate::ui::context::ThemeTokens;
use crate::ui::icons;

/// 列表底部为悬浮按钮预留的高度。
const FAB_CLEARANCE: f32 = 56.0;

/// 列表列宽。**表头与数据行必须共用这一组常量**，否则两边各写一份，
/// 改一次宽度就对不齐。数据行在 `thumbnail.rs` 的 `TrackRowView::render`。
pub(crate) const COL_INDEX: f32 = 0.05;
pub(crate) const COL_TITLE: f32 = 0.35;
pub(crate) const COL_ARTIST: f32 = 0.25;
pub(crate) const COL_ALBUM: f32 = 0.25;
pub(crate) const COL_DURATION: f32 = 0.10;
/// 行内左右内边距，让列表不贴边。
pub(crate) const ROW_PADDING_X: f32 = 20.0;
/// 列表右侧给「滚动条 + A-Z 索引条」预留的宽度。
///
/// 表头与数据行都按这个值收窄右内边距，否则索引条会压住时长列。
pub(crate) const ROW_PADDING_RIGHT: f32 = 40.0;
/// 行封面的最大尺寸，以及封面到标题的间距（表头用同样的值占位）。
///
/// 实际尺寸由 [`row_cover_size`] 按行高收敛：默认皮肤 64px 行高下用 44px
/// （上下各留 10px），Compact 皮肤 44px 行高时缩到 30px，避免封面把行撑满。
pub(crate) const ROW_COVER_MAX: f32 = 44.0;
pub(crate) const ROW_COVER_GAP: f32 = 10.0;

/// 按行高算封面边长：最多用 [`ROW_COVER_MAX`]，且始终给行高留出上下各约 1/6 的留白。
///
/// 0.7 这个系数的取值：64 × 0.7 ≈ 45，被上限压到 44；44 × 0.7 ≈ 31。
/// 视觉上封面始终比行高「矮一截」，不会顶满。
pub(crate) fn row_cover_size(row_height: f32) -> f32 {
    ROW_COVER_MAX.min(row_height * 0.7)
}

/// 竖向滚动条。
///
/// 直接复用 `gpui-kit` 的 `Scrollbar`：`UniformListScrollHandle` 实现了
/// `ScrollbarHandle`，滑块位置与尺寸都由库按真实滚动状态算，不需要我们
/// 自己维护一套容易和列表脱节的进度值。
///
/// # 必须绝对定位
///
/// `Scrollbar` 自身是普通流内元素。作为列表的兄弟节点直接 `child` 进去，
/// 它会占据 flex 布局高度，把滚动容器的内容算得比实际更高——表现为
/// 「滚到底还能继续滚」。这里包一层 `absolute` 覆盖层，让它脱离布局流。
fn scrollbar(tokens: &ThemeTokens, scroll: &UniformListScrollHandle) -> impl IntoElement {
    use gpui_kit::component::scroll::Scrollbar;

    let tokens = *tokens;
    div()
        .absolute()
        .top_0()
        .right_0()
        .bottom_0()
        .w(px(10.0))
        .child(
            Scrollbar::vertical(scroll)
                .mode(gpui_kit::component::scroll::ScrollbarMode::Scrolling)
                .styles(move |styles| {
                    styles
                        // 轨道完全透明，只在悬浮/拖动时给一层极淡的底。
                        .track(|track| track.bg(tokens.background.opacity(0.0)))
                        .track_hover(|track| track.bg(tokens.foreground.opacity(0.04)))
                        .track_active(|track| track.bg(tokens.foreground.opacity(0.06)))
                        .thumb(|thumb| {
                            thumb
                                .bg(tokens.foreground.opacity(0.22))
                                .width(px(6.0))
                                .radius(px(3.0))
                        })
                        .thumb_hover(|thumb| {
                            thumb
                                .bg(tokens.foreground.opacity(0.38))
                                .width(px(8.0))
                                .radius(px(4.0))
                        })
                        .thumb_active(|thumb| {
                            thumb
                                .bg(tokens.foreground.opacity(0.48))
                                .width(px(8.0))
                                .radius(px(4.0))
                        })
                }),
        )
}

type PlayCallback = Arc<dyn Fn(TrackId, &mut App) + 'static>;

/// 列表层级的上下文条：下钻到某个歌手 / 专辑时显示「← 名字 · N 首」。
///
/// 返回按钮在列表顶部而不是只靠顶栏箭头，是因为顶栏的返回箭头在所有视图里
/// 都长得一样，用户在下钻层看不到「我现在在谁下面」，需要一条局部提示。
pub(crate) struct ListCrumb {
    pub back_label: &'static str,
    pub title: String,
    pub count: usize,
}

/// 列表外壳（A-Z 索引条）需要的句柄与回调。
///
/// 索引条是独立 Entity（`IndexBarState`），这里只传句柄和跳转回调，
/// 避免 `track_list` 的参数列表再涨。
pub(crate) struct ChromeWiring {
    /// 索引条 Entity；`None` 表示这个列表不提供字母跳转。
    pub index_bar: Option<Entity<crate::ui::components::list_chrome::IndexBarState>>,
    /// 回顶按钮的显隐状态；`None` 表示不显示回顶按钮（内容不足一屏时）。
    pub back_to_top: Option<Entity<crate::ui::components::list_chrome::BackToTopState>>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn track_list(
    tokens: &ThemeTokens,
    tracks: Arc<Vec<TrackSummary>>,
    current_search_query: &str,
    current_track_id: Option<TrackId>,
    current_index: Option<usize>,
    is_loading: bool,
    thumbnails: Entity<ThumbnailStore>,
    scroll: &UniformListScrollHandle,
    on_play_track: impl Fn(TrackId, &mut App) + 'static,
    on_favorite: FavoriteCallback,
    on_context: Option<ContextCallback>,
    sort: crate::domain::track::TrackSort,
    on_sort: impl Fn(crate::domain::track::TrackSort, &mut App) + 'static,
    crumb: Option<ListCrumb>,
    on_crumb_back: impl Fn(&mut App) + 'static,
    chrome: ChromeWiring,
) -> impl IntoElement {
    let row_height = px(tokens.row_height);
    let tokens = *tokens;
    let item_count = tracks.len();
    let on_play_track: PlayCallback = Arc::new(on_play_track);

    // `relative` 是给右下角悬浮按钮做定位锚点。
    let mut list = div()
        .relative()
        .flex_1()
        .h_full()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .bg(tokens.background);

    if let Some(crumb) = crumb {
        list = list.child(crumb_bar(tokens, crumb, on_crumb_back));
    }

    let mut list = list.child(header_row(tokens, row_height, sort, on_sort));

    if item_count == 0 {
        let (empty_title, empty_description) = if is_loading {
            (
                "正在加载曲库...".to_owned(),
                "正在读取已索引的音乐。".to_owned(),
            )
        } else if current_search_query.trim().is_empty() {
            (
                "音乐库为空".to_owned(),
                "请前往左侧栏的【设置】扫描本地音乐".to_owned(),
            )
        } else {
            (
                format!("未找到与 ‘{current_search_query}’ 相关的歌曲"),
                "请尝试其他关键词。".to_owned(),
            )
        };
        list = list.child(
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
                        .text_size(px(16.0 * tokens.font_scale))
                        .text_color(tokens.foreground)
                        .child(empty_title),
                )
                .child(
                    div()
                        .text_size(px(12.0 * tokens.font_scale))
                        .text_color(tokens.muted_foreground)
                        .child(empty_description),
                ),
        );
    } else {
        let rows_thumbnails = thumbnails.clone();
        let rows_play = Arc::clone(&on_play_track);
        let rows_favorite = Arc::clone(&on_favorite);
        let rows_context = on_context.clone();
        let rows = uniform_list("library-track-list", item_count, move |range, _, app| {
            range
                .map(|index| {
                    let track = tracks[index].clone();
                    rows_thumbnails.update(app, |store, cx| {
                        store.row_for(
                            track,
                            tokens,
                            index,
                            current_track_id == Some(tracks[index].id),
                            RowCallbacks {
                                on_play: Arc::clone(&rows_play),
                                on_context: rows_context.clone(),
                                on_favorite: Arc::clone(&rows_favorite),
                            },
                            cx,
                        )
                    })
                })
                .collect()
        })
        .track_scroll(scroll)
        // 底部留白：最后一首歌能滚到悬浮按钮上方，不会被挡住。
        .pb(px(FAB_CLEARANCE))
        .flex_1()
        // 滚动时同步回顶按钮的显隐。`on_scroll` 只在真正滚动时触发，
        // 因此这里不会产生空闲重绘。
        .on_scroll({
            let back_to_top = chrome.back_to_top.clone();
            move |_, _, app| {
                if let Some(button) = &back_to_top {
                    button.update(app, |state, cx| state.sync(cx));
                }
            }
        });
        list = list.child(rows).child(scrollbar(&tokens, scroll));
    }

    // 悬浮按钮组：外层 absolute 锚点始终存在，只是内容按状态增减。
    list = list.child(floating_buttons(
        &tokens,
        scroll.clone(),
        current_index,
        chrome.back_to_top.clone(),
    ));

    // A-Z 索引条：独立 Entity 自己渲染，不参与列表重绘。
    if let Some(index_bar) = chrome.index_bar {
        list = list.child(index_bar);
    }

    list
}

/// 右下角悬浮按钮组：回到顶部 + （可选）定位到正在播放。
///
/// 两个按钮纵向排列（回顶在上、定位在下），共用同一套「浮起」外观。
/// `current_index` 为 `None` 表示当前曲目不在列表窗口内——此时按下去无处可去，
/// 不显示定位按钮，只留回顶。
///
/// 外层 `absolute` 锚点必须**始终存在**，即便只剩一个按钮：GPUI 的绝对定位
/// 靠父容器，裸按钮会退回正常流并挤在列表末尾。
fn floating_buttons(
    tokens: &ThemeTokens,
    scroll: UniformListScrollHandle,
    current_index: Option<usize>,
    back_to_top: Option<Entity<crate::ui::components::list_chrome::BackToTopState>>,
) -> impl IntoElement {
    let tokens = *tokens;
    let mut column = div()
        .absolute()
        .right(px(20.0))
        .bottom(px(20.0))
        .flex()
        .flex_col()
        .gap_2();

    if let Some(button) = back_to_top {
        column = column.child(button);
    }
    if let Some(index) = current_index {
        column = column.child(reveal_current_button(&tokens, scroll, index));
    }
    column
}

/// 回到顶部。
///
/// 现在实际生效的是独立 Entity `BackToTopState`（它能在滚动后自己显隐）。
/// 这个无状态版本保留给「内容不足一屏、不需要显隐逻辑」的调用场景。
#[allow(
    dead_code,
    reason = "回顶按钮主路径已改为 BackToTopState，这里保留无状态备选"
)]
fn back_to_top_button(tokens: &ThemeTokens, scroll: UniformListScrollHandle) -> impl IntoElement {
    let tokens = *tokens;
    floating_button(
        tokens,
        "back-to-top",
        icons::ARROW_UP,
        "回到顶部",
        move |_, _, _| {
            scroll.scroll_to_item(0, ScrollStrategy::Top);
        },
    )
}

/// 定位到正在播放的曲目。
///
/// GPUI 没有阴影 API，这里用 surface 底色 + 1px 边框模拟「浮起」，
/// 悬浮时边框转主色，足够和列表背景区分开。
fn reveal_current_button(
    tokens: &ThemeTokens,
    scroll: UniformListScrollHandle,
    index: usize,
) -> impl IntoElement {
    let tokens = *tokens;
    floating_button(
        tokens,
        "reveal-current-track",
        icons::CROSSHAIR,
        "定位到正在播放",
        move |_, _, _| {
            scroll.scroll_to_item(index, ScrollStrategy::Center);
        },
    )
}

/// 悬浮按钮的公共外观与命中区。两个按钮只在图标与点击行为上不同。
fn floating_button(
    tokens: ThemeTokens,
    id: &'static str,
    icon: &'static [u8],
    tooltip: &'static str,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex_none()
        .occlude()
        .w(px(40.0))
        .h(px(40.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(tokens.surface)
        .border(px(1.0))
        .border_color(tokens.border)
        .text_color(tokens.foreground)
        .cursor_pointer()
        .hover(move |style| style.bg(tokens.hover).border_color(tokens.accent))
        .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
        .on_click(on_click)
        .child(Icon::default().data(icon).with_size(px(16.0)))
}

fn crumb_bar(
    tokens: ThemeTokens,
    crumb: ListCrumb,
    on_back: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .w_full()
        .h(px(40.0))
        .flex_none()
        .flex()
        .items_center()
        .gap_2()
        .pl(px(ROW_PADDING_X))
        .pr(px(ROW_PADDING_RIGHT))
        .border_b(px(1.0))
        .border_color(tokens.border)
        .child(
            div()
                .id("crumb-back")
                .flex_none()
                .px_2()
                .py_1()
                .rounded(px(6.0))
                .text_size(px(11.0 * tokens.font_scale))
                .text_color(tokens.muted_foreground)
                .cursor_pointer()
                .hover(move |style| style.bg(tokens.hover))
                .on_click(move |_, _, app| on_back(app))
                .child(crumb.back_label),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_size(px(13.0 * tokens.font_scale))
                .text_color(tokens.foreground)
                .child(crumb.title),
        )
        .child(
            div()
                .flex_none()
                .text_size(px(11.0 * tokens.font_scale))
                .text_color(tokens.muted_foreground)
                .child(format!("{} 首", crumb.count)),
        )
}

fn header_row(
    tokens: ThemeTokens,
    row_height: gpui_kit::Pixels,
    sort: crate::domain::track::TrackSort,
    on_sort: impl Fn(crate::domain::track::TrackSort, &mut App) + 'static,
) -> impl IntoElement {
    use crate::domain::track::TrackSort;
    let on_sort = std::sync::Arc::new(on_sort);
    let sort_icon = |target: TrackSort| -> &'static str { if sort == target { "↑" } else { "" } };
    let text_size = px(11.0 * tokens.font_scale);

    div()
        .w_full()
        // 表头是固定高度的细条，不跟随行高：设计稿里它是 36px 的列名行，
        // 行高调整（64 / 44）不该让表头跟着变厚。
        .h(px(36.0))
        .flex_none()
        .flex()
        .items_center()
        // 与数据行完全一致的内边距，表头与列内容才能严丝合缝地对齐。
        .pl(px(ROW_PADDING_X))
        .pr(px(ROW_PADDING_RIGHT))
        .border_b(px(1.0))
        .border_color(tokens.palette.border)
        .bg(tokens.palette.bg)
        .text_size(text_size)
        .text_color(tokens.palette.text_3)
        .child(div().w(relative(COL_INDEX)).pr_2().text_right().child("#"))
        .child(
            div()
                .w(relative(COL_TITLE))
                .pr_3()
                .flex()
                .items_center()
                .gap(px(ROW_COVER_GAP))
                .child(
                    div()
                        .w(px(row_cover_size(f32::from(row_height))))
                        .flex_none(),
                )
                .child({
                    let on_sort = std::sync::Arc::clone(&on_sort);
                    let mark = sort_icon(TrackSort::TitleAsc);
                    div()
                        .id("sort-title")
                        .cursor_pointer()
                        .on_click(move |_, _, app| on_sort(TrackSort::TitleAsc, app))
                        .child(format!("标题 {mark}"))
                }),
        )
        .child({
            let on_sort = std::sync::Arc::clone(&on_sort);
            let mark = sort_icon(TrackSort::ArtistAsc);
            div()
                .id("sort-artist")
                .w(relative(COL_ARTIST))
                .pr_3()
                .cursor_pointer()
                .on_click(move |_, _, app| on_sort(TrackSort::ArtistAsc, app))
                .child(format!("艺人 {mark}"))
        })
        .child({
            let on_sort = std::sync::Arc::clone(&on_sort);
            let mark = sort_icon(TrackSort::AlbumAsc);
            div()
                .id("sort-album")
                .w(relative(COL_ALBUM))
                .pr_3()
                .cursor_pointer()
                .on_click(move |_, _, app| on_sort(TrackSort::AlbumAsc, app))
                .child(format!("专辑 {mark}"))
        })
        .child({
            let on_sort = std::sync::Arc::clone(&on_sort);
            let mark = if sort == TrackSort::DurationAsc {
                "↑"
            } else if sort == TrackSort::DurationDesc {
                "↓"
            } else {
                ""
            };
            let next = if sort == TrackSort::DurationAsc {
                TrackSort::DurationDesc
            } else {
                TrackSort::DurationAsc
            };
            div()
                // 命中区放在整格上：里面那个 20px 占位块只是对齐用的，没有 id。
                .id("sort-duration")
                .w(relative(COL_DURATION))
                .flex()
                .items_center()
                .justify_end()
                .gap_2()
                .cursor_pointer()
                .on_click(move |_, _, app| on_sort(next, app))
                // 与数据行的心形按钮同宽，表头文字才不会比行内容偏右。
                .child(div().flex_none().w(px(20.0)))
                .child(div().text_right().child(format!("时长 {mark}")))
        })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::{ROW_COVER_MAX, row_cover_size};

    #[test]
    fn cover_shrinks_with_row_height_and_never_exceeds_cap() {
        // 默认皮肤 64px 行高：44px 封面，上下各留 10px。
        assert_eq!(row_cover_size(64.0), ROW_COVER_MAX);
        // 紧凑皮肤 44px 行高：封面跟着缩，不能顶满整行。
        let compact = row_cover_size(44.0);
        assert!(compact < 44.0, "封面必须比行高矮，否则没有上下留白");
        assert!(compact > 24.0, "封面太小会看不清，{compact} 过小");
    }
}
