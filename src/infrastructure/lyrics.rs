//! 歌词解析。
//!
//! 两种来源，按优先级：
//! 1. 与音频同名的 `.lrc` 文件（`song.flac` → `song.lrc`）；
//! 2. 音频内嵌歌词标签（ID3 的 USLT/SYLT、Vorbis 的 LYRICS 等，经 `lofty` 读取）。
//!
//! 只负责「解析出时间轴歌词」，不做渲染，也不缓存。

use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::time::Duration;

use lofty::prelude::{ItemKey, TaggedFileExt};

use crate::domain::error::LyricsError;
use crate::domain::lyrics::{LyricLine, Lyrics};

/// 一行里最多解析多少个时间标签（`[00:10.00][00:20.00]同一句` 这种写法）。
const MAX_TIMESTAMPS_PER_LINE: usize = 16;

/// 从音频路径加载歌词。
///
/// 返回 `Ok(None)` 表示「没有歌词」（既没有 `.lrc`，也没有可用的内嵌标签），
/// 这属于正常状态，不是错误；只有真正的 IO 失败才会返回 `Err`。
pub fn load_lyrics(audio_path: &Path) -> Result<Option<Lyrics>, LyricsError> {
    if let Some(lyrics) = load_sidecar_lrc(audio_path)? {
        return Ok(Some(lyrics));
    }
    load_embedded_lyrics(audio_path)
}

/// 读取同名 `.lrc`；文件不存在返回 `Ok(None)`。
fn load_sidecar_lrc(audio_path: &Path) -> Result<Option<Lyrics>, LyricsError> {
    let lrc_path = audio_path.with_extension("lrc");
    let bytes = match fs::read(&lrc_path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(LyricsError::Io(error)),
    };

    let lyrics = parse_lrc(&decode_text(&bytes));
    Ok((!lyrics.is_empty()).then_some(lyrics))
}

/// 读取音频文件里的内嵌歌词。
///
/// 标签读不出来（文件损坏、格式不支持）不算错误：歌词是增值信息，
/// 不应该让调用方以为整个曲目有问题。
fn load_embedded_lyrics(audio_path: &Path) -> Result<Option<Lyrics>, LyricsError> {
    let tagged = match lofty::read_from_path(audio_path) {
        Ok(tagged) => tagged,
        Err(error) => {
            tracing::debug!(path = %audio_path.display(), error = %error, "cannot read audio tags for lyrics");
            return Ok(None);
        }
    };

    let mut text = tagged
        .primary_tag()
        .and_then(|tag| tag.get_string(ItemKey::Lyrics));
    if text.is_none() {
        text = tagged
            .tags()
            .iter()
            .find_map(|tag| tag.get_string(ItemKey::Lyrics))
            .or_else(|| {
                tagged
                    .tags()
                    .iter()
                    .find_map(|tag| tag.get_string(ItemKey::UnsyncLyrics))
            });
    }

    let Some(text) = text else {
        return Ok(None);
    };
    let lyrics = parse_lrc(text);
    Ok((!lyrics.is_empty()).then_some(lyrics))
}

/// 解码文本：优先 UTF-8，失败再按 GB18030（GBK/GB2312 的超集）解。
///
/// 中文歌词文件大量是 GBK 编码，只按 UTF-8 读会整篇乱码。
fn decode_text(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.trim_start_matches('\u{feff}').to_owned();
    }
    let (text, _, _) = encoding_rs::GB18030.decode(bytes);
    text.trim_start_matches('\u{feff}').to_owned()
}

/// 解析 LRC 文本。
///
/// 支持：
/// - `[mm:ss]` / `[mm:ss.x]` / `[mm:ss.xx]` / `[mm:ss.xxx]`，也接受 `[mm:ss:xx]`；
/// - 一行多个时间标签（同一句歌词重复出现）；
/// - `[offset:±毫秒]` 整体微调；
/// - `[ti:]` `[ar:]` `[al:]` 等元数据行直接跳过。
///
/// 无法识别时间戳的行一律忽略——歌词文件里混着注释、空行、翻译占位很常见，
/// 不能因此让整首歌没有歌词。
pub fn parse_lrc(text: &str) -> Lyrics {
    let mut raw_lines: Vec<(Duration, String)> = Vec::new();
    let mut offset = Duration::ZERO;
    let mut has_negative_offset = false;

    // 先扫一遍取 offset：它可能写在文件任意位置，若边解析边应用，
    // 写在后面的 offset 就影响不到前面的行。
    for line in text.lines() {
        if let Some((key, value)) = meta_entry(line.trim())
            && key.eq_ignore_ascii_case("offset")
        {
            let trimmed = value.trim();
            let (negative, digits) = match trimmed.strip_prefix('-') {
                Some(rest) => (true, rest),
                None => (false, trimmed.trim_start_matches('+')),
            };
            if let Ok(millis) = digits.trim().parse::<u64>() {
                offset = Duration::from_millis(millis);
                has_negative_offset = negative;
            }
        }
    }

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }

        let mut rest = line;
        let mut stamps: Vec<Duration> = Vec::new();
        while stamps.len() < MAX_TIMESTAMPS_PER_LINE {
            let Some((stamp, tail)) = take_timestamp(rest) else {
                break;
            };
            stamps.push(stamp);
            rest = tail;
        }
        if stamps.is_empty() {
            // 元数据行或普通文本：跳过。
            continue;
        }

        let content = rest.trim();
        if content.is_empty() {
            continue;
        }

        for stamp in stamps {
            let timestamp = if has_negative_offset {
                stamp.saturating_sub(offset)
            } else {
                stamp.saturating_add(offset)
            };
            raw_lines.push((timestamp, content.to_owned()));
        }
    }

    // 稳定排序：同一时间戳的多行保持文件里的先后顺序。
    raw_lines.sort_by_key(|line| line.0);
    Lyrics::new(
        raw_lines
            .into_iter()
            .map(|(timestamp, content)| LyricLine { timestamp, content })
            .collect(),
    )
}

