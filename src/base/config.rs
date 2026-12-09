use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use directories::{BaseDirs, UserDirs};
use serde::{Deserialize, Serialize};

pub const CONFIG_VERSION: u32 = 3;

/// 歌词显示模式：逐行高亮 / 逐字高亮。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LyricsMode {
    #[default]
    Line,
    Word,
}

/// 歌词内容显示：仅原文 / 原文+翻译 / 仅翻译。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LyricsDisplayMode {
    #[default]
    Original,
    Bilingual,
    Translation,
}

impl LyricsDisplayMode {
    pub fn next(self) -> Self {
        match self {
            Self::Original => Self::Bilingual,
            Self::Bilingual => Self::Translation,
            Self::Translation => Self::Original,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Original => "原文",
            Self::Bilingual => "双语",
            Self::Translation => "翻译",
        }
    }
}

impl LyricsMode {
    pub fn toggled(self) -> Self {
        match self {
            Self::Line => Self::Word,
            Self::Word => Self::Line,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Line => "逐行",
            Self::Word => "逐字",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HotkeyAction {
    PlayPause,
    Next,
    Prev,
    SeekForward,
    SeekBackward,
    VolumeUp,
    VolumeDown,
}

impl HotkeyAction {
    pub const ALL: [Self; 7] = [
        Self::PlayPause,
        Self::Prev,
        Self::Next,
        Self::SeekBackward,
        Self::SeekForward,
        Self::VolumeDown,
        Self::VolumeUp,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::PlayPause => "播放/暂停",
            Self::Prev => "上一首",
            Self::Next => "下一首",
            Self::SeekForward => "快进",
            Self::SeekBackward => "快退",
            Self::VolumeUp => "音量加",
            Self::VolumeDown => "音量减",
        }
    }
}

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
    /// 外观主题：`Dark` / `Light`。
    pub theme: String,
    pub font_ui: String,
    pub font_mono: String,
    pub font_scale: f32,
    pub skin_preset: String,
    pub library_paths: Vec<PathBuf>,
    /// 启动时是否自动扫描曲库目录。
    pub auto_scan_on_startup: bool,
    /// 关闭主窗口时最小化到托盘，而不是退出程序。
    pub minimize_to_tray_on_close: bool,
    /// 开机自动运行（以注册表 `HKCU\...\Run` 为准）。
    pub launch_on_startup: bool,
    pub app_hotkeys: HashMap<HotkeyAction, String>,
    pub global_hotkeys: HashMap<HotkeyAction, String>,
    /// 歌词显示模式，持久化在配置文件里。
    pub lyrics_mode: LyricsMode,
    /// 当前行 / 当前字的高亮色（`#RRGGBB`）；`None` 表示跟随主题 accent。
    pub lyric_active_color: Option<String>,
    /// 非当前行文字颜色；`None` 表示跟随主题 muted_foreground。
    pub lyric_inactive_color: Option<String>,
    /// 歌词内容显示模式，持久化。
    pub lyrics_display_mode: LyricsDisplayMode,
}

/// 应用内默认快捷键。全局快捷键**不再**从这里推导。
const DEFAULT_APP_HOTKEYS: [(HotkeyAction, &str); 7] = [
    (HotkeyAction::PlayPause, "Space"),
    (HotkeyAction::Prev, "Ctrl+Left"),
    (HotkeyAction::Next, "Ctrl+Right"),
    (HotkeyAction::SeekBackward, "Left"),
    (HotkeyAction::SeekForward, "Right"),
    (HotkeyAction::VolumeUp, "Ctrl+Up"),
    (HotkeyAction::VolumeDown, "Ctrl+Down"),
];

/// 全局快捷键默认只给三个最常用的组合，其余留空由用户按需配置。
///
/// 早期版本用「应用内绑定 + Ctrl/Alt」推导全局键，导致「上一首」与「快退」、
/// 「下一首」与「快进」归一成同一个组合键，后注册者永远失败。改为显式列举后，
/// 默认值之间不可能重复，也让全局热键不再无故占用系统级组合键。
const DEFAULT_GLOBAL_HOTKEYS: [(HotkeyAction, &str); 3] = [
    (HotkeyAction::PlayPause, "Ctrl+Alt+Space"),
    (HotkeyAction::Prev, "Ctrl+Alt+Left"),
    (HotkeyAction::Next, "Ctrl+Alt+Right"),
];

fn default_global_hotkey(action: HotkeyAction) -> Option<&'static str> {
    DEFAULT_GLOBAL_HOTKEYS
        .iter()
        .find(|(candidate, _)| *candidate == action)
        .map(|(_, binding)| *binding)
}

