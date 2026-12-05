use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, ParentElement, PathPromptOptions, Render, Styled,
    Subscription, Window, div, px,
};

use crate::base::bus::{AppEvent, HotkeyCommand, PlaybackStatus, PlayerCommand, TrayCommand};
use crate::base::config::{Config, HotkeyAction};
use crate::base::id::TrackId;
use crate::ui::actions::{UiAction, dispatch};
use crate::ui::components::hotkey_settings::{
    HotkeySettings, app_action_for_keystroke, app_global_binding_conflicts,
};
use crate::ui::components::immersive_view::ImmersiveView;
use crate::ui::components::lyrics_view::LyricsView;
use crate::ui::components::now_playing::{NowPlayingView, request_cover_load};
use crate::ui::components::player_bar::{PlayerBarState, PlayerBarView};
use crate::ui::components::progress_bar::{ProgressBarState, ProgressBarView};
use crate::ui::components::queue_panel::QueueData;
use crate::ui::components::right_panel::right_panel;
use crate::ui::components::search_box::SearchBoxState;
use crate::ui::components::settings_view::{LyricColorSettings, settings_view};
use crate::ui::components::sidebar::sidebar;
use crate::ui::components::thumbnail::ThumbnailStore;
use crate::ui::components::title_bar::title_bar;
use crate::ui::components::top_bar::top_bar;
use crate::ui::components::track_list::track_list;
use crate::ui::context::UiContext;
use crate::ui::state::{NowPlayingState, PlayMode, SidebarItem, UiState};
use crate::ui::theme::{ThemeChoice, apply_theme};

// Bound UI-thread work so event bursts cannot starve frame rendering.
const MAX_EVENTS_PER_FRAME: usize = 64;
const EVENT_POLL_INTERVAL: Duration = Duration::from_millis(100);

/// UI 线程发送播放命令的最长等待时间；Actor 卡顿时宁可报错也不冻结界面。
const PLAYER_COMMAND_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(50);

/// toast 自动消失时间。
const TOAST_DURATION: std::time::Duration = std::time::Duration::from_secs(4);

/// 全局错误提示。所有用户需要知道的失败都走这里，避免只留终端日志。
struct Toast {
    id: u64,
    message: String,
}

pub struct Root {
    context: UiContext,
    focus_handle: FocusHandle,
    progress_bar: Option<gpui_kit::Entity<ProgressBarState>>,
    progress_bar_view: Option<gpui_kit::Entity<ProgressBarView>>,
    player_bar_state: Option<Entity<PlayerBarState>>,
    player_bar_view: Option<Entity<PlayerBarView>>,
    now_playing_state: Entity<NowPlayingState>,
    now_playing_view: Option<Entity<NowPlayingView>>,
    immersive_view: Option<Entity<ImmersiveView>>,
    lyrics_view: Option<Entity<LyricsView>>,
    thumbnail_store: Option<Entity<ThumbnailStore>>,
    search_box: Option<gpui_kit::Entity<SearchBoxState>>,
    hotkey_settings: Option<Entity<HotkeySettings>>,
    hotkey_registration_failures: HashMap<HotkeyAction, (String, String)>,
    window_handle: Option<AnyWindowHandle>,
    window_focused: bool,
    window_activation: Option<Subscription>,
    initial_library_load_requested: bool,
    event_pump_started: bool,
    toast: Option<Toast>,
    toast_seq: u64,
    /// 歌词已加载到哪首曲目；事件泵靠它发现曲目变化（`TrackChanged` 从未被发出）。
    lyrics_loaded_for: Option<crate::base::id::TrackId>,
}

impl Root {
    pub fn new(context: UiContext, cx: &mut Context<Self>) -> Self {
        let now_playing_state = cx.new(|_| NowPlayingState::default());
        Self {
            context,
            focus_handle: cx.focus_handle(),
            progress_bar: None,
            progress_bar_view: None,
            player_bar_state: None,
            player_bar_view: None,
            now_playing_state,
            now_playing_view: None,
            immersive_view: None,
            lyrics_view: None,
            thumbnail_store: None,
            search_box: None,
            hotkey_settings: None,
            hotkey_registration_failures: HashMap::new(),
            window_handle: None,
            window_focused: false,
            window_activation: None,
            initial_library_load_requested: false,
            event_pump_started: false,
            toast: None,
            toast_seq: 0,
            lyrics_loaded_for: None,
        }
    }

    pub fn set_window_handle(&mut self, window_handle: AnyWindowHandle) {
        self.window_handle = Some(window_handle);
    }

    fn apply_event(&mut self, event: AppEvent, cx: &mut Context<Self>) -> Option<AppEvent> {
        let ui_state = self.context.ui.clone();
        match event {
            AppEvent::TrackChanged(id) => {
                let track = ui_state.update(cx, |state, cx| {
                    state.on_track_changed(id, true, cx);
                    state
                        .loaded_tracks
                        .iter()
                        .find(|track| track.id == id)
                        .cloned()
                });
                if let Some(track) = track {
                    self.begin_now_playing(id, track.title.clone(), track.artist.clone(), cx);
                    if let Some(player_state) = &self.player_bar_state {
                        player_state.update(cx, |state, cx| state.set_current_track(track, cx));
                    }
                    self.reload_lyrics(id, cx);
                }
                None
            }
            AppEvent::PlaybackProgress(snapshot) => {
                if let Some(player_state) = &self.player_bar_state {
                    player_state.update(cx, |state, cx| state.on_playback_snapshot(snapshot, cx));
                } else {
                    return Some(AppEvent::PlaybackProgress(snapshot));
                }
                if let Some(lyrics) = &self.lyrics_view {
                    let lyrics = lyrics.clone();
                    let position = snapshot.position;
                    lyrics.update(cx, |view, cx| view.set_position(position, cx));
                }
                None
            }
            AppEvent::PlaybackStatusChanged(status) => {
                if let Some(player_state) = &self.player_bar_state {
                    player_state
                        .update(cx, |state, cx| state.on_playback_status_changed(status, cx));
                } else {
                    return Some(AppEvent::PlaybackStatusChanged(status));
                }
                None
            }
            AppEvent::PlaybackEnded => {
                let next_track = ui_state.update(cx, |state, cx| {
                    if !state.is_active_playback_request() {
                        return None;
                    }
                    state.clear_active_playback();
                    state.request_next_track(true, cx)
                });
                if let Some(id) = next_track {
                    self.request_track_play(id, cx);
                }
                None
            }
            AppEvent::PlaybackFailed { path, reason } => {
                tracing::warn!(path = %path.display(), %reason, "playback failed");
                self.show_toast(format!("无法播放：{reason}"), cx);
                None
            }
            AppEvent::ScanFailed { reason } => {
                tracing::warn!(%reason, "library scan failed");
                self.show_toast(format!("扫描失败：{reason}"), cx);
                None
            }
            AppEvent::PlaybackSeekCompleted {
                request_id,
                position,
                succeeded,
            } => {
                ui_state.update(cx, |state, _| {
                    state.complete_manual_seek(request_id, succeeded)
                });
                if let Some(player_state) = &self.player_bar_state {
                    player_state.update(cx, |state, cx| {
                        state.on_seek_completed(request_id, position, succeeded, cx)
                    });
                } else {
                    return Some(AppEvent::PlaybackSeekCompleted {
                        request_id,
                        position,
                        succeeded,
                    });
                }
                None
            }
            AppEvent::TrayCommand(command) => {
                self.handle_tray_command(command, cx);
                None
            }
            AppEvent::HotkeyPressed(action) => {
                let config = self.context.config.read(cx);
                let is_app_conflict = self.window_focused
                    && config.global_hotkeys.get(&action).is_some_and(|binding| {
                        app_global_binding_conflicts(&config.app_hotkeys, binding)
                    });
                if is_app_conflict {
                    return None;
                }
                self.handle_hotkey_action(action, cx);
                None
            }
            AppEvent::HotkeyRegistrationFailed {
                action,
                binding,
                reason,
            } => {
                let is_current_binding = self
                    .context
                    .config
                    .read(cx)
                    .global_hotkeys
                    .get(&action)
                    .is_some_and(|current| current == &binding);
                if !is_current_binding {
                    return None;
                }
                self.hotkey_registration_failures
                    .insert(action, (binding.clone(), reason.clone()));
                if let Some(settings) = &self.hotkey_settings {
                    settings.update(cx, |settings, cx| {
                        settings.report_registration_failure(action, &binding, &reason, cx)
                    });
                }
                None
            }
            unhandled => Some(unhandled),
        }
    }

