use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt, App, Context, DispatchPhase, Entity, InteractiveElement, IntoElement,
    MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement, Render, StatefulInteractiveElement,
    Styled, Window, canvas, div, px, relative,
};

use crate::base::bus::{PlaybackSessionId, PlaybackSnapshot, PlaybackStatus};
use crate::base::config::FooterInfoMode;
use crate::base::id::TrackId;
use crate::domain::audio_format::QualityTier;
use crate::domain::track::TrackSummary;
use crate::ui::components::common::{HoverTracker, IconButtonSpec, icon_button};
use crate::ui::components::now_playing::cover_art_with_radius;
use crate::ui::components::progress_bar::{ProgressBarState, ProgressBarView};
use crate::ui::context::ThemeTokens;
use crate::ui::format::format_time;
use crate::ui::icons;
use crate::ui::state::{NowPlayingState, PlayMode};

type PlayerAction = Arc<dyn Fn(&mut App) + 'static>;
type VolumeAction = Arc<dyn Fn(f32, &mut App) + 'static>;
type FavoriteToggle = Arc<dyn Fn(TrackId, bool, &mut App) + 'static>;

/// 88px，对齐 AppUI v1 播放底栏高度。
const PLAYER_BAR_HEIGHT: f32 = 88.0;

pub(crate) struct PlayerBarState {
    current_track: Option<TrackSummary>,
    /// 当前曲目的音质等级。异步查库，查到前为 `None`（不显示标签）。
    quality: Option<QualityTier>,
    snapshot: PlaybackSnapshot,
    progress: Entity<ProgressBarState>,
    /// 音量滑块是否正在拖动；拖动期间用本地预览值，避免等 Actor 回包导致手感发飘。
    is_volume_dragging: bool,
    volume_preview: Option<f32>,
    /// 鼠标是否停在音量滑块上；与进度条一致，用于浮出百分比提示。
    is_volume_hovered: bool,
    /// 播放/暂停按钮是否悬停。
    play_hovered: bool,
    /// 图标按钮的悬停跟踪器，供悬停渐变使用。
    hover_tracker: HoverTracker,
}

impl PlayerBarState {
    pub(crate) fn new(progress: Entity<ProgressBarState>) -> Self {
        Self {
            current_track: None,
            quality: None,
            snapshot: PlaybackSnapshot::default(),
            progress,
            is_volume_dragging: false,
            volume_preview: None,
            is_volume_hovered: false,
            play_hovered: false,
            hover_tracker: HoverTracker::default(),
        }
    }

    pub(crate) fn set_current_track(
        &mut self,
        track: TrackSummary,
        session: PlaybackSessionId,
        cx: &mut Context<Self>,
    ) {
        self.current_track = Some(track);
        // 换歌时先清掉上一条的音质标签，等异步查询回来再显示，
        // 避免新歌短暂挂着上一首的 HR/SQ 标签。
        self.quality = None;
        self.snapshot = PlaybackSnapshot {
            status: PlaybackStatus::Loading,
            session,
            revision: 0,
            ..PlaybackSnapshot::default()
        };
        let total = self
            .current_track
            .as_ref()
            .map_or(Duration::ZERO, |track| track.duration);
        self.progress
            .update(cx, |progress, cx| progress.reset_position(total, cx));
        cx.notify();
    }

    /// 音质查询完成：只在确实变化时重绘。
    ///
    /// 带上查询时的曲目 id，与当前曲目比对——慢查询回来时用户可能已经切歌，
    /// 旧标签绝不能贴到新歌上。
    pub(crate) fn set_quality(
        &mut self,
        track_id: TrackId,
        quality: Option<QualityTier>,
        cx: &mut Context<Self>,
    ) {
        if self.current_track.as_ref().map(|track| track.id) != Some(track_id) {
            return;
        }
        if self.quality != quality {
            self.quality = quality;
            cx.notify();
        }
    }

