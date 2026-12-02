use std::path::Path;

use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::Disableable;
use gpui_kit::{App, IntoElement, ParentElement, Styled, div, px};

use crate::ui::context::ThemeTokens;
use crate::ui::theme::control_radius;

pub fn settings_view(
    tokens: &ThemeTokens,
    library_path: Option<&Path>,
    is_scanning: bool,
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
                ),
        )
}