    /// 通知「正在播放」面板切歌，并启动后台详情/封面加载。
    fn begin_now_playing(
        &mut self,
        id: TrackId,
        title: String,
        artist: String,
        cx: &mut Context<Self>,
    ) {
        let generation = self
            .now_playing_state
            .update(cx, |state, cx| state.begin_track(id, title, artist, cx));
        request_cover_load(
            self.now_playing_state.clone(),
            self.context.services.library.clone(),
            id,
            generation,
            cx.svg_renderer(),
            cx.background_executor().clone(),
            cx,
        );
    }

    fn handle_tray_command(&mut self, command: TrayCommand, cx: &mut Context<Self>) {
        match command {
            TrayCommand::ToggleWindow => {
                if let Some(window_handle) = self.window_handle {
                    cx.defer(move |app| {
                        if let Err(error) = window_handle.update(app, |_, window, _| {
                            if window.is_window_active() {
                                window.minimize_window();
                            } else {
                                window.activate_window();
                            }
                        }) {
                            tracing::warn!(
                                error = %error,
                                "failed to toggle the main window from system tray"
                            );
                        }
                    });
                } else {
                    tracing::warn!("cannot toggle the main window before it has opened");
                }
            }
            TrayCommand::TogglePlayback => {
                if let Some(player_bar) = self.player_bar_state.clone() {
                    toggle_playback(
                        self.context.ui.clone(),
                        player_bar,
                        self.now_playing_state.clone(),
                        self.context.services.library.clone(),
                        self.context.services.player_commands.clone(),
                        cx,
                    );
                }
            }
            TrayCommand::PreviousTrack => {
                if let (Some(player_bar), Some(progress)) =
                    (self.player_bar_state.clone(), self.progress_bar.clone())
                {
                    previous_track(
                        self.context.ui.clone(),
                        player_bar,
                        self.now_playing_state.clone(),
                        progress,
                        self.context.services.library.clone(),
                        self.context.services.player_commands.clone(),
                        cx,
                    );
                }
            }
            TrayCommand::NextTrack => {
                if let (Some(player_bar), Some(progress)) =
                    (self.player_bar_state.clone(), self.progress_bar.clone())
                {
                    next_track(
                        self.context.ui.clone(),
                        player_bar,
                        self.now_playing_state.clone(),
                        progress,
                        self.context.services.library.clone(),
                        self.context.services.player_commands.clone(),
                        cx,
                    );
                }
            }
            TrayCommand::Quit => cx.quit(),
        }
    }

    fn handle_hotkey_action(&mut self, action: HotkeyAction, app: &mut App) {
        match action {
            HotkeyAction::PlayPause => {
                if let Some(player_bar) = self.player_bar_state.clone() {
                    toggle_playback(
                        self.context.ui.clone(),
                        player_bar,
                        self.now_playing_state.clone(),
                        self.context.services.library.clone(),
                        self.context.services.player_commands.clone(),
                        app,
                    );
                }
            }
            HotkeyAction::Prev => {
                if let (Some(player_bar), Some(progress)) =
                    (self.player_bar_state.clone(), self.progress_bar.clone())
                {
                    previous_track(
                        self.context.ui.clone(),
                        player_bar,
                        self.now_playing_state.clone(),
                        progress,
                        self.context.services.library.clone(),
                        self.context.services.player_commands.clone(),
                        app,
                    );
                }
            }
            HotkeyAction::Next => {
                if let (Some(player_bar), Some(progress)) =
                    (self.player_bar_state.clone(), self.progress_bar.clone())
                {
                    next_track(
                        self.context.ui.clone(),
                        player_bar,
                        self.now_playing_state.clone(),
                        progress,
                        self.context.services.library.clone(),
                        self.context.services.player_commands.clone(),
                        app,
                    );
                }
            }
            HotkeyAction::SeekForward | HotkeyAction::SeekBackward => {
                let (Some(player_bar), Some(progress)) =
                    (self.player_bar_state.clone(), self.progress_bar.clone())
                else {
                    return;
                };
                let snapshot = player_bar.read(app).snapshot();
                let duration = player_bar.read(app).current_track_duration();
                if duration.is_zero() {
                    return;
                }
                let step = Duration::from_secs(5);
                let target = if action == HotkeyAction::SeekForward {
                    snapshot.position.saturating_add(step).min(duration)
                } else {
                    snapshot.position.saturating_sub(step)
                };
                send_seek_from_control(
                    target,
                    progress,
                    self.context.ui.clone(),
                    self.context.services.player_commands.clone(),
                    app,
                );
                if self.window_focused {
                    let message = format!("{} / {}", format_clock(target), format_clock(duration));
                    let ui = self.context.ui.clone();
                    ui.update(app, |state, cx| state.show_osd(message, cx));
                }
            }
            HotkeyAction::VolumeUp | HotkeyAction::VolumeDown => {
                let Some(player_bar) = self.player_bar_state.as_ref() else {
                    return;
                };
                let volume = player_bar.read(app).snapshot().volume;
                let volume = if action == HotkeyAction::VolumeUp {
                    (volume + 0.1).min(1.0)
                } else {
                    (volume - 0.1).max(0.0)
                };
                if let Err(error) = self
                    .context
                    .services
                    .player_commands
                    .send_timeout(PlayerCommand::SetVolume(volume), PLAYER_COMMAND_TIMEOUT)
                {
                    tracing::error!(error = %error, "failed to send playback volume command");
                }
                if self.window_focused {
                    let percent = (volume * 100.0).round() as i32;
                    let message = if percent == 0 {
                        "静音".to_owned()
                    } else {
                        format!("音量 {percent}%")
                    };
                    let ui = self.context.ui.clone();
                    ui.update(app, |state, cx| state.show_osd(message, cx));
                }
            }
        }
    }

