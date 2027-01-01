use std::sync::Arc;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, ScrollStrategy,
    StatefulInteractiveElement, Styled, UniformListScrollHandle, Window, div, px, uniform_list,
};

use crate::base::id::TrackId;
use crate::domain::track::TrackSummary;
use crate::ui::components::thumbnail::{ContextCallback, RowCallbacks, Thumbnail, ThumbnailStore};
use crate::ui::context::ThemeTokens;
use crate::ui::icons;

/// 列表列宽（固定像素）。**表头与数据行必须共用这一组常量**，否则两边各写
/// 一份，改一次宽度就对不齐。数据行在 `thumbnail.rs` 的 `TrackRowView::render`。
///
/// 对齐设计稿 `.tracks .trow`（v7 六列）：`序号 | 曲目 / 歌手 | 专辑 | 时长 |
/// 音质 | 更多操作`。艺人名不是独立列，而是标题下方的副行。
pub(crate) const COL_INDEX_W: f32 = 34.0;
/// 专辑列。
pub(crate) const COL_ALBUM_W: f32 = 190.0;
/// 流派列（原型 `.col-genre` 86px；数据层未带流派时显示占位符）。
pub(crate) const COL_GENRE_W: f32 = 86.0;
/// 时长列（原型 58px）。
pub(crate) const COL_DURATION_W: f32 = 58.0;
/// 音质徽章列（原型 46px）。
pub(crate) const COL_QUALITY_W: f32 = 46.0;
/// 收藏列宽度（心形按钮）。
pub(crate) const COL_FAVORITE_W: f32 = 26.0;
/// 行尾「更多操作」按钮列（原型 28px）。
pub(crate) const COL_ACTIONS_W: f32 = 28.0;

/// 页面左右留白（原型 `.pad { padding: 24px 32px 40px }`）。
///
/// 列表是全宽虚拟列表、没有 `.pad` 那层容器，所以把留白直接折算进
/// 表头与数据行的左右内边距。
pub(crate) const PAGE_PAD_X: f32 = 32.0;

/// 列表行高（设计稿 `.trow { height:58px }`）。
///
/// 运行时行高来自 `AppTheme.list_row_height`（皮肤可覆盖），这个常量只作为
/// 设计稿基准值供测试断言，避免「皮肤被改回 46 却没人发现」。
#[cfg(test)]
pub(crate) const ROW_HEIGHT: f32 = 58.0;
/// 行封面的边长。设计稿 `.tr-title .cover { width:34px; height:34px }`。
pub(crate) const ROW_COVER: f32 = 34.0;
/// 表头高度。设计稿 `.tr-head { height:30px }`。
pub(crate) const HEADER_HEIGHT: f32 = 30.0;
/// 行圆角。设计稿 `.trow { border-radius: 9px }`。
pub(crate) const ROW_RADIUS: f32 = 9.0;
/// 列间距。设计稿 `.tracks .trow` = 13px（≤1400 宽度档）。
///
/// 表头与数据行共用同一个列距，各列只负责自己的宽度。
pub(crate) const COL_GAP: f32 = 13.0;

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
/// 实际尺寸由 [`row_cover_size`] 按行高收敛：默认皮肤 58px 列表行高下用
/// 34px（上下各留 12px），Compact 皮肤 46px 行高仍不超过 34px，更矮的行
/// 按比例收缩，避免封面把行撑满。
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
type FavoriteCallback = Arc<dyn Fn(TrackId, bool, &mut App) + 'static>;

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
    /// 详情页真实封面实体（专辑 / 歌手组内代表曲目的封面）。
    pub cover: Option<Entity<Thumbnail>>,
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

/// 无参应用回调。
type SimpleCallback = std::sync::Arc<dyn Fn(&mut App) + 'static>;
/// 首页筛选胶囊回调。
type FilterCallback = std::sync::Arc<dyn Fn(crate::ui::state::HomeFilter, &mut App) + 'static>;

