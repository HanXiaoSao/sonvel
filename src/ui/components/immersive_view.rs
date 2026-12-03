//! 沉浸式全屏播放页。
//!
//! 作为 Root 的绝对定位覆盖层挂载在现有布局之上：三栏组件树不销毁，
//! 播放状态与已解码封面原样复用，切换只改变可见性。

use std::sync::Arc;

use gpui_kit::component::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::{
    App, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, Styled, Window,
    div, linear_color_stop, linear_gradient, px,
};

use crate::ui::components::now_playing::{TrackTextLayout, cover_art, track_info};
use crate::ui::context::ThemeTokens;
use crate::ui::state::NowPlayingState;

const IMMERSIVE_COVER_SIZE: f32 = 360.0;
const IMMERSIVE_INFO_WIDTH: f32 = 520.0;

pub struct ImmersiveView {
    state: Entity<NowPlayingState>,
    tokens: ThemeTokens,
    on_exit: Arc<dyn Fn(&mut App) + 'static>,
}

impl ImmersiveView {
    pub(crate) fn new(
        state: Entity<NowPlayingState>,
        tokens: ThemeTokens,
        on_exit: impl Fn(&mut App) + 'static,
    ) -> Self {
        Self {
            state,
            tokens,
            on_exit: Arc::new(on_exit),
        }
    }

    pub(crate) fn update_tokens(&mut self, tokens: ThemeTokens, cx: &mut Context<Self>) {
        let changed = self.tokens.font_scale != tokens.font_scale
            || self.tokens.background != tokens.background
            || self.tokens.surface != tokens.surface
            || self.tokens.border != tokens.border
            || self.tokens.foreground != tokens.foreground
            || self.tokens.muted_foreground != tokens.muted_foreground
            || self.tokens.accent != tokens.accent;
        if changed {
            self.tokens = tokens;
            cx.notify();
        }
    }
}

impl Render for ImmersiveView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        immersive_layout(&self.tokens, self.state.read(cx), &self.on_exit)
    }
}

fn immersive_layout(
    tokens: &ThemeTokens,
    state: &NowPlayingState,
    on_exit: &Arc<dyn Fn(&mut App) + 'static>,
) -> impl IntoElement {
    let exit = Arc::clone(on_exit);
    let exit_button = Button::new("exit-immersive")
        .icon(IconName::Minimize)
        .label("退出全屏")
        .ghost()
        .on_click(move |_, _, app| exit(app));

    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .occlude()
        .flex()
        .flex_col()
        .bg(linear_gradient(
            135.0,
            linear_color_stop(tokens.background, 0.0),
            linear_color_stop(tokens.surface, 1.0),
        ))
        .child(
            div()
                .h(px(64.0))
                .w_full()
                .flex()
                .flex_none()
                .items_center()
                .justify_between()
                .px_6()
                .border_b(px(1.0))
                .border_color(tokens.border)
                .child(exit_button)
                .child(
                    div()
                        .text_size(px(13.0 * tokens.font_scale))
                        .text_color(tokens.muted_foreground)
                        .child("沉浸式播放"),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .gap_10()
                .px_10()
                .py_6()
                .child(cover_art(tokens, state, IMMERSIVE_COVER_SIZE))
                .child(
                    div()
                        .w(px(IMMERSIVE_INFO_WIDTH))
                        .flex_none()
                        .flex()
                        .flex_col()
                        .justify_center()
                        .gap_6()
                        .child(track_info(
                            tokens,
                            state,
                            TrackTextLayout {
                                max_width: IMMERSIVE_INFO_WIDTH,
                                title_size: 34.0,
                                artist_size: 17.0,
                                album_size: 13.0,
                                centered: false,
                            },
                        ))
                        .child(lyrics_placeholder(tokens)),
                ),
        )
}

fn lyrics_placeholder(tokens: &ThemeTokens) -> impl IntoElement {
    div()
        .w_full()
        .h(px(180.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(16.0))
        .border(px(1.0))
        .border_color(tokens.border)
        .bg(tokens.surface.opacity(0.6))
        .child(
            div()
                .text_size(px(13.0 * tokens.font_scale))
                .text_color(tokens.muted_foreground)
                .child("歌词功能开发中"),
        )
}
