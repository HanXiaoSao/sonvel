//! sonvel 可执行入口。
//!
//! 只做三件事：读配置、装配服务、开窗。任何业务逻辑都不允许写在这里。

use std::sync::Arc;

use gpui_kit::*;
use sonvel::application::{LibraryService, Services};
use sonvel::base::bus;
use sonvel::base::config::Config;
use sonvel::domain::error::RepositoryError;
use sonvel::domain::ports::{ScanControl, TrackRepository, TrackScanner};
use sonvel::infrastructure::db;
use sonvel::infrastructure::scanner::FsTrackScanner;
use sonvel::ui::app::Root;
use sonvel::ui::context::UiContext;
use sonvel::ui::state::UiState;
use sonvel::ui::theme::{self, SkinPreset};

fn main() {
    init_tracing();

    let mut config = Config::load();
    if config.ensure_default_library_path() {
        tracing::info!(
            paths = ?config.library_paths,
            "no library configured, defaulting to system music folder"
        );
        if let Err(error) = config.save() {
            tracing::warn!("failed to persist default library path: {}", error);
        }
    }

    let mut theme_overlay = theme::load_overlay();
    SkinPreset::parse(&config.skin_preset).apply(&mut theme_overlay);

    let services = match build_services() {
        Ok(services) => Arc::new(services),
        Err(error) => {
            tracing::error!(
                error = %error,
                error_details = ?error,
                "cannot start without a library database"
            );
            eprintln!(
                "无法启动曲库数据库：{error}\n程序已尝试多个用户级数据目录。请检查目录权限、磁盘空间或系统安全软件设置后重试。"
            );
            std::process::exit(1);
        }
    };

    if !config.library_paths.is_empty() {
        match services
            .library
            .spawn_scan(config.library_paths.clone(), ScanControl::new())
        {
            Ok(_) => tracing::info!("background library scan started"),
            Err(error) => tracing::warn!("failed to start background scan: {}", error),
        }
    }

    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        theme::init_kit_theme(cx, config.theme_name.clone());

        let config_state = cx.new(|_| config);
        let theme_state = cx.new(|_| theme_overlay);
        let ui_state = cx.new(|_| UiState::default());
        let context = UiContext::new(
            services.clone(),
            config_state.clone(),
            theme_state,
            ui_state,
        );

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(
                None,
                size(px(1280.0), px(720.0)),
                cx,
            )),
            ..Default::default()
        };

        if let Err(error) = gpui_kit::open_window(options, cx, move |_, cx| {
            let context = context;
            cx.new(|_| Root::new(context))
        }) {
            eprintln!("failed to open window: {error}");
        }
    });
}

/// 装配所有服务。数据库不可用时直接失败——没有曲库的播放器没有意义。
fn build_services() -> Result<Services, RepositoryError> {
    let (events, receiver) = bus::channel();

    let repository = db::open_default()?;
    let repository: Arc<dyn TrackRepository> = Arc::new(repository);
    let scanner: Arc<dyn TrackScanner> = Arc::new(FsTrackScanner);
    let library = Arc::new(LibraryService::new(
        Arc::clone(&repository),
        scanner,
        events.clone(),
    ));

    Ok(Services::new(library, receiver))
}

fn init_tracing() {
    let subscriber = tracing_subscriber::fmt().with_max_level(tracing::Level::INFO);
    if let Err(error) = subscriber.try_init() {
        eprintln!("failed to init tracing: {error}");
    }
}

