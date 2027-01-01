//! 曲目领域模型。
//!
//! 分两类类型，职责不混：
//! - [`TrackMetadata`]：扫描器从文件与标签里读出的原始信息，**尚未入库**，没有 ID；
//! - [`Track`]：已经持久化的曲目，带 ID、入库时间与播放统计。
//!
//! 仓储只接受 `TrackMetadata` 做写操作，避免调用方伪造 ID。

use std::path::PathBuf;
use std::time::Duration;

use crate::base::id::TrackId;
use crate::base::time::Timestamp;
use crate::domain::audio_format::{AudioFormat, QualityTier};

pub const UNKNOWN_ARTIST: &str = "未知艺人";
pub const UNKNOWN_ALBUM: &str = "未知专辑";

/// 文件与标签解析结果，未持久化。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackMetadata {
    pub path: PathBuf,
    /// 标签标题；缺失时由扫描器用文件名兜底，因此这里不允许为空。
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// 入库时生成的搜索串：全拼 + 首字母 + 连写全拼，如 "tao zhe tz taozhe"。
    pub title_pinyin: String,
    pub artist_pinyin: String,
    pub album_pinyin: String,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    pub year: Option<u16>,
    pub track_no: Option<u16>,
    pub disc_no: Option<u16>,
    pub duration_ms: u32,
    pub bitrate_kbps: Option<u32>,
    pub sample_rate_hz: Option<u32>,
    /// 位深（bit）。有损格式没有位深概念，这类文件为 `None`。
    /// 用于播放条的音质分级（Hi-Res 判定需要它），不参与列表展示。
    pub bit_depth: Option<u32>,
    pub channels: Option<u8>,
    pub file_size: u64,
    /// 文件 mtime，增量扫描据此判断是否需要重读标签。
    pub modified_at: Timestamp,
    pub format: AudioFormat,
}

/// 已持久化的曲目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub id: TrackId,
    pub metadata: TrackMetadata,
    pub added_at: Timestamp,
    pub last_played_at: Option<Timestamp>,
    pub play_count: u32,
    pub favorite: bool,
    pub rating: u8,
}

/// 列表读模型：只包含渲染一行所需字段，避免把整个实体搬进 UI。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackSummary {
    pub id: TrackId,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: Duration,
    /// 是否已收藏；列表行据此渲染心形按钮。
    pub favorite: bool,
    /// 音质等级。由 SQL 一次算好随行返回，避免逐行回查造成 N+1。
    pub quality: QualityTier,
}

/// 过滤条件。由 UI 构造，仓储翻译成 SQL，**不允许**调用方拼接 SQL 片段。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum TrackFilter {
    #[default]
    All,
    /// 标题 / 艺人 / 专辑 的大小写不敏感模糊匹配。
    Keyword(String),
    Artist(String),
    Album(String),
    /// 流派精确匹配（流派详情页）。
    Genre(String),
    /// 指定目录（含子目录）下的曲目（文件夹详情页）。
    Folder(String),
    FavoriteOnly,
    /// 只包含播过的曲目（「最近播放」用，配合 `TrackSort::LastPlayedDesc`）。
    PlayedOnly,
}

impl TrackFilter {
    pub fn is_all(&self) -> bool {
        matches!(self, Self::All)
    }
}

/// 排序键。仓储负责映射为 ORDER BY，枚举是封闭集合，不存在注入面。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrackSort {
    #[default]
    TitleAsc,
    ArtistAsc,
    AlbumAsc,
    AddedDesc,
    DurationAsc,
    DurationDesc,
    /// 最近播放：没播过的排最后。
    LastPlayedDesc,
}

/// 歌手聚合项（浏览页用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistEntry {
    pub name: String,
    pub track_count: u32,
    /// 该歌手头像的来源曲目（组内 `MIN(id)`）。
    ///
    /// 歌手没有独立头像，用其曲目的内嵌封面充当，与专辑卡片保持一致的取图方式。
    pub cover_track_id: Option<TrackId>,
}

/// 流派聚合项（流派页用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenreEntry {
    pub name: String,
    pub track_count: u32,
    /// 该流派下出现过的不同歌手数（空歌手不计）。
    pub artist_count: u32,
}

/// 文件夹聚合项（文件夹页用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderEntry {
    /// 规范化后的目录路径。
    pub path: String,
    /// 目录显示名（最后一段）。
    pub name: String,
    pub track_count: u32,
    pub total_bytes: u64,
}

/// 专辑聚合项（浏览页用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumEntry {
    pub name: String,
    pub artist: String,
    pub track_count: u32,
    /// 该专辑的封面来源曲目（组内 `MIN(id)`）。
    ///
    /// 专辑本身没有封面，封面存在每首曲目的内嵌图里。取组内 ID 最小的那首
    /// 作为代表，让专辑卡片能加载真实封面而不是占位音符。
    /// 组内无曲目时为 `None`（理论上不会出现）。
    pub cover_track_id: Option<TrackId>,
    /// 组内最新一首的入库时间（毫秒），供「最近添加」筛选排序用。
    pub added_at_ms: i64,
    /// 组内是否全部为无损格式。用于「有损 / 无损」筛选。
    pub lossless: bool,
    /// 组内是否有曲目被播放过。用于「未播放」筛选。
    pub played: bool,
    /// 专辑年份（组内取任一非空年份；多数专辑内各曲目年份一致）。
    /// 卡片副行显示为「艺人 · 年份」。
    pub year: Option<u16>,
    /// 组内出现过的音频格式（去重、按字母序），如 `["FLAC","MP3"]`。
    /// 用于页头副标题的「本地 FLAC / WAV / MP3」。
    pub formats: Vec<String>,
}

/// 曲库总览，供「统计」页展示。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LibraryStats {
    pub tracks: u64,
    pub favorites: u64,
    /// 至少播放过一次的曲目数。
    pub played: u64,
    pub total_duration: Duration,
    pub total_plays: u64,
}

/// 查询对象：过滤 + 排序 + 分页，一次描述完整意图。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackQuery {
    pub filter: TrackFilter,
    pub sort: TrackSort,
    pub limit: u32,
    pub offset: u32,
}

impl Default for TrackQuery {
    fn default() -> Self {
        Self {
            filter: TrackFilter::All,
            sort: TrackSort::TitleAsc,
            limit: 500,
            offset: 0,
        }
    }
}

impl TrackQuery {
    pub const MAX_LIMIT: u32 = 10_000;

    pub fn new(filter: TrackFilter, sort: TrackSort) -> Self {
        Self {
            filter,
            sort,
            ..Self::default()
        }
    }

    pub fn page(mut self, limit: u32, offset: u32) -> Self {
        self.limit = limit.min(Self::MAX_LIMIT);
        self.offset = offset;
        self
    }
}
