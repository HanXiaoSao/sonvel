use std::sync::Arc;

use gpui_kit::{App, Entity, IntoElement, ParentElement, Styled, div, px, relative, uniform_list};

use crate::base::id::TrackId;
use crate::domain::track::TrackSummary;
use crate::ui::components::thumbnail::ThumbnailStore;
use crate::ui::context::ThemeTokens;

const LOAD_MORE_THRESHOLD: usize = 10;
const COVER_SIZE: f32 = 32.0;

type PlayCallback = Arc<dyn Fn(TrackId, &mut App) + 'static>;

#[allow(clippy::too_many_arguments)]
pub(crate) fn track_list(
    tokens: &ThemeTokens,
    tracks: &[TrackSummary],
    current_search_query: &str,
    current_track_id: Option<TrackId>,
    is_loading: bool,
    thumbnails: Entity<ThumbnailStore>,
    on_load_more: impl Fn(&mut App) + 'static,
    on_play_track: impl Fn(TrackId, &mut App) + 'static,
) -> impl IntoElement {
    let row_height = px(tokens.row_height);
    let tokens = *tokens;
    let tracks = tracks.to_vec();
    let item_count = tracks.len();
    let on_play_track: PlayCallback = Arc::new(on_play_track);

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
        let rows_thumbnails = thumbnails.clone();
        let rows_play = Arc::clone(&on_play_track);
        let rows = uniform_list("library-track-list", item_count, move |range, _, app| {
            if range.end.saturating_add(LOAD_MORE_THRESHOLD) >= item_count {
                on_load_more(app);
            }

            range
                .map(|index| {
                    let track = tracks[index].clone();
                    rows_thumbnails.update(app, |store, cx| {
                        store.row_for(
                            track,
                            tokens,
                            index,
                            current_track_id == Some(tracks[index].id),
                            Arc::clone(&rows_play),
                            cx,
                        )
                    })
                })
                .collect()
        })
        .flex_1();
        list = list.child(rows);
    }

    list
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
        .child(div().w(relative(0.05)).pr_2().text_right().child("#"))
        .child(
            div()
                .w(relative(0.35))
                .pr_3()
                .flex()
                .items_center()
                .gap_2()
                .child(div().w(px(COVER_SIZE)).flex_none())
                .child("标题"),
        )
        .child(div().w(relative(0.30)).pr_3().child("艺人"))
        .child(div().w(relative(0.20)).pr_3().child("专辑"))
        .child(div().w(relative(0.10)).text_right().child("时长"))
}