/// 首页 / 收藏页歌曲区块的筛选胶囊与排序按钮回调。
pub(crate) struct HomeChips {
    pub filter: crate::ui::state::HomeFilter,
    pub on_filter: FilterCallback,
    pub on_sort: SimpleCallback,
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
    on_favorite: impl Fn(TrackId, bool, &mut App) + 'static,
    on_context: Option<ContextCallback>,
    crumb: Option<ListCrumb>,
    on_crumb_back: impl Fn(&mut App) + 'static,
    page_title: Option<(&'static str, &'static str)>,
    leading: Option<gpui_kit::AnyElement>,
    // 首页等整页滚动视图：组合根预先构建好的静态曲目行（省去内部虚拟列表）。
    static_rows: Option<Vec<gpui_kit::AnyElement>>,
    // 整页滚动模式下附在曲目列表下方的附加区块（专辑「更多来自该歌手」等）。
    footer: Option<gpui_kit::AnyElement>,
    home_chips: Option<HomeChips>,
    // 文件夹详情「重新扫描」回调。
    on_rescan: Option<crate::ui::components::detail_header::RescanCallback>,
    chrome: ChromeWiring,
) -> impl IntoElement {
    let row_height = px(tokens.list_row_height);
    let tokens = *tokens;
    let item_count = tracks.len();
    let on_play_track: PlayCallback = Arc::new(on_play_track);
    let on_favorite: FavoriteCallback = Arc::new(on_favorite);
    let page_scrolling = static_rows.is_some();

    // `relative` 是给右下角悬浮按钮做定位锚点；整页滚动模式让整个页面一起滚动。
    let mut list = div()
        .id("library-page-scroll")
        .relative()
        .flex_1()
        .min_h(px(0.0))
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .bg(tokens.background)
        .when(page_scrolling, |this| this.overflow_y_scroll())
        .when(!page_scrolling, |this| this.h_full());

    if let Some((title, _subtitle)) = page_title {
        let (eyebrow, description) = if title == "发现音乐" {
            (
                "Discover · Friday, 01 Jan".to_owned(),
                format!(
                    "本地曲库共有 {} 首歌曲。今天，不妨从一张完整的专辑开始。",
                    item_count
                ),
            )
        } else if title == "我的收藏" {
            (
                "Favorites · 我的收藏".to_owned(),
                format!("收藏的歌曲共有 {} 首，随时可以取消收藏。", item_count),
            )
        } else {
            (
                "Library · 本地曲库".to_owned(),
                format!("本地曲库中的歌曲，共 {} 首。", item_count),
            )
        };
        let actions = {
            let first_id = tracks.first().map(|track| track.id);
            let play_all = Arc::clone(&on_play_track);
            let shuffle_tracks = Arc::clone(&tracks);
            let shuffle_play = Arc::clone(&on_play_track);
            let play_count = item_count;
            Some(
                div()
                    .flex()
                    .flex_row_reverse()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("page-head-play-all")
                            .h(px(36.0))
                            .px(px(15.0))
                            .flex()
                            .items_center()
                            .gap(px(7.0))
                            .rounded(px(11.0))
                            .bg(tokens.palette.accent)
                            .text_color(tokens.palette.accent_fg)
                            .text_size(tokens.font_caption())
                            .font_weight(FontWeight::SEMIBOLD)
                            .cursor_pointer()
                            .when(play_count == 0, |this| this.opacity(0.5))
                            .hover(move |style| style.bg(tokens.palette.accent.opacity(0.88)))
                            .on_click(move |_, _, app| {
                                if let Some(id) = first_id {
                                    play_all(id, app);
                                }
                            })
                            .child(
                                Icon::default()
                                    .data(crate::ui::icons::PLAY)
                                    .with_size(px(13.0)),
                            )
                            .child("播放全部"),
                    )
                    .child(
                        div()
                            .id("page-head-shuffle")
                            .h(px(36.0))
                            .px(px(15.0))
                            .flex()
                            .items_center()
                            .gap(px(7.0))
                            .rounded(px(11.0))
                            .border(px(1.0))
                            .border_color(tokens.palette.border)
                            .bg(tokens.palette.surface_2)
                            .text_color(tokens.palette.text)
                            .text_size(tokens.font_caption())
                            .font_weight(FontWeight::SEMIBOLD)
                            .cursor_pointer()
                            .hover(move |style| style.bg(tokens.palette.surface_3))
                            .on_click(move |_, _, app| {
                                if shuffle_tracks.is_empty() {
                                    return;
                                }
                                let index = rand::random_range(0..shuffle_tracks.len());
                                if let Some(track) = shuffle_tracks.get(index) {
                                    shuffle_play(track.id, app);
                                }
                            })
                            .child(
                                Icon::default()
                                    .data(crate::ui::icons::SHUFFLE)
                                    .with_size(px(13.0)),
                            )
                            .child("随机播放"),
                    )
                    .into_any_element(),
            )
        };
        list = list.child(page_heading(tokens, title, &eyebrow, &description, actions));
    }
    if let Some(leading) = leading {
        list = list.child(leading);
    }
    if let Some((title, _)) = page_title {
        let section_title = if title == "发现音乐" {
            "全部歌曲"
        } else if title == "我的收藏" {
            "收藏的歌曲"
        } else {
            title
        };
        let active_filter = home_chips
            .as_ref()
            .map_or(crate::ui::state::HomeFilter::All, |chips| chips.filter);
        let filter_cb = home_chips
            .as_ref()
            .map(|chips| std::sync::Arc::clone(&chips.on_filter));
        let filter_for = |filter: crate::ui::state::HomeFilter| -> Option<SimpleCallback> {
            let cb = filter_cb.as_ref()?;
            let cb = std::sync::Arc::clone(cb);
            Some(std::sync::Arc::new(move |app: &mut App| cb(filter, app)))
        };
        let sort_cb = home_chips
            .as_ref()
            .map(|chips| std::sync::Arc::clone(&chips.on_sort));
        list = list.child(
            div()
                .w_full()
                .flex_none()
                .px(px(PAGE_PAD_X))
                .pt(px(14.0))
                .pb(px(10.0))
                .flex()
                .items_end()
                .justify_between()
                .gap(px(16.0))
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(10.0))
                        .min_w(px(0.0))
                        .child(
                            div()
                                .text_size(tokens.font_h2())
                                .font_weight(FontWeight::BOLD)
                                .text_color(tokens.palette.text)
                                .child(section_title),
                        )
                        .child(
                            div()
                                .text_size(tokens.font_caption())
                                .text_color(tokens.palette.text_3)
                                .child(format!("{} 首 · 双击播放 · 右键打开菜单", item_count)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .flex_none()
                        .child(section_chip(
                            tokens,
                            "home-chip-all",
                            "全部",
                            None,
                            active_filter == crate::ui::state::HomeFilter::All,
                            filter_for(crate::ui::state::HomeFilter::All),
                        ))
                        .child(section_chip(
                            tokens,
                            "home-chip-liked",
                            "喜欢",
                            Some(icons::HEART),
                            active_filter == crate::ui::state::HomeFilter::Liked,
                            filter_for(crate::ui::state::HomeFilter::Liked),
                        ))
                        .child(section_chip(
                            tokens,
                            "home-chip-recent",
                            "最近添加",
                            Some(icons::SPARKLES),
                            active_filter == crate::ui::state::HomeFilter::Recent,
                            filter_for(crate::ui::state::HomeFilter::Recent),
                        ))
                        .child({
                            let sort_click = sort_cb;
                            div()
                                .id("home-song-sort")
                                .size(px(28.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(8.0))
                                .border(px(1.0))
                                .border_color(tokens.palette.border)
                                .bg(tokens.palette.surface_2)
                                .text_color(tokens.palette.text_2)
                                .cursor_pointer()
                                .hover(move |style| {
                                    style
                                        .bg(tokens.palette.surface_3)
                                        .text_color(tokens.palette.text)
                                })
                                .when_some(sort_click, |this, click| {
                                    this.on_click(move |_, _, app| click(app))
                                })
                                .child(Icon::default().data(icons::SORT).with_size(px(15.0)))
                        }),
                ),
        );
    }

    if let Some(crumb) = crumb {
        match crumb.detail.clone() {
            // 详情页：渲染 hero（含自己的返回箭头），**不再叠一条面包屑**。
            // 设计稿的详情页只有 hero，多一条「← 全部歌手」是重复导航。
            Some(detail) => {
                let first_id = tracks.first().map(|track| track.id);
                let on_play = std::sync::Arc::clone(&on_play_track);
                let title = crumb.title.clone();
                let cover = crumb.cover.clone();
                let on_back = std::sync::Arc::new(on_crumb_back);
                let back_for_header = std::sync::Arc::clone(&on_back);
                let shuffle_tracks = std::sync::Arc::clone(&tracks);
                let shuffle_play = std::sync::Arc::clone(&on_play_track);
                let on_shuffle = move |app: &mut App| {
                    if shuffle_tracks.is_empty() {
                        return;
                    }
                    let index = rand::random_range(0..shuffle_tracks.len());
                    if let Some(track) = shuffle_tracks.get(index) {
                        shuffle_play(track.id, app);
                    }
                };
                list = list.child(crate::ui::components::detail_header::detail_header(
                    &tokens,
                    detail,
                    &title,
                    cover,
                    move |app| {
                        if let Some(id) = first_id {
                            on_play(id, app);
                        }
                    },
                    on_shuffle,
                    on_rescan.clone(),
                    move |app| back_for_header(app),
                ));
            }
            // 普通过滤列表（如搜索结果）：保留面包屑，它承担返回与上下文。
            None => {
                list = list.child(crumb_bar(tokens, crumb, on_crumb_back));
            }
        }
    }

    let mut list = list.child(header_row(tokens, row_height));

    if item_count == 0 {
        list = list.child(crate::ui::components::empty_state::library_empty_state(
            &tokens,
            is_loading,
            current_search_query,
        ));
    } else if let Some(rows) = static_rows {
        // 整页滚动（首页 / 详情页）：曲目直接铺在页面里，不再套固定高度的虚拟列表。
        // 表头已在分支前挂到 list 上，这里只追加曲目行与详情页底部区块。
        return list
            .child(div().w_full().flex().flex_col().pb(px(28.0)).children(rows))
            .children(footer);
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
                                on_favorite: Arc::clone(&rows_favorite),
                                on_context: rows_context.clone(),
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

    // 悬浮按钮组只在内部虚拟列表模式显示（整页滚动模式已提前返回）。
    list = list.child(floating_buttons(
        &tokens,
        scroll.clone(),
        current_index,
        chrome.back_to_top.clone(),
    ));

    // A-Z 索引条：独立 Entity 自己渲染，不参与列表重绘（设置里默认隐藏）。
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

/// 顶层页头（AppUI v1）：小号 accent 眉题 + 32/800 标题。
///
/// 主标题走 `font_page_title()`（32），眉题走 `font_micro()`（11）并用强调色；
/// 不再使用旧暖色原型的衬线斜体副标题。
fn page_heading(
    tokens: ThemeTokens,
    title: &'static str,
    eyebrow: &str,
    description: &str,
    actions: Option<gpui_kit::AnyElement>,
) -> impl IntoElement {
    let eyebrow = eyebrow.to_owned();
    let description = description.to_owned();
    div()
        .w_full()
        .flex_none()
        .flex()
        .items_end()
        .justify_between()
        .gap(px(16.0))
        .px(px(PAGE_PAD_X))
        .pt(px(26.0))
        .pb(px(20.0))
        .child(
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(6.0))
                .min_w(px(0.0))
                .child(
                    div()
                        .text_size(tokens.font_micro())
                        .font_weight(FontWeight::BOLD)
                        .text_color(tokens.palette.accent)
                        .child(eyebrow.to_uppercase()),
                )
                .child(
                    div()
                        .text_size(tokens.font_page_title())
                        .font_weight(FontWeight::BOLD)
                        .text_color(tokens.palette.text)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(tokens.font_caption())
                        .text_color(tokens.palette.text_2)
                        .child(description),
                ),
        )
        .children(actions)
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

/// 表头。
///
/// 纯文字列名，**不可点击、没有排序箭头**——排序功能已按用户要求移除，
/// 列表固定按标题升序（与设计稿 `.tracks-head` 一致：六列 `# / 曲目 · 歌手 /
/// 专辑 / 时长 / 音质 / 更多`，时长与音质右对齐，底部 1px 分隔线）。
/// 歌曲区块的筛选胶囊（带可选点击回调）。
fn section_chip(
    tokens: ThemeTokens,
    id: &'static str,
    label: &'static str,
    icon: Option<&'static [u8]>,
    active: bool,
    on_click: Option<SimpleCallback>,
) -> impl IntoElement {
    let base = div()
        .id(id)
        .h(px(28.0))
        .px(px(11.0))
        .flex()
        .items_center()
        .gap(px(5.0))
        .rounded_full()
        .border(px(1.0))
        .text_size(tokens.font_caption())
        .cursor_pointer();
    let chip = if active {
        base.border_color(tokens.palette.accent_line)
            .bg(tokens.palette.accent_soft)
            .text_color(tokens.palette.accent)
            .font_weight(FontWeight::SEMIBOLD)
    } else {
        base.border_color(tokens.palette.border)
            .text_color(tokens.palette.text_2)
            .hover(move |style| {
                style
                    .bg(tokens.palette.surface_hover)
                    .text_color(tokens.palette.text)
                    .border_color(tokens.palette.border_strong)
            })
    };
    let chip = chip.when_some(icon, |this, icon| {
        this.child(Icon::default().data(icon).with_size(px(13.0)))
    });
    let chip = chip.when_some(on_click, |this, click| {
        this.on_click(move |_, _, app| click(app))
    });
    chip.child(label)
}

fn header_row(tokens: ThemeTokens, row_height: gpui_kit::Pixels) -> impl IntoElement {
    div()
        .w_full()
        .h(px(HEADER_HEIGHT))
        .flex_none()
        .flex()
        .items_center()
        // 与数据行完全一致的内边距与列距，表头与列内容才能严丝合缝地对齐。
        // 页面留白（32px）+ 行内留白（12px）两层叠加，与原型 `.pad` + `.trow` 一致。
        .pl(px(PAGE_PAD_X + ROW_PADDING_X))
        .pr(px(PAGE_PAD_X + ROW_PADDING_RIGHT))
        .gap(px(COL_GAP))
        .border_b(px(1.0))
        .border_color(tokens.palette.border)
        .bg(tokens.palette.bg)
        .text_size(tokens.font_micro())
        .text_color(tokens.palette.text_3)
        .when_some(tokens.font_mono, |this, mono| this.font_family(mono))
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
                .child("曲目 / 歌手"),
        )
        .child(div().w(px(COL_ALBUM_W)).child("专辑"))
        .child(div().w(px(COL_GENRE_W)).child("流派"))
        .child(div().w(px(COL_DURATION_W)).text_right().child("时长"))
        // 音质列：数字徽章，与数据行一样右对齐。
        .child(div().w(px(COL_QUALITY_W)).text_right().child("音质"))
        // 收藏列与行尾更多操作列：表头留空占位，与数据行对齐。
        .child(div().w(px(COL_FAVORITE_W)).flex_none())
        .child(div().w(px(COL_ACTIONS_W)).flex_none())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::{ROW_COVER, ROW_HEIGHT, row_cover_size};

    #[test]
    fn cover_matches_design_at_default_row_height() {
        // 设计稿：58px 行高配 34px 封面，上下各留 12px。
        assert_eq!(row_cover_size(ROW_HEIGHT), ROW_COVER);
    }

    #[test]
    fn cover_shrinks_with_row_height_and_never_exceeds_cap() {
        // Compact 皮肤 46px 列表行高：封面收敛在 34px 以内；
        // 更矮的行必须跟着缩，不能顶满整行。
        assert!(row_cover_size(46.0) <= ROW_COVER);
        let compact = row_cover_size(40.0);
        assert!(compact < 40.0, "封面必须比行高矮，否则没有上下留白");
        assert!(compact > 24.0, "封面太小会看不清，{compact} 过小");
    }
}
