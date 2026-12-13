use std::time::Duration;

use gpui_kit::component::Sizable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt, AnyElement, AnyWindowHandle, App, AppContext, Context, Entity,
    FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    ParentElement, PathPromptOptions, Render, StatefulInteractiveElement, Styled, Subscription,
    UniformListScrollHandle, Window, div, px,
};

use crate::base::bus::{AppEvent, HotkeyCommand, PlayerCommand, TrayCommand};
use crate::base::config::{Config, HotkeyAction};
use crate::base::id::TrackId;
use crate::ui::actions::{UiAction, dispatch};
use crate::ui::components::album_grid::album_grid;
use crate::ui::components::command_palette::{CommandPalette, PaletteCommand};
use crate::ui::components::hotkey_settings::{
    HotkeySettings, app_action_for_keystroke, app_global_binding_conflicts,
};
use crate::ui::components::immersive_view::ImmersiveView;
use crate::ui::components::list_chrome::{BackToTopState, IndexBarState};
use crate::ui::components::lyrics_view::LyricsView;
use crate::ui::components::player_bar::{PlayerBarState, PlayerBarView};
use crate::ui::components::progress_bar::{ProgressBarState, ProgressBarView};
use crate::ui::components::queue_panel::{QueueData, queue_panel};
use crate::ui::components::search_box::SearchBoxState;
use crate::ui::components::settings_view::{BehaviorSettings, LyricColorSettings, settings_view};
use crate::ui::components::sidebar::{settings_sidebar, sidebar};
use crate::ui::components::statistics_view::statistics_view;
use crate::ui::components::thumbnail::{ContextCallback, ThumbnailStore};
use crate::ui::components::top_bar::{TopBarActions, TopBarState, top_bar};
use crate::ui::components::track_list::{self as track_list, ListCrumb, track_list};
use crate::ui::context::{ThemeTokens, UiContext};
use crate::ui::state::{BrowseFocus, NowPlayingState, SidebarItem, UiState};
use crate::ui::theme::{ThemeChoice, apply_theme, cubic_bezier};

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
    immersive_view: Entity<ImmersiveView>,
    lyrics_view: Entity<LyricsView>,
    thumbnail_store: Entity<ThumbnailStore>,
    /// 曲目列表的滚动句柄：右下角「定位到正在播放」要靠它跳转。
    track_scroll: UniformListScrollHandle,
    /// A-Z 索引条：独立 Entity，滚动/悬停只重绘这一小块。
    index_bar: Entity<IndexBarState>,
    /// 回顶按钮：独立 Entity，只在滚动超过阈值时出现。
    back_to_top: Entity<BackToTopState>,
    search_box: Entity<SearchBoxState>,
    hotkey_settings: Entity<HotkeySettings>,
    /// 命令面板（Ctrl+K）。`None` 表示未打开。
    ///
    /// 用 `Option<Entity<..>>` 而不是常驻：面板每次唤起都要清空上次的输入与
    /// 选中项，重建一个干净的 Entity 比手工 reset 更不容易漏。
    command_palette: Option<Entity<CommandPalette>>,
    window_handle: Option<AnyWindowHandle>,
    window_focused: bool,
    /// 窗口激活观察的订阅句柄。**只为保活**：drop 即取消订阅。
    _window_activation: Subscription,
    event_pump_started: bool,
    toast: Option<Toast>,
    /// toast 是否正在淡出。
    toast_closing: bool,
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
            let queue_ui = context.ui.clone();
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
                    move |_app| {
                        queue_ui.update(_app, |state, cx| state.toggle_queue_drawer(cx));
                    },
                )
            })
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
            // 键帽点击要唤起命令面板：用弱引用回指 Root，避免与 Root 形成环。
            let palette_root = cx.entity().downgrade();
            // 内层回调的 `window` 是「点击时」的窗口，与外层创建用的 window 无关，
            // 参数名必须区分开，否则会把外层 window 移进闭包。
            let on_open_palette = move |click_window: &mut Window, app: &mut App| {
                if let Some(root) = palette_root.upgrade() {
                    root.update(app, |root, cx| {
                        if root.command_palette.is_none() {
                            root.open_command_palette(click_window, cx);
                        }
                    });
                }
            };
            cx.new(|cx| SearchBoxState::new(window, cx, ui_state, tokens, on_open_palette))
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

        // 关闭拦截：配置要求「最小化到托盘」时拦住关闭，只最小化窗口。
        // GPUI 没有隐藏窗口的公开 API，最小化是当前能做到的最接近行为：
        // 进程继续运行，托盘菜单可以恢复窗口。
        let close_config = context.config.clone();
        window.on_window_should_close(cx, move |window, app| {
            if close_config.read(app).minimize_to_tray_on_close {
                window.minimize_window();
                false
            } else {
                true
            }
        });

        // 窗口激活状态：建窗时就注册，首次聚焦不必等一帧。
        let window_focused = window.is_window_active();
        notify_hotkey_window_focus(&context.services.hotkey_updates, window_focused);
        let updates = context.services.hotkey_updates.clone();
        let window_activation = cx.observe_window_activation(window, move |root, window, _cx| {
            let focused = window.is_window_active();
            root.window_focused = focused;
            notify_hotkey_window_focus(&updates, focused);
        });

        let track_scroll = UniformListScrollHandle::new();
        // 索引条与回顶按钮的初始数据是空的：真正的分组字母由
        // `sync_list_chrome` 在每次渲染列表时按当前视图重算。
        let index_bar = cx.new(|_| {
            IndexBarState::new(
                tokens,
                std::rc::Rc::new(Vec::new()),
                std::rc::Rc::new(|_, _| {}),
            )
        });
        let back_to_top = cx.new(|_| BackToTopState::new(tokens, track_scroll.clone()));

        Self {
            context,
            focus_handle: cx.focus_handle(),
            progress_bar,
            progress_bar_view,
            player_bar_state,
            player_bar_view,
            now_playing_state,
            immersive_view,
            lyrics_view,
            thumbnail_store,
            track_scroll,
            index_bar,
            back_to_top,
            search_box,
            hotkey_settings,
            command_palette: None,
            window_handle: None,
            window_focused,
            _window_activation: window_activation,
            event_pump_started: false,
            toast: None,
            toast_closing: false,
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
                // 断点续播：播放中记录当前曲目进度，只写内存、后台节流落盘。
                // 暂停/停止不写，避免把暂停位置误当续播点。
                if snapshot.status == crate::base::bus::PlaybackStatus::Playing
                    && let Some(id) = self.context.ui.read(cx).current_track_id
                {
                    let library = self.context.services.library.clone();
                    library.save_position(id, position.as_millis().min(u64::MAX as u128) as u64);
                }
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

    /// 打开命令面板（Ctrl+K）。
    ///
    /// 每次打开都重建 Entity：输入框内容、选中项、过滤结果都回到初始状态，
    /// 不会残留上一次的输入。
    fn open_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tokens = self.context.tokens(cx);
        let execute_root = cx.entity().downgrade();
        let close_root = cx.entity().downgrade();

        let on_execute: crate::ui::components::command_palette::PaletteHandler =
            std::rc::Rc::new(move |command, app| {
                if let Some(root) = execute_root.upgrade() {
                    root.update(app, |root, cx| root.run_palette_command(command, cx));
                }
            });
        let on_close = std::rc::Rc::new(move |app: &mut App| {
            if let Some(root) = close_root.upgrade() {
                root.update(app, |root, cx| {
                    root.command_palette = None;
                    cx.notify();
                });
            }
        });

        let palette = cx.new(|cx| CommandPalette::new(window, cx, tokens, on_execute, on_close));
        self.command_palette = Some(palette);
        cx.notify();
    }

    /// 执行命令面板选中的动作。
    ///
    /// 面板只认命令 id，具体怎么做由这里决定——它才拿得到播放编排、
    /// 主题配置与侧栏状态。
    fn run_palette_command(&mut self, command: PaletteCommand, cx: &mut Context<Self>) {
        match command {
            PaletteCommand::GoLibrary => {
                self.context.ui.update(cx, |state, cx| {
                    state.select_sidebar(SidebarItem::LocalMusic, cx)
                });
            }
            PaletteCommand::GoAlbums => {
                self.context.ui.update(cx, |state, cx| {
                    state.select_sidebar(SidebarItem::Albums, cx)
                });
            }
            PaletteCommand::GoArtists => {
                self.context.ui.update(cx, |state, cx| {
                    state.select_sidebar(SidebarItem::Artists, cx)
                });
            }
            PaletteCommand::GoRecent => {
                self.context.ui.update(cx, |state, cx| {
                    state.select_sidebar(SidebarItem::Recent, cx)
                });
            }
            PaletteCommand::GoStatistics => {
                self.context.ui.update(cx, |state, cx| {
                    state.select_sidebar(SidebarItem::Statistics, cx)
                });
            }
            PaletteCommand::GoSettings => {
                self.context.ui.update(cx, |state, cx| {
                    state.select_sidebar(SidebarItem::Settings, cx)
                });
            }
            PaletteCommand::PlayAll => {
                // 播当前列表的第一首：与「点第一行」等价，语义可预期。
                let first = self
                    .context
                    .ui
                    .read(cx)
                    .loaded_tracks
                    .first()
                    .map(|track| track.id);
                if let Some(id) = first {
                    request_track_play(&self.wiring(), id, true, cx);
                }
            }
            PaletteCommand::ShufflePlay => {
                // 切换到随机模式后再播第一首：循环切换直到落在 Shuffle。
                self.context.ui.update(cx, |state, cx| {
                    let mut guard = 0;
                    while state.play_mode() != crate::ui::state::PlayMode::Shuffle && guard < 3 {
                        state.cycle_play_mode(cx);
                        guard += 1;
                    }
                });
                let first = self
                    .context
                    .ui
                    .read(cx)
                    .loaded_tracks
                    .first()
                    .map(|track| track.id);
                if let Some(id) = first {
                    request_track_play(&self.wiring(), id, true, cx);
                }
            }
            PaletteCommand::CyclePlayMode => {
                self.context
                    .ui
                    .update(cx, |state, cx| state.cycle_play_mode(cx));
            }
            PaletteCommand::TogglePlayback => {
                apply_transport(
                    &self.wiring(),
                    self.window_focused,
                    TransportAction::TogglePlayback,
                    cx,
                );
            }
            PaletteCommand::PreviousTrack => {
                apply_transport(
                    &self.wiring(),
                    self.window_focused,
                    TransportAction::Previous,
                    cx,
                );
            }
            PaletteCommand::NextTrack => {
                apply_transport(
                    &self.wiring(),
                    self.window_focused,
                    TransportAction::Next,
                    cx,
                );
            }
            PaletteCommand::ThemeLight | PaletteCommand::ThemeDark => {
                let choice = if matches!(command, PaletteCommand::ThemeLight) {
                    ThemeChoice::Light
                } else {
                    ThemeChoice::Dark
                };
                let config = self.context.config.clone();
                config.update(cx, |config, _| {
                    config.theme = choice.as_str().to_owned();
                    if let Err(error) = config.save() {
                        tracing::warn!(error = %error, "failed to save theme choice");
                    }
                });
                apply_theme(cx, choice);
            }
            PaletteCommand::ToggleQueue => {
                self.context
                    .ui
                    .update(cx, |state, cx| state.toggle_queue_drawer(cx));
            }
            PaletteCommand::ToggleImmersive => {
                self.context
                    .ui
                    .update(cx, |state, cx| state.toggle_immersive(cx));
            }
        }
        cx.notify();
    }

    /// 显示统一提示，4 秒后自动消失；新提示会替换旧提示。
    fn show_toast(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let id = self.toast_seq;
        self.toast = Some(Toast {
            id,
            message: message.into(),
        });
        self.toast_closing = false;
        cx.notify();

        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            executor.timer(TOAST_DURATION).await;
            // 先进入淡出态，等 150ms 动画播完再真正移除。
            let still_current = this
                .update(cx, |root, cx| {
                    if root.toast.as_ref().is_some_and(|toast| toast.id == id) {
                        root.toast_closing = true;
                        cx.notify();
                        true
                    } else {
                        false
                    }
                })
                .unwrap_or(false);
            if !still_current {
                return;
            }
            executor.timer(std::time::Duration::from_millis(150)).await;
            let _ = this.update(cx, |root, cx| {
                if root.toast.as_ref().is_some_and(|toast| toast.id == id) {
                    root.toast = None;
                    root.toast_closing = false;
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
            // 索引条与首屏分页并行加载：它查的是一份轻量聚合，
            // 不等 300 多首全部翻完，进来就能看到完整的 A-Z。
            state.load_title_index(cx);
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
        self.back_to_top
            .update(cx, |state, cx| state.update_tokens(tokens, cx));
        self.index_bar
            .update(cx, |state, cx| state.update_tokens(tokens, cx));
    }

    /// 窗口顶栏（单行 44px）：返回 · 品牌 | 搜索 | 主题 · 设置 · 窗口按钮。
    ///
    /// 侧栏固定常显、扫描入口放在设置页，顶栏不再有折叠与刷新按钮。
    fn render_top_bar(&self, tokens: &ThemeTokens, window: &Window, cx: &App) -> impl IntoElement {
        let (settings_active, can_back, hovered_icon, previous_icon, page_label) = {
            let ui = self.context.ui.read(cx);
            // 下钻到歌手 / 专辑时顶栏显示具体名字，与「返回」按钮呼应。
            let page_label = match &ui.browse_focus {
                Some(BrowseFocus::Artist(name)) | Some(BrowseFocus::Album(name)) => name.clone(),
                None => ui.sidebar_selection.label().to_owned(),
            };
            (
                ui.sidebar_selection == SidebarItem::Settings,
                ui.can_go_back(),
                ui.hovered_icon,
                ui.previous_icon,
                page_label,
            )
        };

        let hover_ui = self.context.ui.clone();
        let on_hover_icon = move |id: Option<&'static str>, app: &mut App| {
            hover_ui.update(app, |state, cx| state.set_hovered_icon(id, cx));
        };

        let back_ui = self.context.ui.clone();
        let back_settings = self.hotkey_settings.clone();
        let back_search_box = self.search_box.clone();
        let root_focus = self.focus_handle.clone();
        let on_back = move |window: &mut Window, app: &mut App| {
            back_settings.update(app, |state, cx| state.cancel_capture(cx));
            let went_back = back_ui.update(app, |state, cx| state.go_back(cx));
            if went_back {
                back_search_box.update(app, |state, cx| state.clear(window, cx));
                window.focus(&root_focus, app);
            }
        };

        // 齿轮是开关：已在设置页时再点一次回到音乐库，和主流播放器一致。
        let settings_ui = self.context.ui.clone();
        let on_open_settings = move |app: &mut App| {
            settings_ui.update(app, |state, cx| {
                let target = if state.sidebar_selection == SidebarItem::Settings {
                    SidebarItem::LocalMusic
                } else {
                    SidebarItem::Settings
                };
                state.select_sidebar(target, cx);
            });
        };

        let theme_config = self.context.config.clone();
        let on_toggle_theme = move |app: &mut App| {
            let next = match ThemeChoice::parse(&theme_config.read(app).theme) {
                ThemeChoice::Dark => ThemeChoice::Light,
                ThemeChoice::Light => ThemeChoice::Dark,
            };
            theme_config.update(app, |config, _| {
                config.theme = next.as_str().to_owned();
                if let Err(error) = config.save() {
                    tracing::warn!(error = %error, "failed to save theme choice");
                }
            });
            apply_theme(app, next);
        };

        top_bar(
            tokens,
            TopBarState {
                can_back,
                is_maximized: window.is_maximized(),
                is_dark: tokens.is_dark,
                settings_active,
                page_label,
                hovered_icon,
                previous_icon,
            },
            TopBarActions {
                on_back: Box::new(on_back),
                on_toggle_theme: Box::new(on_toggle_theme),
                on_open_settings: Box::new(on_open_settings),
                on_hover_icon: Box::new(on_hover_icon),
            },
            self.search_box.clone(),
        )
    }

    /// 主体：侧栏 + 主内容 + 右侧面板。
    fn render_body(&self, tokens: ThemeTokens, cx: &mut Context<Self>) -> impl IntoElement {
        let (sidebar_selection, settings_tab) = {
            let ui = self.context.ui.read(cx);
            (ui.sidebar_selection, ui.settings_tab)
        };

        let main_content = self.render_main_content(tokens, cx);

        let nav_ui = self.context.ui.clone();
        let on_select_sidebar = move |item, app: &mut App| {
            dispatch(UiAction::SelectSidebar(item), &nav_ui, app);
        };

        // 设置模式下侧栏整栏换成设置分组；切换分组前先取消快捷键捕获，
        // 否则离开快捷键页时键盘仍被设置页拦截。
        let tab_ui = self.context.ui.clone();
        let tab_settings = self.hotkey_settings.clone();
        let on_select_settings_tab = move |tab, app: &mut App| {
            tab_settings.update(app, |state, cx| state.cancel_capture(cx));
            tab_ui.update(app, |state, cx| state.navigate_settings_tab(tab, cx));
        };
        let back_ui = self.context.ui.clone();
        let back_settings = self.hotkey_settings.clone();
        let on_back_to_music = move |app: &mut App| {
            back_settings.update(app, |state, cx| state.cancel_capture(cx));
            back_ui.update(app, |state, cx| {
                state.select_sidebar(SidebarItem::LocalMusic, cx)
            });
        };

        // 侧栏固定常显：设置页换成设置分组，其余页显示资料库导航。
        let side = if sidebar_selection == SidebarItem::Settings {
            settings_sidebar(
                &tokens,
                settings_tab,
                on_select_settings_tab,
                on_back_to_music,
            )
            .into_any_element()
        } else {
            // 数量徽章只显示能真实算出的项：曲库总数、播过的曲目数。
            // 歌手 / 专辑要等聚合查询回来，没有数据时宁可留空也不编数字。
            let counts = {
                let ui = self.context.ui.read(cx);
                let mut counts = vec![(SidebarItem::LocalMusic, ui.total_tracks)];
                if let Some(stats) = ui.stats {
                    counts.push((SidebarItem::Recent, stats.played as usize));
                }
                counts
            };
            sidebar(cx, &tokens, sidebar_selection, &counts, on_select_sidebar).into_any_element()
        };

        div()
            .flex()
            .flex_1()
            .min_h(px(0.0))
            .child(side)
            // 右侧面板已下线：主内容直接吃掉剩余宽度（flex_1 + min_w(0) 在 track_list 内部）。
            .child(main_content)
    }

    /// 主内容区：设置页、歌手 / 专辑 / 统计页，或曲目列表。
    fn render_main_content(&self, tokens: ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        // 先把选择读出来：`read` 的守卫不能在 match 分支里存活，否则下面借不到 `cx`。
        let (selected, browse_focus, artists, albums, stats) = {
            let ui = self.context.ui.read(cx);
            (
                ui.sidebar_selection,
                ui.browse_focus.clone(),
                ui.artists.clone(),
                ui.albums.clone(),
                ui.stats,
            )
        };

        // 下钻层就是普通曲目列表：过滤条件已由 `active_filter` 按名字接管，
        // 因此这里不需要单独的「歌手详情」视图。
        if browse_focus.is_some() {
            return self.render_track_list(tokens, cx);
        }

        match selected {
            SidebarItem::Settings => self.render_settings(tokens, cx),
            SidebarItem::Artists => {
                // 艺术家页与专辑页同构：5 列卡片网格，封面为圆形。
                let artist_ui = self.context.ui.clone();
                let covers = {
                    let store = self.thumbnail_store.clone();
                    let ids: Vec<_> = artists.iter().map(|entry| entry.cover_track_id).collect();
                    store.update(cx, |store, cx| {
                        ids.into_iter()
                            .map(|id| store.cover_for(id, cx))
                            .collect::<Vec<_>>()
                    })
                };
                crate::ui::components::album_grid::artist_grid(
                    &tokens,
                    artists,
                    covers,
                    move |name, app| {
                        artist_ui.update(app, |state, cx| state.open_artist(name, cx));
                    },
                )
                .into_any_element()
            }
            SidebarItem::Albums => {
                // 专辑页：5 列封面卡片 + 顶部筛选工具栏（设计稿 `02-albums`）。
                let album_ui = self.context.ui.clone();
                let covers = {
                    let store = self.thumbnail_store.clone();
                    let ids: Vec<_> = albums.iter().map(|entry| entry.cover_track_id).collect();
                    store.update(cx, |store, cx| {
                        ids.into_iter()
                            .map(|id| store.cover_for(id, cx))
                            .collect::<Vec<_>>()
                    })
                };

                // 筛选 / 搜索 / 排序都在渲染前算好可见下标：
                // 渲染函数只按序摆放，不做过滤。
                let (filter, view, sort, query) = {
                    let ui = self.context.ui.read(cx);
                    (
                        ui.album_filter,
                        ui.album_view,
                        ui.album_sort,
                        ui.album_query.clone(),
                    )
                };
                let now_ms = crate::base::time::Timestamp::now().as_millis();
                let needle = query.trim().to_lowercase();
                let mut visible: Vec<usize> = albums
                    .iter()
                    .enumerate()
                    .filter(|(_, entry)| {
                        crate::ui::components::album_grid::filter_matches(filter, entry, now_ms)
                    })
                    // 专辑内搜索：匹配专辑名或艺人名（都转小写比较）。
                    .filter(|(_, entry)| {
                        needle.is_empty()
                            || entry.name.to_lowercase().contains(&needle)
                            || entry.artist.to_lowercase().contains(&needle)
                    })
                    .map(|(index, _)| index)
                    .collect();

                // 排序。仓储默认按拼音，这里只处理另外两种。
                match sort {
                    crate::ui::components::album_grid::AlbumSort::Name => {}
                    crate::ui::components::album_grid::AlbumSort::RecentlyAdded => {
                        visible.sort_by_key(|index| {
                            std::cmp::Reverse(albums.get(*index).map_or(0, |e| e.added_at_ms))
                        });
                    }
                    crate::ui::components::album_grid::AlbumSort::TrackCount => {
                        visible.sort_by_key(|index| {
                            std::cmp::Reverse(albums.get(*index).map_or(0, |e| e.track_count))
                        });
                    }
                }

                let filter_ui = self.context.ui.clone();
                let on_filter: crate::ui::components::album_grid::FilterHandler =
                    std::sync::Arc::new(move |next, app| {
                        filter_ui.update(app, |state, cx| {
                            state.album_filter = next;
                            cx.notify();
                        });
                    });
                let view_ui = self.context.ui.clone();
                let on_view: crate::ui::components::album_grid::ViewHandler =
                    std::sync::Arc::new(move |next, app| {
                        view_ui.update(app, |state, cx| {
                            state.album_view = next;
                            cx.notify();
                        });
                    });
                let sort_ui = self.context.ui.clone();
                let on_sort: crate::ui::components::album_grid::SortMenuHandler =
                    std::sync::Arc::new(move |x, y, app| {
                        sort_ui.update(app, |state, cx| {
                            state.album_sort_menu = Some(crate::ui::state::SortMenuAnchor { x, y });
                            cx.notify();
                        });
                    });
                // 「导入文件夹」与设置页的「更改目录」复用同一个目录选择流程。
                let import_config = self.context.config.clone();
                let import_ui = self.context.ui.clone();
                let on_import: std::sync::Arc<dyn Fn(&mut App) + 'static> =
                    std::sync::Arc::new(move |app| {
                        prompt_for_library_path(import_config.clone(), import_ui.clone(), app);
                    });

                album_grid(
                    &tokens,
                    albums,
                    covers,
                    visible,
                    crate::ui::components::album_grid::AlbumToolbar {
                        filter,
                        view,
                        sort,
                        now_ms,
                        on_filter,
                        on_view,
                        on_sort,
                        on_import,
                    },
                    move |name, app| {
                        album_ui.update(app, |state, cx| state.open_album(name, cx));
                    },
                )
                .into_any_element()
            }

            SidebarItem::Statistics => statistics_view(&tokens, stats).into_any_element(),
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

        let dir_ui = self.context.ui.clone();
        let on_select_dir = move |app: &mut App| {
            prompt_for_library_path(config.clone(), dir_ui.clone(), app);
        };

        let scan_ui = self.context.ui.clone();
        let on_scan = move |app: &mut App| {
            scan_ui.update(app, |state, cx| state.scan_library(cx));
        };

        let (auto_scan, launch_on_startup, minimize_to_tray) = {
            let config = self.context.config.read(cx);
            (
                config.auto_scan_on_startup,
                config.launch_on_startup,
                config.minimize_to_tray_on_close,
            )
        };

        let scan_config = self.context.config.clone();
        let on_auto_scan = std::sync::Arc::new(move |value: bool, app: &mut App| {
            scan_config.update(app, |config, _| {
                config.auto_scan_on_startup = value;
                if let Err(error) = config.save() {
                    tracing::warn!(error = %error, "failed to save auto scan setting");
                }
            });
        });

        // 开机自启以注册表为准：写失败就不改配置，开关会自己弹回去。
        let launch_config = self.context.config.clone();
        let launch_ui = self.context.ui.clone();
        let on_launch_on_startup = std::sync::Arc::new(move |value: bool, app: &mut App| {
            match crate::infrastructure::system::autostart::apply(value) {
                Ok(()) => {
                    launch_config.update(app, |config, _| {
                        config.launch_on_startup = value;
                        if let Err(error) = config.save() {
                            tracing::warn!(error = %error, "failed to save launch setting");
                        }
                    });
                }
                Err(message) => {
                    tracing::warn!(error = %message, "failed to update autostart entry");
                    launch_ui.update(app, |state, cx| state.push_toast(message, cx));
                }
            }
        });

        let tray_config = self.context.config.clone();
        let on_minimize_to_tray = std::sync::Arc::new(move |value: bool, app: &mut App| {
            tray_config.update(app, |config, _| {
                config.minimize_to_tray_on_close = value;
                if let Err(error) = config.save() {
                    tracing::warn!(error = %error, "failed to save tray setting");
                }
            });
        });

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
            on_theme_change,
            BehaviorSettings {
                auto_scan,
                launch_on_startup,
                minimize_to_tray,
                on_auto_scan,
                on_launch_on_startup,
                on_minimize_to_tray,
            },
            on_select_dir,
            on_scan,
        )
        .into_any_element()
    }

    /// 曲目列表（虚拟列表 + 分页加载）。
    fn render_track_list(&self, tokens: ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let (tracks, current_track_id, is_loading, search_query, browse_focus, artists, albums) = {
            let ui = self.context.ui.read(cx);
            (
                ui.loaded_tracks.clone(),
                ui.current_track_id,
                ui.is_loading_more,
                ui.current_search_query.clone(),
                ui.browse_focus.clone(),
                ui.artists.clone(),
                ui.albums.clone(),
            )
        };
        // 定位按钮要知道当前曲目在窗口里的位置；不在窗口内就不显示。
        let current_index =
            current_track_id.and_then(|id| tracks.iter().position(|track| track.id == id));

        let wiring = self.wiring();
        let on_play_track = move |id: TrackId, app: &mut App| {
            request_track_play(&wiring, id, true, app);
        };

        // 下钻层（某个歌手 / 专辑）在列表顶部显示一条上下文，返回键不必去顶栏找。
        // 同时带上详情页类型，让 track_list 渲染封面 + 元信息 + 播放头部。
        let crumb = browse_focus.as_ref().map(|focus| match focus {
            BrowseFocus::Artist(name) => {
                use crate::ui::components::detail_header::DetailKind;
                let track_count = artists
                    .iter()
                    .find(|entry| entry.name == *name)
                    .map_or(tracks.len() as u32, |entry| entry.track_count);
                ListCrumb {
                    back_label: "← 全部歌手",
                    title: name.clone(),
                    count: tracks.len(),
                    detail: Some(DetailKind::Artist { track_count }),
                }
            }
            BrowseFocus::Album(name) => {
                use crate::ui::components::detail_header::DetailKind;
                let entry = albums.iter().find(|entry| entry.name == *name);
                let track_count = entry.map_or(tracks.len() as u32, |entry| entry.track_count);
                let artist =
                    entry.map_or_else(|| "未知艺人".to_owned(), |entry| entry.artist.clone());
                ListCrumb {
                    back_label: "← 全部专辑",
                    title: name.clone(),
                    count: tracks.len(),
                    detail: Some(DetailKind::Album {
                        artist,
                        track_count,
                    }),
                }
            }
        });
        let crumb_ui = self.context.ui.clone();
        let on_crumb_back = move |app: &mut App| {
            crumb_ui.update(app, |state, cx| {
                state.go_back(cx);
            });
        };

        let menu_ui = self.context.ui.clone();

        // 索引条用**全库**分组数据，而不是当前已加载的窗口。
        // 分页一次只取 50 首，按窗口算会导致「滚到底之前只看到 A/B/C」。
        let title_index = self.context.ui.read(cx).title_index.clone();
        // 排序功能已移除，列表固定按标题升序，因此不再需要判断当前排序。
        let show_index = search_query.trim().is_empty() && browse_focus.is_none();
        let labels: Vec<&'static str> = if show_index {
            title_index
                .iter()
                .map(|(label, _)| {
                    // 分组标签来自仓储的静态字母集合，这里转成 `&'static str`
                    // 以免每次渲染都分配字符串。
                    crate::ui::components::list_chrome::static_group(label)
                })
                .collect()
        } else {
            Vec::new()
        };
        let offsets: Vec<u64> = if show_index {
            title_index.iter().map(|(_, offset)| *offset).collect()
        } else {
            Vec::new()
        };

        let jump_ui = self.context.ui.clone();
        let jump_scroll = self.track_scroll.clone();
        self.index_bar.update(cx, |bar, cx| {
            bar.update(
                tokens,
                std::rc::Rc::new(labels),
                std::rc::Rc::new(move |bucket: usize, app: &mut App| {
                    let Some(&offset) = offsets.get(bucket) else {
                        return;
                    };
                    // 索引给的是全库偏移，列表只有滑动窗口：先让状态把窗口
                    // 重置到目标页，再把新窗口的第一行滚到顶部。
                    let row =
                        jump_ui.update(app, |state, cx| state.jump_to_offset(offset as usize, cx));
                    jump_scroll.scroll_to_item(row, gpui_kit::ScrollStrategy::Top);
                }),
                cx,
            );
        });

        let list = track_list(
            &tokens,
            tracks,
            &search_query,
            current_track_id,
            current_index,
            is_loading,
            self.thumbnail_store.clone(),
            &self.track_scroll,
            on_play_track,
            {
                // 菜单尺寸在打开时就按窗口夹好：点列表最底下那首歌也不会弹到窗口外。
                let on_context: ContextCallback = std::sync::Arc::new(
                    move |id: TrackId,
                          position: gpui_kit::Point<gpui_kit::Pixels>,
                          viewport: gpui_kit::Size<gpui_kit::Pixels>,
                          app: &mut App| {
                        menu_ui.update(app, |state, cx| {
                            state.open_track_menu(id, position, viewport, cx);
                        });
                    },
                );
                Some(on_context)
            },
            crumb,
            on_crumb_back,
            track_list::ChromeWiring {
                index_bar: Some(self.index_bar.clone()),
                back_to_top: Some(self.back_to_top.clone()),
            },
        );

        // 搜索时先展示「专辑 / 艺术家」分类结果，再展示曲目列表。
        // 两者共用同一个搜索词，点击分类项复用已有的下钻导航。
        if search_query.trim().is_empty() {
            return list.into_any_element();
        }

        let album_ui = self.context.ui.clone();
        let artist_ui = self.context.ui.clone();
        div()
            .flex()
            .flex_1()
            .min_h(px(0.0))
            .min_w(px(0.0))
            .flex_col()
            .child(crate::ui::components::search_groups::search_groups(
                &tokens,
                &search_query,
                &albums,
                &artists,
                move |name, app| {
                    album_ui.update(app, |state, cx| state.open_album(name, cx));
                },
                move |name, app| {
                    artist_ui.update(app, |state, cx| state.open_artist(name, cx));
                },
            ))
            .child(list)
            .into_any_element()
    }
}

