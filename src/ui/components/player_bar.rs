use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::button::Button;
use gpui_kit::{App, Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div, px};

use crate::base::bus::{PlaybackSnapshot, PlaybackStatus};
use crate::domain::track::TrackSummary;
use crate::ui::components::progress_bar::{ProgressBarState, ProgressBarView};
use crate::ui::context::ThemeTokens;
use crate::ui::state::PlayMode;

type PlayerAction = Arc<dyn Fn(&mut App) + 'static>;

pub(crate) struct PlayerBarState {
    current_track: Option<TrackSummary>,
    snapshot: PlaybackSnapshot,
    progress: Entity<ProgressBarState>,
}

impl PlayerBarState {
    pub(crate) fn new(progress: Entity<ProgressBarState>) -> Self {
        Self {
            current_track: None,
            snapshot: PlaybackSnapshot::default(),
            progress,
        }
    }

    pub(crate) fn set_current_track(&mut self, track: TrackSummary, cx: &mut Context<Self>) {
        self.current_track = Some(track);
        self.snapshot.position = Duration::ZERO;
        let total = self
            .current_track
            .as_ref()
            .map_or(Duration::ZERO, |track| track.duration);
        self.progress
            .update(cx, |progress, cx| progress.reset_position(total, cx));
        cx.notify();
    }

    pub(crate) fn on_playback_snapshot(
        &mut self,
        snapshot: PlaybackSnapshot,
        cx: &mut Context<Self>,
    ) {
        if self.progress.read(cx).is_interaction_locked() {
            return;
        }
        let visible_state_changed = self.snapshot.status != snapshot.status
            || self.snapshot.position.as_secs() != snapshot.position.as_secs()
            || self.snapshot.volume != snapshot.volume;
        self.snapshot = snapshot;
        self.update_progress(cx);
        if visible_state_changed {
            cx.notify();
        }
    }

    pub(crate) fn on_seek_completed(
        &mut self,
        request_id: u64,
        position: Duration,
        succeeded: bool,
        cx: &mut Context<Self>,
    ) {
        let total = self
            .current_track
            .as_ref()
            .map_or(Duration::ZERO, |track| track.duration);
        let completed = self.progress.update(cx, |progress, cx| {
            progress.complete_seek(request_id, position, succeeded, cx)
        });
        if completed {
            if succeeded {
                self.snapshot.position = position.min(total);
            }
            cx.notify();
        }
    }

    pub(crate) fn on_playback_status_changed(
        &mut self,
        status: PlaybackStatus,
        cx: &mut Context<Self>,
    ) {
        if self.snapshot.status != status {
            self.snapshot.status = status;
            cx.notify();
        }
    }

    pub(crate) fn snapshot(&self) -> PlaybackSnapshot {
        self.snapshot
    }

    pub(crate) fn current_track_duration(&self) -> Duration {
        self.current_track
            .as_ref()
            .map_or(Duration::ZERO, |track| track.duration)
    }

    fn update_progress(&self, cx: &mut Context<Self>) {
        let total = self
            .current_track
            .as_ref()
            .map_or(Duration::ZERO, |track| track.duration);
        let position = if total.is_zero() {
            Duration::ZERO
        } else {
            self.snapshot.position
        };
        self.progress.update(cx, |progress, cx| {
            progress.set_position(position, total, cx)
        });
    }
}

pub(crate) struct PlayerBarView {
    state: Entity<PlayerBarState>,
    progress: Entity<ProgressBarView>,
    tokens: ThemeTokens,
    play_mode: PlayMode,
    on_toggle_play: PlayerAction,
    on_previous: PlayerAction,
    on_next: PlayerAction,
    on_stop: PlayerAction,
    on_cycle_mode: PlayerAction,
    on_volume_down: PlayerAction,
    on_volume_up: PlayerAction,
}

impl PlayerBarView {
    // 播放条一次性接收所有回调，拆成结构体只会增加间接层。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        state: Entity<PlayerBarState>,
        progress: Entity<ProgressBarView>,
        tokens: ThemeTokens,
        play_mode: PlayMode,
        on_toggle_play: impl Fn(&mut App) + 'static,
        on_previous: impl Fn(&mut App) + 'static,
        on_next: impl Fn(&mut App) + 'static,
        on_stop: impl Fn(&mut App) + 'static,
        on_cycle_mode: impl Fn(&mut App) + 'static,
        on_volume_down: impl Fn(&mut App) + 'static,
        on_volume_up: impl Fn(&mut App) + 'static,
    ) -> Self {
        Self {
            state,
            progress,
            tokens,
            play_mode,
            on_toggle_play: Arc::new(on_toggle_play),
            on_previous: Arc::new(on_previous),
            on_next: Arc::new(on_next),
            on_stop: Arc::new(on_stop),
            on_cycle_mode: Arc::new(on_cycle_mode),
            on_volume_down: Arc::new(on_volume_down),
            on_volume_up: Arc::new(on_volume_up),
        }
    }

    pub(crate) fn update_play_mode(&mut self, play_mode: PlayMode, cx: &mut Context<Self>) {
        if self.play_mode != play_mode {
            self.play_mode = play_mode;
            cx.notify();
        }
    }

    pub(crate) fn update_tokens(&mut self, tokens: ThemeTokens, cx: &mut Context<Self>) {
        let changed = self.tokens.font_scale != tokens.font_scale
            || self.tokens.status_bar != tokens.status_bar
            || self.tokens.status_bar_border != tokens.status_bar_border
            || self.tokens.border != tokens.border
            || self.tokens.muted_foreground != tokens.muted_foreground
            || self.tokens.foreground != tokens.foreground
            || self.tokens.primary != tokens.primary;
        if changed {
            self.tokens = tokens;
            cx.notify();
        }
    }
}

