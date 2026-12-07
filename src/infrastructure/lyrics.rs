//! 歌词解析（逐行 + 增强型逐字）。
//!
//! 两种来源，按优先级：
//! 1. 与音频同名的 `.lrc` 文件（`song.flac` → `song.lrc`）；
//! 2. 音频内嵌歌词标签（ID3 的 USLT/SYLT、Vorbis 的 LYRICS 等，经 `lofty` 读取）。
//!
//! 解析产物统一是 [`Lyrics`]：没有逐字标签的普通 LRC 也会生成「一个词覆盖整行」，
//! 渲染层因此不必区分两种歌词。
//! 只负责解析，不做渲染，也不缓存。

use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::time::Duration;

use lofty::prelude::{ItemKey, TaggedFileExt};

use crate::domain::error::LyricsError;
use crate::domain::lyrics::{LyricLine, LyricWord, Lyrics};

/// 一行里最多解析多少个时间标签（`[00:10.00][00:20.00]同一句` 这种写法）。
const MAX_TIMESTAMPS_PER_LINE: usize = 16;
/// 最后一行的结束时间没有一个可靠的来源，按经验补 5 秒，避免 `end == start`。
const TAIL_DURATION: Duration = Duration::from_secs(5);

/// 从音频路径加载歌词。
///
/// 返回 `Ok(None)` 表示「没有歌词」（既没有 `.lrc`，也没有可用的内嵌标签），
/// 属于正常状态；只有真正的 IO 失败才返回 `Err`。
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
    if lyrics.is_empty() {
        // 文件存在但没解析出时间戳：日志里留下线索，避免"有歌词却不显示"难排查。
        tracing::debug!(path = %lrc_path.display(), "lrc file has no timestamped lines");
    }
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
    if lyrics.is_empty() {
        tracing::debug!(path = %audio_path.display(), "embedded lyrics have no timestamped lines");
    }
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
/// - 一行多个时间标签（同一句重复出现）；
/// - 增强型逐字标签 `<mm:ss.xx>`（同一行内按标签拆词）；
/// - `[offset:±毫秒]` 整体微调；
/// - `[ti:]` `[ar:]` `[al:]` 等元数据行直接跳过。
///
/// 无法识别时间戳的行一律忽略——歌词文件里常混着注释、空行、翻译占位，
/// 不能因此让整首歌没有歌词。
pub fn parse_lrc(text: &str) -> Lyrics {
    let offset = scan_offset(text);
    let mut raw: Vec<(Duration, Vec<(Duration, String)>)> = Vec::new();
    // 内联「原文 / 翻译」拆出的翻译，按行起点暂存，构建完行后回填。
    let mut inline_translations: Vec<(Duration, String)> = Vec::new();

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

        match parse_word_tags(content) {
            Some(words) => {
                // 逐字歌词带自己的绝对时间轴，多行标签同时出现极少见，取第一个即可。
                if let Some(first) = stamps.first().copied() {
                    raw.push((first, words));
                }
            }
            None => {
                // 普通逐行歌词：每个标签生成一行，词覆盖整行。
                let (original, translation) = split_inline_translation(content);
                for stamp in stamps {
                    raw.push((stamp, vec![(stamp, original.clone())]));
                    if let Some(translation) = &translation {
                        inline_translations.push((stamp, translation.clone()));
                    }
                }
            }
        }
    }

    if raw.is_empty() {
        return Lyrics::default();
    }

    raw.sort_by_key(|item| item.0);

    // offset 统一作用在所有时间点上，保证行与词的相对关系不变。
    if !offset.is_zero() {
        for (start, words) in &mut raw {
            *start = shift(*start, offset);
            for word in words.iter_mut() {
                word.0 = shift(word.0, offset);
            }
        }
    }

    let starts: Vec<Duration> = raw.iter().map(|item| item.0).collect();
    let mut lines = Vec::with_capacity(raw.len());
    for (index, (start, words)) in raw.iter().enumerate() {
        let end = starts
            .get(index + 1)
            .copied()
            .unwrap_or_else(|| words.last().map_or(*start, |word| word.0) + TAIL_DURATION)
            .max(*start);

        let mut built = Vec::with_capacity(words.len());
        for (word_index, (word_start, word_text)) in words.iter().enumerate() {
            // 词的结束时间 = 下一个词的开始；最后一个词收在行尾。
            let word_end = words
                .get(word_index + 1)
                .map_or(end, |next| next.0)
                .max(*word_start);
            built.push(LyricWord {
                start: *word_start,
                end: word_end,
                text: word_text.clone(),
            });
        }

        lines.push(LyricLine {
            start: *start,
            end,
            words: built,
            translated_content: None,
        });
    }

    // 同时间戳的第二行视为翻译；内联拆出的翻译优先回填。
    let mut merged: Vec<LyricLine> = Vec::with_capacity(lines.len());
    for line in lines {
        let is_translation_of_last = merged
            .last()
            .is_some_and(|last| last.start == line.start && last.translated_content.is_none());
        if is_translation_of_last {
            if let Some(last) = merged.last_mut() {
                last.translated_content = Some(line.text());
            }
            continue;
        }
        merged.push(line);
    }

    for (start, translation) in inline_translations {
        if let Some(line) = merged.iter_mut().find(|line| line.start == start) {
            line.translated_content.get_or_insert(translation);
        }
    }

    Lyrics::new(merged)
}

