//! 领域端口（依赖倒置的边界）。
//!
//! 领域层只声明"需要什么能力"，基础设施层提供实现。
//! 这里的 trait 一律使用领域类型，禁止出现 `rusqlite`、`rodio`、`lofty` 等实现细节。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::base::id::{PlaylistId, TrackId};
use crate::base::time::Timestamp;
use crate::domain::audio_format::QualityTier;
use crate::domain::error::{RepositoryError, ScannerError};
use crate::domain::playlist::{AddTrackOutcome, Playlist};
use crate::domain::track::{
    AlbumEntry, ArtistEntry, FolderEntry, GenreEntry, LibraryStats, Track, TrackFilter,
    TrackMetadata, TrackQuery, TrackSummary,
};

/// 一次批量写入的结果，用于扫描完成后回报进度。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UpsertOutcome {
    /// 新增曲目数。
    pub inserted: usize,
    /// 命中已存在记录而被更新的曲目数。
    pub updated: usize,
}

impl UpsertOutcome {
    pub fn total(&self) -> usize {
        self.inserted + self.updated
    }
}

/// 曲目仓储。
///
/// 约定：
/// - 写操作只接受 [`TrackMetadata`]，ID 由存储层生成，调用方无法伪造；
/// - 读操作返回 [`TrackSummary`] 读模型，不把整实体搬进 UI；
/// - 过滤与排序通过 [`TrackQuery`] 表达，**不接受原始 SQL 片段**。
pub trait TrackRepository: Send + Sync {
    fn upsert_batch(&self, items: &[TrackMetadata]) -> Result<UpsertOutcome, RepositoryError>;

    fn query(&self, query: &TrackQuery) -> Result<Vec<TrackSummary>, RepositoryError>;

    fn query_tracks_page(
        &self,
        offset: usize,
        limit: usize,
        search_query: Option<&str>,
    ) -> Result<Vec<TrackSummary>, RepositoryError>;

    /// 读取指定根目录下所有已入库文件的增量扫描快照。
    ///
    /// 返回「规范化路径 → 判据 + 元数据」。扫描器用它判断哪些文件未变化、
    /// 可以直接复用而不必重新解析标签。
    ///
    /// 键必须与扫描器使用的路径规范化规则一致，否则永远命中不了。
    fn indexed_files_under(
        &self,
        root: &Path,
    ) -> Result<HashMap<String, IndexedFile>, RepositoryError>;

    fn remove_missing_under(
        &self,
        root: &Path,
        seen_paths: &HashSet<PathBuf>,
    ) -> Result<usize, RepositoryError>;

    fn count(&self, filter: &TrackFilter) -> Result<u64, RepositoryError>;

    /// 按 ID 取完整曲目，供播放与详情使用。
    fn find(&self, id: TrackId) -> Result<Option<Track>, RepositoryError>;

    /// 设置收藏标记。
    fn set_favorite(&self, id: TrackId, favorite: bool) -> Result<(), RepositoryError>;

    /// 批量累计播放次数并刷新最近播放时间。
    ///
    /// 一次调用在**单个事务**内完成，`plays` 里的次数是"增量"而不是终值：
    /// 同一首歌在一次批量里可以计多次（用户来回切歌），实现必须累加。
    fn record_plays(&self, plays: &[(TrackId, u32)], at: Timestamp) -> Result<(), RepositoryError>;

    /// 保存断点续播进度（毫秒）。
    ///
    /// 由播放事件泵节流写入，不阻塞 UI；实现只更新单列，不触碰播放次数。
    fn save_position(&self, id: TrackId, position_ms: u64) -> Result<(), RepositoryError>;

    /// 取最近一次有进度的待续播曲目。
    ///
    /// 按 `last_played_at` 倒序取 `last_position_ms > 0` 的第一首；进度为 0
    /// 表示上次已播完或从未记录，不作为续播候选。返回完整曲目以便拿到路径。
    fn resume_candidate(&self) -> Result<Option<(Track, u64)>, RepositoryError>;

    /// 取单曲的音质等级（播放条展示用）。
    ///
    /// 只读「格式 + 位深 + 采样率 + 码率」四列，不加载整行；
    /// 曲目不存在时返回 `None`（调用方不显示标签即可，不算错误）。
    fn quality_tier(&self, id: TrackId) -> Result<Option<QualityTier>, RepositoryError>;

