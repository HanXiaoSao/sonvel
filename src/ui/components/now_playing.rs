//! 曲目封面与文字组件。
//!
//! 右侧面板下线后，这里只保留沉浸页复用的 `cover_art` / `track_info`，
//! 以及「提取 → 解码」的后台任务。所有渲染函数都是纯函数，只读 props。

use std::io::Cursor;
use std::sync::Arc;

use gpui_kit::{
    AnyElement, App, BackgroundExecutor, Entity, Image as GpuiImage, ImageFormat, IntoElement,
    ObjectFit, ParentElement, RenderImage, Styled, StyledImage, SvgRenderer, div, img,
    linear_color_stop, linear_gradient, px,
};

use crate::application::{LibraryError, LibraryService};
use crate::base::id::TrackId;
use crate::infrastructure::image_loader::{self, CoverArt};
use crate::ui::context::ThemeTokens;
use crate::ui::state::NowPlayingState;

/// 大图解码上限；原图可能上千像素，解码成 RGBA 会吃掉数十 MB。
const MAX_COVER_SIZE: u32 = 512;

/// 无封面占位音符相对封面边长的比例（跟随封面尺寸，不随字体缩放变化）。
const COVER_GLYPH_RATIO: f32 = 0.26;

/// 指定圆角半径的封面（播放底栏「圆形封面」设置用；`size / 2` 即正圆）。
pub(crate) fn cover_art_with_radius(
    tokens: &ThemeTokens,
    state: &NowPlayingState,
    size: f32,
    radius: f32,
) -> AnyElement {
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
                    // 占位音符随封面几何尺寸等比缩放（不是正文字号，不乘 font_scale）。
                    .text_size(px(size * COVER_GLYPH_RATIO))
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
