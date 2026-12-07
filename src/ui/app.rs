use std::time::Duration;

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AppContext, Context, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, PathPromptOptions,
    Render, Styled, Subscription, Window, div, px,
};

use crate::base::bus::{AppEvent, HotkeyCommand, PlayerCommand, TrayCommand};
use crate::base::config::{Config, HotkeyAction};
use crate::base::id::TrackId;
use crate::ui::actions::{UiAction, dispatch};
use crate::ui::components::hotkey_settings::{
    HotkeySettings, app_action_for_keystroke, app_global_binding_conflicts,
};
use crate::ui::components::immersive_view::ImmersiveView;
use crate::ui::components::lyrics_view::LyricsView;
use crate::ui::components::now_playing::NowPlayingView;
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
use crate::ui::context::{ThemeTokens, UiContext};
use crate::ui::state::{NowPlayingState, SidebarItem, UiState};
use crate::ui::theme::{ThemeChoice, apply_theme};

use crate::ui::playback::{
    PLAYER_COMMAND_TIMEOUT, PlaybackWiring, TransportAction, apply_transport, next_track,
    previous_track, request_track_play, send_seek_command, send_seek_from_control, toggle_playback,
    transport_action,
};

// Bound UI-thread work so event bursts cannot starve frame rendering.
const MAX_EVENTS_PER_FRAME: usize = 64;
const EVENT_POLL_INTERVAL: Duration = Duration::from_millis(100);

/// toast 自动消失时间。
const TOAST_DURATION: std::time::Duration = std::time::Duration::from_secs(4);

/// 全局错误提示。所有用户需要知道的失败都走这里，避免只留终端日志。
struct Toast {
    id: u64,
    message: String,
}

/// 根视图。
///
/// 所有子视图 Entity 在 [`Root::new`] 里一次建好（组合根），`render` 只做布局：
/// 之前「用到才创建」的懒初始化会让首帧带副作用（G2），也让字段全是 `Option`，
/// 每个调用点都要拆一层，改起来容易漏。
pub struct Root {
    context: UiContext,
    focus_handle: FocusHandle,
    progress_bar: Entity<ProgressBarState>,
    progress_bar_view: Entity<ProgressBarView>,
    player_bar_state: Entity<PlayerBarState>,
    player_bar_view: Entity<PlayerBarView>,
    now_playing_state: Entity<NowPlayingState>,
    now_playing_view: Entity<NowPlayingView>,
    immersive_view: Entity<ImmersiveView>,
    lyrics_view: Entity<LyricsView>,
    thumbnail_store: Entity<ThumbnailStore>,
    search_box: Entity<SearchBoxState>,
    hotkey_settings: Entity<HotkeySettings>,
    window_handle: Option<AnyWindowHandle>,
    window_focused: bool,
    /// 窗口激活观察的订阅句柄。**只为保活**：drop 即取消订阅。
    _window_activation: Subscription,
    event_pump_started: bool,
    toast: Option<Toast>,
    toast_seq: u64,
    /// 歌词已加载到哪首曲目；事件泵每轮比对当前曲目来触发解析。
    lyrics_loaded_for: Option<crate::base::id::TrackId>,
}

