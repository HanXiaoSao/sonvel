//! UI 层共享的文本格式化。
//!
//! 数量、播放时间、总时长原先在侧栏、统计页、进度条、队列、缩略图行、播放 OSD
//! 各写了一份；收拢到这里后，同一个数值在全应用只有一种显示方式。

use std::time::Duration;

/// 千分位分隔：1284 → 1,284，与设计稿的数量徽章一致。
pub(crate) fn format_count(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, character) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(character);
    }
    out
}

/// `m:ss` 播放时间文本：不足一小时只写总分钟数（如 `75:00`），与设计稿
/// `fmtTime` 一致。不补分钟前导零，避免 `00:05` 这类视觉噪音。
pub(crate) fn format_time(duration: Duration) -> String {
    let seconds = duration.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// 把总时长写成「N 小时 M 分钟」；不足一分钟的显示秒。
pub(crate) fn format_span(duration: Duration) -> String {
    let total_seconds = duration.as_secs();
    let hours = total_seconds / 3600;
    let minutes = (total_seconds % 3600) / 60;
    if hours > 0 {
        format!("{hours} 小时 {minutes} 分")
    } else if minutes > 0 {
        format!("{minutes} 分")
    } else {
        format!("{total_seconds} 秒")
    }
}
