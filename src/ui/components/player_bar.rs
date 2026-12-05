use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, DispatchPhase, Entity, InteractiveElement, IntoElement, MouseButton,
    MouseMoveEvent, MouseUpEvent, ParentElement, Render, StatefulInteractiveElement, Styled,
    Window, canvas, div, px, relative,
};

use crate::base::bus::{PlaybackSnapshot, PlaybackStatus};
use crate::domain::track::TrackSummary;
use crate::ui::components::common::{IconButtonSpec, icon_button};
use crate::ui::components::now_playing::cover_art;
use crate::ui::components::progress_bar::{ProgressBarState, ProgressBarView};
use crate::ui::context::ThemeTokens;
use crate::ui::icons;
use crate::ui::state::{NowPlayingState, PlayMode};

type PlayerAction = Arc<dyn Fn(&mut App) + 'static>;
type VolumeAction = Arc<dyn Fn(f32, &mut App) + 'static>;

/// 播放条高度。进度层叠在顶部，不占布局高度。
const PLAYER_BAR_HEIGHT: f32 = 72.0;

pub(crate) struct PlayerBarState {
    current_track: Option<TrackSummary>,
    snapshot: PlaybackSnapshot,
    progress: Entity<ProgressBarState>,
    /// 音量滑块是否正在拖动；拖动期间用本地预览值，避免等 Actor 回包导致手感发飘。
    is_volume_dragging: bool,
    volume_preview: Option<f32>,
    /// 鼠标是否停在音量滑块上；与进度条一致，用于浮出百分比提示。
    is_volume_hovered: bool,
}

