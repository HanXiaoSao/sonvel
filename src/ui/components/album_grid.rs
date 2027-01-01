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
use crate::ui::components::empty_state::empty_state;
use crate::ui::components::thumbnail::Thumbnail;
use crate::ui::context::ThemeTokens;
use crate::ui::icons;

/// 卡片间距。设计稿 `.grid` gap 是 24。
const GAP: f32 = 24.0;
/// 卡片内边距（`.album-card { padding:8px }`）。
const CARD_PADDING: f32 = 8.0;
/// 卡片圆角（`.album-card { border-radius:14px }`）。
const CARD_RADIUS: f32 = 14.0;
/// 卡片宽度占比：为 `gap` 预留横向空间，保证 5 张专辑卡片真正排在一行。
const CARD_WIDTH_FRACTION: f32 = 0.178;
/// 歌手卡片宽度占比：六列 + gap。
const ARTIST_CARD_WIDTH_FRACTION: f32 = 0.147;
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
/// 展开排序下拉的回调：参数是按钮左下角的窗口坐标。
pub(crate) type SortMenuHandler = Arc<dyn Fn(f32, f32, &mut App) + 'static>;
/// 「导入文件夹」按钮回调。
pub(crate) type ImportHandler = Arc<dyn Fn(&mut App) + 'static>;

/// 专辑库排序方式（设计稿 `.select` 下拉）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum AlbumSort {
    /// 按专辑名（拼音）——仓储的默认顺序。
    #[default]
    Name,
    /// 按入库时间，新的在前。
    RecentlyAdded,
    /// 按曲目数，多的在前。
    TrackCount,
}

impl AlbumSort {
    fn label(self) -> &'static str {
        self.text()
    }

    /// 公开给 `Root` 渲染下拉菜单用。
    pub(crate) fn text(self) -> &'static str {
        match self {
            Self::Name => "按名称",
            Self::RecentlyAdded => "按添加时间",
            Self::TrackCount => "按曲目数",
        }
    }
}

