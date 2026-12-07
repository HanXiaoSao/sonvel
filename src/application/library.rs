//! 曲库应用服务：把"扫描 → 入库 → 通知"编排成一次操作。

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::base::bus::{self, AppEvent, EventSender};
use crate::base::id::TrackId;
use crate::domain::error::{RepositoryError, ScannerError};
use crate::domain::ports::{ScanControl, ScanReport, TrackRepository, TrackScanner};
use crate::domain::track::{TrackFilter, TrackQuery, TrackSummary, UNKNOWN_ALBUM, UNKNOWN_ARTIST};

#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    #[error(transparent)]
    Repository(#[from] RepositoryError),
    #[error(transparent)]
    Scanner(#[from] ScannerError),
    #[error("track not found: {0}")]
    TrackNotFound(TrackId),
    /// 已有扫描在跑。扫描会写库并按 `seen_paths` 清理记录，
    /// 两次并发扫描会互相把对方刚入库的曲目当成「已删除」，必须互斥。
    #[error("a library scan is already running")]
    ScanAlreadyRunning,
}

/// 右侧「正在播放」面板需要的曲目详情。
///
/// 与 [`TrackSummary`] 分开：列表读模型不带专辑与路径，避免每次分页多读无用字段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackDetails {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
}

pub struct LibraryService {
    repository: Arc<dyn TrackRepository>,
    scanner: Arc<dyn TrackScanner>,
    events: EventSender,
    /// 扫描闸门：同一时刻只允许一次扫描。用原子标志而不是 `Mutex`，
    /// 是因为这里要「抢不到就立刻拒绝」，而不是排队等待。
    scanning: AtomicBool,
}

/// 扫描闸门的 RAII 守卫。
///
/// `scan()` 里有多个 `?` 提前返回点，手写复位迟早会漏一个；
/// 交给 `Drop` 保证任何退出路径都会释放闸门。
struct ScanGuard<'a> {
    flag: &'a AtomicBool,
}

impl Drop for ScanGuard<'_> {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::Release);
    }
}

impl LibraryService {
    pub fn new(
        repository: Arc<dyn TrackRepository>,
        scanner: Arc<dyn TrackScanner>,
        events: EventSender,
    ) -> Self {
        Self {
            repository,
            scanner,
            events,
            scanning: AtomicBool::new(false),
        }
    }