    fn app_hotkey_action(
        &self,
        keystroke: &gpui_kit::Keystroke,
        window: &Window,
        app: &App,
    ) -> Option<HotkeyAction> {
        if self
            .hotkey_settings
            .as_ref()
            .is_some_and(|settings| settings.read(app).is_capturing())
            || self
                .search_box
                .as_ref()
                .is_some_and(|search| search.read(app).is_focused(window, app))
        {
            return None;
        }
        let bindings = self.context.config.read(app).app_hotkeys.clone();
        app_action_for_keystroke(&bindings, keystroke)
    }

    /// 显示统一提示，4 秒后自动消失；新提示会替换旧提示。
    fn show_toast(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let id = self.toast_seq;
        self.toast = Some(Toast {
            id,
            message: message.into(),
        });
        cx.notify();

        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            executor.timer(TOAST_DURATION).await;
            let _ = this.update(cx, |root, cx| {
                if root.toast.as_ref().is_some_and(|toast| toast.id == id) {
                    root.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn start_event_pump(&mut self, cx: &mut Context<Self>) {
        if self.event_pump_started {
            return;
        }
        self.event_pump_started = true;

        let progress = cx.new(|_| ProgressBarState::new());
        self.player_bar_state = Some(cx.new(|_| PlayerBarState::new(progress.clone())));
        self.progress_bar = Some(progress);

        // 歌词视图与播放条一起创建：事件泵要能直接更新它的当前行/词。
        let config = self.context.config.clone();
        let tokens = self.context.tokens(cx);
        let seek_progress = self.progress_bar.clone();
        let seek_ui = self.context.ui.clone();
        let seek_commands = self.context.services.player_commands.clone();
        let lyrics_view = cx.new(|_| {
            LyricsView::new(tokens, move |position, app| {
                // send_seek_from_control 内部已处理「无音频设备」静默返回。
                if let Some(progress) = seek_progress.clone() {
                    send_seek_from_control(
                        position,
                        progress,
                        seek_ui.clone(),
                        seek_commands.clone(),
                        app,
                    );
                }
            })
        });
        // 只订阅配置里的歌词模式：重绘范围限制在歌词视图自身。
        lyrics_view.update(cx, |view, cx| view.watch_config(config, cx));
        self.lyrics_view = Some(lyrics_view);

        let background_executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            loop {
                background_executor.timer(EVENT_POLL_INTERVAL).await;
                let result = this.update(cx, |root, cx| {
                    root.consume_events(cx)
                });
                match result {
                    Ok(unhandled) => {
                        for event in unhandled {
                            tracing::debug!(?event, "unhandled application event");
                        }
                    }
                    Err(error) => {
                        tracing::debug!(error = %error, "event pump stopped after the root was dropped");
                        break;
                    }
                }
            }
        })
        .detach();
    }

    /// 后台加载当前曲目的歌词，避免在 UI 线程做文件与标签解析。
    fn reload_lyrics(&mut self, id: crate::base::id::TrackId, cx: &mut Context<Self>) {
        self.lyrics_loaded_for = Some(id);
        let Some(view) = self.lyrics_view.clone() else {
            return;
        };
        view.update(cx, |view, cx| view.begin_loading(cx));

        let library = self.context.services.library.clone();
        let background = cx.background_executor().clone();
        cx.spawn(async move |_, cx| {
            let lyrics = background
                .spawn(async move {
                    let details = library.get_track_details(id).ok()?;
                    crate::infrastructure::lyrics::load_lyrics(&details.path)
                        .ok()
                        .flatten()
                })
                .await;
            view.update(cx, |view, cx| view.set_lyrics(lyrics, cx));
        })
        .detach();
    }

    fn consume_events(&mut self, cx: &mut Context<Self>) -> Vec<AppEvent> {
        let receiver = self.context.services.events.clone();
        let mut unhandled = Vec::new();

        // 关键事件优先（无界通道），再用剩余额度消费进度事件。
        for event in receiver.drain(MAX_EVENTS_PER_FRAME) {
            if let Some(event) = self.apply_event(event, cx) {
                unhandled.push(event);
            }
        }

        // `AppEvent::TrackChanged` 目前没有生产端，歌词不能挂在它上面。
        // 事件泵每轮比对当前曲目，变化时才触发一次后台解析。
        let current_track = self.context.ui.read(cx).current_track_id;
        if current_track != self.lyrics_loaded_for {
            self.lyrics_loaded_for = current_track;
            if let Some(id) = current_track {
                self.reload_lyrics(id, cx);
            } else if let Some(view) = &self.lyrics_view {
                let view = view.clone();
                view.update(cx, |view, cx| view.set_lyrics(None, cx));
            }
        }

        // 播放器不可用时用户点了播放：UiState 登记一条提示，这里统一转成 toast。
        let pending_toast = self
            .context
            .ui
            .update(cx, |state, cx| state.take_pending_toast(cx));
        if let Some(message) = pending_toast {
            self.show_toast(message, cx);
        }

        let next_track = self
            .context
            .ui
            .update(cx, |state, cx| state.resolve_pending_next_track(cx));
        if let Some(id) = next_track {
            self.request_track_play(id, cx);
        }

        unhandled
    }

    fn request_track_play(&mut self, id: TrackId, cx: &mut Context<Self>) {
        request_track_play(
            id,
            self.context.ui.clone(),
            self.player_bar_state.clone(),
            self.now_playing_state.clone(),
            self.context.services.library.clone(),
            self.context.services.player_commands.clone(),
            true,
            cx,
        );
    }
}

impl Focusable for Root {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let context = &self.context;
        let tokens = context.tokens(cx);
        // 提前取出浮层文案：后面的布局会把 `cx` 移进闭包。
        let hotkey_osd = context.ui.read(cx).osd().map(str::to_owned);
        if self.window_activation.is_none() {
            let focused = window.is_window_active();
            self.window_focused = focused;
            notify_hotkey_window_focus(&context.services.hotkey_updates, focused);
            let updates = context.services.hotkey_updates.clone();
            self.window_activation = Some(cx.observe_window_activation(
                window,
                move |root, window, _cx| {
                    let focused = window.is_window_active();
                    root.window_focused = focused;
                    notify_hotkey_window_focus(&updates, focused);
                },
            ));
        }
        if !self.initial_library_load_requested {
            let library_service = context.services.library.clone();
            let library_path = context.config.read(cx).library_paths.first().cloned();
            context.ui.update(cx, |state, cx| {
                state.set_library_service(library_service);
                state.set_library_path(library_path, cx);
                state.load_next_page(cx);
            });
            self.initial_library_load_requested = true;
        }
        let progress_bar = match &self.progress_bar {
            Some(progress_bar) => progress_bar.clone(),
            None => {
                let progress_bar = cx.new(|_| ProgressBarState::new());
                self.progress_bar = Some(progress_bar.clone());
                progress_bar
            }
        };
        let progress_bar_view = match &self.progress_bar_view {
            Some(progress_bar_view) => progress_bar_view.clone(),
            None => {
                let player_commands = context.services.player_commands.clone();
                let seek_ui = context.ui.clone();
                let seek_progress = progress_bar.clone();
                let progress_bar_view = cx.new(|_| {
                    ProgressBarView::new(
                        progress_bar.clone(),
                        tokens,
                        move |position, request_id, app| {
                            send_seek_command(
                                position,
                                request_id,
                                seek_progress.clone(),
                                seek_ui.clone(),
                                player_commands.clone(),
                                app,
                            );
                        },
                    )
                });
                self.progress_bar_view = Some(progress_bar_view.clone());
                progress_bar_view
            }
        };
        let player_bar_state = match &self.player_bar_state {
            Some(player_bar_state) => player_bar_state.clone(),
            None => {
                let player_bar_state = cx.new(|_| PlayerBarState::new(progress_bar.clone()));
                self.player_bar_state = Some(player_bar_state.clone());
                player_bar_state
            }
        };
        let player_bar_view = match &self.player_bar_view {
            Some(player_bar_view) => player_bar_view.clone(),
            None => {
                let view_state = player_bar_state.clone();
                let toggle_ui = context.ui.clone();
                let toggle_bar = player_bar_state.clone();
                let toggle_now_playing = self.now_playing_state.clone();
                let toggle_library = context.services.library.clone();
                let toggle_commands = context.services.player_commands.clone();
                let previous_ui = context.ui.clone();
                let previous_bar = player_bar_state.clone();
                let previous_now_playing = self.now_playing_state.clone();
                let previous_progress = progress_bar.clone();
                let previous_library = context.services.library.clone();
                let previous_commands = context.services.player_commands.clone();
                let next_ui = context.ui.clone();
                let next_bar = player_bar_state.clone();
                let next_now_playing = self.now_playing_state.clone();
                let next_progress = progress_bar.clone();
                let next_library = context.services.library.clone();
                let next_commands = context.services.player_commands.clone();
                let mode_ui = context.ui.clone();
                let volume_commands = context.services.player_commands.clone();
                let volume_ui = context.ui.clone();
                let immersive_ui = context.ui.clone();
                let play_mode = context.ui.read(cx).play_mode();
                let playback_available = context.ui.read(cx).playback_unavailable().is_none();
                let player_bar_view = cx.new(|_| {
                    PlayerBarView::new(
                        view_state,
                        progress_bar_view.clone(),
                        toggle_now_playing.clone(),
                        tokens,
                        play_mode,
                        playback_available,
                        move |app| {
                            toggle_playback(
                                toggle_ui.clone(),
                                toggle_bar.clone(),
                                toggle_now_playing.clone(),
                                toggle_library.clone(),
                                toggle_commands.clone(),
                                app,
                            );
                        },
                        move |app| {
                            previous_track(
                                previous_ui.clone(),
                                previous_bar.clone(),
                                previous_now_playing.clone(),
                                previous_progress.clone(),
                                previous_library.clone(),
                                previous_commands.clone(),
                                app,
                            );
                        },
                        move |app| {
                            next_track(
                                next_ui.clone(),
                                next_bar.clone(),
                                next_now_playing.clone(),
                                next_progress.clone(),
                                next_library.clone(),
                                next_commands.clone(),
                                app,
                            );
                        },
                        move |_app| {
                            mode_ui.update(_app, |state, cx| state.cycle_play_mode(cx));
                        },
                        move |value: f32, _app| {
                            if volume_ui.read(_app).playback_unavailable().is_some() {
                                return;
                            }
                            if let Err(error) = volume_commands.send_timeout(
                                PlayerCommand::SetVolume(value.clamp(0.0, 1.0)),
                                PLAYER_COMMAND_TIMEOUT,
                            ) {
                                tracing::error!(
                                    error = %error,
                                    "failed to send playback volume command"
                                );
                            }
                        },
                        move |_app| {
                            immersive_ui.update(_app, |state, cx| state.toggle_immersive(cx));
                        },
                    )
                });
                self.player_bar_view = Some(player_bar_view.clone());
                player_bar_view
            }
        };
        let now_playing_view = match &self.now_playing_view {
            Some(now_playing_view) => now_playing_view.clone(),
            None => {
                let now_playing_state = self.now_playing_state.clone();
                let now_playing_view = cx.new(|_| NowPlayingView::new(now_playing_state, tokens));
                self.now_playing_view = Some(now_playing_view.clone());
                now_playing_view
            }
        };
        now_playing_view.update(cx, |view, cx| view.update_tokens(tokens, cx));
        if let Some(lyrics) = &self.lyrics_view {
            let lyrics = lyrics.clone();
            lyrics.update(cx, |view, cx| view.update_tokens(tokens, cx));
        }
        let immersive_view = match &self.immersive_view {
            Some(immersive_view) => immersive_view.clone(),
            None => {
                let immersive_state = self.now_playing_state.clone();
                let exit_state = context.ui.clone();
                // 事件泵在 Root::new 后立即运行，这里已经有歌词视图。
                let lyrics = self
                    .lyrics_view
                    .clone()
                    .unwrap_or_else(|| cx.new(|_| LyricsView::new(tokens, |_, _| {})));
                let menu_config = self.context.config.clone();
                let on_toggle_mode = move |app: &mut App| {
                    menu_config.update(app, |config, _| {
                        config.lyrics_mode = config.lyrics_mode.toggled();
                        if let Err(error) = config.save() {
                            tracing::warn!(error = %error, "failed to persist lyrics mode");
                        }
                    });
                };
                let menu_config = self.context.config.clone();
                let on_toggle_display = move |app: &mut App| {
                    menu_config.update(app, |config, _| {
                        config.lyrics_display_mode = config.lyrics_display_mode.next();
                        if let Err(error) = config.save() {
                            tracing::warn!(error = %error, "failed to persist lyrics display mode");
                        }
                    });
                };
                let immersive_view = cx.new(|_| {
                    ImmersiveView::new(
                        immersive_state,
                        lyrics,
                        player_bar_view.clone(),
                        self.context.config.clone(),
                        tokens,
                        move |app| {
                            exit_state.update(app, |state, cx| state.set_immersive(false, cx));
                        },
                        on_toggle_mode,
                        on_toggle_display,
                    )
                });
                immersive_view.update(cx, |view, cx| view.watch_config(cx));
                self.immersive_view = Some(immersive_view.clone());
                immersive_view
            }
        };
        immersive_view.update(cx, |view, cx| view.update_tokens(tokens, cx));
        let thumbnail_store = match &self.thumbnail_store {
            Some(store) => store.clone(),
            None => {
                let library = context.services.library.clone();
                let executor = cx.background_executor().clone();
                let renderer = cx.svg_renderer();
                let store = cx.new(|_| ThumbnailStore::new(library, executor, renderer));
                self.thumbnail_store = Some(store.clone());
                store
            }
        };
        progress_bar_view.update(cx, |view, cx| view.update_tokens(tokens, cx));
        player_bar_view.update(cx, |view, cx| {
            view.update_tokens(tokens, cx);
            view.update_play_mode(context.ui.read(cx).play_mode(), cx);
        });
        let search_box = match &self.search_box {
            Some(search_box) => search_box.clone(),
            None => {
                let ui_state = context.ui.clone();
                let search_box = cx.new(|cx| SearchBoxState::new(window, cx, ui_state, tokens));
                self.search_box = Some(search_box.clone());
                search_box
            }
        };
        search_box.update(cx, |state, cx| state.update_tokens(tokens, cx));
        let root_focus = self.focus_handle.clone();
        let on_root_mouse_down = cx.listener(move |_, _, window, app| {
            window.focus(&root_focus, app);
        });
        let back_state = context.ui.clone();
        let left_toggle_state = context.ui.clone();
        let right_toggle_state = context.ui.clone();
        let fullscreen_state = context.ui.clone();
        let panel_kind = context.ui.read(cx).right_panel;
        let show_left_sidebar = context.ui.read(cx).show_left_sidebar;
        let show_right_panel = context.ui.read(cx).show_right_panel;
        let is_immersive = context.ui.read(cx).is_immersive;
        let selected_sidebar = context.ui.read(cx).sidebar_selection;
        let can_back = context.ui.read(cx).can_go_back();
        let is_scanning = context.ui.read(cx).is_scanning;
        let is_loading_tracks = context.ui.read(cx).is_loading_more;
        let current_search_query = context.ui.read(cx).current_search_query.clone();
        let track_state = context.ui.clone();

        let back_search_box = search_box.clone();
        let root_focus_for_back = self.focus_handle.clone();
        let on_back = move |window: &mut Window, app: &mut App| {
            let went_back = back_state.update(app, |state, cx| state.go_back(cx));
            if went_back {
                back_search_box.update(app, |state, cx| state.clear(window, cx));
                window.focus(&root_focus_for_back, app);
            }
        };
        let on_toggle_left_sidebar = move |app: &mut App| {
            left_toggle_state.update(app, |state, cx| state.toggle_left_sidebar(cx));
        };
        let panel_toggle_state = context.ui.clone();
        let on_toggle_right_panel = move |app: &mut App| {
            right_toggle_state.update(app, |state, cx| state.toggle_right_panel_visible(cx));
        };
        let on_enter_fullscreen = move |app: &mut App| {
            fullscreen_state.update(app, |state, cx| state.set_immersive(true, cx));
        };
        let on_toggle_panel_view = move |app: &mut App| {
            panel_toggle_state.update(app, |state, cx| state.toggle_right_panel_view(cx));
        };
        // 队列数据取当前已加载切片；点击行直接走播放入口（内部已做无设备守卫）。
        let queue_data = {
            let queue_ui = context.ui.read(cx);
            // 队列面板只认真实播放队列，不再读列表切片。
            let tracks = queue_ui.play_queue.clone();
            let current = queue_ui.current_track_id;
            let play_ui = context.ui.clone();
            let play_now_playing = self.now_playing_state.clone();
            let play_bar = self.player_bar_state.clone();
            let play_library = context.services.library.clone();
            let play_commands = context.services.player_commands.clone();
            QueueData {
                tracks,
                current,
                on_play: std::sync::Arc::new(move |id: TrackId, app: &mut App| {
                    request_track_play(
                        id,
                        play_ui.clone(),
                        play_bar.clone(),
                        play_now_playing.clone(),
                        play_library.clone(),
                        play_commands.clone(),
                        true,
                        app,
                    );
                }),
            }
        };
        let main_content = match selected_sidebar {
            SidebarItem::Settings => {
                let library_path = context.ui.read(cx).library_path.clone();
                let config = context.config.clone();
                let hotkey_settings = match &self.hotkey_settings {
                    Some(hotkey_settings) => hotkey_settings.clone(),
                    None => {
                        let app_bindings = context.config.read(cx).app_hotkeys.clone();
                        let global_bindings = context.config.read(cx).global_hotkeys.clone();
                        let config_state = context.config.clone();
                        let hotkey_updates = context.services.hotkey_updates.clone();
                        let hotkey_updates_for_capture = hotkey_updates.clone();
                        let hotkey_updates_for_probe = hotkey_updates.clone();
                        let registration_failures = self.hotkey_registration_failures.clone();
                        let hotkey_settings = cx.new(|cx| {
                            HotkeySettings::new(
                                cx,
                                tokens,
                                app_bindings,
                                global_bindings,
                                move |app_bindings, global_bindings, app| {
                                    let mut config_snapshot = config_state.read(app).clone();
                                    config_snapshot.app_hotkeys = app_bindings.clone();
                                    config_snapshot.global_hotkeys = global_bindings.clone();
                                    config_snapshot
                                        .save()
                                        .map_err(|error| format!("快捷键配置保存失败：{error}"))?;
                                    config_state.update(app, |config, cx| {
                                        config.app_hotkeys = app_bindings.clone();
                                        config.global_hotkeys = global_bindings.clone();
                                        cx.notify();
                                    });
                                    if let Some(updates) = &hotkey_updates {
                                        if let Err(error) = updates.send(
                                            HotkeyCommand::ReplaceBindings {
                                                app_bindings,
                                                global_bindings,
                                            },
                                        ) {
                                            tracing::error!(
                                                error = %error,
                                                "failed to send updated global hotkeys"
                                            );
                                            return Err(
                                                "配置已保存，但快捷键监听线程不可用".to_owned(),
                                            );
                                        }
                                    } else {
                                        tracing::warn!(
                                            "global hotkey thread is unavailable; saved bindings will apply on next startup"
                                        );
                                        return Err(
                                            "配置已保存，但快捷键监听线程不可用".to_owned(),
                                        );
                                    }
                                    Ok(())
                                },
                                move |app_bindings, global_bindings| {
                                    let Some(updates) = &hotkey_updates_for_probe else {
                                        return Ok(());
                                    };
                                    let (response, receiver) = crossbeam_channel::bounded(1);
                                    updates
                                        .send(HotkeyCommand::ProbeBindings {
                                            app_bindings: app_bindings.clone(),
                                            global_bindings: global_bindings.clone(),
                                            response,
                                        })
                                        .map_err(|_| {
                                            "快捷键监听线程不可用，无法预检冲突".to_owned()
                                        })?;
                                    receiver
                                        .recv_timeout(Duration::from_secs(2))
                                        .unwrap_or(Err("全局快捷键注册预检超时".to_owned()))
                                },
                                move |capturing, _app| {
                                    if let Some(updates) = &hotkey_updates_for_capture
                                        && let Err(error) = updates
                                            .send(HotkeyCommand::SetCaptureMode(capturing))
                                    {
                                        tracing::error!(
                                            error = %error,
                                            "failed to suspend or restore global hotkeys for capture"
                                        );
                                    }
                                },
                            )
                        });
                        if !registration_failures.is_empty() {
                            hotkey_settings.update(cx, |settings, cx| {
                                for (action, (binding, reason)) in registration_failures {
                                    settings
                                        .report_registration_failure(action, &binding, &reason, cx);
                                }
                            });
                        }
                        self.hotkey_settings = Some(hotkey_settings.clone());
                        hotkey_settings
                    }
                };
                hotkey_settings.update(cx, |state, cx| state.update_tokens(tokens, cx));
                let ui_state_for_tab = context.ui.clone();
                let hotkey_settings_for_tab = hotkey_settings.clone();
                let on_tab_change = move |tab, app: &mut App| {
                    hotkey_settings_for_tab.update(app, |state, cx| state.cancel_capture(cx));
                    ui_state_for_tab.update(app, |state, cx| {
                        state.navigate_settings_tab(tab, cx);
                    });
                };
                let ui_state = context.ui.clone();
                let on_select_dir = move |app: &mut App| {
                    prompt_for_library_path(config.clone(), ui_state.clone(), app);
                };
                let scan_state = context.ui.clone();
                let on_scan = move |app: &mut App| {
                    scan_state.update(app, |state, cx| state.scan_library(cx));
                };
                let theme_choice = ThemeChoice::parse(&context.config.read(cx).theme);
                let theme_config = context.config.clone();
                let on_theme_change = move |choice: ThemeChoice, app: &mut App| {
                    theme_config.update(app, |config, _| {
                        config.theme = choice.as_str().to_owned();
                        if let Err(error) = config.save() {
                            tracing::warn!(error = %error, "failed to save theme choice");
                        }
                    });
                    apply_theme(app, choice);
                };
                let lyric_colors = LyricColorSettings {
                    active: self.context.config.read(cx).lyric_active_color.clone(),
                    inactive: self.context.config.read(cx).lyric_inactive_color.clone(),
                    on_active: {
                        let config = self.context.config.clone();
                        std::sync::Arc::new(move |value: Option<String>, app: &mut App| {
                            config.update(app, |config, _| {
                                config.lyric_active_color = value.clone();
                                if let Err(error) = config.save() {
                                    tracing::warn!(error = %error, "failed to save lyric color");
                                }
                            });
                        })
                    },
                    on_inactive: {
                        let config = self.context.config.clone();
                        std::sync::Arc::new(move |value: Option<String>, app: &mut App| {
                            config.update(app, |config, _| {
                                config.lyric_inactive_color = value.clone();
                                if let Err(error) = config.save() {
                                    tracing::warn!(error = %error, "failed to save lyric color");
                                }
                            });
                        })
                    },
                };
                settings_view(
                    &tokens,
                    library_path.as_deref(),
                    is_scanning,
                    context.ui.read(cx).settings_tab,
                    theme_choice,
                    lyric_colors,
                    hotkey_settings,
                    on_tab_change,
                    on_theme_change,
                    on_select_dir,
                    on_scan,
                )
                .into_any_element()
            }
            _ => {
                let on_load_more = move |app: &mut App| {
                    track_state.update(app, |state, cx| state.load_next_page(cx));
                };
                let library = context.services.library.clone();
                let player_commands = context.services.player_commands.clone();
                let play_state = context.ui.clone();
                let player_bar_state = player_bar_state.clone();
                let play_now_playing = self.now_playing_state.clone();
                let on_play_track = move |id: TrackId, app: &mut App| {
                    request_track_play(
                        id,
                        play_state.clone(),
                        Some(player_bar_state.clone()),
                        play_now_playing.clone(),
                        library.clone(),
                        player_commands.clone(),
                        true,
                        app,
                    );
                };
                let state = context.ui.read(cx);
                track_list(
                    &tokens,
                    &state.loaded_tracks,
                    &current_search_query,
                    state.current_track_id,
                    is_loading_tracks,
                    thumbnail_store.clone(),
                    on_load_more,
                    on_play_track,
                )
                .into_any_element()
            }
        };

        let root_focus_for_element = self.focus_handle.clone();
        let mut root = div()
            .size_full()
            .overflow_hidden()
            .track_focus(&root_focus_for_element)
            .flex()
            .flex_col()
            .bg(tokens.background)
            .on_mouse_down(MouseButton::Left, on_root_mouse_down)
            .on_key_down(cx.listener(move |root, event: &KeyDownEvent, window, app| {
                if event.is_held {
                    return;
                }
                if event.keystroke.key.eq_ignore_ascii_case("escape")
                    && root.context.ui.read(app).is_immersive
                {
                    root.context
                        .ui
                        .update(app, |state, cx| state.set_immersive(false, cx));
                    app.stop_propagation();
                    return;
                }
                let Some(action) = root.app_hotkey_action(&event.keystroke, window, app) else {
                    return;
                };
                app.stop_propagation();
                root.handle_hotkey_action(action, app);
            }))
            .child(title_bar(
                &tokens,
                show_left_sidebar,
                window.is_maximized(),
                on_toggle_left_sidebar,
            ))
            .child(top_bar(
                &tokens,
                show_right_panel,
                can_back,
                on_back,
                on_toggle_right_panel,
                search_box,
            ))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(0.0))
                    .when(show_left_sidebar, |this| {
                        this.child(sidebar(
                            cx,
                            &tokens,
                            context.ui.read(cx).sidebar_selection,
                            {
                                let state = context.ui.clone();
                                move |item, app: &mut App| {
                                    dispatch(UiAction::SelectSidebar(item), &state, app);
                                }
                            },
                        ))
                    })
                    .child(main_content)
                    .when(show_right_panel, move |this| {
                        this.child(right_panel(
                            &tokens,
                            panel_kind,
                            now_playing_view,
                            queue_data,
                            on_enter_fullscreen,
                            on_toggle_panel_view,
                        ))
                    }),
            )
            .when(!is_immersive, |this| this.child(player_bar_view.clone()));