    pub(crate) fn on_playback_snapshot(
        &mut self,
        snapshot: PlaybackSnapshot,
        cx: &mut Context<Self>,
    ) -> bool {
        if snapshot.session != self.snapshot.session || snapshot.revision <= self.snapshot.revision
        {
            return false;
        }
        let visible_state_changed = self.snapshot.status != snapshot.status
            || self.snapshot.position.as_secs() != snapshot.position.as_secs()
            || self.snapshot.volume != snapshot.volume;
        self.snapshot = snapshot;
        // ProgressBarState applies the drag/pending-seek preview lock, not the bar:
        // status and volume stay current while the user is dragging.
        self.update_progress(cx);
        if visible_state_changed {
            cx.notify();
        }
        true
    }

    pub(crate) fn on_seek_completed(
        &mut self,
        session: PlaybackSessionId,
        revision: u64,
        request_id: u64,
        position: Duration,
        succeeded: bool,
        cx: &mut Context<Self>,
    ) {
        if session != self.snapshot.session {
            return;
        }
        let total = self
            .current_track
            .as_ref()
            .map_or(Duration::ZERO, |track| track.duration);
        // Progress sent before/at the seek has not taken effect yet. It may keep
        // the drag preview locked, but a newer frame (including a mismatched
        // acknowledgement before its cause) cannot undo a drag the user started later.
        let completed = self.progress.update(cx, |progress, cx| {
            progress.complete_seek(request_id, position, succeeded, cx)
        });
        if completed {
            if succeeded && revision >= self.snapshot.revision {
                self.snapshot.position = position.min(total);
                self.snapshot.revision = revision;
            }
            // On failure, or a late acknowledgement of an older seek, the snapshot
            // remains the newest actor-reported one (never the abandoned preview).
            self.update_progress(cx);
            cx.notify();
        }
    }

    pub(crate) fn on_playback_status_changed(
        &mut self,
        session: PlaybackSessionId,
        revision: u64,
        status: PlaybackStatus,
        cx: &mut Context<Self>,
    ) {
        if session != self.snapshot.session || revision <= self.snapshot.revision {
            return;
        }
        self.snapshot.revision = revision;
        if self.snapshot.status != status {
            self.snapshot.status = status;
            cx.notify();
        }
    }

    pub(crate) fn on_play_request_failed(
        &mut self,
        session: PlaybackSessionId,
        cx: &mut Context<Self>,
    ) {
        if session == self.snapshot.session && self.snapshot.status == PlaybackStatus::Loading {
            self.snapshot.session = PlaybackSessionId::default();
            self.snapshot.status = PlaybackStatus::Error;
            cx.notify();
        }
    }

