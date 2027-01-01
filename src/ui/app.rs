use std::time::Duration;

use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt, AnyElement, AnyWindowHandle, App, AppContext, Context, Entity,
    FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    ParentElement, PathPromptOptions, Render, StatefulInteractiveElement, Styled, Subscription,
    UniformListScrollHandle, Window, div, px,
};

use crate::application::PlaylistService;
use crate::base::bus::{AppEvent, HotkeyCommand, PlaybackStatus, TrayCommand};
use crate::base::config::{Config, HotkeyAction};
use crate::base::id::{PlaylistId, TrackId};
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
use crate::ui::components::playlist_view::{
    playlist_batch_panel, playlist_chip_bar, playlist_hero, playlist_meta_line,
};
use crate::ui::components::progress_bar::{ProgressBarState, ProgressBarView};
use crate::ui::components::queue_panel::{QueueData, queue_panel};
use crate::ui::components::search_box::SearchBoxState;
use crate::ui::components::settings_view::{
    BehaviorSettings, DirCallback, DirRemoveCallback, EditConfig, ToastCallback, settings_view,
};
use crate::ui::components::sidebar::{settings_sidebar, sidebar};
use crate::ui::components::statistics_view::statistics_view;
use crate::ui::components::thumbnail::{ContextCallback, ThumbnailStore};
use crate::ui::components::top_bar::{TopBarActions, TopBarState, top_bar};
use crate::ui::components::track_list::{self as track_list, ListCrumb, track_list};
use crate::ui::context::{ThemeTokens, UiContext};
use crate::ui::icons;
use crate::ui::state::{
    BrowseFocus, NowPlayingState, PlaylistDialogKind, PlaylistDialogState, SidebarItem, UiState,
};
use crate::ui::theme::{ThemeChoice, apply_theme, cubic_bezier};

use crate::ui::playback::{
    PlaybackWiring, TransportAction, apply_transport, next_track, previous_track,
    request_track_play, send_seek_command, send_seek_from_control, set_volume, toggle_playback,
    transport_action,
};

// Bound UI-thread work so event bursts cannot starve frame rendering.
const MAX_EVENTS_PER_FRAME: usize = 64;
const EVENT_POLL_INTERVAL: Duration = Duration::from_millis(100);

