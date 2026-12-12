//! 列表右侧的 A-Z 索引条与回顶按钮。
//!
//! 两者都做成独立 Entity，而不是内联进 `track_list`：它们的显隐、当前字母、
//! 气泡都属于「高频变化的局部状态」。放在列表里会让整张虚拟列表跟着重绘；
//! 独立 Entity 只重绘自己这一小块。这与 `ProgressBarState` 的高频隔离是
//! 同一套做法。
//!
//! # 滚动状态从哪来
//!
//! `UniformListScrollHandle::logical_scroll_top_index()` 只在 `test-support`
//! feature 下可见，线上拿不到。可用的公共途径是 `ScrollbarHandle` trait
//! （提供 `offset` / `content_size` / `viewport_bounds`），配合列表容器的
//! `on_scroll` 回调，在滚动真正发生时读一次即可——不轮询、不空转。

use std::rc::Rc;

use gpui_kit::component::scroll::ScrollbarHandle as _;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::{
    App, Context, InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::ui::context::ThemeTokens;

/// 点击索引条某个字母时的回调，参数是桶下标。
///
/// 用 `Rc` 而不是 `Arc`：这些回调只在 UI 线程内使用，不需要跨线程共享。
/// `Arc` 会要求内部类型 `Send + Sync`，而 `&mut App` 的回调并不满足。
type PickHandler = Rc<dyn Fn(usize, &mut App) + 'static>;

/// 索引条单个字母的行高。悬浮字体放大到 13px，行高相应加大以容纳。
const LETTER_HEIGHT: f32 = 17.0;
/// 索引条容器宽度（字母实际显示区）。
const BAR_WIDTH: f32 = 18.0;
/// 右侧悬浮感应区宽度。放在滚动条左侧，不覆盖滚动条本体（right_0 宽 10px）。
const HOVER_ZONE_WIDTH: f32 = 26.0;
/// 感应区距窗口右边缘的距离：让开 10px 宽的滚动条。
const HOVER_ZONE_RIGHT: f32 = 10.0;
/// 字母气泡的边长。
const BUBBLE_SIZE: f32 = 56.0;
/// 悬浮按钮（回顶）的边长。
const BUTTON_SIZE: f32 = 40.0;
/// 滚动超过这个距离才显示回顶按钮，避免刚滚一点点就闪出来。
const BACK_TO_TOP_THRESHOLD: f32 = 240.0;

/// 索引条的交互与渲染状态。
pub(crate) struct IndexBarState {
    tokens: ThemeTokens,
    buckets: Rc<Vec<&'static str>>,
    /// 指针是否停在索引条上。
    hovered: bool,
    /// 指针当前落在哪个字母上；`Some` 时浮出字母气泡。
    active: Option<usize>,
    /// 正在按住拖动。为真时指针进入任意字母都会立即跳转。
    dragging: bool,
    /// 点击 / 拖动到某个字母时的回调，参数是桶下标。
    on_pick: PickHandler,
}

impl IndexBarState {
    pub(crate) fn new(
        tokens: ThemeTokens,
        buckets: Rc<Vec<&'static str>>,
        on_pick: PickHandler,
    ) -> Self {
        Self {
            tokens,
            buckets,
            hovered: false,
            active: None,
            dragging: false,
            on_pick,
        }
    }

    pub(crate) fn update(
        &mut self,
        tokens: ThemeTokens,
        buckets: Rc<Vec<&'static str>>,
        on_pick: PickHandler,
        cx: &mut Context<Self>,
    ) {
        let changed = self.tokens.font_scale != tokens.font_scale
            || self.tokens.is_dark != tokens.is_dark
            || self.buckets != buckets;
        self.tokens = tokens;
        self.buckets = buckets;
        self.on_pick = on_pick;
        if changed {
            cx.notify();
        }
    }

    /// 主题变化时同步配色。
    pub(crate) fn update_tokens(&mut self, tokens: ThemeTokens, cx: &mut Context<Self>) {
        if self.tokens.is_dark != tokens.is_dark || self.tokens.foreground != tokens.foreground {
            self.tokens = tokens;
            cx.notify();
        }
    }

    fn set_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if self.hovered != hovered || (!hovered && self.active.is_some()) {
            self.hovered = hovered;
            if !hovered {
                self.active = None;
            }
            cx.notify();
        }
    }

    fn set_active(&mut self, bucket: Option<usize>, cx: &mut Context<Self>) {
        if self.active != bucket {
            self.active = bucket;
            cx.notify();
        }
    }

    /// 按下索引条：进入拖动模式。
    pub(crate) fn begin_drag(&mut self, cx: &mut Context<Self>) {
        if !self.dragging {
            self.dragging = true;
            cx.notify();
        }
    }

    /// 拖动 / 悬停到某个字母：更新气泡并返回是否**新进入**该字母。
    ///
    /// 只有字母真的变化才返回 `true`，避免同一格内的高频移动反复拉页。
    pub(crate) fn enter_bucket(&mut self, bucket: usize, cx: &mut Context<Self>) -> bool {
        if self.active == Some(bucket) {
            return false;
        }
        self.active = Some(bucket);
        cx.notify();
        true
    }

    /// 松开：退出拖动模式，气泡随之消失。
    ///
    /// 拖动态与悬停态分开：松手后如果指针仍在条上，气泡可以继续跟随悬停；
    /// 离开则一起清空。
    pub(crate) fn end_drag(&mut self, cx: &mut Context<Self>) {
        if self.dragging {
            self.dragging = false;
            if !self.hovered {
                self.active = None;
            }
            cx.notify();
        }
    }

    /// 当前是否处于按住拖动状态。
    pub(crate) fn is_dragging(&self) -> bool {
        self.dragging
    }
}

