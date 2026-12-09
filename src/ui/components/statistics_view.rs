//! 统计页。
//!
//! 数据来自 `LibraryService::stats()`（一次整表聚合），在进入页面时后台取一次，
//! `render` 只做排版。切歌产生的播放次数走攒批写库，因此这里的数字以「最近
//! 一次刷新的库状态」为准——页面本身不订阅播放事件，避免统计页跟着每次切歌重绘。

use gpui_kit::{IntoElement, ParentElement, Styled, div, px};

use crate::domain::track::LibraryStats;
use crate::ui::context::ThemeTokens;

/// 一格统计卡片的内容。
struct StatCard {
    label: &'static str,
    value: String,
    hint: String,
}

pub(crate) fn statistics_view(
    tokens: &ThemeTokens,
    stats: Option<LibraryStats>,
) -> impl IntoElement {
    let tokens = *tokens;

    let cards: Vec<StatCard> = match stats {
        Some(stats) => vec![
            StatCard {
                label: "曲目",
                value: format_count(stats.tracks),
                hint: "已入库的音频文件".to_owned(),
            },
            StatCard {
                label: "总时长",
                value: format_span(stats.total_duration),
                hint: "全部曲目播放一遍所需时间".to_owned(),
            },
            StatCard {
                label: "收藏",
                value: format_count(stats.favorites),
                hint: "标记为收藏的曲目".to_owned(),
            },
            StatCard {
                label: "播放过",
                value: format_count(stats.played),
                hint: "至少播放过一次的曲目".to_owned(),
            },
            StatCard {
                label: "播放次数",
                value: format_count(stats.total_plays),
                hint: "累计切歌进入播放的次数".to_owned(),
            },
            StatCard {
                label: "平均时长",
                value: if stats.tracks == 0 {
                    "—".to_owned()
                } else {
                    format_span(stats.total_duration / stats.tracks.max(1) as u32)
                },
                hint: "按曲目数摊平".to_owned(),
            },
        ],
        None => Vec::new(),
    };

    let body = if cards.is_empty() {
        div()
            .flex_1()
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(12.0 * tokens.font_scale))
            .text_color(tokens.muted_foreground)
            .child("正在统计曲库…")
            .into_any_element()
    } else {
        div()
            .w_full()
            .flex()
            .flex_wrap()
            .gap_3()
            .children(cards.into_iter().map(|card| stat_card(tokens, card)))
            .into_any_element()
    };

    div()
        .flex()
        .flex_1()
        .min_w(px(0.0))
        .h_full()
        .flex_col()
        .bg(tokens.background)
        .child(
            div()
                .w_full()
                .h(px(44.0))
                .flex_none()
                .flex()
                .items_center()
                .px(px(20.0))
                .border_b(px(1.0))
                .border_color(tokens.border)
                .child(
                    div()
                        .text_size(px(13.0 * tokens.font_scale))
                        .text_color(tokens.foreground)
                        .child("统计"),
                ),
        )
        .child(div().flex_1().w_full().p(px(20.0)).child(body))
}

fn stat_card(tokens: ThemeTokens, card: StatCard) -> impl IntoElement {
    div()
        .w(px(200.0))
        .flex_none()
        .flex()
        .flex_col()
        .gap_1()
        .p_3()
        .rounded(px(8.0))
        .bg(tokens.surface)
        .border(px(1.0))
        .border_color(tokens.border)
        .child(
            div()
                .text_size(px(11.0 * tokens.font_scale))
                .text_color(tokens.muted_foreground)
                .child(card.label),
        )
        .child(
            div()
                .text_size(px(22.0 * tokens.font_scale))
                .text_color(tokens.foreground)
                .child(card.value),
        )
        .child(
            div()
                .text_size(px(11.0 * tokens.font_scale))
                .text_color(tokens.muted_foreground)
                .child(card.hint),
        )
}

/// 千分位分隔，避免「12345 首」这种需要数位数的数字。
fn format_count(value: u64) -> String {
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

/// 把总时长写成「N 小时 M 分钟」；不足一分钟的显示秒。
fn format_span(duration: std::time::Duration) -> String {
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

#[cfg(test)]
mod tests {
    use super::{format_count, format_span};
    use std::time::Duration;

    #[test]
    fn counts_are_grouped_in_threes() {
        assert_eq!(format_count(0), "0");
        assert_eq!(format_count(999), "999");
        assert_eq!(format_count(12_345), "12,345");
        assert_eq!(format_count(1_234_567), "1,234,567");
    }

    #[test]
    fn spans_degrade_from_hours_to_seconds() {
        assert_eq!(format_span(Duration::from_secs(30)), "30 秒");
        assert_eq!(format_span(Duration::from_secs(90)), "1 分");
        assert_eq!(format_span(Duration::from_secs(3600)), "1 小时 0 分");
        assert_eq!(
            format_span(Duration::from_secs(3600 + 25 * 60)),
            "1 小时 25 分"
        );
    }
}
