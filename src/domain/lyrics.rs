//! 歌词数据模型。
//!
//! 只有「带时间轴的歌词行」这一种形态：UI 负责按播放位置取行与滚动，
//! 解析（LRC 文件 / 音频内嵌标签）属于基础设施层，本层不碰文件与标签格式。

use std::time::Duration;

/// 一行歌词：时间戳 + 文本。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LyricLine {
    pub timestamp: Duration,
    pub content: String,
}

/// 一首歌的完整歌词，按时间戳升序排列。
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

    /// 当前时间应显示的行下标（最后一个时间戳不晚于 `position` 的行）。
    ///
    /// 歌词渲染需要它，但不是渲染本身：这里只做二分查找，不涉及任何 UI 类型。
    pub fn index_at(&self, position: Duration) -> Option<usize> {
        if self.lines.is_empty() {
            return None;
        }
        let index = self
            .lines
            .partition_point(|line| line.timestamp <= position);
        index.checked_sub(1)
    }
}
