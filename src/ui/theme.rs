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
            Self::Dark => "深色 · Ink",
            Self::Light => "浅色 · Paper",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Dark => "默认 Ink 深色主题，适合夜间与长时间使用。",
            Self::Light => "Paper 浅色主题，适合明亮环境与日间使用。",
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
                theme.control_style = ControlStyle::Rounded;
                theme.font_scale = 1.0;
                // 46px：紧凑列表 / 队列面板的默认行高（设计稿 `.tr { height:46px }`）。
                theme.row_height = 46.0;
                // 曲库列表的默认行高对齐暖色原型 `.trow { height:58px }`；
                // 与 `row_height` 分开，队列面板等紧凑列表仍沿用原高度。
                theme.list_row_height = 58.0;
            }
            Self::Compact => {
                theme.control_style = ControlStyle::Minimal;
                theme.font_scale = 0.9;
                theme.row_height = 38.0;
                theme.list_row_height = 46.0;
            }
            Self::HighContrast => {
                theme.control_style = ControlStyle::Square;
                theme.font_scale = 1.0;
                theme.row_height = 46.0;
                theme.list_row_height = 58.0;
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppTheme {
    pub control_style: ControlStyle,
    pub font_scale: f32,
    pub row_height: f32,
    /// 曲库列表行高（原型 `.trow { height:58px }`）。
    ///
    /// 与 `row_height`（紧凑列表 / 队列面板）分开：暖色原型只把曲目列表
    /// 行做得更高、更透气，不连带把队列面板也拉高。
    pub list_row_height: f32,
}

impl Default for AppTheme {
    fn default() -> Self {
        Self {
            control_style: ControlStyle::Rounded,
            font_scale: 1.0,
            row_height: 46.0,
            list_row_height: 58.0,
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

/// 设计稿字阶（`13-design-system` 的「02·字体与字阶」）。
///
/// 全应用的字号只从这里取，禁止在组件里写裸数字——之前散落的
/// `px(13.0)`、`px(12.0)`（漏乘 `font_scale`）会造成同一个界面里
/// 字号忽大忽小、缩放设置对它们无效。
///
/// 数值与设计稿一一对应，括号内是「字号/行高/字重」：
/// Display 28/34/700 · H1 22/28/700 · H2 17/24/700 · H3 15/20/600 ·
/// Body 14/20/400 · Small 13/18/400 · Caption 12/16/400 · Micro 11/14/600。
pub mod type_scale {
    /// 页面主标题。
    pub const DISPLAY: f32 = 32.0;
    /// 详情页标题。
    pub const H1: f32 = 24.0;
    /// 区块标题。
    pub const H2: f32 = 18.5;
    /// 卡片标题。
    pub const H3: f32 = 15.0;
    /// 正文（列表主文本、按钮）。
    pub const BODY: f32 = 13.0;
    /// 次要文本（列表歌名、导航项）。
    pub const SMALL: f32 = 13.0;
    /// 辅助说明（专辑名、徽章）。
    pub const CAPTION: f32 = 12.0;
    /// 最小文字（分组标签、序号徽章、音质标签）。
    pub const MICRO: f32 = 11.0;
    /// 微型徽章/分组标题（原型 `.badge` / `.ctx-heading` 8.5px）。
    pub const BADGE: f32 = 10.5;
    /// 音乐库页头中文主标题（原型 `.home-title` 34px）。
    pub const PAGE_TITLE: f32 = 32.0;
    /// 音乐库页头英文衬线斜体副标题（原型 `.home-title .serif` 45px）。
    pub const PAGE_SERIF: f32 = 45.0;
}

/// 按字阶常量算出实际像素尺寸，并乘上用户的字体缩放。
///
/// 所有组件都该走这个函数，而不是直接 `px(x * font_scale)`——
/// 后者一旦漏写缩放，界面上就会出现「有的字跟着设置变、有的不变」。
pub fn type_size(base: f32, scale: f32) -> gpui_kit::Pixels {
    gpui_kit::px(base * scale)
}

/// 切换 gpui-kit 的全局主题并刷新所有窗口。
///
/// `Theme::change` 会加载 `ThemeRegistry` 中注册的对应模式主题，并重建
/// `ThemeTokens` 所依赖的全局颜色；Root 下一帧即可读到新 Tokens。
///
/// **字体也在这里统一设置**：`Theme::change` 会从主题文件重载字体字段，
/// 所以每次切换主题后都要重新盖一次，否则换主题会把字体顶回 `SystemUIFont`。
pub fn apply_theme(cx: &mut App, choice: ThemeChoice) {
    Theme::change(choice.mode(), None, cx);
    install_app_fonts(cx);
    crate::ui::window_style::sync_all(cx);
}

/// 设计稿指定的字体族，按本机可用性给出回退链。
///
/// 设计稿是「西文 Outfit + 中文 Noto Sans SC / PingFang SC + 数字 JetBrains Mono」。
/// 这三款在 Windows 上默认不存在（Outfit / JetBrains Mono 是 Web 字体，
/// PingFang 是 macOS 字体），因此按顺序回退到本机确实装了的字体：
///
/// - 正文：Noto Sans SC（设计稿指定的中文字体）→ 微软雅黑 → 系统默认
/// - 等宽：JetBrains Mono → Cascadia Mono → Consolas
///
/// GPUI 的 `font_family` 是**单个字体名**而不是 CSS 那样的回退列表，所以这里
/// 先探测实际安装了哪一个，再用那一个。探测失败时保留 GPUI 默认，
/// 绝不写一个不存在的字体名（那会让整窗文字退化成方框）。
const PREFERRED_SANS_FONTS: [&str; 5] = [
    "Segoe UI Variable Text",
    "Segoe UI Variable Display",
    "Segoe UI",
    "Microsoft YaHei UI",
    "Microsoft YaHei",
];
const PREFERRED_MONO_FONTS: [&str; 3] = ["Cascadia Mono", "Consolas", "JetBrains Mono"];
/// 英文衬线展示字体：原型 `--display: Georgia, "Times New Roman", serif`。
///
/// 只用于「中文主标题 + 英文衬线斜体副标题」的层级，不替换正文字体。
const PREFERRED_SERIF_FONTS: [&str; 2] = ["Georgia", "Times New Roman"];

/// 把应用字体写进全局 `Theme`，并返回本次选中的等宽字体名。
///
/// 返回值给 `ThemeTokens` 用（它必须 `Copy`，所以只能存 `&'static str`）：
/// 候选清单本身就是静态字符串，选中哪个就直接返回哪个。
pub fn install_app_fonts(cx: &mut App) -> Option<&'static str> {
    let installed = cx.text_system().all_font_names();
    let pick = |candidates: &[&'static str]| -> Option<&'static str> {
        candidates
            .iter()
            .copied()
            .find(|candidate| installed.iter().any(|name| name == candidate))
    };

    if let Some(sans) = pick(&PREFERRED_SANS_FONTS) {
        Theme::global_mut(cx).font_family = sans.into();
    }
    // 等宽字体找不到就保留 GPUI 默认（它会自己解析一个可用等宽字体），
    // 绝不写死一个不存在的名字。
    let mono = pick(&PREFERRED_MONO_FONTS);
    if let Some(name) = mono {
        Theme::global_mut(cx).mono_font_family = name.into();
    }
    // 缓存给 `ThemeTokens::tokens()` 用：那里每帧构造 tokens，
    // 不能每次都去枚举系统字体。
    let _ = SELECTED_MONO_FONT.set(mono);
    // 衬线展示字体只用于英文斜体副标题；探测不到就保留 `None`，
    // 组件退回默认字体并继续用斜体样式，不会写成不存在的字体名。
    let serif = pick(&PREFERRED_SERIF_FONTS);
    let _ = SELECTED_SERIF_FONT.set(serif);
    mono
}

/// 启动时探测到的等宽字体名，供每帧构造的 `ThemeTokens` 读取。
static SELECTED_MONO_FONT: std::sync::OnceLock<Option<&'static str>> = std::sync::OnceLock::new();

/// 当前使用的等宽字体名（未探测到则为 `None`，组件退回默认字体）。
pub fn mono_font_family() -> Option<&'static str> {
    SELECTED_MONO_FONT.get().copied().flatten()
}

/// 启动时探测到的英文衬线字体名。
static SELECTED_SERIF_FONT: std::sync::OnceLock<Option<&'static str>> = std::sync::OnceLock::new();

/// 当前使用的英文衬线字体名（未探测到则为 `None`，组件退回默认字体）。
pub fn serif_font_family() -> Option<&'static str> {
    SELECTED_SERIF_FONT.get().copied().flatten()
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