impl PlayerBarState {
    pub(crate) fn new(progress: Entity<ProgressBarState>) -> Self {
        Self {
            current_track: None,
            snapshot: PlaybackSnapshot::default(),
            progress,
            is_volume_dragging: false,
            volume_preview: None,
            is_volume_hovered: false,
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

    /// 当前展示用音量：拖动中优先用预览值。
    pub(crate) fn effective_volume(&self) -> f32 {
        self.volume_preview.unwrap_or(self.snapshot.volume)
    }

    pub(crate) fn is_volume_dragging(&self) -> bool {
        self.is_volume_dragging
    }

    pub(crate) fn is_volume_hovered(&self) -> bool {
        self.is_volume_hovered
    }

    pub(crate) fn set_volume_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if self.is_volume_hovered != hovered {
            self.is_volume_hovered = hovered;
            cx.notify();
        }
    }

    pub(crate) fn begin_volume_drag(&mut self, value: f32, cx: &mut Context<Self>) {
        self.is_volume_dragging = true;
        self.volume_preview = Some(value.clamp(0.0, 1.0));
        cx.notify();
    }

    pub(crate) fn update_volume_drag(&mut self, value: f32, cx: &mut Context<Self>) {
        let value = value.clamp(0.0, 1.0);
        if self.volume_preview != Some(value) {
            self.volume_preview = Some(value);
            cx.notify();
        }
    }

    pub(crate) fn end_volume_drag(&mut self, cx: &mut Context<Self>) {
        if self.is_volume_dragging {
            self.is_volume_dragging = false;
            self.volume_preview = None;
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
    now_playing: Entity<NowPlayingState>,
    tokens: ThemeTokens,
    play_mode: PlayMode,
    playback_available: bool,
    on_toggle_play: PlayerAction,
    on_previous: PlayerAction,
    on_next: PlayerAction,
    on_cycle_mode: PlayerAction,
    on_set_volume: VolumeAction,
    on_toggle_immersive: PlayerAction,
}

impl PlayerBarView {
    // 播放条一次性接收所有回调，拆成结构体只会增加间接层。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        state: Entity<PlayerBarState>,
        progress: Entity<ProgressBarView>,
        now_playing: Entity<NowPlayingState>,
        tokens: ThemeTokens,
        play_mode: PlayMode,
        playback_available: bool,
        on_toggle_play: impl Fn(&mut App) + 'static,
        on_previous: impl Fn(&mut App) + 'static,
        on_next: impl Fn(&mut App) + 'static,
        on_cycle_mode: impl Fn(&mut App) + 'static,
        on_set_volume: impl Fn(f32, &mut App) + 'static,
        on_toggle_immersive: impl Fn(&mut App) + 'static,
    ) -> Self {
        Self {
            state,
            progress,
            now_playing,
            tokens,
            play_mode,
            playback_available,
            on_toggle_play: Arc::new(on_toggle_play),
            on_previous: Arc::new(on_previous),
            on_next: Arc::new(on_next),
            on_cycle_mode: Arc::new(on_cycle_mode),
            on_set_volume: Arc::new(on_set_volume),
            on_toggle_immersive: Arc::new(on_toggle_immersive),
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
        let state = self.state.clone();
        let (current_track, snapshot, volume, volume_dragging, volume_hovered) = {
            let bar = state.read(cx);
            (
                bar.current_track.clone(),
                bar.snapshot(),
                bar.effective_volume(),
                bar.is_volume_dragging(),
                bar.is_volume_hovered(),
            )
        };
        let progress = self.progress.clone();
        let now_playing = self.now_playing.read(cx);
        let cover = cover_art(&self.tokens, now_playing, 44.0);
        let play_mode = self.play_mode;
        let playback_available = self.playback_available;
        let on_toggle_play = Arc::clone(&self.on_toggle_play);
        let on_previous = Arc::clone(&self.on_previous);
        let on_next = Arc::clone(&self.on_next);
        let on_cycle_mode = Arc::clone(&self.on_cycle_mode);
        let on_set_volume = Arc::clone(&self.on_set_volume);
        let on_toggle_immersive = Arc::clone(&self.on_toggle_immersive);
        player_bar(
            state,
            current_track,
            snapshot,
            volume,
            volume_dragging,
            volume_hovered,
            play_mode,
            playback_available,
            &self.tokens,
            progress,
            cover,
            move |app| on_toggle_play(app),
            move |app| on_previous(app),
            move |app| on_next(app),
            move |app| on_cycle_mode(app),
            move |value, app| on_set_volume(value, app),
            move |app| on_toggle_immersive(app),
        )
    }
}

// 播放条把当前快照与全部回调一次传入，属于组合根函数。
#[allow(clippy::too_many_arguments)]
pub(crate) fn player_bar(
    state: Entity<PlayerBarState>,
    current_track: Option<TrackSummary>,
    snapshot: PlaybackSnapshot,
    volume: f32,
    volume_dragging: bool,
    volume_hovered: bool,
    play_mode: PlayMode,
    playback_available: bool,
    tokens: &ThemeTokens,
    progress: Entity<ProgressBarView>,
    cover: gpui_kit::AnyElement,
    on_toggle_play: impl Fn(&mut App) + 'static,
    on_previous: impl Fn(&mut App) + 'static,
    on_next: impl Fn(&mut App) + 'static,
    on_cycle_mode: impl Fn(&mut App) + 'static,
    on_set_volume: impl Fn(f32, &mut App) + 'static,
    on_toggle_immersive: impl Fn(&mut App) + 'static,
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
    let volume_icon = if volume <= 0.01 {
        icons::VOLUME_X
    } else if volume < 0.5 {
        icons::VOLUME_LOW
    } else {
        icons::VOLUME_HIGH
    };
    let on_set_volume = Arc::new(on_set_volume);

    // 只有左侧「封面 + 歌名」这一小块可以进沉浸页，避免整条播放条都是热区导致误触。
    let now_playing_entry = div()
        .id("enter-immersive")
        .flex()
        .items_center()
        .gap_3()
        .px_3()
        .py_2()
        .rounded(px(8.0))
        .flex_none()
        .cursor_pointer()
        .hover(move |style| style.bg(tokens_value.hover))
        .on_click(move |_, _, app| on_toggle_immersive(app))
        .child(cover)
        .child(
            div()
                .flex()
                .flex_col()
                .max_w(px(240.0))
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

    let volume_group = div()
        .flex_none()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex_none()
                .text_color(tokens.muted_foreground)
                .child(Icon::default().data(volume_icon).with_size(px(17.0))),
        )
        .child(volume_slider(
            tokens,
            volume,
            volume_dragging,
            volume_hovered,
            state,
            on_set_volume,
        ));

    let controls = div()
        .absolute()
        .top_0()
        .bottom_0()
        .left_0()
        .right_0()
        .flex()
        .items_center()
        .justify_center()
        // 左右两组固定等宽（34 + 8 + 34），保证中间的播放键正好落在窗口中心线上。
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w(px(76.0))
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap_2()
                        .child(icon_button(
                            tokens,
                            IconButtonSpec::new_data("play-mode", mode_icon, mode_label)
                                .hit_size(34.0)
                                .icon_size(19.0),
                            move |_, app| on_cycle_mode(app),
                        ))
                        .child(icon_button(
                            tokens,
                            IconButtonSpec::new_data("previous-track", icons::SKIP_BACK, "上一首")
                                .hit_size(34.0)
                                .icon_size(19.0),
                            move |_, app| on_previous(app),
                        )),
                )
                .child(play_button(
                    tokens_value,
                    is_playing,
                    play_label,
                    playback_available,
                    move |app| on_toggle_play(app),
                ))
                .child(
                    div()
                        .w(px(76.0))
                        .flex()
                        .items_center()
                        .justify_start()
                        .gap_2()
                        .child(icon_button(
                            tokens,
                            IconButtonSpec::new_data("next-track", icons::SKIP_FORWARD, "下一首")
                                .hit_size(34.0)
                                .icon_size(19.0),
                            move |_, app| on_next(app),
                        )),
                ),
        );

    div()
        .id("player-bar")
        .relative()
        .h(px(PLAYER_BAR_HEIGHT))
        .w_full()
        .bg(tokens.status_bar)
        .child(
            div()
                .h_full()
                .w_full()
                .flex()
                .items_center()
                .px_4()
                .gap_4()
                .child(now_playing_entry)
                .child(div().flex_1())
                .child(volume_group)
                .child(controls),
        )
        // 进度层贴在播放条顶边，常态是一条细线，鼠标进入后展开成可拖动的进度条。
        .child(div().absolute().top_0().left_0().right_0().child(progress))
}

/// 横向音量滑块：与进度条同一套拖拽机制（窗口级鼠标捕获）。
fn volume_slider(
    tokens: &ThemeTokens,
    value: f32,
    dragging: bool,
    hovered: bool,
    state: Entity<PlayerBarState>,
    on_set_volume: VolumeAction,
) -> impl IntoElement {
    let tokens = *tokens;
    let value = value.clamp(0.0, 1.0);

    let bounds = Rc::new(Cell::new((0.0_f32, 1.0_f32)));
    let prepaint_bounds = Rc::clone(&bounds);
    let paint_bounds = Rc::clone(&bounds);
    let down_bounds = Rc::clone(&bounds);

    let move_state = state.clone();
    let up_state = state.clone();
    let hover_state = state.clone();
    let wheel_state = state.clone();
    let wheel_set = Arc::clone(&on_set_volume);
    let down_state = state;
    let move_on_set = Arc::clone(&on_set_volume);
    let down_on_set = Arc::clone(&on_set_volume);

    let thumb_size = if dragging { 12.0 } else { 10.0 };
    // 与进度条同一套「悬浮变粗再拖动」，但厚度低一档。
    let track_height = if hovered || dragging { 3.0 } else { 2.0 };
    const SLIDER_HEIGHT: f32 = 20.0;
    let center = SLIDER_HEIGHT / 2.0;

    div()
        .id("volume-slider")
        .relative()
        .w(px(96.0))
        .h(px(SLIDER_HEIGHT))
        .flex()
        .items_center()
        .cursor_pointer()
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(center - track_height / 2.0))
                .h(px(track_height))
                .rounded_full()
                .bg(tokens
                    .foreground
                    .opacity(if hovered || dragging { 0.28 } else { 0.18 })),
        )
        .child(
            div()
                .absolute()
                .left_0()
                .top(px(center - track_height / 2.0))
                .w(relative(value))
                .h(px(track_height))
                .rounded_full()
                .bg(tokens.foreground.opacity(0.75)),
        )
        .when(hovered || dragging, |this| {
            this.child(
                div()
                    .absolute()
                    .top(px(center - thumb_size / 2.0))
                    .left(relative(value))
                    .ml(px(-thumb_size / 2.0))
                    .size(px(thumb_size))
                    .rounded_full()
                    .bg(tokens.foreground),
            )
        })
        .when(hovered || dragging, |this| {
            this.child(
                div()
                    .absolute()
                    .top(px(-26.0))
                    .left(px(48.0))
                    .ml(px(-40.0))
                    .w(px(80.0))
                    .flex()
                    .justify_center()
                    .px_2()
                    .py_1()
                    .rounded(px(6.0))
                    .bg(tokens.foreground)
                    .text_color(tokens.background)
                    .text_size(px(11.0))
                    .child(format!("音量 {}%", (value * 100.0).round() as i32)),
            )
        })
        .child(
            canvas(
                move |bounds, _, _| {
                    prepaint_bounds.set((bounds.origin.x.as_f32(), bounds.size.width.as_f32()));
                },
                move |_, _, window, _| {
                    let (left, width) = paint_bounds.get();

                    let state = move_state.clone();
                    let on_set = Arc::clone(&move_on_set);
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, app| {
                        if phase != DispatchPhase::Capture
                            || !event.dragging()
                            || !state.read(app).is_volume_dragging()
                        {
                            return;
                        }
                        let value = slider_fraction(event.position.x.as_f32(), left, width);
                        state.update(app, |bar, cx| bar.update_volume_drag(value, cx));
                        on_set(value, app);
                    });

                    let state = up_state.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, app| {
                        if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                            return;
                        }
                        state.update(app, |bar, cx| bar.end_volume_drag(cx));
                    });
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .on_scroll(move |event, _, app| {
            let delta = match event.delta {
                gpui_kit::ScrollDelta::Pixels(point) => f32::from(point.y),
                gpui_kit::ScrollDelta::Lines(point) => -point.y * 40.0,
            };
            if delta == 0.0 {
                return;
            }
            // 实测向上滚 delta 为负，这里取反：上滚加音量、下滚减音量。
            let base = wheel_state.read(app).effective_volume();
            let next = (base - delta.signum() * 0.05).clamp(0.0, 1.0);
            wheel_state.update(app, |bar, cx| bar.begin_volume_drag(next, cx));
            wheel_set(next, app);
            wheel_state.update(app, |bar, cx| bar.end_volume_drag(cx));
            app.stop_propagation();
        })
        .on_hover(move |is_hovered, _, app| {
            let hovered = *is_hovered;
            hover_state.update(app, |bar, cx| bar.set_volume_hovered(hovered, cx));
        })
        .on_mouse_down(MouseButton::Left, move |event, _, app| {
            let (left, width) = down_bounds.get();
            let value = slider_fraction(event.position.x.as_f32(), left, width);
            down_state.update(app, |bar, cx| bar.begin_volume_drag(value, cx));
            down_on_set(value, app);
        })
}

