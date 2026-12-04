//! 领域端口（依赖倒置的边界）。
//!
//! 领域层只声明"需要什么能力"，基础设施层提供实现。
//! 这里的 trait 一律使用领域类型，禁止出现 `rusqlite`、`rodio`、`lofty` 等实现细节。

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::base::id::TrackId;
use crate::domain::error::{RepositoryError, ScannerError};
use crate::domain::track::{Track, TrackFilter, TrackMetadata, TrackQuery, TrackSummary};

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

    fn remove_missing_under(
        &self,
        root: &Path,
        seen_paths: &HashSet<PathBuf>,
    ) -> Result<usize, RepositoryError>;

    fn count(&self, filter: &TrackFilter) -> Result<u64, RepositoryError>;

    /// 按 ID 取完整曲目，供播放与详情使用。
    fn find(&self, id: TrackId) -> Result<Option<Track>, RepositoryError>;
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