impl Render for IndexBarState {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.tokens;
        let buckets = Rc::clone(&self.buckets);
        if buckets.is_empty() {
            // 少于两个分组时索引没有意义，整条不渲染。
            return div().into_any_element();
        }

        let entity = cx.entity().clone();
        let entity_out = entity.clone();
        let entity_down = entity.clone();
        let entity_move = entity.clone();
        let entity_up = entity.clone();

        // 右侧感应区：覆盖滚动条左侧的一条窄带。鼠标进入这里才展开索引，
        // 平时索引完全隐藏，不干扰列表内容。感应区不覆盖滚动条本体
        // （right_0 宽 10px），两者互不抢命中。
        //
        // 绝不包 `size_full` 容器：那会给整张列表盖一个 hitbox，指针移到
        // 哪里都算「在索引条上」，气泡卡在中央不消失——这是曾经的 bug。
        let mut bar = div()
            .id("list-index-bar")
            .absolute()
            .right(px(HOVER_ZONE_RIGHT))
            .top(px(12.0))
            .bottom(px(12.0))
            .w(px(HOVER_ZONE_WIDTH))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            // 自己接住指针事件，点击不透传到下面的列表行。
            .occlude()
            .on_hover(move |hovered, _, app| {
                let hovered = *hovered;
                entity.update(app, |state, cx| state.set_hovered(hovered, cx));
            })
            // 按下条内任意位置：进入拖动态。具体跳到哪个字母由下面每个
            // 字母自己的 `on_mouse_down` 负责——用字母级命中区比换算 Y 坐标
            // 更可靠（不必读布局矩形，也不会因行高不同而偏移）。
            .on_mouse_down(gpui_kit::MouseButton::Left, move |_, _, app| {
                entity_down.update(app, |state, cx| state.begin_drag(cx));
            })
            // 松开：退出拖动态。
            .on_mouse_up(gpui_kit::MouseButton::Left, move |_, _, app| {
                entity_up.update(app, |state, cx| state.end_drag(cx));
            })
            // 指针离开整条：清掉悬停态，气泡随之收起。
            .on_mouse_move(move |_, _, app| {
                entity_move.update(app, |state, cx| {
                    if state.is_dragging() {
                        cx.notify();
                    }
                });
            });

        // 默认隐藏、悬浮才显示：字母整体透明度随 hovered 切换。
        // hitbox 始终在（父 div 绑了 on_hover），所以鼠标移进感应区能触发显示。
        let visible = self.hovered || self.dragging;

