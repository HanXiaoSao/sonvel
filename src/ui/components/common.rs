//! 共享 UI 组件。
//!
//! 只有**确实被多处复用**的东西才放这里；只被一个 View 用的样式留在那个 View 内，
//! 避免堆出一个"看起来封装了其实没人复用"的空壳层。
//!
//! 目前只剩图标按钮：标题栏、顶栏、播放条、右面板、沉浸页五处共用。

use gpui_kit::assets::IconName;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt, App, InteractiveElement, IntoElement, Keystroke, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::ui::context::ThemeTokens;

/// 图标按钮的构造参数。
///
/// 用 builder 而不是一长串位置参数：调用点写得出「这个按钮是干什么的」，
/// 后加参数（如禁用态、快捷键）也不会波及已有调用。
pub struct IconButtonSpec<'a> {
    id: &'static str,
    icon: IconSource,
    label: &'a str,
    shortcut: Option<&'static str>,
    enabled: bool,
    active: bool,
    hit_size: f32,
    icon_size: f32,
}

impl<'a> IconButtonSpec<'a> {
    /// `id` 只用于事件标识，同一窗口内必须唯一。
    pub fn new(id: &'static str, icon: IconName, label: &'a str) -> Self {
        Self {
            id,
            icon: IconSource::Named(icon),
            label,
            shortcut: None,
            enabled: true,
            active: false,
            hit_size: 30.0,
            icon_size: 16.0,
        }
    }

    /// 用内联 SVG 数据代替资源库图标。
    ///
    /// 默认只打包了 106 个常用图标；窗口「还原」等少数缺口用内联数据补齐，
    /// 避免为了几个图标把 1800 多个资源全部塞进二进制。
    pub fn new_data(id: &'static str, data: &'static [u8], label: &'a str) -> Self {
        Self {
            id,
            icon: IconSource::Data(data),
            label,
            shortcut: None,
            enabled: true,
            active: false,
            hit_size: 30.0,
            icon_size: 16.0,
        }
    }

    /// 悬浮提示里追加的快捷键徽章，按 GPUI 语法书写，如 `"ctrl-b"`。
    ///
    /// 只有快捷键**确实已绑定**时才传，否则提示会骗用户。
    pub fn shortcut(mut self, shortcut: &'static str) -> Self {
        self.shortcut = Some(shortcut);
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// 常亮态：用于「当前就在这个视图里」的入口（如设置页的齿轮）。
    ///
    /// 底色用悬浮色、图标用主色，和纯 hover 区分开：鼠标移开也保持高亮。
    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// 命中区边长（像素）。标题栏按钮建议 32，面板内按钮 26~28。
    pub fn hit_size(mut self, hit_size: f32) -> Self {
        self.hit_size = hit_size;
        self
    }

    pub fn icon_size(mut self, icon_size: f32) -> Self {
        self.icon_size = icon_size;
        self
    }
}

/// 图标来源：资源库里的命名图标，或一段内联 SVG。
enum IconSource {
    Named(IconName),
    Data(&'static [u8]),
}

/// 单个图标按钮当前处于哪种悬停阶段。
///
/// GPUI 没有 CSS transition，也没有"动画结束回调"；渐变只能靠
/// `with_animation` 的 key 变化触发一次 0→1 的插值。因此由**持有按钮的
/// Entity** 记住"当前悬停的是谁 / 上一次是谁"，按钮本身保持无状态：
/// - 正在悬停 → 播 0→1（基础色 → 悬停色）
/// - 刚离开   → 播 0→1（悬停色 → 基础色）
/// - 都不是   → 静态基础色（新挂载的按钮不会闪一下）
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HoverState {
    Idle,
    Entering,
    Leaving,
}

/// 持有按钮的 Entity 记录的「当前 / 上一个悬停 id」。
///
/// 顶栏、播放条、沉浸页各自把这份状态放进自己的 Entity，按钮本身保持无状态。
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct HoverTracker {
    current: Option<&'static str>,
    previous: Option<&'static str>,
}

impl HoverTracker {
    /// 某个按钮当前的悬停阶段。
    pub(crate) fn state_for(&self, id: &'static str) -> HoverState {
        if self.current == Some(id) {
            HoverState::Entering
        } else if self.previous == Some(id) {
            HoverState::Leaving
        } else {
            HoverState::Idle
        }
    }

