use std::sync::Arc;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::{
    App, Entity, InteractiveElement, IntoElement, ParentElement, ScrollStrategy,
    StatefulInteractiveElement, Styled, UniformListScrollHandle, Window, div, px, uniform_list,
};

use crate::base::id::TrackId;
use crate::domain::track::TrackSummary;
use crate::ui::components::thumbnail::{
    ContextCallback, FavoriteCallback, RowCallbacks, ThumbnailStore,
};
use crate::ui::context::ThemeTokens;
use crate::ui::icons;

/// 列表列宽（固定像素）。**表头与数据行必须共用这一组常量**，否则两边各写
/// 一份，改一次宽度就对不齐。数据行在 `thumbnail.rs` 的 `TrackRowView::render`。
///
/// 口径与设计稿完全一致：`34px | minmax(0,1fr) | 190px | 70px | 44px`。
/// 表格只有四列数据 + 一列操作——**艺人名不是独立列**，而是标题下方的副行，
/// 这样每行能用两行文字把「歌名 / 艺人」的主次关系表达清楚。
pub(crate) const COL_INDEX_W: f32 = 34.0;
/// 专辑列。
pub(crate) const COL_ALBUM_W: f32 = 190.0;
/// 时长列。
pub(crate) const COL_DURATION_W: f32 = 70.0;
/// 行尾操作列（收藏等按钮）。设计稿里是 44px。
pub(crate) const COL_ACTIONS_W: f32 = 44.0;

/// 页面左右留白（原型 `.pad { padding: 24px 32px 40px }`）。
///
/// 列表是全宽虚拟列表、没有 `.pad` 那层容器，所以把留白直接折算进
/// 表头与数据行的左右内边距。
pub(crate) const PAGE_PAD_X: f32 = 32.0;

/// 列表行高（设计稿 `.tr { height:46px }`）。
///
/// 运行时行高来自 `AppTheme.row_height`（皮肤可覆盖），这个常量只作为
/// 设计稿基准值供测试断言，避免「皮肤被改回 64 却没人发现」。
#[cfg(test)]
pub(crate) const ROW_HEIGHT: f32 = 46.0;
/// 行封面的边长。设计稿 `.tr-title .cover { width:34px; height:34px }`。
pub(crate) const ROW_COVER: f32 = 34.0;
/// 表头高度。设计稿 `.tr-head { height:30px }`。
pub(crate) const HEADER_HEIGHT: f32 = 30.0;
/// 行圆角。设计稿 `.tr { border-radius: 6px }`。
pub(crate) const ROW_RADIUS: f32 = 6.0;
/// 列间距。设计稿 `.tr-head, .tr { gap: var(--sp-3) }` = 12px。
///
/// 之前每列各自加 `pr`（右内边距）来"制造"间距：最后一列没有 pr、
/// 标题列里还有封面占位，实际列距变成了 12/12/12/0 这种不均匀的样子。
/// 现在统一用容器的 `gap`，每列只负责自己的宽度。
pub(crate) const COL_GAP: f32 = 12.0;

/// 行内左右内边距。原型 `.tr { padding: 0 var(--sp-3) }` = 12px。
///
/// 页面级的 32px 留白由 [`PAGE_PAD_X`] 单独叠加，不混进这里——
/// 两者语义不同：一个是「页面边距」，一个是「行内边距」。
pub(crate) const ROW_PADDING_X: f32 = 12.0;
/// 列表右侧给「滚动条 + A-Z 索引条」预留的宽度。
///
/// 表头与数据行都按这个值收窄右内边距，否则索引条会压住时长列或操作列。
/// 这一步是**叠加在** [`PAGE_PAD_X`] 之上的额外预留。
pub(crate) const ROW_PADDING_RIGHT: f32 = 28.0;
/// 行封面的最大尺寸，以及封面到标题的间距（表头用同样的值占位）。
///
/// 实际尺寸由 [`row_cover_size`] 按行高收敛：默认皮肤 64px 行高下用 44px
/// （上下各留 10px），Compact 皮肤 44px 行高时缩到 30px，避免封面把行撑满。
/// 行封面到标题的间距（设计稿 `gap: var(--sp-3)` = 12px）。
pub(crate) const ROW_COVER_GAP: f32 = 12.0;

