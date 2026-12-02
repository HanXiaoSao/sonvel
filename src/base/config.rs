use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use directories::{BaseDirs, UserDirs};
use serde::{Deserialize, Serialize};

pub const CONFIG_VERSION: u32 = 1;

const APP_NAME: &str = "sonvel";

static APP_DIR: OnceLock<PathBuf> = OnceLock::new();

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("config io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("config toml error: {0}")]
    Toml(#[from] toml::ser::Error),
    #[error("无法创建数据目录，权限不足，请检查系统设置。尝试路径：{0}")]
    DataDirectoryUnavailable(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub theme_name: String,
    pub font_ui: String,
    pub font_mono: String,
    pub font_scale: f32,
    pub skin_preset: String,
    pub library_paths: Vec<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            theme_name: "Ayu Dark".to_owned(),
            font_ui: "Microsoft YaHei UI".to_owned(),
            font_mono: "Cascadia Mono".to_owned(),
            font_scale: 1.0,
            skin_preset: "default".to_owned(),
            library_paths: Vec::new(),
        }
    }
}

impl Config {
    pub fn app_dir() -> PathBuf {
        APP_DIR
            .get()
            .cloned()
            .or_else(preferred_app_dir)
            .unwrap_or_else(|| PathBuf::from(APP_NAME))
    }

    pub(crate) fn resolve_app_dir() -> Result<PathBuf, ConfigError> {
        if let Some(path) = APP_DIR.get() {
            return Ok(path.clone());
        }

        let mut candidates = Vec::new();
        if let Some(dirs) = BaseDirs::new() {
            candidates.push(dirs.data_local_dir().join(APP_NAME));
            candidates.push(dirs.data_dir().join(APP_NAME));
        } else {
            tracing::warn!("Windows user data directories are unavailable; trying later fallbacks");
        }

        if let Some(documents) = UserDirs::new().and_then(|dirs| {
            dirs.document_dir().map(|directory| directory.join(APP_NAME))
        }) {
            candidates.push(documents);
        }

        let mut failures = Vec::new();
        match std::env::current_dir() {
            Ok(directory) => candidates.push(directory.join(".sonvel_data")),
            Err(error) => {
                tracing::warn!(error = %error, "could not resolve current working directory");
                failures.push(format!("current directory: {error}"));
            }
        }

        for (index, candidate) in candidates.iter().enumerate() {
            match fs::create_dir_all(candidate) {
                Ok(()) => {
                    if index > 0 {
                        tracing::warn!(
                            directory = %candidate.display(),
                            "using fallback data directory"
                        );
                    }
                    let _ = APP_DIR.set(candidate.clone());
                    return Ok(APP_DIR.get().cloned().unwrap_or_else(|| candidate.clone()));
                }
                Err(error) => {
                    tracing::warn!(
                        directory = %candidate.display(),
                        error = %error,
                        "could not create data directory; trying the next fallback"
                    );
                    failures.push(format!("{}: {error}", candidate.display()));
                }
            }
        }

        Err(ConfigError::DataDirectoryUnavailable(failures.join("; ")))
    }

    pub fn path() -> PathBuf {
        Self::app_dir().join("config.toml")
    }

    pub fn themes_dir() -> PathBuf {
        Self::app_dir().join("themes")
    }

    pub fn kit_themes_dir() -> PathBuf {
        Self::themes_dir().join("kit")
    }

    pub fn load() -> Self {
        if let Err(error) = Self::resolve_app_dir() {
            tracing::error!("{error}");
            return Self::default();
        }
        let path = Self::path();
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => return Self::default(),
            Err(error) => {
                tracing::warn!("failed to read config: {}", error);
                return Self::default();
            }
        };

        match toml::from_str::<Self>(&text) {
            Ok(mut config) => {
                if config.version != CONFIG_VERSION {
                    tracing::warn!(
                        "config version {} does not match {}, using defaults for missing fields",
                        config.version,
                        CONFIG_VERSION
                    );
                    config.version = CONFIG_VERSION;
                }
                config
            }
            Err(error) => {
                tracing::warn!("failed to parse config: {}", error);
                // 解析失败时先备份原文件，避免随后一次 save 把用户配置彻底覆盖掉。
                Self::backup_corrupt(&path);
                Self::default()
            }
        }
    }

    /// 首次启动且未配置曲库时，填入系统音乐目录。
    ///
    /// 返回是否发生了修改，调用方据此决定是否持久化。
    pub fn ensure_default_library_path(&mut self) -> bool {
        if !self.library_paths.is_empty() {
            return false;
        }
        let Some(audio_dir) = UserDirs::new().and_then(|dirs| dirs.audio_dir().map(Path::to_path_buf)) else {
            return false;
        };
        if !audio_dir.is_dir() {
            return false;
        }
        self.library_paths.push(audio_dir);
        true
    }

    fn backup_corrupt(path: &Path) {
        let backup = path.with_extension("toml.bad");
        match fs::copy(path, &backup) {
            Ok(_) => tracing::warn!("corrupt config backed up to {}", backup.display()),
            Err(error) => tracing::warn!("failed to back up corrupt config: {}", error),
        }
    }

    pub fn save(&self) -> Result<(), ConfigError> {
        let app_dir = Self::resolve_app_dir()?;
        fs::create_dir_all(&app_dir)?;
        let text = toml::to_string_pretty(self)?;
        let path = app_dir.join("config.toml");

        // 内容没变就不写盘：避免每次启动都重写文件、误触发文件监听。
        if let Ok(existing) = fs::read_to_string(&path)
            && existing == text
        {
            return Ok(());
        }

        let temp = path.with_extension("toml.tmp");
        fs::write(&temp, text)?;
        if path.exists() {
            fs::remove_file(&path)?;
        }
        fs::rename(&temp, &path)?;
        Ok(())
    }
}

fn preferred_app_dir() -> Option<PathBuf> {
    BaseDirs::new().map(|dirs| dirs.data_local_dir().join(APP_NAME))
}