/// 工具栏状态与回调。
pub(crate) struct AlbumToolbar {
    pub filter: AlbumFilter,
    pub view: AlbumViewMode,
    pub sort: AlbumSort,
    /// `now_ms`：判断「最近添加」用。由调用方传入，避免渲染时读系统时间。
    pub now_ms: i64,
    /// 工具栏的筛选回调。
    pub on_filter: FilterHandler,
    pub on_view: ViewHandler,
    pub on_sort: SortMenuHandler,
    /// 「导入文件夹」按钮回调。
    pub on_import: Arc<dyn Fn(&mut App) + 'static>,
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
    let header = page_header(
        tokens,
        "专辑",
        albums_subtitle(&albums),
        Some(Arc::clone(&toolbar.on_import)),
    );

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
        // 副行按设计稿是「艺人 · 年份」；年份缺失时退回曲目数，
        // 不为了让格式统一而留一个空的后半段。
        let subtitle = match (entry.artist.trim().is_empty(), entry.year) {
            (true, Some(year)) => format!("未知艺人 · {year}"),
            (true, None) => UNKNOWN_ARTIST.to_owned(),
            (false, Some(year)) => format!("{} · {year}", entry.artist),
            (false, None) => format!("{} · {} 首", entry.artist, entry.track_count),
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
        empty_state(
            &tokens,
            None,
            "没有符合筛选条件的专辑",
            "换个筛选条件试试。",
        )
        .into_any_element()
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
    let header = page_header(tokens, "艺术家", format!("共 {count} 位"), None);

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

/// 专辑库工具栏（设计稿 02 屏）：
/// `[chip…] ....... [按添加时间 ▾] [网格|列表]`
///
/// 设计稿在这里还有一个「在专辑中筛选」输入框，按用户要求已移除。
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

    // 排序下拉（设计稿 `.select`）。
    row = row.child(sort_select(tokens, toolbar));

    // 视图切换：网格 / 列表。
    row = row.child(segmented(tokens, toolbar));

    row
}

/// 排序下拉按钮。点击**展开菜单**（不是直接切换排序）。
///
/// 按下的位置决定浮层落点：记录按钮左下角的窗口坐标，由 `Root` 在顶层渲染
/// 真正的菜单——与右键菜单同一套机制，避免浮层被网格容器裁掉。
fn sort_select(tokens: ThemeTokens, toolbar: &AlbumToolbar) -> impl IntoElement {
    let on_open = Arc::clone(&toolbar.on_sort);
    let current = toolbar.sort;
    div()
        .id("album-sort-select")
        .flex_none()
        .h(px(34.0))
        .px(px(12.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .rounded(px(6.0))
        .bg(tokens.palette.surface_2)
        .text_size(tokens.font_small())
        .text_color(tokens.palette.text)
        .cursor_pointer()
        .hover(move |style| style.bg(tokens.palette.surface_3))
        // 用 `on_mouse_down` 而不是 `on_click`：这里需要指针的**窗口坐标**来
        // 定位浮层，而 `ClickEvent` 只给元素内相对位置。
        .on_mouse_down(gpui_kit::MouseButton::Left, move |event, _, app| {
            let position = event.position;
            on_open(f32::from(position.x), f32::from(position.y) + 4.0, app);
        })
        .child(
            gpui_kit::component::Icon::default()
                .data(icons::SORT)
                .with_size(px(16.0)),
        )
        .child(current.label())
        .child(
            gpui_kit::component::Icon::default()
                .data(icons::CHEVRON_DOWN)
                .with_size(px(14.0)),
        )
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
fn page_header(
    tokens: ThemeTokens,
    title: &'static str,
    sub: String,
    on_import: Option<ImportHandler>,
) -> impl IntoElement {
    div()
        .w_full()
        .flex_none()
        .flex()
        .items_end()
        .justify_between()
        .px(px(PAGE_PAD))
        .pt(px(26.0))
        .pb(px(20.0))
        // 左：眉题 + 标题 + 副标题（AppUI v1 `page-head`）。
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(5.0))
                .child(
                    div()
                        .text_size(tokens.font_micro())
                        .font_weight(FontWeight::BOLD)
                        .text_color(tokens.palette.accent)
                        .child("LIBRARY · 资料库"),
                )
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
                ),
        )
        // 右：「导入文件夹」次按钮（AppUI v1 secondary）。
        .child({
            let on_import = on_import.clone();
            div()
                .id("album-import-folder")
                .flex_none()
                .h(px(36.0))
                .px(px(15.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .rounded(px(11.0))
                .border(px(1.0))
                .border_color(tokens.palette.border)
                .bg(tokens.palette.surface_2)
                .text_size(tokens.font_small())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.palette.text)
                .cursor_pointer()
                .hover(move |style| {
                    style
                        .bg(tokens.palette.surface_3)
                        .border_color(tokens.palette.border_strong)
                })
                .on_click(move |_, _, app| {
                    if let Some(handler) = &on_import {
                        handler(app);
                    }
                })
                .child(
                    gpui_kit::component::Icon::default()
                        .data(icons::FOLDER)
                        .with_size(px(16.0)),
                )
                .child("导入文件夹")
        })
}

/// 专辑页副标题：「218 张专辑 · 本地 FLAC / WAV / MP3」。
///
/// 格式列表取自本库实际出现过的格式（去重、排序）；没有任何格式时省略该段。
fn albums_subtitle(albums: &[AlbumEntry]) -> String {
    let mut formats: Vec<&str> = albums
        .iter()
        .flat_map(|entry| entry.formats.iter().map(String::as_str))
        .collect();
    formats.sort_unstable();
    formats.dedup();

    if formats.is_empty() {
        format!("{} 张专辑 · 本地文件", albums.len())
    } else {
        format!("{} 张专辑 · 本地 {}", albums.len(), formats.join(" / "))
    }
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
    let hover = tokens.palette.surface_hover;

    div()
        .id(SharedString::from(format!("grid-card-{id}")))
        // 每列 1/5 宽：窗口变宽卡片跟着变宽，始终保持 5 列（设计稿 `.grid--5`）。
        .w(gpui_kit::relative(if is_artist {
            ARTIST_CARD_WIDTH_FRACTION
        } else {
            CARD_WIDTH_FRACTION
        }))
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
                // 悬停底色：设计稿 `.album-card:hover { background:surface-hover }`，
                // 4.5% 极淡。关键是要先把自身裁进圆角——GPUI 不会自动按
                // `rounded` 裁背景，不裁的话会画出一个直角灰块，非常难看。
                .overflow_hidden()
                .hover(move |style| style.bg(hover))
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
