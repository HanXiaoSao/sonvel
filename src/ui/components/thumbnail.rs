//! 曲目列表缩略图缓存。
//!
//! 图片在后台线程提取并解码，结果按 `TrackId` 缓存在 LRU 中（最多 500 张）。
//! 每一行是一个独立 Entity，只订阅自己的缩略图 Entity：加载完成只通知该行，
//! 不触发整个虚拟列表重绘。`render()` 中没有文件 IO。

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext, BackgroundExecutor, Context, Entity, FontWeight, InteractiveElement,
    IntoElement, MouseButton, ObjectFit, ParentElement, Render, RenderImage,
    StatefulInteractiveElement, Styled, StyledImage, Subscription, SvgRenderer, Window, div, img,
    px,
};

use crate::application::LibraryService;
use crate::base::id::TrackId;
use crate::domain::track::TrackSummary;
use crate::infrastructure::image_loader;
use crate::ui::components::now_playing::decode_cover;
use crate::ui::components::track_list::{
    COL_ACTIONS_W, COL_ALBUM_W, COL_DURATION_W, COL_GAP, COL_INDEX_W, PAGE_PAD_X, ROW_COVER_GAP,
    ROW_PADDING_RIGHT, ROW_PADDING_X, ROW_RADIUS, row_cover_size,
};
use crate::ui::context::ThemeTokens;
use crate::ui::icons;

/// 行内播放回调类型别名，避免 `Arc<dyn Fn(...)>` 在字段与参数中重复展开。
type PlayCallback = Arc<dyn Fn(TrackId, &mut App) + 'static>;
/// 右键菜单回调：曲目 id + 鼠标位置（窗口坐标）+ 窗口可用尺寸。
///
/// 尺寸一并传出，是因为菜单要在这里就夹到可见范围；行视图拿不到
/// 布局阶段之外的窗口信息，回调是唯一能同时看到两者的地方。
pub(crate) type ContextCallback = Arc<
    dyn Fn(TrackId, gpui_kit::Point<gpui_kit::Pixels>, gpui_kit::Size<gpui_kit::Pixels>, &mut App)
        + 'static,
>;

/// 收藏切换回调：曲目 id。
pub(crate) type FavoriteCallback = Arc<dyn Fn(TrackId, &mut App) + 'static>;

/// 一行的交互回调。打包传参，避免 `row_for` 参数继续膨胀。
#[derive(Clone)]
pub(crate) struct RowCallbacks {
    pub on_play: PlayCallback,
    pub on_context: Option<ContextCallback>,
    pub on_favorite: FavoriteCallback,
}

const MAX_THUMBNAILS: usize = 500;
/// 同时进行的缩略图解码任务上限。超出的行保持占位，下一次渲染再重试。
const MAX_CONCURRENT_LOADS: usize = 8;
/// 缩略图解码上限：64x64 RGBA 约 16KB，500 张也仅约 8MB。
const MAX_THUMB_PIXELS: u32 = 64;

struct Entry {
    row: Entity<TrackRowView>,
    thumbnail: Entity<Thumbnail>,
}

pub(crate) struct Thumbnail {
    image: Option<Arc<RenderImage>>,
    loading: bool,
    /// 每次派发加载递增；任务返回时用它判断结果是否已经过期。
    generation: u64,
    /// LRU 淘汰或行被复用时置位，任务返回后丢弃结果。
    cancelled: bool,
}

