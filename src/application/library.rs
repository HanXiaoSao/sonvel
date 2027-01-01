//! 曲库应用服务：把"扫描 → 入库 → 通知"编排成一次操作。

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use crate::base::bus::{self, AppEvent, EventSender};
use crate::base::id::TrackId;
use crate::base::time::Timestamp;
use crate::domain::audio_format::QualityTier;
use crate::domain::error::{RepositoryError, ScannerError};
use crate::domain::ports::{IndexedFile, ScanControl, ScanReport, TrackRepository, TrackScanner};
use crate::domain::track::{AlbumEntry, ArtistEntry, FolderEntry, GenreEntry, LibraryStats};
use crate::domain::track::{
    Track, TrackFilter, TrackQuery, TrackSummary, UNKNOWN_ALBUM, UNKNOWN_ARTIST,
};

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
    /// 待落库的播放计数，由后台线程攒批写入。
    play_buffer: Arc<PlayBuffer>,
    /// 播放计数写入线程；`Drop` 时会把剩余计数写完再退出。
    _play_recorder: PlayRecorder,
}

/// 播放计数的内存缓冲。
///
/// 切歌很密集（狂点下一首、一秒内连播三首），逐次写库会让 SQLite 在
/// UI 线程上排队等锁。这里先只进内存，由后台写入线程每
/// [`PLAY_FLUSH_INTERVAL`] 攒批合并成**一次**事务；`BTreeMap` 让同一首歌的
/// 多次播放合并成一个累加参数，而不是 N 条 UPDATE。
struct PlayBuffer {
    pending: Mutex<BTreeMap<TrackId, u32>>,
    /// 断点续播进度：只保留最新一条。进度事件很频繁，存全量没有意义，
    /// 每次更新覆盖旧值；后台线程随播放计数一起刷写。
    position: Mutex<Option<(TrackId, u64)>>,
    signal: Condvar,
}

impl PlayBuffer {
    fn new() -> Self {
        Self {
            pending: Mutex::new(BTreeMap::new()),
            position: Mutex::new(None),
            signal: Condvar::new(),
        }
    }

    /// 更新续播进度（只保留最新一条）。
    fn set_position(&self, id: TrackId, position_ms: u64) {
        *self.position.lock().unwrap_or_else(|e| e.into_inner()) = Some((id, position_ms));
    }

    /// 取出待写的续播进度。
    fn take_position(&self) -> Option<(TrackId, u64)> {
        self.position
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }

    /// 记录一次播放。只操作内存，不碰数据库，因此可以在 UI 线程直接调用。
    fn record(&self, id: TrackId) {
        {
            let mut pending = self.lock();
            // 计数封顶：单窗口内同一首歌不可能真播到 u32::MAX 次，
            // 溢出保护只是防止异常调用把累加变成负数。
            let count = pending.entry(id).or_insert(0);
            *count = count.saturating_add(1);
        }
        // 提前唤醒写入线程：用户已经在听新歌，等待窗口可以结束。
        self.signal.notify_one();
    }

    /// 取出最多 `limit` 条待写计数。
    fn take(&self, limit: usize) -> Vec<(TrackId, u32)> {
        let mut pending = self.lock();
        let mut batch = Vec::with_capacity(limit.min(pending.len()));
        for _ in 0..limit {
            let Some(entry) = pending.pop_first() else {
                break;
            };
            batch.push(entry);
        }
        batch
    }

    fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    /// 写库失败时把这一批计数放回缓冲，等下一轮重试。
    ///
    /// 用累加而不是覆盖：失败期间用户可能又切到了同一首歌。
    fn restore(&self, batch: Vec<(TrackId, u32)>) {
        let mut pending = self.lock();
        for (id, count) in batch {
            let slot = pending.entry(id).or_insert(0);
            *slot = slot.saturating_add(count);
        }
    }

    /// 释放锁等待，直到超时或有新计数入队。
    ///
    /// 用 `wait_timeout` 而不是 `sleep`：`record` 唤醒时能立刻重新计时，
    /// 而线程退役时 `Drop` 会 `notify_all` 让它立即返回。
    fn wait(&self, timeout: Duration) {
        let pending = self.lock();
        // 已经有积压就不必等，直接回去落库。
        if !pending.is_empty() {
            return;
        }
        let (guard, _timeout) = self
            .signal
            .wait_timeout(pending, timeout)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        drop(guard);
    }