        if is_immersive {
            root = root.child(immersive_view);
        }
        if let Some(osd) = hotkey_osd {
            root = root.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .flex()
                    .justify_center()
                    .items_end()
                    .pb(px(84.0))
                    .child(
                        div()
                            .px_3()
                            .py(px(6.0))
                            .rounded(px(8.0))
                            .bg(tokens.foreground)
                            .text_color(tokens.background)
                            .text_size(px(12.0))
                            .child(osd),
                    ),
            );
        }
        if let Some(toast) = &self.toast {
            root = root.child(
                div()
                    .absolute()
                    .top(px(96.0))
                    .left(px(0.0))
                    .right(px(0.0))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .px_4()
                            .py_2()
                            .rounded(px(8.0))
                            .bg(tokens.surface)
                            .border(px(1.0))
                            .border_color(tokens.danger)
                            .text_size(px(13.0 * tokens.font_scale))
                            .text_color(tokens.danger)
                            .child(toast.message.clone()),
                    ),
            );
        }
        root
    }
}

fn notify_hotkey_window_focus(
    updates: &Option<crossbeam_channel::Sender<HotkeyCommand>>,
    focused: bool,
) {
    if let Some(updates) = updates
        && let Err(error) = updates.send(HotkeyCommand::SetWindowFocused(focused))
    {
        tracing::error!(
            error = %error,
            "failed to update global-hotkey window-focus state"
        );
    }
}

