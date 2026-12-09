use std::path::Path;
use std::sync::Arc;

use gpui_kit::component::Disableable;
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::{
    App, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, div, px,
};

use crate::ui::components::hotkey_settings::HotkeySettings;
use crate::ui::context::ThemeTokens;
use crate::ui::theme::{ThemeChoice, control_radius};

pub use crate::ui::state::SettingsTab;

type ThemeChangeCallback = Arc<dyn Fn(ThemeChoice, &mut App) + 'static>;
type LyricColorCallback = Arc<dyn Fn(Option<String>, &mut App) + 'static>;
type ToggleCallback = Arc<dyn Fn(bool, &mut App) + 'static>;

/// 启动与关闭行为开关：三个布尔值 + 各自回调。
#[derive(Clone)]
pub struct BehaviorSettings {
    pub auto_scan: bool,
    pub launch_on_startup: bool,
    pub minimize_to_tray: bool,
    pub on_auto_scan: ToggleCallback,
    pub on_launch_on_startup: ToggleCallback,
    pub on_minimize_to_tray: ToggleCallback,
}

/// 歌词配色：当前值 + 两个回调（`None` 表示恢复跟随主题）。
#[derive(Clone)]
pub struct LyricColorSettings {
    pub active: Option<String>,
    pub inactive: Option<String>,
    pub on_active: LyricColorCallback,
    pub on_inactive: LyricColorCallback,
}

/// 预设色块：`None` = 跟随主题。
const LYRIC_COLOR_PRESETS: [(&str, Option<&str>); 6] = [
    ("跟随主题", None),
    ("白", Some("#FFFFFF")),
    ("蓝", Some("#4C9AFF")),
    ("绿", Some("#34D399")),
    ("粉", Some("#F472B6")),
    ("橙", Some("#F59E0B")),
];

#[allow(clippy::too_many_arguments)]
pub fn settings_view(
    tokens: &ThemeTokens,
    library_path: Option<&Path>,
    is_scanning: bool,
    selected_tab: SettingsTab,
    theme_choice: ThemeChoice,
    lyric_colors: LyricColorSettings,
    hotkey_settings: gpui_kit::Entity<HotkeySettings>,
    on_theme_change: impl Fn(ThemeChoice, &mut App) + 'static,
    behavior: BehaviorSettings,
    on_select_dir: impl Fn(&mut App) + 'static,
    on_scan: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let title_size = px(21.0 * tokens.font_scale);
    let path_text = library_path
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_else(|| "尚未选择音乐目录".to_owned());
    let button_label = if is_scanning {
        "扫描中..."
    } else {
        "扫描音乐目录"
    };
    let tokens = *tokens;
    let on_theme_change: ThemeChangeCallback = Arc::new(on_theme_change);

    let content = match selected_tab {
        SettingsTab::Library => div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(section_title(tokens, "音乐库"))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .rounded(control_radius(tokens.control_style))
                    .border(px(1.0))
                    .border_color(tokens.border)
                    .bg(tokens.surface)
                    .px_4()
                    .child(setting_row(
                        tokens,
                        "音乐目录",
                        path_text,
                        Button::new("select-music-directory")
                            .label("更改目录")
                            .on_click(move |_, _, app| on_select_dir(app)),
                    ))
                    .child(divider(tokens))
                    .child(setting_row(
                        tokens,
                        "启动时自动扫描",
                        "每次启动后在后台比对目录，新增与删除的曲目自动入库。",
                        toggle_switch(tokens, "toggle-auto-scan", behavior.auto_scan, {
                            let on_toggle = Arc::clone(&behavior.on_auto_scan);
                            move |value, app| on_toggle(value, app)
                        }),
                    ))
                    .child(divider(tokens))
                    .child(
                        div().flex().justify_end().py_3().child(
                            Button::new("scan-music-directory")
                                .label(button_label)
                                .primary()
                                .disabled(is_scanning || library_path.is_none())
                                .on_click(move |_, _, app| on_scan(app)),
                        ),
                    ),
            )
            .into_any_element(),
        SettingsTab::Appearance => {
            appearance_view(tokens, theme_choice, on_theme_change, lyric_colors).into_any_element()
        }
        SettingsTab::CloseToTray => div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(section_title(tokens, "启动与关闭"))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .rounded(control_radius(tokens.control_style))
                    .border(px(1.0))
                    .border_color(tokens.border)
                    .bg(tokens.surface)
                    .px_4()
                    .child(setting_row(
                        tokens,
                        "开机自动运行",
                        "写入当前用户的启动项，登录 Windows 后自动打开。",
                        toggle_switch(
                            tokens,
                            "toggle-launch-on-startup",
                            behavior.launch_on_startup,
                            {
                                let on_toggle = Arc::clone(&behavior.on_launch_on_startup);
                                move |value, app| on_toggle(value, app)
                            },
                        ),
                    ))
                    .child(divider(tokens))
                    .child(setting_row(
                        tokens,
                        "关闭主窗口时最小化到托盘",
                        "关闭后从托盘菜单恢复；当前实现为最小化窗口，进程不退出。",
                        toggle_switch(
                            tokens,
                            "toggle-minimize-to-tray",
                            behavior.minimize_to_tray,
                            {
                                let on_toggle = Arc::clone(&behavior.on_minimize_to_tray);
                                move |value, app| on_toggle(value, app)
                            },
                        ),
                    )),
            )
            .into_any_element(),
        SettingsTab::Hotkeys => hotkey_settings.into_any_element(),
        SettingsTab::About => div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(section_title(tokens, "关于 sonvel"))
            .child(about_view(tokens))
            .into_any_element(),
    };

    div()
        .flex_1()
        .h_full()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap_5()
        .bg(tokens.background)
        .p_6()
        .child(
            div()
                .text_size(title_size)
                .text_color(tokens.foreground)
                .child(selected_tab.label()),
        )
        .child(
            div().flex().flex_1().min_h(px(0.0)).child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .min_h(px(0.0))
                    .flex()
                    .flex_col()
                    .child(content),
            ),
        )
}