    /// 曲库里出现过的歌手（含曲目数）。
    fn artists(&self) -> Result<Vec<ArtistEntry>, RepositoryError>;

    /// 曲库里出现过的专辑（含曲目数）。
    fn albums(&self) -> Result<Vec<AlbumEntry>, RepositoryError>;

    /// 曲库里出现过的流派（含曲目数与歌手数），按曲目数降序。
    fn genres(&self) -> Result<Vec<GenreEntry>, RepositoryError>;

    /// 曲库里曲目所在的父目录聚合（含曲目数与总大小），按曲目数降序。
    fn folders(&self) -> Result<Vec<FolderEntry>, RepositoryError>;

    /// 曲库总览。
    fn stats(&self) -> Result<LibraryStats, RepositoryError>;

    /// 全库字母索引：每个分组字母，以及该组第一首曲目在**全库排序结果**中的偏移。
    ///
    /// 索引条必须基于全库而不是当前已加载的窗口：分页一次只取 50 首，
    /// 若按已加载数据算分组，用户会在滚到后面之前只看到 A/B/C。
    ///
    /// 返回 `(分组字母, 该组第一条的 offset)`，按 offset 升序。分组字母由
    /// 实现方按与排序一致的规则计算（拼音首字母），保证单调递增。
    fn title_index(&self) -> Result<Vec<(String, u64)>, RepositoryError>;
}

/// 歌单仓储。
///
/// 数据形态对齐原型 `songPlaylists`：歌单按创建顺序返回，内部曲目按加入顺序；
/// 名称唯一性与业务校验由应用层负责，存储层保证外键与顺序。
pub trait PlaylistRepository: Send + Sync {
    /// 全部歌单（按创建时间、ID 升序），每个歌单带上有序的曲目 ID。
    fn playlists(&self) -> Result<Vec<Playlist>, RepositoryError>;

    /// 某个歌单的曲目读模型（按歌单内顺序，已跳过失效曲目）。
    fn playlist_tracks(&self, id: PlaylistId) -> Result<Vec<TrackSummary>, RepositoryError>;

    /// 新建歌单，`tone` 由应用层按主题色轮换选定。
    fn create_playlist(
        &self,
        name: &str,
        tone: &str,
        created_at: Timestamp,
    ) -> Result<Playlist, RepositoryError>;

    /// 重命名；歌单不存在时返回 `false`。
    fn rename_playlist(&self, id: PlaylistId, name: &str) -> Result<bool, RepositoryError>;

    /// 删除歌单及其成员关系（曲目本身保留）；歌单不存在时返回 `false`。
    fn delete_playlist(&self, id: PlaylistId) -> Result<bool, RepositoryError>;

    /// 把曲目追加到歌单末尾；重复加入幂等。
    fn add_track(
        &self,
        playlist_id: PlaylistId,
        track_id: TrackId,
    ) -> Result<AddTrackOutcome, RepositoryError>;

    /// 从歌单移除曲目；成员关系不存在时返回 `false`。
    fn remove_track(
        &self,
        playlist_id: PlaylistId,
        track_id: TrackId,
    ) -> Result<bool, RepositoryError>;
}

/// 一次扫描的统计。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScanReport {
    /// 命中的受支持音频文件数。
    pub discovered: u64,
    /// 成功读出元数据的曲目数。
    pub indexed: usize,
    /// 扩展名不受支持而跳过的文件数。
    pub skipped: usize,
    /// 读取失败（损坏、标签异常、权限）的曲目数。
    pub failed: usize,
}

/// 扫描进度，按固定间隔节流上报。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScanProgress {
    pub discovered: u64,
    pub processed: u64,
}

/// 扫描结果：待入库的元数据 + 统计。
#[derive(Debug, Default)]
pub struct ScanOutcome {
    pub tracks: Vec<TrackMetadata>,
    pub seen_paths: HashSet<PathBuf>,
    pub report: ScanReport,
    /// 本次扫描是否完整遍历了所有应当访问的目录。
    ///
    /// 出现不可读的根目录、目录条目错误或中途取消时为 `false`。
    /// 调用方**只有在 `complete == true` 时**才能据此清理失效记录；
    /// 否则移动硬盘/NAS 短暂不可读会把曲库记录误删。
    pub complete: bool,
    /// 本次扫描的增量统计：多少新增、多少因文件变化而更新。
    ///
    /// 由扫描器在收集阶段就能确定的「新增 / 变化」计数填好后交给应用层，
    /// 应用层不必再为区分它们而多跑一次查询。
    pub upsert: UpsertOutcome,
}

