use std::fs;
use std::io::ErrorKind;

use gpui_kit::component::{Theme, ThemeMode, ThemeRegistry};
use gpui_kit::{App, Hsla, Pixels, Rgba, px};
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
                // 64px：72px 实机偏疏松，52px 又挤。64px 下封面 + 标题 + 艺人
                // 各留 10px 上下内边距，信息密度与呼吸感的折中。
                theme.row_height = 64.0;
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
                theme.row_height = 64.0;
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
            row_height: 64.0,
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

/// 两种颜色之间做线性插值。
///
/// 只用于悬停渐变与淡入淡出：颜色变化不触发布局，是 GPU 侧最便宜的动画。
pub(crate) fn lerp_color(from: Hsla, to: Hsla, t: f32) -> Hsla {
    let t = t.clamp(0.0, 1.0);
    let from = Rgba::from(from);
    let to = Rgba::from(to);
    Hsla::from(Rgba {
        r: from.r + (to.r - from.r) * t,
        g: from.g + (to.g - from.g) * t,
        b: from.b + (to.b - from.b) * t,
        a: from.a + (to.a - from.a) * t,
    })
}

/// 三次贝塞尔缓动，等价于 CSS 的 `cubic-bezier(x1, y1, x2, y2)`。
///
/// GPUI 只内置 linear / quadratic / ease_in_out / ease_out_quint，
/// 对不上商业设计稿里常用的曲线（例如 `0.22, 1, 0.36, 1`），
/// 所以这里做一份最小实现：先按 x 反解参数 s，再取该点的 y。
///
/// 反解用牛顿迭代；x 单调递增时收敛很快，8 次足够，失败则退回线性。
pub(crate) fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32) -> impl Fn(f32) -> f32 + 'static {
    move |t: f32| {
        let t = t.clamp(0.0, 1.0);
        if t <= 0.0 {
            return 0.0;
        }
        if t >= 1.0 {
            return 1.0;
        }

        let mut s = t;
        for _ in 0..8 {
            let error = bezier_axis(s, x1, x2) - t;
            if error.abs() < 1e-5 {
                break;
            }
            let slope = bezier_slope(s, x1, x2);
            if slope.abs() < 1e-6 {
                break;
            }
            s = (s - error / slope).clamp(0.0, 1.0);
        }
        bezier_axis(s, y1, y2)
    }
}

/// 单轴三次贝塞尔（端点固定为 0 与 1）。
fn bezier_axis(t: f32, p1: f32, p2: f32) -> f32 {
    let inv = 1.0 - t;
    3.0 * inv * inv * t * p1 + 3.0 * inv * t * t * p2 + t * t * t
}

fn bezier_slope(t: f32, p1: f32, p2: f32) -> f32 {
    let inv = 1.0 - t;
    3.0 * inv * inv * p1 + 6.0 * inv * t * (p2 - p1) + 3.0 * t * t * (1.0 - p2)
}

#[cfg(test)]
mod easing_tests {
    use super::cubic_bezier;

    #[test]
    fn bezier_hits_both_endpoints() {
        let ease = cubic_bezier(0.22, 1.0, 0.36, 1.0);
        assert!(ease(0.0).abs() < 1e-6);
        assert!((ease(1.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn bezier_is_monotonic_and_front_loaded() {
        let ease = cubic_bezier(0.22, 1.0, 0.36, 1.0);
        let mut previous = 0.0;
        for step in 0..=10 {
            let value = ease(step as f32 / 10.0);
            assert!(value + 1e-6 >= previous, "curve went backwards");
            previous = value;
        }
        // 这条曲线前段跑得很快：半程已经过半。
        assert!(ease(0.5) > 0.6);
    }
}
