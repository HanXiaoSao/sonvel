//! 曲目列表缩略图缓存。
//!
//! 图片在后台线程提取并解码，结果按 `TrackId` 缓存在 LRU 中（最多 500 张）。
//! 每一行是一个独立 Entity，只订阅自己的缩略图 Entity：加载完成只通知该行，
//! 不触发整个虚拟列表重绘。`render()` 中没有文件 IO。

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext, BackgroundExecutor, Context, Entity, FontWeight, InteractiveElement,
    IntoElement, MouseButton, ObjectFit, ParentElement, Render, RenderImage, SharedString,
    StatefulInteractiveElement, Styled, StyledImage, Subscription, SvgRenderer, Window, div, img,
    px,
};

use crate::application::LibraryService;
use crate::base::id::TrackId;
use crate::domain::audio_format::QualityTier;
use crate::domain::track::TrackSummary;
use crate::infrastructure::image_loader;
use crate::ui::components::now_playing::decode_cover;
use crate::ui::components::track_list::{
    COL_ACTIONS_W, COL_ALBUM_W, COL_DURATION_W, COL_FAVORITE_W, COL_GAP, COL_GENRE_W, COL_INDEX_W,
    COL_QUALITY_W, PAGE_PAD_X, ROW_COVER_GAP, ROW_PADDING_RIGHT, ROW_PADDING_X, ROW_RADIUS,
    row_cover_size,
};
use crate::ui::context::ThemeTokens;
use crate::ui::format::format_time;
use crate::ui::icons;

/// 行内播放回调类型别名，避免 `Arc<dyn Fn(...)>` 在字段与参数中重复展开。
pub(crate) type PlayCallback = Arc<dyn Fn(TrackId, &mut App) + 'static>;
/// 右键菜单回调：曲目 id + 鼠标位置（窗口坐标）+ 窗口可用尺寸。
///
/// 尺寸一并传出，是因为菜单要在这里就夹到可见范围；行视图拿不到
/// 布局阶段之外的窗口信息，回调是唯一能同时看到两者的地方。
pub(crate) type ContextCallback = Arc<
    dyn Fn(TrackId, gpui_kit::Point<gpui_kit::Pixels>, gpui_kit::Size<gpui_kit::Pixels>, &mut App)
        + 'static,
>;

/// 收藏切换回调：曲目 id + 目标状态（true=收藏）。
pub(crate) type FavoriteCallback = Arc<dyn Fn(TrackId, bool, &mut App) + 'static>;

/// 一行的交互回调。打包传参，避免 `row_for` 参数继续膨胀。
#[derive(Clone)]
pub(crate) struct RowCallbacks {
    pub on_play: PlayCallback,
    pub on_favorite: FavoriteCallback,
    pub on_context: Option<ContextCallback>,
}

const MAX_THUMBNAILS: usize = 500;
/// 同时进行的缩略图解码任务上限。超出的行保持占位，下一次渲染再重试。
const MAX_CONCURRENT_LOADS: usize = 8;
/// 缩略图解码上限：64x64 RGBA 约 16KB，500 张也仅约 8MB。
const MAX_THUMB_PIXELS: u32 = 64;
/// 卡片封面解码上限。
///
/// 列表行用 64px 足够（行内封面只有 34px）；但专辑 / 歌手卡片的封面要
/// 铺满 170px 以上，用 64px 放大就是一团模糊。这里单独给 256px 一档：
/// 单张 256×256 RGBA 约 256KB，几百张专辑也只在可见时才解码，
/// 配合 LRU 上限不会失控。
const MAX_COVER_PIXELS: u32 = 256;

struct Entry {
    row: Entity<TrackRowView>,
    thumbnail: Entity<Thumbnail>,
}

pub(crate) struct Thumbnail {
    image: Option<Arc<RenderImage>>,
    loading: bool,
    /// 解码边长上限。列表行 64px、卡片封面 256px。
    max_pixels: u32,
    /// 每次派发加载递增；任务返回时用它判断结果是否已经过期。
    generation: u64,
    /// LRU 淘汰或行被复用时置位，任务返回后丢弃结果。
    cancelled: bool,
}