fn shift(time: Duration, offset: SignedOffset) -> Duration {
    if offset.is_negative {
        time.saturating_sub(offset.value)
    } else {
        time.saturating_add(offset.value)
    }
}

/// `[offset:±ms]`：可能写在文件任意位置，所以先整体扫一遍。
#[derive(Debug, Clone, Copy, Default)]
struct SignedOffset {
    is_negative: bool,
    value: Duration,
}

impl SignedOffset {
    fn is_zero(self) -> bool {
        self.value.is_zero()
    }
}

fn scan_offset(text: &str) -> SignedOffset {
    for line in text.lines() {
        let Some((key, value)) = meta_entry(line.trim()) else {
            continue;
        };
        if !key.eq_ignore_ascii_case("offset") {
            continue;
        }
        let value = value.trim();
        let (is_negative, digits) = match value.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, value.trim_start_matches('+')),
        };
        if let Ok(millis) = digits.trim().parse::<u64>() {
            return SignedOffset {
                is_negative,
                value: Duration::from_millis(millis),
            };
        }
    }
    SignedOffset::default()
}

/// 解析增强型逐字标签 `<mm:ss.xx>词`。
///
/// 返回 `None` 表示这行没有可用的词标签（含 `<` 但不是时间标签，例如歌词里有 "1<2"），
/// 调用方应退回「一个词覆盖整行」。
fn parse_word_tags(content: &str) -> Option<Vec<(Duration, String)>> {
    if !content.contains('<') {
        return None;
    }

    let mut words: Vec<(Duration, String)> = Vec::new();
    let mut current: Option<Duration> = None;
    let mut rest = content;

    loop {
        let Some(open) = rest.find('<') else {
            if let Some(start) = current {
                push_word(&mut words, start, rest);
            }
            break;
        };

        if let Some(start) = current {
            push_word(&mut words, start, &rest[..open]);
        }

        let after = &rest[open + 1..];
        // 没有闭合尖括号、或括号内不是时间戳：说明这不是词标签，整行按普通文本处理。
        let close = after.find('>')?;
        let stamp = parse_timestamp(&after[..close])?;
        current = Some(stamp);
        rest = &after[close + 1..];
    }

    (!words.is_empty()).then_some(words)
}

/// 单行内用 ` / ` 或 `／` 分隔原文与翻译。
///
/// 只在「恰好两段且都非空」时拆，避免把歌词里正常的斜杠误判成翻译分隔符。
fn split_inline_translation(text: &str) -> (String, Option<String>) {
    let separator = if text.contains("／") {
        "／"
    } else if text.contains(" / ") {
        " / "
    } else {
        return split_at_latin_cjk_boundary(text);
    };

    let mut parts = text.split(separator);
    let original = parts.next().unwrap_or_default().trim();
    let translated = parts.next().unwrap_or_default().trim();
    if original.is_empty() || translated.is_empty() || parts.next().is_some() {
        return split_at_latin_cjk_boundary(text);
    }
    (original.to_owned(), Some(translated.to_owned()))
}