fn toggle_playback(
    ui_state: Entity<UiState>,
    player_bar_state: Entity<PlayerBarState>,
    now_playing_state: Entity<NowPlayingState>,
    library: std::sync::Arc<crate::application::LibraryService>,
    player_commands: crossbeam_channel::Sender<PlayerCommand>,
    app: &mut App,
) {
    // 没有音频设备时只提示，不发指令，也不改变界面状态。
    if ui_state.read(app).playback_unavailable().is_some() {
        ui_state.update(app, |state, cx| state.notify_playback_unavailable(cx));
        return;
    }

    let command = match player_bar_state.read(app).snapshot().status {
        PlaybackStatus::Playing => Some(PlayerCommand::Pause),
        PlaybackStatus::Paused => Some(PlayerCommand::Resume),
        PlaybackStatus::Loading => None,
        PlaybackStatus::Stopped | PlaybackStatus::Error => None,
    };
    if let Some(command) = command {
        if let Err(error) = player_commands.send_timeout(command, PLAYER_COMMAND_TIMEOUT) {
            tracing::error!(error = %error, "failed to send playback toggle command");
        }
    } else if let Some(id) = ui_state.read(app).current_track_id {
        request_track_play(
            id,
            ui_state,
            Some(player_bar_state),
            now_playing_state,
            library,
            player_commands,
            false,
            app,
        );
    }
}

