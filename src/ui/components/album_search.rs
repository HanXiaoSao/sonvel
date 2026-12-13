//! 专辑页的页内筛选输入框。
//!
//! 与顶栏的全局搜索框是两回事：它只过滤专辑库这一页，不触发全局搜索，
//! 因此单独一个 Entity，输入变化直接写回 `UiState::album_query`。
//!
//! 单独成 Entity 而不是内联在 `album_grid` 里，是因为 `InputState` 需要
//! 稳定的生命周期——放在渲染函数里每次渲染都会重建，输入焦点会丢。

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    App, AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, Subscription,
    Window, div, px,
};

use crate::ui::components::album_grid::QueryHandler;
use crate::ui::context::ThemeTokens;

/// 输入框宽度（设计稿 `.field { width:260px }`）。
const FIELD_WIDTH: f32 = 260.0;
/// 输入框高度（设计稿 `.field { height:34px }`）。
const FIELD_HEIGHT: f32 = 34.0;

pub(crate) struct AlbumSearch {
    input: Entity<InputState>,
    on_query: QueryHandler,
    tokens: ThemeTokens,
    _subscription: Subscription,
}

impl AlbumSearch {
    pub(crate) fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        tokens: ThemeTokens,
        on_query: QueryHandler,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("在专辑中筛选"));
        let subscription = cx.subscribe(&input, |state: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let value = state.input.read(cx).value().to_string();
                let handler = state.on_query.clone();
                let app: &mut App = cx;
                handler(value, app);
            }
        });
        Self {
            input,
            on_query,
            tokens,
            _subscription: subscription,
        }
    }
}

impl Render for AlbumSearch {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.tokens;
        div()
            .w(px(FIELD_WIDTH))
            .h(px(FIELD_HEIGHT))
            .flex_none()
            .flex()
            .items_center()
            .px(px(10.0))
            .rounded(px(6.0))
            .bg(tokens.palette.surface_2)
            .child(
                Input::new(&self.input)
                    .id("album-filter-input")
                    .aria_label("在专辑中筛选")
                    .appearance(false)
                    .bordered(false)
                    .focus_bordered(false)
                    .w_full()
                    .text_size(tokens.font_small())
                    .text_color(tokens.palette.text),
            )
    }
}
