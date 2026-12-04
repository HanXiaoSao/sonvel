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

pub mod tag_reader;

use std::collections::HashSet;
use std::path::PathBuf;

use walkdir::WalkDir;

use crate::base::bus::Throttled;
use crate::domain::audio_format::AudioFormat;
use crate::domain::error::ScannerError;
use crate::domain::ports::{ScanControl, ScanOutcome, ScanProgress, ScanReport, TrackScanner};

/// 每处理多少个音频文件上报一次进度。
const PROGRESS_INTERVAL: u64 = 64;

/// 不支持深层符号链接与隐藏目录，避免绕回环和扫到系统缓存。
pub struct FsTrackScanner;

impl TrackScanner for FsTrackScanner {
    fn scan(
        &self,
        roots: &[PathBuf],
        control: &ScanControl,
        on_progress: &mut dyn FnMut(ScanProgress),
    ) -> Result<ScanOutcome, ScannerError> {
        let mut outcome = ScanOutcome::default();
        let mut report = ScanReport::default();
        let mut progress_throttle = Throttled::new(100);
        let mut seen_paths = HashSet::new();
        // 保守假设：只要有一个根目录或目录条目无法确认，就不允许后续清理。
        let mut complete = true;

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
                match tag_reader::read_track(path, format) {
                    Ok(track) => {
                        outcome.tracks.push(track);
                        report.indexed += 1;
                    }
                    Err(error) => {
                        report.failed += 1;
                        tracing::debug!(path = %path.display(), error = %error, "track metadata rejected");
                    }
                }

                if report.discovered % PROGRESS_INTERVAL == 0 && progress_throttle.try_send() {
                    on_progress(ScanProgress {
                        discovered: report.discovered,
                        processed: (report.indexed + report.failed) as u64,
                    });
                }
            }
        }

        outcome.report = report;
        outcome.seen_paths = seen_paths;
        outcome.complete = complete;
        Ok(outcome)
    }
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
}