impl Root {
    /// 组合根：所有子视图 Entity 在这里一次建好，`render` 只负责布局。
    ///
    /// 搜索框与窗口激活观察需要 `Window`，所以 `new` 也接收窗口——
    /// 这正是过去只能把它们塞进 `render` 做懒初始化的原因。
    pub fn new(context: UiContext, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let tokens = context.tokens(cx);
        let now_playing_state = cx.new(|_| NowPlayingState::default());

        let progress_bar = cx.new(|_| ProgressBarState::new());
        let player_bar_state = cx.new(|_| PlayerBarState::new(progress_bar.clone()));

        // 播放编排的全部句柄打包一次，各回调只克隆这个小结构。
        let wiring = PlaybackWiring {
            ui: context.ui.clone(),
            bar: player_bar_state.clone(),
            now_playing: now_playing_state.clone(),
            library: context.services.library.clone(),
            commands: context.services.player_commands.clone(),
            progress: progress_bar.clone(),
        };

        // 歌词视图：事件泵要能直接更新它的当前行 / 当前词。
        let config = context.config.clone();
        let lyrics_wiring = wiring.clone();
        let lyrics_view = cx.new(|_| {
            LyricsView::new(tokens, move |position, app| {
                // send_seek_from_control 内部已处理「无音频设备」静默返回。
                send_seek_from_control(&lyrics_wiring, position, app);
            })
        });
        // 只订阅配置里的歌词模式：重绘范围限制在歌词视图自身。
        lyrics_view.update(cx, |view, cx| view.watch_config(config, cx));

        let progress_wiring = wiring.clone();
        let progress_bar_view = cx.new(|_| {
            ProgressBarView::new(
                progress_bar.clone(),
                tokens,
                move |position, request_id, app| {
                    send_seek_command(&progress_wiring, position, request_id, app);
                },
            )
        });

        let play_mode = context.ui.read(cx).play_mode();
        let playback_available = context.ui.read(cx).playback_unavailable().is_none();
        let player_bar_view = {
            let view_state = player_bar_state.clone();
            let view_progress = progress_bar_view.clone();
            let view_now_playing = wiring.now_playing.clone();
            let toggle_wiring = wiring.clone();
            let previous_wiring = wiring.clone();
            let next_wiring = wiring.clone();
            let volume_wiring = wiring.clone();
            let mode_ui = context.ui.clone();
            let immersive_ui = context.ui.clone();
            cx.new(|_| {
                PlayerBarView::new(
                    view_state,
                    view_progress,
                    view_now_playing,
                    tokens,
                    play_mode,
                    playback_available,
                    move |app| toggle_playback(&toggle_wiring, app),
                    move |app| previous_track(&previous_wiring, app),
                    move |app| next_track(&next_wiring, app),
                    move |_app| {
                        mode_ui.update(_app, |state, cx| state.cycle_play_mode(cx));
                    },
                    move |value: f32, _app| {
                        if volume_wiring.ui.read(_app).playback_unavailable().is_some() {
                            return;
                        }
                        if let Err(error) = volume_wiring.commands.send_timeout(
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
            })
        };

        let now_playing_view = {
            let state = now_playing_state.clone();
            cx.new(|_| NowPlayingView::new(state, tokens))
        };

        let immersive_view = {
            let immersive_state = now_playing_state.clone();
            let exit_state = context.ui.clone();
            let lyrics = lyrics_view.clone();
            let bar = player_bar_view.clone();
            let menu_config = context.config.clone();
            let on_toggle_mode = move |app: &mut App| {
                menu_config.update(app, |config, _| {
                    config.lyrics_mode = config.lyrics_mode.toggled();
                    if let Err(error) = config.save() {
                        tracing::warn!(error = %error, "failed to persist lyrics mode");
                    }
                });
            };
            let menu_config = context.config.clone();
            let on_toggle_display = move |app: &mut App| {
                menu_config.update(app, |config, _| {
                    config.lyrics_display_mode = config.lyrics_display_mode.next();
                    if let Err(error) = config.save() {
                        tracing::warn!(error = %error, "failed to persist lyrics display mode");
                    }
                });
            };
            let config_state = context.config.clone();
            cx.new(|_| {
                ImmersiveView::new(
                    immersive_state,
                    lyrics,
                    bar,
                    config_state,
                    tokens,
                    move |app| {
                        exit_state.update(app, |state, cx| state.set_immersive(false, cx));
                    },
                    on_toggle_mode,
                    on_toggle_display,
                )
            })
        };
        immersive_view.update(cx, |view, cx| view.watch_config(cx));

        let thumbnail_store = {
            let library = context.services.library.clone();
            let executor = cx.background_executor().clone();
            let renderer = cx.svg_renderer();
            cx.new(|_| ThumbnailStore::new(library, executor, renderer))
        };

        let search_box = {
            let ui_state = context.ui.clone();
            cx.new(|cx| SearchBoxState::new(window, cx, ui_state, tokens))
        };

        let hotkey_settings = {
            let app_bindings = context.config.read(cx).app_hotkeys.clone();
            let global_bindings = context.config.read(cx).global_hotkeys.clone();
            let config_state = context.config.clone();
            let hotkey_updates = context.services.hotkey_updates.clone();
            let hotkey_updates_for_capture = hotkey_updates.clone();
            let hotkey_updates_for_probe = hotkey_updates.clone();
            cx.new(|cx| {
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
                            if let Err(error) = updates.send(HotkeyCommand::ReplaceBindings {
                                app_bindings,
                                global_bindings,
                            }) {
                                tracing::error!(
                                    error = %error,
                                    "failed to send updated global hotkeys"
                                );
                                return Err("配置已保存，但快捷键监听线程不可用".to_owned());
                            }
                        } else {
                            tracing::warn!(
                                "global hotkey thread is unavailable; saved bindings will apply on next startup"
                            );
                            return Err("配置已保存，但快捷键监听线程不可用".to_owned());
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
                            .map_err(|_| "快捷键监听线程不可用，无法预检冲突".to_owned())?;
                        receiver
                            .recv_timeout(Duration::from_secs(2))
                            .unwrap_or(Err("全局快捷键注册预检超时".to_owned()))
                    },
                    move |capturing, _app| {
                        if let Some(updates) = &hotkey_updates_for_capture
                            && let Err(error) =
                                updates.send(HotkeyCommand::SetCaptureMode(capturing))
                        {
                            tracing::error!(
                                error = %error,
                                "failed to suspend or restore global hotkeys for capture"
                            );
                        }
                    },
                )
            })
        };

        // 窗口激活状态：建窗时就注册，首次聚焦不必等一帧。
        let window_focused = window.is_window_active();
        notify_hotkey_window_focus(&context.services.hotkey_updates, window_focused);
        let updates = context.services.hotkey_updates.clone();
        let window_activation = cx.observe_window_activation(window, move |root, window, _cx| {
            let focused = window.is_window_active();
            root.window_focused = focused;
            notify_hotkey_window_focus(&updates, focused);
        });

        Self {
            context,
            focus_handle: cx.focus_handle(),
            progress_bar,
            progress_bar_view,
            player_bar_state,
            player_bar_view,
            now_playing_state,
            now_playing_view,
            immersive_view,
            lyrics_view,
            thumbnail_store,
            search_box,
            hotkey_settings,
            window_handle: None,
            window_focused,
            _window_activation: window_activation,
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
            AppEvent::PlaybackProgress(snapshot) => {
                self.player_bar_state
                    .update(cx, |state, cx| state.on_playback_snapshot(snapshot, cx));
                let lyrics = self.lyrics_view.clone();
                let position = snapshot.position;
                lyrics.update(cx, |view, cx| view.set_position(position, cx));
                None
            }
            AppEvent::PlaybackStatusChanged(status) => {
                self.player_bar_state
                    .update(cx, |state, cx| state.on_playback_status_changed(status, cx));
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
                    request_track_play(&self.wiring(), id, true, cx);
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
            AppEvent::LibraryChanged { .. } => {
                // 启动时的后台扫描入库完成后，界面必须自己重拉第一页：
                // 首帧渲染时数据库还是空的，之后没有任何地方会再触发加载。
                // 手动扫描由 `UiState::scan_library` 收尾刷新，这里跳过，
                // 否则两条路径会互相推进代次、把对方的加载结果作废。
                ui_state.update(cx, |state, cx| {
                    if !state.is_scanning {
                        state.reload_library(cx);
                    }
                });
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
                self.player_bar_state.update(cx, |state, cx| {
                    state.on_seek_completed(request_id, position, succeeded, cx)
                });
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
                self.hotkey_settings.update(cx, |settings, cx| {
                    settings.report_registration_failure(action, &binding, &reason, cx)
                });
                None
            }
        }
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
            TrayCommand::TogglePlayback => apply_transport(
                &self.wiring(),
                self.window_focused,
                TransportAction::TogglePlayback,
                cx,
            ),
            TrayCommand::PreviousTrack => apply_transport(
                &self.wiring(),
                self.window_focused,
                TransportAction::Previous,
                cx,
            ),
            TrayCommand::NextTrack => apply_transport(
                &self.wiring(),
                self.window_focused,
                TransportAction::Next,
                cx,
            ),
            TrayCommand::Quit => cx.quit(),
        }
    }

    fn handle_hotkey_action(&mut self, action: HotkeyAction, app: &mut App) {
        apply_transport(
            &self.wiring(),
            self.window_focused,
            transport_action(action),
            app,
        );
    }

    fn app_hotkey_action(
        &self,
        keystroke: &gpui_kit::Keystroke,
        window: &Window,
        app: &App,
    ) -> Option<HotkeyAction> {
        if self.hotkey_settings.read(app).is_capturing()
            || self.search_box.read(app).is_focused(window, app)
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

        // 首屏加载：放在这里而不是 `render` 里，保证首帧渲染前列表已开始加载，
        // 同时让 `render` 不再承担「第一次运行要做什么」这种副作用。
        let library_service = self.context.services.library.clone();
        let library_path = self.context.config.read(cx).library_paths.first().cloned();
        self.context.ui.update(cx, |state, cx| {
            state.set_library_service(library_service);
            state.set_library_path(library_path, cx);
            state.load_next_page(cx);
        });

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
        let view = self.lyrics_view.clone();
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

        // 歌词不挂在事件上：事件泵每轮比对当前曲目，变化时才触发一次后台解析。
        let current_track = self.context.ui.read(cx).current_track_id;
        if current_track != self.lyrics_loaded_for {
            self.lyrics_loaded_for = current_track;
            if let Some(id) = current_track {
                self.reload_lyrics(id, cx);
            } else {
                let view = self.lyrics_view.clone();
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
            request_track_play(&self.wiring(), id, true, cx);
        }

        unhandled
    }

    /// 在本模块内读取私有字段并打包，playback.rs 只见 `PlaybackWiring`。
    fn wiring(&self) -> PlaybackWiring {
        PlaybackWiring {
            ui: self.context.ui.clone(),
            bar: self.player_bar_state.clone(),
            now_playing: self.now_playing_state.clone(),
            library: self.context.services.library.clone(),
            commands: self.context.services.player_commands.clone(),
            progress: self.progress_bar.clone(),
        }
    }
}

impl Focusable for Root {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Root {
    /// 把主题同步给各子视图。放在 `render` 开头统一做，
    /// 避免每个区块各自记一遍「哪些组件需要跟着主题刷新」。
    fn sync_view_tokens(&self, tokens: ThemeTokens, cx: &mut Context<Self>) {
        self.now_playing_view
            .update(cx, |view, cx| view.update_tokens(tokens, cx));
        self.lyrics_view
            .update(cx, |view, cx| view.update_tokens(tokens, cx));
        self.immersive_view
            .update(cx, |view, cx| view.update_tokens(tokens, cx));
        self.progress_bar_view
            .update(cx, |view, cx| view.update_tokens(tokens, cx));
        let play_mode = self.context.ui.read(cx).play_mode();
        self.player_bar_view.update(cx, |view, cx| {
            view.update_tokens(tokens, cx);
            view.update_play_mode(play_mode, cx);
        });
        self.search_box
            .update(cx, |state, cx| state.update_tokens(tokens, cx));
    }

    /// 第一行：自绘标题栏（侧栏开关 + 窗口按钮）。
    fn render_title_bar(
        &self,
        tokens: &ThemeTokens,
        window: &Window,
        cx: &App,
    ) -> impl IntoElement {
        let show_left_sidebar = self.context.ui.read(cx).show_left_sidebar;
        let toggle_ui = self.context.ui.clone();
        let on_toggle_left_sidebar = move |app: &mut App| {
            toggle_ui.update(app, |state, cx| state.toggle_left_sidebar(cx));
        };
        title_bar(
            tokens,
            show_left_sidebar,
            window.is_maximized(),
            on_toggle_left_sidebar,
        )
    }

    /// 第二行：返回、搜索框、右侧面板开关。
    fn render_app_bar(&self, tokens: &ThemeTokens, cx: &App) -> impl IntoElement {
        let (show_right_panel, can_back) = {
            let ui = self.context.ui.read(cx);
            (ui.show_right_panel, ui.can_go_back())
        };

        let back_ui = self.context.ui.clone();
        let back_search_box = self.search_box.clone();
        let root_focus = self.focus_handle.clone();
        let on_back = move |window: &mut Window, app: &mut App| {
            let went_back = back_ui.update(app, |state, cx| state.go_back(cx));
            if went_back {
                back_search_box.update(app, |state, cx| state.clear(window, cx));
                window.focus(&root_focus, app);
            }
        };

        let toggle_ui = self.context.ui.clone();
        let on_toggle_right_panel = move |app: &mut App| {
            toggle_ui.update(app, |state, cx| state.toggle_right_panel_visible(cx));
        };

        top_bar(
            tokens,
            show_right_panel,
            can_back,
            on_back,
            on_toggle_right_panel,
            self.search_box.clone(),
        )
    }

    /// 主体：侧栏 + 主内容 + 右侧面板。
    fn render_body(&self, tokens: ThemeTokens, cx: &mut Context<Self>) -> impl IntoElement {
        let (show_left_sidebar, show_right_panel, panel_kind, sidebar_selection) = {
            let ui = self.context.ui.read(cx);
            (
                ui.show_left_sidebar,
                ui.show_right_panel,
                ui.right_panel,
                ui.sidebar_selection,
            )
        };

        let main_content = self.render_main_content(tokens, cx);
        let queue_data = self.queue_data(cx);
        let now_playing_view = self.now_playing_view.clone();

        let nav_ui = self.context.ui.clone();
        let on_select_sidebar = move |item, app: &mut App| {
            dispatch(UiAction::SelectSidebar(item), &nav_ui, app);
        };

        let fullscreen_ui = self.context.ui.clone();
        let on_enter_fullscreen = move |app: &mut App| {
            fullscreen_ui.update(app, |state, cx| state.set_immersive(true, cx));
        };
        let panel_ui = self.context.ui.clone();
        let on_toggle_panel_view = move |app: &mut App| {
            panel_ui.update(app, |state, cx| state.toggle_right_panel_view(cx));
        };

        div()
            .flex()
            .flex_1()
            .min_h(px(0.0))
            .when(show_left_sidebar, |this| {
                this.child(sidebar(cx, &tokens, sidebar_selection, on_select_sidebar))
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
            })
    }

    /// 队列面板的数据与回调。只认 `play_queue`（真实播放顺序）。
    fn queue_data(&self, cx: &App) -> QueueData {
        let (tracks, current) = {
            let ui = self.context.ui.read(cx);
            (ui.play_queue.clone(), ui.current_track_id)
        };
        let wiring = self.wiring();
        QueueData {
            tracks,
            current,
            on_play: std::sync::Arc::new(move |id: TrackId, app: &mut App| {
                request_track_play(&wiring, id, true, app);
            }),
        }
    }

    /// 主内容区：设置页或曲目列表。
    fn render_main_content(&self, tokens: ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        // 先把选择读出来：`read` 的守卫不能在 match 分支里存活，否则下面借不到 `cx`。
        let selected = self.context.ui.read(cx).sidebar_selection;
        match selected {
            SidebarItem::Settings => self.render_settings(tokens, cx),
            _ => self.render_track_list(tokens, cx),
        }
    }

    /// 设置页：曲库目录、外观、快捷键三个 Tab。
    fn render_settings(&self, tokens: ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let (library_path, is_scanning, settings_tab) = {
            let ui = self.context.ui.read(cx);
            (ui.library_path.clone(), ui.is_scanning, ui.settings_tab)
        };

        let config = self.context.config.clone();
        let hotkey_settings = self.hotkey_settings.clone();
        hotkey_settings.update(cx, |state, cx| state.update_tokens(tokens, cx));

        let tab_ui = self.context.ui.clone();
        let tab_settings = hotkey_settings.clone();
        let on_tab_change = move |tab, app: &mut App| {
            tab_settings.update(app, |state, cx| state.cancel_capture(cx));
            tab_ui.update(app, |state, cx| state.navigate_settings_tab(tab, cx));
        };

        let dir_ui = self.context.ui.clone();
        let on_select_dir = move |app: &mut App| {
            prompt_for_library_path(config.clone(), dir_ui.clone(), app);
        };

        let scan_ui = self.context.ui.clone();
        let on_scan = move |app: &mut App| {
            scan_ui.update(app, |state, cx| state.scan_library(cx));
        };

        let theme_choice = ThemeChoice::parse(&self.context.config.read(cx).theme);
        let theme_config = self.context.config.clone();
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
            settings_tab,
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

    /// 曲目列表（虚拟列表 + 分页加载）。
    fn render_track_list(&self, tokens: ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let (tracks, current_track_id, is_loading, search_query) = {
            let ui = self.context.ui.read(cx);
            (
                ui.loaded_tracks.clone(),
                ui.current_track_id,
                ui.is_loading_more,
                ui.current_search_query.clone(),
            )
        };

        let load_ui = self.context.ui.clone();
        let on_load_more = move |app: &mut App| {
            load_ui.update(app, |state, cx| state.load_next_page(cx));
        };

        let wiring = self.wiring();
        let on_play_track = move |id: TrackId, app: &mut App| {
            request_track_play(&wiring, id, true, app);
        };

        track_list(
            &tokens,
            tracks,
            &search_query,
            current_track_id,
            is_loading,
            self.thumbnail_store.clone(),
            on_load_more,
            on_play_track,
        )
        .into_any_element()
    }
}

/// 快捷键调音量 / 进度时，窗口内浮出的数值提示。
fn render_hotkey_osd(tokens: &ThemeTokens, message: String) -> impl IntoElement {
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
                .child(message),
        )
}

/// 全局错误提示。
fn render_toast(tokens: &ThemeTokens, message: String) -> impl IntoElement {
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
                .child(message),
        )
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.context.tokens(cx);
        self.sync_view_tokens(tokens, cx);

        // 浮层文案提前取出：后面的布局会把 `cx` 移进闭包。
        let hotkey_osd = self.context.ui.read(cx).osd().map(str::to_owned);
        let toast = self.toast.as_ref().map(|toast| toast.message.clone());
        let is_immersive = self.context.ui.read(cx).is_immersive;

        let root_focus = self.focus_handle.clone();
        let on_root_mouse_down = cx.listener(move |_, _, window, app| {
            window.focus(&root_focus, app);
        });
        let track_focus = self.focus_handle.clone();

        let mut root = div()
            .size_full()
            .overflow_hidden()
            .track_focus(&track_focus)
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
            .child(self.render_title_bar(&tokens, window, cx))
            .child(self.render_app_bar(&tokens, cx))
            .child(self.render_body(tokens, cx));

        // 播放条与沉浸页互斥：沉浸页自己会渲染同一个播放条。
        if !is_immersive {
            root = root.child(self.player_bar_view.clone());
        }
        if is_immersive {
            root = root.child(self.immersive_view.clone());
        }
        if let Some(message) = hotkey_osd {
            root = root.child(render_hotkey_osd(&tokens, message));
        }
        if let Some(message) = toast {
            root = root.child(render_toast(&tokens, message));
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