/// 取出行首的时间标签，返回 (时间戳, 剩余文本)。
fn take_timestamp(input: &str) -> Option<(Duration, &str)> {
    let rest = input.strip_prefix('[')?;
    let end = rest.find(']')?;
    let stamp = parse_timestamp(&rest[..end])?;
    Some((stamp, &rest[end + 1..]))
}

/// 解析 `mm:ss[.xx]` / `mm:ss:xx`。
fn parse_timestamp(inner: &str) -> Option<Duration> {
    let (minutes, tail) = inner.split_once(':')?;
    let minutes: u64 = minutes.trim().parse().ok()?;

    let mut parts = tail.split(['.', ':']);
    let seconds: u64 = parts.next()?.trim().parse().ok()?;
    let millis = match parts.next() {
        None => 0,
        Some(frac) => {
            let digits: String = frac.chars().filter(char::is_ascii_digit).take(3).collect();
            if digits.is_empty() {
                return None;
            }
            let value: u64 = digits.parse().ok()?;
            match digits.len() {
                1 => value * 100,
                2 => value * 10,
                _ => value,
            }
        }
    };

    if seconds >= 60 {
        return None;
    }
    Some(Duration::from_millis(
        minutes * 60_000 + seconds * 1_000 + millis,
    ))
}

/// 识别 `[key:value]` 形式的元数据行。
fn meta_entry(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix('[')?;
    let end = rest.find(']')?;
    let (key, value) = rest[..end].split_once(':')?;
    if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    Some((key, value))
}

#[cfg(test)]
mod tests {
    use super::{parse_lrc, parse_timestamp};
    use std::time::Duration;

    #[test]
    fn parses_simple_lrc() {
        let lyrics = parse_lrc("[00:12.00]第一句\n[00:15.50]第二句\n");
        assert_eq!(lyrics.lines.len(), 2);
        assert_eq!(lyrics.lines[0].timestamp, Duration::from_millis(12_000));
        assert_eq!(lyrics.lines[0].content, "第一句");
        assert_eq!(lyrics.lines[1].timestamp, Duration::from_millis(15_500));
    }

    #[test]
    fn skips_metadata_and_keeps_multiple_timestamps() {
        let text = "[ti:测试]\n[ar:某人]\n[00:10.00][00:20.00]重复一句\n[00:30.00]\n";
        let lyrics = parse_lrc(text);
        assert_eq!(lyrics.lines.len(), 2);
        assert_eq!(lyrics.lines[0].content, "重复一句");
        assert_eq!(lyrics.lines[1].timestamp, Duration::from_millis(20_000));
    }

    #[test]
    fn applies_offset_and_sorts() {
        let text = "[offset:-500]\n[00:20.00]后一句\n[00:10.00]前一句\n";
        let lyrics = parse_lrc(text);
        assert_eq!(lyrics.lines.len(), 2);
        assert_eq!(lyrics.lines[0].content, "前一句");
        assert_eq!(lyrics.lines[0].timestamp, Duration::from_millis(9_500));
    }

    #[test]
    fn parses_timestamp_variants() {
        assert_eq!(parse_timestamp("00:05"), Some(Duration::from_secs(5)));
        assert_eq!(
            parse_timestamp("01:05.5"),
            Some(Duration::from_millis(65_500))
        );
        assert_eq!(
            parse_timestamp("01:05:25"),
            Some(Duration::from_millis(65_250))
        );
        assert_eq!(parse_timestamp("aa:bb"), None);
    }

    #[test]
    fn decodes_gbk_sidecar_like_text() {
        // 中文歌词文件大量是 GBK：UTF-8 解码失败时必须回退到 GB18030。
        let (encoded, _, _) = encoding_rs::GB18030.encode("[00:01.00]中文歌词");
        let decoded = super::decode_text(&encoded);
        assert_eq!(decoded, "[00:01.00]中文歌词");
    }

    #[test]
    fn index_at_matches_current_line() {
        let lyrics = parse_lrc("[00:10.00]甲\n[00:20.00]乙\n");
        assert_eq!(lyrics.index_at(Duration::from_secs(5)), None);
        assert_eq!(lyrics.index_at(Duration::from_secs(10)), Some(0));
        assert_eq!(lyrics.index_at(Duration::from_secs(19)), Some(0));
        assert_eq!(lyrics.index_at(Duration::from_secs(20)), Some(1));
    }
}