    /// 抢占扫描闸门；已有扫描在跑时返回 [`LibraryError::ScanAlreadyRunning`]。
    fn begin_scan(&self) -> Result<ScanGuard<'_>, LibraryError> {
        self.scanning
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| LibraryError::ScanAlreadyRunning)?;
        Ok(ScanGuard {
            flag: &self.scanning,
        })
    }

    pub fn total(&self) -> Result<u64, LibraryError> {
        self.repository.count(&TrackFilter::All).map_err(Into::into)
    }

    pub fn page(&self, query: &TrackQuery) -> Result<Vec<TrackSummary>, LibraryError> {
        self.repository.query(query).map_err(Into::into)
    }

    pub fn query_tracks_page(
        &self,
        offset: usize,
        limit: usize,
        search_query: Option<&str>,
    ) -> Result<Vec<TrackSummary>, LibraryError> {
        self.repository
            .query_tracks_page(offset, limit, search_query)
            .map_err(Into::into)
    }

    pub fn get_track_path(&self, id: TrackId) -> Result<PathBuf, LibraryError> {
        self.repository
            .find(id)?
            .map(|track| track.metadata.path)
            .ok_or(LibraryError::TrackNotFound(id))
    }

    /// 读取「正在播放」所需的完整展示信息。
    pub fn get_track_details(&self, id: TrackId) -> Result<TrackDetails, LibraryError> {
        let track = self
            .repository
            .find(id)?
            .ok_or(LibraryError::TrackNotFound(id))?;
        let metadata = track.metadata;
        Ok(TrackDetails {
            path: metadata.path,
            title: metadata.title,
            artist: metadata.artist.unwrap_or_else(|| UNKNOWN_ARTIST.to_owned()),
            album: metadata.album.unwrap_or_else(|| UNKNOWN_ALBUM.to_owned()),
        })
    }

    /// 按 ID 取播放需要的列表读模型。
    ///
    /// 用于「曲目已滑出列表窗口、内存里查不到」时兜底：仍然要能播，不能静默丢弃。
    pub fn get_track_summary(&self, id: TrackId) -> Result<TrackSummary, LibraryError> {
        let track = self
            .repository
            .find(id)?
            .ok_or(LibraryError::TrackNotFound(id))?;
        let metadata = track.metadata;
        Ok(TrackSummary {
            id: track.id,
            title: metadata.title,
            artist: metadata.artist.unwrap_or_else(|| UNKNOWN_ARTIST.to_owned()),
            album: metadata.album.unwrap_or_else(|| UNKNOWN_ALBUM.to_owned()),
            duration: Duration::from_millis(u64::from(metadata.duration_ms)),
        })
    }

    /// 同步扫描并入库。阻塞调用方，UI 请用 [`Self::spawn_scan`]。
    ///
    /// 同一时刻只允许一次扫描：两次扫描各持一份 `seen_paths`，
    /// 并发时会把对方刚入库的曲目当成「文件已删除」清理掉。
    pub fn scan(
        &self,
        roots: &[PathBuf],
        control: &ScanControl,
    ) -> Result<ScanReport, LibraryError> {
        let _guard = self.begin_scan()?;
        let roots_to_clean: Vec<_> = roots.iter().filter(|root| root.is_dir()).cloned().collect();
        let started = Instant::now();

        // 扫描进度目前没有消费端（界面未做进度条），不往总线发空转事件；
        // 需要进度展示时再把回调接上。
        let outcome = self.scanner.scan(roots, control, &mut |_| {})?;

        let report = outcome.report;
        let upsert = self.repository.upsert_batch(&outcome.tracks)?;
        // 只有完整遍历才允许清理失效记录。部分目录不可读时，
        // `seen_paths` 缺少的是"没读到"而非"已删除"，贸然清理会丢数据。
        if outcome.complete {
            for root in roots_to_clean {
                if root.is_dir() {
                    self.repository
                        .remove_missing_under(&root, &outcome.seen_paths)?;
                }
            }
        } else {
            tracing::warn!(
                roots = roots.len(),
                "scan incomplete (unreadable directory or cancelled entry); skipped missing-file cleanup"
            );
        }
        let total = self.repository.count(&TrackFilter::All)?;

        tracing::info!(
            discovered = report.discovered,
            indexed = upsert.total(),
            skipped = report.skipped,
            inserted = upsert.inserted,
            updated = upsert.updated,
            failed = report.failed,
            total,
            elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            "library scan finished"
        );
        bus::emit(&self.events, AppEvent::LibraryChanged { total });

        Ok(report)
    }

    /// 在专用后台线程扫描，立即返回。失败只记日志，不拖垮 UI。
    pub fn spawn_scan(
        self: &Arc<Self>,
        roots: Vec<PathBuf>,
        control: ScanControl,
    ) -> std::io::Result<thread::JoinHandle<()>> {
        let service = Arc::clone(self);
        thread::Builder::new()
            .name("sonvel-scan".to_owned())
            .spawn(move || {
                // 扫描期间的日志自动带 roots 字段，便于和播放/封面任务区分。
                let span = tracing::info_span!("library_scan", roots = roots.len());
                let _entered = span.enter();
                match service.scan(&roots, &control) {
                    Ok(_) | Err(LibraryError::Scanner(ScannerError::Cancelled)) => {}
                    // 启动扫描撞上用户手动扫描：不是故障，静默跳过即可。
                    Err(LibraryError::ScanAlreadyRunning) => {
                        tracing::info!("another library scan is running; skipping background scan");
                    }
                    Err(error) => {
                        tracing::warn!("library scan failed: {error}");
                        bus::emit(
                            &service.events,
                            AppEvent::ScanFailed {
                                reason: error.to_string(),
                            },
                        );
                    }
                }
            })
    }
}
