//! sonvel 可执行入口。
//!
//! 只做三件事：读配置、装配服务、开窗。任何业务逻辑都不允许写在这里。

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

use gpui_kit::*;
use sonvel::application::{LibraryService, PlaybackAvailability, PlaylistService, Services};
use sonvel::base::bus::{self, EventSender};
use sonvel::base::config::{Config, HotkeyAction};
use sonvel::domain::error::RepositoryError;
use sonvel::domain::ports::{PlaylistRepository, ScanControl, TrackRepository, TrackScanner};
use sonvel::infrastructure::db;
use sonvel::infrastructure::player::{PlayerActor, PlayerHandle};
use sonvel::infrastructure::scanner::FsTrackScanner;
use sonvel::infrastructure::system::hotkey::HotkeyRuntime;
use sonvel::infrastructure::system::tray::SystemTray;
use sonvel::ui::app::Root;
use sonvel::ui::context::UiContext;
use sonvel::ui::state::UiState;
use sonvel::ui::theme::{self, SkinPreset, ThemeChoice};

fn main() {
    // 先解析数据目录：它会做真实写探测并降级到可写位置。日志和数据库必须
    // 落在同一个已验证可写的目录，否则会出现「日志创建失败、数据库只读」
    // 这种同源故障（LOCALAPPDATA 目录存在但无写权限时曾实际发生）。
    if let Err(error) = Config::resolve_app_dir() {
        eprintln!("cannot resolve a writable data directory: {error}");
    }
    let _log_guard = init_tracing();

    let mut config = Config::load();
    if config.ensure_default_library_path() {
        tracing::info!(
            paths = ?config.library_paths,
            "no library configured, defaulting to system music folder"
        );
    }
    // `load()` 可能执行了配置迁移（版本升级、全局快捷键去重）。
    // `save()` 在内容未变化时不写盘，因此这里可以无条件调用，让迁移结果落盘。
    if let Err(error) = config.save() {
        tracing::warn!("failed to persist config: {}", error);
    }

    let mut theme_overlay = theme::load_overlay();
    SkinPreset::parse(&config.skin_preset).apply(&mut theme_overlay);

    // 快捷键开关在启动时读取：关闭后不注册对应轨道，配置仍保留。
    let app_hotkeys = if config.app_hotkeys_enabled {
        config.app_hotkeys.clone()
    } else {
        std::collections::HashMap::new()
    };
    let global_hotkeys = if config.global_hotkeys_enabled {
        config.global_hotkeys.clone()
    } else {
        std::collections::HashMap::new()
    };
    let (services, player_actor, event_sender, hotkey_runtime) =
        match build_services(app_hotkeys, global_hotkeys) {
            Ok(services) => services,
            Err(error) => {
                tracing::error!(
                    error = %error,
                    error_details = ?error,
                    "cannot start application services"
                );
                eprintln!("无法启动应用服务：{error}\n请检查曲库数据库所在目录的权限后重试。");
                std::process::exit(1);
            }
        };
    let services = Arc::new(services);

    if config.auto_scan_on_startup && !config.library_paths.is_empty() {
        match services
            .library
            .spawn_scan(config.library_paths.clone(), ScanControl::new())
        {
            Ok(_) => tracing::info!("background library scan started"),
            Err(error) => tracing::warn!("failed to start background scan: {}", error),
        }
    }

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets::new(""))
        .run(move |cx| {
            gpui_kit::init(cx);
            // 关闭「打字时自动隐藏光标」。
            //
            // GPUI 默认策略是 `OnTypingAndAction`：任何产生字符的按键（`key_char` 非空）
            // 都会调用 `hide_cursor_until_mouse_moves()`。空格也是字符键，而本应用把空格
            // 绑成播放/暂停，于是一按空格光标就消失，必须动一下鼠标才回来。
            // 音乐播放器没有长时间打字场景，直接关掉这个自动隐藏。
            cx.set_cursor_hide_mode(gpui_kit::CursorHideMode::Never);
            theme::init_kit_theme(cx, ThemeChoice::parse(&config.theme));

            let tray = match SystemTray::initialize(event_sender.clone()) {
                Ok(tray) => Some(tray),
                Err(error) => {
                    tracing::error!(error = %error, "failed to initialize system tray");
                    None
                }
            };
            cx.set_global(SystemIntegrationsLifetime {
                _tray: tray,
                _hotkeys: hotkey_runtime,
            });
            let config_state = cx.new(|_| config);
            let theme_state = cx.new(|_| theme_overlay);
            let playback_unavailable = services.playback.reason().map(str::to_owned);
            let ui_state = cx.new(|_| UiState::boot(playback_unavailable.clone()));
            let context = UiContext::new(
                services.clone(),
                config_state.clone(),
                theme_state,
                ui_state,
            );

            // 自绘标题栏：隐藏系统标题栏，拖动与窗口按钮命中区由
            // `ui::components::top_bar` 统一提供（窗口控制沿用系统行为）。
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(
                    None,
                    size(px(1200.0), px(800.0)),
                    cx,
                )),
                titlebar: Some(TitlebarOptions {
                    title: None,
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                app_owns_titlebar_drag: true,
                ..Default::default()
            };

            let window = gpui_kit::open_window(options, cx, move |window, cx| {
                let context = context;
                let tokens = context.tokens(cx);
                sonvel::ui::window_style::sync(window, cx, tokens.is_dark);
                // 组合根需要窗口句柄：搜索框与窗口激活观察都依赖 `Window`，
                // 交给 `Root::new` 之后 `render` 里不再有任何实体创建。
                let root = cx.new(|cx| Root::new(context, window, cx));
                root.update(cx, |root, cx| root.start_event_pump(cx));
                root
            });
            match window {
                Ok((window_handle, root_entity)) => {
                    root_entity.update(cx, |root, _| {
                        root.set_window_handle(window_handle);
                    });
                }
                Err(error) => {
                    eprintln!("failed to open window: {error}");
                }
            }
        });
    if let Some(player_actor) = player_actor
        && let Err(error) = player_actor.shutdown()
    {
        tracing::warn!(error = %error, "player actor did not shut down cleanly");
    }
}

