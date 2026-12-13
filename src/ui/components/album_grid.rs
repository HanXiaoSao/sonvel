//! 专辑 / 艺术家网格。
//!
//! 严格对齐设计稿 `02-albums`：
//!
//! ```css
//! .grid--5     { grid-template-columns:repeat(5,minmax(0,1fr)); }
//! .album-card  { display:flex; flex-direction:column; gap:12px;
//!                padding:8px; border-radius:14px; }
//! .album-card .t { font-size:14px; font-weight:600; }
//! .album-card .a { font-size:13px; color:text-2; margin-top:1px; }
//! ```
//!
//! # 封面来源
//!
//! 专辑与歌手本身都没有图片，封面存在各自曲目的内嵌图里。组合根先用
//! `ThumbnailStore::cover_for` 按组内 `MIN(id)` 取好封面实体，再按顺序传进来
//! （`covers[i]` 对应 `albums[i]`）。这样网格函数是纯渲染，不碰解码管线。

use std::sync::Arc;

use gpui_kit::component::Sizable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px,
};

use crate::domain::track::{AlbumEntry, ArtistEntry, UNKNOWN_ALBUM, UNKNOWN_ARTIST};
use crate::ui::components::thumbnail::Thumbnail;
use crate::ui::context::ThemeTokens;
use crate::ui::icons;

/// 每行卡片数（设计稿 `.grid--5`）。
const COLUMNS: f32 = 5.0;
/// 卡片间距。设计稿 `.grid` gap 是 24。
const GAP: f32 = 24.0;
/// 卡片内边距（`.album-card { padding:8px }`）。
const CARD_PADDING: f32 = 8.0;
/// 卡片圆角（`.album-card { border-radius:14px }`）。
const CARD_RADIUS: f32 = 14.0;
/// 封面高度。GPUI 没有 aspect-ratio，固定高度在 5 列下比例接近正方形。
const COVER_HEIGHT: f32 = 170.0;
/// 页面左右留白（设计稿 `.pad` 32px）。
const PAGE_PAD: f32 = 32.0;

/// 下钻回调。
type OpenCallback = Arc<dyn Fn(String, &mut App) + 'static>;

/// 专辑库筛选条件（设计稿 `.chip` 那一行）。
///
/// 全部在前端过滤：专辑已一次性从数据库聚合出来（几百条），
/// 再跑一趟 SQL 反而更慢，也让「切换 chip 立刻响应」变难。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum AlbumFilter {
    #[default]
    All,
    /// 最近 30 天入库。
    RecentlyAdded,
    /// 一张都没播过。
    Unplayed,
    /// 整张都是无损格式。
    Lossless,
}

impl AlbumFilter {
    const ALL: [Self; 4] = [
        Self::All,
        Self::RecentlyAdded,
        Self::Unplayed,
        Self::Lossless,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::RecentlyAdded => "最近添加",
            Self::Unplayed => "未播放",
            Self::Lossless => "无损",
        }
    }

    /// 该筛选下命中的专辑数量，用于 chip 上的计数。
    fn count(self, albums: &[AlbumEntry], now_ms: i64) -> usize {
        albums
            .iter()
            .filter(|entry| self.matches(entry, now_ms))
            .count()
    }

    fn matches(self, entry: &AlbumEntry, now_ms: i64) -> bool {
        match self {
            Self::All => true,
            // 30 天：够长到覆盖「最近入库的一批」，又不会把整库都算进来。
            Self::RecentlyAdded => entry.added_at_ms >= now_ms - RECENT_WINDOW_MS,
            Self::Unplayed => !entry.played,
            Self::Lossless => entry.lossless,
        }
    }
}

/// 供组合根在渲染前过滤专辑用。
///
/// 渲染函数内部不做过滤：把「筛出哪些下标」与「怎么摆」分开，
/// 这样切换 chip 时只影响传入的 `visible`，网格布局代码不需要重算。
pub(crate) fn filter_matches(filter: AlbumFilter, entry: &AlbumEntry, now_ms: i64) -> bool {
    filter.matches(entry, now_ms)
}

/// 「最近添加」的时间窗口：30 天（毫秒）。
const RECENT_WINDOW_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// 视图模式（设计稿 `.segmented`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum AlbumViewMode {
    #[default]
    Grid,
    List,
}

/// 工具栏的筛选回调。
pub(crate) type FilterHandler = Arc<dyn Fn(AlbumFilter, &mut App) + 'static>;
/// 工具栏的视图切换回调。
pub(crate) type ViewHandler = Arc<dyn Fn(AlbumViewMode, &mut App) + 'static>;

/// 工具栏状态与回调。
pub(crate) struct AlbumToolbar {
    pub filter: AlbumFilter,
    pub view: AlbumViewMode,
    /// `now_ms`：判断「最近添加」用。由调用方传入，避免渲染时读系统时间。
    pub now_ms: i64,
    pub on_filter: FilterHandler,
    pub on_view: ViewHandler,
}