impl Thumbnail {
    fn new() -> Self {
        Self::with_size(MAX_THUMB_PIXELS)
    }

    fn with_size(max_pixels: u32) -> Self {
        Self {
            image: None,
            loading: false,
            max_pixels,
            generation: 0,
            cancelled: false,
        }
    }

    fn finish(&mut self, image: Option<Arc<RenderImage>>, cx: &mut Context<Self>) {
        self.image = image;
        self.loading = false;
        cx.notify();
    }

    fn cancel(&mut self) {
        self.cancelled = true;
        self.loading = false;
    }
}

impl Render for Thumbnail {
    /// 独立渲染封面。
    ///
    /// 列表行是自己在 `TrackRowView` 里读 `image` 画的；但专辑 / 歌手卡片
    /// 直接把 `Thumbnail` 当元素塞进容器，所以这里必须有 `Render`。
    /// 没有图时渲染透明占位——占位样式由外层容器决定（首字色块 / 底色）。
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        match self.image.clone() {
            Some(image) => gpui_kit::img(image).into_any_element(),
            None => div().into_any_element(),
        }
    }
}

pub(crate) struct ThumbnailStore {
    library: Arc<LibraryService>,
    executor: BackgroundExecutor,
    renderer: SvgRenderer,
    entries: HashMap<TrackId, Entry>,
    order: VecDeque<TrackId>,
    /// 专辑 / 艺术家卡片用的封面（键同样是曲目 id）。
    ///
    /// 与 `entries` 分开：`entries` 里的每条都挂着行视图 Entity，卡片不需要，
    /// 混用会让卡片封面意外保留一个永远不会被渲染的行。
    card_covers: HashMap<TrackId, Entity<Thumbnail>>,
    /// 当前正在解码的任务数，用于限制并发。
    active: Arc<AtomicUsize>,
}

