//! 单文件元数据解析。
//!
//! 只负责"路径 + 格式 → TrackMetadata"，不做遍历、不做入库、不做去重。
//! 解析失败一律返回错误，由扫描器计入 `failed`，绝不 panic。

use std::fs;
use std::path::Path;
use std::time::UNIX_EPOCH;

use lofty::file::{AudioFile, TaggedFileExt};
use lofty::tag::{Accessor, ItemKey};

use crate::base::time::Timestamp;
use crate::domain::audio_format::AudioFormat;
use crate::domain::track::TrackMetadata;

#[derive(Debug, thiserror::Error)]
pub enum TrackReadError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("cannot parse tags: {0}")]
    Tag(String),
    #[error("no title and no usable file name")]
    MissingTitle,
}

/// 读取单个音频文件的完整元数据。
pub fn read_track(path: &Path, format: AudioFormat) -> Result<TrackMetadata, TrackReadError> {
    let file_meta = fs::metadata(path)?;
    let modified_at = file_meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|elapsed| {
            Timestamp::from_millis(i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
        })
        .unwrap_or_default();

    let tagged =
        lofty::read_from_path(path).map_err(|error| TrackReadError::Tag(error.to_string()))?;
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag());

    let title = tag
        .and_then(Accessor::title)
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .or_else(|| file_stem_title(path))
        .ok_or(TrackReadError::MissingTitle)?;

    let artist = text(tag.and_then(Accessor::artist));
    let album = text(tag.and_then(Accessor::album));
    let title_pinyin = pinyin_search_text(&title);
    let artist_pinyin = artist
        .as_deref()
        .map(pinyin_search_text)
        .unwrap_or_default();
    let album_pinyin = album.as_deref().map(pinyin_search_text).unwrap_or_default();

    let properties = tagged.properties();
    let duration_ms = u32::try_from(properties.duration().as_millis()).unwrap_or(u32::MAX);

    Ok(TrackMetadata {
        path: path.to_path_buf(),
        title,
        artist,
        album,
        title_pinyin,
        artist_pinyin,
        album_pinyin,
        album_artist: text(
            tag.and_then(|tag| tag.get_string(ItemKey::AlbumArtist).map(Into::into)),
        ),
        genre: text(tag.and_then(Accessor::genre)),
        year: tag.and_then(Accessor::date).map(|date| date.year),
        track_no: tag
            .and_then(Accessor::track)
            .and_then(|value| u16::try_from(value).ok()),
        disc_no: tag
            .and_then(Accessor::disk)
            .and_then(|value| u16::try_from(value).ok()),
        duration_ms,
        bitrate_kbps: properties.audio_bitrate(),
        sample_rate_hz: properties.sample_rate(),
        // 有损格式返回 None；u8 → u32 只为与其它数值字段口径一致。
        bit_depth: properties.bit_depth().map(u32::from),
        channels: properties.channels(),
        file_size: file_meta.len(),
        modified_at,
        format,
    })
}

/// 生成入库用的拼音搜索串：逐字全拼 + 连写全拼 + 首字母。
///
/// 只在扫描/入库阶段调用；查询期不转拼音，避免拖慢搜索。
pub fn pinyin_search_text(value: &str) -> String {
    use pinyin::ToPinyin;

    let mut syllables = Vec::new();
    for character in value.chars() {
        if let Some(pinyin) = character.to_pinyin() {
            syllables.push(pinyin.plain().to_owned());
        } else if character.is_ascii_alphanumeric() {
            syllables.push(character.to_ascii_lowercase().to_string());
        }
    }
    if syllables.is_empty() {
        return String::new();
    }

    let mut parts = syllables.clone();
    parts.push(syllables.concat());
    parts.push(
        syllables
            .iter()
            .map(|syllable| syllable.chars().next().unwrap_or_default())
            .collect(),
    );
    parts.join(" ")
}

fn text(value: Option<std::borrow::Cow<'_, str>>) -> Option<String> {
    value
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

/// 文件名兜底标题：去掉扩展名。
fn file_stem_title(path: &Path) -> Option<String> {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().trim().to_owned())
        .filter(|stem| !stem.is_empty())
}