    /// 记录一次悬停变化；返回状态是否真的改变（调用方据此决定是否重绘）。
    ///
    /// `Some(id)` 进入按钮，`None` 离开当前按钮。同一 id 重复进入不会触发重绘，
    /// 离开时把原当前 id 挪到 `previous`，供"离开"方向的渐变动画使用。
    pub(crate) fn update(&mut self, id: Option<&'static str>) -> bool {
        match id {
            Some(id) if self.current != Some(id) => {
                self.previous = self.current;
                self.current = Some(id);
                true
            }
            Some(_) => false,
            None => match self.current.take() {
                Some(current) => {
                    self.previous = Some(current);
                    true
                }
                None => false,
            },
        }
    }
}

/// 通用图标按钮：矢量图标 + 悬停反馈 + 悬浮提示。
///
/// 图标颜色继承容器的 `text_color`，因此只需要传 `ThemeTokens`，不需要
/// 在组件里读全局主题；禁用态降低透明度且不响应点击。
///
/// 这是所有图标入口（标题栏、顶栏、播放条、右面板、沉浸页）的唯一实现，
/// 不要在别处重复拼装图标 + tooltip。
pub(crate) fn icon_button(
    tokens: &ThemeTokens,
    spec: IconButtonSpec<'_>,
    hover: HoverState,
    on_hover: impl Fn(bool, &mut App) + 'static,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    let enabled = spec.enabled;
    let active = spec.active;
    let idle_foreground = tokens.muted_foreground;
    // 底色用前景色叠加：浅色主题变淡灰、深色主题变淡白，避免依赖各主题的 hover 色。
    let hover_background = tokens.foreground.opacity(0.10);
    let active_background = tokens.foreground.opacity(0.18);
    let label = SharedString::from(spec.label.to_owned());
    let shortcut = spec.shortcut;

    // 常亮态（如设置齿轮）的底色就是悬停色，离开时回到它而不是透明。
    let base_background = if active {
        hover_background
    } else {
        tokens.background.opacity(0.0)
    };

    let button = div()
        .id(spec.id)
        .flex_none()
        .w(px(spec.hit_size))
        .h(px(spec.hit_size))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.0))
        .text_color(if !enabled {
            idle_foreground.opacity(0.35)
        } else if active {
            tokens.accent
        } else {
            idle_foreground
        })
        .when(enabled, move |this| {
            this.cursor_pointer()
                .active(move |style| style.bg(active_background))
                .on_hover(move |hovered, _, app| on_hover(*hovered, app))
                .on_click(move |_, window, app| on_click(window, app))
        })
        .tooltip(move |window, cx| {
            let mut tooltip = Tooltip::new(label.clone());
            if let Some(shortcut) = shortcut
                && let Ok(keystroke) = Keystroke::parse(shortcut)
            {
                tooltip = tooltip.key_binding(Some(Kbd::new(keystroke)));
            }
            tooltip.build(window, cx)
        })
        .child(match spec.icon {
            IconSource::Named(icon) => Icon::new(icon).with_size(px(spec.icon_size)),
            IconSource::Data(data) => Icon::default().data(data).with_size(px(spec.icon_size)),
        });

    // 只改背景色，100ms 过渡；不涉及任何布局属性。
    let animation = Animation::new(std::time::Duration::from_millis(100));
    let id = spec.id;
    match hover {
        HoverState::Idle => button.bg(base_background).into_any_element(),
        HoverState::Entering => button
            .with_animation(
                SharedString::from(format!("{id}-hover-in")),
                animation,
                move |el, delta| {
                    el.bg(crate::ui::theme::lerp_color(
                        base_background,
                        hover_background,
                        delta,
                    ))
                },
            )
            .into_any_element(),
        HoverState::Leaving => button
            .with_animation(
                SharedString::from(format!("{id}-hover-out")),
                animation,
                move |el, delta| {
                    el.bg(crate::ui::theme::lerp_color(
                        hover_background,
                        base_background,
                        delta,
                    ))
                },
            )
            .into_any_element(),
    }
}