/// 卡片类型：决定封面形状。
#[derive(Clone, Copy, PartialEq, Eq)]
enum GridKind {
    Album,
    Artist,
}

/// 专辑网格。
///
/// `visible` 是已按 `toolbar.filter` 过滤后的下标（与 `covers` 一一对应），
/// 由组合根算好传进来——筛选逻辑不放在渲染函数里，避免每帧重算。
pub(crate) fn album_grid(
    tokens: &ThemeTokens,
    albums: Arc<Vec<AlbumEntry>>,
    covers: Vec<Option<Entity<Thumbnail>>>,
    visible: Vec<usize>,
    toolbar: AlbumToolbar,
    on_open: impl Fn(String, &mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    let on_open: OpenCallback = Arc::new(on_open);
    let count = albums.len();
    let header = page_header(tokens, "专辑", format!("共 {count} 张"));

    // 工具栏即使列表为空也要渲染：用户需要靠筛选项排除「筛出 0 条」的情况。
    let bar = album_toolbar(tokens, &albums, &toolbar);

    if albums.is_empty() {
        return empty_page(
            tokens,
            header,
            "暂无专辑",
            "曲库里还没有识别到专辑信息。",
            icons::DISC,
        );
    }

    let filtered_count = visible.len();
    // 网格用 `flex_wrap`（5 列自动换行）；列表用纵向排列。同一个容器按模式切。
    let mut grid = grid_container("album-grid-scroll", toolbar.view);
    for index in &visible {
        let Some(entry) = albums.get(*index) else {
            continue;
        };
        let title = if entry.name.trim().is_empty() {
            UNKNOWN_ALBUM.to_owned()
        } else {
            entry.name.clone()
        };
        let subtitle = if entry.artist.trim().is_empty() {
            UNKNOWN_ARTIST.to_owned()
        } else {
            format!("{} · {} 首", entry.artist, entry.track_count)
        };
        let cover = covers.get(*index).cloned().flatten();
        let click_name = entry.name.clone();
        let handler = Arc::clone(&on_open);
        // 列表视图与网格视图共用同一份卡片数据，只是布局不同。
        grid = grid.child(match toolbar.view {
            AlbumViewMode::Grid => grid_card(
                tokens,
                entry.name.clone(),
                title,
                subtitle,
                cover,
                GridKind::Album,
                move |app| handler(click_name.clone(), app),
            )
            .into_any_element(),
            AlbumViewMode::List => list_row(
                tokens,
                entry.name.clone(),
                title,
                subtitle,
                entry.track_count,
                cover,
                move |app| handler(click_name.clone(), app),
            ),
        });
    }

    let body = if filtered_count == 0 {
        empty_state_text(tokens, "没有符合筛选条件的专辑", "换个筛选条件试试。")
    } else {
        grid.into_any_element()
    };

    div()
        .w_full()
        .h_full()
        .flex()
        .flex_col()
        .bg(tokens.palette.bg)
        .child(header)
        .child(bar)
        .child(body)
}

/// 艺术家网格（卡片形式与专辑一致，封面为圆形）。
pub(crate) fn artist_grid(
    tokens: &ThemeTokens,
    artists: Arc<Vec<ArtistEntry>>,
    covers: Vec<Option<Entity<Thumbnail>>>,
    on_open: impl Fn(String, &mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    let on_open: OpenCallback = Arc::new(on_open);
    let count = artists.len();
    let header = page_header(tokens, "艺术家", format!("共 {count} 位"));

    if artists.is_empty() {
        return empty_page(
            tokens,
            header,
            "暂无艺术家",
            "曲库里还没有识别到艺术家信息。",
            icons::USER,
        );
    }

    let mut grid = grid_container("artist-grid-scroll", AlbumViewMode::Grid);
    for (index, entry) in artists.iter().enumerate() {
        let cover = covers.get(index).cloned().flatten();
        let click_name = entry.name.clone();
        let handler = Arc::clone(&on_open);
        grid = grid.child(grid_card(
            tokens,
            entry.name.clone(),
            entry.name.clone(),
            format!("{} 首曲目", entry.track_count),
            cover,
            GridKind::Artist,
            move |app| handler(click_name.clone(), app),
        ));
    }

    div()
        .w_full()
        .h_full()
        .flex()
        .flex_col()
        .bg(tokens.palette.bg)
        .child(header)
        .child(grid)
}

/// 卡片网格 / 列表 的滚动容器。
fn grid_container(id: &'static str, mode: AlbumViewMode) -> gpui_kit::Stateful<gpui_kit::Div> {
    let base = div()
        .id(id)
        .w_full()
        .flex_1()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .px(px(PAGE_PAD))
        .pb(px(PAGE_PAD));
    match mode {
        // 网格：横向换行 + 卡片间距。
        AlbumViewMode::Grid => base.flex().flex_wrap().gap(px(GAP)),
        // 列表：纵向单列。
        AlbumViewMode::List => base.flex().flex_col().gap(px(4.0)),
    }
}

/// 列表视图的一行：小封面 + 专辑名 / 艺人 + 曲目数。
fn list_row(
    tokens: ThemeTokens,
    id: String,
    title: String,
    subtitle: String,
    track_count: u32,
    cover: Option<Entity<Thumbnail>>,
    on_click: impl Fn(&mut App) + 'static,
) -> gpui_kit::AnyElement {
    let initial: SharedString = title.chars().next().unwrap_or('?').to_string().into();
    div()
        .id(SharedString::from(format!("album-list-row-{id}")))
        .w_full()
        .flex_none()
        .h(px(56.0))
        .px(px(8.0))
        .flex()
        .items_center()
        .gap(px(12.0))
        .rounded(px(6.0))
        .cursor_pointer()
        .hover(move |style| style.bg(tokens.palette.surface_hover))
        .on_click(move |_, _, app| on_click(app))
        .child(
            div()
                .w(px(40.0))
                .h(px(40.0))
                .flex_none()
                .rounded(px(6.0))
                .overflow_hidden()
                .bg(tokens.palette.surface_2)
                .flex()
                .items_center()
                .justify_center()
                .child(match cover {
                    Some(entity) => entity.into_any_element(),
                    None => div()
                        .text_size(tokens.font_h3())
                        .font_weight(FontWeight::BOLD)
                        .text_color(tokens.accent)
                        .child(initial)
                        .into_any_element(),
                }),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .child(
                    div()
                        .truncate()
                        .text_size(tokens.font_body())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.palette.text)
                        .child(title),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(tokens.font_small())
                        .text_color(tokens.palette.text_2)
                        .child(subtitle),
                ),
        )
        .child(
            div()
                .flex_none()
                .text_size(tokens.font_micro())
                .text_color(tokens.palette.text_3)
                .child(format!("{track_count} 首")),
        )
        .into_any_element()
}

/// 空状态页：保留页头，下面接统一空状态。
fn empty_page(
    tokens: ThemeTokens,
    header: impl IntoElement,
    title: &'static str,
    description: &'static str,
    icon: &'static [u8],
) -> gpui_kit::Div {
    div()
        .w_full()
        .h_full()
        .flex()
        .flex_col()
        .bg(tokens.palette.bg)
        .child(header)
        .child(crate::ui::components::empty_state::empty_state(
            &tokens,
            Some(icon),
            title,
            description,
        ))
}

/// 板块内的空提示（不占满整页，保留上面的工具栏）。
fn empty_state_text(
    tokens: ThemeTokens,
    title: &'static str,
    description: &'static str,
) -> gpui_kit::AnyElement {
    div()
        .flex_1()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(8.0))
        .py(px(48.0))
        .child(
            div()
                .text_size(tokens.font_h2())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.palette.text)
                .child(title),
        )
        .child(
            div()
                .text_size(tokens.font_small())
                .text_color(tokens.palette.text_2)
                .child(description),
        )
        .into_any_element()
}