impl Default for Config {
    fn default() -> Self {
        let app_hotkeys = DEFAULT_APP_HOTKEYS
            .iter()
            .map(|(action, binding)| (*action, (*binding).to_owned()))
            .collect();
        let global_hotkeys = DEFAULT_GLOBAL_HOTKEYS
            .iter()
            .map(|(action, binding)| (*action, (*binding).to_owned()))
            .collect();
        Self {
            version: CONFIG_VERSION,
            theme_name: "Ayu Dark".to_owned(),
            theme: "Dark".to_owned(),
            font_ui: "Microsoft YaHei UI".to_owned(),
            font_mono: "Cascadia Mono".to_owned(),
            font_scale: 1.0,
            skin_preset: "default".to_owned(),
            library_paths: Vec::new(),
            auto_scan_on_startup: true,
            minimize_to_tray_on_close: false,
            launch_on_startup: false,
            app_hotkeys,
            global_hotkeys,
            lyrics_mode: LyricsMode::Line,
            lyric_active_color: None,
            lyric_inactive_color: None,
            lyrics_display_mode: LyricsDisplayMode::Original,
        }
    }
}

/// v2 及更早版本推导全局绑定时的规则：统一前置 `Ctrl+Alt` 并去掉重复修饰键。
///
/// 仅在配置升级时用于识别「仍是旧默认值」的条目，不再用于生成新默认值。
fn legacy_global_modifiers(binding: &str) -> String {
    let tokens = binding.split('+').map(str::trim).collect::<Vec<_>>();
    let key = tokens.last().copied().unwrap_or_default();
    let mut parts = vec!["Ctrl", "Alt"];
    for modifier in tokens.iter().take(tokens.len().saturating_sub(1)) {
        if !modifier.eq_ignore_ascii_case("ctrl")
            && !modifier.eq_ignore_ascii_case("control")
            && !modifier.eq_ignore_ascii_case("alt")
            && !parts.iter().any(|part| part.eq_ignore_ascii_case(modifier))
        {
            parts.push(modifier);
        }
    }
    parts.push(key);
    parts.join("+")
}

impl Config {
    pub fn app_dir() -> PathBuf {
        APP_DIR
            .get()
            .cloned()
            .or_else(preferred_app_dir)
            .unwrap_or_else(|| PathBuf::from(APP_NAME))
    }

