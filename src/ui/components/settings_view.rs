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

#[allow(clippy::too_many_arguments)]
pub fn settings_view(
    tokens: &ThemeTokens,
    library_path: Option<&Path>,
    is_scanning: bool,
    selected_tab: SettingsTab,
    theme_choice: ThemeChoice,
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
        SettingsTab::Appearance => appearance_view(tokens, theme_choice, on_theme_change),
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
        .into_any_element()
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