impl Render for PlayerBarView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let current_track = state.current_track.clone();
        let snapshot = state.snapshot();
        let progress = self.progress.clone();
        let play_mode = self.play_mode;
        let on_toggle_play = Arc::clone(&self.on_toggle_play);
        let on_previous = Arc::clone(&self.on_previous);
        let on_next = Arc::clone(&self.on_next);
        let on_stop = Arc::clone(&self.on_stop);
        let on_cycle_mode = Arc::clone(&self.on_cycle_mode);
        let on_volume_down = Arc::clone(&self.on_volume_down);
        let on_volume_up = Arc::clone(&self.on_volume_up);
        player_bar(
            current_track,
            snapshot,
            play_mode,
            &self.tokens,
            progress,
            move |app| on_toggle_play(app),
            move |app| on_previous(app),
            move |app| on_next(app),
            move |app| on_stop(app),
            move |app| on_cycle_mode(app),
            move |app| on_volume_down(app),
            move |app| on_volume_up(app),
        )
    }
}

// 播放条把当前快照与全部回调一次传入，属于组合根函数。
#[allow(clippy::too_many_arguments)]
pub(crate) fn player_bar(
    current_track: Option<TrackSummary>,
    snapshot: PlaybackSnapshot,
    play_mode: PlayMode,
    tokens: &ThemeTokens,
    progress: Entity<ProgressBarView>,
    on_toggle_play: impl Fn(&mut App) + 'static,
    on_previous: impl Fn(&mut App) + 'static,
    on_next: impl Fn(&mut App) + 'static,
    on_stop: impl Fn(&mut App) + 'static,
    on_cycle_mode: impl Fn(&mut App) + 'static,
    on_volume_down: impl Fn(&mut App) + 'static,
    on_volume_up: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let text_size = px(12.0 * tokens.font_scale);
    let duration = current_track
        .as_ref()
        .map_or(Duration::ZERO, |track| track.duration);
    let (title, artist) = match current_track {
        Some(track) => (track.title, track.artist),
        None => (
            "暂无播放".to_owned(),
            "从曲库选择一首歌曲开始播放".to_owned(),
        ),
    };
    let toggle_label = match snapshot.status {
        PlaybackStatus::Playing => "暂停",
        PlaybackStatus::Paused => "继续",
        PlaybackStatus::Loading => "加载中",
        PlaybackStatus::Stopped | PlaybackStatus::Error => "播放",
    };

    div()
        .h(px(92.0))
        .w_full()
        .flex()
        .flex_col()
        .justify_center()
        .bg(tokens.status_bar)
        .border_t(px(1.0))
        .border_color(tokens.status_bar_border)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .px_3()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(text_size)
                        .text_color(tokens.foreground)
                        .child(title)
                        .child(
                            div()
                                .text_size(px(11.0 * tokens.font_scale))
                                .text_color(tokens.muted_foreground)
                                .child(artist),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            Button::new("previous-track")
                                .label("上一首")
                                .compact()
                                .on_click(move |_, _, app| on_previous(app)),
                        )
                        .child(
                            Button::new(toggle_label)
                                .label(toggle_label)
                                .compact()
                                .on_click(move |_, _, app| on_toggle_play(app)),
                        )
                        .child(
                            Button::new("next-track")
                                .label("下一首")
                                .compact()
                                .on_click(move |_, _, app| on_next(app)),
                        )
                        .child(
                            Button::new("stop-track")
                                .label("停止")
                                .compact()
                                .on_click(move |_, _, app| on_stop(app)),
                        )
                        .child(
                            Button::new("play-mode")
                                .label(play_mode.label())
                                .compact()
                                .on_click(move |_, _, app| on_cycle_mode(app)),
                        )
                        .child(
                            Button::new("volume-down")
                                .label("音量−")
                                .compact()
                                .on_click(move |_, _, app| on_volume_down(app)),
                        )
                        .child(
                            Button::new("volume-up")
                                .label("音量+")
                                .compact()
                                .on_click(move |_, _, app| on_volume_up(app)),
                        ),
                ),
        )
        .child(div().w_full().px_3().child(progress))
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .px_3()
                .child(duration_label(tokens, snapshot.position))
                .child(duration_label(tokens, duration)),
        )
}

fn duration_label(tokens: &ThemeTokens, duration: Duration) -> impl IntoElement {
    let seconds = duration.as_secs();
    let label = format!("{}:{:02}", seconds / 60, seconds % 60);
    div()
        .text_size(px(11.0 * tokens.font_scale))
        .text_color(tokens.muted_foreground)
        .child(label)
}
