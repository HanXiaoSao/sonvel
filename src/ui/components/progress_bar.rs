use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::{
    App, Context, DispatchPhase, Entity, InteractiveElement, IntoElement, MouseButton,
    MouseMoveEvent, MouseUpEvent, ParentElement, Render, Styled, Window, canvas, div, px, relative,
};

use crate::ui::context::ThemeTokens;

pub(crate) struct ProgressBarState {
    value: f64,
    is_dragging: bool,
    total: Duration,
    next_seek_id: u64,
    pending_seek: Option<(u64, f64)>,
}

impl ProgressBarState {
    pub(crate) fn new() -> Self {
        Self {
            value: 0.0,
            is_dragging: false,
            total: Duration::ZERO,
            next_seek_id: 0,
            pending_seek: None,
        }
    }

    pub(crate) fn set_position(
        &mut self,
        position: Duration,
        total: Duration,
        cx: &mut Context<Self>,
    ) {
        self.total = total;
        if self.is_interaction_locked() {
            return;
        }
        let value = if total.is_zero() {
            0.0
        } else {
            (position.as_secs_f64() / total.as_secs_f64()).clamp(0.0, 1.0)
        };
        if (self.value - value).abs() > f64::EPSILON {
            self.value = value;
            cx.notify();
        }
    }

    pub(crate) fn reset_position(&mut self, total: Duration, cx: &mut Context<Self>) {
        let changed = self.is_interaction_locked() || self.value != 0.0;
        self.is_dragging = false;
        self.pending_seek = None;
        self.total = total;
        self.value = 0.0;
        if changed {
            cx.notify();
        }
    }

    fn preview_position(&mut self, value: f64, cx: &mut Context<Self>) {
        if self.pending_seek.is_some() {
            return;
        }
        if !self.is_dragging {
            self.is_dragging = true;
        }
        let value = value.clamp(0.0, 1.0);
        if (self.value - value).abs() > f64::EPSILON {
            self.value = value;
            cx.notify();
        }
    }

    fn finish_drag(&mut self, value: f64, cx: &mut Context<Self>) -> Option<(Duration, u64)> {
        if !self.is_dragging {
            return None;
        }
        let value = value.clamp(0.0, 1.0);
        let position = Duration::from_secs_f64(self.total.as_secs_f64() * value);
        Some((position, self.begin_seek(position, cx)))
    }

    pub(crate) fn begin_seek(&mut self, position: Duration, cx: &mut Context<Self>) -> u64 {
        self.next_seek_id = self.next_seek_id.wrapping_add(1);
        if self.next_seek_id == 0 {
            self.next_seek_id = 1;
        }
        let previous_value = self.value;
        self.is_dragging = false;
        self.value = if self.total.is_zero() {
            0.0
        } else {
            (position.as_secs_f64() / self.total.as_secs_f64()).clamp(0.0, 1.0)
        };
        self.pending_seek = Some((self.next_seek_id, previous_value));
        cx.notify();
        self.next_seek_id
    }

    pub(crate) fn complete_seek(
        &mut self,
        request_id: u64,
        position: Duration,
        succeeded: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.apply_seek_completion(request_id, position, succeeded) {
            cx.notify();
            true
        } else {
            false
        }
    }

    fn apply_seek_completion(
        &mut self,
        request_id: u64,
        position: Duration,
        succeeded: bool,
    ) -> bool {
        let Some((pending_id, previous_value)) = self.pending_seek else {
            return false;
        };
        if pending_id != request_id {
            return false;
        }
        self.pending_seek = None;
        self.value = if !succeeded {
            previous_value
        } else if self.total.is_zero() {
            0.0
        } else {
            (position.as_secs_f64() / self.total.as_secs_f64()).clamp(0.0, 1.0)
        };
        true
    }

    pub(crate) fn cancel_seek(&mut self, request_id: u64, cx: &mut Context<Self>) -> bool {
        self.complete_seek(request_id, Duration::ZERO, false, cx)
    }

    pub(crate) fn is_interaction_locked(&self) -> bool {
        self.is_dragging || self.pending_seek.is_some()
    }

    fn is_dragging(&self) -> bool {
        self.is_dragging
    }

