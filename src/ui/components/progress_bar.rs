use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, DispatchPhase, Entity, InteractiveElement, IntoElement, MouseButton,
    MouseMoveEvent, MouseUpEvent, ParentElement, Render, StatefulInteractiveElement, Styled,
    Window, canvas, div, px, relative,
};

use crate::ui::context::ThemeTokens;
use crate::ui::format::format_time;

pub(crate) struct ProgressBarState {
    value: f64,
    is_dragging: bool,
    /// 鼠标是否停在进度层上；决定轨道从细线展开成可拖动的进度条。
    is_hovered: bool,
    /// 鼠标在轨道上的相对位置，用于悬浮气泡显示时间。
    hover_fraction: Option<f32>,
    total: Duration,
    next_seek_id: u64,
    pending_seek: Option<(u64, f64)>,
}

impl ProgressBarState {
    pub(crate) fn new() -> Self {
        Self {
            value: 0.0,
            is_dragging: false,
            is_hovered: false,
            hover_fraction: None,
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

    #[cfg(test)]
    pub(crate) fn test_begin_seek(&mut self, position: Duration) -> u64 {
        self.prepare_seek(position)
    }

    #[cfg(test)]
    pub(crate) fn value_for_test(&self) -> f64 {
        self.value
    }

    fn prepare_seek(&mut self, position: Duration) -> u64 {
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
        self.next_seek_id
    }

    pub(crate) fn begin_seek(&mut self, position: Duration, cx: &mut Context<Self>) -> u64 {
        let request_id = self.prepare_seek(position);
        cx.notify();
        request_id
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

    pub(crate) fn set_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if self.is_hovered != hovered {
            self.is_hovered = hovered;
            if !hovered {
                self.hover_fraction = None;
            }
            cx.notify();
        }
    }

    pub(crate) fn set_hover_fraction(&mut self, fraction: f32, cx: &mut Context<Self>) {
        if self.hover_fraction != Some(fraction) {
            self.hover_fraction = Some(fraction);
            cx.notify();
        }
    }

    /// 绘制进度条（AppUI v1：居中 3px 轨道 + accent 填充，悬停/拖动时显滑块）。
    ///
    /// 高度固定 20px，轨道垂直居中，可直接放入播放底栏中栏；时间气泡在
    /// 上方浮出，不改变布局。
    pub(crate) fn render(&self, tokens: &ThemeTokens) -> gpui_kit::Div {
        let value = self.value.clamp(0.0, 1.0) as f32;
        let expanded = self.is_hovered || self.is_dragging;
        const HEIGHT: f32 = 20.0;
        let track_height = if expanded { 4.0 } else { 3.0 };
        let thumb_size = 11.0;
        let track_top = (HEIGHT - track_height) / 2.0;
        let track_color = tokens.palette.border_strong;

        let mut bar = div()
            .relative()
            .w_full()
            .h(px(HEIGHT))
            .child(
                div()
                    .absolute()
                    .top(px(track_top))
                    .left_0()
                    .right_0()
                    .h(px(track_height))
                    .rounded_full()
                    .bg(track_color),
            )
            .child(
                div()
                    .absolute()
                    .top(px(track_top))
                    .left_0()
                    .w(relative(value))
                    .h(px(track_height))
                    .rounded_full()
                    .bg(tokens.progress),
            );

        if expanded {
            let fraction = self.hover_fraction.unwrap_or(value);
            bar = bar
                .child(
                    div()
                        .absolute()
                        .top(px((HEIGHT - thumb_size) / 2.0))
                        .left(relative(value))
                        .ml(px(-thumb_size / 2.0))
                        .size(px(thumb_size))
                        .rounded_full()
                        .bg(tokens.palette.text),
                )
                .child(time_bubble(tokens, fraction, self.total));
        }
        bar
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
        let changed = self.tokens.border != tokens.border
            || self.tokens.accent != tokens.accent
            || self.tokens.progress != tokens.progress;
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
        let hover_state = self.state.clone();
        let hover_state_move = self.state.clone();
        let move_bounds = Rc::clone(&mouse_bounds);
        element
            .child(global_mouse_events)
            .id("player-progress")
            .cursor_pointer()
            .on_mouse_move(move |event, _, app| {
                let (bar_left, bar_width) = move_bounds.get();
                let fraction = position_fraction(event.position.x.as_f32(), bar_left, bar_width);
                hover_state_move.update(app, |progress, cx| {
                    progress.set_hover_fraction(fraction as f32, cx)
                });
            })
            .on_hover(move |hovered, _, app| {
                let hovered = *hovered;
                hover_state.update(app, |progress, cx| progress.set_hovered(hovered, cx));
            })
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

/// 悬浮 / 拖动时显示在轨道上方的「当前 / 总时长」气泡。
///
/// 左右各留 6% 的余量，避免鼠标拖到两端时气泡被窗口裁掉。
fn time_bubble(tokens: &ThemeTokens, fraction: f32, total: Duration) -> impl IntoElement {
    let clamped = fraction.clamp(0.06, 0.94);
    let position = total.mul_f64(f64::from(fraction.clamp(0.0, 1.0)));
    let label = format!("{} / {}", format_time(position), format_time(total));

    div()
        .absolute()
        .top(px(-26.0))
        .left(relative(clamped))
        .ml(px(-40.0))
        .px_2()
        .py_1()
        .rounded(px(6.0))
        .bg(tokens.foreground)
        .text_color(tokens.background)
        .text_size(tokens.font_micro())
        // 时间码用等宽字体：数字宽度一致，拖动进度时气泡不会左右抖动。
        .when_some(tokens.font_mono, |this, mono| this.font_family(mono))
        .child(label)
}

fn position_fraction(mouse_x: f32, bar_left: f32, bar_width: f32) -> f64 {
    // 轨道横跨整个播放条宽度，没有左右内边距。
    let track_width = bar_width.max(1.0);
    (f64::from(mouse_x - bar_left) / f64::from(track_width)).clamp(0.0, 1.0)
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