    pub fn resolve_app_dir() -> Result<PathBuf, ConfigError> {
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
            dirs.document_dir()
                .map(|directory| directory.join(APP_NAME))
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
            match fs::create_dir_all(candidate).and_then(|()| ensure_writable(candidate)) {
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
                        "data directory is not writable; trying the next fallback"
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

    /// v2 → v3：清理由旧推导规则产生的重复全局绑定。
    ///
    /// 旧规则把「应用内绑定 + Ctrl/Alt」当作全局绑定，于是「上一首」与「快退」
    /// 都变成 `Ctrl+Alt+Left`、「下一首」与「快进」都变成 `Ctrl+Alt+Right`，
    /// 后者永远注册失败。这里只清理**当前值恰好等于旧默认值**且新默认值已不存在的
    /// 条目；用户手改过的绑定，以及仍然保留默认的三个动作，一律不动。
    fn migrate_global_hotkeys(&mut self, previous_version: u32) {
        if previous_version >= 3 {
            return;
        }

        let mut removed = Vec::new();
        for (action, app_binding) in DEFAULT_APP_HOTKEYS {
            let Some(binding) = self
                .global_hotkeys
                .get(&action)
                .map(|v| v.trim().to_owned())
            else {
                continue;
            };
            if binding != legacy_global_modifiers(app_binding) {
                continue;
            }
            if default_global_hotkey(action) == Some(binding.as_str()) {
                continue;
            }
            self.global_hotkeys.remove(&action);
            removed.push(action);
        }

        if !removed.is_empty() {
            tracing::info!(
                removed = ?removed,
                "dropped legacy default global hotkeys that duplicated other bindings"
            );
        }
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
                let previous_version = config.version;
                if config.version != CONFIG_VERSION {
                    tracing::warn!(
                        "config version {} does not match {}, using defaults for missing fields",
                        config.version,
                        CONFIG_VERSION
                    );
                    config.version = CONFIG_VERSION;
                }
                let invalid_global_bindings = config.global_hotkeys.len();
                config.global_hotkeys.retain(|_, binding| {
                    binding
                        .split('+')
                        .filter(|part| !part.trim().is_empty())
                        .count()
                        >= 3
                });
                if config.global_hotkeys.len() != invalid_global_bindings {
                    tracing::warn!(
                        "discarded legacy global shortcuts that do not use at least three keys"
                    );
                }
                if previous_version == 0 && config.global_hotkeys.is_empty() {
                    // 只给没有快捷键字段的最早期配置补默认值；
                    // 用户主动「清空全部全局快捷键」后不应被回填。
                    config.global_hotkeys = Self::default().global_hotkeys;
                }
                config.migrate_global_hotkeys(previous_version);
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
        let Some(audio_dir) =
            UserDirs::new().and_then(|dirs| dirs.audio_dir().map(Path::to_path_buf))
        else {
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

    /// 原子写入配置。
    ///
    /// 步骤：唯一临时文件 → 写入 → `fs::rename` 覆盖目标。
    /// - 临时文件名带进程号与自增序号，并发保存不会写到同一个文件上；
    /// - 进程内再用 [`SAVE_LOCK`] 串行化，避免同进程多个保存路径互相覆盖；
    /// - `rename` 在同一目录内是原子替换，中途失败时原文件仍然完好，
    ///   不会出现旧版本「先删原文件、再改名」导致的配置丢失；
    /// - rename 失败**不做任何降级**：不复制、不删除、不触碰原文件，直接报错。
    ///   临时文件保留下来便于排查，用户下次保存会重新生成新的临时文件。
    pub fn save(&self) -> Result<(), ConfigError> {
        let _guard = SAVE_LOCK
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());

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

        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let temp = app_dir.join(format!("config.toml.{}.{seq}.tmp", std::process::id()));
        fs::write(&temp, &text)?;

        // rename 是唯一允许的替换方式：它要么成功、要么什么都不改。
        // 绝不做「复制覆盖」之类的中途可中断操作——那会在断电/崩溃时把原配置写坏。
        // 失败时保留临时文件供排查，错误向上传递，由 UI 提示用户。
        if let Err(error) = fs::rename(&temp, &path) {
            tracing::error!(
                temp = %temp.display(),
                target = %path.display(),
                error = %error,
                "atomic config replace failed; original file left untouched"
            );
            return Err(error.into());
        }
        Ok(())
    }
}

/// 确认目录真的可写。
///
/// `create_dir_all` 对「已存在但没有写权限」的目录返回 Ok，数据库随后在扫描
/// 入库时才暴露 "attempt to write a readonly database"，日志也会因为创建不了
/// 文件而静默失败。这里用一次真实的创建 + 删除探测，失败就换下一个候选目录。
/// 不提权、不改 ACL。
pub(crate) fn ensure_writable(dir: &Path) -> std::io::Result<()> {
    let probe = dir.join(format!(".sonvel-write-probe-{}", std::process::id()));
    let handle = fs::File::create(&probe)?;
    drop(handle);
    fs::remove_file(&probe)
}

/// 配置保存的进程内串行锁：同一时刻只允许一个保存动作做替换。
static SAVE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// 临时文件序号，保证同一进程内并发保存不会命中同一个文件名。
static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn preferred_app_dir() -> Option<PathBuf> {
    BaseDirs::new().map(|dirs| dirs.data_local_dir().join(APP_NAME))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn key_count(binding: &str) -> usize {
        binding
            .split('+')
            .filter(|part| !part.trim().is_empty())
            .count()
    }

    #[test]
    fn default_global_hotkeys_are_unique_and_meet_minimum_keys() {
        let config = Config::default();
        assert_eq!(config.global_hotkeys.len(), DEFAULT_GLOBAL_HOTKEYS.len());

        let unique = config
            .global_hotkeys
            .values()
            .map(|binding| binding.to_lowercase())
            .collect::<HashSet<_>>();
        assert_eq!(
            unique.len(),
            config.global_hotkeys.len(),
            "默认全局快捷键存在重复组合：{unique:?}"
        );

        for binding in config.global_hotkeys.values() {
            assert!(
                key_count(binding) >= 3,
                "全局快捷键 {binding} 不足三键，会被设置页校验拒绝"
            );
        }
    }

    #[test]
    fn default_app_hotkeys_are_unique() {
        let config = Config::default();
        let unique = config
            .app_hotkeys
            .values()
            .map(|binding| binding.to_lowercase())
            .collect::<HashSet<_>>();
        assert_eq!(unique.len(), config.app_hotkeys.len());
    }

    #[test]
    fn legacy_derivation_collapses_seek_into_track_navigation() {
        // 这条断言记录了历史缺陷：旧规则会把上一首/快退、下一首/快进归一成同一组合键。
        assert_eq!(
            legacy_global_modifiers("Ctrl+Left"),
            legacy_global_modifiers("Left")
        );
        assert_eq!(
            legacy_global_modifiers("Ctrl+Right"),
            legacy_global_modifiers("Right")
        );
    }

    #[test]
    fn migration_drops_legacy_duplicates_and_keeps_custom_bindings() {
        // 模拟 v2 配置：七个动作全部按旧规则推导。
        let mut config = Config {
            global_hotkeys: DEFAULT_APP_HOTKEYS
                .iter()
                .map(|(action, binding)| (*action, legacy_global_modifiers(binding)))
                .collect(),
            ..Config::default()
        };
        // 再模拟一个用户手改过的绑定，迁移不应碰它。
        config
            .global_hotkeys
            .insert(HotkeyAction::VolumeUp, "Ctrl+Shift+Up".to_owned());

        config.migrate_global_hotkeys(2);

        assert_eq!(
            config
                .global_hotkeys
                .get(&HotkeyAction::PlayPause)
                .map(String::as_str),
            Some("Ctrl+Alt+Space")
        );
        assert_eq!(
            config
                .global_hotkeys
                .get(&HotkeyAction::Prev)
                .map(String::as_str),
            Some("Ctrl+Alt+Left")
        );
        assert_eq!(
            config
                .global_hotkeys
                .get(&HotkeyAction::Next)
                .map(String::as_str),
            Some("Ctrl+Alt+Right")
        );
        assert!(
            !config
                .global_hotkeys
                .contains_key(&HotkeyAction::SeekBackward)
        );
        assert!(
            !config
                .global_hotkeys
                .contains_key(&HotkeyAction::SeekForward)
        );
        assert!(
            !config
                .global_hotkeys
                .contains_key(&HotkeyAction::VolumeDown)
        );
        assert_eq!(
            config
                .global_hotkeys
                .get(&HotkeyAction::VolumeUp)
                .map(String::as_str),
            Some("Ctrl+Shift+Up")
        );
        assert_eq!(config.global_hotkeys.len(), 3 + 1);
    }

    #[test]
    fn migration_is_noop_for_current_version() {
        let mut config = Config::default();
        let snapshot = config.global_hotkeys.clone();
        config.migrate_global_hotkeys(CONFIG_VERSION);
        assert_eq!(config.global_hotkeys, snapshot);
    }
}
