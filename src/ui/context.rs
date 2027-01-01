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
    /// 曲库列表行高（暖色原型 58px）；队列等紧凑列表仍用 `row_height`。
    pub list_row_height: f32,
    pub control_style: ControlStyle,
    pub sidebar: Hsla,
    pub sidebar_border: Hsla,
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
    pub input_background: Hsla,
    /// 歌词显示模式（持久化在 Config，这里按帧转发给组件）。
    pub lyrics_mode: LyricsMode,
    /// 歌词内容显示（原文 / 双语 / 翻译）。
    pub lyrics_display_mode: LyricsDisplayMode,
    /// 歌词当前行 / 当前字颜色：配置了就用配置，否则回退主题 accent。
    pub lyric_active: Hsla,
    /// 歌词非当前行颜色：配置了就用配置，否则回退主题 muted_foreground。
    pub lyric_inactive: Hsla,
    /// 设计稿调色板。新组件应优先用它，而不是上面那些历史字段。
    pub palette: Palette,
    /// 等宽字体族，用于时间码、数字与统计数值。
    ///
    /// 用 `Option<&'static str>` 而不是 `SharedString`：`ThemeTokens` 必须是
    /// `Copy`（组件按值传递、每帧重建），而 `SharedString` 带引用计数不是 `Copy`。
    /// 等宽字体名来自固定的候选清单，生命周期够用。
    pub font_mono: Option<&'static str>,
    /// 英文衬线展示字体族，用于页头「中文主标题 + 英文斜体副标题」。
    ///
    /// 与 `font_mono` 同样来自静态候选清单；探测不到时为 `None`。
    pub font_serif: Option<&'static str>,
}

impl ThemeTokens {
    /// 按设计稿字阶取字号，并应用用户的字体缩放。
    ///
    /// 组件统一走这几个方法，不要在调用点写 `px(13.0 * tokens.font_scale)`：
    /// 手写数字既容易漏乘 `font_scale`（缩放设置对那块不生效），
    /// 也会让同一个界面出现 12/13/14 混排。
    fn scaled(&self, base: f32) -> gpui_kit::Pixels {
        crate::ui::theme::type_size(base, self.font_scale)
    }

    /// Display 28：页面主标题。
    pub fn font_display(&self) -> gpui_kit::Pixels {
        self.scaled(crate::ui::theme::type_scale::DISPLAY)
    }

    /// H1 22：详情页标题。
    pub fn font_h1(&self) -> gpui_kit::Pixels {
        self.scaled(crate::ui::theme::type_scale::H1)
    }

    /// H2 17：区块标题。
    pub fn font_h2(&self) -> gpui_kit::Pixels {
        self.scaled(crate::ui::theme::type_scale::H2)
    }

    /// H3 15：卡片标题。
    pub fn font_h3(&self) -> gpui_kit::Pixels {
        self.scaled(crate::ui::theme::type_scale::H3)
    }

    /// Body 14：正文。
    pub fn font_body(&self) -> gpui_kit::Pixels {
        self.scaled(crate::ui::theme::type_scale::BODY)
    }

    /// Small 13：列表主文本、导航项。
    pub fn font_small(&self) -> gpui_kit::Pixels {
        self.scaled(crate::ui::theme::type_scale::SMALL)
    }

    /// Caption 12：辅助说明。
    pub fn font_caption(&self) -> gpui_kit::Pixels {
        self.scaled(crate::ui::theme::type_scale::CAPTION)
    }

    /// Micro 11：分组标签、序号、徽章。
    pub fn font_micro(&self) -> gpui_kit::Pixels {
        self.scaled(crate::ui::theme::type_scale::MICRO)
    }

    /// Badge 8.5：音质徽章、菜单分组标题。
    pub fn font_badge(&self) -> gpui_kit::Pixels {
        self.scaled(crate::ui::theme::type_scale::BADGE)
    }

    /// 页面主标题 34：音乐库页头（原型 `.home-title` 34/650）。
    pub fn font_page_title(&self) -> gpui_kit::Pixels {
        self.scaled(crate::ui::theme::type_scale::PAGE_TITLE)
    }

