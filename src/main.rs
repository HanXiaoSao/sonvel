//! sonvel 可执行入口。
//!
//! 只做三件事：读配置、装配服务、开窗。任何业务逻辑都不允许写在这里。

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use directories::BaseDirs;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

use gpui_kit::*;
use sonvel::application::{LibraryService, Services};
use sonvel::base::bus::{self, EventSender};
use sonvel::base::config::{Config, HotkeyAction};
use sonvel::domain::error::RepositoryError;
use sonvel::domain::ports::{ScanControl, TrackRepository, TrackScanner};
use sonvel::infrastructure::db;
use sonvel::infrastructure::player::{PlayerActor, PlayerError, PlayerHandle};
use sonvel::infrastructure::scanner::FsTrackScanner;
use sonvel::infrastructure::system::hotkey::HotkeyRuntime;
use sonvel::infrastructure::system::tray::SystemTray;
use sonvel::ui::app::Root;
use sonvel::ui::context::UiContext;
use sonvel::ui::state::UiState;
use sonvel::ui::theme::{self, SkinPreset, ThemeChoice};

fn main() {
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

    let (services, player_actor, event_sender, hotkey_runtime) =
        match build_services(config.app_hotkeys.clone(), config.global_hotkeys.clone()) {
            Ok(services) => services,
            Err(error) => {
                tracing::error!(
                    error = %error,
                    error_details = ?error,
                    "cannot start application services"
                );
                eprintln!(
                    "无法启动应用服务：{error}\n请检查曲库数据库权限以及系统音频输出设备后重试。"
                );
                std::process::exit(1);
            }
        };
    let services = Arc::new(services);

    if !config.library_paths.is_empty() {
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
            let ui_state = cx.new(|_| UiState::default());
            let context = UiContext::new(
                services.clone(),
                config_state.clone(),
                theme_state,
                ui_state,
            );

            // 自绘标题栏：隐藏系统标题栏，拖动与窗口按钮命中区由
            // ui::components::title_bar 提供。
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(
                    None,
                    size(px(1280.0), px(720.0)),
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
                sonvel::ui::window_style::sync(window, tokens.is_dark, tokens.background);
                let root = cx.new(|cx| Root::new(context, cx));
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
    if let Err(error) = player_actor.shutdown() {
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
    #[error(transparent)]
    Player(#[from] PlayerError),
}

/// 装配曲库与播放服务；数据库或默认音频输出不可用时启动失败。
fn build_services(
    app_hotkeys: HashMap<HotkeyAction, String>,
    global_hotkeys: HashMap<HotkeyAction, String>,
) -> Result<(Services, PlayerHandle, EventSender, Option<HotkeyRuntime>), StartupError> {
    let (events, receiver) = bus::channel();
    let hotkey_runtime = match HotkeyRuntime::spawn(events.clone(), app_hotkeys, global_hotkeys) {
        Ok(runtime) => Some(runtime),
        Err(error) => {
            tracing::error!(error = %error, "failed to start global hotkey thread");
            None
        }
    };
    let hotkey_updates = hotkey_runtime.as_ref().map(HotkeyRuntime::update_sender);

    let repository = db::open_default()?;
    let repository: Arc<dyn TrackRepository> = Arc::new(repository);
    let scanner: Arc<dyn TrackScanner> = Arc::new(FsTrackScanner);
    let library = Arc::new(LibraryService::new(
        Arc::clone(&repository),
        scanner,
        events.clone(),
    ));
    let player_actor = PlayerActor::spawn(events.clone())?;
    let player_commands = player_actor.command_sender();

    Ok((
        Services::new(library, receiver, player_commands, hotkey_updates),
        player_actor,
        events,
        hotkey_runtime,
    ))
}

fn log_directory() -> PathBuf {
    if let Some(dirs) = BaseDirs::new() {
        let directory = dirs.data_local_dir().join("sonvel").join("logs");
        if fs::create_dir_all(&directory).is_ok() {
            return directory;
        }
    }

    let fallback = env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(".sonvel_data")
        .join("logs");
    if fs::create_dir_all(&fallback).is_ok() {
        return fallback;
    }

    let temporary = env::temp_dir().join("sonvel").join("logs");
    if let Err(error) = fs::create_dir_all(&temporary) {
        eprintln!("cannot create any log directory: {error}");
    }
    temporary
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