    /// 锁中毒说明上一个持锁线程 panic 过；计数本身是单调累加，
    /// 恢复内部数据比把整个服务拖垮更合理。
    fn lock(&self) -> MutexGuard<'_, BTreeMap<TrackId, u32>> {
        self.pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// 播放计数攒批的写入间隔。
///
/// 取 5 秒是「用户感知不到的延迟」与「最坏情况丢失的计数」之间的折中：
/// 进程被强杀时最多丢掉一个窗口内的播放次数（统计页允许这种误差），
/// 而正常退出会走 [`LibraryService::flush_plays`] 落盘。
const PLAY_FLUSH_INTERVAL: Duration = Duration::from_secs(5);
/// 单批上限。连续切歌超过这个数量时提前落盘，避免一次事务过大。
const PLAY_FLUSH_BATCH: usize = 64;

/// 播放计数的后台写入线程。
///
/// `Drop` 时置位退役标志并唤醒线程，等它把剩余计数写完再返回——
/// 保证程序退出不会丢最后几秒的播放统计。
struct PlayRecorder {
    retired: Arc<AtomicBool>,
    buffer: Arc<PlayBuffer>,
    handle: Option<thread::JoinHandle<()>>,
}

impl Drop for PlayRecorder {
    fn drop(&mut self) {
        self.retired.store(true, Ordering::Release);
        // 写入线程可能正卡在 `wait_timeout` 里，必须主动唤醒它去看退役标志。
        self.buffer.signal.notify_all();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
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

/// 起一个专用线程把播放计数攒批落库。
///
/// 单独线程而不是 GPUI 后台执行器：这个循环要长时间阻塞等待，
/// 占着执行器线程会挤掉缩略图、封面这类真正需要并发的短任务。
fn spawn_play_recorder(
    repository: Arc<dyn TrackRepository>,
    buffer: Arc<PlayBuffer>,
) -> PlayRecorder {
    let retired = Arc::new(AtomicBool::new(false));
    let thread_flag = Arc::clone(&retired);
    let thread_buffer = Arc::clone(&buffer);
    let handle = thread::Builder::new()
        .name("sonvel-plays".to_owned())
        .spawn(move || {
            while !thread_flag.load(Ordering::Acquire) {
                thread_buffer.wait(PLAY_FLUSH_INTERVAL);
                flush_play_batch(&repository, &thread_buffer);
            }
            // 退役前最后落一次：用户可能刚好在关闭前切了歌，
            // 或进度还没到 5 秒窗口——都要把最后的状态写盘。
            loop {
                let has_pending = !thread_buffer.is_empty();
                let has_position = thread_buffer.position.lock().is_ok_and(|p| p.is_some());
                if !has_pending && !has_position {
                    break;
                }
                if !flush_play_batch(&repository, &thread_buffer) {
                    break;
                }
            }
        })
        .ok();

    PlayRecorder {
        retired,
        buffer,
        handle,
    }
}

/// 取一批计数写库；返回是否还应继续（写失败时停止本轮，避免空转刷日志）。
fn flush_play_batch(repository: &Arc<dyn TrackRepository>, buffer: &Arc<PlayBuffer>) -> bool {
    // 续播进度随本轮一起落盘。失败时放回缓冲，下一轮重试。
    if let Some((id, position_ms)) = buffer.take_position()
        && let Err(error) = repository.save_position(id, position_ms)
    {
        tracing::warn!(error = %error, "failed to persist resume position; will retry");
        buffer.set_position(id, position_ms);
    }

    let batch = buffer.take(PLAY_FLUSH_BATCH);
    if batch.is_empty() {
        return true;
    }
    match repository.record_plays(&batch, Timestamp::now()) {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!(error = %error, "failed to persist play counts; will retry next round");
            buffer.restore(batch);
            false
        }
    }
}

impl LibraryService {
    pub fn new(
        repository: Arc<dyn TrackRepository>,
        scanner: Arc<dyn TrackScanner>,
        events: EventSender,
    ) -> Self {
        let play_buffer = Arc::new(PlayBuffer::new());
        let recorder = spawn_play_recorder(Arc::clone(&repository), Arc::clone(&play_buffer));
        Self {
            repository,
            scanner,
            events,
            scanning: AtomicBool::new(false),
            play_buffer,
            _play_recorder: recorder,
        }
    }

