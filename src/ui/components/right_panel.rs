use gpui_kit::assets::IconName;
use gpui_kit::{App, Entity, IntoElement, ParentElement, Styled, div, px};

use crate::ui::components::common::{IconButtonSpec, icon_button};
use crate::ui::components::now_playing::NowPlayingView;
use crate::ui::components::queue_panel::{QueueData, queue_panel};
use crate::ui::context::ThemeTokens;
use crate::ui::icons;
use crate::ui::state::PanelKind;

/// 右侧面板。
///
/// 「收起」与「切换视图」的入口统一在窗口标题栏 / 顶栏，面板头部不再重复提供，
/// 避免同一个动作出现两个按钮（旧版本头部同时有 `[视图]` 与 `[收起]`）。
pub fn right_panel(
    tokens: &ThemeTokens,
    panel_kind: PanelKind,
    now_playing: Entity<NowPlayingView>,
    queue: QueueData,
    on_enter_fullscreen: impl Fn(&mut App) + 'static,
    on_toggle_view: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let toggle_label = match panel_kind {
        PanelKind::Queue => "切换到正在播放",
        _ => "切换到播放队列",
    };
    // 图标显示「将要切到的视图」，避免和当前状态混淆。
    let toggle_icon = match panel_kind {
        PanelKind::Queue => icons::MUSIC,
        _ => icons::QUEUE,
    };

    match panel_kind {
        PanelKind::Hidden => div().w(px(0.0)).h_full().into_any_element(),
        PanelKind::NowPlaying => panel_shell(
            tokens,
            "正在播放",
            now_playing.into_any_element(),
            toggle_icon,
            toggle_label,
            on_enter_fullscreen,
            on_toggle_view,
        )
        .into_any_element(),
        PanelKind::Queue => panel_shell(
            tokens,
            "播放队列",
            queue_panel(tokens, queue),
            toggle_icon,
            toggle_label,
            on_enter_fullscreen,
            on_toggle_view,
        )
        .into_any_element(),
    }
}

/// 面板外壳：宽度、边框与三段式头部只有一处定义。
fn panel_shell(
    tokens: &ThemeTokens,
    title: &'static str,
    body: impl IntoElement,
    toggle_icon: &'static [u8],
    toggle_label: &'static str,
    on_enter_fullscreen: impl Fn(&mut App) + 'static,
    on_toggle_view: impl Fn(&mut App) + 'static,
) -> gpui_kit::AnyElement {
    let text_size = px(13.0 * tokens.font_scale);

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
                // 与曲目列表表头同高，横向分隔线才能连成一条。
                .h(px(tokens.row_height))
                .flex()
                .items_center()
                .px_2()
                .border_b(px(1.0))
                .border_color(tokens.border)
                .child(
                    div().w(px(64.0)).flex().justify_start().child(icon_button(
                        tokens,
                        IconButtonSpec::new("enter-immersive", IconName::Maximize, "沉浸式全屏")
                            .hit_size(26.0)
                            .icon_size(14.0),
                        move |_, app| on_enter_fullscreen(app),
                    )),
                )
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
                .child(
                    div().w(px(64.0)).flex().justify_end().child(icon_button(
                        tokens,
                        IconButtonSpec::new_data(
                            "toggle-right-panel-view",
                            toggle_icon,
                            toggle_label,
                        )
                        .hit_size(26.0)
                        .icon_size(14.0),
                        move |_, app| on_toggle_view(app),
                    )),
                ),
        )
        .child(body)
        .into_any_element()
}