fn previous_track(
    ui_state: Entity<UiState>,
    player_bar_state: Entity<PlayerBarState>,
    now_playing_state: Entity<NowPlayingState>,
    progress: Entity<ProgressBarState>,
    library: std::sync::Arc<crate::application::LibraryService>,
    player_commands: crossbeam_channel::Sender<PlayerCommand>,
    app: &mut App,
) {
    let play_mode = ui_state.read(app).play_mode();
    if play_mode == PlayMode::LoopOne {
        replay_current_track(
            ui_state,
            player_bar_state,
            now_playing_state,
            progress,
            library,
            player_commands,
            app,
        );
        return;
    }

    if play_mode == PlayMode::Shuffle {
        let id = ui_state.update(app, |state, _| state.request_previous_track());
        if let Some(id) = id {
            request_track_play(
                id,
                ui_state,
                Some(player_bar_state),
                now_playing_state,
                library,
                player_commands,
                false,
                app,
            );
        }
        return;
    }

    if player_bar_state.read(app).snapshot().position > Duration::from_secs(3) {
        send_seek_from_control(Duration::ZERO, progress, ui_state, player_commands, app);
    } else {
        let id = ui_state.update(app, |state, _| state.request_previous_track());
        if let Some(id) = id {
            request_track_play(
                id,
                ui_state,
                Some(player_bar_state),
                now_playing_state,
                library,
                player_commands,
                false,
                app,
            );
        }
    }
}

