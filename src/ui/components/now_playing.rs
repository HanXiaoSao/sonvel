//! 右侧「正在播放」面板。
//!
//! 文字与封面来自独立的 [`NowPlayingState`] Entity；本文件只负责排版与
//! 把「提取 → 解码」串成后台任务。`render()` 里没有任何 IO 与时间判断。

use std::io::Cursor;
use std::sync::Arc;

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, BackgroundExecutor, Context, Entity, FontWeight, Image as GpuiImage,
    ImageFormat, IntoElement, ObjectFit, ParentElement, Render, RenderImage, Styled, StyledImage,
    SvgRenderer, Window, div, img, linear_color_stop, linear_gradient, px,
};

use crate::application::{LibraryError, LibraryService};
use crate::base::id::TrackId;
use crate::infrastructure::image_loader::{self, CoverArt};
use crate::ui::context::ThemeTokens;
use crate::ui::state::NowPlayingState;

const COVER_SIZE: f32 = 240.0;
/// 大图解码上限；原图可能上千像素，解码成 RGBA 会吃掉数十 MB。
const MAX_COVER_SIZE: u32 = 512;

pub struct NowPlayingView {
    state: Entity<NowPlayingState>,
    tokens: ThemeTokens,
}

impl NowPlayingView {
    pub(crate) fn new(state: Entity<NowPlayingState>, tokens: ThemeTokens) -> Self {
        Self { state, tokens }
    }

    pub(crate) fn update_tokens(&mut self, tokens: ThemeTokens, cx: &mut Context<Self>) {
        let changed = self.tokens.font_scale != tokens.font_scale
            || self.tokens.background != tokens.background
            || self.tokens.surface != tokens.surface
            || self.tokens.border != tokens.border
            || self.tokens.foreground != tokens.foreground
            || self.tokens.muted_foreground != tokens.muted_foreground;
        if changed {
            self.tokens = tokens;
            cx.notify();
        }
    }
}

impl Render for NowPlayingView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        now_playing(&self.tokens, self.state.read(cx))
    }
}

/// 曲目文字的排版参数。右侧面板与沉浸式全屏共用同一套文字组件。
#[derive(Debug, Clone, Copy)]
pub(crate) struct TrackTextLayout {
    pub max_width: f32,
    pub title_size: f32,
    pub artist_size: f32,
    pub album_size: f32,
    pub centered: bool,
}

/// 面板主体：大封面 + 曲目信息。纯函数，只读 props。
pub fn now_playing(tokens: &ThemeTokens, state: &NowPlayingState) -> impl IntoElement {
    div()
        .flex_1()
        .h_full()
        .min_h(px(0.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_5()
        .px_5()
        .py_6()
        .bg(linear_gradient(
            160.0,
            linear_color_stop(tokens.background, 0.0),
            linear_color_stop(tokens.surface, 1.0),
        ))
        .child(cover_art(tokens, state, COVER_SIZE))
        .child(track_info(
            tokens,
            state,
            TrackTextLayout {
                max_width: COVER_SIZE,
                title_size: 20.0,
                artist_size: 13.0,
                album_size: 11.0,
                centered: true,
            },
        ))
}

/// 曲目标题 / 艺人 / 专辑，右侧面板与全屏页共用。
pub(crate) fn track_info(
    tokens: &ThemeTokens,
    state: &NowPlayingState,
    layout: TrackTextLayout,
) -> impl IntoElement {
    let title_size = px(layout.title_size * tokens.font_scale);
    let artist_size = px(layout.artist_size * tokens.font_scale);
    let album_size = px(layout.album_size * tokens.font_scale);

    let title = if state.is_empty() {
        "尚未播放".to_owned()
    } else {
        state.title().to_owned()
    };
    let artist = if state.is_empty() {
        "从曲库中选择一首歌".to_owned()
    } else {
        state.artist().to_owned()
    };
    let album = if state.is_empty() {
        String::new()
    } else {
        state.album().to_owned()
    };

    let mut info = div()
        .w(px(layout.max_width))
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .w_full()
                .truncate()
                .text_size(title_size)
                .font_weight(FontWeight::BOLD)
                .text_color(tokens.foreground)
                .when(layout.centered, |this| this.text_center())
                .child(title),
        )
        .child(
            div()
                .w_full()
                .truncate()
                .text_size(artist_size)
                .text_color(tokens.muted_foreground)
                .when(layout.centered, |this| this.text_center())
                .child(artist),
        );
    if !album.is_empty() {
        info = info.child(
            div()
                .w_full()
                .truncate()
                .text_size(album_size)
                .text_color(tokens.muted_foreground.opacity(0.72))
                .when(layout.centered, |this| this.text_center())
                .child(album),
        );
    }

    if layout.centered {
        info.items_center()
    } else {
        info.items_start()
    }
}

/// 有封面渲染真实图片，无封面渲染暗色渐变占位。
pub(crate) fn cover_art(tokens: &ThemeTokens, state: &NowPlayingState, size: f32) -> AnyElement {
    let radius = (size * 0.05).clamp(8.0, 20.0);
    let frame = div()
        .w(px(size))
        .h(px(size))
        .flex_none()
        .rounded(px(radius))
        .overflow_hidden()
        .bg(tokens.surface);

    match state.cover() {
        Some(cover) => frame
            .child(
                img(cover)
                    .w_full()
                    .h_full()
                    .rounded(px(radius))
                    .object_fit(ObjectFit::Cover),
            )
            .into_any_element(),
        None => frame
            .bg(linear_gradient(
                145.0,
                linear_color_stop(tokens.surface, 0.0),
                linear_color_stop(tokens.background, 1.0),
            ))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .text_size(px(size * 0.26))
                    .text_color(tokens.muted_foreground.opacity(0.5))
                    .child("♪"),
            )
            .into_any_element(),
    }
}

