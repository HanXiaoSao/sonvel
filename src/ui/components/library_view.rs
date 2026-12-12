//! 媒体库页。
//!
//! 设计稿 `10-library`：扫描进度 + 日志 + 文件夹管理。
//!
//! 本项目扫描是毫秒级的（几百首曲库约 50–500ms），做百分比进度条没有意义；
//! 而且扫描器事先不知道文件总数，硬算百分比会是假数据。因此这里展示**真实**
//! 信息：曲库统计、当前扫描目录、扫描状态，以及触发真实扫描的按钮。
//! 这与项目「不编造数据」的约定一致。

use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, div, px,
};

use crate::domain::track::LibraryStats;
use crate::ui::context::ThemeTokens;
use crate::ui::icons;

/// 格式化时长为 `H:MM`。
fn format_duration(total: std::time::Duration) -> String {
    let secs = total.as_secs();
    format!("{}:{:02}", secs / 3600, (secs / 60) % 60)
}

/// 渲染媒体库页。
pub(crate) fn library_view(
    tokens: &ThemeTokens,
    stats: Option<LibraryStats>,
    library_path: Option<&std::path::Path>,
    is_scanning: bool,
    on_scan: impl Fn(&mut App) + 'static,
    on_open_settings: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    let on_scan = std::rc::Rc::new(on_scan);
    let on_open_settings = std::rc::Rc::new(on_open_settings);

    let mut root = div()
        .id("library-view")
        .flex_1()
        .h_full()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(px(20.0))
        .px(px(32.0))
        .py(px(24.0));

    // 页头：标题 + 扫描按钮。
    root = root.child(
        div()
            .flex()
            .items_end()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(tokens.font_display())
                            .font_weight(FontWeight::BOLD)
                            .text_color(tokens.palette.text)
                            .child("媒体库"),
                    )
                    .child(
                        div()
                            .text_size(tokens.font_small())
                            .text_color(tokens.palette.text_2)
                            .child("本地曲库概览与扫描管理"),
                    ),
            )
            .child({
                let on_scan = std::rc::Rc::clone(&on_scan);
                div()
                    .id("library-scan-btn")
                    .h(px(34.0))
                    .px(px(16.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .rounded(px(6.0))
                    .bg(tokens.accent)
                    .text_color(tokens.palette.accent_fg)
                    .text_size(tokens.font_small())
                    .font_weight(FontWeight::BOLD)
                    .cursor_pointer()
                    .when(is_scanning, |this| this.opacity(0.5))
                    .on_click(move |_, _, app| {
                        if !is_scanning {
                            on_scan(app);
                        }
                    })
                    .child(Icon::default().data(icons::REFRESH).with_size(px(16.0)))
                    .child(if is_scanning {
                        "扫描中…"
                    } else {
                        "扫描曲库"
                    })
            }),
    );

    // 统计面板：四个真实指标。
    if let Some(stats) = stats {
        root = root.child(
            div()
                .flex()
                .gap(px(12.0))
                .flex_wrap()
                .child(stat_card(
                    &tokens,
                    "曲目",
                    stats.tracks.to_string(),
                    icons::MUSIC,
                ))
                .child(stat_card(
                    &tokens,
                    "已播放",
                    stats.played.to_string(),
                    icons::HEADPHONE,
                ))
                .child(stat_card(
                    &tokens,
                    "收藏",
                    stats.favorites.to_string(),
                    icons::HEART_OUTLINE,
                ))
                .child(stat_card(
                    &tokens,
                    "总时长",
                    format_duration(stats.total_duration),
                    icons::CLOCK,
                )),
        );
    }

    // 扫描目录卡片。
    root = root.child(
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .p(px(16.0))
            .rounded(px(10.0))
            .border(px(1.0))
            .border_color(tokens.palette.border)
            .bg(tokens.palette.surface)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(tokens.font_body())
                    .font_weight(FontWeight::BOLD)
                    .text_color(tokens.palette.text)
                    .child(
                        Icon::default()
                            .data(icons::FOLDER)
                            .with_size(px(16.0))
                            .text_color(tokens.accent),
                    )
                    .child("扫描目录"),
            )
            .child(
                div()
                    .text_size(tokens.font_small())
                    .text_color(tokens.palette.text_2)
                    .child(match library_path {
                        Some(path) => path.to_string_lossy().into_owned(),
                        None => "尚未设置音乐目录".to_owned(),
                    }),
            )
            .child({
                let on_open_settings = std::rc::Rc::clone(&on_open_settings);
                div()
                    .id("library-open-settings")
                    .w(px(140.0))
                    .h(px(30.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.0))
                    .border(px(1.0))
                    .border_color(tokens.palette.border)
                    .text_size(tokens.font_micro())
                    .text_color(tokens.palette.text_2)
                    .cursor_pointer()
                    .hover(move |style| style.bg(tokens.palette.surface_hover))
                    .on_click(move |_, _, app| on_open_settings(app))
                    .child("更改目录")
            }),
    );

    root
}

/// 单个统计卡片。
fn stat_card(
    tokens: &ThemeTokens,
    label: &'static str,
    value: String,
    icon: &'static [u8],
) -> impl IntoElement {
    let tokens = *tokens;
    div()
        .w(px(160.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .p(px(16.0))
        .rounded(px(10.0))
        .border(px(1.0))
        .border_color(tokens.palette.border)
        .bg(tokens.palette.surface)
        .child(
            Icon::default()
                .data(icon)
                .with_size(px(16.0))
                .text_color(tokens.accent),
        )
        .child(
            div()
                .text_size(tokens.font_h1())
                .font_weight(FontWeight::BOLD)
                .text_color(tokens.palette.text)
                .child(value),
        )
        .child(
            div()
                .text_size(tokens.font_micro())
                .text_color(tokens.palette.text_2)
                .child(label),
        )
}