    pub(crate) fn render(&self, tokens: &ThemeTokens) -> gpui_kit::Div {
        let value = self.value.clamp(0.0, 1.0) as f32;
        let thumb_size = if self.is_dragging { 16.0 } else { 12.0 };

        div()
            .relative()
            .w_full()
            .h(px(24.0))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(9.0))
                    .h(px(6.0))
                    .rounded_full()
                    .bg(tokens.border),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(9.0))
                    .w(relative(value))
                    .h(px(6.0))
                    .rounded_full()
                    .bg(tokens.accent),
            )
            .child(
                div()
                    .absolute()
                    .top(px(12.0 - thumb_size / 2.0))
                    .left(relative(value))
                    .ml(px(-thumb_size / 2.0))
                    .size(px(thumb_size))
                    .rounded_full()
                    .bg(tokens.accent),
            )
    }
}

// Keeps progress-state subscriptions in a small view while carrying copyable theme tokens.
type SeekCallback = std::sync::Arc<dyn Fn(Duration, u64, &mut App) + 'static>;

pub(crate) struct ProgressBarView {
    state: Entity<ProgressBarState>,
    tokens: ThemeTokens,
    on_seek: SeekCallback,
}

impl ProgressBarView {
    pub(crate) fn new(
        state: Entity<ProgressBarState>,
        tokens: ThemeTokens,
        on_seek: impl Fn(Duration, u64, &mut App) + 'static,
    ) -> Self {
        Self {
            state,
            tokens,
            on_seek: std::sync::Arc::new(on_seek),
        }
    }

    pub(crate) fn update_tokens(&mut self, tokens: ThemeTokens, cx: &mut Context<Self>) {
        let changed = self.tokens.border != tokens.border || self.tokens.accent != tokens.accent;
        if changed {
            self.tokens = tokens;
            cx.notify();
        }
    }
}

impl Render for ProgressBarView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.clone();
        let on_seek = std::sync::Arc::clone(&self.on_seek);
        let element = self.state.read(cx).render(&self.tokens);
        let mouse_bounds = Rc::new(Cell::new((0.0, 1.0)));
        let prepaint_bounds = Rc::clone(&mouse_bounds);
        let paint_bounds = Rc::clone(&mouse_bounds);
        let move_state = state.clone();
        let release_state = state.clone();
        let release_on_seek = std::sync::Arc::clone(&on_seek);
        let global_mouse_events = canvas(
            move |bounds, _, _| {
                prepaint_bounds.set((bounds.origin.x.as_f32(), bounds.size.width.as_f32()));
            },
            move |_, _, window, _| {
                let (bar_left, bar_width) = paint_bounds.get();
                let state = move_state.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, app| {
                    if phase != DispatchPhase::Capture
                        || !event.dragging()
                        || !state.read(app).is_dragging()
                    {
                        return;
                    }
                    let fraction =
                        position_fraction(event.position.x.as_f32(), bar_left, bar_width);
                    state.update(app, |progress, cx| progress.preview_position(fraction, cx));
                });

                let state = release_state.clone();
                let on_seek = std::sync::Arc::clone(&release_on_seek);
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, app| {
                    if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                        return;
                    }
                    let fraction =
                        position_fraction(event.position.x.as_f32(), bar_left, bar_width);
                    let position =
                        state.update(app, |progress, cx| progress.finish_drag(fraction, cx));
                    if let Some((position, request_id)) = position {
                        on_seek(position, request_id, app);
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        element
            .child(global_mouse_events)
            .id("player-progress")
            .on_mouse_down(MouseButton::Left, {
                let state = state;
                move |event, _, app| {
                    let (bar_left, bar_width) = mouse_bounds.get();
                    let fraction =
                        position_fraction(event.position.x.as_f32(), bar_left, bar_width);
                    state.update(app, |progress, cx| progress.preview_position(fraction, cx));
                }
            })
    }
}

fn position_fraction(mouse_x: f32, bar_left: f32, bar_width: f32) -> f64 {
    let track_start = 12.0;
    let track_width = (bar_width - 24.0).max(1.0);
    (f64::from(mouse_x - bar_left - track_start) / f64::from(track_width)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::ProgressBarState;
    use std::time::Duration;

    #[test]
    fn stale_seek_acknowledgement_does_not_unlock_newer_seek() {
        let mut state = ProgressBarState::new();
        state.total = Duration::from_secs(60);
        state.pending_seek = Some((2, 0.1));

        assert!(!state.apply_seek_completion(1, Duration::from_secs(20), true));
        assert!(state.is_interaction_locked());

        assert!(state.apply_seek_completion(2, Duration::from_secs(30), true));
        assert!(!state.is_interaction_locked());
        assert!((state.value - 0.5).abs() < f64::EPSILON);
    }
}
