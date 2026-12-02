use gpui_kit::{App, IntoElement, ParentElement, Styled, div, px};

use crate::ui::components::common::panel_header;
use crate::ui::components::now_playing::now_playing;
use crate::ui::components::queue_panel::queue_panel;
use crate::ui::context::ThemeTokens;
use crate::ui::state::PanelKind;

pub fn right_panel(
    cx: &App,
    tokens: &ThemeTokens,
    panel_kind: PanelKind,
    on_hide: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    match panel_kind {
        PanelKind::Hidden => div().w(px(0.0)).h_full().into_any_element(),
        PanelKind::NowPlaying => {
            panel_shell(cx, tokens, "正在播放", now_playing(cx, tokens), on_hide)
                .into_any_element()
        }
        PanelKind::Queue => {
            panel_shell(cx, tokens, "播放队列", queue_panel(cx, tokens), on_hide)
                .into_any_element()
        }
    }
}

/// 面板外壳：宽度、边框、头部收起按钮只有一处定义。
fn panel_shell(
    cx: &App,
    tokens: &ThemeTokens,
    title: &'static str,
    body: impl IntoElement,
    on_close: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .w(px(320.0))
        .h_full()
        .flex()
        .flex_col()
        .bg(tokens.background)
        .border_l(px(1.0))
        .border_color(tokens.border)
        .child(panel_header(cx, tokens, title, on_close))
        .child(body)
}
