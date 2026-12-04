use std::time::Duration;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    App, AppContext, Context, Entity, Focusable, IntoElement, ParentElement, Render, Styled,
    Subscription, Task, Window, div, px,
};

use crate::ui::context::ThemeTokens;
use crate::ui::state::UiState;
use crate::ui::theme::control_radius;

const SEARCH_DEBOUNCE: Duration = Duration::from_millis(150);

pub(crate) struct SearchBoxState {
    input: Entity<InputState>,
    ui_state: Entity<UiState>,
    tokens: ThemeTokens,
    debounce_generation: u64,
    debounce_task: Option<Task<()>>,
    _input_subscription: Subscription,
}

impl SearchBoxState {
    pub(crate) fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        ui_state: Entity<UiState>,
        tokens: ThemeTokens,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索"));
        let input_subscription =
            cx.subscribe(&input, |state: &mut Self, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    state.schedule_search(cx);
                }
            });

        Self {
            input,
            ui_state,
            tokens,
            debounce_generation: 0,
            debounce_task: None,
            _input_subscription: input_subscription,
        }
    }

    pub(crate) fn update_tokens(&mut self, tokens: ThemeTokens, cx: &mut Context<Self>) {
        let changed = self.tokens.font_scale != tokens.font_scale
            || self.tokens.control_style != tokens.control_style
            || self.tokens.input_background != tokens.input_background
            || self.tokens.muted_foreground != tokens.muted_foreground
            || self.tokens.foreground != tokens.foreground;

        if changed {
            self.tokens = tokens;
            cx.notify();
        }
    }

    pub(crate) fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.debounce_generation = self.debounce_generation.wrapping_add(1);
        self.debounce_task = None;
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
    }

    pub(crate) fn is_focused(&self, window: &Window, app: &App) -> bool {
        self.input.read(app).focus_handle(app).is_focused(window)
    }

    fn schedule_search(&mut self, cx: &mut Context<Self>) {
        self.debounce_generation = self.debounce_generation.wrapping_add(1);
        let generation = self.debounce_generation;
        let timer = cx.background_executor().timer(SEARCH_DEBOUNCE);

        self.debounce_task = Some(cx.spawn(async move |this, cx| {
            timer.await;
            if let Err(error) = this.update(cx, |state, cx| {
                if state.debounce_generation != generation {
                    return;
                }

                let query = state.input.read(cx).value().to_string();
                let ui_state = state.ui_state.clone();
                ui_state.update(cx, |ui_state, cx| ui_state.apply_search(query, cx));
            }) {
                tracing::debug!(error = %error, "search debounce expired after its entity closed");
            }
        }));
    }
}

impl Render for SearchBoxState {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.tokens;
        let radius = control_radius(tokens.control_style);
        let text_size = px(12.0 * tokens.font_scale);

        div()
            .h(px(28.0))
            .w(px(320.0))
            .flex()
            .items_center()
            .px_2()
            .rounded(radius)
            .bg(tokens.input_background)
            .text_size(text_size)
            .text_color(tokens.muted_foreground)
            .child(
                Input::new(&self.input)
                    .id("sonvel-search")
                    .aria_label("搜索")
                    .appearance(false)
                    .bordered(false)
                    .focus_bordered(false)
                    .w_full()
                    .text_size(text_size)
                    .text_color(tokens.foreground),
            )
    }
}