fn next_track(
    ui_state: Entity<UiState>,
    player_bar_state: Entity<PlayerBarState>,
    now_playing_state: Entity<NowPlayingState>,
    progress: Entity<ProgressBarState>,
    library: std::sync::Arc<crate::application::LibraryService>,
    player_commands: crossbeam_channel::Sender<PlayerCommand>,
    app: &mut App,
) {
    if ui_state.read(app).play_mode() == PlayMode::LoopOne {
        replay_current_track(
            ui_state,
            player_bar_state,
            now_playing_state,
            progress,
            library,
            player_commands,
            app,
        );
        return;
    }

    let id = ui_state.update(app, |state, cx| state.request_next_track(false, cx));
    if let Some(id) = id {
        request_track_play(
            id,
            ui_state,
            Some(player_bar_state),
            now_playing_state,
            library,
            player_commands,
            true,
            app,
        );
    }
}

// 播放请求要同时更新 UI 状态、播放条、正在播放面板与服务，属于组合根函数。
#[allow(clippy::too_many_arguments)]
fn request_track_play(
    id: TrackId,
    ui_state: gpui_kit::Entity<UiState>,
    player_bar_state: Option<Entity<PlayerBarState>>,
    now_playing_state: Entity<NowPlayingState>,
    library: std::sync::Arc<crate::application::LibraryService>,
    player_commands: crossbeam_channel::Sender<PlayerCommand>,
    record_history: bool,
    app: &mut App,
) {
    if ui_state.read(app).playback_unavailable().is_some() {
        ui_state.update(app, |state, cx| state.notify_playback_unavailable(cx));
        return;
    }

    let (track, generation) = ui_state.update(app, |state, cx| {
        let track = state
            .loaded_tracks
            .iter()
            .find(|track| track.id == id)
            .cloned();
        let generation = track
            .as_ref()
            .map(|_| state.on_track_changed(id, record_history, cx));
        (track, generation)
    });
    let (Some(track), Some(generation)) = (track, generation) else {
        tracing::warn!(track_id = id.raw(), "requested track is no longer loaded");
        return;
    };

    let cover_generation = now_playing_state.update(app, |state, cx| {
        state.begin_track(id, track.title.clone(), track.artist.clone(), cx)
    });
    request_cover_load(
        now_playing_state.clone(),
        library.clone(),
        id,
        cover_generation,
        app.svg_renderer(),
        app.background_executor().clone(),
        app,
    );

    if let Some(player_bar_state) = player_bar_state.as_ref() {
        player_bar_state.update(app, |state, cx| state.set_current_track(track, cx));
    }

    let background_executor = app.background_executor().clone();
    app.spawn(async move |cx| {
        let path = match background_executor
            .spawn(async move { library.get_track_path(id) })
            .await
        {
            Ok(path) => path,
            Err(error) => {
                tracing::error!(
                    track_id = id.raw(),
                    error = %error,
                    "failed to resolve track path"
                );
                return;
            }
        };

        if !ui_state.update(cx, |state, _| state.is_current_play_request(id, generation)) {
            return;
        }

        match player_commands.send_timeout(PlayerCommand::Play(path), PLAYER_COMMAND_TIMEOUT) {
            Ok(()) => {
                ui_state.update(cx, |state, _| state.mark_playback_started(id, generation));
            }
            Err(error) => {
                tracing::error!(
                    track_id = id.raw(),
                    error = %error,
                    "failed to send track to player actor"
                );
            }
        }
    })
    .detach();
}