    /// A seek rejected locally never reached the actor. Unlock the preview and
    /// repaint from the last confirmed playback position (not the drag preview).
    pub(crate) fn on_seek_send_failed(&mut self, request_id: u64, cx: &mut Context<Self>) {
        let completed = self
            .progress
            .update(cx, |progress, cx| progress.cancel_seek(request_id, cx));
        self.update_progress(cx);
        if completed {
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

    /// 记录图标按钮的悬停变化。
    pub(crate) fn set_hovered_button(&mut self, id: Option<&'static str>, cx: &mut Context<Self>) {
        if self.hover_tracker.update(id) {
            cx.notify();
        }
    }

    /// 播放按钮悬停状态。只影响透明度，不动布局。
    pub(crate) fn set_play_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if self.play_hovered != hovered {
            self.play_hovered = hovered;
            cx.notify();
        }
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

    #[cfg(test)]
    pub(crate) fn progress_locked_for_test(&self, cx: &App) -> bool {
        self.progress.read(cx).is_interaction_locked()
    }

    #[cfg(test)]
    pub(crate) fn progress_position_for_test(&self, cx: &App) -> Duration {
        let total = self.current_track_duration();
        Duration::from_secs_f64(total.as_secs_f64() * self.progress.read(cx).value_for_test())
    }

    /// 收藏切换后同步播放底栏当前曲目的收藏标记。
    pub(crate) fn set_favorite_flag(
        &mut self,
        id: TrackId,
        favorite: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(track) = self.current_track.as_mut()
            && track.id == id
            && track.favorite != favorite
        {
            track.favorite = favorite;
            cx.notify();
        }
    }

    /// 沉浸页读取的播放进度快照：(当前位置, 总时长, 是否正在播放)。
    pub(crate) fn immersive_progress(&self) -> (Duration, Duration, bool) {
        let total = self.current_track_duration();
        let position = if total.is_zero() {
            Duration::ZERO
        } else {
            self.snapshot.position.min(total)
        };
        let playing = matches!(self.snapshot.status, PlaybackStatus::Playing);
        (position, total, playing)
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
    on_toggle_queue: PlayerAction,
    on_favorite: FavoriteToggle,
    on_open_equalizer: PlayerAction,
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
        on_toggle_queue: impl Fn(&mut App) + 'static,
        on_favorite: impl Fn(TrackId, bool, &mut App) + 'static,
        on_open_equalizer: impl Fn(&mut App) + 'static,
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
            on_toggle_queue: Arc::new(on_toggle_queue),
            on_favorite: Arc::new(on_favorite),
            on_open_equalizer: Arc::new(on_open_equalizer),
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
        let (
            current_track,
            current_quality,
            snapshot,
            volume,
            volume_dragging,
            volume_hovered,
            play_hovered,
            hover_tracker,
        ) = {
            let bar = state.read(cx);
            (
                bar.current_track.clone(),
                bar.quality,
                bar.snapshot(),
                bar.effective_volume(),
                bar.is_volume_dragging(),
                bar.is_volume_hovered(),
                bar.play_hovered,
                bar.hover_tracker,
            )
        };
        let progress = self.progress.clone();
        let now_playing = self.now_playing.read(cx);
        // 50px：播放底栏 88px 高，封面与原型一致；圆形封面按设置取正圆半径。
        let cover_radius = if self.tokens.player_cover_circle || self.tokens.player_cover_vinyl {
            25.0
        } else {
            (50.0_f32 * 0.05).clamp(8.0, 20.0)
        };
        let is_vinyl = self.tokens.player_cover_vinyl;
        let cover = if is_vinyl {
            div()
                .relative()
                .size(px(50.0))
                .flex_none()
                .child(cover_art_with_radius(
                    &self.tokens,
                    now_playing,
                    50.0,
                    cover_radius,
                ))
                .child(
                    div()
                        .absolute()
                        .top(px(0.0))
                        .left(px(0.0))
                        .size(px(50.0))
                        .rounded_full()
                        .border(px(2.0))
                        .border_color(self.tokens.palette.bg.opacity(0.55)),
                )
                .into_any_element()
        } else {
            cover_art_with_radius(&self.tokens, now_playing, 50.0, cover_radius)
        };
        let play_mode = self.play_mode;
        let playback_available = self.playback_available;
        let on_toggle_play = Arc::clone(&self.on_toggle_play);
        let on_previous = Arc::clone(&self.on_previous);
        let on_next = Arc::clone(&self.on_next);
        let on_cycle_mode = Arc::clone(&self.on_cycle_mode);
        let on_set_volume = Arc::clone(&self.on_set_volume);
        let on_toggle_immersive = Arc::clone(&self.on_toggle_immersive);
        let hover_state = self.state.clone();
        let on_toggle_queue = Arc::clone(&self.on_toggle_queue);
        let on_favorite = Arc::clone(&self.on_favorite);
        let on_open_equalizer = Arc::clone(&self.on_open_equalizer);
        player_bar(
            state,
            current_track,
            current_quality,
            snapshot,
            volume,
            volume_dragging,
            volume_hovered,
            play_hovered,
            hover_tracker,
            move |id, app| {
                hover_state.update(app, |bar, cx| bar.set_hovered_button(id, cx));
            },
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
            move |app| on_toggle_queue(app),
            move |id, favorite, app| on_favorite(id, favorite, app),
            move |app| on_open_equalizer(app),
        )
    }
}

// 播放条把当前快照与全部回调一次传入，属于组合根函数。
#[allow(clippy::too_many_arguments)]
pub(crate) fn player_bar(
    state: Entity<PlayerBarState>,
    current_track: Option<TrackSummary>,
    current_quality: Option<QualityTier>,
    snapshot: PlaybackSnapshot,
    volume: f32,
    volume_dragging: bool,
    volume_hovered: bool,
    play_hovered: bool,
    hover_tracker: HoverTracker,
    on_hover_button: impl Fn(Option<&'static str>, &mut App) + 'static,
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
    on_toggle_queue: impl Fn(&mut App) + 'static,
    on_favorite: impl Fn(TrackId, bool, &mut App) + 'static,
    on_open_equalizer: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let tokens_value = *tokens;
    let favorite_target = current_track
        .as_ref()
        .map(|track| (track.id, track.favorite));
    let favorite_cb = std::sync::Arc::new(on_favorite);
    let equalizer_cb = std::sync::Arc::new(on_open_equalizer);
    let info_mode = tokens_value.footer_info_mode;
    let text_size = px(13.0 * tokens.font_scale);
    let sub_size = px(12.0 * tokens.font_scale);
    let total_duration = current_track
        .as_ref()
        .map_or(Duration::ZERO, |track| track.duration);
    let position = snapshot.position.min(total_duration);
    let position_text = format_time(position);
    let total_text = format_time(total_duration);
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
    let on_hover_button = std::rc::Rc::new(on_hover_button);
    let play_state = state.clone();
    let on_toggle_immersive = Arc::new(on_toggle_immersive);
    let immersive_for_entry = Arc::clone(&on_toggle_immersive);

    // 只有左侧「封面 + 歌名」这一小块可以进沉浸页，避免整条播放条都是热区导致误触。
    let now_playing_entry = div()
        .id("enter-immersive")
        .flex()
        .items_center()
        .gap(px(12.0))
        .px(px(8.0))
        .py(px(6.0))
        .rounded(px(10.0))
        .flex_1()
        .min_w(px(0.0))
        .cursor_pointer()
        .hover(move |style| style.bg(tokens_value.hover))
        .on_click(move |_, _, app| immersive_for_entry(app))
        .child(cover)
        .when(info_mode != FooterInfoMode::Hidden, |this| {
            this.child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .child(
                        div()
                            .text_size(text_size)
                            .text_color(tokens.foreground)
                            .truncate()
                            .child(title),
                    )
                    .when(info_mode == FooterInfoMode::Full, |this| {
                        this.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(sub_size)
                                        .text_color(tokens.muted_foreground)
                                        .truncate()
                                        .child(artist),
                                )
                                // 音质标签：没有结果（无曲目或查询未完成）时不渲染、不占位。
                                .children(current_quality.map(|tier| {
                                    div()
                                        .flex_none()
                                        .px(px(4.0))
                                        .rounded(px(3.0))
                                        .border(px(1.0))
                                        .border_color(tokens.accent.opacity(0.35))
                                        .text_size(tokens.font_micro())
                                        .text_color(tokens.accent)
                                        .child(tier.label())
                                })),
                        )
                    }),
            )
        });