fn appearance_view(
    tokens: ThemeTokens,
    theme_choice: ThemeChoice,
    on_theme_change: ThemeChangeCallback,
    lyric_colors: LyricColorSettings,
) -> gpui_kit::AnyElement {
    let mut cards = div().flex().w_full().gap_3();

    for choice in ThemeChoice::ALL {
        let on_theme_change = Arc::clone(&on_theme_change);
        let selected = choice == theme_choice;
        cards = cards.child(theme_card(tokens, choice, selected, move |app| {
            on_theme_change(choice, app)
        }));
    }

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_4()
        .rounded(control_radius(tokens.control_style))
        .border(px(1.0))
        .border_color(tokens.border)
        .bg(tokens.surface)
        .p_4()
        .child(
            div()
                .text_size(px(13.0 * tokens.font_scale))
                .text_color(tokens.foreground)
                .child("外观"),
        )
        .child(
            div()
                .text_size(px(12.0 * tokens.font_scale))
                .text_color(tokens.muted_foreground)
                .child("选择界面主题，点击后立即生效并写入配置。"),
        )
        .child(cards)
        .child(lyrics_style_card(tokens, lyric_colors))
        .into_any_element()
}

/// 歌词样式：两组预设色块 + 「跟随主题」。
fn lyrics_style_card(tokens: ThemeTokens, colors: LyricColorSettings) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_3()
        .rounded(control_radius(tokens.control_style))
        .border(px(1.0))
        .border_color(tokens.border)
        .bg(tokens.surface)
        .p_4()
        .child(
            div()
                .text_size(px(13.0 * tokens.font_scale))
                .text_color(tokens.foreground)
                .child("歌词样式"),
        )
        .child(
            div()
                .text_size(px(12.0 * tokens.font_scale))
                .text_color(tokens.muted_foreground)
                .child("点击色块立即生效并写入配置；「跟随主题」会随深浅主题自动切换。"),
        )
        .child(color_row(
            tokens,
            "当前行 / 当前字",
            colors.active.clone(),
            Arc::clone(&colors.on_active),
        ))
        .child(color_row(
            tokens,
            "其他行文字",
            colors.inactive.clone(),
            Arc::clone(&colors.on_inactive),
        ))
}

fn color_row(
    tokens: ThemeTokens,
    label: &'static str,
    current: Option<String>,
    on_pick: LyricColorCallback,
) -> impl IntoElement {
    let swatches = LYRIC_COLOR_PRESETS.iter().map(move |(name, value)| {
        let selected = match (current.as_deref(), value) {
            (None, None) => true,
            (Some(left), Some(right)) => left.eq_ignore_ascii_case(right),
            _ => false,
        };
        let preset = value.map(str::to_owned);
        let background = match value {
            Some(hex) => crate::ui::context::resolve_lyric_color(Some(hex), tokens.accent),
            None => tokens.accent,
        };
        let on_pick = Arc::clone(&on_pick);
        div()
            .id(gpui_kit::SharedString::from(format!(
                "lyric-swatch-{label}-{name}"
            )))
            .size(px(22.0))
            .rounded_full()
            .border(px(if selected { 2.0 } else { 1.0 }))
            .border_color(if selected {
                tokens.foreground
            } else {
                tokens.border
            })
            .bg(background)
            .cursor_pointer()
            .hover(move |style| style.border_color(tokens.foreground.opacity(0.6)))
            .on_click(move |_, _, app| on_pick(preset.clone(), app))
    });

    div()
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(px(12.0 * tokens.font_scale))
                .text_color(tokens.foreground)
                .child(label),
        )
        .child(div().flex().items_center().gap_2().children(swatches))
}