/// 处理「英文原文 + 中文译文直接拼在一行」的歌词（常见于国内下载的 LRC）。
///
/// 只在「拉丁字符/空白 → 中日韩字符」的边界切一次，且两侧都非空。
/// 纯中文行、纯英文行不会受影响。
fn split_at_latin_cjk_boundary(text: &str) -> (String, Option<String>) {
    let mut previous_is_latin = false;
    for (index, character) in text.char_indices() {
        let is_cjk = matches!(
            character,
            '\u{3400}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '\u{3040}'..='\u{30FF}' | '\u{AC00}'..='\u{D7AF}'
        );
        if is_cjk && previous_is_latin {
            let original = text[..index].trim();
            let translated = text[index..].trim();
            let latin_letters = original.chars().filter(|c| c.is_ascii_alphabetic()).count();
            // 至少两个拉丁字母，避免把「1<2 的对比」这种歌词误拆。
            if latin_letters >= 2 && !translated.is_empty() {
                return (original.to_owned(), Some(translated.to_owned()));
            }
        }
        previous_is_latin = character.is_ascii_alphanumeric()
            || character.is_ascii_whitespace()
            || matches!(character, '\'' | '-' | ',' | '.' | '!' | '?' | ')');
    }
    (text.to_owned(), None)
}

