use std::sync::Arc;

use gpui_kit::{
    App, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div,
    px, relative, uniform_list,
};

use crate::base::id::TrackId;
use crate::domain::track::TrackSummary;
use crate::ui::context::ThemeTokens;

const LOAD_MORE_THRESHOLD: usize = 10;
const COVER_SIZE: f32 = 32.0;

// 列宽使用明确百分比，避免 flex_basis(0) 在虚拟列表中被压缩成 0。
const INDEX_WIDTH: f32 = 0.05;
const TITLE_WIDTH: f32 = 0.35;
const ARTIST_WIDTH: f32 = 0.30;
const ALBUM_WIDTH: f32 = 0.20;
const DURATION_WIDTH: f32 = 0.10;

pub fn track_list(
    tokens: &ThemeTokens,
    tracks: &[TrackSummary],
    current_search_query: &str,
    current_track_id: Option<TrackId>,
    is_loading: bool,
    on_load_more: impl Fn(&mut App) + 'static,
    on_play_track: impl Fn(TrackId, &mut App) + 'static,
) -> impl IntoElement {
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
        .bg(tokens.background)
        .child(header_row(tokens, row_height));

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

    let base_background = if is_current {
        tokens.accent.opacity(0.12)
    } else {
        tokens.background
    };
    let hover_background = if is_current {
        tokens.accent.opacity(0.2)
    } else {
        tokens.hover
    };
    let title_color = if is_current {
        tokens.accent
    } else {
        tokens.foreground
    };
    let secondary_color = if is_current {
        tokens.accent.opacity(0.72)
    } else {
        tokens.muted_foreground
    };

    let row = div()
        .id(track_id.raw().to_string())
        .w_full()
        .h(height)
        .flex()
        .items_center()
        .px_4()
        .bg(base_background)
        .hover(move |style| style.bg(hover_background))
        .child(
            div()
                .w(relative(INDEX_WIDTH))
                .pr_2()
                .truncate()
                .text_size(text_size)
                .text_color(secondary_color)
                .text_right()
                .child(format!("{:02}", index + 1)),
        )
        .child(
            div()
                .w(relative(TITLE_WIDTH))
                .pr_3()
                .flex()
                .items_center()
                .gap_2()
                .child(cover(tokens))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(text_size)
                        .text_color(title_color)
                        .child(track.title),
                ),
        )
        .child(
            div()
                .w(relative(ARTIST_WIDTH))
                .pr_3()
                .truncate()
                .text_size(muted_size)
                .text_color(secondary_color)
                .child(track.artist),
        )
        .child(
            div()
                .w(relative(ALBUM_WIDTH))
                .pr_3()
                .truncate()
                .text_size(muted_size)
                .text_color(secondary_color)
                .child(track.album),
        )
        .child(
            div()
                .w(relative(DURATION_WIDTH))
                .truncate()
                .text_size(text_size)
                .text_color(secondary_color)
                .text_right()
                .child(duration),
        );

    row.on_click(move |_, _, app| on_play_track(track_id, app))
}

fn header_row(tokens: ThemeTokens, row_height: gpui_kit::Pixels) -> impl IntoElement {
    let text_size = px(11.0 * tokens.font_scale);

    div()
        .w_full()
        .h(row_height)
        .flex()
        .items_center()
        .px_4()
        .border_b(px(1.0))
        .border_color(tokens.border)
        .bg(tokens.background)
        .text_size(text_size)
        .text_color(tokens.muted_foreground)
        .child(
            div()
                .w(relative(INDEX_WIDTH))
                .pr_2()
                .text_right()
                .child("#"),
        )
        .child(
            div()
                .w(relative(TITLE_WIDTH))
                .pr_3()
                .flex()
                .items_center()
                .gap_2()
                .child(div().w(px(COVER_SIZE)).flex_none())
                .child("标题"),
        )
        .child(div().w(relative(ARTIST_WIDTH)).pr_3().child("艺人"))
        .child(div().w(relative(ALBUM_WIDTH)).pr_3().child("专辑"))
        .child(div().w(relative(DURATION_WIDTH)).text_right().child("时长"))
}

fn cover(tokens: ThemeTokens) -> impl IntoElement {
    div()
        .w(px(COVER_SIZE))
        .h(px(COVER_SIZE))
        .flex_none()
        .rounded(px(6.0))
        .overflow_hidden()
        .bg(tokens.surface)
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .text_size(px(13.0))
                .text_color(tokens.muted_foreground.opacity(0.35))
                .child("♪"),
        )
}