    let queue_button = div()
        .flex()
        .items_center()
        .child(icon_button(
            tokens,
            IconButtonSpec::new_data("player-bar-equalizer", icons::SLIDERS, "均衡器")
                .hit_size(30.0)
                .icon_size(16.0),
            hover_tracker.state_for("player-bar-equalizer"),
            {
                let on_hover_button = std::rc::Rc::clone(&on_hover_button);
                move |hovered, app| {
                    on_hover_button(
                        if hovered {
                            Some("player-bar-equalizer")
                        } else {
                            None
                        },
                        app,
                    );
                }
            },
            {
                let equalizer_cb = std::sync::Arc::clone(&equalizer_cb);
                move |_, app| equalizer_cb(app)
            },
        ))
        .child(icon_button(
            tokens,
            IconButtonSpec::new_data("player-bar-queue", icons::QUEUE, "播放队列")
                .hit_size(30.0)
                .icon_size(16.0),
            hover_tracker.state_for("player-bar-queue"),
            {
                let on_hover_button = std::rc::Rc::clone(&on_hover_button);
                move |hovered, app| {
                    on_hover_button(
                        if hovered {
                            Some("player-bar-queue")
                        } else {
                            None
                        },
                        app,
                    );
                }
            },
            move |_, app| on_toggle_queue(app),
        ));