/// 按行高算封面边长：设计稿固定 34px；皮肤把行高压到很小时按比例收敛，
/// 始终给行高留出上下留白，避免封面顶满整行。
pub(crate) fn row_cover_size(row_height: f32) -> f32 {
    ROW_COVER.min(row_height * 0.74)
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
    /// 详情页类型。`Some` 时在面包屑与表头之间渲染大头部（封面 + 元信息 + 播放）。
    /// `None` 表示只是普通的过滤列表（例如搜索结果）。
    pub detail: Option<crate::ui::components::detail_header::DetailKind>,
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
        match crumb.detail.clone() {
            // 详情页：渲染 hero（含自己的返回箭头），**不再叠一条面包屑**。
            // 设计稿的详情页只有 hero，多一条「← 全部歌手」是重复导航。
            Some(detail) => {
                let first_id = tracks.first().map(|track| track.id);
                let on_play = std::sync::Arc::clone(&on_play_track);
                let title = crumb.title.clone();
                let on_back = std::sync::Arc::new(on_crumb_back);
                let back_for_header = std::sync::Arc::clone(&on_back);
                list = list.child(crate::ui::components::detail_header::detail_header(
                    &tokens,
                    detail,
                    &title,
                    move |app| {
                        if let Some(id) = first_id {
                            on_play(id, app);
                        }
                    },
                    move |app| back_for_header(app),
                ));
            }
            // 普通过滤列表（如搜索结果）：保留面包屑，它承担返回与上下文。
            None => {
                list = list.child(crumb_bar(tokens, crumb, on_crumb_back));
            }
        }
    }

    let mut list = list.child(header_row(tokens, row_height, sort, on_sort));

    if item_count == 0 {
        list = list.child(crate::ui::components::empty_state::library_empty_state(
            &tokens,
            is_loading,
            current_search_query,
        ));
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
        // 底部不留空白：回顶按钮是 absolute 悬浮定位，滚到底时会盖在最后一行
        // 上方，不需要额外的 clearance。留出 56px 会让列表底部出现一条明显空白带。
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
                .text_size(tokens.font_micro())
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
                .text_size(tokens.font_small())
                .text_color(tokens.foreground)
                .child(crumb.title),
        )
        .child(
            div()
                .flex_none()
                .text_size(tokens.font_micro())
                .text_color(tokens.muted_foreground)
                .child(format!("{} 首", crumb.count)),
        )
}

/// 表头某一列的排序方向。
#[derive(Clone, Copy, PartialEq, Eq)]
enum SortMark {
    /// 当前未按此列排序。
    None,
    Asc,
    Desc,
}