/// 库里已有文件的一条记录，供增量扫描判断「是否需要重新解析」。
///
/// 定义在领域层而不是基础设施层：扫描器（infrastructure）和应用层
/// （application）都要用它传递数据，放在任一侧都会让另一边反向依赖。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedFile {
    /// 库里的完整元数据。命中快照时直接复用，不再读文件。
    pub metadata: TrackMetadata,
    /// 入库时记录的文件修改时间。
    pub modified_at: Timestamp,
    /// 入库时记录的文件大小。
    pub file_size: u64,
}

/// 扫描取消开关。跨线程共享，UI 点"取消"时置位即可。
#[derive(Debug, Clone, Default)]
pub struct ScanControl {
    cancelled: Arc<AtomicBool>,
}

impl ScanControl {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

/// 曲库扫描器。
///
/// 实现方负责：遍历目录、过滤受支持格式、解析标签、单文件失败隔离。
/// 单个文件解析失败**不能**中断整次扫描，只能计入 `failed`。
pub trait TrackScanner: Send + Sync {
    fn scan(
        &self,
        roots: &[PathBuf],
        control: &ScanControl,
        on_progress: &mut dyn FnMut(ScanProgress),
    ) -> Result<ScanOutcome, ScannerError>;

    /// 增量扫描：跳过未变化的文件，直接复用 `indexed` 里的元数据。
    ///
    /// `indexed` 是「库内已有记录」的快照，键为实现方与存储层一致的规范化路径。
    /// `force_refresh` 为真时忽略快照、全部重解析（用于 mtime 精度不够的场景）。
    ///
    /// 默认实现退化为全量扫描：这样即便某个实现不支持增量，语义仍然正确，
    /// 只是慢一些——比让调用方分支处理「这个实现到底支不支持」更安全。
    fn scan_incremental(
        &self,
        roots: &[PathBuf],
        control: &ScanControl,
        on_progress: &mut dyn FnMut(ScanProgress),
        indexed: &HashMap<String, IndexedFile>,
        force_refresh: bool,
    ) -> Result<ScanOutcome, ScannerError> {
        let _ = (indexed, force_refresh);
        self.scan(roots, control, on_progress)
    }
}

/// 音频输出领域错误。基础设施实现必须把自身错误映射到这里。
#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("audio output unavailable: {0}")]
    Output(String),
    #[error("cannot decode audio source: {0}")]
    Decode(String),
}

/// 音频输出端口。
///
/// `rodio` 的 `OutputStream` 不保证 `Send`，因此实现只在 PlayerActor 专属线程内创建，
/// 不跨越线程边界；外部仍然只通过 `PlayerCommand` channel 与 Actor 通信。
pub trait AudioOutputPort {
    fn play(&mut self, path: &Path) -> Result<(), AudioError>;
    fn pause(&mut self);
    fn resume(&mut self);
    fn stop(&mut self);
    fn seek(&mut self, path: &Path, position: Duration) -> Result<(), AudioError>;
    fn set_volume(&mut self, volume: f32);
    fn get_position(&self) -> Duration;
    fn is_finished(&self) -> bool;
    /// 重建底层输出设备。用于默认音频设备切换、拔出或输出流失效后恢复。
    ///
    /// 实现应保留当前音量；已播放内容是否保留由调用方决定（通常需要重新 seek）。
    fn recover(&mut self) -> Result<(), AudioError>;
}

#[allow(dead_code, reason = "独占输出后端本期不实现，仅保留接口以固定分层边界")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputBackendKind {
    Shared,
    Exclusive,
}

#[allow(dead_code, reason = "独占输出后端本期不实现，仅保留接口以固定分层边界")]
pub trait AudioOutputBackend: Send {
    fn kind(&self) -> OutputBackendKind;
    fn set_volume(&mut self, volume: f32);
    fn volume(&self) -> f32;
}
