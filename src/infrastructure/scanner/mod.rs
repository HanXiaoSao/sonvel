//! 文件系统扫描器。
//!
//! 职责边界：遍历目录 → 按扩展名过滤 → 调用 [`tag_reader`] 解析 → 汇总。
//! **不写数据库**：入库由应用层的 `LibraryService` 决定。
//!
//! 稳健性约定：
//! - 单个文件解析失败只计入 `failed`，不中断整次扫描；
//! - 不可读的子目录跳过并记录，不向上抛错；
//! - 每处理固定数量文件上报一次进度，避免事件风暴；
//! - 响应取消信号，取消返回 `ScannerError::Cancelled`。
//!
//! # 为什么遍历与解析分成两个阶段
//!
//! 标签解析是 IO 密集且互相独立的，可以并行；目录遍历则必须串行（`WalkDir`
//! 自身是单线程迭代器，且并发遍历会让「不可读目录」的判定互相干扰）。
//! 因此先串行收集全部候选路径，再交给一个受控线程池并行读标签。
//!
//! 线程数刻意只用**一半核心**：扫描通常在用户已经开始用播放器之后触发，
//! 把核心吃满会让界面掉帧、音频卡顿。上限 8 是为了避免在 32 核机器上
//! 瞬间起几十个 lofty 解析把磁盘 IO 打成随机读。
//!
//! # 增量扫描
//!
//! [`TrackScanner::scan_incremental`] 允许调用方传入一份「库里已有记录」的快照，
//! 未变化的文件直接复用快照里的元数据，**完全不调用 lofty**。这在大曲库上是
//! 秒级与分钟级的差别；判据见 [`needs_reparse`]。

pub mod tag_reader;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rayon::prelude::*;
use walkdir::WalkDir;

use crate::base::bus::Throttled;
use crate::base::time::Timestamp;
use crate::domain::audio_format::AudioFormat;
use crate::domain::error::ScannerError;
use crate::domain::ports::{
    IndexedFile, ScanControl, ScanOutcome, ScanProgress, ScanReport, TrackScanner, UpsertOutcome,
};

/// 每处理多少个音频文件上报一次进度。
const PROGRESS_INTERVAL: u64 = 64;
/// 并行解析的线程数上限。
const MAX_PARSE_WORKERS: usize = 8;
/// 并行解析的线程数下限（核数足够时）。
const MIN_PARSE_WORKERS: usize = 2;
/// 少于这个数量的文件不值得起线程池，串行反而更快。
const PARALLEL_THRESHOLD: usize = 24;

/// 一个待解析的候选文件。
struct Candidate {
    path: PathBuf,
    format: AudioFormat,
}

/// 不支持深层符号链接与隐藏目录，避免绕回环和扫到系统缓存。
pub struct FsTrackScanner;

impl TrackScanner for FsTrackScanner {
    fn scan(
        &self,
        roots: &[PathBuf],
        control: &ScanControl,
        on_progress: &mut dyn FnMut(ScanProgress),
    ) -> Result<ScanOutcome, ScannerError> {
        self.scan_incremental(roots, control, on_progress, &HashMap::new(), false)
    }