fn slider_fraction(mouse_x: f32, bar_left: f32, bar_width: f32) -> f32 {
    ((mouse_x - bar_left) / bar_width.max(1.0)).clamp(0.0, 1.0)
}

/// 圆形主按钮：播放 / 暂停。
fn play_button(
    tokens: ThemeTokens,
    is_playing: bool,
    label: &'static str,
    available: bool,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let icon = if is_playing {
        Icon::new(gpui_kit::assets::IconName::Pause)
    } else {
        Icon::new(gpui_kit::assets::IconName::Play)
    }
    .with_size(px(19.0));

    // 播放三角视觉重心偏左，补 1px 让它在圆里居中。
    let icon_offset = if is_playing { 0.0 } else { 1.0 };

    div()
        .id("toggle-playback")
        .flex_none()
        .size(px(38.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        // 无音频设备时视觉置灰，但保留点击：点了会弹提示说明原因，
        // 比"点不动又没反馈"更好排查。
        .when(available, |this| {
            this.bg(tokens.foreground)
                .text_color(tokens.background)
                .hover(|style| style.opacity(0.92))
                .active(|style| style.opacity(0.82))
                .tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
        })
        .when(!available, |this| {
            this.bg(tokens.foreground.opacity(0.12))
                .text_color(tokens.muted_foreground)
                .tooltip(move |window, cx| {
                    Tooltip::new("当前没有可用的音频输出设备").build(window, cx)
                })
        })
        .on_click(move |_, _, app| on_click(app))
        .child(div().ml(px(icon_offset)).child(icon))
}
