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
use crate::base::config::Config;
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
    /// 窗口四周的内侧柔和暗边颜色（由背景色压暗得到，随主题变化）。
    pub shadow: Hsla,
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
        let background = cx.theme().background;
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
            background,
            title_bar: cx.theme().title_bar,
            title_bar_border: cx.theme().title_bar_border,
            input_background: cx.theme().input_background(),
            // 阴影 = 背景压暗，深色主题下自然趋近纯黑，浅色主题下是低调的灰。
            shadow: Hsla {
                l: (background.l * 0.55).max(0.0),
                a: 0.30,
                ..background
            },
        }
    }
}