    fn scan_incremental(
        &self,
        roots: &[PathBuf],
        control: &ScanControl,
        on_progress: &mut dyn FnMut(ScanProgress),
        indexed: &HashMap<String, IndexedFile>,
        force_refresh: bool,
    ) -> Result<ScanOutcome, ScannerError> {
        let mut report = ScanReport::default();
        let mut progress_throttle = Throttled::new(100);
        let mut seen_paths = HashSet::new();
        // 保守假设：只要有一个根目录或目录条目无法确认，就不允许后续清理。
        let mut complete = true;
        let mut candidates = Vec::new();
        // 已经命中快照、无需重解析的曲目直接进结果。
        let mut reused_tracks = Vec::new();
        // 增量统计：库里没有的算新增，有但内容变了的算更新。
        let mut inserted = 0usize;
        let mut updated = 0usize;

        // ---- 阶段一：串行遍历，收集候选 ----
        for root in roots {
            if !root.is_dir() {
                tracing::warn!(path = %root.display(), "library root is not a directory, skipped");
                complete = false;
                continue;
            }

            let walker = WalkDir::new(root)
                .follow_links(false)
                .into_iter()
                .filter_entry(|entry| !is_hidden(entry));

            for entry in walker {
                if control.is_cancelled() {
                    return Err(ScannerError::Cancelled);
                }

                let entry = match entry {
                    Ok(entry) => entry,
                    Err(error) => {
                        // 目录不可读、权限变化或 IO 错误：本次扫描不完整，
                        // 不能把未读到的路径当成"文件已删除"。
                        tracing::debug!(error = %error, "directory entry skipped");
                        complete = false;
                        continue;
                    }
                };

                if !entry.file_type().is_file() {
                    continue;
                }

                let path = entry.path();
                let Some(format) = path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .and_then(AudioFormat::from_extension)
                else {
                    report.skipped += 1;
                    continue;
                };

                seen_paths.insert(path.to_path_buf());
                report.discovered += 1;

                match reuse_if_unchanged(path, indexed, force_refresh) {
                    Some(track) => {
                        // 未变化：直接复用库内元数据，不读文件、不调 lofty。
                        report.indexed += 1;
                        reused_tracks.push(track);
                    }
                    None => {
                        // 需要重解析。库里有记录说明是「更新」，没有则是「新增」。
                        if indexed.contains_key(&path_key(path)) {
                            updated += 1;
                        } else {
                            inserted += 1;
                        }
                        candidates.push(Candidate {
                            path: path.to_path_buf(),
                            format,
                        });
                    }
                }
                emit_progress(&mut report, &mut progress_throttle, on_progress);
            }
        }

        // ---- 阶段二：并行解析候选文件 ----
        let parsed = parse_candidates(&candidates, control, &mut report, on_progress)?;

        let mut tracks = reused_tracks;
        tracks.extend(parsed);

        let indexed_count = tracks.len();
        Ok(ScanOutcome {
            tracks,
            seen_paths,
            report: ScanReport {
                indexed: indexed_count,
                ..report
            },
            complete,
            upsert: UpsertOutcome { inserted, updated },
        })
    }
}

/// 判断某个文件能否直接复用库内记录。
///
/// 判据（任一成立就必须重解析）：
/// 1. 调用方要求强制刷新；
/// 2. 库里没有这条记录；
/// 3. mtime 或文件大小变了（文件被替换 / 重新编码）。
///
/// # 为什么不能用「流派为空」当判据
///
/// 早期版本借增量扫描回填旧数据的 genre 列。但流派是**可选标签**，大量
/// 本地曲库本来就没有（实测 323 首里只有 21 首带流派）。把它当重解析条件
/// 等于让 93% 的文件每次启动都全量重读标签——增量优化直接失效，日志里
/// 表现为 `reused=21 / updated=323`。
///
/// 需要回填旧数据时应由显式的「强制刷新」入口触发，而不是藏在每次扫描里。
///
/// 这里只 stat 一次文件（拿 mtime + size），比完整解析标签便宜两个数量级。
fn reuse_if_unchanged(
    path: &Path,
    indexed: &HashMap<String, IndexedFile>,
    force_refresh: bool,
) -> Option<crate::domain::track::TrackMetadata> {
    if force_refresh {
        return None;
    }
    let key = path_key(path);
    let record = indexed.get(&key)?;

    let metadata = std::fs::metadata(path).ok()?;
    let modified_at = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|elapsed| {
            Timestamp::from_millis(i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
        })
        .unwrap_or_default();

    if record.modified_at != modified_at || record.file_size != metadata.len() {
        return None;
    }
    // 命中快照：直接把库里的元数据交回去，本次扫描完全不碰这个文件。
    Some(record.metadata.clone())
}

/// 快照的键：与存储层的路径规范化保持一致（见 `track_repo::normalize_path`）。
fn path_key(path: &Path) -> String {
    crate::infrastructure::db::track_repo::normalize_path(path)
}