        for (index, label) in buckets.iter().enumerate() {
            // 每个字母需要三份独立的句柄：悬停、按下、拖动各用一份。
            let pick_down = Rc::clone(&self.on_pick);
            let pick_move = Rc::clone(&self.on_pick);
            let enter = entity_out.clone();
            let down_enter = entity_out.clone();
            let move_enter = entity_out.clone();
            let is_active = self.active == Some(index);
            bar = bar.child(
                div()
                    .id(SharedString::from(format!("index-bucket-{index}")))
                    .flex_none()
                    .h(px(LETTER_HEIGHT))
                    // 命中区宽度与容器一致，避免细小文字导致的点击穿透。
                    .w(px(BAR_WIDTH))
                    .flex()
                    .items_center()
                    .justify_center()
                    // 默认完全透明（隐藏），悬浮时才可见。
                    .opacity(if visible { 1.0 } else { 0.0 })
                    .text_size(tokens.font_small())
                    .text_color(if is_active {
                        tokens.accent
                    } else {
                        tokens.muted_foreground
                    })
                    .cursor_pointer()
                    // 悬停：只更新气泡，不跳转（避免鼠标划过就乱跳）。
                    .on_hover(move |hovered, _, app| {
                        if *hovered {
                            enter.update(app, |state, cx| {
                                state.set_active(Some(index), cx);
                            });
                        }
                    })
                    // 按下：无条件跳转。
                    //
                    // 之前依赖 `enter_bucket` 的返回值判断「是否新进入」，但
                    // 鼠标悬停时 `on_hover` 已经把 active 设成这个字母了，
                    // 点击时 enter_bucket 返回 false，跳转被吞——表现为
                    // 「点击没反应」。点击是明确意图，必须无条件执行。
                    .on_mouse_down(gpui_kit::MouseButton::Left, move |_, _, app| {
                        down_enter.update(app, |state, cx| {
                            state.begin_drag(cx);
                            state.set_active(Some(index), cx);
                        });
                        (Rc::clone(&pick_down))(index, app);
                    })
                    // 拖动经过：按住不放时跟着跳（这就是「连续跟随」）。
                    .on_mouse_move(move |_, _, app| {
                        let should_jump = move_enter.update(app, |state, cx| {
                            state.is_dragging() && state.enter_bucket(index, cx)
                        });
                        if should_jump {
                            (Rc::clone(&pick_move))(index, app);
                        }
                    })
                    .child(*label),
            );
        }

        // 气泡：绝对定位在**索引条自己**的容器里，相对这条窄条居中偏左。
        //
        // 不绑任何事件 → `should_insert_hitbox` 返回 false → 不产生 hitbox，
        // 因此不会挡住列表的滚动与点击，也不会接管 hover 判定。
        let bubble = if visible {
            self.active.and_then(|index| {
                buckets.get(index).map(|label| {
                    div()
                        .absolute()
                        // 相对感应区向左偏移，浮到列表内容区里。
                        .right(px(HOVER_ZONE_WIDTH + 8.0))
                        .top_0()
                        .bottom_0()
                        .w(px(BUBBLE_SIZE))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .w(px(BUBBLE_SIZE))
                                .h(px(BUBBLE_SIZE))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(14.0))
                                .bg(tokens.surface)
                                .border(px(1.0))
                                .border_color(tokens.border)
                                .text_size(tokens.font_display())
                                .text_color(tokens.foreground)
                                .child(*label),
                        )
                        .into_any_element()
                })
            })
        } else {
            None
        };

        // 只返回索引条本身（`absolute` 由 inner 决定）。
        //
        // 曾经这里套了一层 `absolute + size_full` 的容器：GPUI 的
        // `should_insert_hitbox` 只要元素绑了 hover 监听就建 hitbox（与 id 无关），
        // 那个容器等于给整张列表盖了个全屏 hitbox，指针移到哪都算「在索引条上」，
        // `on_hover` 永远收不到 false，气泡就卡在中央不消失。
        bar.children(bubble).into_any_element()
    }
}