/// 切歌后在后台读取详情与封面，成功后只更新 `NowPlayingState`。
pub(crate) fn request_cover_load(
    state: Entity<NowPlayingState>,
    library: Arc<LibraryService>,
    id: TrackId,
    generation: u64,
    renderer: SvgRenderer,
    background: BackgroundExecutor,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        let result = background
            .spawn(async move {
                let details = library.get_track_details(id)?;
                let cover = match image_loader::load_cover_art(&details.path) {
                    Ok(Some(art)) => decode_cover(art, renderer, MAX_COVER_SIZE),
                    Ok(None) => None,
                    Err(error) => {
                        tracing::debug!(
                            track_id = id.raw(),
                            error = %error,
                            "no embedded cover art"
                        );
                        None
                    }
                };
                Ok::<_, LibraryError>((details, cover))
            })
            .await;

        match result {
            Ok((details, cover)) => {
                state.update(cx, |state, cx| {
                    state.apply_details(generation, details.artist, details.album, cover, cx);
                });
            }
            Err(error) => {
                tracing::warn!(
                    track_id = id.raw(),
                    error = %error,
                    "failed to load now playing details"
                );
            }
        }
    })
    .detach();
}

/// 解码封面，并在解码前把像素尺寸限制在 `max_size` 内。
///
/// 1000x1000 的 RGBA 图约 4MB；不缩放直接解码会迅速吃满内存。
pub(crate) fn decode_cover(
    art: CoverArt,
    renderer: SvgRenderer,
    max_size: u32,
) -> Option<Arc<RenderImage>> {
    let Some(format) = cover_format(&art) else {
        tracing::warn!("unsupported embedded cover format");
        return None;
    };
    let (bytes, decode_format) = resize_cover_bytes(&art, format, max_size)?;

    match GpuiImage::from_bytes(decode_format, bytes).to_image_data(renderer) {
        Ok(image) => Some(image),
        Err(error) => {
            tracing::warn!(error = %error, "failed to decode embedded cover");
            None
        }
    }
}

fn resize_cover_bytes(
    art: &CoverArt,
    format: ImageFormat,
    max_size: u32,
) -> Option<(Vec<u8>, ImageFormat)> {
    use image::{GenericImageView, ImageFormat as RasterFormat};

    let raster_format = match format {
        ImageFormat::Png => RasterFormat::Png,
        ImageFormat::Jpeg => RasterFormat::Jpeg,
        ImageFormat::Gif => RasterFormat::Gif,
        ImageFormat::Bmp => RasterFormat::Bmp,
        ImageFormat::Tiff => RasterFormat::Tiff,
        ImageFormat::Webp => RasterFormat::WebP,
        _ => return None,
    };

    let source = image::load_from_memory_with_format(&art.bytes, raster_format).ok()?;
    let (width, height) = source.dimensions();
    if width <= max_size && height <= max_size {
        return Some((art.bytes.clone(), format));
    }

    // thumbnail() 等比缩放并保留宽高比，最长边不超过 max_size。
    let scaled = source.thumbnail(max_size, max_size);
    let mut bytes = Vec::new();
    scaled
        .write_to(&mut Cursor::new(&mut bytes), RasterFormat::Png)
        .ok()?;
    Some((bytes, ImageFormat::Png))
}

fn cover_format(art: &CoverArt) -> Option<ImageFormat> {
    use lofty::picture::MimeType;

    let declared = art.mime_type.as_ref().and_then(|mime| match mime {
        MimeType::Png => Some(ImageFormat::Png),
        MimeType::Jpeg => Some(ImageFormat::Jpeg),
        MimeType::Gif => Some(ImageFormat::Gif),
        MimeType::Bmp => Some(ImageFormat::Bmp),
        MimeType::Tiff => Some(ImageFormat::Tiff),
        _ => None,
    });

    declared.or_else(|| sniff_format(&art.bytes))
}

fn sniff_format(bytes: &[u8]) -> Option<ImageFormat> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some(ImageFormat::Png)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(ImageFormat::Jpeg)
    } else if bytes.starts_with(b"GIF8") {
        Some(ImageFormat::Gif)
    } else if bytes.starts_with(b"BM") {
        Some(ImageFormat::Bmp)
    } else if bytes.len() > 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        Some(ImageFormat::Webp)
    } else {
        None
    }
}
