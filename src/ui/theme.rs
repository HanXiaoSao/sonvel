use std::fs;
use std::io::ErrorKind;

use gpui_kit::component::Colorize;
use gpui_kit::component::{Theme, ThemeRegistry};
use gpui_kit::{App, Hsla, Pixels, SharedString, px, rgb};
use serde::{Deserialize, Serialize};

use crate::base::config::Config;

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

pub fn color_from_hex(hex: &str) -> Hsla {
    match Hsla::parse_hex(hex) {
        Ok(color) => color,
        Err(_) => rgb(0x17181B).into(),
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

pub fn init_kit_theme(cx: &mut App, theme_name: String) {
    ensure_dirs();
    let name = SharedString::from(theme_name);
    let dir = Config::kit_themes_dir();

    if let Err(error) = ThemeRegistry::watch_dir(dir, cx, move |cx| {
        if let Some(theme) = ThemeRegistry::global(cx)
            .themes()
            .get(name.as_ref())
            .cloned()
        {
            Theme::update(cx, |current| current.apply_config(&theme));
        }
    }) {
        tracing::warn!("failed to watch theme directory: {}", error);
    }
}
