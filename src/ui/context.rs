//! UI 组合根。
//!
//! 所有 View 只接收 `&UiContext`，不再逐个传递主题、状态、服务——
//! 新增依赖时只改这里，不会让每个组件的签名跟着膨胀。
//!
//! 主题以 `Entity` 形式持有，组件按需 `read`，**不再每帧 clone 整个 AppTheme**。

use std::sync::Arc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, Entity, Hsla};

use crate::application::Services;
use crate::base::config::{Config, LyricsDisplayMode, LyricsMode};
use crate::ui::state::UiState;
use crate::ui::theme::{AppTheme, ControlStyle};

/// 一帧内需要的主题标量，`Copy` 且不含堆分配。
#[derive(Debug, Clone, Copy)]
pub struct ThemeTokens {
    pub font_scale: f32,
    pub is_dark: bool,
    pub row_height: f32,
    pub control_style: ControlStyle,
    pub list_background: Hsla,
    pub sidebar: Hsla,
    pub sidebar_border: Hsla,
    pub sidebar_foreground: Hsla,
    pub border: Hsla,
    pub muted_foreground: Hsla,
    pub status_bar: Hsla,
    pub status_bar_border: Hsla,
    pub accent: Hsla,
    pub accent_foreground: Hsla,
    pub primary: Hsla,
    pub danger: Hsla,
    pub foreground: Hsla,
    pub list: Hsla,
    pub hover: Hsla,
    pub surface: Hsla,
    pub background: Hsla,
    pub title_bar: Hsla,
    pub title_bar_border: Hsla,
    pub input_background: Hsla,
    /// 歌词显示模式（持久化在 Config，这里按帧转发给组件）。
    pub lyrics_mode: LyricsMode,
    /// 歌词内容显示（原文 / 双语 / 翻译）。
    pub lyrics_display_mode: LyricsDisplayMode,
    /// 歌词当前行 / 当前字颜色：配置了就用配置，否则回退主题 accent。
    pub lyric_active: Hsla,
    /// 歌词非当前行颜色：配置了就用配置，否则回退主题 muted_foreground。
    pub lyric_inactive: Hsla,
}

pub struct UiContext {
    pub services: Arc<Services>,
    pub config: Entity<Config>,
    pub theme: Entity<AppTheme>,
    pub ui: Entity<UiState>,
}

impl UiContext {
    pub fn new(
        services: Arc<Services>,
        config: Entity<Config>,
        theme: Entity<AppTheme>,
        ui: Entity<UiState>,
    ) -> Self {
        Self {
            services,
            config,
            theme,
            ui,
        }
    }

    pub fn tokens(&self, cx: &App) -> ThemeTokens {
        let theme = self.theme.read(cx);
        ThemeTokens {
            font_scale: theme.font_scale,
            is_dark: cx.theme().mode.is_dark(),
            row_height: theme.row_height,
            control_style: theme.control_style,
            list_background: cx.theme().colors.list,
            sidebar: cx.theme().sidebar,
            sidebar_border: cx.theme().sidebar_border,
            sidebar_foreground: cx.theme().sidebar_foreground,
            border: cx.theme().border,
            muted_foreground: cx.theme().muted_foreground,
            status_bar: cx.theme().status_bar,
            status_bar_border: cx.theme().status_bar_border,
            accent: cx.theme().tokens.accent.color,
            accent_foreground: cx.theme().tokens.accent_foreground.color,
            primary: cx.theme().primary,
            danger: cx.theme().danger,
            foreground: cx.theme().foreground,
            list: cx.theme().colors.list,
            hover: cx.theme().colors.list_hover,
            surface: cx.theme().colors.list,
            background: cx.theme().background,
            title_bar: cx.theme().title_bar,
            title_bar_border: cx.theme().title_bar_border,
            input_background: cx.theme().input_background(),
            lyrics_mode: self.config.read(cx).lyrics_mode,
            lyrics_display_mode: self.config.read(cx).lyrics_display_mode,
            lyric_active: resolve_lyric_color(
                self.config.read(cx).lyric_active_color.as_deref(),
                cx.theme().accent,
            ),
            lyric_inactive: resolve_lyric_color(
                self.config.read(cx).lyric_inactive_color.as_deref(),
                cx.theme().muted_foreground,
            ),
        }
    }
}

/// 解析 `#RRGGBB` / `RRGGBB`，失败或为空时回退到主题色。
///
/// 歌词配色允许用户自定义，但**永远有一个可用的兜底色**，
/// 所以解析失败不该报错，退回主题即可。
pub(crate) fn resolve_lyric_color(value: Option<&str>, fallback: Hsla) -> Hsla {
    let Some(text) = value else {
        return fallback;
    };
    let hex = text.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return fallback;
    }
    let Ok(rgb) = u32::from_str_radix(hex, 16) else {
        return fallback;
    };
    Hsla::from(gpui_kit::rgb(rgb))
}