fn emit_progress(
    report: &mut ScanReport,
    throttle: &mut Throttled,
    on_progress: &mut dyn FnMut(ScanProgress),
) {
    if report.discovered.is_multiple_of(PROGRESS_INTERVAL) && throttle.try_send() {
        on_progress(ScanProgress {
            discovered: report.discovered,
            processed: (report.indexed + report.failed) as u64,
        });
    }
}

/// 并行解析候选文件。
///
/// 结果顺序不重要（入库按路径 upsert），因此不做保序收集。
fn parse_candidates(
    candidates: &[Candidate],
    control: &ScanControl,
    report: &mut ScanReport,
    on_progress: &mut dyn FnMut(ScanProgress),
) -> Result<Vec<crate::domain::track::TrackMetadata>, ScannerError> {
    if candidates.is_empty() {
        return Ok(Vec::new());
    }

    let workers = parse_workers(candidates.len());
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(workers)
        .thread_name(|index| format!("sonvel-parse-{index}"))
        .build()
        .map_err(|error| ScannerError::Traverse {
            path: "<parse-pool>".to_owned(),
            reason: error.to_string(),
        })?;

    // 进度与失败计数从多个工作线程汇总：用互斥量包住两个计数器，
    // 争用极低（每完成一个文件才动一次），比 per-thread 计数再归并更简单。
    let state = Mutex::new(ParseCounters::default());
    let tracks = pool.install(|| {
        candidates
            .par_iter()
            .map(|candidate| {
                if control.is_cancelled() {
                    return None;
                }
                let result = tag_reader::read_track(&candidate.path, candidate.format);
                {
                    let mut counters = state
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    match &result {
                        Ok(_) => counters.indexed += 1,
                        Err(_) => counters.failed += 1,
                    }
                    counters.finished += 1;
                }
                result.ok()
            })
            .collect::<Vec<_>>()
    });

    if control.is_cancelled() {
        return Err(ScannerError::Cancelled);
    }

    let counters = state
        .into_inner()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    report.indexed += counters.indexed;
    report.failed += counters.failed;
    on_progress(ScanProgress {
        discovered: report.discovered,
        processed: (report.indexed + report.failed) as u64,
    });

    Ok(tracks.into_iter().flatten().collect())
}

#[derive(Default)]
struct ParseCounters {
    indexed: usize,
    failed: usize,
    finished: usize,
}

/// 解析线程数：任务越少越保守，且只用一半核心。
///
/// 规则（与竞品 LyciaMusic 的启发式一致，见文档 16.1.2）：
/// `min(任务数, clamp(可用核 / 2, 2, 8), 可用核)`。
pub(crate) fn parse_workers(task_count: usize) -> usize {
    if task_count < PARALLEL_THRESHOLD {
        return 1;
    }
    let available = std::thread::available_parallelism()
        .map(|value| value.get())
        .unwrap_or(4);
    parse_workers_for(task_count, available)
}

fn parse_workers_for(task_count: usize, available: usize) -> usize {
    let available = available.max(1);
    let budget = if available <= 2 {
        1
    } else {
        (available / 2).clamp(MIN_PARSE_WORKERS, MAX_PARSE_WORKERS)
    };
    task_count.min(budget).min(available).max(1)
}