fn send_seek_command(
    position: Duration,
    request_id: u64,
    progress: Entity<ProgressBarState>,
    ui_state: Entity<UiState>,
    player_commands: crossbeam_channel::Sender<PlayerCommand>,
    app: &mut App,
) {
    ui_state.update(app, |state, _| state.prepare_manual_seek(request_id));
    match player_commands.send_timeout(
        PlayerCommand::SeekWithId {
            position,
            request_id,
        },
        PLAYER_COMMAND_TIMEOUT,
    ) {
        Ok(()) => {}
        Err(error) => {
            progress.update(app, |state, cx| {
                state.cancel_seek(request_id, cx);
            });
            ui_state.update(app, |state, _| {
                state.complete_manual_seek(request_id, false)
            });
            tracing::error!(
                error = %error,
                "failed to send playback seek command"
            );
        }
    }
}

fn replay_current_track(
    ui_state: Entity<UiState>,
    player_bar_state: Entity<PlayerBarState>,
    now_playing_state: Entity<NowPlayingState>,
    progress: Entity<ProgressBarState>,
    library: std::sync::Arc<crate::application::LibraryService>,
    player_commands: crossbeam_channel::Sender<PlayerCommand>,
    app: &mut App,
) {
    let status = player_bar_state.read(app).snapshot().status;
    if status == PlaybackStatus::Stopped {
        if let Some(id) = ui_state.read(app).current_track_id {
            request_track_play(
                id,
                ui_state,
                Some(player_bar_state),
                now_playing_state,
                library,
                player_commands,
                false,
                app,
            );
        }
        return;
    }

    send_seek_from_control(
        Duration::ZERO,
        progress,
        ui_state,
        player_commands.clone(),
        app,
    );
    if status == PlaybackStatus::Paused
        && let Err(error) =
            player_commands.send_timeout(PlayerCommand::Resume, PLAYER_COMMAND_TIMEOUT)
    {
        tracing::error!(
            error = %error,
            "failed to resume playback after single-track restart"
        );
    }
}

fn send_seek_from_control(
    position: Duration,
    progress: Entity<ProgressBarState>,
    ui_state: Entity<UiState>,
    player_commands: crossbeam_channel::Sender<PlayerCommand>,
    app: &mut App,
) {
    // 没有音频输出时直接返回：进度条拖动不应产生「发送失败」日志。
    if ui_state.read(app).playback_unavailable().is_some() {
        return;
    }

    let request_id = progress.update(app, |state, cx| state.begin_seek(position, cx));
    send_seek_command(
        position,
        request_id,
        progress,
        ui_state,
        player_commands,
        app,
    );
}

fn prompt_for_library_path(config: Entity<Config>, ui_state: Entity<UiState>, cx: &mut App) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("选择音乐目录".into()),
    });
    cx.spawn(async move |cx| {
        let path = match paths.await {
            Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                Some(path) => path,
                None => {
                    tracing::warn!("folder picker returned no selected path");
                    return;
                }
            },
            Ok(Ok(None)) => return,
            Ok(Err(error)) => {
                tracing::error!(error = %error, "failed to open music directory picker");
                return;
            }
            Err(error) => {
                tracing::warn!(error = %error, "music directory picker response was dropped");
                return;
            }
        };

        let config_snapshot = config.update(cx, |config, _| {
            config.library_paths = vec![path.clone()];
            config.clone()
        });
        ui_state.update(cx, |state, cx| {
            state.set_library_path(Some(path.clone()), cx)
        });

        let background_executor = cx.background_executor().clone();
        background_executor
            .spawn(async move {
                if let Err(error) = config_snapshot.save() {
                    tracing::error!(error = %error, "failed to save selected music directory");
                }
            })
            .detach();
    })
    .detach();
}

/// `mm:ss` 时间文本，供快捷键浮层使用。
fn format_clock(duration: Duration) -> String {
    let seconds = duration.as_secs();
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}