    /// 页头英文衬线副标题 45（原型 `.home-title .serif` 45/400）。
    pub fn font_page_serif(&self) -> gpui_kit::Pixels {
        self.scaled(crate::ui::theme::type_scale::PAGE_SERIF)
    }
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
        let is_dark = cx.theme().mode.is_dark();
        // 配色以暖色设计稿 `AppUI/sonvel-warm.html` 的令牌表为准，
        // 而不是 gpui-kit 的默认主题：暖黑 / 米白底色 + 橄榄绿强调色，
        // 中性色承担 90% 界面，强调色只用于当前播放 / 选中 / 主操作 / 焦点环。
        // 这里统一从 `palette` 取值，避免各组件再去 `cx.theme()` 里捞色。
        let palette = Palette::for_mode(is_dark);
        ThemeTokens {
            font_scale: theme.font_scale,
            is_dark,
            row_height: theme.row_height,
            list_row_height: theme.list_row_height,
            control_style: theme.control_style,
            sidebar: palette.bg_sunken,
            sidebar_border: palette.line_soft,
            border: palette.border,
            muted_foreground: palette.text_2,
            status_bar: palette.bg,
            status_bar_border: palette.border,
            accent: palette.accent,
            accent_foreground: palette.accent_fg,
            primary: palette.accent,
            danger: palette.danger,
            foreground: palette.text,
            list: palette.bg,
            hover: palette.surface_hover,
            surface: palette.surface,
            background: palette.bg,
            input_background: palette.field,
            lyrics_mode: self.config.read(cx).lyrics_mode,
            lyrics_display_mode: self.config.read(cx).lyrics_display_mode,
            lyric_active: resolve_lyric_color(
                self.config.read(cx).lyric_active_color.as_deref(),
                palette.accent,
            ),
            lyric_inactive: resolve_lyric_color(
                self.config.read(cx).lyric_inactive_color.as_deref(),
                palette.text_3,
            ),
            palette,
            font_mono: crate::ui::theme::mono_font_family(),
            font_serif: crate::ui::theme::serif_font_family(),
        }
    }
}

/// 设计稿的完整调色板。
///
/// 直接对应 `music-player-ui` 的 `:root[data-theme]` 变量表。
/// 之所以单独建一个结构而不是继续用 `ThemeTokens` 的零散字段：
/// 设计稿新增了不少语义色（text-2 / surface-2 / accent-soft 等），
/// 逐个往 `ThemeTokens` 里加会让它膨胀成第二个主题系统。
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    /// 页面底色。
    pub bg: Hsla,
    /// 下沉区域 / 左侧导航底色（设计稿 `--nav`）。
    pub bg_sunken: Hsla,
    /// 顶栏 / 播放条底色（设计稿 `--top`）。
    pub top: Hsla,
    /// 卡片 / 面板底色。
    pub surface: Hsla,
    /// 次级面板（选中行、分组头）。
    pub surface_2: Hsla,
    /// 三级面板（输入框内嵌、标签）。
    pub surface_3: Hsla,
    /// 悬停叠加层。
    pub surface_hover: Hsla,
    /// 输入框 / 搜索框底色（设计稿 `--field`）。
    pub field: Hsla,
    pub border: Hsla,
    /// 轻分隔线（设计稿 `--line-soft`），用于侧栏、顶栏边界等弱分隔。
    pub line_soft: Hsla,
    /// 强调边框（描边按钮、键帽）。设计稿令牌 `border-strong`。
    pub border_strong: Hsla,
    /// 主文字。
    pub text: Hsla,
    /// 次级文字（艺人、专辑）。
    pub text_2: Hsla,
    /// 三级文字（序号、说明）。
    pub text_3: Hsla,
    /// 四级文字（禁用）。
    pub text_4: Hsla,
    /// 强调色：当前播放 / 选中 / 主操作 / 焦点环。
    pub accent: Hsla,
    /// 强调色上的前景色。
    pub accent_fg: Hsla,
    /// 强调色的低透明度填充（选中行底色）。
    pub accent_soft: Hsla,
    /// 强调色描边（搜索框聚焦、选中项描边）。
    pub accent_line: Hsla,
    /// 危险操作（删除）。
    pub danger: Hsla,
    /// 危险操作实心按钮上的文字色。
    pub danger_fg: Hsla,
    /// 浅色歌单主题色块上的图标/文字色。
    pub tone_ink: Hsla,
    /// 语义色：喜欢 / 强调（珊瑚）。
    pub coral: Hsla,
    /// 语义色：Hi-Res 蓝。
    pub blue: Hsla,
    /// 语义色：无损金。
    pub gold: Hsla,
    /// 语义色：进阶紫。
    pub violet: Hsla,
}