struct SystemIntegrationsLifetime {
    _tray: Option<SystemTray>,
    _hotkeys: Option<HotkeyRuntime>,
}

impl Global for SystemIntegrationsLifetime {}

#[derive(Debug, thiserror::Error)]
enum StartupError {
    #[error(transparent)]
    Repository(#[from] RepositoryError),
}

/// 装配曲库与播放服务。
///
/// 数据库不可用仍然启动失败（没有曲库就没有意义），但**音频输出不可用不再阻塞启动**：
/// 播放器降级为「不可用」，曲库、搜索、扫描等其余功能照常工作。
fn build_services(
    app_hotkeys: HashMap<HotkeyAction, String>,
    global_hotkeys: HashMap<HotkeyAction, String>,
) -> Result<
    (
        Services,
        Option<PlayerHandle>,
        EventSender,
        Option<HotkeyRuntime>,
    ),
    StartupError,
> {
    let (events, receiver) = bus::channel();
    let hotkey_runtime = match HotkeyRuntime::spawn(events.clone(), app_hotkeys, global_hotkeys) {
        Ok(runtime) => Some(runtime),
        Err(error) => {
            tracing::error!(error = %error, "failed to start global hotkey thread");
            None
        }
    };
    let hotkey_updates = hotkey_runtime.as_ref().map(HotkeyRuntime::update_sender);

    let repository = Arc::new(db::open_default()?);
    let track_repository: Arc<dyn TrackRepository> = repository.clone();
    let playlist_repository: Arc<dyn PlaylistRepository> = repository;
    let scanner: Arc<dyn TrackScanner> = Arc::new(FsTrackScanner);
    let library = Arc::new(LibraryService::new(
        track_repository,
        scanner,
        events.clone(),
    ));
    let playlists = Arc::new(PlaylistService::new(playlist_repository));
    // 音频输出失败不阻塞启动：换成「不可用」状态，UI 置灰播放控件并提示。
    let (player_actor, playback, player_commands) = match PlayerActor::spawn(events.clone()) {
        Ok(actor) => {
            let commands = actor.command_sender();
            (Some(actor), PlaybackAvailability::Ready, commands)
        }
        Err(error) => {
            let reason = format!("{error}");
            tracing::warn!(
                error = %error,
                "no usable audio output; starting in playback-unavailable mode"
            );
            // 接收端立刻丢弃：任何发送都会立即失败，不会阻塞、也不会堆积。
            let (commands, dead_receiver) = crossbeam_channel::bounded(1);
            drop(dead_receiver);
            (
                None,
                PlaybackAvailability::Unavailable {
                    reason: reason.clone(),
                },
                commands,
            )
        }
    };

    Ok((
        Services::new(
            library,
            playlists,
            receiver,
            player_commands,
            playback,
            hotkey_updates,
        ),
        player_actor,
        events,
        hotkey_runtime,
    ))
}

/// 日志目录跟随数据目录。
///
/// `Config::resolve_app_dir()` 已在 `main` 开头做过写探测与降级，这里直接用
/// 它选出的目录，保证日志与数据库同源：绝不会再出现「数据库换了可写目录、
/// 日志却停在只读的 LOCALAPPDATA」这种分裂。
fn log_directory() -> PathBuf {
    let directory = Config::app_dir().join("logs");
    match fs::create_dir_all(&directory) {
        Ok(()) => directory,
        Err(error) => {
            // 数据目录已验证可写，这里失败属于异常；退回临时目录兜底。
            eprintln!(
                "cannot create log directory {}: {error}",
                directory.display()
            );
            env::temp_dir().join("sonvel").join("logs")
        }
    }
}

/// 初始化日志：stdout + 按天轮转的文件，保留最近 7 天。
/// 返回的 guard 必须活到进程结束，否则后台写日志线程会被提前关闭。
fn init_tracing() -> Option<WorkerGuard> {
    let directory = log_directory();
    let appender = match RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .max_log_files(7)
        .filename_prefix("sonvel")
        .filename_suffix("log")
        .build(directory)
    {
        Ok(appender) => appender,
        Err(error) => {
            eprintln!("failed to initialize file logger: {error}");
            return None;
        }
    };
    let (writer, guard) = tracing_appender::non_blocking(appender);
    let subscriber = tracing_subscriber::registry()
        .with(LevelFilter::INFO)
        .with(
            tracing_subscriber::fmt::layer()
                .with_writer(std::io::stdout)
                .with_thread_ids(true)
                .with_thread_names(true),
        )
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(writer)
                .with_thread_ids(true)
                .with_thread_names(true),
        );
    if let Err(error) = subscriber.try_init() {
        eprintln!("failed to init tracing: {error}");
    }
    Some(guard)
}
