use std::time::Duration;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::{
    App, AppContext, Context, Entity, Focusable, InteractiveElement, IntoElement, ParentElement,
    Render, StatefulInteractiveElement, Styled, Subscription, Task, Window, div, px,
};

use crate::ui::context::ThemeTokens;
use crate::ui::state::UiState;

const SEARCH_DEBOUNCE: Duration = Duration::from_millis(150);

/// 点击右侧 `Ctrl K` 键帽时的回调。需要窗口（打开面板要创建输入框实体）。
type OpenPaletteHandler = std::rc::Rc<dyn Fn(&mut Window, &mut App) + 'static>;

pub(crate) struct SearchBoxState {
    input: Entity<InputState>,
    ui_state: Entity<UiState>,
    tokens: ThemeTokens,
    debounce_generation: u64,
    debounce_task: Option<Task<()>>,
    /// 点击右侧 `Ctrl K` 键帽时唤起命令面板。
    on_open_palette: OpenPaletteHandler,
    _input_subscription: Subscription,
}

impl SearchBoxState {
    pub(crate) fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        ui_state: Entity<UiState>,
        tokens: ThemeTokens,
        on_open_palette: impl Fn(&mut Window, &mut App) + 'static,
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
            on_open_palette: std::rc::Rc::new(on_open_palette),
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.tokens;
        let text_size = tokens.font_small();
        // 聚焦态要换边框与底色：设计稿 `.field:focus-within`。
        let focused = self.input.read(cx).focus_handle(cx).is_focused(window);

        // 对齐设计稿 `.field`：34px 高、6px 圆角、surface-2 底、无边框；
        // 聚焦时边框转 accent-line、底色转 surface。
        div()
            .h(px(34.0))
            .w(px(360.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(12.0))
            .rounded(px(6.0))
            .border(px(1.0))
            .border_color(if focused {
                tokens.palette.accent.opacity(0.28)
            } else {
                gpui_kit::transparent_black()
            })
            .bg(if focused {
                tokens.palette.surface
            } else {
                tokens.palette.surface_2
            })
            .text_size(text_size)
            .text_color(tokens.palette.text_3)
            .child(
                Icon::default()
                    .data(crate::ui::icons::SEARCH)
                    .with_size(px(16.0)),
            )
            .child(
                Input::new(&self.input)
                    .id("sonvel-search")
                    .aria_label("搜索")
                    .appearance(false)
                    .bordered(false)
                    .focus_bordered(false)
                    .w_full()
                    .text_size(text_size)
                    .text_color(tokens.palette.text),
            )
            // 右侧 Ctrl K 键帽：既提示快捷键，也能点击唤起命令面板。
            .child(kbd_hint(tokens, std::rc::Rc::clone(&self.on_open_palette)))
    }
}

/// 搜索框右侧的快捷键键帽（设计稿 `.kbd`）。
///
/// 用 `Ctrl K` 而不是设计稿的 `⌘K`：这是 Windows 应用，⌘ 在这里并不存在。
fn kbd_hint(tokens: ThemeTokens, on_click: OpenPaletteHandler) -> impl IntoElement {
    div()
        .id("search-kbd-hint")
        .flex_none()
        .h(px(20.0))
        .min_w(px(20.0))
        .px(px(5.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(5.0))
        .border(px(1.0))
        .border_color(tokens.palette.border)
        .text_size(tokens.font_micro())
        .text_color(tokens.palette.text_3)
        .cursor_pointer()
        .hover(move |style| {
            style
                .bg(tokens.palette.surface_hover)
                .text_color(tokens.palette.text)
        })
        .on_click(move |_, window, app| on_click(window, app))
        .child("Ctrl K")
}