/// 回顶按钮的显隐状态。
///
/// 单独做成 Entity 而不是每帧在 `track_list` 里算：按钮显隐取决于滚动位置，
/// 而滚动位置只在滚动时变化。放进独立 Entity 后，滚动不会重绘虚拟列表，
/// 只重绘这个按钮。
pub(crate) struct BackToTopState {
    tokens: ThemeTokens,
    scroll: gpui_kit::UniformListScrollHandle,
    visible: bool,
}

impl BackToTopState {
    pub(crate) fn new(tokens: ThemeTokens, scroll: gpui_kit::UniformListScrollHandle) -> Self {
        Self {
            tokens,
            scroll,
            visible: false,
        }
    }

    /// 主题变化时同步配色。
    pub(crate) fn update_tokens(&mut self, tokens: ThemeTokens, cx: &mut Context<Self>) {
        if self.tokens.is_dark != tokens.is_dark {
            self.tokens = tokens;
            cx.notify();
        }
    }

    /// 滚动后重算显隐。只在状态翻转时 `notify`。
    ///
    /// 三条约束缺一不可：
    /// 1. 真的滚动超过阈值；
    /// 2. 内容确实比视口高（否则是「全都在一屏里」，不需要回顶）；
    /// 3. 当前不在顶部（偏移量因布局抖动短暂为负时不算）。
    pub(crate) fn sync(&mut self, cx: &mut Context<Self>) {
        let scrolled = -f32::from(self.scroll.offset().y);
        let content = f32::from(self.scroll.content_size().height);
        let viewport = f32::from(self.scroll.viewport_bounds().size.height);
        let scrollable = content > viewport + 1.0;

        let visible = scrollable && scrolled > BACK_TO_TOP_THRESHOLD;
        if self.visible != visible {
            self.visible = visible;
            cx.notify();
        }
    }
}

impl Render for BackToTopState {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        if !self.visible {
            // 不滚动时不占位、不绘制，也就不会挡住下面的列表。
            return div().into_any_element();
        }

        let tokens = self.tokens;
        let scroll = self.scroll.clone();
        div()
            .id("back-to-top")
            .occlude()
            .w(px(BUTTON_SIZE))
            .h(px(BUTTON_SIZE))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(tokens.surface)
            .border(px(1.0))
            .border_color(tokens.border)
            .text_color(tokens.foreground)
            .cursor_pointer()
            .hover(move |style| style.bg(tokens.hover).border_color(tokens.accent))
            .tooltip(|window, cx| {
                gpui_kit::component::tooltip::Tooltip::new("回到顶部").build(window, cx)
            })
            .on_click(move |_, _, _| {
                scroll.scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
            })
            .child(
                Icon::default()
                    .data(crate::ui::icons::ARROW_UP)
                    .with_size(px(16.0)),
            )
            .into_any_element()
    }
}

/// 把仓储给出的分组标签转成 &'static str。
///
/// 分组标签是固定的 26 个字母 + # / …，转成静态串可以避免每帧渲染
/// 都分配一次 String。
pub(crate) fn static_group(label: &str) -> &'static str {
    const ALL: [&str; 28] = [
        "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R",
        "S", "T", "U", "V", "W", "X", "Y", "Z", "#", "…",
    ];
    ALL.iter()
        .copied()
        .find(|item| *item == label)
        .unwrap_or("…")
}

#[cfg(test)]
mod tests {
    use super::{BACK_TO_TOP_THRESHOLD, static_group};

    #[test]
    fn back_to_top_threshold_is_meaningful_but_not_lazy() {
        // 阈值太小学一点点就弹按钮；太大则滚过一屏都不出现。
        // 这里只锁住数量级，避免后来调成 0 或几万却没人发现。
        assert!(
            (100.0..=800.0).contains(&BACK_TO_TOP_THRESHOLD),
            "回顶阈值应在一个屏高的量级内"
        );
    }

    #[test]
    fn runtime_labels_map_back_to_static_ones() {
        // 仓储返回 String，渲染层要 &'static str 避免每帧分配。
        // 合法值必须全部命中，任何漏配都会让索引条显示成「…」。
        for label in ["A", "M", "Z", "#", "…"] {
            assert_eq!(static_group(label), label);
        }
        // 非法输入退回「…」，不 panic。
        assert_eq!(static_group("XX"), "…");
    }
}