impl ThumbnailStore {
    pub(crate) fn new(
        library: Arc<LibraryService>,
        executor: BackgroundExecutor,
        renderer: SvgRenderer,
    ) -> Self {
        Self {
            library,
            executor,
            renderer,
            entries: HashMap::new(),
            order: VecDeque::new(),
            card_covers: HashMap::new(),
            active: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// 取一行视图；首次访问时创建缩略图实体并派发后台加载任务。
    pub(crate) fn row_for(
        &mut self,
        track: TrackSummary,
        tokens: ThemeTokens,
        index: usize,
        is_current: bool,
        callbacks: RowCallbacks,
        cx: &mut Context<Self>,
    ) -> Entity<TrackRowView> {
        let track_id = track.id;
        let (row, thumbnail) = {
            let entry = self.entries.entry(track_id).or_insert_with(|| {
                let thumbnail = cx.new(|_| Thumbnail::new());
                let row = cx.new(|cx| TrackRowView::new(thumbnail.clone(), tokens, cx));
                Entry { row, thumbnail }
            });
            entry.row.update(cx, |row, cx| {
                row.update_props(track, tokens, index, is_current, callbacks, cx);
            });
            (entry.row.clone(), entry.thumbnail.clone())
        };

        // 未加载完成的行每次可见时都尝试派发；超过并发上限时保留占位，
        // 下一次渲染再重试，而不是一次性创建几百个解码任务。
        self.schedule_load(track_id, thumbnail, cx);
        self.touch(track_id, cx);
        row
    }

    /// 给专辑 / 艺术家卡片取封面。
    ///
    /// 与列表行**共用同一套 Thumbnail 解码管线**（`schedule_load`），但缓存
    /// 独立存在 `card_covers` 里：列表行的 `entries` 还挂着行视图 Entity，
    /// 卡片不需要那一层，混在一起会让「卡片封面」意外保留一个行视图。
    ///
    /// 返回 `None` 表示这首曲目没有内嵌封面（或没有曲目），调用方显示首字占位。
    pub(crate) fn cover_for(
        &mut self,
        id: Option<TrackId>,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Thumbnail>> {
        let id = id?;
        let thumbnail = self
            .card_covers
            .entry(id)
            .or_insert_with(|| cx.new(|_| Thumbnail::with_size(MAX_COVER_PIXELS)))
            .clone();
        self.schedule_load(id, thumbnail.clone(), cx);
        Some(thumbnail)
    }

    fn touch(&mut self, id: TrackId, cx: &mut Context<Self>) {
        if let Some(position) = self.order.iter().position(|item| *item == id) {
            self.order.remove(position);
        }
        self.order.push_back(id);

        while self.order.len() > MAX_THUMBNAILS {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(entry) = self.entries.remove(&oldest) {
                // 被淘汰的行即使任务已派发也不再写回结果。
                entry
                    .thumbnail
                    .update(cx, |thumbnail, _| thumbnail.cancel());
            }
        }
    }

    fn schedule_load(&self, id: TrackId, thumbnail: Entity<Thumbnail>, cx: &mut Context<Self>) {
        let active = self.active.clone();
        // 把解码尺寸一起带出来：`update` 之后拿不到 `thumbnail` 内部字段。
        let plan = thumbnail.update(cx, |thumbnail, cx| {
            if thumbnail.loading || thumbnail.image.is_some() {
                return None;
            }
            // 先占一个并发名额；超限时立即归还，等下一次渲染重试。
            if active.fetch_add(1, Ordering::AcqRel) >= MAX_CONCURRENT_LOADS {
                active.fetch_sub(1, Ordering::AcqRel);
                return None;
            }
            thumbnail.loading = true;
            thumbnail.cancelled = false;
            thumbnail.generation = thumbnail.generation.wrapping_add(1);
            cx.notify();
            Some((thumbnail.generation, thumbnail.max_pixels))
        });
        let Some((generation, max_pixels)) = plan else {
            return;
        };

        let library = self.library.clone();
        let executor = self.executor.clone();
        let renderer = self.renderer.clone();
        let active = self.active.clone();

        cx.spawn(async move |_, cx| {
            let result = executor
                .spawn(async move {
                    let details = library.get_track_details(id).ok()?;
                    let cover = match image_loader::load_cover_art(&details.path) {
                        Ok(Some(art)) => decode_cover(art, renderer, max_pixels),
                        Ok(None) => None,
                        Err(error) => {
                            tracing::debug!(
                                track_id = id.raw(),
                                error = %error,
                                "no embedded cover art for list thumbnail"
                            );
                            None
                        }
                    };
                    Some(cover)
                })
                .await;

            active.fetch_sub(1, Ordering::AcqRel);
            let image = result.flatten();
            thumbnail.update(cx, |thumbnail, cx| {
                // 行被 LRU 淘汰或已重新派发时，结果已经过期，直接丢弃。
                if thumbnail.generation == generation && !thumbnail.cancelled {
                    thumbnail.finish(image, cx);
                }
            });
        })
        .detach();
    }
}

pub(crate) struct TrackRowView {
    track: TrackSummary,
    tokens: ThemeTokens,
    index: usize,
    is_current: bool,
    on_play: PlayCallback,
    on_favorite: FavoriteCallback,
    on_context: Option<ContextCallback>,
    /// 鼠标是否悬停在本行。行背景直接按它切色，不走动画。
    hovered: bool,
    thumbnail: Entity<Thumbnail>,
    _thumbnail_subscription: Subscription,
}

impl TrackRowView {
    fn new(thumbnail: Entity<Thumbnail>, tokens: ThemeTokens, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&thumbnail, |_, _, cx| cx.notify());
        Self {
            track: TrackSummary {
                id: TrackId::from_raw(0),
                title: String::new(),
                artist: String::new(),
                album: String::new(),
                duration: std::time::Duration::ZERO,
                // 收藏功能已从 UI 移除，但数据层仍保留该字段（不删库列）。
                favorite: false,
                quality: crate::domain::audio_format::QualityTier::Standard,
            },
            index: 0,
            is_current: false,
            tokens,
            on_play: Arc::new(|_, _| {}),
            on_favorite: Arc::new(|_, _, _| {}),
            on_context: None,
            hovered: false,
            thumbnail,
            _thumbnail_subscription: subscription,
        }
    }

    fn update_props(
        &mut self,
        track: TrackSummary,
        tokens: ThemeTokens,
        index: usize,
        is_current: bool,
        callbacks: RowCallbacks,
        cx: &mut Context<Self>,
    ) {
        let changed = self.track != track
            || self.tokens.is_dark != tokens.is_dark
            || self.tokens.row_height != tokens.row_height
            || self.tokens.list_row_height != tokens.list_row_height
            || self.tokens.font_scale != tokens.font_scale
            || self.tokens.font_mono != tokens.font_mono
            || self.tokens.font_serif != tokens.font_serif
            || self.index != index
            || self.is_current != is_current;
        self.track = track;
        self.tokens = tokens;
        self.index = index;
        self.is_current = is_current;
        self.on_play = callbacks.on_play;
        self.on_favorite = callbacks.on_favorite;
        self.on_context = callbacks.on_context;
        if changed {
            cx.notify();
        }
    }
}

/// 音质徽章（原型 `.badge` / `.badge.hires`）。
///
/// 常态：`line` 描边 + 次文字色 + 等宽小字；Hi-Res：强调色文字 +
/// `accent_line` 描边 + `accent_soft` 底。高度 19、圆角 4、左右内边距 5。
fn quality_badge(tokens: ThemeTokens, tier: QualityTier) -> impl IntoElement {
    let hires = tier == QualityTier::HiRes;
    div()
        .flex_none()
        .h(px(19.0))
        .px(px(5.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.0))
        .border(px(1.0))
        .border_color(if hires {
            tokens.palette.accent_line
        } else {
            tokens.palette.border
        })
        .when(hires, |this| this.bg(tokens.palette.accent_soft))
        .text_size(tokens.font_badge())
        .font_weight(FontWeight::MEDIUM)
        .text_color(if hires {
            tokens.palette.accent
        } else {
            tokens.palette.text_2
        })
        .when_some(tokens.font_mono, |this, mono| this.font_family(mono))
        .child(tier.label())
}

impl Render for TrackRowView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.tokens;
        let height = px(tokens.list_row_height);
        // 设计稿：行主文本 14px（--fs-body），艺人/专辑 13px（--fs-sm）。
        let text_size = tokens.font_body();
        let muted_size = tokens.font_small();
        let duration = format_time(self.track.duration);
        let track_id = self.track.id;
        let on_play = Arc::clone(&self.on_play);
        let on_context = self.on_context.clone();
        let hovered = self.hovered;
        let hover_entity = cx.entity().clone();

        let is_current = self.is_current;
        // 配色按设计稿：当前行用 accent-soft 底 + accent 序号，
        // 是「当前播放」这一语义唯一的视觉标记。之前用前景色叠加，
        // 在明暗主题下明度方向不稳定，且与选中态没有区分度。
        let base_background = if is_current {
            tokens.palette.accent_soft
        } else {
            tokens.palette.bg
        };
        let hover_background = if is_current {
            tokens.palette.accent_soft
        } else {
            tokens.palette.surface_hover
        };
        // 标题永远是主文字色；当前行靠底色和序号标出，不改字色，
        // 避免长列表里整行变成彩色反而更难读。
        let title_color = tokens.palette.text;
        let index_color = if is_current {
            tokens.palette.accent
        } else {
            tokens.palette.text_3
        };
        let secondary_color = if is_current {
            tokens.palette.text_2
        } else {
            tokens.palette.text_3
        };

        let cover_size = row_cover_size(f32::from(height));
        let cover = {
            let thumbnail = self.thumbnail.read(cx);
            let frame = div()
                .w(px(cover_size))
                .h(px(cover_size))
                .flex_none()
                .rounded(px(10.0))
                .overflow_hidden()
                .bg(tokens.surface);
            match thumbnail.image.clone() {
                Some(image) => frame.child(
                    img(image)
                        .w_full()
                        .h_full()
                        .rounded(px(10.0))
                        .object_fit(ObjectFit::Cover),
                ),
                None => frame.flex().items_center().justify_center().child(
                    div()
                        .text_size(tokens.font_small())
                        .text_color(tokens.muted_foreground.opacity(0.35))
                        .child("♪"),
                ),
            }
        };

        // 收藏心形按钮：常态弱化，收藏后珊瑚色实心。
        let favorite_button = {
            let favorite_callback = Arc::clone(&self.on_favorite);
            let is_favorite = self.track.favorite;
            div()
                .id(SharedString::from(format!(
                    "track-favorite-{}",
                    track_id.raw()
                )))
                .flex_none()
                .w(px(COL_FAVORITE_W))
                .h(px(30.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(7.0))
                .opacity(if is_favorite || hovered { 1.0 } else { 0.55 })
                .text_color(if is_favorite {
                    tokens.palette.coral
                } else if hovered {
                    tokens.palette.text_2
                } else {
                    tokens.palette.text_3
                })
                .cursor_pointer()
                .hover(move |style| {
                    style
                        .bg(tokens.palette.surface_2)
                        .text_color(tokens.palette.coral)
                })
                .tooltip(move |window, cx| {
                    Tooltip::new(if is_favorite {
                        "取消收藏"
                    } else {
                        "收藏"
                    })
                    .build(window, cx)
                })
                .on_mouse_down(MouseButton::Left, move |_, _, app| {
                    app.stop_propagation();
                    favorite_callback(track_id, !is_favorite, app);
                })
                .child(
                    Icon::default()
                        .data(if is_favorite {
                            icons::HEART_FILLED
                        } else {
                            icons::HEART
                        })
                        .with_size(px(15.0)),
                )
        };

        // 行尾更多操作按钮：原型 `.more-btn`（28×30、圆角 7、常态透明度 .55、
        // 悬停行内提亮、点击打开曲目菜单）。阻止冒泡，避免触发整行「点击播放」。
        let more_button = {
            let more_context = on_context.clone();
            div()
                .id(SharedString::from(format!("track-more-{}", track_id.raw())))
                .flex_none()
                .w(px(COL_ACTIONS_W))
                .h(px(30.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(7.0))
                .opacity(if hovered { 1.0 } else { 0.55 })
                .text_color(if hovered {
                    tokens.palette.text
                } else {
                    tokens.palette.text_3
                })
                .cursor_pointer()
                .hover(move |style| {
                    style
                        .bg(tokens.palette.surface_2)
                        .text_color(tokens.palette.text)
                })
                .tooltip(move |window, cx| Tooltip::new("更多操作").build(window, cx))
                .on_mouse_down(MouseButton::Left, move |event, window, app| {
                    app.stop_propagation();
                    if let Some(handler) = &more_context {
                        handler(track_id, event.position, window.viewport_size(), app);
                    }
                })
                .child(Icon::default().data(icons::MORE).with_size(px(14.0)))
        };

        let row = div()
            .id(track_id.raw().to_string())
            .w_full()
            .h(height)
            .flex()
            .items_center()
            // 页面留白（32px）+ 行内留白（12px），与表头完全一致。
            .pl(px(PAGE_PAD_X + ROW_PADDING_X))
            .pr(px(PAGE_PAD_X + ROW_PADDING_RIGHT))
            // 统一列距：与表头的 `gap` 完全一致，列与列之间的空白才均匀。
            .gap(px(COL_GAP))
            // 设计稿：整行 9px 圆角，悬浮/当前播放时铺满底色，视觉上是一片圆角色块。
            .rounded(px(ROW_RADIUS))
            .bg(base_background)
            .on_hover(move |hovered, _, app| {
                let hovered = *hovered;
                hover_entity.update(app, |view, cx| {
                    if view.hovered != hovered {
                        view.hovered = hovered;
                        cx.notify();
                    }
                });
            })
            .child(
                // 序号列：正在播放时显示波形图标（设计稿 `i-wave`），否则显示两位序号。
                div()
                    .w(px(COL_INDEX_W))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(if is_current {
                        Icon::default()
                            .data(icons::WAVE)
                            .with_size(px(16.0))
                            .text_color(tokens.accent)
                            .into_any_element()
                    } else {
                        div()
                            .truncate()
                            .text_size(text_size)
                            .text_color(index_color)
                            .font_weight(FontWeight::NORMAL)
                            // 设计稿：序号等宽字体、居中。
                            .when_some(tokens.font_mono, |this, mono| this.font_family(mono))
                            .text_center()
                            .child(format!("{}", self.index + 1))
                            .into_any_element()
                    }),
            )
            .child(
                div()
                    // 标题列吃掉剩余宽度，与表头的 flex_1 对应。
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .items_center()
                    .gap(px(ROW_COVER_GAP))
                    .child(cover)
                    // 设计稿的两行结构：主行歌名、副行艺人。
                    // 艺人不再是独立列，主次关系靠字号与颜色区分。
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .justify_center()
                            .gap(px(1.0))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(text_size)
                                    .text_color(title_color)
                                    .font_weight(if is_current {
                                        FontWeight::BOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .child(self.track.title.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    // 副行 12px（设计稿 --fs-cap），灰色。
                                    .text_size(tokens.font_caption())
                                    .text_color(tokens.palette.text_2)
                                    .child(self.track.artist.clone()),
                            ),
                    ),
            )
            // 专辑列：固定 190px，与表头一致。
            .child(
                div()
                    .w(px(COL_ALBUM_W))
                    .truncate()
                    .text_size(muted_size)
                    .text_color(secondary_color)
                    .child(self.track.album.clone()),
            )
            // 流派列：原型 86px；数据层未带流派字段时显示占位符。
            .child(
                div()
                    .w(px(COL_GENRE_W))
                    .truncate()
                    .text_size(muted_size)
                    .text_color(secondary_color)
                    .child("—"),
            )
            .child(
                div()
                    .w(px(COL_DURATION_W))
                    // 时长右对齐、等宽字体：各行数字列能对齐。
                    .truncate()
                    .text_size(muted_size)
                    .text_color(secondary_color)
                    .when_some(tokens.font_mono, |this, mono| this.font_family(mono))
                    .text_right()
                    .child(duration),
            )
            // 音质列：徽章右对齐（原型 `.tr-end .badge`）。
            .child(
                div()
                    .w(px(COL_QUALITY_W))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_end()
                    .child(quality_badge(tokens, self.track.quality)),
            )
            // 收藏列与行尾更多操作列。
            .child(favorite_button)
            .child(more_button)
            .on_click(move |_, _, app| on_play(track_id, app))
            .on_mouse_down(MouseButton::Right, move |event, window, app| {
                if let Some(handler) = &on_context {
                    handler(track_id, event.position, window.viewport_size(), app);
                }
            });

        // 只改背景色，不碰任何布局属性。
        //
        // # 为什么这里不再用 `with_animation`
        //
        // 旧实现用 `row-hover-{id}-{hovered}` 作动画 key，靠 key 变化触发
        // 0→1 的插值。问题在于：虚拟列表滚动时行 Entity 会被复用，相邻两行
        // 可能在同一帧内先后翻转 `hovered`，两行的 key 同时进入「新值」状态，
        // 于是**两行同时播放高亮动画**——表现为「一起闪」。
        //
        // 现在的做法：悬停态直接切色。行高只有 58px（Compact 46px），
        // 切换本身就是瞬时的指针事件，用户感知不到缺少过渡；换来的是任何
        // 滚动/复用场景下都不会出现相邻行串色。
        let background = if hovered {
            hover_background
        } else {
            base_background
        };
        // 行分隔线：原型 `.trow { border-bottom: 1px solid var(--line-soft) }`。
        // 悬浮 / 当前行底色铺满时隐藏，避免圆角色块底部多出一条线。
        let separator = if hovered || is_current {
            tokens.palette.line_soft.opacity(0.0)
        } else {
            tokens.palette.line_soft
        };
        row.bg(background)
            .border_b(px(1.0))
            .border_color(separator)
            .into_any_element()
    }
}
