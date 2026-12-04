//! 曲库应用服务：把"扫描 → 入库 → 通知"编排成一次操作。

use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::Instant;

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
        }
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

    /// 同步扫描并入库。阻塞调用方，UI 请用 [`Self::spawn_scan`]。
    pub fn scan(
        &self,
        roots: &[PathBuf],
        control: &ScanControl,
    ) -> Result<ScanReport, LibraryError> {
        let roots_to_clean: Vec<_> = roots.iter().filter(|root| root.is_dir()).cloned().collect();
        bus::emit(&self.events, AppEvent::ScanStarted { roots: roots.len() });
        let started = Instant::now();

        let outcome = self.scanner.scan(roots, control, &mut |progress| {
            bus::emit(
                &self.events,
                AppEvent::ScanProgress {
                    discovered: progress.discovered,
                    processed: progress.processed,
                },
            );
        })?;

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
            inserted = upsert.inserted,
            updated = upsert.updated,
            failed = report.failed,
            total,
            "library scan finished"
        );
        bus::emit(
            &self.events,
            AppEvent::ScanFinished {
                discovered: report.discovered,
                indexed: upsert.total(),
                skipped: report.skipped,
                failed: report.failed,
                elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            },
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