fn header_row(
    tokens: ThemeTokens,
    row_height: gpui_kit::Pixels,
    sort: crate::domain::track::TrackSort,
    on_sort: impl Fn(crate::domain::track::TrackSort, &mut App) + 'static,
) -> impl IntoElement {
    use crate::domain::track::TrackSort;
    let on_sort = std::sync::Arc::new(on_sort);

    // 每个可排序列的方向。设计稿的表头本身没有箭头；这里只在**当前生效**
    // 的那一列后面加一个 12px 的小箭头，既告诉用户"按什么排"，
    // 又不会每列都挂个符号把表头弄得脏乱。
    let title_mark = if sort == TrackSort::TitleAsc {
        SortMark::Asc
    } else {
        SortMark::None
    };
    let album_mark = if sort == TrackSort::AlbumAsc {
        SortMark::Asc
    } else {
        SortMark::None
    };
    let (duration_mark, duration_next) = match sort {
        TrackSort::DurationAsc => (SortMark::Asc, TrackSort::DurationDesc),
        TrackSort::DurationDesc => (SortMark::Desc, TrackSort::DurationAsc),
        _ => (SortMark::None, TrackSort::DurationAsc),
    };

    div()
        .w_full()
        .h(px(HEADER_HEIGHT))
        .flex_none()
        .flex()
        .items_center()
        // 与数据行完全一致的内边距与列距，表头与列内容才能严丝合缝地对齐。
        // 页面留白（32px）+ 行内留白（12px）两层叠加，与原型 `.pad` + `.tr` 一致。
        .pl(px(PAGE_PAD_X + ROW_PADDING_X))
        .pr(px(PAGE_PAD_X + ROW_PADDING_RIGHT))
        .gap(px(COL_GAP))
        .border_b(px(1.0))
        .border_color(tokens.palette.border)
        .bg(tokens.palette.bg)
        .text_size(tokens.font_micro())
        .text_color(tokens.palette.text_3)
        // 序号列：设计稿是居中的 `#`。
        .child(div().w(px(COL_INDEX_W)).text_center().child("#"))
        .child(
            div()
                // 标题列吃掉剩余宽度：与数据行的 flex_1 对应。
                .flex_1()
                .min_w(px(0.0))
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
                    div()
                        .id("sort-title")
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .cursor_pointer()
                        .hover(move |style| style.text_color(tokens.palette.text))
                        .on_click(move |_, _, app| on_sort(TrackSort::TitleAsc, app))
                        .child("标题")
                        .children(sort_mark_icon(tokens, title_mark))
                }),
        )
        .child({
            let on_sort = std::sync::Arc::clone(&on_sort);
            div()
                .id("sort-album")
                .w(px(COL_ALBUM_W))
                .flex()
                .items_center()
                .gap(px(4.0))
                .cursor_pointer()
                .hover(move |style| style.text_color(tokens.palette.text))
                .on_click(move |_, _, app| on_sort(TrackSort::AlbumAsc, app))
                .child("专辑")
                .children(sort_mark_icon(tokens, album_mark))
        })
        .child({
            let on_sort = std::sync::Arc::clone(&on_sort);
            div()
                .id("sort-duration")
                .w(px(COL_DURATION_W))
                .flex()
                .items_center()
                .justify_end()
                .gap(px(4.0))
                .cursor_pointer()
                .hover(move |style| style.text_color(tokens.palette.text))
                .on_click(move |_, _, app| on_sort(duration_next, app))
                .child("时长")
                .children(sort_mark_icon(tokens, duration_mark))
        })
        // 行尾操作列：表头留空占位，与数据行的收藏列对齐。
        .child(div().w(px(COL_ACTIONS_W)).flex_none())
}

/// 排序方向图标：只在当前排序列出现，12px，主文字色。
///
/// 用 SVG 而不是 `↑` / `↓` 文本字符：文本字形随字体变化、基线与列名对不齐，
/// 而且中文字体里的箭头通常偏粗偏大，表头会显得很脏。
fn sort_mark_icon(tokens: ThemeTokens, mark: SortMark) -> Option<impl IntoElement> {
    let data = match mark {
        SortMark::None => return None,
        SortMark::Asc => crate::ui::icons::SORT_ASC,
        SortMark::Desc => crate::ui::icons::SORT_DESC,
    };
    Some(
        gpui_kit::component::Icon::default()
            .data(data)
            .with_size(px(12.0))
            .text_color(tokens.palette.text),
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::{ROW_COVER, ROW_HEIGHT, row_cover_size};

    #[test]
    fn cover_matches_design_at_default_row_height() {
        // 设计稿：46px 行高配 34px 封面，上下各留 6px。
        assert_eq!(row_cover_size(ROW_HEIGHT), ROW_COVER);
    }

    #[test]
    fn cover_shrinks_with_row_height_and_never_exceeds_cap() {
        // 紧凑皮肤 44px 行高：封面跟着缩，不能顶满整行。
        let compact = row_cover_size(40.0);
        assert!(compact < 40.0, "封面必须比行高矮，否则没有上下留白");
        assert!(compact > 24.0, "封面太小会看不清，{compact} 过小");
    }
}
