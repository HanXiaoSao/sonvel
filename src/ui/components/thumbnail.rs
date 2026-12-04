//! 曲目列表缩略图缓存。
//!
//! 图片在后台线程提取并解码，结果按 `TrackId` 缓存在 LRU 中（最多 500 张）。
//! 每一行是一个独立 Entity，只订阅自己的缩略图 Entity：加载完成只通知该行，
//! 不触发整个虚拟列表重绘。`render()` 中没有文件 IO。

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use gpui_kit::{
    App, AppContext, BackgroundExecutor, Context, Entity, FontWeight, InteractiveElement,
    IntoElement, ObjectFit, ParentElement, Render, RenderImage, StatefulInteractiveElement, Styled,
    StyledImage, Subscription, SvgRenderer, Window, div, img, px,
};

use crate::application::LibraryService;
use crate::base::id::TrackId;
use crate::domain::track::TrackSummary;
use crate::infrastructure::image_loader;
use crate::ui::components::now_playing::decode_cover;
use crate::ui::context::ThemeTokens;

/// 行内播放回调类型别名，避免 `Arc<dyn Fn(...)>` 在字段与参数中重复展开。
type PlayCallback = Arc<dyn Fn(TrackId, &mut App) + 'static>;

const MAX_THUMBNAILS: usize = 500;
/// 同时进行的缩略图解码任务上限。超出的行保持占位，下一次渲染再重试。
const MAX_CONCURRENT_LOADS: usize = 8;
const THUMB_SIZE: f32 = 32.0;
/// 缩略图解码上限：64x64 RGBA 约 16KB，500 张也仅约 8MB。
const MAX_THUMB_PIXELS: u32 = 64;

struct Entry {
    row: Entity<TrackRowView>,
    thumbnail: Entity<Thumbnail>,
}

struct Thumbnail {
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

pub(crate) struct ThumbnailStore {
    library: Arc<LibraryService>,
    executor: BackgroundExecutor,
    renderer: SvgRenderer,
    entries: HashMap<TrackId, Entry>,
    order: VecDeque<TrackId>,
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
        on_play: PlayCallback,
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
                row.update_props(track, tokens, index, is_current, on_play, cx);
            });
            (entry.row.clone(), entry.thumbnail.clone())
        };

        // 未加载完成的行每次可见时都尝试派发；超过并发上限时保留占位，
        // 下一次渲染再重试，而不是一次性创建几百个解码任务。
        self.schedule_load(track_id, thumbnail, cx);
        self.touch(track_id, cx);
        row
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
            },
            index: 0,
            is_current: false,
            tokens,
            on_play: Arc::new(|_, _| {}),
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
        on_play: PlayCallback,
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
        self.on_play = on_play;
        if changed {
            cx.notify();
        }
    }
}

impl Render for TrackRowView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.tokens;
        let height = px(tokens.row_height);
        let text_size = px(12.0 * tokens.font_scale);
        let muted_size = px(11.0 * tokens.font_scale);
        let duration_seconds = self.track.duration.as_secs();
        let duration = format!("{}:{:02}", duration_seconds / 60, duration_seconds % 60);
        let track_id = self.track.id;
        let on_play = Arc::clone(&self.on_play);

        let is_current = self.is_current;
        // 不使用 accent：默认主题里 accent 的明暗方向不稳定，浅色下可能是白、暗色下可能是灰。
        // 前景色在浅色主题是近黑、暗色主题是近白，是当前行唯一可靠的高对比色。
        let (base_background, hover_background) = if is_current {
            if tokens.is_dark {
                (
                    tokens.foreground.opacity(0.20),
                    tokens.foreground.opacity(0.28),
                )
            } else {
                (
                    tokens.foreground.opacity(0.16),
                    tokens.foreground.opacity(0.24),
                )
            }
        } else {
            (tokens.background, tokens.hover)
        };
        let title_color = tokens.foreground;
        let index_color = if is_current {
            tokens.foreground
        } else {
            tokens.muted_foreground
        };
        let secondary_color = if is_current {
            tokens.foreground
        } else {
            tokens.muted_foreground
        };

        let cover = {
            let thumbnail = self.thumbnail.read(cx);
            let frame = div()
                .w(px(THUMB_SIZE))
                .h(px(THUMB_SIZE))
                .flex_none()
                .rounded(px(6.0))
                .overflow_hidden()
                .bg(tokens.surface);
            match thumbnail.image.clone() {
                Some(image) => frame.child(
                    img(image)
                        .w_full()
                        .h_full()
                        .rounded(px(6.0))
                        .object_fit(ObjectFit::Cover),
                ),
                None => frame.flex().items_center().justify_center().child(
                    div()
                        .text_size(px(13.0))
                        .text_color(tokens.muted_foreground.opacity(0.35))
                        .child("♪"),
                ),
            }
        };

        div()
            .id(track_id.raw().to_string())
            .w_full()
            .h(height)
            .flex()
            .items_center()
            .px_4()
            .bg(base_background)
            .hover(move |style| style.bg(hover_background))
            .child(
                div()
                    .w(gpui_kit::relative(0.05))
                    .pr_2()
                    .truncate()
                    .text_size(text_size)
                    .text_color(index_color)
                    .font_weight(if is_current {
                        FontWeight::BOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_right()
                    .child(format!("{:02}", self.index + 1)),
            )
            .child(
                div()
                    .w(gpui_kit::relative(0.35))
                    .pr_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(cover)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .truncate()
                            .text_size(text_size)
                            .text_color(title_color)
                            .font_weight(if is_current {
                                FontWeight::BOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .child(self.track.title.clone()),
                    ),
            )
            .child(
                div()
                    .w(gpui_kit::relative(0.30))
                    .pr_3()
                    .truncate()
                    .text_size(muted_size)
                    .text_color(secondary_color)
                    .child(self.track.artist.clone()),
            )
            .child(
                div()
                    .w(gpui_kit::relative(0.20))
                    .pr_3()
                    .truncate()
                    .text_size(muted_size)
                    .text_color(secondary_color)
                    .child(self.track.album.clone()),
            )
            .child(
                div()
                    .w(gpui_kit::relative(0.10))
                    .truncate()
                    .text_size(text_size)
                    .text_color(secondary_color)
                    .text_right()
                    .child(duration),
            )
            .on_click(move |_, _, app| on_play(track_id, app))
    }
}
