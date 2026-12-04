//! 端到端：扫描 → 入库 → 事件上报。
//!
//! 用假扫描器避开真实文件系统，只验证应用层编排与仓储协作是否正确。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use sonvel::application::LibraryService;
use sonvel::base::bus::{self, AppEvent};
use sonvel::base::time::Timestamp;
use sonvel::domain::audio_format::AudioFormat;
use sonvel::domain::error::ScannerError;
use sonvel::domain::ports::{
    ScanControl, ScanOutcome, ScanProgress, ScanReport, TrackRepository, TrackScanner,
};
use sonvel::domain::track::{TrackFilter, TrackMetadata};
use sonvel::infrastructure::db::{connection, migrations, track_repo::SqliteTrackRepository};
use sonvel::infrastructure::scanner::tag_reader::pinyin_search_text;

struct FakeScanner {
    tracks: Vec<TrackMetadata>,
}

impl TrackScanner for FakeScanner {
    fn scan(
        &self,
        _roots: &[PathBuf],
        _control: &ScanControl,
        on_progress: &mut dyn FnMut(ScanProgress),
    ) -> Result<ScanOutcome, ScannerError> {
        let discovered = self.tracks.len() as u64;
        let seen_paths: HashSet<_> = self.tracks.iter().map(|track| track.path.clone()).collect();
        on_progress(ScanProgress {
            discovered,
            processed: discovered,
        });
        Ok(ScanOutcome {
            tracks: self.tracks.clone(),
            seen_paths,
            report: ScanReport {
                discovered,
                indexed: self.tracks.len(),
                skipped: 0,
                failed: 0,
            },
        })
    }
}

fn track(path: &str, title: &str, format: AudioFormat) -> TrackMetadata {
    let artist = "Artist";
    let album = "Album";
    TrackMetadata {
        path: PathBuf::from(path),
        title: title.to_owned(),
        artist: Some(artist.to_owned()),
        album: Some(album.to_owned()),
        title_pinyin: pinyin_search_text(title),
        artist_pinyin: pinyin_search_text(artist),
        album_pinyin: pinyin_search_text(album),
        album_artist: None,
        genre: None,
        year: Some(2026),
        track_no: Some(1),
        disc_no: Some(1),
        duration_ms: 180_000,
        bitrate_kbps: Some(320),
        sample_rate_hz: Some(44_100),
        channels: Some(2),
        file_size: 4_000_000,
        modified_at: Timestamp::from_millis(1_700_000_000_000),
        format,
    }
}

#[test]
fn scan_indexes_tracks_and_emits_events() {
    let mut conn = connection::open_memory().unwrap();
    migrations::apply(&mut conn).unwrap();
    let repository: Arc<dyn TrackRepository> = Arc::new(SqliteTrackRepository::new(conn));

    let scanner: Arc<dyn TrackScanner> = Arc::new(FakeScanner {
        tracks: vec![
            track("C:/music/a.mp3", "A", AudioFormat::Mp3),
            track("C:/music/b.flac", "B", AudioFormat::Flac),
        ],
    });
    let (sender, receiver) = bus::channel();
    let service = LibraryService::new(Arc::clone(&repository), scanner, sender);

    let report = service
        .scan(
            std::slice::from_ref(&PathBuf::from("C:/music")),
            &ScanControl::new(),
        )
        .unwrap();
    assert_eq!(report.indexed, 2);
    assert_eq!(service.total().unwrap(), 2);

    let events: Vec<AppEvent> = receiver.try_iter().collect();
    assert!(
        events
            .iter()
            .any(|event| matches!(event, AppEvent::ScanStarted { .. }))
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, AppEvent::ScanProgress { .. }))
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, AppEvent::ScanFinished { .. }))
    );
    assert!(matches!(
        events.last(),
        Some(AppEvent::LibraryChanged { total: 2 })
    ));

    // 同一批文件再扫一次：更新而非重复插入。
    service
        .scan(
            std::slice::from_ref(&PathBuf::from("C:/music")),
            &ScanControl::new(),
        )
        .unwrap();
    assert_eq!(repository.count(&TrackFilter::All).unwrap(), 2);
}
