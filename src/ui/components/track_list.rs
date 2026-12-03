use std::sync::Arc;

use gpui_kit::{
    App, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div,
    px, uniform_list,
};

use crate::base::id::TrackId;
use crate::domain::track::TrackSummary;
use crate::ui::components::common::cover_placeholder;
use crate::ui::context::ThemeTokens;

const LOAD_MORE_THRESHOLD: usize = 10;

pub fn track_list(
    tokens: &ThemeTokens,
    tracks: &[TrackSummary],
    current_search_query: &str,
    current_track_id: Option<TrackId>,
    is_loading: bool,
    on_load_more: impl Fn(&mut App) + 'static,
    on_play_track: impl Fn(TrackId, &mut App) + 'static,
) -> impl IntoElement {
    let text_size = px(12.0 * tokens.font_scale);
    let row_height = px(tokens.row_height);
    let tokens = *tokens;
    let tracks = tracks.to_vec();
    let item_count = tracks.len();
    let on_play_track: Arc<dyn Fn(TrackId, &mut App) + 'static> = Arc::new(on_play_track);

    let mut list = div()
        .flex_1()
        .h_full()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .bg(tokens.list_background)
        .child(header_row(tokens, row_height, text_size));

    if item_count == 0 {
        let (empty_title, empty_description) = if is_loading {
            (
                "正在加载曲库...".to_owned(),
                "正在读取已索引的音乐。".to_owned(),
            )
        } else if current_search_query.trim().is_empty() {
            (
                "音乐库为空".to_owned(),
                "请前往左侧栏的【设置】扫描本地音乐".to_owned(),
            )
        } else {
            (
                format!("未找到与 ‘{current_search_query}’ 相关的歌曲"),
                "请尝试其他关键词。".to_owned(),
            )
        };
        list = list.child(
            div()
                .flex_1()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .child(
                    div()
                        .text_size(px(16.0 * tokens.font_scale))
                        .text_color(tokens.foreground)
                        .child(empty_title),
                )
                .child(
                    div()
                        .text_size(px(12.0 * tokens.font_scale))
                        .text_color(tokens.muted_foreground)
                        .child(empty_description),
                ),
        );
    } else {
        let rows = uniform_list("library-track-list", item_count, move |range, _, app| {
            if range.end.saturating_add(LOAD_MORE_THRESHOLD) >= item_count {
                on_load_more(app);
            }

            range
                .map(|index| {
                    track_row(
                        tokens,
                        row_height,
                        index,
                        tracks[index].clone(),
                        current_track_id == Some(tracks[index].id),
                        Arc::clone(&on_play_track),
                    )
                })
                .collect()
        })
        .flex_1();
        list = list.child(rows);
    }

    list
}

fn track_row(
    tokens: ThemeTokens,
    height: gpui_kit::Pixels,
    index: usize,
    track: TrackSummary,
    is_current: bool,
    on_play_track: Arc<dyn Fn(TrackId, &mut App) + 'static>,
) -> impl IntoElement {
    let text_size = px(12.0 * tokens.font_scale);
    let muted_size = px(11.0 * tokens.font_scale);
    let duration_seconds = track.duration.as_secs();
    let track_id = track.id;
    let duration = format!("{}:{:02}", duration_seconds / 60, duration_seconds % 60);

    let row = div()
        .id(track_id.raw().to_string())
        .h(height)
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .border_b(px(1.0))
        .border_color(tokens.border)
        .bg(if is_current {
            tokens.status_bar
        } else {
            tokens.list_background
        })
        .child(
            div()
                .w(px(28.0))
                .text_size(text_size)
                .text_color(tokens.muted_foreground)
                .child(format!("{:02}", index + 1)),
        )
        .child(cover_placeholder(&tokens, 36.0))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .child(
                    div()
                        .text_size(text_size)
                        .text_color(tokens.foreground)
                        .child(track.title),
                )
                .child(
                    div()
                        .text_size(muted_size)
                        .text_color(tokens.muted_foreground)
                        .child(track.artist),
                ),
        )
        .child(
            div()
                .w(px(140.0))
                .text_size(text_size)
                .text_color(tokens.muted_foreground),
        )
        .child(
            div()
                .w(px(44.0))
                .text_size(text_size)
                .text_color(tokens.muted_foreground)
                .child(duration),
        );
    row.on_click(move |_, _, app| on_play_track(track_id, app))
}

fn header_row(
    tokens: ThemeTokens,
    row_height: gpui_kit::Pixels,
    text_size: gpui_kit::Pixels,
) -> impl IntoElement {
    div()
        .h(row_height)
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .border_b(px(1.0))
        .border_color(tokens.border)
        .text_size(text_size)
        .text_color(tokens.muted_foreground)
        .child(div().w(px(28.0)).child("#"))
        .child(div().w(px(36.0)))
        .child(div().flex_1().min_w(px(0.0)).child("标题"))
        .child(div().w(px(140.0)).child("专辑"))
        .child(div().w(px(44.0)).child("时长"))
}