impl Palette {
    /// 按明暗取调色板（AppUI v1：深色 Ink / 浅色 Paper）。
    pub fn for_mode(is_dark: bool) -> Self {
        if is_dark {
            Self {
                bg: hex(0x0B0C10FF),
                bg_sunken: hex(0x0F1116FF),
                top: hex(0x0B0C10FF),
                surface: hex(0x14161CFF),
                surface_2: hex(0x1A1D25FF),
                surface_3: hex(0x232733FF),
                surface_hover: hex(0xFFFFFF0E),
                field: hex(0x14161CFF),
                border: hex(0xFFFFFF13),
                line_soft: hex(0xFFFFFF0B),
                border_strong: hex(0xFFFFFF21),
                text: hex(0xF3F5F8FF),
                text_2: hex(0xAAB2C0FF),
                text_3: hex(0x747D8DFF),
                text_4: hex(0x5E6674FF),
                accent: hex(0xD6F26BFF),
                accent_fg: hex(0x13180AFF),
                accent_soft: hex(0xD6F26B1D),
                accent_line: hex(0xD6F26B73),
                danger: hex(0xFF6B6BFF),
                danger_fg: hex(0x1A0808FF),
                tone_ink: hex(0x13180AFF),
                coral: hex(0xFF8E6EFF),
                blue: hex(0x7DB7FFFF),
                gold: hex(0xF2C879FF),
                violet: hex(0xB79CFFFF),
            }
        } else {
            Self {
                bg: hex(0xF3F4F7FF),
                bg_sunken: hex(0xECEEF2FF),
                top: hex(0xF3F4F7FF),
                surface: hex(0xFFFFFFFF),
                surface_2: hex(0xF1F3F7FF),
                surface_3: hex(0xE4E7EEFF),
                surface_hover: hex(0x0F121A0E),
                field: hex(0xF1F3F7FF),
                border: hex(0x0F121A17),
                line_soft: hex(0x0F121A0E),
                border_strong: hex(0x0F121A29),
                text: hex(0x14161CFF),
                text_2: hex(0x4F5766FF),
                text_3: hex(0x7A8292FF),
                text_4: hex(0x8F97A6FF),
                accent: hex(0x5F8F0FFF),
                accent_fg: hex(0xFFFFFFFF),
                accent_soft: hex(0x5F8F0F1F),
                accent_line: hex(0x5F8F0F80),
                danger: hex(0xD64545FF),
                danger_fg: hex(0xFFFFFFFF),
                tone_ink: hex(0x14161CFF),
                coral: hex(0xD85B3EFF),
                blue: hex(0x2F6FBFFF),
                gold: hex(0xA8741AFF),
                violet: hex(0x7152C7FF),
            }
        }
    }
}

/// `0xRRGGBBAA` → `Hsla`。
///
/// 统一按 RGBA 解析，不透明色把末位写成 `FF` 即可。这样调色板里
/// 半透明叠层（hover / accent-soft）与实色共用同一种写法，不会出现
/// 「哪些是 6 位、哪些是 8 位」的歧义。
fn hex(value: u32) -> Hsla {
    Hsla::from(gpui_kit::rgba(value))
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