impl Thumbnail {
    fn new() -> Self {
        Self {
            image: None,
            loading: false,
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
            .or_insert_with(|| cx.new(|_| Thumbnail::new()))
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
        let generation = thumbnail.update(cx, |thumbnail, cx| {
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
            Some(thumbnail.generation)
        });
        let Some(generation) = generation else {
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
                        Ok(Some(art)) => decode_cover(art, renderer, MAX_THUMB_PIXELS),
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
    on_context: Option<ContextCallback>,
    on_favorite: FavoriteCallback,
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
                favorite: false,
                quality: crate::domain::audio_format::QualityTier::Standard,
            },
            index: 0,
            is_current: false,
            tokens,
            on_play: Arc::new(|_, _| {}),
            on_context: None,
            on_favorite: Arc::new(|_, _| {}),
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
            || self.index != index
            || self.is_current != is_current;
        self.track = track;
        self.tokens = tokens;
        self.index = index;
        self.is_current = is_current;
        self.on_play = callbacks.on_play;
        self.on_context = callbacks.on_context;
        self.on_favorite = callbacks.on_favorite;
        if changed {
            cx.notify();
        }
    }
}

impl Render for TrackRowView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.tokens;
        let height = px(tokens.row_height);
        // 设计稿：行主文本 14px（--fs-body），艺人/专辑 13px（--fs-sm）。
        let text_size = tokens.font_body();
        let muted_size = tokens.font_small();
        let duration_seconds = self.track.duration.as_secs();
        let duration = format!("{}:{:02}", duration_seconds / 60, duration_seconds % 60);
        let track_id = self.track.id;
        let on_play = Arc::clone(&self.on_play);
        let on_context = self.on_context.clone();
        let on_favorite = Arc::clone(&self.on_favorite);
        let is_favorite = self.track.favorite;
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

        // 行内心形按钮：收藏过的歌常亮，没收藏的只在悬停时浮现。
        // 不做 layout 占位变化（宽度恒定），否则悬停时整行会抖一下。
        let show_favorite = hovered || is_favorite;
        let favorite_color = if is_favorite {
            tokens.accent
        } else {
            tokens.muted_foreground
        };
        let favorite_button = div()
            .id(gpui_kit::SharedString::from(format!(
                "row-favorite-{}",
                track_id.raw()
            )))
            .flex_none()
            .w(px(20.0))
            .h(px(20.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.0))
            .text_color(favorite_color)
            .opacity(if show_favorite { 1.0 } else { 0.0 })
            .when(show_favorite, |this| {
                this.cursor_pointer()
                    .hover(move |style| style.bg(tokens.foreground.opacity(0.12)))
                    .on_click(move |_, _, app| {
                        // 拦在这里：否则同一行的播放回调会跟着触发，点收藏变成切歌。
                        app.stop_propagation();
                        on_favorite(track_id, app);
                    })
            })
            .child(Icon::default().data(icons::HEART).with_size(px(16.0)));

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
            // 设计稿：整行 6px 圆角，悬浮/当前播放时铺满底色，视觉上是一片圆角色块。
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
                            .child(format!("{:02}", self.index + 1))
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
            // 音质徽章：独立一格，放在专辑列之前。
            //
            // 之前放在标题列内部，会把「歌名 / 艺人」挤到左边、徽章悬在半空，
            // 而且标题列一拉宽徽章就离专辑越来越远。拆成独立列后，
            // 各列间距由统一的 `gap` 决定，视觉上均匀。
            .child(
                div()
                    // 专辑列：固定 190px，与表头一致。
                    .w(px(COL_ALBUM_W))
                    .truncate()
                    .text_size(muted_size)
                    .text_color(secondary_color)
                    .child(self.track.album.clone()),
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
            // 行尾操作列：收藏心形。设计稿 `.tr-actions` 默认透明、悬停行才显示。
            .child(
                div()
                    .w(px(COL_ACTIONS_W))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_end()
                    .opacity(if hovered { 1.0 } else { 0.0 })
                    .child(favorite_button),
            )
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
        // 现在的做法：悬停态直接切色。行高只有 64px，切换本身就是瞬时的
        // 指针事件，用户感知不到缺少过渡；换来的是任何滚动/复用场景下
        // 都不会出现相邻行串色。
        let background = if hovered {
            hover_background
        } else {
            base_background
        };
        row.bg(background).into_any_element()
    }
}