    /// 保留相同的内存 PlayBuffer 和 `flush_plays` 批量写库语义，但不启动后台
    /// 计时线程，让测试能确定性地核对“未落盘缓冲”和“最终 SQLite 统计”。
    #[cfg(test)]
    pub(crate) fn new_for_deterministic_counts(
        repository: Arc<dyn TrackRepository>,
        scanner: Arc<dyn TrackScanner>,
        events: EventSender,
    ) -> Self {
        let play_buffer = Arc::new(PlayBuffer::new());
        Self {
            repository,
            scanner,
            events,
            scanning: AtomicBool::new(false),
            play_buffer,
            _play_recorder: PlayRecorder {
                retired: Arc::new(AtomicBool::new(true)),
                buffer: Arc::new(PlayBuffer::new()),
                handle: None,
            },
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

    /// 按过滤条件统计曲目数。
    pub fn count(&self, filter: &TrackFilter) -> Result<u64, LibraryError> {
        Ok(self.repository.count(filter)?)
    }

    /// 设置收藏标记。
    pub fn set_favorite(&self, id: TrackId, favorite: bool) -> Result<(), LibraryError> {
        self.repository.set_favorite(id, favorite)?;
        Ok(())
    }

    /// 记一次播放。
    ///
    /// **不写库**：只在内存里累加计数，后台线程每 [`PLAY_FLUSH_INTERVAL`]
    /// 合并成一次事务落盘。切歌是高频操作（狂点下一首、自动连播一秒切三首），
    /// 逐次写库会让 SQLite 在 UI 线程上排队等锁、肉眼可见地卡顿。
    pub fn mark_played(&self, id: TrackId) -> Result<(), LibraryError> {
        self.play_buffer.record(id);
        Ok(())
    }

    /// 更新断点续播进度（毫秒）。只写内存，由后台线程节流落盘。
    pub fn save_position(&self, id: TrackId, position_ms: u64) {
        self.play_buffer.set_position(id, position_ms);
    }

    /// 取最近一次可续播的曲目（完整信息，含路径与保存的进度毫秒）。
    pub fn resume_candidate(&self) -> Result<Option<(Track, u64)>, LibraryError> {
        Ok(self.repository.resume_candidate()?)
    }

    /// 取单曲音质等级（播放条标签用）。
    pub fn quality_tier(&self, id: TrackId) -> Result<Option<QualityTier>, LibraryError> {
        Ok(self.repository.quality_tier(id)?)
    }

    /// 立刻把待写入的播放计数落盘。
    ///
    /// 正常退出、统计页刷新前调用。返回实际写入的曲目数；
    /// 失败时计数已从缓冲取出，这里重新塞回去由下一轮重试。
    pub fn flush_plays(&self) -> Result<usize, LibraryError> {
        let batch = self.play_buffer.take(usize::MAX);
        if batch.is_empty() {
            return Ok(0);
        }
        match self.repository.record_plays(&batch, Timestamp::now()) {
            Ok(()) => Ok(batch.len()),
            Err(error) => {
                self.play_buffer.restore(batch);
                Err(error.into())
            }
        }
    }

    /// 曲库里的歌手列表。
    pub fn artists(&self) -> Result<Vec<ArtistEntry>, LibraryError> {
        Ok(self.repository.artists()?)
    }

    /// 曲库里的专辑列表。
    pub fn albums(&self) -> Result<Vec<AlbumEntry>, LibraryError> {
        Ok(self.repository.albums()?)
    }

    pub fn genres(&self) -> Result<Vec<GenreEntry>, LibraryError> {
        Ok(self.repository.genres()?)
    }

    pub fn folders(&self) -> Result<Vec<FolderEntry>, LibraryError> {
        Ok(self.repository.folders()?)
    }

    /// 曲库总览。
    pub fn stats(&self) -> Result<LibraryStats, LibraryError> {
        Ok(self.repository.stats()?)
    }

    /// 全库字母索引：`(分组字母, 该组第一首在全库排序结果中的偏移)`。
    ///
    /// 索引条必须基于全库：分页一次只取 50 首，若按已加载窗口算，
    /// 用户会在滚到底之前只看到 A/B/C。
    pub fn title_index(&self) -> Result<Vec<(String, u64)>, LibraryError> {
        Ok(self.repository.title_index()?)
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
        let quality = QualityTier::from_properties(
            metadata.format,
            metadata.bit_depth,
            metadata.sample_rate_hz,
            metadata.bitrate_kbps,
        );
        Ok(TrackSummary {
            id: track.id,
            title: metadata.title,
            artist: metadata.artist.unwrap_or_else(|| UNKNOWN_ARTIST.to_owned()),
            album: metadata.album.unwrap_or_else(|| UNKNOWN_ALBUM.to_owned()),
            duration: Duration::from_millis(u64::from(metadata.duration_ms)),
            favorite: track.favorite,
            quality,
        })
    }

    /// 汇总多个根目录下的已入库文件快照，供增量扫描复用。
    ///
    /// 取快照失败时返回空表而不是报错：这只会让本次扫描退化为全量重解析，
    /// 语义仍然正确，不该因为一个优化手段失败就让整次扫描失败。
    fn indexed_snapshot(&self, roots: &[PathBuf]) -> HashMap<String, IndexedFile> {
        let mut snapshot = HashMap::new();
        for root in roots {
            match self.repository.indexed_files_under(root) {
                Ok(entries) => snapshot.extend(entries),
                Err(error) => {
                    tracing::warn!(
                        root = %root.display(),
                        error = %error,
                        "cannot read incremental snapshot; falling back to a full scan"
                    );
                    return HashMap::new();
                }
            }
        }
        snapshot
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
        self.scan_with_options(roots, control, false)
    }

    /// 扫描的完整形态，`force_refresh` 为真时忽略增量快照、全部重解析标签。
    ///
    /// 需要这个开关的原因：文件修改时间在多数文件系统上只有秒级精度，
    /// 同一秒内改完标签的文件会被增量判据漏掉。提供一个显式入口，
    /// 让用户能主动触发一次全量重读。
    pub fn scan_with_options(
        &self,
        roots: &[PathBuf],
        control: &ScanControl,
        force_refresh: bool,
    ) -> Result<ScanReport, LibraryError> {
        let _guard = self.begin_scan()?;
        let roots_to_clean: Vec<_> = roots.iter().filter(|root| root.is_dir()).cloned().collect();
        let started = Instant::now();

        // 先取一份库内快照：扫描器据此跳过未变化的文件，连 lofty 都不调用。
        // 取快照失败不算致命——退化成全量扫描，只是慢一些。
        let indexed = if force_refresh {
            HashMap::new()
        } else {
            self.indexed_snapshot(&roots_to_clean)
        };

        // 扫描进度目前没有消费端（界面未做进度条），不往总线发空转事件；
        // 需要进度展示时再把回调接上。
        let outcome =
            self.scanner
                .scan_incremental(roots, control, &mut |_| {}, &indexed, force_refresh)?;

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
            reused = indexed
                .len()
                .saturating_sub(outcome.upsert.inserted + outcome.upsert.updated),
            force_refresh,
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::{PLAY_FLUSH_BATCH, PlayBuffer};
    use crate::base::id::TrackId;

    fn ids(count: i64) -> Vec<TrackId> {
        (1..=count).map(TrackId::from_raw).collect()
    }

    #[test]
    fn repeated_plays_of_one_track_merge_into_a_single_counter() {
        let buffer = PlayBuffer::new();
        let id = TrackId::from_raw(7);

        for _ in 0..3 {
            buffer.record(id);
        }

        // 三次切歌只产生一条待写记录，值累加为 3。
        assert_eq!(buffer.take(PLAY_FLUSH_BATCH), vec![(id, 3)]);
        assert!(buffer.is_empty());
    }

    #[test]
    fn take_respects_batch_limit_and_leaves_the_rest() {
        let buffer = PlayBuffer::new();
        for id in ids(5) {
            buffer.record(id);
        }

        let first = buffer.take(2);
        assert_eq!(first.len(), 2);
        assert!(!buffer.is_empty(), "超出单批上限的条目必须留到下一轮");

        let rest = buffer.take(PLAY_FLUSH_BATCH);
        assert_eq!(first.len() + rest.len(), 5);
    }

    #[test]
    fn restore_adds_back_instead_of_overwriting() {
        let buffer = PlayBuffer::new();
        let id = TrackId::from_raw(9);
        buffer.record(id);
        let failed = buffer.take(PLAY_FLUSH_BATCH);

        // 写库失败期间用户又切到了同一首歌，计数不能因此丢失。
        buffer.record(id);
        buffer.restore(failed);

        assert_eq!(buffer.take(PLAY_FLUSH_BATCH), vec![(id, 2)]);
    }
}