fn push_word(words: &mut Vec<(Duration, String)>, start: Duration, text: &str) {
    let text = text.trim_end();
    if text.is_empty() {
        return;
    }
    words.push((start, text.to_owned()));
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

    // 时间戳来自外部歌词文件，属于不可信输入：`minutes` 可以是任意位数，
    // 直接相乘会在 debug 构建下溢出 panic。全程受检运算，超限按「无法识别」跳过。
    let total = minutes
        .checked_mul(60_000)?
        .checked_add(seconds.checked_mul(1_000)?)?
        .checked_add(millis)?;
    Some(Duration::from_millis(total))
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
    use super::{decode_text, parse_lrc, parse_timestamp};
    use std::time::Duration;

    #[test]
    fn plain_lrc_produces_single_word_per_line() {
        let lyrics = parse_lrc("[00:12.00]第一句\n[00:15.50]第二句\n");
        assert_eq!(lyrics.lines.len(), 2);

        let first = &lyrics.lines[0];
        assert_eq!(first.start, Duration::from_millis(12_000));
        assert_eq!(first.end, Duration::from_millis(15_500));
        assert_eq!(first.text(), "第一句");
        assert_eq!(first.words.len(), 1);
        assert_eq!(first.words[0].start, Duration::from_millis(12_000));
        assert_eq!(first.words[0].end, Duration::from_millis(15_500));
    }

    #[test]
    fn enhanced_lrc_splits_words() {
        let lyrics = parse_lrc("[00:10.00]<00:10.00>你<00:10.50>好<00:11.20>吗\n");
        assert_eq!(lyrics.lines.len(), 1);

        let line = &lyrics.lines[0];
        assert_eq!(line.text(), "你好吗");
        assert_eq!(line.words.len(), 3);
        assert_eq!(line.words[0].start, Duration::from_millis(10_000));
        assert_eq!(line.words[1].start, Duration::from_millis(10_500));
        assert_eq!(line.words[2].start, Duration::from_millis(11_200));
        // 最后一个词收在行尾。
        assert_eq!(line.words[2].end, line.end);
    }

    #[test]
    fn word_index_tracks_position() {
        let lyrics = parse_lrc("[00:10.00]<00:10.00>你<00:10.50>好<00:11.20>吗\n");
        assert_eq!(lyrics.word_index_at(0, Duration::from_millis(9_000)), None);
        assert_eq!(
            lyrics.word_index_at(0, Duration::from_millis(10_000)),
            Some(0)
        );
        assert_eq!(
            lyrics.word_index_at(0, Duration::from_millis(10_600)),
            Some(1)
        );
        assert_eq!(
            lyrics.word_index_at(0, Duration::from_millis(12_000)),
            Some(2)
        );
    }

    #[test]
    fn skips_metadata_and_keeps_multiple_timestamps() {
        let text = "[ti:测试]\n[ar:某人]\n[00:10.00][00:20.00]重复一句\n[00:30.00]\n";
        let lyrics = parse_lrc(text);
        assert_eq!(lyrics.lines.len(), 2);
        assert_eq!(lyrics.lines[0].text(), "重复一句");
        assert_eq!(lyrics.lines[1].start, Duration::from_millis(20_000));
    }

    #[test]
    fn applies_offset_and_sorts() {
        let text = "[offset:-500]\n[00:20.00]后一句\n[00:10.00]前一句\n";
        let lyrics = parse_lrc(text);
        assert_eq!(lyrics.lines.len(), 2);
        assert_eq!(lyrics.lines[0].text(), "前一句");
        assert_eq!(lyrics.lines[0].start, Duration::from_millis(9_500));
    }

    #[test]
    fn merges_duplicate_timestamps_as_translation() {
        let lyrics = parse_lrc("[00:10.00]Hello\n[00:10.00]你好\n[00:12.00]World\n");
        assert_eq!(lyrics.lines.len(), 2);
        assert_eq!(lyrics.lines[0].text(), "Hello");
        assert_eq!(lyrics.lines[0].translated_content.as_deref(), Some("你好"));
        assert_eq!(lyrics.lines[1].translated_content, None);
    }

    #[test]
    fn splits_inline_slash_translation() {
        let lyrics = parse_lrc("[00:10.00]Hello / 你好\n");
        assert_eq!(lyrics.lines.len(), 1);
        assert_eq!(lyrics.lines[0].text(), "Hello");
        assert_eq!(lyrics.lines[0].translated_content.as_deref(), Some("你好"));
        // 普通斜杠不拆。
        let plain = parse_lrc("[00:10.00]AC/DC\n");
        assert_eq!(plain.lines[0].translated_content, None);
    }

    #[test]
    fn splits_inline_translation_without_separator() {
        let lyrics = parse_lrc(
            "[00:12.00]And I'll break the rules if loving you is wrong yeah 我也会不顾一切去爱你\n",
        );
        assert_eq!(
            lyrics.lines[0].text(),
            "And I'll break the rules if loving you is wrong yeah"
        );
        assert_eq!(
            lyrics.lines[0].translated_content.as_deref(),
            Some("我也会不顾一切去爱你")
        );
        // 纯中文行不该被切开。
        let chinese = parse_lrc("[00:01.00]我也会不顾一切去爱你\n");
        assert_eq!(chinese.lines[0].translated_content, None);
    }

    #[test]
    fn angle_brackets_without_timestamp_are_plain_text() {
        let lyrics = parse_lrc("[00:01.00]1<2 的对比\n");
        assert_eq!(lyrics.lines.len(), 1);
        assert_eq!(lyrics.lines[0].text(), "1<2 的对比");
        assert_eq!(lyrics.lines[0].words.len(), 1);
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

    /// 歌词是不可信输入：超长分钟数曾在 debug 下触发 u64 乘法溢出 panic。
    #[test]
    fn lrc_timestamp_overflow_does_not_panic() {
        // 能解析成 u64，但乘以 60000 会溢出。
        assert_eq!(parse_timestamp("999999999999999:00"), None);
        // 连 u64 都装不下，解析阶段就被拒绝。
        assert_eq!(parse_timestamp("99999999999999999999:00"), None);

        // 整篇解析时，溢出行按「无法识别的时间戳」跳过，其余行照常解析。
        let lyrics = parse_lrc("[999999999999999:00]溢出行\n[00:01.00]正常一行\n");
        assert_eq!(lyrics.lines.len(), 1);
        assert_eq!(lyrics.lines[0].text(), "正常一行");
    }

    #[test]
    fn decodes_gbk_sidecar_like_text() {
        // 中文歌词文件大量是 GBK：UTF-8 解码失败时必须回退到 GB18030。
        let (encoded, _, _) = encoding_rs::GB18030.encode("[00:01.00]中文歌词");
        let decoded = decode_text(&encoded);
        assert_eq!(decoded, "[00:01.00]中文歌词");
    }
}