impl Root {
    /// 队列抽屉：右侧浮层 + 半透明遮罩，只做透明度动画，不动任何布局。
    fn render_queue_drawer(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tokens = *tokens;
        let (tracks, current) = {
            let ui = self.context.ui.read(cx);
            (ui.play_queue.clone(), ui.current_track_id)
        };
        let wiring = self.wiring();
        let data = QueueData {
            tracks,
            current,
            on_play: std::sync::Arc::new(move |id, app| {
                request_track_play(&wiring, id, true, app);
            }),
        };

        let mask_ui = self.context.ui.clone();
        let close_ui = self.context.ui.clone();

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            // 遮罩：点击关闭。放在面板之前，天然位于面板下层。
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(gpui_kit::black().opacity(0.3))
                    .on_mouse_down(MouseButton::Left, move |_, _, app| {
                        mask_ui.update(app, |state, cx| state.close_queue_drawer(cx));
                    }),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .h_full()
                    .w(px(320.0))
                    .flex()
                    .flex_col()
                    .bg(tokens.surface)
                    .border_l(px(1.0))
                    .border_color(tokens.border)
                    .child(
                        div()
                            .h(px(44.0))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px_4()
                            .border_b(px(1.0))
                            .border_color(tokens.border)
                            .child(
                                div()
                                    .text_size(tokens.font_small())
                                    .text_color(tokens.foreground)
                                    .child("播放队列"),
                            )
                            .child(
                                gpui_kit::component::button::Button::new("queue-drawer-close")
                                    .label("关闭")
                                    .on_click(move |_, _, app| {
                                        close_ui
                                            .update(app, |state, cx| state.close_queue_drawer(cx));
                                    }),
                            ),
                    )
                    .child(queue_panel(&tokens, data)),
            )
            // 淡入 / 淡出：只改透明度，布局完全不变。
            .with_animation(
                "queue-drawer-fade-in",
                // 铃音侧栏的配方：opacity 200ms、cubic-bezier(0.22, 1, 0.36, 1)。
                Animation::new(std::time::Duration::from_millis(200)).with_easing({
                    let ease = cubic_bezier(0.22, 1.0, 0.36, 1.0);
                    move |delta| ease(delta)
                }),
                move |el, delta| el.opacity(delta),
            )
    }

    /// 专辑排序下拉菜单。
    ///
    /// 结构与右键菜单一致：全屏透明遮罩接收外部点击，菜单本体绝对定位在
    /// 按钮左下方。三个选项里当前生效的那项打勾。
    fn render_sort_menu(&self, tokens: &ThemeTokens, cx: &App) -> gpui_kit::AnyElement {
        use crate::ui::components::album_grid::AlbumSort;
        let tokens = *tokens;
        let Some(anchor) = self.context.ui.read(cx).album_sort_menu else {
            return div().into_any_element();
        };
        let current = self.context.ui.read(cx).album_sort;

        let close_ui = self.context.ui.clone();
        let mut items = div()
            .absolute()
            .left(px(anchor.x))
            .top(px(anchor.y))
            .w(px(crate::ui::state::SORT_MENU_WIDTH))
            .py(px(4.0))
            .rounded(px(10.0))
            .bg(tokens.surface)
            .border(px(1.0))
            .border_color(tokens.border)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

        for sort in [
            AlbumSort::Name,
            AlbumSort::RecentlyAdded,
            AlbumSort::TrackCount,
        ] {
            let pick_ui = self.context.ui.clone();
            let selected = sort == current;
            items = items.child(
                div()
                    .id(gpui_kit::SharedString::from(format!(
                        "sort-menu-{}",
                        sort.text()
                    )))
                    .h(px(crate::ui::state::SORT_MENU_ITEM_HEIGHT))
                    .px(px(12.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(tokens.font_caption())
                    .text_color(tokens.foreground)
                    .cursor_pointer()
                    .hover(move |style| style.bg(tokens.hover))
                    .on_click(move |_, _, app| {
                        pick_ui.update(app, |state, cx| {
                            state.album_sort = sort;
                            state.album_sort_menu = None;
                            cx.notify();
                        });
                    })
                    .child(sort.text())
                    // 当前项打勾，让用户知道现在按什么排。
                    .when(selected, |this| {
                        this.child(
                            gpui_kit::component::Icon::default()
                                .data(crate::ui::icons::CHECK)
                                .with_size(px(14.0)),
                        )
                    }),
            );
        }

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .on_mouse_down(MouseButton::Left, move |_, _, app| {
                close_ui.update(app, |state, cx| {
                    state.album_sort_menu = None;
                    cx.notify();
                });
            })
            .child(items)
            .into_any_element()
    }

    /// 曲目右键菜单：目前只有「下一首播放」一项。
    ///
    /// 菜单贴着鼠标位置渲染，外层铺一层透明遮罩，点空白处即关闭。
    fn render_track_menu(
        &self,
        tokens: &ThemeTokens,
        menu: crate::ui::state::TrackContextMenu,
    ) -> impl IntoElement {
        let tokens = *tokens;
        let close_ui = self.context.ui.clone();
        let play_ui = self.context.ui.clone();

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .on_mouse_down(MouseButton::Left, move |_, _, app| {
                close_ui.update(app, |state, cx| state.close_track_menu(cx));
            })
            .child(
                div()
                    .absolute()
                    .left(px(menu.x))
                    .top(px(menu.y))
                    .w(px(176.0))
                    .py_1()
                    .rounded(px(10.0))
                    .bg(tokens.surface)
                    .border(px(1.0))
                    .border_color(tokens.border)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .id("track-menu-play-next")
                            .px_3()
                            .py_2()
                            .text_size(tokens.font_caption())
                            .text_color(tokens.foreground)
                            .cursor_pointer()
                            .hover(move |style| style.bg(tokens.hover))
                            .on_click(move |_, _, app| {
                                play_ui.update(app, |state, cx| {
                                    let ok = state.enqueue_next(menu.track_id, cx);
                                    state.close_track_menu(cx);
                                    if ok {
                                        state.push_toast("已加入下一首播放", cx);
                                    } else {
                                        state.push_toast("这首歌不在当前列表里", cx);
                                    }
                                });
                            })
                            .child("下一首播放"),
                    ),
            )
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
                .rounded(px(10.0))
                .bg(tokens.foreground)
                .text_color(tokens.background)
                .text_size(tokens.font_caption())
                .child(message),
        )
}

