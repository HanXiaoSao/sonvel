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

type TabChangeCallback = Arc<dyn Fn(SettingsTab, &mut App) + 'static>;
type ThemeChangeCallback = Arc<dyn Fn(ThemeChoice, &mut App) + 'static>;
type LyricColorCallback = Arc<dyn Fn(Option<String>, &mut App) + 'static>;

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
    on_tab_change: impl Fn(SettingsTab, &mut App) + 'static,
    on_theme_change: impl Fn(ThemeChoice, &mut App) + 'static,
    on_select_dir: impl Fn(&mut App) + 'static,
    on_scan: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let text_size = px(13.0 * tokens.font_scale);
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
    let on_tab_change: TabChangeCallback = Arc::new(on_tab_change);
    let on_theme_change: ThemeChangeCallback = Arc::new(on_theme_change);

    let content = match selected_tab {
        SettingsTab::Library => div()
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
                    .text_size(text_size)
                    .text_color(tokens.foreground)
                    .child("音乐库"),
            )
            .child(
                div()
                    .text_size(px(12.0 * tokens.font_scale))
                    .text_color(tokens.muted_foreground)
                    .child(path_text),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("select-music-directory")
                            .label("选择文件夹")
                            .on_click(move |_, _, app| on_select_dir(app)),
                    )
                    .child(
                        Button::new("scan-music-directory")
                            .label(button_label)
                            .primary()
                            .disabled(is_scanning || library_path.is_none())
                            .on_click(move |_, _, app| on_scan(app)),
                    ),
            )
            .into_any_element(),
        SettingsTab::Appearance => {
            appearance_view(tokens, theme_choice, on_theme_change, lyric_colors)
        }
        SettingsTab::Hotkeys => hotkey_settings.into_any_element(),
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
                .child("设置"),
        )
        .child(
            div()
                .flex()
                .flex_1()
                .min_h(px(0.0))
                .gap_5()
                .child(settings_nav(tokens, selected_tab, on_tab_change))
                .child(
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

fn settings_nav(
    tokens: ThemeTokens,
    selected_tab: SettingsTab,
    on_tab_change: TabChangeCallback,
) -> impl IntoElement {
    let items = [
        (
            "settings-nav-library",
            "音乐库",
            SettingsTab::Library,
            SettingsTab::Library == selected_tab,
        ),
        (
            "settings-nav-appearance",
            "外观",
            SettingsTab::Appearance,
            SettingsTab::Appearance == selected_tab,
        ),
        (
            "settings-nav-hotkeys",
            "快捷键",
            SettingsTab::Hotkeys,
            SettingsTab::Hotkeys == selected_tab,
        ),
    ];

    let mut nav = div().w(px(168.0)).flex_none().flex().flex_col().gap_2();

    for (id, label, tab, selected) in items {
        let on_tab_change = Arc::clone(&on_tab_change);
        let mut item = div()
            .id(id)
            .w_full()
            .h(px(38.0))
            .px_3()
            .flex()
            .items_center()
            .rounded(control_radius(tokens.control_style))
            .border(px(1.0))
            .border_color(if selected {
                tokens.accent
            } else {
                tokens.border
            })
            .bg(if selected {
                tokens.accent.opacity(0.14)
            } else {
                tokens.surface
            })
            .text_size(px(13.0 * tokens.font_scale))
            .text_color(if selected {
                tokens.accent
            } else {
                tokens.foreground
            })
            .hover(move |style| {
                style.bg(if selected {
                    tokens.accent.opacity(0.18)
                } else {
                    tokens.hover
                })
            })
            .child(label);

        item = item.on_click(move |_, _, app| on_tab_change(tab, app));
        nav = nav.child(item);
    }

    nav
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