fn is_hidden(entry: &walkdir::DirEntry) -> bool {
    entry
        .file_name()
        .to_str()
        .map(|name| name.starts_with('.'))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::fs;
    use std::path::Path;

    use super::*;

    /// 测试目录放在 `target/test-tmp` 下：随 `cargo clean` 清理，且不依赖系统临时目录权限。
    fn temp_dir(name: &str) -> PathBuf {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-tmp")
            .join(format!("scan-{name}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 造一条「与磁盘现状一致」的快照记录。
    fn snapshot_for(path: &Path) -> IndexedFile {
        let metadata = fs::metadata(path).unwrap();
        let modified_at = metadata
            .modified()
            .unwrap()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap();
        IndexedFile {
            metadata: crate::domain::track::TrackMetadata {
                path: path.to_path_buf(),
                title: "cached".to_owned(),
                artist: Some("cached".to_owned()),
                album: Some("cached".to_owned()),
                title_pinyin: String::new(),
                artist_pinyin: String::new(),
                album_pinyin: String::new(),
                album_artist: None,
                genre: Some("Pop".to_owned()),
                year: None,
                track_no: None,
                disc_no: None,
                duration_ms: 1000,
                bitrate_kbps: None,
                sample_rate_hz: None,
                bit_depth: None,
                channels: None,
                file_size: metadata.len(),
                modified_at: Timestamp::from_millis(
                    i64::try_from(modified_at.as_millis()).unwrap(),
                ),
                format: AudioFormat::Mp3,
            },
            modified_at: Timestamp::from_millis(i64::try_from(modified_at.as_millis()).unwrap()),
            file_size: metadata.len(),
        }
    }

    #[test]
    fn ignores_unsupported_extensions_and_isolates_failures() {
        let dir = temp_dir("basic");
        fs::write(dir.join("note.txt"), b"not audio").unwrap();
        fs::write(dir.join("broken.mp3"), b"definitely not an mp3").unwrap();
        fs::create_dir_all(dir.join("nested")).unwrap();
        fs::write(dir.join("nested").join("cover.jpg"), b"img").unwrap();

        let scanner = FsTrackScanner;
        let outcome = scanner
            .scan(std::slice::from_ref(&dir), &ScanControl::new(), &mut |_| {})
            .unwrap();

        // 只有 broken.mp3 是受支持扩展名；解析失败被隔离，不 panic。
        assert_eq!(outcome.report.discovered, 1);
        assert_eq!(outcome.report.indexed, 0);
        assert_eq!(outcome.report.failed, 1);
        assert!(outcome.tracks.is_empty());
        assert!(outcome.report.skipped >= 1);

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_root_is_skipped_without_error() {
        let scanner = FsTrackScanner;
        let outcome = scanner
            .scan(
                &[PathBuf::from("C:/sonvel-does-not-exist")],
                &ScanControl::new(),
                &mut |_| {},
            )
            .unwrap();
        assert_eq!(outcome.report.discovered, 0);
    }

    #[test]
    fn cancels_before_scanning() {
        let dir = temp_dir("cancel");
        fs::write(dir.join("track.mp3"), b"x").unwrap();

        let control = ScanControl::new();
        control.cancel();
        let scanner = FsTrackScanner;
        let result = scanner.scan(std::slice::from_ref(&dir), &control, &mut |_| {});
        assert!(matches!(result, Err(ScannerError::Cancelled)));

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn worker_budget_reserves_half_the_cores() {
        // 双核机器只给 1 个线程：把核吃满会让界面和音频卡顿。
        assert_eq!(parse_workers_for(100, 1), 1);
        assert_eq!(parse_workers_for(100, 2), 1);
        // 四核给 2，八核给 4，都恰好一半。
        assert_eq!(parse_workers_for(100, 4), 2);
        assert_eq!(parse_workers_for(100, 8), 4);
        // 32 核封顶 8，避免瞬间几十个 lofty 把磁盘打成随机读。
        assert_eq!(parse_workers_for(100, 32), 8);
        // 任务数少于预算时按任务数给。
        assert_eq!(parse_workers_for(3, 32), 3);
    }

    #[test]
    fn small_batches_stay_single_threaded() {
        // 任务太少时线程池的启动开销大于收益。
        assert_eq!(parse_workers(PARALLEL_THRESHOLD - 1), 1);
    }

    #[test]
    fn unchanged_files_are_reused_without_parsing() {
        let dir = temp_dir("incremental");
        let path = dir.join("a.mp3");
        fs::write(&path, b"not really an mp3").unwrap();

        let mut indexed = HashMap::new();
        indexed.insert(path_key(&path), snapshot_for(&path));

        // 命中快照：即使文件内容不是合法 mp3，也不该被解析，因而不计 failed，
        // 且曲目会被复用为快照里的那份元数据。
        let scanner = FsTrackScanner;
        let outcome = scanner
            .scan_incremental(
                std::slice::from_ref(&dir),
                &ScanControl::new(),
                &mut |_| {},
                &indexed,
                false,
            )
            .unwrap();
        assert_eq!(outcome.report.discovered, 1);
        assert_eq!(outcome.report.failed, 0, "未变化的文件不应被重新解析");
        assert_eq!(outcome.tracks.len(), 1);
        assert_eq!(outcome.tracks[0].title, "cached");
        assert_eq!(outcome.upsert.inserted, 0, "命中快照不应算作新增");
        assert_eq!(outcome.upsert.updated, 0, "命中快照不应算作更新");

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn changed_size_forces_reparse() {
        let dir = temp_dir("changed");
        let path = dir.join("a.mp3");
        fs::write(&path, b"not really an mp3").unwrap();

        let mut record = snapshot_for(&path);
        record.file_size = 1;
        let mut indexed = HashMap::new();
        indexed.insert(path_key(&path), record);

        let scanner = FsTrackScanner;
        let outcome = scanner
            .scan_incremental(
                std::slice::from_ref(&dir),
                &ScanControl::new(),
                &mut |_| {},
                &indexed,
                false,
            )
            .unwrap();
        // 大小不符 → 必须重解析 → 内容非法 → failed 计 1，且算作「更新」。
        assert_eq!(outcome.report.failed, 1);
        assert_eq!(outcome.upsert.updated, 1);

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn force_refresh_reparses_everything() {
        let dir = temp_dir("force");
        let path = dir.join("a.mp3");
        fs::write(&path, b"not really an mp3").unwrap();

        let mut indexed = HashMap::new();
        indexed.insert(path_key(&path), snapshot_for(&path));

        let scanner = FsTrackScanner;
        let outcome = scanner
            .scan_incremental(
                std::slice::from_ref(&dir),
                &ScanControl::new(),
                &mut |_| {},
                &indexed,
                true,
            )
            .unwrap();
        assert_eq!(outcome.report.failed, 1, "强制刷新必须绕过快照");

        let _ = fs::remove_dir_all(dir);
    }

    /// 回归测试：流派为空**不能**阻止复用。
    ///
    /// 实机日志出现过 `reused=21 / updated=323`：323 首里只有 21 首带流派，
    /// 旧逻辑把「genre 为空」当作重解析条件，于是 93% 的文件每次启动都全量
    /// 重读标签，增量优化形同虚设。流派是可选标签，不该成为判据。
    #[test]
    fn missing_genre_still_reuses_the_snapshot() {
        let dir = temp_dir("genre");
        let path = dir.join("a.mp3");
        fs::write(&path, b"not really an mp3").unwrap();

        let mut record = snapshot_for(&path);
        record.metadata.genre = None;
        let mut indexed = HashMap::new();
        indexed.insert(path_key(&path), record);

        let scanner = FsTrackScanner;
        let outcome = scanner
            .scan_incremental(
                std::slice::from_ref(&dir),
                &ScanControl::new(),
                &mut |_| {},
                &indexed,
                false,
            )
            .unwrap();
        assert_eq!(
            outcome.report.failed, 0,
            "流派为空不应触发重解析：那会让 90% 以上的文件每次全量重读"
        );
        assert_eq!(outcome.tracks.len(), 1, "应复用快照里的元数据");

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn unknown_files_are_counted_as_inserts() {
        let dir = temp_dir("insert");
        fs::write(dir.join("a.mp3"), b"not really an mp3").unwrap();

        // 快照为空：这个文件库里没有，属于新增。
        let scanner = FsTrackScanner;
        let outcome = scanner
            .scan_incremental(
                std::slice::from_ref(&dir),
                &ScanControl::new(),
                &mut |_| {},
                &HashMap::new(),
                false,
            )
            .unwrap();
        assert_eq!(outcome.upsert.inserted, 1);
        assert_eq!(outcome.upsert.updated, 0);

        let _ = fs::remove_dir_all(dir);
    }
}
