use gpui_kit::{
    Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div, px, relative,
};

use crate::ui::context::ThemeTokens;

pub(crate) struct ProgressBarState {
    value: f64,
    is_dragging: bool,
}

impl ProgressBarState {
    pub(crate) fn new() -> Self {
        Self {
            value: 0.0,
            is_dragging: false,
        }
    }

    pub(crate) fn render(&self, tokens: &ThemeTokens) -> impl IntoElement {
        let value = self.value.clamp(0.0, 1.0) as f32;
        let thumb_size = if self.is_dragging { 14.0 } else { 10.0 };

        div()
            .relative()
            .w_full()
            .h(px(14.0))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(5.0))
                    .h(px(4.0))
                    .rounded_full()
                    .bg(tokens.border),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(5.0))
                    .w(relative(value))
                    .h(px(4.0))
                    .rounded_full()
                    .bg(tokens.primary),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(relative(value))
                    .ml(px(-thumb_size / 2.0))
                    .size(px(thumb_size))
                    .rounded_full()
                    .bg(tokens.foreground),
            )
    }
}

// Keeps progress-state subscriptions in a small view while carrying copyable theme tokens.
pub(crate) struct ProgressBarView {
    state: Entity<ProgressBarState>,
    tokens: ThemeTokens,
}

impl ProgressBarView {
    pub(crate) fn new(state: Entity<ProgressBarState>, tokens: ThemeTokens) -> Self {
        Self { state, tokens }
    }
}

impl Render for ProgressBarView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.state.read(cx).render(&self.tokens)
    }
}