/// 主内容区最大宽度：宽屏下居中留白，窄窗口下自然铺满。
const MAIN_CONTENT_MAX_WIDTH: f32 = 1340.0;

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
    /// 歌单详情页曲目列表的独立滚动句柄。
    playlist_scroll: UniformListScrollHandle,
    /// 歌单新建/重命名对话框的名称输入框。
    playlist_name_input: Entity<InputState>,
    /// 歌单详情页的页内筛选输入框。
    playlist_filter_input: Entity<InputState>,
    /// 两个输入框的变更订阅（只为保活）。
    _playlist_name_subscription: Subscription,
    _playlist_filter_subscription: Subscription,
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
    /// 配置观察：任何设置写入后触发 Root 重绘（强调色、侧栏宽度等即时生效）。
    _config_observation: Subscription,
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
            let eq_ui = context.ui.clone();
            let bar_fav_ui = context.ui.clone();
            let bar_fav_services = context.services.clone();
            let bar_fav_state = player_bar_state.clone();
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
                        set_volume(&volume_wiring, value, _app);
                    },
                    move |_app| {
                        immersive_ui.update(_app, |state, cx| state.toggle_immersive(cx));
                    },
                    move |_app| {
                        queue_ui.update(_app, |state, cx| state.toggle_queue_drawer(cx));
                    },
                    move |id, favorite, app| match bar_fav_services
                        .library
                        .set_favorite(id, favorite)
                    {
                        Ok(()) => {
                            bar_fav_ui.update(app, |state, cx| {
                                state.set_local_favorite(id, favorite, cx)
                            });
                            bar_fav_state
                                .update(app, |bar, cx| bar.set_favorite_flag(id, favorite, cx));
                        }
                        Err(error) => {
                            tracing::warn!(error = %error, "failed to update favorite");
                            bar_fav_ui
                                .update(app, |state, cx| state.push_toast("更新收藏失败", cx));
                        }
                    },
                    move |_app| {
                        eq_ui.update(_app, |state, cx| {
                            state.select_sidebar(SidebarItem::Settings, cx);
                            state.navigate_settings_tab(
                                crate::ui::state::SettingsTab::Equalizer,
                                cx,
                            );
                        });
                    },
                )
            })
        };

        let immersive_view = {
            let immersive_state = now_playing_state.clone();
            let exit_state = context.ui.clone();
            let queue_state = context.ui.clone();
            let lyrics = lyrics_view.clone();
            let progress = progress_bar_view.clone();
            let immersive_bar_state = player_bar_state.clone();
            let config_state = context.config.clone();
            let play_wiring = wiring.clone();
            let prev_wiring = wiring.clone();
            let next_wiring = wiring.clone();
            let mode_ui = context.ui.clone();
            let on_immersive_toggle_play = move |app: &mut App| toggle_playback(&play_wiring, app);
            let on_immersive_previous = move |app: &mut App| previous_track(&prev_wiring, app);
            let on_immersive_next = move |app: &mut App| next_track(&next_wiring, app);
            let on_immersive_mode = move |app: &mut App| {
                mode_ui.update(app, |state, cx| state.cycle_play_mode(cx));
            };
            let theme_config = context.config.clone();
            let like_ui = context.ui.clone();
            let like_services = context.services.clone();
            let like_bar = player_bar_state.clone();
            let on_immersive_like = move |app: &mut App| {
                let Some(id) = like_ui.read(app).current_track_id else {
                    return;
                };
                let current_favorite = {
                    let state = like_ui.read(app);
                    state
                        .loaded_tracks
                        .iter()
                        .find(|track| track.id == id)
                        .map(|track| track.favorite)
                        .or_else(|| {
                            state
                                .play_queue
                                .iter()
                                .find(|track| track.id == id)
                                .map(|track| track.favorite)
                        })
                        .unwrap_or(false)
                };
                let next = !current_favorite;
                match like_services.library.set_favorite(id, next) {
                    Ok(()) => {
                        like_ui.update(app, |state, cx| state.set_local_favorite(id, next, cx));
                        like_bar.update(app, |bar, cx| bar.set_favorite_flag(id, next, cx));
                    }
                    Err(error) => {
                        tracing::warn!(error = %error, "failed to update favorite");
                        like_ui.update(app, |state, cx| state.push_toast("更新收藏失败", cx));
                    }
                }
            };
            let playlist_ui = context.ui.clone();
            let on_immersive_add_playlist = move |app: &mut App| {
                playlist_ui.update(app, |state, cx| {
                    state.push_toast("请在歌曲列表右键选择「添加到歌单」", cx)
                });
            };
            let info_state = now_playing_state.clone();
            let info_ui = context.ui.clone();
            let on_immersive_track_info = move |app: &mut App| {
                let message = {
                    let state = info_state.read(app);
                    if state.is_empty() {
                        "当前没有正在播放的歌曲".to_owned()
                    } else {
                        format!(
                            "{} — {} · 专辑《{}》",
                            state.title(),
                            state.artist(),
                            state.album()
                        )
                    }
                };
                info_ui.update(app, |ui, cx| ui.push_toast(message, cx));
            };
            let on_immersive_theme = move |app: &mut App| {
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
            cx.new(|_| {
                ImmersiveView::new(
                    immersive_state,
                    lyrics,
                    progress,
                    immersive_bar_state,
                    config_state,
                    tokens,
                    move |app| {
                        exit_state.update(app, |state, cx| state.set_immersive(false, cx));
                    },
                    move |app| {
                        queue_state.update(app, |state, cx| state.toggle_queue_drawer(cx));
                    },
                    on_immersive_theme,
                    on_immersive_toggle_play,
                    on_immersive_previous,
                    on_immersive_next,
                    on_immersive_mode,
                    on_immersive_like,
                    on_immersive_add_playlist,
                    on_immersive_track_info,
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
        let playlist_scroll = UniformListScrollHandle::new();
        let playlist_name_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("例如 · 夜晚回家的路"));
        let playlist_name_subscription = cx.subscribe(
            &playlist_name_input,
            |root: &mut Root, _, event: &InputEvent, cx| match event {
                InputEvent::Change => {
                    let value = root.playlist_name_input.read(cx).value().to_string();
                    root.context
                        .ui
                        .update(cx, |state, cx| state.set_playlist_dialog_value(value, cx));
                }
                InputEvent::PressEnter { .. } => {
                    root.context
                        .ui
                        .update(cx, |state, cx| state.submit_playlist_dialog(cx));
                }
                _ => {}
            },
        );
        let playlist_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("筛选这个歌单"));
        let playlist_filter_subscription = cx.subscribe(
            &playlist_filter_input,
            |root: &mut Root, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = root.playlist_filter_input.read(cx).value().to_string();
                    root.context
                        .ui
                        .update(cx, |state, cx| state.set_playlist_filter(value, cx));
                }
            },
        );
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
        let config_observation = cx.observe(&context.config, |_, _, cx| cx.notify());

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
            playlist_scroll,
            playlist_name_input,
            playlist_filter_input,
            _playlist_name_subscription: playlist_name_subscription,
            _playlist_filter_subscription: playlist_filter_subscription,
            index_bar,
            back_to_top,
            search_box,
            hotkey_settings,
            command_palette: None,
            window_handle: None,
            window_focused,
            _window_activation: window_activation,
            _config_observation: config_observation,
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
                let current = ui_state
                    .read(cx)
                    .is_current_playback_session(snapshot.session)
                    && ui_state.read(cx).is_active_playback_request();
                if current {
                    let accepted = self
                        .player_bar_state
                        .update(cx, |state, cx| state.on_playback_snapshot(snapshot, cx));
                    if accepted {
                        // 当前会话收到并通过修订检查的 Playing Progress 才计数；
                        // play_counted_session 保证同一 Session 最多一次。
                        ui_state.update(cx, |state, _| {
                            state.record_playback_if_needed(snapshot.session, snapshot.status);
                        });
                    }
                    self.lyrics_view.update(cx, |view, cx| {
                        view.set_position(snapshot.position, cx);
                    });
                    // 断点续播只记录当前会话正在播放的位置。旧会话不能写入新曲目。
                    if snapshot.status == PlaybackStatus::Playing
                        && let Some(id) = self.context.ui.read(cx).current_track_id
                    {
                        let library = self.context.services.library.clone();
                        library.save_position(
                            id,
                            snapshot.position.as_millis().min(u64::MAX as u128) as u64,
                        );
                    }
                }
                None
            }
            AppEvent::PlaybackStatusChanged {
                session,
                revision,
                status,
            } => {
                if ui_state.read(cx).is_current_playback_session(session) {
                    self.player_bar_state.update(cx, |state, cx| {
                        state.on_playback_status_changed(session, revision, status, cx)
                    });
                    ui_state.update(cx, |state, _| {
                        state.on_playback_status_changed(session, status)
                    });
                }
                None
            }
            AppEvent::PlaybackEnded { session } => {
                let next_track = ui_state.update(cx, |state, cx| {
                    if !state.on_playback_ended(session) {
                        return None;
                    }
                    state.request_next_track(true, cx)
                });
                if let Some(id) = next_track {
                    request_track_play(&self.wiring(), id, true, cx);
                }
                None
            }
            AppEvent::PlaybackFailed {
                session,
                path,
                reason,
            } => {
                if ui_state.update(cx, |state, _| state.on_playback_failed(session)) {
                    tracing::warn!(path = %path.display(), %reason, "playback failed");
                    self.show_toast(format!("无法播放：{reason}"), cx);
                }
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
                // 手动扫描由 `UiState::scan_directories` 收尾刷新，这里跳过，
                // 否则两条路径会互相推进代次、把对方的加载结果作废。
                ui_state.update(cx, |state, cx| {
                    if !state.is_scanning {
                        state.reload_library(cx);
                    }
                });
                None
            }
            AppEvent::PlaybackSeekCompleted {
                session,
                revision,
                request_id,
                position,
                succeeded,
            } => {
                if ui_state.read(cx).is_current_playback_session(session) {
                    self.player_bar_state.update(cx, |state, cx| {
                        state.on_seek_completed(
                            session, revision, request_id, position, succeeded, cx,
                        )
                    });
                    ui_state.update(cx, |state, _| {
                        state.complete_manual_seek(request_id, succeeded)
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
            || self
                .playlist_filter_input
                .read(app)
                .focus_handle(app)
                .is_focused(window)
            || self
                .playlist_name_input
                .read(app)
                .focus_handle(app)
                .is_focused(window)
        {
            return None;
        }
        let config = self.context.config.read(app);
        if !config.app_hotkeys_enabled {
            return None;
        }
        let bindings = config.app_hotkeys.clone();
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
            PaletteCommand::GoFavorites => {
                self.context.ui.update(cx, |state, cx| {
                    state.select_sidebar(SidebarItem::Favorites, cx)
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
        let playlist_service = self.context.services.playlists.clone();
        let library_path = self.context.config.read(cx).library_paths.first().cloned();
        self.context.ui.update(cx, |state, cx| {
            state.set_library_service(library_service);
            state.set_playlist_service(playlist_service);
            state.set_library_path(library_path, cx);
            state.load_playlists(cx);
            state.load_next_page(cx);
            // 索引条与首屏分页并行加载：它查的是一份轻量聚合，
            // 不等 300 多首全部翻完，进来就能看到完整的 A-Z。
            state.load_title_index(cx);
            state.load_sidebar_aggregates(cx);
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

    /// 窗口顶栏（AppUI v1：高 52，品牌区 236 | 返回 + 居中搜索 | 沉浸 · 主题 · 设置 + 窗口按钮）。
    ///
    /// 侧栏固定常显、扫描入口放在设置页，顶栏不再有折叠与刷新按钮。
    fn render_top_bar(&self, tokens: &ThemeTokens, window: &Window, cx: &App) -> impl IntoElement {
        let (settings_active, can_back, hover_tracker, immersive_active) = {
            let ui = self.context.ui.read(cx);
            (
                ui.sidebar_selection == SidebarItem::Settings,
                ui.can_go_back(),
                ui.hover_tracker,
                ui.is_immersive,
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

        let immersive_ui = self.context.ui.clone();
        let on_toggle_immersive = move |app: &mut App| {
            immersive_ui.update(app, |state, cx| state.toggle_immersive(cx));
        };

        top_bar(
            tokens,
            TopBarState {
                can_back,
                is_maximized: window.is_maximized(),
                is_dark: tokens.is_dark,
                settings_active,
                immersive_active,
                hover_tracker,
            },
            TopBarActions {
                on_back: Box::new(on_back),
                on_toggle_theme: Box::new(on_toggle_theme),
                on_toggle_immersive: Box::new(on_toggle_immersive),
                on_open_settings: Box::new(on_open_settings),
                on_hover_icon: Box::new(on_hover_icon),
            },
            self.search_box.clone(),
        )
    }

    /// 主体：侧栏 + 主内容（队列抽屉是 Root 顶层浮层，不占这一行布局）。
    fn render_body(&self, tokens: ThemeTokens, cx: &mut Context<Self>) -> impl IntoElement {
        let (sidebar_selection, settings_tab, active_playlist, playlists) = {
            let ui = self.context.ui.read(cx);
            (
                ui.sidebar_selection,
                ui.settings_tab,
                ui.active_playlist,
                ui.playlists.clone(),
            )
        };
        let sidebar_counts = {
            let ui = self.context.ui.read(cx);
            vec![
                (SidebarItem::LocalMusic, ui.total_tracks),
                (SidebarItem::Albums, ui.albums.len()),
                (SidebarItem::Artists, ui.artists.len()),
                (SidebarItem::Folders, ui.folders.len()),
                (SidebarItem::Genres, ui.genres.len()),
            ]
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
            let open_playlist_ui = self.context.ui.clone();
            let on_open_playlist = move |id: PlaylistId, app: &mut App| {
                open_playlist_ui.update(app, |state, cx| state.open_playlist(id, cx));
            };
            let more_playlist_ui = self.context.ui.clone();
            let on_playlist_more = move |id: PlaylistId,
                                         position: gpui_kit::Point<gpui_kit::Pixels>,
                                         viewport: gpui_kit::Size<gpui_kit::Pixels>,
                                         app: &mut App| {
                more_playlist_ui.update(app, |state, cx| {
                    state.open_playlist_menu(id, position, viewport, cx);
                });
            };
            let new_playlist_ui = self.context.ui.clone();
            let on_new_playlist = move |app: &mut App| {
                new_playlist_ui.update(app, |state, cx| {
                    state.open_playlist_dialog(PlaylistDialogKind::Create, cx);
                });
            };
            let scan_ui = self.context.ui.clone();
            let scan_paths = self.context.config.read(cx).library_paths.clone();
            let on_sidebar_scan = move |app: &mut App| {
                let paths = scan_paths.clone();
                scan_ui.update(app, |state, cx| state.scan_directories(paths, cx));
            };
            let immersive_ui = self.context.ui.clone();
            let on_sidebar_immersive = move |app: &mut App| {
                immersive_ui.update(app, |state, cx| state.toggle_immersive(cx));
            };
            sidebar(
                cx,
                &tokens,
                sidebar_selection,
                active_playlist,
                &sidebar_counts,
                &playlists,
                on_select_sidebar,
                on_open_playlist,
                on_playlist_more,
                on_new_playlist,
                on_sidebar_scan,
                on_sidebar_immersive,
            )
            .into_any_element()
        };

        div()
            .flex()
            .flex_1()
            .min_h(px(0.0))
            .child(side)
            // 宽屏下主内容区居中限宽，留出暖色外壳的呼吸感；窄窗口自动铺满。
            .child(
                div().flex().flex_1().min_w(px(0.0)).justify_center().child(
                    div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .max_w(px(MAIN_CONTENT_MAX_WIDTH))
                        .min_w(px(0.0))
                        .min_h(px(0.0))
                        .child(main_content),
                ),
            )
    }

    /// 主内容区：设置页、歌手 / 专辑 / 统计页，或曲目列表。
    fn render_main_content(&self, tokens: ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        // 先把选择读出来：`read` 的守卫不能在 match 分支里存活，否则下面借不到 `cx`。
        let (
            selected,
            browse_focus,
            active_playlist,
            artists,
            albums,
            genres,
            folders,
            stats,
            total_tracks,
        ) = {
            let ui = self.context.ui.read(cx);
            (
                ui.sidebar_selection,
                ui.browse_focus.clone(),
                ui.active_playlist,
                ui.artists.clone(),
                ui.albums.clone(),
                ui.genres.clone(),
                ui.folders.clone(),
                ui.stats,
                ui.total_tracks,
            )
        };
        let (album_count, artist_count, folder_count) =
            (albums.len(), artists.len(), folders.len());

        // 歌单详情页是独立视图（头部 + 信息行 + 复用 track_list）。
        if let Some(playlist_id) = active_playlist {
            return self.render_playlist_page(tokens, playlist_id, cx);
        }

        // 下钻层就是普通曲目列表：过滤条件已由 `active_filter` 按名字接管，
        // 因此这里不需要单独的「歌手详情」视图。
        if browse_focus.is_some() {
            return self.render_track_list(tokens, cx);
        }

        let content: AnyElement = match selected {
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

            SidebarItem::Genres => {
                let genre_ui = self.context.ui.clone();
                crate::ui::components::browse_views::genre_page(
                    &tokens,
                    &genres,
                    move |name, app| {
                        genre_ui.update(app, |state, cx| state.open_genre(name, cx));
                    },
                )
                .into_any_element()
            }
            SidebarItem::Folders => {
                let folder_ui = self.context.ui.clone();
                crate::ui::components::browse_views::folder_page(
                    &tokens,
                    &folders,
                    move |path, app| {
                        folder_ui.update(app, |state, cx| state.open_folder(path, cx));
                    },
                )
                .into_any_element()
            }
            SidebarItem::Statistics => statistics_view(&tokens, stats).into_any_element(),
            _ => self.render_track_list(tokens, cx),
        };
        if matches!(
            selected,
            SidebarItem::Albums | SidebarItem::Artists | SidebarItem::Genres | SidebarItem::Folders
        ) {
            let tabs_ui = self.context.ui.clone();
            let import_config = self.context.config.clone();
            let import_ui = self.context.ui.clone();
            let on_import = move |app: &mut App| {
                prompt_for_library_path(import_config.clone(), import_ui.clone(), app);
            };
            let scan_ui = self.context.ui.clone();
            let scan_paths = self.context.config.read(cx).library_paths.clone();
            let on_scan = move |app: &mut App| {
                let paths = scan_paths.clone();
                scan_ui.update(app, |state, cx| state.scan_directories(paths, cx));
            };
            return div()
                .w_full()
                .h_full()
                .flex()
                .flex_col()
                .bg(tokens.palette.bg)
                .child(crate::ui::components::browse_views::library_page_head(
                    &tokens,
                    total_tracks as u64,
                    album_count,
                    artist_count,
                    folder_count,
                    on_import,
                    on_scan,
                ))
                .child(crate::ui::components::browse_views::library_tabs(
                    &tokens,
                    selected,
                    move |item, app| {
                        tabs_ui.update(app, |state, cx| state.select_sidebar(item, cx));
                    },
                ))
                .child(div().flex_1().min_h(px(0.0)).child(content))
                .into_any_element();
        }
        content
    }

    /// 收藏切换回调：写库成功后只更新内存副本并提示。
    fn favorite_callback(&self) -> impl Fn(TrackId, bool, &mut App) + 'static {
        let ui = self.context.ui.clone();
        let services = self.context.services.clone();
        let bar = self.player_bar_state.clone();
        move |id, favorite, app| match services.library.set_favorite(id, favorite) {
            Ok(()) => {
                ui.update(app, |state, cx| state.set_local_favorite(id, favorite, cx));
                bar.update(app, |bar, cx| bar.set_favorite_flag(id, favorite, cx));
            }
            Err(error) => {
                tracing::warn!(error = %error, "failed to update favorite");
                ui.update(app, |state, cx| state.push_toast("更新收藏失败", cx));
            }
        }
    }

    /// 设置页：曲库目录、外观、快捷键三个 Tab。
    fn render_settings(&self, tokens: ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let (library_path, is_scanning, settings_tab) = {
            let ui = self.context.ui.read(cx);
            (ui.library_path.clone(), ui.is_scanning, ui.settings_tab)
        };
        let config_snapshot = self.context.config.read(cx).clone();

        let config = self.context.config.clone();
        let hotkey_settings = self.hotkey_settings.clone();
        hotkey_settings.update(cx, |state, cx| state.update_tokens(tokens, cx));

        // 设置页唯一的写入口：改字段 → 立即保存 → 通知 Config 观察者（Root / 沉浸页 / 歌词）。
        let edit_config: EditConfig = {
            let config = self.context.config.clone();
            std::sync::Arc::new(move |mutate: Box<dyn FnOnce(&mut Config)>, app: &mut App| {
                config.update(app, |config, cx| {
                    mutate(config);
                    if let Err(error) = config.save() {
                        tracing::warn!(error = %error, "failed to save settings");
                    }
                    cx.notify();
                });
            })
        };

        let toast_ui = self.context.ui.clone();
        let on_toast: ToastCallback = std::sync::Arc::new(move |message, app| {
            toast_ui.update(app, |state, cx| state.push_toast(message, cx));
        });

        let bg_config = self.context.config.clone();
        let bg_ui = self.context.ui.clone();
        let on_pick_background: std::sync::Arc<dyn Fn(&mut App) + 'static> =
            std::sync::Arc::new(move |app: &mut App| {
                let paths = app.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("选择背景图片".into()),
                });
                let bg_config = bg_config.clone();
                let bg_ui = bg_ui.clone();
                app.spawn(async move |cx| {
                    let path = match paths.await {
                        Ok(Ok(Some(mut paths))) => paths.pop(),
                        _ => None,
                    };
                    let Some(path) = path else {
                        return;
                    };
                    let text = path.to_string_lossy().into_owned();
                    bg_config.update(cx, |config, cx| {
                        config.background_image = Some(text);
                        if let Err(error) = config.save() {
                            tracing::warn!(error = %error, "failed to save background image");
                        }
                        cx.notify();
                    });
                    bg_ui.update(cx, |state, cx| state.push_toast("已设置背景图片", cx));
                })
                .detach();
            });

        let dir_ui = self.context.ui.clone();
        let on_select_dir: DirCallback = std::sync::Arc::new(move |app| {
            prompt_for_library_path(config.clone(), dir_ui.clone(), app);
        });

        // 移除目录只改配置与 UiState 的主路径，不删除磁盘文件；缩略图与曲库记录保留到下一次扫描。
        let remove_config = self.context.config.clone();
        let remove_ui = self.context.ui.clone();
        let on_remove_dir: DirRemoveCallback = std::sync::Arc::new(move |index, app| {
            let remaining = remove_config.update(app, |config, cx| {
                if index < config.library_paths.len() {
                    config.library_paths.remove(index);
                    if let Err(error) = config.save() {
                        tracing::warn!(error = %error, "failed to save library directories");
                    }
                }
                cx.notify();
                config.library_paths.clone()
            });
            remove_ui.update(app, |state, cx| {
                state.set_library_path(remaining.first().cloned(), cx)
            });
        });

        let scan_ui = self.context.ui.clone();
        let scan_config = self.context.config.clone();
        let on_scan: DirCallback = std::sync::Arc::new(move |app| {
            let paths = scan_config.read(app).library_paths.clone();
            scan_ui.update(app, |state, cx| state.scan_directories(paths, cx));
        });

        let (auto_scan, launch_on_startup, minimize_to_tray) = (
            config_snapshot.auto_scan_on_startup,
            config_snapshot.launch_on_startup,
            config_snapshot.minimize_to_tray_on_close,
        );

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

        let theme_choice = ThemeChoice::parse(&config_snapshot.theme);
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

        settings_view(
            &tokens,
            &config_snapshot,
            library_path.as_deref(),
            is_scanning,
            settings_tab,
            theme_choice,
            hotkey_settings,
            edit_config,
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
            on_remove_dir,
            on_scan,
            on_toast,
            on_pick_background,
        )
        .into_any_element()
    }

    /// 曲目列表（虚拟列表 + 分页加载）。
    fn render_track_list(&self, tokens: ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let (
            tracks,
            current_track_id,
            total_tracks,
            is_loading,
            search_query,
            browse_focus,
            artists,
            albums,
            genres,
            folders,
            sidebar_selection,
        ) = {
            let ui = self.context.ui.read(cx);
            (
                ui.loaded_tracks.clone(),
                ui.current_track_id,
                ui.total_tracks,
                ui.is_loading_more,
                ui.current_search_query.clone(),
                ui.browse_focus.clone(),
                ui.artists.clone(),
                ui.albums.clone(),
                ui.genres.clone(),
                ui.folders.clone(),
                ui.sidebar_selection,
            )
        };
        // 首页 / 我的收藏：按筛选胶囊与排序键在已加载窗口上过滤、排序。
        let (home_filter, home_sort) = {
            let ui = self.context.ui.read(cx);
            (ui.home_filter, ui.home_sort)
        };
        let is_home_scope = search_query.trim().is_empty()
            && browse_focus.is_none()
            && matches!(
                sidebar_selection,
                SidebarItem::LocalMusic | SidebarItem::Favorites
            );
        let tracks: std::sync::Arc<Vec<crate::domain::track::TrackSummary>> = if is_home_scope
            && (home_filter != crate::ui::state::HomeFilter::All
                || home_sort != crate::ui::state::HomeSort::Title)
        {
            let mut filtered: Vec<_> = tracks
                .iter()
                .filter(|track| {
                    home_filter != crate::ui::state::HomeFilter::Liked || track.favorite
                })
                .cloned()
                .collect();
            filtered.sort_by(|a, b| match home_sort {
                crate::ui::state::HomeSort::Title => {
                    a.title.to_lowercase().cmp(&b.title.to_lowercase())
                }
                crate::ui::state::HomeSort::Artist => {
                    a.artist.to_lowercase().cmp(&b.artist.to_lowercase())
                }
                crate::ui::state::HomeSort::Album => {
                    a.album.to_lowercase().cmp(&b.album.to_lowercase())
                }
                crate::ui::state::HomeSort::Duration => a.duration.cmp(&b.duration),
                crate::ui::state::HomeSort::Recent => b.id.raw().cmp(&a.id.raw()),
            });
            std::sync::Arc::new(filtered)
        } else {
            tracks
        };
        // 定位按钮要知道当前曲目在窗口里的位置；不在窗口内就不显示。
        let current_index =
            current_track_id.and_then(|id| tracks.iter().position(|track| track.id == id));

        let wiring = self.wiring();
        let on_play_track = move |id: TrackId, app: &mut App| {
            request_track_play(&wiring, id, true, app);
        };

        // 下钻层（某个歌手 / 专辑）在列表顶部渲染详情 Hero，并加载真实封面。
        let crumb_store = self.thumbnail_store.clone();
        let crumb = browse_focus.as_ref().map(|focus| match focus {
            BrowseFocus::Artist(name) => {
                use crate::ui::components::detail_header::DetailKind;
                let entry = artists.iter().find(|entry| entry.name == *name);
                let track_count = entry.map_or(tracks.len() as u32, |entry| entry.track_count);
                let cover_id = entry.and_then(|entry| entry.cover_track_id);
                let cover = crumb_store.update(cx, |store, cx| store.cover_for(cover_id, cx));
                ListCrumb {
                    back_label: "← 全部歌手",
                    title: name.clone(),
                    count: tracks.len(),
                    detail: Some(DetailKind::Artist { track_count }),
                    cover,
                }
            }
            BrowseFocus::Album(name) => {
                use crate::ui::components::detail_header::DetailKind;
                let entry = albums.iter().find(|entry| entry.name == *name);
                let track_count = entry.map_or(tracks.len() as u32, |entry| entry.track_count);
                let cover_id = entry.and_then(|entry| entry.cover_track_id);
                let cover = crumb_store.update(cx, |store, cx| store.cover_for(cover_id, cx));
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
                    cover,
                }
            }
            BrowseFocus::Genre(name) => {
                use crate::ui::components::detail_header::DetailKind;
                let entry = genres.iter().find(|entry| entry.name == *name);
                ListCrumb {
                    back_label: "← 全部流派",
                    title: name.clone(),
                    count: tracks.len(),
                    detail: Some(DetailKind::Genre {
                        track_count: entry.map_or(tracks.len() as u32, |entry| entry.track_count),
                        artist_count: entry.map_or(0, |entry| entry.artist_count),
                    }),
                    cover: None,
                }
            }
            BrowseFocus::Folder(path) => {
                let name = path
                    .rsplit(['\\', '/'])
                    .find(|part| !part.is_empty())
                    .unwrap_or(path.as_str())
                    .to_owned();
                use crate::ui::components::detail_header::DetailKind;
                let entry = folders.iter().find(|entry| entry.path == *path);
                ListCrumb {
                    back_label: "← 全部文件夹",
                    title: name,
                    count: tracks.len(),
                    detail: Some(DetailKind::Folder {
                        path: path.clone(),
                        track_count: entry.map_or(tracks.len() as u32, |entry| entry.track_count),
                    }),
                    cover: None,
                }
            }
        });
        let crumb_ui = self.context.ui.clone();
        let on_crumb_back = move |app: &mut App| {
            crumb_ui.update(app, |state, cx| {
                state.go_back(cx);
            });
        };

        // 顶层层级页头：原型「中文主标题 + 英文衬线副标题」。
        // 只在下钻 / 搜索之外显示，避免搜索结果上方出现与内容不符的标题。
        let page_title = if search_query.trim().is_empty() && browse_focus.is_none() {
            match sidebar_selection {
                SidebarItem::LocalMusic => Some(("发现音乐", "discover")),
                SidebarItem::Favorites => Some(("我的收藏", "favorites")),
                _ => None,
            }
        } else {
            None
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

        let (show_hero, show_recent, recent_count) = {
            let config = self.context.config.read(cx);
            (
                config.home_hero_enabled,
                config.home_recent_enabled,
                usize::from(config.home_recent_count.clamp(4, 6)),
            )
        };
        let home_leading = if search_query.trim().is_empty()
            && browse_focus.is_none()
            && sidebar_selection == SidebarItem::LocalMusic
            && (show_hero || show_recent)
        {
            let mut recent: Vec<_> = albums.iter().cloned().collect();
            recent.sort_by_key(|album| std::cmp::Reverse(album.added_at_ms));
            recent.truncate(recent_count.max(3));
            let ids: Vec<_> = recent.iter().map(|album| album.cover_track_id).collect();
            let recent_covers = {
                let store = self.thumbnail_store.clone();
                store.update(cx, |store, cx| {
                    ids.into_iter()
                        .map(|id| store.cover_for(id, cx))
                        .collect::<Vec<_>>()
                })
            };
            let first_id = tracks.first().map(|track| track.id);
            let play_wiring = self.wiring();
            let on_play = move |app: &mut App| {
                if let Some(id) = first_id {
                    request_track_play(&play_wiring, id, true, app);
                }
            };
            let shuffle_wiring = self.wiring();
            let shuffle_ui = self.context.ui.clone();
            let on_shuffle = move |app: &mut App| {
                shuffle_ui.update(app, |state, cx| {
                    let mut guard = 0;
                    while state.play_mode() != crate::ui::state::PlayMode::Shuffle && guard < 3 {
                        state.cycle_play_mode(cx);
                        guard += 1;
                    }
                });
                if let Some(id) = first_id {
                    request_track_play(&shuffle_wiring, id, true, app);
                }
            };
            let album_ui = self.context.ui.clone();
            let view_all_ui = self.context.ui.clone();
            let on_view_all_albums = move |app: &mut App| {
                view_all_ui.update(app, |state, cx| {
                    state.select_sidebar(SidebarItem::Albums, cx)
                });
            };
            Some(crate::ui::components::home_view::home_leading(
                &tokens,
                total_tracks as u64,
                &recent,
                &recent_covers,
                show_hero,
                show_recent,
                on_play,
                on_shuffle,
                on_view_all_albums,
                move |name, app| {
                    album_ui.update(app, |state, cx| state.open_album(name, cx));
                },
            ))
        } else {
            None
        };

        // 首页整页滚动：预先构建前 60 首静态行，跟着 Hero / 最近添加一起滚动，
        // 避免「hero 占满高度把歌曲列表挤没」的问题。
        let home_scrolling = home_leading.is_some() && page_title.is_some();
        let detail_scrolling = crumb.as_ref().is_some_and(|c| c.detail.is_some());
        let page_scrolling = home_scrolling || detail_scrolling;
        let static_rows = if page_scrolling && !tracks.is_empty() {
            let row_wiring = self.wiring();
            let row_play: crate::ui::components::thumbnail::PlayCallback =
                std::sync::Arc::new(move |id: TrackId, app: &mut App| {
                    request_track_play(&row_wiring, id, true, app);
                });
            let row_favorite: crate::ui::components::thumbnail::FavoriteCallback =
                std::sync::Arc::new(self.favorite_callback());
            let row_ctx_ui = self.context.ui.clone();
            let row_context: ContextCallback = std::sync::Arc::new(
                move |id: TrackId,
                      position: gpui_kit::Point<gpui_kit::Pixels>,
                      viewport: gpui_kit::Size<gpui_kit::Pixels>,
                      app: &mut App| {
                    row_ctx_ui.update(app, |state, cx| {
                        state.open_track_menu(id, position, viewport, cx);
                    });
                },
            );
            let store = self.thumbnail_store.clone();
            let limit = tracks.len().min(60);
            Some(store.update(cx, |store, cx| {
                (0..limit)
                    .map(|index| {
                        let track = tracks[index].clone();
                        let is_current = current_track_id == Some(track.id);
                        store
                            .row_for(
                                track,
                                tokens,
                                index,
                                is_current,
                                crate::ui::components::thumbnail::RowCallbacks {
                                    on_play: std::sync::Arc::clone(&row_play),
                                    on_favorite: std::sync::Arc::clone(&row_favorite),
                                    on_context: Some(std::sync::Arc::clone(&row_context)),
                                },
                                cx,
                            )
                            .into_any_element()
                    })
                    .collect::<Vec<AnyElement>>()
            }))
        } else {
            None
        };
        // 详情页底部附加区块：专辑「更多来自该歌手」/ 歌手「专辑」卡片。
        let detail_footer = if detail_scrolling {
            crumb.as_ref().and_then(|c| {
                let detail = c.detail.clone()?;
                build_detail_footer(
                    tokens,
                    &detail,
                    &c.title,
                    &tracks,
                    &albums,
                    self.thumbnail_store.clone(),
                    cx,
                )
            })
        } else {
            None
        };
        // A-Z 索引条：设置里默认隐藏；仅普通列表页且开启时渲染。
        let az_index_enabled = self.context.config.read(cx).az_index_enabled;
        let rescan_ui = self.context.ui.clone();
        let rescan_paths = self.context.config.read(cx).library_paths.clone();
        let on_detail_rescan: Option<crate::ui::components::detail_header::RescanCallback> =
            Some(std::sync::Arc::new(move |app: &mut App| {
                let paths = rescan_paths.clone();
                rescan_ui.update(app, |state, cx| state.scan_directories(paths, cx));
            }));
        let home_chips = if is_home_scope {
            let filter_ui = self.context.ui.clone();
            let sort_ui = self.context.ui.clone();
            Some(track_list::HomeChips {
                filter: home_filter,
                on_filter: std::sync::Arc::new(move |filter, app| {
                    filter_ui.update(app, |state, cx| state.set_home_filter(filter, cx));
                }),
                on_sort: std::sync::Arc::new(move |app| {
                    sort_ui.update(app, |state, cx| state.cycle_home_sort(cx));
                }),
            })
        } else {
            None
        };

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
            self.favorite_callback(),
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
            page_title,
            home_leading,
            static_rows,
            detail_footer,
            home_chips,
            on_detail_rescan,
            track_list::ChromeWiring {
                index_bar: (az_index_enabled && !page_scrolling).then(|| self.index_bar.clone()),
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

    /// 歌单详情页：头部 + 信息行 + 曲目列表（复用 track_list）。
    fn render_playlist_page(
        &self,
        tokens: ThemeTokens,
        playlist_id: PlaylistId,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (playlist, all_tracks, filter, chip, batch, current_track_id) = {
            let ui = self.context.ui.read(cx);
            (
                ui.playlists
                    .iter()
                    .find(|playlist| playlist.id == playlist_id)
                    .cloned(),
                ui.playlist_tracks.clone(),
                ui.playlist_filter.clone(),
                ui.playlist_chip,
                ui.playlist_batch,
                ui.current_track_id,
            )
        };
        let Some(playlist) = playlist else {
            let back_ui = self.context.ui.clone();
            return div()
                .flex()
                .flex_1()
                .min_h(px(0.0))
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(12.0))
                .bg(tokens.palette.bg)
                .child(crate::ui::components::empty_state::empty_state(
                    &tokens,
                    Some(icons::MUSIC),
                    "这个歌单已经不在了",
                    "它可能刚刚被删除，回到音乐库继续浏览。",
                ))
                .child(
                    div()
                        .id("playlist-missing-back")
                        .h(px(32.0))
                        .px(px(14.0))
                        .flex()
                        .items_center()
                        .rounded(px(8.0))
                        .border(px(1.0))
                        .border_color(tokens.palette.border_strong)
                        .text_size(tokens.font_micro())
                        .text_color(tokens.palette.text)
                        .cursor_pointer()
                        .hover(move |style| style.bg(tokens.palette.surface_hover))
                        .on_click(move |_, _, app| {
                            back_ui.update(app, |state, cx| {
                                state.select_sidebar(SidebarItem::LocalMusic, cx);
                            });
                        })
                        .child("回到音乐库"),
                )
                .into_any_element();
        };

        let minutes = (all_tracks
            .iter()
            .map(|track| track.duration.as_secs())
            .sum::<u64>() as f64
            / 60.0)
            .round() as u64;
        let total_count = all_tracks.len();
        let needle = filter.trim().to_lowercase();
        let visible: std::sync::Arc<Vec<_>> = match chip {
            crate::ui::state::PlaylistChip::Unmatched => std::sync::Arc::new(Vec::new()),
            chip => {
                let mut list: Vec<_> = all_tracks
                    .iter()
                    .filter(|track| {
                        needle.is_empty()
                            || track.title.to_lowercase().contains(&needle)
                            || track.artist.to_lowercase().contains(&needle)
                            || track.album.to_lowercase().contains(&needle)
                    })
                    .cloned()
                    .collect();
                if chip == crate::ui::state::PlaylistChip::Recent {
                    list.sort_by_key(|track| std::cmp::Reverse(track.id.raw()));
                }
                std::sync::Arc::new(list)
            }
        };

        // 头部四个操作：播放 / 随机播放 / 重命名 / 删除。
        let play_wiring = self.wiring();
        let play_service = self.context.services.playlists.clone();
        let play_ui = self.context.ui.clone();
        let on_play = move |app: &mut App| {
            play_playlist(
                play_wiring.clone(),
                play_service.clone(),
                play_ui.clone(),
                playlist_id,
                false,
                app,
            );
        };
        let shuffle_wiring = self.wiring();
        let shuffle_service = self.context.services.playlists.clone();
        let shuffle_ui = self.context.ui.clone();
        let on_shuffle = move |app: &mut App| {
            play_playlist(
                shuffle_wiring.clone(),
                shuffle_service.clone(),
                shuffle_ui.clone(),
                playlist_id,
                true,
                app,
            );
        };
        let rename_ui = self.context.ui.clone();
        let on_rename = move |app: &mut App| {
            rename_ui.update(app, |state, cx| {
                state.open_playlist_dialog(PlaylistDialogKind::Rename(playlist_id), cx);
            });
        };
        let delete_ui = self.context.ui.clone();
        let on_delete = move |app: &mut App| {
            delete_ui.update(app, |state, cx| {
                state.open_playlist_dialog(PlaylistDialogKind::Delete(playlist_id), cx);
            });
        };

        let clear_filter_ui = self.context.ui.clone();
        let chip_ui = self.context.ui.clone();
        let batch_ui = self.context.ui.clone();
        let import_ui = self.context.ui.clone();
        let chip_bar = playlist_chip_bar(
            &tokens,
            visible.len(),
            minutes,
            chip,
            batch,
            std::sync::Arc::new(move |chip, app| {
                chip_ui.update(app, |state, cx| state.set_playlist_chip(chip, cx));
            }),
            std::sync::Arc::new(move |app| {
                batch_ui.update(app, |state, cx| state.toggle_playlist_batch(cx));
            }),
            std::sync::Arc::new(move |app| {
                import_ui.update(app, |state, cx| state.set_playlist_import_open(true, cx));
            }),
        );
        let meta_line = playlist_meta_line(
            &tokens,
            total_count,
            minutes,
            &filter,
            self.playlist_filter_input.clone(),
            move |_window, app| {
                clear_filter_ui.update(app, |state, cx| state.clear_playlist_filter(cx));
            },
        );

        let selected = self.context.ui.read(cx).playlist_selected.clone();
        let batch_panel: Option<AnyElement> = if batch {
            let toggle_ui = self.context.ui.clone();
            let select_ui = self.context.ui.clone();
            let remove_ui = self.context.ui.clone();
            let exit_ui = self.context.ui.clone();
            Some(playlist_batch_panel(
                &tokens,
                &visible,
                &selected,
                std::sync::Arc::new(move |id, app| {
                    toggle_ui.update(app, |state, cx| state.toggle_playlist_select(id, cx));
                }),
                std::sync::Arc::new(move |ids, on, app| {
                    select_ui.update(app, |state, cx| {
                        state.set_playlist_selection(ids, on);
                        cx.notify();
                    });
                }),
                std::sync::Arc::new(move |app| {
                    remove_ui.update(app, |state, cx| {
                        state.remove_selected_playlist_tracks(playlist_id, cx)
                    });
                }),
                std::sync::Arc::new(move |app| {
                    exit_ui.update(app, |state, cx| state.toggle_playlist_batch(cx));
                }),
            ))
        } else {
            None
        };
        let body: AnyElement = if visible.is_empty() {
            let empty_ui = self.context.ui.clone();
            let (title, description) = if total_count == 0 {
                (
                    "这个歌单里还没有歌曲",
                    "在音乐库里打开歌曲的「更多操作」，选择「添加到歌单…」加入这里。",
                )
            } else {
                ("没有符合条件的曲目", "换个关键词，或清除筛选查看全部曲目。")
            };
            let mut empty = div()
                .flex_1()
                .min_h(px(0.0))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .child(crate::ui::components::empty_state::empty_state(
                    &tokens,
                    Some(if total_count == 0 {
                        icons::MUSIC
                    } else {
                        icons::SEARCH
                    }),
                    title,
                    description,
                ));
            if total_count > 0 {
                empty = empty.child(
                    div()
                        .id("playlist-empty-clear")
                        .h(px(30.0))
                        .px(px(12.0))
                        .flex()
                        .items_center()
                        .rounded(px(8.0))
                        .border(px(1.0))
                        .border_color(tokens.palette.border_strong)
                        .text_size(tokens.font_micro())
                        .text_color(tokens.palette.text)
                        .cursor_pointer()
                        .hover(move |style| style.bg(tokens.palette.surface_hover))
                        .on_click(move |_, _, app| {
                            empty_ui.update(app, |state, cx| state.clear_playlist_filter(cx));
                        })
                        .child("清除筛选"),
                );
            }
            empty.into_any_element()
        } else {
            let current_index =
                current_track_id.and_then(|id| visible.iter().position(|track| track.id == id));
            let wiring = self.wiring();
            let on_play_track = move |id: TrackId, app: &mut App| {
                request_track_play(&wiring, id, true, app);
            };
            let menu_ui = self.context.ui.clone();
            let list = track_list(
                &tokens,
                visible,
                "",
                current_track_id,
                current_index,
                false,
                self.thumbnail_store.clone(),
                &self.playlist_scroll,
                on_play_track,
                self.favorite_callback(),
                {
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
                None,
                |_| {},
                None,
                None,
                None,
                None,
                None,
                None,
                track_list::ChromeWiring {
                    index_bar: None,
                    back_to_top: None,
                },
            );
            div()
                .flex_1()
                .min_h(px(0.0))
                .min_w(px(0.0))
                .flex()
                .child(list)
                .into_any_element()
        };

        div()
            .flex()
            .flex_1()
            .min_h(px(0.0))
            .min_w(px(0.0))
            .flex_col()
            .bg(tokens.palette.bg)
            .child(playlist_hero(
                &tokens,
                &playlist.name,
                &playlist.tone,
                on_play,
                on_shuffle,
                on_rename,
                on_delete,
            ))
            .child(chip_bar)
            .child(meta_line)
            .child(batch_panel.unwrap_or(body))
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
        let (tracks, current, is_immersive) = {
            let ui = self.context.ui.read(cx);
            (ui.play_queue.clone(), ui.current_track_id, ui.is_immersive)
        };
        let wiring = self.wiring();
        let close_ui = self.context.ui.clone();
        let clear_ui = self.context.ui.clone();
        let remove_ui = self.context.ui.clone();
        let save_ui = self.context.ui.clone();
        let data = QueueData {
            tracks,
            current,
            on_play: std::sync::Arc::new(move |id, app| {
                request_track_play(&wiring, id, true, app);
            }),
            on_close: std::sync::Arc::new(move |app| {
                close_ui.update(app, |state, cx| state.close_queue_drawer(cx));
            }),
            on_clear: std::sync::Arc::new(move |app| {
                clear_ui.update(app, |state, cx| state.clear_play_queue(cx));
            }),
            on_save: std::sync::Arc::new(move |app| {
                save_ui.update(app, |state, cx| state.save_queue_as_playlist(cx));
            }),
            on_remove: std::sync::Arc::new(move |id, app| {
                remove_ui.update(app, |state, cx| state.remove_queue_track(id, cx));
            }),
        };

        let mask_ui = self.context.ui.clone();
        // 原型：抽屉从标题栏下缘开始、止于播放底栏上缘；沉浸页改为铺到窗口底部。
        let drawer_top = if is_immersive { 62.0 } else { 52.0 };
        let drawer_bottom = if is_immersive { 0.0 } else { 88.0 };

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
                    .bg(gpui_kit::black().opacity(0.42))
                    .on_mouse_down(MouseButton::Left, move |_, _, app| {
                        mask_ui.update(app, |state, cx| state.close_queue_drawer(cx));
                    }),
            )
            .child(
                div()
                    .id("queue-drawer")
                    .absolute()
                    .top(px(drawer_top))
                    .right_0()
                    .bottom(px(drawer_bottom))
                    .w(px(348.0))
                    .flex()
                    .flex_col()
                    .bg(tokens.palette.surface)
                    .border_l(px(1.0))
                    .border_color(tokens.palette.border)
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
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

    /// 导入 / 同步外部歌单弹窗（M3U / M3U8 / TXT / CSV / JSON）。
    fn render_playlist_import_dialog(
        &self,
        tokens: &ThemeTokens,
        _cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tokens = *tokens;
        let mask_ui = self.context.ui.clone();
        let cancel_ui = self.context.ui.clone();
        let confirm_ui = self.context.ui.clone();
        let formats = ["M3U", "M3U8", "TXT", "CSV", "JSON"]
            .into_iter()
            .map(|label| {
                div()
                    .h(px(28.0))
                    .px(px(11.0))
                    .flex()
                    .items_center()
                    .rounded_full()
                    .border(px(1.0))
                    .border_color(tokens.palette.border)
                    .bg(tokens.palette.surface_2)
                    .text_size(tokens.font_caption())
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(tokens.palette.text)
                    .child(label)
            });
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui_kit::black().opacity(0.46))
            .on_mouse_down(MouseButton::Left, move |_, _, app| {
                mask_ui.update(app, |state, cx| state.set_playlist_import_open(false, cx));
            })
            .child(
                div()
                    .w(px(520.0))
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .p(px(22.0))
                    .rounded(px(18.0))
                    .border(px(1.0))
                    .border_color(tokens.palette.border)
                    .bg(tokens.palette.surface)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .text_size(tokens.font_h2())
                            .font_weight(gpui_kit::FontWeight::BOLD)
                            .text_color(tokens.palette.text)
                            .child("导入 / 同步外部歌单"),
                    )
                    .child(
                        div()
                            .text_size(tokens.font_caption())
                            .text_color(tokens.palette.text_2)
                            .child("支持从 M3U / M3U8 / TXT / CSV / JSON 歌单文件导入曲目并按路径、标签匹配本地曲库；外部歌单解析与源文件同步将在阶段 D 接入。"),
                    )
                    .child(div().flex().items_center().gap(px(6.0)).children(formats))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(8.0))
                            .pt(px(4.0))
                            .child(
                                div()
                                    .id("playlist-import-cancel")
                                    .h(px(34.0))
                                    .px(px(14.0))
                                    .flex()
                                    .items_center()
                                    .rounded(px(10.0))
                                    .text_size(tokens.font_small())
                                    .text_color(tokens.palette.text_2)
                                    .cursor_pointer()
                                    .hover(move |style| style.bg(tokens.palette.surface_hover))
                                    .on_click(move |_, _, app| {
                                        cancel_ui.update(app, |state, cx| {
                                            state.set_playlist_import_open(false, cx)
                                        });
                                    })
                                    .child("取消"),
                            )
                            .child(
                                div()
                                    .id("playlist-import-confirm")
                                    .h(px(34.0))
                                    .px(px(16.0))
                                    .flex()
                                    .items_center()
                                    .rounded(px(10.0))
                                    .bg(tokens.palette.accent)
                                    .text_color(tokens.palette.accent_fg)
                                    .text_size(tokens.font_small())
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .cursor_pointer()
                                    .on_click(move |_, _, app| {
                                        confirm_ui.update(app, |state, cx| {
                                            state.set_playlist_import_open(false, cx);
                                            state.push_toast(
                                                "外部歌单导入将在阶段 D 接入，已关闭弹窗",
                                                cx,
                                            );
                                        });
                                    })
                                    .child("开始导入"),
                            ),
                    ),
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

    /// 曲目「更多操作」菜单（行尾更多按钮与右键共用）。
    ///
    /// 对齐原型 `.ctx-menu`：分组标题「播放」→ 立即播放 / 下一首播放 /
    /// 添加到歌单… → 分隔线 → 查看歌手 / 查看专辑；从歌单页打开时追加
    /// 「从此歌单移除」。点击「添加到歌单…」展开右侧子菜单（原型 `.ctx-submenu`）。
    fn render_track_menu(
        &self,
        tokens: &ThemeTokens,
        menu: crate::ui::state::TrackContextMenu,
        cx: &App,
    ) -> impl IntoElement {
        let tokens = *tokens;
        let close_ui = self.context.ui.clone();
        let (track, playlists) = {
            let ui = self.context.ui.read(cx);
            let playlists = if menu.submenu_open {
                ui.playlists.clone()
            } else {
                std::sync::Arc::new(Vec::new())
            };
            (ui.track_summary(menu.track_id), playlists)
        };

        let mut panel = div()
            .absolute()
            .left(px(menu.x))
            .top(px(menu.y))
            .w(px(crate::ui::state::MENU_WIDTH))
            .p(px(5.0))
            .rounded(px(11.0))
            .bg(tokens.surface)
            .border(px(1.0))
            .border_color(tokens.border)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            // 分组标题（原型 `.ctx-heading`）：等宽小字、弱提示色。
            .child(
                div()
                    .w_full()
                    .px(px(9.0))
                    .pt(px(3.0))
                    .pb(px(5.0))
                    .text_size(tokens.font_badge())
                    .when_some(tokens.font_mono, |this, mono| this.font_family(mono))
                    .text_color(tokens.palette.text_3)
                    .child("播放"),
            );

        // 立即播放：与点行一致（记录播放历史）。
        {
            let play_ui = self.context.ui.clone();
            let play_wiring = self.wiring();
            let track_id = menu.track_id;
            panel = panel.child(context_menu_item(
                tokens,
                "track-menu-play",
                icons::PLAY,
                "立即播放",
                false,
                move |app| {
                    play_ui.update(app, |state, cx| state.close_track_menu(cx));
                    request_track_play(&play_wiring, track_id, true, app);
                },
            ));
        }

        // 下一首播放：沿用现有临时队列语义。
        {
            let next_ui = self.context.ui.clone();
            let track_id = menu.track_id;
            panel = panel.child(context_menu_item(
                tokens,
                "track-menu-play-next",
                icons::SKIP_FORWARD,
                "下一首播放",
                false,
                move |app| {
                    next_ui.update(app, |state, cx| {
                        let ok = state.enqueue_next(track_id, cx);
                        state.close_track_menu(cx);
                        if ok {
                            state.push_toast("已加入下一首播放", cx);
                        } else {
                            state.push_toast("这首歌不在当前列表里", cx);
                        }
                    });
                },
            ));
        }

        // 添加到歌单…：点击展开歌单子菜单。
        {
            let submenu_ui = self.context.ui.clone();
            panel = panel.child(context_menu_item(
                tokens,
                "track-menu-add-to-playlist",
                icons::PLUS,
                "添加到歌单…",
                false,
                move |app| {
                    submenu_ui.update(app, |state, cx| state.toggle_track_submenu(cx));
                },
            ));
        }

        panel = panel.child(menu_separator(tokens));

        if let Some(track) = track {
            if !track.artist.trim().is_empty() {
                let artist_ui = self.context.ui.clone();
                let artist = track.artist.clone();
                panel = panel.child(context_menu_item(
                    tokens,
                    "track-menu-artist",
                    icons::USER,
                    "查看歌手",
                    false,
                    move |app| {
                        artist_ui.update(app, |state, cx| {
                            state.close_track_menu(cx);
                            state.open_artist(artist.clone(), cx);
                        });
                    },
                ));
            }
            if !track.album.trim().is_empty() {
                let album_ui = self.context.ui.clone();
                let album = track.album.clone();
                panel = panel.child(context_menu_item(
                    tokens,
                    "track-menu-album",
                    icons::DISC,
                    "查看专辑",
                    false,
                    move |app| {
                        album_ui.update(app, |state, cx| {
                            state.close_track_menu(cx);
                            state.open_album(album.clone(), cx);
                        });
                    },
                ));
            }
        }

        // 歌单页来源：追加「从此歌单移除」。
        if let Some(origin) = menu.playlist_origin {
            let remove_ui = self.context.ui.clone();
            let track_id = menu.track_id;
            panel = panel.child(menu_separator(tokens)).child(context_menu_item(
                tokens,
                "track-menu-remove-from-playlist",
                icons::X,
                "从此歌单移除",
                true,
                move |app| {
                    remove_ui.update(app, |state, cx| {
                        state.remove_track_from_playlist(origin, track_id, cx);
                    });
                },
            ));
        }

        let mut overlay = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .on_mouse_down(MouseButton::Left, move |_, _, app| {
                close_ui.update(app, |state, cx| state.close_track_menu(cx));
            })
            .child(panel);

        // 「添加到歌单」子菜单（原型 `.ctx-submenu`）：贴在菜单右侧，放不下翻到左侧。
        if menu.submenu_open {
            let submenu_height = 10.0 + 20.0 + playlists.len().max(1) as f32 * 30.0;
            let sub_x =
                if menu.x + crate::ui::state::MENU_WIDTH + crate::ui::state::PLAYLIST_SUBMENU_WIDTH
                    > menu.viewport_width - 4.0
                {
                    menu.x - crate::ui::state::PLAYLIST_SUBMENU_WIDTH
                } else {
                    menu.x + crate::ui::state::MENU_WIDTH
                };
            let anchor_y = menu.y + 5.0 + 20.0 + 64.0 - 4.0;
            let sub_y = anchor_y
                .min(menu.viewport_height - 8.0 - submenu_height)
                .max(4.0);
            let mut submenu = div()
                .absolute()
                .left(px(sub_x))
                .top(px(sub_y))
                .w(px(crate::ui::state::PLAYLIST_SUBMENU_WIDTH))
                .p(px(5.0))
                .rounded(px(10.0))
                .bg(tokens.surface)
                .border(px(1.0))
                .border_color(tokens.palette.border)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .w_full()
                        .px(px(9.0))
                        .pt(px(3.0))
                        .pb(px(5.0))
                        .text_size(tokens.font_badge())
                        .when_some(tokens.font_mono, |this, mono| this.font_family(mono))
                        .text_color(tokens.palette.text_3)
                        .child("添加到歌单"),
                );
            if playlists.is_empty() {
                submenu = submenu.child(
                    div()
                        .px(px(8.0))
                        .py(px(7.0))
                        .text_size(tokens.font_badge())
                        .text_color(tokens.palette.text_3)
                        .child("还没有歌单"),
                );
            } else {
                for playlist in playlists.iter() {
                    let item_ui = self.context.ui.clone();
                    let playlist_id = playlist.id;
                    let track_id = menu.track_id;
                    submenu = submenu.child(
                        div()
                            .id(gpui_kit::SharedString::from(format!(
                                "track-submenu-playlist-{}",
                                playlist_id.raw()
                            )))
                            .w_full()
                            .h(px(30.0))
                            .px(px(8.0))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .rounded(px(6.0))
                            .text_size(tokens.font_micro())
                            .text_color(tokens.palette.text)
                            .cursor_pointer()
                            .hover(move |style| style.bg(tokens.palette.surface_hover))
                            .on_click(move |_, _, app| {
                                item_ui.update(app, |state, cx| {
                                    state.add_track_to_playlist(playlist_id, track_id, cx);
                                });
                            })
                            .child(
                                gpui_kit::component::Icon::default()
                                    .data(icons::MUSIC)
                                    .with_size(px(13.0))
                                    .text_color(tokens.palette.text_3),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .truncate()
                                    .child(playlist.name.clone()),
                            ),
                    );
                }
            }
            overlay = overlay.child(submenu);
        }

        overlay
    }

    /// 歌单条目的「更多操作」菜单（侧栏更多按钮）。
    ///
    /// 对齐原型歌单上下文：播放歌单 / 随机播放 / 分隔线 / 重命名… /
    /// 添加到播放队列 / 分隔线 / 删除歌单…（危险色）。
    fn render_playlist_menu(
        &self,
        tokens: &ThemeTokens,
        menu: crate::ui::state::PlaylistContextMenu,
        cx: &App,
    ) -> impl IntoElement {
        let _ = cx;
        let tokens = *tokens;
        let close_ui = self.context.ui.clone();
        let playlist_id = menu.playlist_id;

        let mut panel = div()
            .absolute()
            .left(px(menu.x))
            .top(px(menu.y))
            .w(px(crate::ui::state::PLAYLIST_MENU_WIDTH))
            .p(px(5.0))
            .rounded(px(11.0))
            .bg(tokens.surface)
            .border(px(1.0))
            .border_color(tokens.palette.border)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

        {
            let play_ui = self.context.ui.clone();
            let wiring = self.wiring();
            let service = self.context.services.playlists.clone();
            panel = panel.child(context_menu_item(
                tokens,
                "playlist-menu-play",
                icons::PLAY,
                "播放歌单",
                false,
                move |app| {
                    play_ui.update(app, |state, cx| state.close_playlist_menu(cx));
                    play_playlist(
                        wiring.clone(),
                        service.clone(),
                        play_ui.clone(),
                        playlist_id,
                        false,
                        app,
                    );
                },
            ));
        }
        {
            let shuffle_ui = self.context.ui.clone();
            let wiring = self.wiring();
            let service = self.context.services.playlists.clone();
            panel = panel.child(context_menu_item(
                tokens,
                "playlist-menu-shuffle",
                icons::SHUFFLE,
                "随机播放",
                false,
                move |app| {
                    shuffle_ui.update(app, |state, cx| state.close_playlist_menu(cx));
                    play_playlist(
                        wiring.clone(),
                        service.clone(),
                        shuffle_ui.clone(),
                        playlist_id,
                        true,
                        app,
                    );
                },
            ));
        }
        panel = panel.child(menu_separator(tokens));
        {
            let rename_ui = self.context.ui.clone();
            panel = panel.child(context_menu_item(
                tokens,
                "playlist-menu-rename",
                icons::EDIT,
                "重命名…",
                false,
                move |app| {
                    rename_ui.update(app, |state, cx| {
                        state.open_playlist_dialog(PlaylistDialogKind::Rename(playlist_id), cx);
                    });
                },
            ));
        }
        {
            let append_ui = self.context.ui.clone();
            let service = self.context.services.playlists.clone();
            panel = panel.child(context_menu_item(
                tokens,
                "playlist-menu-append",
                icons::PLUS,
                "添加到播放队列",
                false,
                move |app| {
                    append_ui.update(app, |state, cx| state.close_playlist_menu(cx));
                    append_playlist_to_queue(service.clone(), append_ui.clone(), playlist_id, app);
                },
            ));
        }
        panel = panel.child(menu_separator(tokens));
        {
            let delete_ui = self.context.ui.clone();
            panel = panel.child(context_menu_item(
                tokens,
                "playlist-menu-delete",
                icons::TRASH,
                "删除歌单…",
                true,
                move |app| {
                    delete_ui.update(app, |state, cx| {
                        state.open_playlist_dialog(PlaylistDialogKind::Delete(playlist_id), cx);
                    });
                },
            ));
        }

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .on_mouse_down(MouseButton::Left, move |_, _, app| {
                close_ui.update(app, |state, cx| state.close_playlist_menu(cx));
            })
            .child(panel)
    }

    /// 歌单新建 / 重命名 / 删除对话框（原型 `.dialog`）。
    fn render_playlist_dialog(
        &self,
        tokens: &ThemeTokens,
        dialog: &PlaylistDialogState,
        cx: &App,
    ) -> AnyElement {
        let tokens = *tokens;
        let close_ui = self.context.ui.clone();
        let is_delete = matches!(dialog.kind, PlaylistDialogKind::Delete(_));
        let (title, description) = match dialog.kind {
            PlaylistDialogKind::Create => ("新建歌单", "给接下来想反复听的那一组声音取个名字。"),
            PlaylistDialogKind::Rename(_) => ("重命名歌单", "输入一个更容易记住的名字。"),
            PlaylistDialogKind::Delete(_) => (
                "删除这个歌单？",
                "歌单会从左侧列表中移除，里面的歌曲不会从音乐库删除。",
            ),
        };
        let icon = match dialog.kind {
            PlaylistDialogKind::Create => icons::PLUS,
            PlaylistDialogKind::Rename(_) => icons::EDIT,
            PlaylistDialogKind::Delete(_) => icons::TRASH,
        };
        let confirm_label = match dialog.kind {
            PlaylistDialogKind::Create => "创建歌单",
            PlaylistDialogKind::Rename(_) => "保存名称",
            PlaylistDialogKind::Delete(_) => "确认删除歌单",
        };

        let overlay_ui = self.context.ui.clone();
        let overlay = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p(px(26.0))
            .bg(gpui_kit::black().opacity(if tokens.is_dark { 0.58 } else { 0.34 }))
            .on_mouse_down(MouseButton::Left, move |_, _, app| {
                overlay_ui.update(app, |state, cx| state.close_playlist_dialog(cx));
            });

        let mut panel = div()
            .relative()
            .w(px(436.0))
            .p(px(25.0))
            .flex()
            .flex_col()
            .items_start()
            .rounded(px(17.0))
            .bg(tokens.surface)
            .border(px(1.0))
            .border_color(tokens.palette.border)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                // 顶部图标块：普通对话框 accent 系，删除用危险色系。
                div()
                    .w(px(35.0))
                    .h(px(35.0))
                    .mb(px(13.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(10.0))
                    .border(px(1.0))
                    .border_color(if is_delete {
                        tokens.palette.danger.opacity(0.3)
                    } else {
                        tokens.palette.accent_line
                    })
                    .bg(if is_delete {
                        tokens.palette.danger.opacity(0.13)
                    } else {
                        tokens.palette.accent_soft
                    })
                    .text_color(if is_delete {
                        tokens.palette.danger
                    } else {
                        tokens.palette.accent
                    })
                    .child(
                        gpui_kit::component::Icon::default()
                            .data(icon)
                            .with_size(px(18.0)),
                    ),
            )
            .child(
                // 右上角关闭按钮。
                div()
                    .id("playlist-dialog-close")
                    .absolute()
                    .top(px(15.0))
                    .right(px(15.0))
                    .w(px(27.0))
                    .h(px(27.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.0))
                    .text_color(tokens.palette.text_3)
                    .cursor_pointer()
                    .hover(move |style| {
                        style
                            .bg(tokens.palette.surface_hover)
                            .text_color(tokens.palette.text)
                    })
                    .on_click(move |_, _, app| {
                        close_ui.update(app, |state, cx| state.close_playlist_dialog(cx));
                    })
                    .child(
                        gpui_kit::component::Icon::default()
                            .data(icons::X)
                            .with_size(px(15.0)),
                    ),
            )
            .child(
                div()
                    .text_size(tokens.font_h1())
                    .font_weight(gpui_kit::FontWeight::BOLD)
                    .text_color(tokens.palette.text)
                    .child(title),
            )
            .child(
                div()
                    .mt(px(7.0))
                    .max_w(px(345.0))
                    .text_size(tokens.font_micro())
                    .text_color(tokens.palette.text_2)
                    .child(description),
            );

        if is_delete {
            let playlist = match dialog.kind {
                PlaylistDialogKind::Delete(id) => self
                    .context
                    .ui
                    .read(cx)
                    .playlists
                    .iter()
                    .find(|playlist| playlist.id == id)
                    .cloned(),
                _ => None,
            };
            if let Some(playlist) = playlist {
                let tone = resolve_playlist_tone(&tokens, &playlist.tone);
                panel = panel.child(
                    div()
                        .w_full()
                        .mt(px(17.0))
                        .p(px(11.0))
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .rounded(px(10.0))
                        .border(px(1.0))
                        .border_color(tokens.palette.border)
                        .bg(tokens.palette.field)
                        .child(
                            div()
                                .w(px(42.0))
                                .h(px(42.0))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(8.0))
                                .bg(tone.opacity(0.88))
                                .text_color(tokens.palette.tone_ink)
                                .child(
                                    gpui_kit::component::Icon::default()
                                        .data(icons::MUSIC)
                                        .with_size(px(20.0)),
                                ),
                        )
                        .child(
                            div()
                                .min_w(px(0.0))
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(tokens.font_caption())
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(tokens.palette.text)
                                        .child(playlist.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(tokens.font_badge())
                                        .text_color(tokens.palette.text_2)
                                        .child(format!(
                                            "{} 首曲目 · 此操作无法撤销",
                                            playlist.track_count()
                                        )),
                                ),
                        ),
                );
                panel = panel.child(
                    div()
                        .w_full()
                        .mt(px(12.0))
                        .flex()
                        .items_start()
                        .gap(px(6.0))
                        .text_color(tokens.palette.text_2)
                        .child(
                            gpui_kit::component::Icon::default()
                                .data(icons::INFO)
                                .with_size(px(12.0))
                                .text_color(tokens.palette.text_3),
                        )
                        .child(
                            div()
                                .text_size(tokens.font_micro())
                                .child("删除后不会恢复，歌单里的歌曲不会从音乐库移除。"),
                        ),
                );
                let confirm_ui = self.context.ui.clone();
                let confirmed = dialog.confirmed;
                panel = panel.child(
                    div()
                        .id("playlist-delete-confirm")
                        .w_full()
                        .mt(px(15.0))
                        .pt(px(13.0))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .border_t(px(1.0))
                        .border_color(tokens.palette.line_soft)
                        .cursor_pointer()
                        .on_click(move |_, _, app| {
                            confirm_ui.update(app, |state, cx| {
                                state.toggle_playlist_dialog_confirm(cx);
                            });
                        })
                        .child(
                            div()
                                .w(px(15.0))
                                .h(px(15.0))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(3.0))
                                .border(px(1.0))
                                .border_color(if confirmed {
                                    tokens.palette.accent
                                } else {
                                    tokens.palette.border_strong
                                })
                                .when(confirmed, |this| this.bg(tokens.palette.accent))
                                .when(confirmed, |this| {
                                    this.child(
                                        gpui_kit::component::Icon::default()
                                            .data(icons::CHECK)
                                            .with_size(px(10.0))
                                            .text_color(tokens.palette.accent_fg),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .text_size(tokens.font_micro())
                                .text_color(tokens.palette.text)
                                .child(format!("我确认删除「{}」", playlist.name)),
                        ),
                );
            } else {
                panel = panel.child(
                    div()
                        .mt(px(14.0))
                        .text_size(tokens.font_micro())
                        .text_color(tokens.palette.danger)
                        .child("这个歌单已经不在了"),
                );
            }
            if let Some(error) = dialog.error.as_ref() {
                panel = panel.child(
                    div()
                        .mt(px(8.0))
                        .text_size(tokens.font_badge())
                        .text_color(tokens.palette.danger)
                        .child(error.clone()),
                );
            }
        } else {
            panel = panel
                .child(
                    div()
                        .mt(px(14.0))
                        .text_size(tokens.font_micro())
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .text_color(tokens.palette.text_2)
                        .child("歌单名称"),
                )
                .child(
                    div()
                        .mt(px(6.0))
                        .w_full()
                        .h(px(39.0))
                        .px(px(11.0))
                        .flex()
                        .items_center()
                        .rounded(px(9.0))
                        .border(px(1.0))
                        .border_color(tokens.palette.border)
                        .bg(tokens.palette.field)
                        .child(
                            Input::new(&self.playlist_name_input)
                                .id("playlist-name-input")
                                .aria_label("歌单名称")
                                .appearance(false)
                                .bordered(false)
                                .focus_bordered(false)
                                .w_full()
                                .text_size(tokens.font_caption())
                                .text_color(tokens.palette.text),
                        ),
                )
                .child({
                    let mut meta = div()
                        .w_full()
                        .mt(px(6.0))
                        .min_h(px(22.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(9.0))
                        .child(
                            div()
                                .flex_none()
                                .text_size(tokens.font_badge())
                                .when_some(tokens.font_mono, |this, mono| this.font_family(mono))
                                .text_color(tokens.palette.text_3)
                                .child(format!("{} / 32", dialog.value.chars().count())),
                        );
                    if let Some(error) = dialog.error.as_ref() {
                        meta = meta.child(
                            div()
                                .text_size(tokens.font_badge())
                                .text_color(tokens.palette.danger)
                                .child(error.clone()),
                        );
                    }
                    meta
                });
        }

        let cancel_ui = self.context.ui.clone();
        let submit_ui = self.context.ui.clone();
        let submit_danger = is_delete;
        let submit_dimmed = is_delete && !dialog.confirmed;
        panel = panel.child(
            div()
                .w_full()
                .mt(px(17.0))
                .flex()
                .items_center()
                .justify_end()
                .gap(px(8.0))
                .child(dialog_button(
                    tokens,
                    "playlist-dialog-cancel",
                    "取消",
                    DialogButtonStyle::Ghost,
                    false,
                    move |app| {
                        cancel_ui.update(app, |state, cx| state.close_playlist_dialog(cx));
                    },
                ))
                .child(dialog_button(
                    tokens,
                    "playlist-dialog-primary",
                    confirm_label,
                    if submit_danger {
                        DialogButtonStyle::Danger
                    } else {
                        DialogButtonStyle::Primary
                    },
                    submit_dimmed,
                    move |app| {
                        submit_ui.update(app, |state, cx| state.submit_playlist_dialog(cx));
                    },
                )),
        );

        overlay.child(panel).into_any_element()
    }
}

/// 曲目 / 歌单菜单里的分隔线（原型 `.ctx-sep`）。
fn menu_separator(tokens: ThemeTokens) -> impl IntoElement {
    div()
        .w_full()
        .px(px(5.0))
        .my(px(4.0))
        .child(div().w_full().h(px(1.0)).bg(tokens.palette.line_soft))
}

/// 解析歌单主题色（用户数据 `#RRGGBB`），失败时回退到强调色。
fn resolve_playlist_tone(tokens: &ThemeTokens, tone: &str) -> gpui_kit::Hsla {
    crate::ui::context::resolve_lyric_color(Some(tone), tokens.palette.accent)
}

/// 从歌单安装播放队列并开始播放；当前不在该歌单页时后台取回曲目并切过去。
fn play_playlist(
    wiring: PlaybackWiring,
    playlists: std::sync::Arc<PlaylistService>,
    ui: Entity<UiState>,
    playlist_id: PlaylistId,
    shuffle: bool,
    app: &mut App,
) {
    let (is_active, loaded_tracks, playlist_name, playlist_track_count) = {
        let state = ui.read(app);
        (
            state.active_playlist == Some(playlist_id),
            state.playlist_tracks.clone(),
            state
                .playlists
                .iter()
                .find(|playlist| playlist.id == playlist_id)
                .map(|playlist| playlist.name.clone())
                .unwrap_or_default(),
            state
                .playlists
                .iter()
                .find(|playlist| playlist.id == playlist_id)
                .map(|playlist| playlist.track_count())
                .unwrap_or(0),
        )
    };
    let action_label = if shuffle {
        "随机播放"
    } else {
        "播放歌单"
    };

    if is_active && !loaded_tracks.is_empty() {
        let first = ui.update(app, |state, cx| {
            state.install_playlist_queue(&loaded_tracks, shuffle, cx)
        });
        if let Some(first_id) = first {
            request_track_play(&wiring, first_id, true, app);
            ui.update(app, |state, cx| {
                state.push_toast(format!("{action_label}《{playlist_name}》"), cx);
            });
        }
        return;
    }
    if is_active && loaded_tracks.is_empty() && playlist_track_count == 0 {
        ui.update(app, |state, cx| {
            state.push_toast("这个歌单里还没有歌曲", cx);
        });
        return;
    }

    let executor = app.background_executor().clone();
    app.spawn(async move |cx| {
        let result = executor
            .spawn(async move { playlists.tracks(playlist_id) })
            .await;
        cx.update(|app| match result {
            Ok(tracks) => {
                let first = ui.update(app, |state, cx| {
                    state.enter_playlist(playlist_id, tracks, shuffle, cx)
                });
                if let Some(first_id) = first {
                    request_track_play(&wiring, first_id, true, app);
                    ui.update(app, |state, cx| {
                        state.push_toast(format!("{action_label}《{playlist_name}》"), cx);
                    });
                } else {
                    ui.update(app, |state, cx| {
                        state.push_toast("这个歌单里还没有歌曲", cx);
                    });
                }
            }
            Err(error) => {
                ui.update(app, |state, cx| {
                    state.push_toast(error.user_message(), cx);
                });
            }
        });
    })
    .detach();
}

/// 把歌单全部曲目追加到播放队列末尾。
fn append_playlist_to_queue(
    playlists: std::sync::Arc<PlaylistService>,
    ui: Entity<UiState>,
    playlist_id: PlaylistId,
    app: &mut App,
) {
    let executor = app.background_executor().clone();
    app.spawn(async move |cx| {
        let result = executor
            .spawn(async move { playlists.tracks(playlist_id) })
            .await;
        cx.update(|app| match result {
            Ok(tracks) => {
                let added = ui.update(app, |state, cx| state.append_tracks_to_queue(tracks, cx));
                ui.update(app, |state, cx| {
                    if added > 0 {
                        state.push_toast(format!("已添加 {added} 首到播放队列"), cx);
                    } else {
                        state.push_toast("这些歌曲已经在播放队列里", cx);
                    }
                });
            }
            Err(error) => {
                ui.update(app, |state, cx| state.push_toast(error.user_message(), cx));
            }
        });
    })
    .detach();
}

/// 对话框按钮样式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DialogButtonStyle {
    Ghost,
    Primary,
    Danger,
}

fn dialog_button(
    tokens: ThemeTokens,
    id: &'static str,
    label: &'static str,
    style: DialogButtonStyle,
    dimmed: bool,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let button = div()
        .id(id)
        .h(px(34.0))
        .px(px(15.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.0))
        .text_size(tokens.font_micro())
        .cursor_pointer()
        .when(dimmed, |this| this.opacity(0.55))
        .on_click(move |_, _, app| on_click(app))
        .child(label);
    match style {
        DialogButtonStyle::Ghost => button
            .border(px(1.0))
            .border_color(tokens.palette.border_strong)
            .text_color(tokens.palette.text)
            .hover(move |style| style.bg(tokens.palette.surface_hover)),
        DialogButtonStyle::Primary => button
            .bg(tokens.palette.accent)
            .text_color(tokens.palette.accent_fg)
            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
            .hover(move |style| style.bg(tokens.palette.accent.opacity(0.9))),
        DialogButtonStyle::Danger => button
            .bg(tokens.palette.danger)
            .text_color(tokens.palette.danger_fg)
            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
            .hover(move |style| style.bg(tokens.palette.danger.opacity(0.9))),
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

/// 曲目 / 歌单菜单项（原型 `.ctx-item`）：图标 14 + 文案 11px + 右侧 chevron。
///
/// `danger` 为真时用危险色并省略 chevron（原型 `.ctx-danger`）。
fn context_menu_item(
    tokens: ThemeTokens,
    id: &'static str,
    icon: &'static [u8],
    label: &'static str,
    danger: bool,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let text_color = if danger {
        tokens.palette.danger
    } else {
        tokens.palette.text
    };
    let icon_color = if danger {
        tokens.palette.danger
    } else {
        tokens.palette.text_2
    };
    let hover_bg = if danger {
        tokens.palette.danger.opacity(0.1)
    } else {
        tokens.palette.surface_hover
    };
    div()
        .id(id)
        .w_full()
        .h(px(32.0))
        .px(px(8.0))
        .flex()
        .items_center()
        .gap(px(9.0))
        .rounded(px(6.0))
        .cursor_pointer()
        .text_size(tokens.font_micro())
        .text_color(text_color)
        .hover(move |style| style.bg(hover_bg))
        .on_click(move |_, _, app| on_click(app))
        .child(
            gpui_kit::component::Icon::default()
                .data(icon)
                .with_size(px(14.0))
                .text_color(icon_color),
        )
        .child(div().flex_1().min_w(px(0.0)).truncate().child(label))
        .when(!danger, |this| {
            this.child(
                div()
                    .flex_none()
                    .text_size(tokens.font_micro())
                    .text_color(tokens.palette.text_3)
                    .child("›"),
            )
        })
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
        let playlist_menu = self.context.ui.read(cx).playlist_menu;
        let playlist_dialog = self.context.ui.read(cx).playlist_dialog.clone();
        let playlist_import_open = self.context.ui.read(cx).playlist_import_open;
        let sort_menu_open = self.context.ui.read(cx).album_sort_menu.is_some();
        let queue_open = self.context.ui.read(cx).show_right_panel;
        self.sync_playlist_inputs(window, cx);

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
                // 歌单对话框打开时接管键盘：Esc 关闭，其余键交给输入框本身，
                // 避免空格等应用快捷键误触发。
                if root.context.ui.read(cx).playlist_dialog.is_some() {
                    if event.keystroke.key.eq_ignore_ascii_case("escape") {
                        root.context
                            .ui
                            .update(cx, |state, cx| state.close_playlist_dialog(cx));
                        cx.stop_propagation();
                    }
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
            root = root.child(self.render_track_menu(&tokens, menu, cx));
        }
        if let Some(menu) = playlist_menu {
            root = root.child(self.render_playlist_menu(&tokens, menu, cx));
        }
        // 专辑排序下拉：与右键菜单同一层，点遮罩关闭。
        if sort_menu_open {
            root = root.child(self.render_sort_menu(&tokens, cx));
        }
        // 歌单对话框盖在菜单之上。
        if let Some(dialog) = playlist_dialog.as_ref() {
            root = root.child(self.render_playlist_dialog(&tokens, dialog, cx));
        }
        if playlist_import_open {
            root = root.child(self.render_playlist_import_dialog(&tokens, cx));
        }
        // 命令面板放在最后：它要盖住所有其他浮层。
        if let Some(palette) = self.command_palette.clone() {
            palette.update(cx, |state, cx| state.update_tokens(tokens, cx));
            root = root.child(palette);
        }
        root
    }
}

impl Root {
    /// 在渲染前同步两个歌单输入框的值：
    /// - 对话框打开时把初始名称写进输入框并聚焦（重命名全选）；
    /// - 歌单筛选词被外部清空时同步清空输入框。
    fn sync_playlist_inputs(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (dialog_need_focus, dialog_kind, dialog_value) = {
            let ui = self.context.ui.read(cx);
            match ui.playlist_dialog.as_ref() {
                Some(dialog) => (dialog.needs_focus, Some(dialog.kind), dialog.value.clone()),
                None => (false, None, String::new()),
            }
        };
        if dialog_need_focus && let Some(kind) = dialog_kind {
            self.playlist_name_input.update(cx, |input, cx| {
                input.set_value(dialog_value, window, cx);
                input.focus(window, cx);
                if matches!(kind, PlaylistDialogKind::Rename(_)) {
                    input.select_all(window, cx);
                }
            });
            self.context
                .ui
                .update(cx, |state, cx| state.mark_playlist_dialog_synced(cx));
        }

        let filter_value = self.context.ui.read(cx).playlist_filter.clone();
        let input_value = self.playlist_filter_input.read(cx).value().to_string();
        if input_value != filter_value {
            self.playlist_filter_input.update(cx, |input, cx| {
                input.set_value(filter_value, window, cx);
            });
        }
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
        multiple: true,
        prompt: Some("选择音乐目录（可多选）".into()),
    });
    cx.spawn(async move |cx| {
        let selected = match paths.await {
            Ok(Ok(Some(paths))) => paths,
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
        if selected.is_empty() {
            tracing::warn!("folder picker returned no selected path");
            return;
        }

        // 多目录：保留已有目录，只追加尚未收录的新目录（不重复入库）。
        let (config_snapshot, primary) = config.update(cx, |config, cx| {
            for path in &selected {
                if !config.library_paths.iter().any(|existing| existing == path) {
                    config.library_paths.push(path.clone());
                }
            }
            let primary = config.library_paths.first().cloned();
            cx.notify();
            (config.clone(), primary)
        });
        ui_state.update(cx, |state, cx| state.set_library_path(primary, cx));

        let background_executor = cx.background_executor().clone();
        background_executor
            .spawn(async move {
                if let Err(error) = config_snapshot.save() {
                    tracing::error!(error = %error, "failed to save selected music directories");
                }
            })
            .detach();
    })
    .detach();
}

/// 流派详情底部：代表艺人 6 卡 + 热门专辑 5 卡（按当前已加载曲目聚合，真实数据）。
fn build_genre_footer(
    tokens: ThemeTokens,
    tracks: &[crate::domain::track::TrackSummary],
    thumbnail_store: Entity<ThumbnailStore>,
    cx: &mut Context<Root>,
) -> Option<AnyElement> {
    let mut artist_map: std::collections::HashMap<String, (usize, TrackId)> =
        std::collections::HashMap::new();
    let mut album_map: std::collections::HashMap<String, (usize, TrackId, String)> =
        std::collections::HashMap::new();
    for track in tracks {
        let entry = artist_map
            .entry(track.artist.clone())
            .or_insert((0, track.id));
        entry.0 += 1;
        let album =
            album_map
                .entry(track.album.clone())
                .or_insert((0, track.id, track.artist.clone()));
        album.0 += 1;
    }
    let mut artists: Vec<(String, usize, TrackId)> = artist_map
        .into_iter()
        .map(|(name, (count, id))| (name, count, id))
        .collect();
    artists.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    artists.truncate(6);
    let mut albums: Vec<(String, usize, TrackId, String)> = album_map
        .into_iter()
        .map(|(name, (count, id, artist))| (name, count, id, artist))
        .collect();
    albums.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    albums.truncate(5);
    if artists.is_empty() && albums.is_empty() {
        return None;
    }

    let artist_ids: Vec<_> = artists.iter().map(|(_, _, id)| Some(*id)).collect();
    let album_ids: Vec<_> = albums.iter().map(|(_, _, id, _)| Some(*id)).collect();
    let (artist_covers, album_covers) = thumbnail_store.update(cx, |store, cx| {
        (
            artist_ids
                .into_iter()
                .map(|id| store.cover_for(id, cx))
                .collect::<Vec<_>>(),
            album_ids
                .into_iter()
                .map(|id| store.cover_for(id, cx))
                .collect::<Vec<_>>(),
        )
    });
    let root = cx.entity().downgrade();

    let artist_cards = artists.iter().enumerate().map(|(index, (name, count, _))| {
        let cover = artist_covers.get(index).cloned().flatten();
        let root = root.clone();
        let target = name.clone();
        let glyph = name.chars().next().unwrap_or('歌').to_string();
        div()
            .id(gpui_kit::SharedString::from(format!("genre-artist-{name}")))
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.0))
            .p(px(8.0))
            .rounded(px(14.0))
            .cursor_pointer()
            .hover(move |style| style.bg(tokens.palette.surface_hover))
            .on_click(move |_, _, app| {
                let target = target.clone();
                if let Some(root) = root.upgrade() {
                    root.update(app, |root, cx| {
                        root.context
                            .ui
                            .update(cx, |state, cx| state.open_artist(target, cx));
                    });
                }
            })
            .child(
                div()
                    .size(px(96.0))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(tokens.palette.surface_2)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(match cover {
                        Some(entity) => entity.into_any_element(),
                        None => div()
                            .text_size(px(30.0))
                            .font_weight(gpui_kit::FontWeight::BOLD)
                            .text_color(tokens.palette.accent)
                            .child(glyph)
                            .into_any_element(),
                    }),
            )
            .child(
                div()
                    .truncate()
                    .w_full()
                    .text_align(gpui_kit::TextAlign::Center)
                    .text_size(tokens.font_small())
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(tokens.palette.text)
                    .child(name.clone()),
            )
            .child(
                div()
                    .text_size(tokens.font_micro())
                    .text_color(tokens.palette.text_3)
                    .child(format!("{count} 首")),
            )
    });

    let album_cards = albums
        .iter()
        .enumerate()
        .map(|(index, (name, count, _, artist))| {
            let cover = album_covers.get(index).cloned().flatten();
            let root = root.clone();
            let target = name.clone();
            let glyph = name.chars().next().unwrap_or('歌').to_string();
            div()
                .id(gpui_kit::SharedString::from(format!("genre-album-{name}")))
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .p(px(8.0))
                .rounded(px(16.0))
                .cursor_pointer()
                .hover(move |style| style.bg(tokens.palette.surface_hover))
                .on_click(move |_, _, app| {
                    let target = target.clone();
                    if let Some(root) = root.upgrade() {
                        root.update(app, |root, cx| {
                            root.context
                                .ui
                                .update(cx, |state, cx| state.open_album(target, cx));
                        });
                    }
                })
                .child(
                    div()
                        .w_full()
                        .h(px(168.0))
                        .rounded(px(14.0))
                        .overflow_hidden()
                        .bg(tokens.palette.surface_2)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(match cover {
                            Some(entity) => entity.into_any_element(),
                            None => div()
                                .text_size(px(60.0))
                                .font_weight(gpui_kit::FontWeight::BOLD)
                                .text_color(tokens.palette.accent)
                                .child(glyph)
                                .into_any_element(),
                        }),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(tokens.font_small())
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(tokens.palette.text)
                        .child(name.clone()),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(tokens.font_caption())
                        .text_color(tokens.palette.text_3)
                        .child(format!("{artist} · {count} 首")),
                )
        });

    let section_head = |title: &'static str, sub: String| {
        div()
            .px(px(32.0))
            .flex()
            .items_baseline()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(tokens.font_h2())
                    .font_weight(gpui_kit::FontWeight::BOLD)
                    .text_color(tokens.palette.text)
                    .child(title),
            )
            .child(
                div()
                    .text_size(tokens.font_caption())
                    .text_color(tokens.palette.text_3)
                    .child(sub),
            )
    };

    let mut column = div()
        .w_full()
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .pt(px(8.0))
        .pb(px(28.0));
    if !artists.is_empty() {
        column = column
            .child(section_head(
                "代表艺人",
                format!("流派内聚合 · 展示前 {} 位", artists.len()),
            ))
            .child(
                div()
                    .px(px(32.0))
                    .flex()
                    .gap(px(10.0))
                    .children(artist_cards),
            );
    }
    if !albums.is_empty() {
        column = column
            .child(section_head(
                "热门专辑",
                format!("流派内聚合 · 展示前 {} 张", albums.len()),
            ))
            .child(
                div()
                    .px(px(32.0))
                    .flex()
                    .gap(px(14.0))
                    .children(album_cards),
            );
    }
    Some(column.into_any_element())
}

/// 详情页底部附加区块：专辑「更多来自该歌手」/ 歌手「专辑」卡片（原型 1:1 结构）。
///
/// 复用了 `ThumbnailStore::cover_for` 的真实封面与 `UiState::open_album` 的既有跳转；
/// 流派暂无「代表艺人 / 热门专辑」的关联聚合，先不渲染该区块。
fn build_detail_footer(
    tokens: ThemeTokens,
    detail: &crate::ui::components::detail_header::DetailKind,
    title: &str,
    tracks: &[crate::domain::track::TrackSummary],
    albums: &[crate::domain::track::AlbumEntry],
    thumbnail_store: Entity<ThumbnailStore>,
    cx: &mut Context<Root>,
) -> Option<AnyElement> {
    use crate::ui::components::detail_header::DetailKind;
    let (heading, sub, related): (String, String, Vec<crate::domain::track::AlbumEntry>) =
        match detail {
            DetailKind::Album { artist, .. } => {
                let list: Vec<_> = albums
                    .iter()
                    .filter(|album| album.artist == *artist && album.name != title)
                    .take(5)
                    .cloned()
                    .collect();
                if list.is_empty() {
                    return None;
                }
                let count = list.len();
                (format!("更多来自 {artist}"), format!("{count} 张"), list)
            }
            DetailKind::Artist { .. } => {
                let list: Vec<_> = albums
                    .iter()
                    .filter(|album| album.artist == title)
                    .take(5)
                    .cloned()
                    .collect();
                if list.is_empty() {
                    return None;
                }
                let count = list.len();
                ("专辑".to_owned(), format!("{count} 张"), list)
            }
            DetailKind::Folder { .. } => {
                return Some(
                    div()
                        .w_full()
                        .px(px(32.0))
                        .pt(px(10.0))
                        .pb(px(28.0))
                        .child(
                            div()
                                .w_full()
                                .p(px(12.0))
                                .rounded(px(12.0))
                                .border(px(1.0))
                                .border_color(tokens.palette.border)
                                .bg(tokens.palette.surface_2)
                                .text_size(tokens.font_caption())
                                .text_color(tokens.palette.text_2)
                                .child("文件夹内容来自本地磁盘：添加、重命名或移动文件后，请回到设置页重新扫描以更新曲库。"),
                        )
                        .into_any_element(),
                );
            }
            DetailKind::Genre { .. } => {
                return build_genre_footer(tokens, tracks, thumbnail_store, cx);
            }
        };

    let ids: Vec<_> = related.iter().map(|album| album.cover_track_id).collect();
    let covers = thumbnail_store.update(cx, |store, cx| {
        ids.into_iter()
            .map(|id| store.cover_for(id, cx))
            .collect::<Vec<_>>()
    });
    let root = cx.entity().downgrade();
    let cards = related.iter().enumerate().map(|(index, album)| {
        let cover = covers.get(index).cloned().flatten();
        let name = album.name.clone();
        let meta = album.artist.clone();
        let glyph = album.name.chars().next().unwrap_or('歌').to_string();
        let root = root.clone();
        div()
            .id(gpui_kit::SharedString::from(format!(
                "detail-more-album-{}",
                album.name
            )))
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(8.0))
            .rounded(px(16.0))
            .cursor_pointer()
            .hover(move |style| style.bg(tokens.palette.surface_hover))
            .on_click(move |_, _, app| {
                let name = name.clone();
                if let Some(root) = root.upgrade() {
                    root.update(app, |root, cx| {
                        root.context
                            .ui
                            .update(cx, |state, cx| state.open_album(name, cx));
                    });
                }
            })
            .child(
                div()
                    .w_full()
                    .h(px(176.0))
                    .rounded(px(14.0))
                    .overflow_hidden()
                    .bg(tokens.palette.surface_2)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(match cover {
                        Some(entity) => entity.into_any_element(),
                        None => div()
                            .text_size(px(64.0))
                            .font_weight(gpui_kit::FontWeight::BOLD)
                            .text_color(tokens.palette.accent)
                            .child(glyph)
                            .into_any_element(),
                    }),
            )
            .child(
                div()
                    .truncate()
                    .text_size(tokens.font_small())
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(tokens.palette.text)
                    .child(album.name.clone()),
            )
            .child(
                div()
                    .truncate()
                    .text_size(tokens.font_caption())
                    .text_color(tokens.palette.text_3)
                    .child(meta),
            )
    });

    Some(
        div()
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .pt(px(8.0))
            .pb(px(28.0))
            .child(
                div()
                    .px(px(32.0))
                    .flex()
                    .items_baseline()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(tokens.font_h2())
                            .font_weight(gpui_kit::FontWeight::BOLD)
                            .text_color(tokens.palette.text)
                            .child(heading),
                    )
                    .child(
                        div()
                            .text_size(tokens.font_caption())
                            .text_color(tokens.palette.text_3)
                            .child(sub),
                    ),
            )
            .child(
                div()
                    .px(px(32.0))
                    .w_full()
                    .flex()
                    .gap(px(14.0))
                    .children(cards),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::base::bus::{self, PlaybackSessionId, PlaybackSnapshot};
    use crate::base::time::Timestamp;
    use crate::ui::state::UiState;
    use std::path::PathBuf;
    use std::sync::Arc;

    type TestApp = gpui_kit::TestAppContext;

    /// Real Root + real PlayerBarState/ProgressBarState + real (empty, in-memory)
    /// library. `Root::new` also proves the entire composition root can be built
    /// off a physical display and takes part in routing the actor events.
    struct Fixture {
        app: TestApp,
        root: Entity<Root>,
    }

    thread_local! {
        static TEST_REPOSITORY: std::cell::RefCell<Option<Arc<dyn crate::domain::ports::TrackRepository>>> =
            const { std::cell::RefCell::new(None) };
    }

    fn root_window(app: &mut TestApp, context: UiContext) -> Entity<Root> {
        let context = std::cell::RefCell::new(Some(context));
        let window = app.add_window(move |window, cx| {
            let context = context.borrow_mut().take().expect("context built once");
            Root::new(context, window, cx)
        });
        let root = std::cell::RefCell::new(None);
        // TestAppWindow::read gives both the root value and its context; the
        // entity handle is what real async callers and our event pump use.
        app.update(|app| {
            let handle: gpui_kit::AnyWindowHandle = window.into();
            app.update_window(handle, |root_view, _, _| {
                *root.borrow_mut() = Some(root_view.downcast::<Root>().unwrap());
            })
            .unwrap();
        });
        root.into_inner().unwrap()
    }

    fn fixture_metadata(id: i64, path: &str) -> crate::domain::track::TrackMetadata {
        crate::domain::track::TrackMetadata {
            path: PathBuf::from(path),
            title: format!("Track {id}"),
            artist: Some("Artist".to_owned()),
            album: Some("Album".to_owned()),
            title_pinyin: String::new(),
            artist_pinyin: String::new(),
            album_pinyin: String::new(),
            album_artist: None,
            genre: Some("Pop".to_owned()),
            year: None,
            track_no: None,
            disc_no: None,
            duration_ms: 60_000,
            bitrate_kbps: None,
            sample_rate_hz: None,
            bit_depth: None,
            channels: None,
            file_size: 0,
            modified_at: Timestamp::EPOCH,
            format: crate::domain::audio_format::AudioFormat::Mp3,
        }
    }

    fn fixture() -> Fixture {
        let mut app = TestApp::single();
        app.update(|cx| {
            // Root uses gpui-component widgets. The kit initializer registers
            // the theme globals; it does not open a native window.
            gpui_kit::init(cx);
        });
        let (events_tx, events_rx) = bus::channel();
        let (commands_tx, _commands_rx) = crossbeam_channel::bounded(16);
        let inner = Arc::new(
            crate::infrastructure::db::track_repo::SqliteTrackRepository::new({
                let mut conn = crate::infrastructure::db::connection::open_memory().unwrap();
                crate::infrastructure::db::migrations::apply(&mut conn).unwrap();
                conn
            }),
        );
        use crate::domain::ports::TrackRepository as _;
        inner
            .upsert_batch(&[
                fixture_metadata(1, "old.mp3"),
                fixture_metadata(2, "new.mp3"),
                fixture_metadata(3, "third.mp3"),
            ])
            .unwrap();
        let repository: Arc<dyn crate::domain::ports::TrackRepository> = inner.clone();
        let playlist_repository: Arc<dyn crate::domain::ports::PlaylistRepository> = inner;
        TEST_REPOSITORY.with(|slot| *slot.borrow_mut() = Some(repository.clone()));
        let library = Arc::new(
            crate::application::LibraryService::new_for_deterministic_counts(
                repository,
                Arc::new(crate::infrastructure::scanner::FsTrackScanner),
                events_tx,
            ),
        );
        let playlists = Arc::new(crate::application::PlaylistService::new(
            playlist_repository,
        ));
        let services = Arc::new(crate::application::Services::new(
            library.clone(),
            playlists.clone(),
            events_rx,
            commands_tx,
            crate::application::PlaybackAvailability::Ready,
            None,
        ));
        let config = app.update(|cx| cx.new(|_| Config::default()));
        let theme = app.update(|cx| cx.new(|_| crate::ui::theme::AppTheme::default()));
        let ui = app.update(|cx| {
            let state = cx.new(|_| UiState::default());
            state.update(cx, |state, _| {
                state.seed_playback_session_for_test(1, 1);
                state.set_library_service(library.clone());
                state.set_playlist_service(playlists.clone());
            });
            state
        });
        let context = UiContext::new(services, config, theme, ui.clone());
        let root = root_window(&mut app, context);
        let old = crate::domain::track::TrackSummary {
            id: crate::base::id::TrackId::from_raw(1),
            title: "Old".to_owned(),
            artist: "Artist".to_owned(),
            album: "Album".to_owned(),
            duration: Duration::from_secs(60),
            favorite: false,
            quality: crate::domain::audio_format::QualityTier::Standard,
        };
        let new = crate::domain::track::TrackSummary {
            id: crate::base::id::TrackId::from_raw(2),
            title: "New".to_owned(),
            ..old.clone()
        };
        let third = crate::domain::track::TrackSummary {
            id: crate::base::id::TrackId::from_raw(3),
            title: "Third".to_owned(),
            ..old.clone()
        };
        app.update(|cx| {
            ui.update(cx, |state, _| {
                state.loaded_tracks = Arc::new(vec![old.clone(), new.clone(), third.clone()]);
                state.play_queue = (*state.loaded_tracks).clone();
                state.queue_index = Some(0);
            });
            root.update(cx, |root, cx| {
                root.player_bar_state.update(cx, |bar, cx| {
                    bar.set_current_track(old, PlaybackSessionId::from_raw(1), cx);
                });
            });
        });
        Fixture { app, root }
    }

    fn playing(session: u64, revision: u64, position: u64) -> AppEvent {
        AppEvent::PlaybackProgress(PlaybackSnapshot {
            status: PlaybackStatus::Playing,
            position: Duration::from_secs(position),
            volume: 1.0,
            session: PlaybackSessionId::from_raw(session),
            revision,
        })
    }

    fn deliver(fixture: &mut Fixture, event: AppEvent) {
        fixture.app.update(|cx| {
            fixture.root.update(cx, |root, cx| {
                root.apply_event(event, cx);
            });
        });
    }

    fn count_for(fixture: &Fixture, track_id: i64) -> u32 {
        let library = fixture
            .app
            .read(|cx| fixture.root.read(cx).context.services.library.clone());
        library.flush_plays().unwrap();
        let repository =
            TEST_REPOSITORY.with(|slot| slot.borrow().clone().expect("fixture repository"));
        let track = repository.find(TrackId::from_raw(track_id)).unwrap();
        track.map_or(0, |track| track.play_count)
    }

    fn play_status(session: u64, revision: u64, status: PlaybackStatus) -> AppEvent {
        AppEvent::PlaybackStatusChanged {
            session: PlaybackSessionId::from_raw(session),
            revision,
            status,
        }
    }

    fn progress(session: u64, revision: u64, position: u64, status: PlaybackStatus) -> AppEvent {
        AppEvent::PlaybackProgress(PlaybackSnapshot {
            status,
            position: Duration::from_secs(position),
            volume: 1.0,
            session: PlaybackSessionId::from_raw(session),
            revision,
        })
    }

    fn new_selection(fixture: &mut Fixture, track_id: i64, session: u64) {
        fixture.app.update(|cx| {
            fixture.root.update(cx, |root, cx| {
                root.context.ui.update(cx, |state, cx| {
                    state.on_track_changed(TrackId::from_raw(track_id), false, cx);
                    state.seed_playback_session_for_test(track_id, session);
                });
                root.player_bar_state.update(cx, |bar, cx| {
                    let track = crate::domain::track::TrackSummary {
                        id: TrackId::from_raw(track_id),
                        title: format!("Track {track_id}"),
                        artist: "Artist".to_owned(),
                        album: "Album".to_owned(),
                        duration: Duration::from_secs(60),
                        favorite: false,
                        quality: crate::domain::audio_format::QualityTier::Standard,
                    };
                    bar.set_current_track(track, PlaybackSessionId::from_raw(session), cx);
                });
            });
        });
    }

    #[test]
    fn root_routes_progress_only_for_the_active_session() {
        let mut fixture = fixture();
        deliver(&mut fixture, playing(1, 4, 20));
        // Resume persistence uses a shared 5s recorder; this routing test checks
        // the accepted UI frame and widgets synchronously, without racing it.
        let accepted = fixture
            .app
            .read(|cx| fixture.root.read(cx).player_bar_state.read(cx).snapshot());
        assert_eq!(accepted.position, Duration::from_secs(20));
        assert_eq!(accepted.status, PlaybackStatus::Playing);
        // Advancing to a new selection gives the old session's late frames no
        // path into the bar, lyrics, or state.
        fixture.app.update(|cx| {
            fixture.root.update(cx, |root, cx| {
                root.context.ui.update(cx, |state, cx| {
                    state.on_track_changed(TrackId::from_raw(2), false, cx);
                });
                root.player_bar_state.update(cx, |bar, cx| {
                    bar.set_current_track(
                        crate::domain::track::TrackSummary {
                            id: TrackId::from_raw(2),
                            title: "New".to_owned(),
                            artist: "Artist".to_owned(),
                            album: "Album".to_owned(),
                            duration: Duration::from_secs(60),
                            favorite: false,
                            quality: crate::domain::audio_format::QualityTier::Standard,
                        },
                        root.context.ui.read(cx).playback_session(),
                        cx,
                    );
                });
            });
        });
        deliver(&mut fixture, playing(1, 9, 59));
        let stale = fixture
            .app
            .read(|cx| fixture.root.read(cx).player_bar_state.read(cx).snapshot());
        assert_eq!(stale.status, PlaybackStatus::Loading);
        assert_eq!(stale.position, Duration::ZERO);
        assert_eq!(stale.revision, 0);
        assert!(fixture.app.read(|cx| {
            fixture.root.read(cx).context.ui.read(cx).current_track_id == Some(TrackId::from_raw(2))
        }));
        let new_session = fixture
            .app
            .read(|cx| fixture.root.read(cx).context.ui.read(cx).playback_session());
        // A real actor announces Playing before its first progress. On track
        // selection active is not set by UI anymore, so seed that accepted event.
        deliver(
            &mut fixture,
            AppEvent::PlaybackStatusChanged {
                session: new_session,
                revision: 1,
                status: PlaybackStatus::Playing,
            },
        );
        deliver(&mut fixture, playing(new_session.raw(), 2, 7));
        let fresh = fixture
            .app
            .read(|cx| fixture.root.read(cx).player_bar_state.read(cx).snapshot());
        assert_eq!(fresh.status, PlaybackStatus::Playing);
        assert_eq!(fresh.position, Duration::from_secs(7));
    }

    #[test]
    fn root_routes_end_only_when_the_matching_session_is_active() {
        let mut fixture = fixture();
        // Make the active UI generation match the bar and old track; then deliver
        // the old session's Ended after a new selection has been made.
        let next_session = fixture.app.update(|cx| {
            fixture.root.update(cx, |root, cx| {
                root.context.ui.update(cx, |state, _| {
                    state.seed_playback_session_for_test(1, 2);
                    state.play_queue = Arc::new(vec![]).as_ref().clone();
                });
                root.context.ui.read(cx).playback_session()
            })
        });
        assert_eq!(next_session.raw(), 2);
        let events_before = fixture
            .app
            .read(|cx| fixture.root.read(cx).context.ui.read(cx).current_track_id);
        deliver(
            &mut fixture,
            AppEvent::PlaybackEnded {
                session: PlaybackSessionId::from_raw(1),
            },
        );
        let events_after = fixture
            .app
            .read(|cx| fixture.root.read(cx).context.ui.read(cx).current_track_id);
        assert_eq!(
            events_before, events_after,
            "old Ended must not change the selected track"
        );
        deliver(
            &mut fixture,
            AppEvent::PlaybackEnded {
                session: next_session,
            },
        );
        let after_current_end = fixture
            .app
            .read(|cx| fixture.root.read(cx).context.ui.read(cx).current_track_id);
        assert_ne!(
            after_current_end, events_before,
            "the matching Ended must still take the existing automatic next-track path"
        );
    }

    #[test]
    fn selecting_and_failing_playback_add_no_play_count() {
        let mut fixture = fixture();
        new_selection(&mut fixture, 3, 3);
        assert_eq!(count_for(&fixture, 1), 0);
        assert_eq!(count_for(&fixture, 2), 0);
        assert_eq!(count_for(&fixture, 3), 0, "selection alone must not count");
        deliver(&mut fixture, progress(3, 1, 0, PlaybackStatus::Loading));
        deliver(&mut fixture, play_status(3, 2, PlaybackStatus::Loading));
        assert_eq!(count_for(&fixture, 3), 0, "Loading must not count");
        // A real failure path emits Playing-status? No: real actor emits Loading,
        // Error, Failed only. Also verify all non-Playing progress frames are inert.
        assert_eq!(
            {
                deliver(&mut fixture, progress(3, 3, 0, PlaybackStatus::Paused));
                deliver(&mut fixture, progress(3, 4, 0, PlaybackStatus::Stopped));
                deliver(&mut fixture, progress(3, 5, 0, PlaybackStatus::Error));
                count_for(&fixture, 3)
            },
            0,
            "Paused/Stopped/Error progress must not count"
        );
        deliver(&mut fixture, play_status(3, 6, PlaybackStatus::Error));
        deliver(
            &mut fixture,
            AppEvent::PlaybackFailed {
                session: PlaybackSessionId::from_raw(3),
                path: PathBuf::from("third.mp3"),
                reason: "decode failed".to_owned(),
            },
        );
        assert_eq!(count_for(&fixture, 3), 0, "Error/failure must not count");
    }

    #[test]
    fn first_playing_progress_counts_once_and_duplicates_pause_resume_seek_do_not() {
        let mut fixture = fixture();
        new_selection(&mut fixture, 2, 2);
        deliver(&mut fixture, play_status(2, 1, PlaybackStatus::Playing));
        deliver(&mut fixture, playing(2, 2, 3));
        assert_eq!(count_for(&fixture, 2), 1);
        deliver(&mut fixture, playing(2, 3, 4));
        deliver(&mut fixture, playing(2, 4, 5));
        assert_eq!(
            count_for(&fixture, 2),
            1,
            "multiple Playing Progress frames only count once"
        );
        deliver(&mut fixture, play_status(2, 5, PlaybackStatus::Paused));
        deliver(&mut fixture, progress(2, 6, 5, PlaybackStatus::Paused));
        deliver(&mut fixture, play_status(2, 7, PlaybackStatus::Playing));
        deliver(&mut fixture, playing(2, 8, 6));
        assert_eq!(
            count_for(&fixture, 2),
            1,
            "Pause + Resume must not count again"
        );
        deliver(
            &mut fixture,
            AppEvent::PlaybackSeekCompleted {
                session: PlaybackSessionId::from_raw(2),
                revision: 9,
                request_id: 1,
                position: Duration::from_secs(30),
                succeeded: true,
            },
        );
        deliver(&mut fixture, playing(2, 10, 30));
        assert_eq!(
            count_for(&fixture, 2),
            1,
            "Seek before/after must not count again"
        );
        deliver(&mut fixture, play_status(2, 11, PlaybackStatus::Stopped));
        deliver(
            &mut fixture,
            AppEvent::PlaybackEnded {
                session: PlaybackSessionId::from_raw(2),
            },
        );
        assert_eq!(count_for(&fixture, 2), 1, "Ended must not count again");
    }

    #[test]
    fn old_session_playing_progress_cannot_count_and_new_session_can_count_again() {
        let mut fixture = fixture();
        new_selection(&mut fixture, 1, 1);
        deliver(&mut fixture, play_status(1, 1, PlaybackStatus::Playing));
        deliver(&mut fixture, playing(1, 2, 3));
        assert_eq!(count_for(&fixture, 1), 1);
        new_selection(&mut fixture, 2, 2);
        deliver(&mut fixture, playing(1, 10, 9));
        assert_eq!(
            count_for(&fixture, 2),
            0,
            "old Session progress must not count new track"
        );
        assert_eq!(count_for(&fixture, 1), 1);
        deliver(&mut fixture, play_status(2, 1, PlaybackStatus::Playing));
        deliver(&mut fixture, playing(2, 2, 3));
        assert_eq!(
            count_for(&fixture, 2),
            1,
            "new Session first Playing counts once"
        );
    }

    #[test]
    fn consecutive_normal_sessions_count_all_tracks_without_loss_or_duplication() {
        let mut fixture = fixture();
        for (track_id, session) in [(1, 1), (2, 2), (3, 3), (1, 4)] {
            new_selection(&mut fixture, track_id, session);
            deliver(
                &mut fixture,
                play_status(session, 1, PlaybackStatus::Playing),
            );
            deliver(&mut fixture, playing(session, 2, 1));
            deliver(&mut fixture, playing(session, 3, 2));
            deliver(
                &mut fixture,
                AppEvent::PlaybackEnded {
                    session: PlaybackSessionId::from_raw(session),
                },
            );
        }
        assert_eq!(count_for(&fixture, 1), 2);
        assert_eq!(count_for(&fixture, 2), 1);
        assert_eq!(count_for(&fixture, 3), 1);
        let total = fixture.app.read(|cx| {
            let library = fixture.root.read(cx).context.services.library.clone();
            library.flush_plays().unwrap();
            library.stats().unwrap().total_plays
        });
        assert_eq!(total, 4, "two tracks once each plus one track twice = four");
    }
}
