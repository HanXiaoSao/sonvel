//! 歌词数据模型（支持逐行与逐字）。
//!
//! 两层时间轴：
//! - `LyricLine` 覆盖一段时间区间，`start` / `end` 决定「当前是哪一行」；
//! - `LyricWord` 是行内切片，逐字模式用它决定「唱到哪个字」。
//!
//! 纯逐行歌词也统一转成「一个 word 覆盖整行」，渲染层因此只需要处理一种结构。
//! 本层不碰文件格式与 UI 类型。

use std::time::Duration;

/// 行内一个词（逐字模式下通常是单个字或词组）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LyricWord {
    pub start: Duration,
    pub end: Duration,
    pub text: String,
}

/// 一行歌词。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LyricLine {
    pub start: Duration,
    /// 行结束时间：下一行的开始；最后一行由解析器按经验补足。
    pub end: Duration,
    pub words: Vec<LyricWord>,
    /// 翻译文本（双语歌词）；`None` 表示这行没有翻译。
    pub translated_content: Option<String>,
}

impl LyricLine {
    /// 整行文本，供逐行模式与朗读使用。
    pub fn text(&self) -> String {
        let mut text = String::new();
        for word in &self.words {
            text.push_str(&word.text);
        }
        text
    }
}

/// 一首歌的完整歌词，按 `start` 升序。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lyrics {
    pub lines: Vec<LyricLine>,
}

impl Lyrics {
    pub fn new(lines: Vec<LyricLine>) -> Self {
        Self { lines }
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// 当前行下标：最后一个 `start <= position` 的行。
    pub fn index_at(&self, position: Duration) -> Option<usize> {
        self.lines
            .partition_point(|line| line.start <= position)
            .checked_sub(1)
    }

    /// 行内当前词下标：最后一个 `start <= position` 的词。
    ///
    /// 只比较 `start` 而不是 `start..end` 区间，是为了让「已经唱到但还没唱完」
    /// 的词保持高亮，避免进度回调抖动时来回闪。
    pub fn word_index_at(&self, line_index: usize, position: Duration) -> Option<usize> {
        let line = self.lines.get(line_index)?;
        line.words
            .partition_point(|word| word.start <= position)
            .checked_sub(1)
    }
}
