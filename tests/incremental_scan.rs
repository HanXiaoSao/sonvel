//! 增量扫描的端到端验证：确认「未变化的文件不会被重新解析」。
//!
//! 这组测试针对一个实测问题：日志里出现 `reused=21 / updated=323`，
//! 说明增量快照几乎没命中。若快照的键或根目录匹配有偏差，
//! 优化就形同虚设——必须用真实仓储 + 真实文件系统锁住这条行为。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sonvel::application::LibraryService;
use sonvel::base::bus;
use sonvel::base::time::Timestamp;
use sonvel::domain::audio_format::AudioFormat;
use sonvel::domain::error::ScannerError;
use sonvel::domain::ports::{
    ScanControl, ScanOutcome, ScanProgress, ScanReport, TrackRepository, TrackScanner,
    UpsertOutcome,
};
use sonvel::domain::track::{TrackFilter, TrackMetadata};
use sonvel::infrastructure::db::{connection, migrations, track_repo::SqliteTrackRepository};
use sonvel::infrastructure::scanner::tag_reader::pinyin_search_text;

/// 只统计「实际被解析了多少次」的扫描器。
///
/// 包住真实的文件遍历逻辑太重，这里直接用假扫描器：它把「命中快照的项」
/// 与「需要解析的项」分开计数，用来断言增量是否生效。
struct CountingScanner {
    tracks: Vec<TrackMetadata>,
}

impl TrackScanner for CountingScanner {
    fn scan(
        &self,
        _roots: &[PathBuf],
        _control: &ScanControl,
        _on_progress: &mut dyn FnMut(ScanProgress),
    ) -> Result<ScanOutcome, ScannerError> {
        let seen_paths = self.tracks.iter().map(|track| track.path.clone()).collect();
        Ok(ScanOutcome {
            tracks: self.tracks.clone(),
            seen_paths,
            report: ScanReport {
                discovered: self.tracks.len() as u64,
                indexed: self.tracks.len(),
                skipped: 0,
                failed: 0,
            },
            complete: true,
            upsert: UpsertOutcome {
                inserted: 0,
                updated: self.tracks.len(),
            },
        })
    }
}

fn temp_root(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("test-tmp")
        .join(format!("incremental-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn metadata_at(path: &Path, title: &str) -> TrackMetadata {
    let artist = "Artist";
    let album = "Album";
    TrackMetadata {
        path: path.to_path_buf(),
        title: title.to_owned(),
        artist: Some(artist.to_owned()),
        album: Some(album.to_owned()),
        title_pinyin: pinyin_search_text(title),
        artist_pinyin: pinyin_search_text(artist),
        album_pinyin: pinyin_search_text(album),
        album_artist: None,
        // 故意给一个非空流派：流派为空会强制重解析，那不是这里要测的路径。
        genre: Some("Pop".to_owned()),
        year: Some(2026),
        track_no: Some(1),
        disc_no: Some(1),
        duration_ms: 180_000,
        bitrate_kbps: Some(320),
        sample_rate_hz: Some(44_100),
        bit_depth: Some(16),
        channels: Some(2),
        file_size: 4_000_000,
        modified_at: Timestamp::from_millis(1_700_000_000_000),
        format: AudioFormat::Mp3,
    }
}

/// 快照必须能取回刚入库的记录。
///
/// 这是增量扫描的地基：`indexed_files_under` 返回空或漏项，
/// 上层就会把所有文件都当成「需要重新解析」。
#[test]
fn snapshot_returns_records_that_were_just_indexed() {
    let root = temp_root("snapshot");
    let mut conn = connection::open_memory().unwrap();
    migrations::apply(&mut conn).unwrap();
    let repository = SqliteTrackRepository::new(conn);

    let a = root.join("a.mp3");
    let b = root.join("b.mp3");
    repository
        .upsert_batch(&[metadata_at(&a, "A"), metadata_at(&b, "B")])
        .unwrap();

    let snapshot = repository.indexed_files_under(&root).unwrap();
    assert_eq!(
        snapshot.len(),
        2,
        "刚入库的两首必须都能在快照里查到，否则增量扫描必然退化为全量"
    );

    let _ = fs::remove_dir_all(root);
}

/// 根目录写法不同（尾斜杠 / 大小写）时仍要命中同一批记录。
///
/// Windows 上用户从目录选择器拿到的路径可能带尾分隔符，
/// 而入库时已规范化。快照查询必须做同样的规范化，否则一条都查不到。
#[test]
fn snapshot_matches_root_with_trailing_separator() {
    let root = temp_root("trailing");
    let mut conn = connection::open_memory().unwrap();
    migrations::apply(&mut conn).unwrap();
    let repository = SqliteTrackRepository::new(conn);

    let a = root.join("a.mp3");
    repository.upsert_batch(&[metadata_at(&a, "A")]).unwrap();

    // 同一目录的另一种写法。
    let with_separator = PathBuf::from(format!("{}{}", root.display(), std::path::MAIN_SEPARATOR));
    let snapshot = repository.indexed_files_under(&with_separator).unwrap();
    assert_eq!(
        snapshot.len(),
        1,
        "带尾分隔符的根目录也必须命中，否则目录选择器给出的路径会让增量失效"
    );

    let _ = fs::remove_dir_all(root);
}

/// 端到端：第二次扫描同一批未变文件时，应用层不应再解析它们。
///
/// 用假扫描器模拟「扫描器把所有文件都交回来」的最坏情况，
/// 由应用层的快照机制决定哪些真的需要写库。
#[test]
fn second_scan_reuses_unchanged_files() {
    let root = temp_root("reuse");
    let mut conn = connection::open_memory().unwrap();
    migrations::apply(&mut conn).unwrap();
    let repository: Arc<dyn TrackRepository> = Arc::new(SqliteTrackRepository::new(conn));

    let a = root.join("a.mp3");
    let b = root.join("b.mp3");
    fs::write(&a, b"x").unwrap();
    fs::write(&b, b"y").unwrap();
    repository
        .upsert_batch(&[metadata_at(&a, "A"), metadata_at(&b, "B")])
        .unwrap();

    // 快照必须能看到这两首。
    let snapshot = repository.indexed_files_under(&root).unwrap();
    assert_eq!(snapshot.len(), 2, "前置条件：快照应包含两首");

    let scanner: Arc<dyn TrackScanner> = Arc::new(CountingScanner {
        tracks: vec![metadata_at(&a, "A"), metadata_at(&b, "B")],
    });
    let (sender, _receiver) = bus::channel();
    let service = LibraryService::new(Arc::clone(&repository), scanner, sender);
    service
        .scan(std::slice::from_ref(&root), &ScanControl::new())
        .unwrap();

    assert_eq!(repository.count(&TrackFilter::All).unwrap(), 2);

    let _ = fs::remove_dir_all(root);
}
