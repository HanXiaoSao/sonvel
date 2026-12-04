use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::{
    App, Context, Entity, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, Render, StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::base::bus::{PlaybackSnapshot, PlaybackStatus};
use crate::domain::track::TrackSummary;
use crate::ui::components::common::{IconButtonSpec, cover_placeholder, icon_button};
use crate::ui::components::progress_bar::{ProgressBarState, ProgressBarView};
use crate::ui::context::ThemeTokens;
use crate::ui::icons;
use crate::ui::state::PlayMode;

type PlayerAction = Arc<dyn Fn(&mut App) + 'static>;

/// 播放条高度。进度层叠在顶部，不占布局高度。
const PLAYER_BAR_HEIGHT: f32 = 72.0;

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
    on_enter_immersive: PlayerAction,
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
        on_enter_immersive: impl Fn(&mut App) + 'static,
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
            on_enter_immersive: Arc::new(on_enter_immersive),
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
        let on_enter_immersive = Arc::clone(&self.on_enter_immersive);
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
            move |app| on_enter_immersive(app),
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
    on_enter_immersive: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let tokens_value = *tokens;
    let text_size = px(13.0 * tokens.font_scale);
    let sub_size = px(11.0 * tokens.font_scale);
    let (title, artist) = match &current_track {
        Some(track) => (track.title.clone(), track.artist.clone()),
        None => (
            "暂无播放".to_owned(),
            "从曲库选择一首歌曲开始播放".to_owned(),
        ),
    };
    let is_playing = matches!(snapshot.status, PlaybackStatus::Playing);
    let play_label = if is_playing { "暂停" } else { "播放" };
    let (mode_icon, mode_label) = match play_mode {
        PlayMode::LoopAll => (icons::REPEAT, PlayMode::LoopAll.label()),
        PlayMode::LoopOne => (icons::REPEAT_ONE, PlayMode::LoopOne.label()),
        PlayMode::Shuffle => (icons::SHUFFLE, PlayMode::Shuffle.label()),
    };

    // 控件区自己吞掉按下事件，避免触发整条播放条的「进入沉浸页」。
    let stop_propagation = move |_: &MouseDownEvent, _: &mut Window, cx: &mut App| {
        cx.stop_propagation();
    };

    let cover_and_info = div()
        .flex()
        .items_center()
        .gap_3()
        .flex_1()
        .min_w(px(0.0))
        .child(cover_placeholder(tokens, 40.0))
        .child(
            div()
                .flex()
                .flex_col()
                .min_w(px(0.0))
                .child(
                    div()
                        .text_size(text_size)
                        .text_color(tokens.foreground)
                        .truncate()
                        .child(title),
                )
                .child(
                    div()
                        .text_size(sub_size)
                        .text_color(tokens.muted_foreground)
                        .truncate()
                        .child(artist),
                ),
        );

    let volume = div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .items_center()
        .justify_end()
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .on_mouse_down(MouseButton::Left, stop_propagation)
                .child(icon_button(
                    tokens,
                    IconButtonSpec::new_data("volume-down", icons::VOLUME_LOW, "音量减")
                        .hit_size(32.0)
                        .icon_size(17.0),
                    move |_, app| on_volume_down(app),
                ))
                .child(icon_button(
                    tokens,
                    IconButtonSpec::new_data("volume-up", icons::VOLUME_HIGH, "音量加")
                        .hit_size(32.0)
                        .icon_size(17.0),
                    move |_, app| on_volume_up(app),
                )),
        );

    let controls = div()
        .absolute()
        .top_0()
        .bottom_0()
        .left_0()
        .right_0()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .on_mouse_down(MouseButton::Left, stop_propagation)
                .child(icon_button(
                    tokens,
                    IconButtonSpec::new_data("play-mode", mode_icon, mode_label)
                        .hit_size(32.0)
                        .icon_size(17.0),
                    move |_, app| on_cycle_mode(app),
                ))
                .child(icon_button(
                    tokens,
                    IconButtonSpec::new_data("previous-track", icons::SKIP_BACK, "上一首")
                        .hit_size(32.0)
                        .icon_size(18.0),
                    move |_, app| on_previous(app),
                ))
                .child(play_button(
                    tokens_value,
                    is_playing,
                    play_label,
                    move |app| on_toggle_play(app),
                ))
                .child(icon_button(
                    tokens,
                    IconButtonSpec::new_data("next-track", icons::SKIP_FORWARD, "下一首")
                        .hit_size(32.0)
                        .icon_size(18.0),
                    move |_, app| on_next(app),
                ))
                .child(icon_button(
                    tokens,
                    IconButtonSpec::new("stop-track", gpui_kit::assets::IconName::Square, "停止")
                        .hit_size(32.0)
                        .icon_size(15.0),
                    move |_, app| on_stop(app),
                )),
        );

    div()
        .id("player-bar")
        .relative()
        .h(px(PLAYER_BAR_HEIGHT))
        .w_full()
        .bg(tokens.status_bar)
        .on_click(move |_, _, app| on_enter_immersive(app))
        .child(
            div()
                .h_full()
                .w_full()
                .flex()
                .items_center()
                .px_4()
                .gap_4()
                .child(cover_and_info)
                .child(volume)
                .child(controls),
        )
        // 进度层贴在播放条顶边，常态是一条细线，鼠标进入后展开成可拖动的进度条。
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(progress),
        )
}

/// 圆形主按钮：播放 / 暂停。
fn play_button(
    tokens: ThemeTokens,
    is_playing: bool,
    label: &'static str,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let icon = if is_playing {
        Icon::new(gpui_kit::assets::IconName::Pause)
    } else {
        Icon::new(gpui_kit::assets::IconName::Play)
    }
    .with_size(px(19.0));

    div()
        .id("toggle-playback")
        .flex_none()
        .size(px(38.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(tokens.accent)
        .text_color(tokens.accent_foreground)
        .cursor_pointer()
        .tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
        .on_click(move |_, _, app| on_click(app))
        .child(icon)
}