/// 全局错误提示。
fn render_toast(tokens: &ThemeTokens, message: String, closing: bool) -> impl IntoElement {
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
                .rounded(px(10.0))
                .bg(tokens.surface)
                .border(px(1.0))
                .border_color(tokens.danger)
                .text_size(tokens.font_small())
                .text_color(tokens.danger)
                .child(message),
        )
        // 150ms 淡入 / 淡出，只改透明度。
        .with_animation(
            if closing {
                "toast-fade-out"
            } else {
                "toast-fade-in"
            },
            Animation::new(std::time::Duration::from_millis(150)),
            move |el, delta| el.opacity(if closing { 1.0 - delta } else { delta }),
        )
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.context.tokens(cx);
        self.sync_view_tokens(tokens, cx);

        // 浮层文案提前取出：后面的布局会把 `cx` 移进闭包。
        let hotkey_osd = self.context.ui.read(cx).osd().map(str::to_owned);
        let toast = self
            .toast
            .as_ref()
            .map(|toast| (toast.message.clone(), self.toast_closing));
        let is_immersive = self.context.ui.read(cx).is_immersive;

        let root_focus = self.focus_handle.clone();
        let on_root_mouse_down = cx.listener(move |_, _, window, app| {
            window.focus(&root_focus, app);
        });
        let track_focus = self.focus_handle.clone();

        let context_menu = self.context.ui.read(cx).context_menu;
        let sort_menu_open = self.context.ui.read(cx).album_sort_menu.is_some();
        let queue_open = self.context.ui.read(cx).show_right_panel;

        let mut root = div()
            // 根容器需要显式的 id 与 role：它通过 `track_focus` 接管键盘焦点，
            // 但没有可访问性节点时，屏幕阅读器只能朗读整个窗口。补上这两项，
            // 焦点落回根容器时会被识别成「应用主区域」而不是一片空白。
            .id("sonvel-root")
            .role(gpui_kit::Role::Main)
            .relative()
            .size_full()
            .overflow_hidden()
            .track_focus(&track_focus)
            .flex()
            .flex_col()
            .bg(tokens.background)
            .on_mouse_down(MouseButton::Left, on_root_mouse_down)
            .on_key_down(cx.listener(move |root, event: &KeyDownEvent, window, cx| {
                if event.is_held {
                    return;
                }
                // Ctrl+K：唤起命令面板。面板已打开时再按一次收起（开关语义）。
                if event.keystroke.key.eq_ignore_ascii_case("k")
                    && event.keystroke.modifiers.control
                {
                    cx.stop_propagation();
                    if root.command_palette.is_some() {
                        root.command_palette = None;
                        // 用 `Context::notify` 通知 Root 重绘，保证连续按能反复开关。
                        cx.notify();
                    } else {
                        root.open_command_palette(window, cx);
                    }
                    return;
                }
                if event.keystroke.key.eq_ignore_ascii_case("escape")
                    && root.context.ui.read(cx).is_immersive
                {
                    root.context
                        .ui
                        .update(cx, |state, cx| state.set_immersive(false, cx));
                    cx.stop_propagation();
                    return;
                }
                let Some(action) = root.app_hotkey_action(&event.keystroke, window, cx) else {
                    return;
                };
                cx.stop_propagation();
                root.handle_hotkey_action(action, cx);
            }))
            .child(self.render_top_bar(&tokens, window, cx))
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
        if let Some((message, closing)) = toast {
            root = root.child(render_toast(&tokens, message, closing));
        }
        if queue_open {
            root = root.child(self.render_queue_drawer(&tokens, cx));
        }
        if let Some(menu) = context_menu {
            root = root.child(self.render_track_menu(&tokens, menu));
        }
        // 专辑排序下拉：与右键菜单同一层，点遮罩关闭。
        if sort_menu_open {
            root = root.child(self.render_sort_menu(&tokens, cx));
        }
        // 命令面板放在最后：它要盖住所有其他浮层。
        if let Some(palette) = self.command_palette.clone() {
            palette.update(cx, |state, cx| state.update_tokens(tokens, cx));
            root = root.child(palette);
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