/// 专辑库工具栏（设计稿 02 屏）：筛选 chip + 视图切换 segmented。
///
/// ```css
/// .chip      { height:28px; padding:0 12px; border-radius:999px;
///              background:surface-2; }
/// .chip.on   { background:text; color:bg; }
/// .segmented { padding:3px; gap:2px; background:surface-2; border-radius:6px; }
/// .segmented button { height:26px; border-radius:5px; }
/// .segmented button.on { background:surface; color:text; }
/// ```
fn album_toolbar(
    tokens: ThemeTokens,
    albums: &[AlbumEntry],
    toolbar: &AlbumToolbar,
) -> impl IntoElement {
    let mut row = div()
        .w_full()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(8.0))
        .px(px(PAGE_PAD))
        .pb(px(16.0));

    // 筛选 chip：每个都带真实计数。
    for filter in AlbumFilter::ALL {
        let on_filter = Arc::clone(&toolbar.on_filter);
        let selected = toolbar.filter == filter;
        row = row.child(chip(
            tokens,
            format!(
                "{} {}",
                filter.label(),
                filter.count(albums, toolbar.now_ms)
            ),
            selected,
            move |app| on_filter(filter, app),
        ));
    }

    row = row.child(div().flex_1());

    // 视图切换：网格 / 列表。
    row = row.child(segmented(tokens, toolbar));

    row
}

