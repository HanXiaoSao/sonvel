use gpui_kit::component::IconName;
use gpui_kit::{App, Entity, IntoElement, ParentElement, Styled, div, px};

use crate::ui::components::common::icon_button;
use crate::ui::components::now_playing::NowPlayingView;
use crate::ui::components::queue_panel::queue_panel;
use crate::ui::context::ThemeTokens;
use crate::ui::state::PanelKind;

#[allow(clippy::too_many_arguments)]
pub fn right_panel(
    cx: &App,
    tokens: &ThemeTokens,
    panel_kind: PanelKind,
    now_playing: Entity<NowPlayingView>,
    on_toggle_view: impl Fn(&mut App) + 'static,
    on_enter_fullscreen: impl Fn(&mut App) + 'static,
    on_close: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    match panel_kind {
        PanelKind::Hidden => div().w(px(0.0)).h_full().into_any_element(),
        PanelKind::NowPlaying => panel_shell(
            tokens,
            "正在播放",
            now_playing,
            true,
            on_toggle_view,
            on_enter_fullscreen,
            on_close,
        )
        .into_any_element(),
        PanelKind::Queue => panel_shell(
            tokens,
            "播放队列",
            queue_panel(cx, tokens),
            true,
            on_toggle_view,
            on_enter_fullscreen,
            on_close,
        )
        .into_any_element(),
    }
}

/// 面板外壳：宽度、边框与三段式头部只有一处定义。
fn panel_shell(
    tokens: &ThemeTokens,
    title: &'static str,
    body: impl IntoElement,
    show_fullscreen: bool,
    on_toggle_view: impl Fn(&mut App) + 'static,
    on_enter_fullscreen: impl Fn(&mut App) + 'static,
    on_close: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let text_size = px(13.0 * tokens.font_scale);
    let mut actions = div().w(px(76.0)).flex().justify_end().gap_1();
    if show_fullscreen {
        actions = actions.child(icon_button(
            "enter-immersive",
            IconName::Maximize,
            "进入全屏",
            on_enter_fullscreen,
        ));
    }
    actions = actions.child(icon_button(
        "close-right-panel",
        IconName::PanelRightClose,
        "收起右栏",
        on_close,
    ));

    div()
        .w(px(320.0))
        .h_full()
        .flex()
        .flex_col()
        .bg(tokens.background)
        .border_l(px(1.0))
        .border_color(tokens.border)
        .child(
            div()
                .h(px(40.0))
                .flex()
                .items_center()
                .px_2()
                .border_b(px(1.0))
                .border_color(tokens.border)
                .child(div().w(px(76.0)).flex().justify_start().child(icon_button(
                    "toggle-right-view",
                    IconName::LayoutDashboard,
                    "切换正在播放 / 播放队列",
                    on_toggle_view,
                )))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(text_size)
                        .text_color(tokens.foreground)
                        .text_center()
                        .child(title),
                )
                .child(actions),
        )
        .child(body)
}