fn theme_card(
    tokens: ThemeTokens,
    choice: ThemeChoice,
    selected: bool,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let border_color = if selected {
        tokens.accent
    } else {
        tokens.border
    };
    let background = if selected {
        tokens.accent.opacity(0.1)
    } else {
        tokens.background
    };
    let hover_background = if selected {
        tokens.accent.opacity(0.14)
    } else {
        tokens.hover
    };
    let title_color = if selected {
        tokens.accent
    } else {
        tokens.foreground
    };

    div()
        .id(choice.as_str())
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap_2()
        .p_4()
        .rounded(control_radius(tokens.control_style))
        .border(px(if selected { 2.0 } else { 1.0 }))
        .border_color(border_color)
        .bg(background)
        .hover(move |style| style.bg(hover_background))
        .on_click(move |_, _, app| on_click(app))
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(15.0 * tokens.font_scale))
                        .font_weight(FontWeight::BOLD)
                        .text_color(title_color)
                        .child(choice.label()),
                )
                .child(if selected {
                    div()
                        .text_size(px(11.0 * tokens.font_scale))
                        .text_color(tokens.accent)
                        .child("当前使用")
                } else {
                    div()
                }),
        )
        .child(
            div()
                .w_full()
                .text_size(px(12.0 * tokens.font_scale))
                .text_color(tokens.muted_foreground)
                .child(choice.description()),
        )
}

/// 「关于」分组。
fn about_view(tokens: ThemeTokens) -> impl IntoElement {
    let hint_size = px(12.0 * tokens.font_scale);

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_3()
        .rounded(control_radius(tokens.control_style))
        .border(px(1.0))
        .border_color(tokens.border)
        .bg(tokens.surface)
        .p_4()
        .child(
            div()
                .text_size(px(15.0 * tokens.font_scale))
                .text_color(tokens.foreground)
                .child("sonvel"),
        )
        .child(info_row(tokens, "版本", env!("CARGO_PKG_VERSION")))
        .child(info_row(tokens, "仓库", "github.com/HanXiaoSao/sonvel"))
        .child(info_row(tokens, "许可", "MIT License"))
        .child(info_row(tokens, "数据目录", "%LOCALAPPDATA%\\sonvel"))
        .child(
            div()
                .text_size(hint_size)
                .text_color(tokens.muted_foreground)
                .child("本地音乐播放器 · Rust + GPUI 原生渲染，不使用 WebView"),
        )
}

/// 「标签 —— 值」一行，设置页与关于页共用。
fn info_row(tokens: ThemeTokens, label: &'static str, value: &'static str) -> impl IntoElement {
    let text_size = px(13.0 * tokens.font_scale);

    div()
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(text_size)
                .text_color(tokens.muted_foreground)
                .child(label),
        )
        .child(
            div()
                .text_size(text_size)
                .text_color(tokens.foreground)
                .child(value),
        )
}

/// 分组标题：左侧 2px 主色竖条 + 粗体文字。
fn section_title(tokens: ThemeTokens, title: &'static str) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .w(px(2.0))
                .h(px(14.0))
                .rounded_full()
                .bg(tokens.accent),
        )
        .child(
            div()
                .text_size(px(14.0 * tokens.font_scale))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.foreground)
                .child(title),
        )
}

/// 设置项之间的极浅分割线。
fn divider(tokens: ThemeTokens) -> impl IntoElement {
    div().w_full().h(px(1.0)).bg(tokens.border.opacity(0.5))
}

/// 一行设置项：左侧「标题 + 说明」，右侧控件。
fn setting_row(
    tokens: ThemeTokens,
    title: &'static str,
    description: impl Into<gpui_kit::SharedString>,
    control: impl IntoElement,
) -> impl IntoElement {
    let description = description.into();
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .py_3()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .min_w(px(0.0))
                .child(
                    div()
                        .text_size(px(13.0 * tokens.font_scale))
                        .text_color(tokens.foreground)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(11.0 * tokens.font_scale))
                        .text_color(tokens.muted_foreground)
                        .child(description),
                ),
        )
        .child(div().flex_none().child(control))
}

/// 胶囊拨动开关：圆角轨道 + 圆形滑块，开=主色。
///
/// 没做位移动画：GPUI 的过渡要靠 `with_animation` 加状态机，本轮只保证
/// 状态与外观正确，动画等 UI 稳定后再补。
fn toggle_switch(
    tokens: ThemeTokens,
    id: &'static str,
    on: bool,
    on_toggle: impl Fn(bool, &mut App) + 'static,
) -> impl IntoElement {
    const TRACK_W: f32 = 36.0;
    const TRACK_H: f32 = 20.0;
    const KNOB: f32 = 16.0;
    let knob_left = if on { TRACK_W - KNOB - 2.0 } else { 2.0 };

    div()
        .id(id)
        .flex_none()
        .w(px(TRACK_W))
        .h(px(TRACK_H))
        .relative()
        .rounded_full()
        .bg(if on {
            tokens.accent
        } else {
            tokens.foreground.opacity(0.20)
        })
        .cursor_pointer()
        .on_click(move |_, _, app| on_toggle(!on, app))
        .child(
            div()
                .absolute()
                .top(px(2.0))
                .left(px(knob_left))
                .w(px(KNOB))
                .h(px(KNOB))
                .rounded_full()
                .bg(tokens.background),
        )
}
