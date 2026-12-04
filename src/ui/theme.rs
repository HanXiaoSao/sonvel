use std::fs;
use std::io::ErrorKind;

use gpui_kit::component::{Theme, ThemeMode, ThemeRegistry};
use gpui_kit::{App, Pixels, px};
use serde::{Deserialize, Serialize};

use crate::base::config::Config;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeChoice {
    #[default]
    Dark,
    Light,
}

impl ThemeChoice {
    pub const ALL: [Self; 2] = [Self::Dark, Self::Light];

    pub fn parse(value: &str) -> Self {
        if value.eq_ignore_ascii_case("light") {
            Self::Light
        } else {
            Self::Dark
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "深色（Dark）",
            Self::Light => "浅色（Light）",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Dark => "默认暗色外观，适合夜间与长时间使用。",
            Self::Light => "浅色外观，适合明亮环境与日间使用。",
        }
    }

    pub fn mode(self) -> ThemeMode {
        match self {
            Self::Dark => ThemeMode::Dark,
            Self::Light => ThemeMode::Light,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ControlStyle {
    #[default]
    Rounded,
    Square,
    Minimal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkinPreset {
    Default,
    Compact,
    HighContrast,
}

impl SkinPreset {
    pub fn next(self) -> Self {
        match self {
            Self::Default => Self::Compact,
            Self::Compact => Self::HighContrast,
            Self::HighContrast => Self::Default,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Compact => "compact",
            Self::HighContrast => "high-contrast",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "compact" => Self::Compact,
            "high-contrast" => Self::HighContrast,
            _ => Self::Default,
        }
    }

    pub fn apply(self, theme: &mut AppTheme) {
        match self {
            Self::Default => {
                theme.list_background = "#17181B".to_owned();
                theme.control_style = ControlStyle::Rounded;
                theme.font_scale = 1.0;
                theme.row_height = 52.0;
            }
            Self::Compact => {
                theme.list_background = "#17181B".to_owned();
                theme.control_style = ControlStyle::Minimal;
                theme.font_scale = 0.9;
                theme.row_height = 44.0;
            }
            Self::HighContrast => {
                theme.list_background = "#0A0A0C".to_owned();
                theme.control_style = ControlStyle::Square;
                theme.font_scale = 1.0;
                theme.row_height = 52.0;
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppTheme {
    pub list_background: String,
    pub control_style: ControlStyle,
    pub font_ui: String,
    pub font_mono: String,
    pub font_scale: f32,
    pub row_height: f32,
}

impl Default for AppTheme {
    fn default() -> Self {
        Self {
            list_background: "#17181B".to_owned(),
            control_style: ControlStyle::Rounded,
            font_ui: "Microsoft YaHei UI".to_owned(),
            font_mono: "Cascadia Mono".to_owned(),
            font_scale: 1.0,
            row_height: 52.0,
        }
    }
}

pub fn control_radius(style: ControlStyle) -> Pixels {
    match style {
        ControlStyle::Rounded => px(6.0),
        ControlStyle::Square => px(0.0),
        ControlStyle::Minimal => px(2.0),
    }
}

pub fn ensure_dirs() {
    for dir in [Config::themes_dir(), Config::kit_themes_dir()] {
        if let Err(error) = fs::create_dir_all(dir) {
            tracing::warn!("failed to create theme directory: {}", error);
        }
    }
}

pub fn load_overlay() -> AppTheme {
    let path = Config::themes_dir().join("app.toml");
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return AppTheme::default(),
        Err(error) => {
            tracing::warn!("failed to read theme overlay: {}", error);
            return AppTheme::default();
        }
    };

    match toml::from_str::<AppTheme>(&text) {
        Ok(theme) => theme,
        Err(error) => {
            tracing::warn!("failed to parse theme overlay: {}", error);
            AppTheme::default()
        }
    }
}

pub fn init_kit_theme(cx: &mut App, choice: ThemeChoice) {
    ensure_dirs();
    let dir = Config::kit_themes_dir();

    if let Err(error) = ThemeRegistry::watch_dir(dir, cx, |cx| {
        // 主题文件热更新后沿用当前模式重新加载，避免把用户刚切换的 Light 顶回 Dark。
        let mode = Theme::global(cx).mode;
        Theme::change(mode, None, cx);
    }) {
        tracing::warn!("failed to watch theme directory: {}", error);
    }
    apply_theme(cx, choice);
}

/// 切换 gpui-kit 的全局主题并刷新所有窗口。
///
/// `Theme::change` 会加载 `ThemeRegistry` 中注册的对应模式主题，并重建
/// `ThemeTokens` 所依赖的全局颜色；Root 下一帧即可读到新 Tokens。
pub fn apply_theme(cx: &mut App, choice: ThemeChoice) {
    Theme::change(choice.mode(), None, cx);
    crate::ui::window_style::sync_all(cx);
}