    let immersive_button = icon_button(
        tokens,
        IconButtonSpec::new_data("player-bar-immersive", icons::MONITOR_PLAY, "进入沉浸页")
            .hit_size(30.0)
            .icon_size(16.0),
        hover_tracker.state_for("player-bar-immersive"),
        {
            let on_hover_button = std::rc::Rc::clone(&on_hover_button);
            move |hovered, app| {
                on_hover_button(
                    if hovered {
                        Some("player-bar-immersive")
                    } else {
                        None
                    },
                    app,
                );
            }
        },
        move |_, app| on_toggle_immersive(app),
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
                .child(Icon::default().data(volume_icon).with_size(px(16.0))),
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
        .flex()
        .items_center()
        .gap(px(tokens_value.player_button_gap.clamp(2.0, 16.0)))
        .justify_center()
        // 左右两组固定等宽（34 + 8 + 34），保证中间的播放键正好落在中栏中心。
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
                            IconButtonSpec::new_data("previous-track", icons::SKIP_BACK, "上一首")
                                .hit_size(34.0)
                                .icon_size(19.0),
                            hover_tracker.state_for("previous-track"),
                            {
                                let on_hover_button = std::rc::Rc::clone(&on_hover_button);
                                move |hovered, app| {
                                    on_hover_button(
                                        if hovered {
                                            Some("previous-track")
                                        } else {
                                            None
                                        },
                                        app,
                                    );
                                }
                            },
                            move |_, app| on_previous(app),
                        )),
                )
                .child({
                    let pressed_state = play_state;
                    play_button(
                        tokens_value,
                        is_playing,
                        play_label,
                        playback_available,
                        play_hovered,
                        move |hovered, app| {
                            pressed_state.update(app, |bar, cx| bar.set_play_hovered(hovered, cx));
                        },
                        move |app| on_toggle_play(app),
                    )
                })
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
                            hover_tracker.state_for("next-track"),
                            {
                                let on_hover_button = std::rc::Rc::clone(&on_hover_button);
                                move |hovered, app| {
                                    on_hover_button(
                                        if hovered { Some("next-track") } else { None },
                                        app,
                                    );
                                }
                            },
                            move |_, app| on_next(app),
                        ))
                        .child(icon_button(
                            tokens,
                            IconButtonSpec::new_data("play-mode", mode_icon, mode_label)
                                .hit_size(34.0)
                                .icon_size(18.0),
                            hover_tracker.state_for("play-mode"),
                            {
                                let on_hover_button = std::rc::Rc::clone(&on_hover_button);
                                move |hovered, app| {
                                    on_hover_button(
                                        if hovered { Some("play-mode") } else { None },
                                        app,
                                    );
                                }
                            },
                            move |_, app| on_cycle_mode(app),
                        )),
                ),
        );

    div()
        .id("player-bar")
        .relative()
        .h(px(PLAYER_BAR_HEIGHT))
        .w_full()
        .bg(tokens.palette.surface)
        .border_t(px(1.0))
        .border_color(tokens.palette.border)
        .child(
            div()
                .h_full()
                .w_full()
                .flex()
                .items_center()
                .gap(px(16.0))
                .px(px(20.0))
                // 左 30%：封面 + 信息
                .child(
                    div()
                        .w(relative(0.30))
                        .min_w(px(206.0))
                        .flex_none()
                        .flex()
                        .items_center()
                        .child(now_playing_entry)
                        .child({
                            let favorite_cb = std::sync::Arc::clone(&favorite_cb);
                            let is_favorite = favorite_target.is_some_and(|(_, favorite)| favorite);
                            icon_button(
                                tokens,
                                IconButtonSpec::new_data(
                                    "player-bar-favorite",
                                    if is_favorite {
                                        icons::HEART_FILLED
                                    } else {
                                        icons::HEART
                                    },
                                    "收藏",
                                )
                                .hit_size(30.0)
                                .icon_size(17.0)
                                .active(is_favorite),
                                hover_tracker.state_for("player-bar-favorite"),
                                {
                                    let on_hover_button = std::rc::Rc::clone(&on_hover_button);
                                    move |hovered, app| {
                                        on_hover_button(
                                            if hovered {
                                                Some("player-bar-favorite")
                                            } else {
                                                None
                                            },
                                            app,
                                        );
                                    }
                                },
                                move |_, app| {
                                    if let Some((id, favorite)) = favorite_target {
                                        favorite_cb(id, !favorite, app);
                                    }
                                },
                            )
                        }),
                )
                // 中 1fr：控制 + 内嵌进度条
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.0))
                        .max_w(px(620.0))
                        .items_center()
                        .justify_center()
                        .gap(px(3.0))
                        .child(controls)
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .flex_none()
                                        .text_size(tokens.font_micro())
                                        .text_color(tokens.palette.text_3)
                                        .when_some(tokens.font_mono, |this, mono| {
                                            this.font_family(mono)
                                        })
                                        .child(position_text),
                                )
                                .child(div().flex_1().min_w(px(0.0)).child(progress))
                                .child(
                                    div()
                                        .flex_none()
                                        .text_size(tokens.font_micro())
                                        .text_color(tokens.palette.text_3)
                                        .when_some(tokens.font_mono, |this, mono| {
                                            this.font_family(mono)
                                        })
                                        .child(total_text),
                                ),
                        ),
                )
                // 右 30%：沉浸页 / 队列 / 音量
                .child(
                    div()
                        .w(relative(0.30))
                        .min_w(px(206.0))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(px(4.0))
                        .child(immersive_button)
                        .child(queue_button)
                        .child(volume_group),
                ),
        )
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

    // 滑块在拖动时放大到 14px，静止 10px：足够点中，又不会在细条上显得笨重。
    let thumb_size = if dragging { 14.0 } else { 10.0 };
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
                    .text_size(tokens.font_micro())
                    // 百分比数字用等宽，避免数值变化时气泡宽度跳动。
                    .when_some(tokens.font_mono, |this, mono| this.font_family(mono))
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
    hovered: bool,
    on_hover: impl Fn(bool, &mut App) + 'static,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let hover_handler = std::sync::Arc::new(on_hover);

    let icon = if is_playing {
        Icon::new(gpui_kit::assets::IconName::Pause)
    } else {
        Icon::new(gpui_kit::assets::IconName::Play)
    }
    // 19px：规范图标档位是 16/20/24/28，这里刻意取 19——38px 圆形主按钮里
    // 20px 会顶到边缘、16px 又偏小，19px 是实测最均衡的值。
    .with_size(px(19.0));

    // 播放三角视觉重心偏左，补 1px 让它在圆里居中。
    let icon_offset = if is_playing { 0.0 } else { 1.0 };

    div()
        .id("toggle-playback")
        .flex_none()
        .size(px(40.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        // 无音频设备时视觉置灰，但保留点击：点了会弹提示说明原因。
        .when(available, |this| {
            this.bg(tokens.palette.accent)
                .text_color(tokens.palette.accent_fg)
                .tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
        })
        .when(!available, |this| {
            this.bg(tokens.palette.text_3.opacity(0.3))
                .text_color(tokens.palette.text_3)
                .tooltip(move |window, cx| {
                    Tooltip::new("当前没有可用的音频输出设备").build(window, cx)
                })
        })
        // 按下反馈用 GPUI 的 active 样式：不触发状态变更，也就不会重挂载元素，
        // 避免 mouse down 后元素被替换导致 on_click 收不到配对事件。
        .active(move |style| style.opacity(0.82))
        .on_hover(move |hovering, _, app| hover_handler(*hovering, app))
        .on_click(move |_, _, app| on_click(app))
        .child(div().ml(px(icon_offset)).child(icon))
        // 按压反馈只改透明度：不触发布局，80ms 内变暗一点再回弹。
        .with_animation(
            gpui_kit::SharedString::from(format!("play-hover-{hovered}")),
            Animation::new(std::time::Duration::from_millis(100)),
            move |el, delta| {
                // 只做悬停渐变；反向时从 0.92 回到 1.0。
                let (from, to) = if hovered { (1.0, 0.92) } else { (0.92, 1.0) };
                el.opacity(from + (to - from) * delta)
            },
        )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::base::id::TrackId;
    use crate::domain::audio_format::QualityTier;
    use gpui_kit::AppContext as _;

    fn summary() -> TrackSummary {
        TrackSummary {
            id: TrackId::from_raw(1),
            title: "test".to_owned(),
            artist: "artist".to_owned(),
            album: "album".to_owned(),
            duration: Duration::from_secs(60),
            favorite: false,
            quality: QualityTier::Standard,
        }
    }

    fn cue(session: u64, revision: u64, status: PlaybackStatus, seconds: u64) -> PlaybackSnapshot {
        PlaybackSnapshot {
            status,
            session: PlaybackSessionId::from_raw(session),
            revision,
            position: Duration::from_secs(seconds),
            volume: 1.0,
        }
    }

    fn harness() -> (Entity<PlayerBarState>, gpui_kit::TestAppContext) {
        let app = gpui_kit::TestAppContext::single();
        let bar = app.update(|cx| {
            let progress = cx.new(|_| ProgressBarState::new());
            cx.new(|cx| {
                let mut bar = PlayerBarState::new(progress);
                bar.set_current_track(summary(), PlaybackSessionId::from_raw(1), cx);
                bar
            })
        });
        (bar, app)
    }

    #[test]
    fn loading_rejects_old_session_and_old_revision_frames() {
        let (bar, app) = harness();
        let mut results = Vec::new();
        app.update(|cx| {
            bar.update(cx, |state, cx| {
                results
                    .push(state.on_playback_snapshot(cue(0, 100, PlaybackStatus::Playing, 30), cx));
                results
                    .push(state.on_playback_snapshot(cue(2, 100, PlaybackStatus::Playing, 30), cx));
                results
                    .push(state.on_playback_snapshot(cue(1, 0, PlaybackStatus::Stopped, 30), cx));
                let accepted =
                    state.on_playback_snapshot(cue(1, 3, PlaybackStatus::Playing, 4), cx);
                assert!(accepted);
                results.push(accepted);
                assert!(!state.on_playback_snapshot(cue(1, 3, PlaybackStatus::Playing, 5), cx));
                assert!(!state.on_playback_snapshot(cue(1, 2, PlaybackStatus::Playing, 20), cx));
                assert_eq!(state.snapshot.position, Duration::from_secs(4));
                assert_eq!(state.snapshot.status, PlaybackStatus::Playing);
                assert!(state.on_playback_snapshot(cue(1, 4, PlaybackStatus::Paused, 10), cx));
                assert_eq!(state.snapshot.status, PlaybackStatus::Paused);
                assert_eq!(state.snapshot.position, Duration::from_secs(10));
            });
        });
        assert_eq!(results, vec![false, false, false, true]);
    }

    #[test]
    fn seek_failure_unlocks_and_restores_actor_position_not_drag_preview() {
        let (bar, app) = harness();
        app.update(|cx| {
            bar.update(cx, |state, cx| {
                state.on_playback_snapshot(cue(1, 4, PlaybackStatus::Playing, 20), cx);
                let request_id = state
                    .progress
                    .update(cx, |p, _| p.test_begin_seek(Duration::from_secs(40)));
                // While pending, status still moves but the preview stays at 40s.
                state.on_playback_snapshot(cue(1, 5, PlaybackStatus::Paused, 21), cx);
                assert_eq!(state.snapshot.status, PlaybackStatus::Paused);
                state.on_seek_completed(
                    PlaybackSessionId::from_raw(1),
                    6,
                    request_id,
                    Duration::from_secs(40),
                    false,
                    cx,
                );
                assert_eq!(state.snapshot.position, Duration::from_secs(21));
                assert!(!state.progress.read(cx).is_interaction_locked());
                // The next valid frame moves the UI again; no stale ack can undo it.
                state.on_seek_completed(
                    PlaybackSessionId::from_raw(1),
                    5,
                    request_id,
                    Duration::from_secs(40),
                    false,
                    cx,
                );
                state.on_playback_snapshot(cue(1, 7, PlaybackStatus::Playing, 22), cx);
                assert_eq!(state.snapshot.position, Duration::from_secs(22));
                assert!(!state.progress.read(cx).is_interaction_locked());
            });
        });
    }

    #[test]
    fn consecutive_seeks_are_resolved_independently() {
        let (bar, app) = harness();
        app.update(|cx| {
            bar.update(cx, |state, cx| {
                state.on_playback_snapshot(cue(1, 4, PlaybackStatus::Playing, 20), cx);
                let first = state
                    .progress
                    .update(cx, |p, _| p.test_begin_seek(Duration::from_secs(10)));
                state.on_playback_snapshot(cue(1, 5, PlaybackStatus::Playing, 20), cx);
                state.on_seek_completed(
                    PlaybackSessionId::from_raw(1),
                    6,
                    first,
                    Duration::from_secs(10),
                    true,
                    cx,
                );
                assert_eq!(state.snapshot.position, Duration::from_secs(10));
                let second = state
                    .progress
                    .update(cx, |p, _| p.test_begin_seek(Duration::from_secs(30)));
                state.on_playback_snapshot(cue(1, 7, PlaybackStatus::Playing, 11), cx);
                state.on_seek_completed(
                    PlaybackSessionId::from_raw(1),
                    8,
                    second,
                    Duration::from_secs(30),
                    true,
                    cx,
                );
                assert_eq!(state.snapshot.position, Duration::from_secs(30));
                assert!(!state.progress.read(cx).is_interaction_locked());
                state.on_seek_completed(
                    PlaybackSessionId::from_raw(1),
                    9,
                    first,
                    Duration::from_secs(10),
                    true,
                    cx,
                );
                state.on_playback_snapshot(cue(1, 9, PlaybackStatus::Playing, 31), cx);
                assert_eq!(state.snapshot.position, Duration::from_secs(31));
            });
        });
    }

    #[test]
    fn local_seek_send_failure_repaints_confirmed_position_and_unlocks_preview() {
        let (bar, app) = harness();
        app.update(|cx| {
            bar.update(cx, |state, cx| {
                state.on_playback_snapshot(cue(1, 4, PlaybackStatus::Playing, 20), cx);
                let request_id = state
                    .progress
                    .update(cx, |p, _| p.test_begin_seek(Duration::from_secs(40)));
                // The progress bar shows the target while the confirmed snapshot
                // remains 20s. Sending never happened; only local cancel occurs.
                state.on_playback_snapshot(cue(1, 5, PlaybackStatus::Playing, 20), cx);
                assert_eq!(
                    state.progress_position_for_test(cx),
                    Duration::from_secs(40)
                );
                state.on_seek_send_failed(request_id, cx);
                assert!(!state.progress.read(cx).is_interaction_locked());
                assert_eq!(
                    state.progress_position_for_test(cx),
                    Duration::from_secs(20),
                    "cancelled seek must show actor's last confirmed position, not its old drag preview"
                );
                assert_eq!(state.snapshot.position, Duration::from_secs(20));
            });
        });
    }

    #[test]
    fn a_new_pending_seek_is_not_unlocked_by_an_ack_for_the_previous_seek() {
        let (bar, app) = harness();
        app.update(|cx| {
            bar.update(cx, |state, cx| {
                state.on_playback_snapshot(cue(1, 4, PlaybackStatus::Playing, 20), cx);
                let first = state
                    .progress
                    .update(cx, |p, _| p.test_begin_seek(Duration::from_secs(30)));
                state.on_playback_snapshot(cue(1, 5, PlaybackStatus::Playing, 20), cx);
                let second = state
                    .progress
                    .update(cx, |p, _| p.test_begin_seek(Duration::from_secs(40)));
                assert_ne!(first, second);
                state.on_seek_completed(
                    PlaybackSessionId::from_raw(1),
                    6,
                    first,
                    Duration::from_secs(30),
                    true,
                    cx,
                );
                assert!(
                    state.progress.read(cx).is_interaction_locked(),
                    "old ack must not unlock the new pending seek"
                );
                assert_eq!(
                    state.progress_position_for_test(cx),
                    Duration::from_secs(40)
                );
            });
        });
    }
}