/// 一个筛选 chip。
fn chip(
    tokens: ThemeTokens,
    label: String,
    selected: bool,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(SharedString::from(format!("album-chip-{label}")))
        .flex_none()
        .h(px(28.0))
        .px(px(12.0))
        .flex()
        .items_center()
        .rounded(px(999.0))
        .bg(if selected {
            tokens.palette.text
        } else {
            tokens.palette.surface_2
        })
        .text_size(tokens.font_small())
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(if selected {
            tokens.palette.bg
        } else {
            tokens.palette.text_2
        })
        .cursor_pointer()
        .when(!selected, move |this| {
            this.hover(move |style| {
                style
                    .bg(tokens.palette.surface_3)
                    .text_color(tokens.palette.text)
            })
        })
        .on_click(move |_, _, app| on_click(app))
        .child(label)
}

/// 网格 / 列表视图切换。
fn segmented(tokens: ThemeTokens, toolbar: &AlbumToolbar) -> impl IntoElement {
    let mut group = div()
        .id("album-view-segmented")
        .flex_none()
        .flex()
        .items_center()
        .gap(px(2.0))
        .p(px(3.0))
        .rounded(px(6.0))
        .bg(tokens.palette.surface_2);

    for (mode, icon, label) in [
        (AlbumViewMode::Grid, icons::GRID, "网格视图"),
        (AlbumViewMode::List, icons::LIST, "列表视图"),
    ] {
        let on_view = Arc::clone(&toolbar.on_view);
        let selected = toolbar.view == mode;
        group = group.child(
            div()
                .id(SharedString::from(format!("album-view-{label}")))
                .w(px(28.0))
                .h(px(26.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.0))
                .when(selected, |this| {
                    this.bg(tokens.palette.surface)
                        .text_color(tokens.palette.text)
                })
                .when(!selected, |this| this.text_color(tokens.palette.text_2))
                .cursor_pointer()
                .hover(move |style| style.text_color(tokens.palette.text))
                .on_click(move |_, _, app| on_view(mode, app))
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(label).build(window, cx)
                })
                .child(
                    gpui_kit::component::Icon::default()
                        .data(icon)
                        .with_size(px(16.0)),
                ),
        );
    }

    group
}

/// 设计稿 `.page-head`：标题 28px/700，右侧副标题 13px。
fn page_header(tokens: ThemeTokens, title: &'static str, sub: String) -> impl IntoElement {
    div()
        .w_full()
        .flex_none()
        .flex()
        .items_end()
        .justify_between()
        .px(px(PAGE_PAD))
        .pt(px(24.0))
        .pb(px(20.0))
        .child(
            div()
                .text_size(tokens.font_display())
                .font_weight(FontWeight::BOLD)
                .text_color(tokens.palette.text)
                .child(title),
        )
        .child(
            div()
                .text_size(tokens.font_small())
                .text_color(tokens.palette.text_2)
                .child(sub),
        )
}

/// 一张网格卡片（专辑 / 歌手共用）。
fn grid_card(
    tokens: ThemeTokens,
    id: String,
    title: String,
    subtitle: String,
    cover: Option<Entity<Thumbnail>>,
    kind: GridKind,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let is_artist = kind == GridKind::Artist;
    let initial: SharedString = title.chars().next().unwrap_or('?').to_string().into();
    let cover_radius = if is_artist { 999.0 } else { 10.0 };

    div()
        .id(SharedString::from(format!("grid-card-{id}")))
        // 每列 1/5 宽：窗口变宽卡片跟着变宽，始终保持 5 列（设计稿 `.grid--5`）。
        .w(gpui_kit::relative(1.0 / COLUMNS))
        .flex_none()
        // 左右各让出半格间距，抵消 `gap` 在行首尾留下的空档。
        .px(px(GAP / 2.0))
        .cursor_pointer()
        .on_click(move |_, _, app| on_click(app))
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .p(px(CARD_PADDING))
                .rounded(px(CARD_RADIUS))
                .hover(move |style| style.bg(tokens.palette.surface_hover))
                // 封面：专辑方形、歌手圆形。
                .child(
                    div()
                        .w_full()
                        .h(px(COVER_HEIGHT))
                        .flex_none()
                        .rounded(px(cover_radius))
                        .overflow_hidden()
                        .bg(tokens.palette.surface_2)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(match cover {
                            // 有封面来源：直接渲染解码后的图片。
                            Some(entity) => entity.into_any_element(),
                            // 该曲目没有内嵌封面：用首字色块，比空白更有信息量。
                            None => div()
                                .text_size(tokens.font_display())
                                .font_weight(FontWeight::BOLD)
                                .text_color(tokens.accent)
                                .child(initial)
                                .into_any_element(),
                        }),
                )
                .child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(tokens.font_body())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.palette.text)
                        .child(title),
                )
                .child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(tokens.font_small())
                        .text_color(tokens.palette.text_2)
                        .child(subtitle),
                ),
        )
}
