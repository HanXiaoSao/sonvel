//! 命令面板（Ctrl+K）。
//!
//! 结构照设计稿 `15-command-palette`：居中浮层 + 顶部输入框 + 分组命令列表 +
//! 底部快捷键提示。
//!
//! # 为什么是独立 Entity
//!
//! 每敲一个字都要重新过滤并重绘列表。若把状态放进 `UiState`，每次按键都会让
//! 整张曲目列表跟着重绘（G-PERF 红线：空闲不主动重绘、高频更新必须隔离）。
//! 这里做成独立 Entity，输入变化只重绘面板自身。
//!
//! # 与 Root 的分工
//!
//! 面板只负责「选中了哪条命令」，真正的执行交给组合根：它持有播放编排、
//! 主题切换、侧栏导航这些跨模块能力。面板通过 [`PaletteHandler`] 把命令 id
//! 抛回去，自己不碰业务状态。

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};

use crate::ui::context::ThemeTokens;
use crate::ui::icons;

/// 面板宽度。设计稿 `.palette { width:560px }`。
const PANEL_WIDTH: f32 = 560.0;
/// 列表最大高度，超出后内部滚动。
const PANEL_MAX_HEIGHT: f32 = 420.0;
/// 单行高度。设计稿 `.palette-item { height:36px }`。
const ROW_HEIGHT: f32 = 36.0;

/// 一条可执行的命令。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteCommand {
    // 导航
    GoLibrary,
    GoAlbums,
    GoArtists,
    GoRecent,
    GoFavorites,
    GoStatistics,
    GoSettings,
    // 播放
    PlayAll,
    ShufflePlay,
    CyclePlayMode,
    PreviousTrack,
    NextTrack,
    TogglePlayback,
    // 视图
    ThemeLight,
    ThemeDark,
    ToggleQueue,
    ToggleImmersive,
}

/// 命令的静态描述：分组、标题、图标、可匹配的关键词。
struct CommandSpec {
    command: PaletteCommand,
    group: &'static str,
    label: &'static str,
    icon: &'static [u8],
    /// 额外匹配词（拼音首字母等），让「jl」这类输入也能命中。
    keywords: &'static str,
}

/// 命令表。顺序即展示顺序：分组内按书写顺序排列。
const COMMANDS: [CommandSpec; 17] = [
    CommandSpec {
        command: PaletteCommand::GoLibrary,
        group: "导航",
        label: "前往 音乐库",
        icon: icons::MUSIC,
        keywords: "yinyueku yyk yy music library home",
    },
    CommandSpec {
        command: PaletteCommand::GoAlbums,
        group: "导航",
        label: "前往 专辑",
        icon: icons::DISC,
        keywords: "zhuanji zj zjj album",
    },
    CommandSpec {
        command: PaletteCommand::GoArtists,
        group: "导航",
        label: "前往 艺术家",
        icon: icons::USER,
        keywords: "yishujia ysj ysj artist singer",
    },
    CommandSpec {
        command: PaletteCommand::GoRecent,
        group: "导航",
        label: "前往 最近添加",
        icon: icons::CLOCK,
        keywords: "zuijin zj zjtj recent",
    },
    CommandSpec {
        command: PaletteCommand::GoFavorites,
        group: "导航",
        label: "前往 我的收藏",
        icon: icons::HEART_OUTLINE,
        keywords: "shoucang sc scfl favorite",
    },
    CommandSpec {
        command: PaletteCommand::GoStatistics,
        group: "导航",
        label: "前往 统计",
        icon: icons::CHART,
        keywords: "tongji tj tj statistics stats",
    },
    CommandSpec {
        command: PaletteCommand::GoSettings,
        group: "导航",
        label: "前往 设置",
        icon: icons::SETTINGS,
        keywords: "shezhi sz sz settings preference",
    },
    CommandSpec {
        command: PaletteCommand::PlayAll,
        group: "播放",
        label: "播放全部",
        icon: icons::SKIP_FORWARD,
        keywords: "bofang quanbu bfqb play all",
    },
    CommandSpec {
        command: PaletteCommand::ShufflePlay,
        group: "播放",
        label: "随机播放全部",
        icon: icons::SHUFFLE,
        keywords: "suiji sj sjbf shuffle random",
    },
    CommandSpec {
        command: PaletteCommand::CyclePlayMode,
        group: "播放",
        label: "切换播放模式",
        icon: icons::REPEAT,
        keywords: "xunhuan xh xhbf mode loop repeat",
    },
    CommandSpec {
        command: PaletteCommand::TogglePlayback,
        group: "播放",
        label: "播放 / 暂停",
        icon: icons::SKIP_BACK,
        keywords: "zanting bofang pause play",
    },
    CommandSpec {
        command: PaletteCommand::PreviousTrack,
        group: "播放",
        label: "上一首",
        icon: icons::SKIP_BACK,
        keywords: "shangyishou previous",
    },
    CommandSpec {
        command: PaletteCommand::NextTrack,
        group: "播放",
        label: "下一首",
        icon: icons::SKIP_FORWARD,
        keywords: "xiayishou next",
    },
    CommandSpec {
        command: PaletteCommand::ThemeLight,
        group: "视图",
        label: "切换到浅色主题",
        icon: icons::SUN,
        keywords: "qianse light theme",
    },
    CommandSpec {
        command: PaletteCommand::ThemeDark,
        group: "视图",
        label: "切换到深色主题",
        icon: icons::MOON,
        keywords: "shense dark theme",
    },
    CommandSpec {
        command: PaletteCommand::ToggleQueue,
        group: "视图",
        label: "打开播放队列",
        icon: icons::QUEUE,
        keywords: "duilie dl queue",
    },
    CommandSpec {
        command: PaletteCommand::ToggleImmersive,
        group: "视图",
        label: "打开沉浸页",
        icon: icons::MAXIMIZE,
        keywords: "chenjin cj immersive now playing",
    },
];

/// 执行命令的回调。
pub(crate) type PaletteHandler = std::rc::Rc<dyn Fn(PaletteCommand, &mut App) + 'static>;

/// 命令面板状态。
pub(crate) struct CommandPalette {
    input: Entity<InputState>,
    tokens: ThemeTokens,
    /// 当前匹配到的命令（已过滤、已排序）。
    matches: Vec<&'static CommandSpec>,
    /// 选中项在 `matches` 里的下标。
    selected: usize,
    on_execute: PaletteHandler,
    /// 关闭面板的回调（Root 负责把面板从视图树里摘掉）。
    on_close: std::rc::Rc<dyn Fn(&mut App) + 'static>,
    _input_subscription: Subscription,
}

impl CommandPalette {
    pub(crate) fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        tokens: ThemeTokens,
        on_execute: PaletteHandler,
        on_close: std::rc::Rc<dyn Fn(&mut App) + 'static>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("输入命令或搜索...")
                .default_value("")
        });
        let subscription = cx.subscribe(&input, |state: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                state.refilter(cx);
            }
        });

        let mut palette = Self {
            input,
            tokens,
            matches: Vec::new(),
            selected: 0,
            on_execute,
            on_close,
            _input_subscription: subscription,
        };
        palette.refilter(cx);
        // 打开即聚焦输入框：用户可以立刻打字，不必先点一下。
        palette.input.update(cx, |input, cx| {
            input.focus(window, cx);
        });
        palette
    }

    pub(crate) fn update_tokens(&mut self, tokens: ThemeTokens, cx: &mut Context<Self>) {
        if self.tokens.is_dark != tokens.is_dark {
            self.tokens = tokens;
            cx.notify();
        }
    }

    /// 按当前输入重新过滤命令。
    fn refilter(&mut self, cx: &mut Context<Self>) {
        let query = self.input.read(cx).value().trim().to_lowercase();
        self.matches = filter_commands(&query);
        // 过滤后旧下标可能越界，夹回第一项。
        self.selected = 0;
        cx.notify();
    }

    /// 上下移动选中项；越界回绕。
    pub(crate) fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.matches.is_empty() {
            return;
        }
        let len = self.matches.len() as isize;
        let next = (self.selected as isize + delta).rem_euclid(len);
        self.selected = next as usize;
        cx.notify();
    }

    /// 执行当前选中项后关闭面板。
    ///
    /// `Context<T>` 通过 `DerefMut` 直接就是 `&mut App`，所以这里不必再找
    /// 单独的取 app 方法——`&mut **cx` 就是全局 App。
    pub(crate) fn execute_selected(&mut self, cx: &mut Context<Self>) {
        let Some(spec) = self.matches.get(self.selected) else {
            return;
        };
        let command = spec.command;
        let handler = self.on_execute.clone();
        let close = self.on_close.clone();
        let app: &mut App = cx;
        handler(command, app);
        close(app);
    }

    fn close(&self, cx: &mut Context<Self>) {
        let close = self.on_close.clone();
        let app: &mut App = cx;
        close(app);
    }
}

/// 过滤命令。
///
/// 空查询返回全部（按分组顺序）；否则在标题与关键词里做子串匹配。
/// 不引入模糊匹配算法：命令只有十几条，子串已足够，且行为可预期。
fn filter_commands(query: &str) -> Vec<&'static CommandSpec> {
    if query.is_empty() {
        return COMMANDS.iter().collect();
    }
    COMMANDS
        .iter()
        .filter(|spec| {
            let title = spec.label.to_lowercase();
            title.contains(query) || spec.keywords.contains(query)
        })
        .collect()
}

impl Render for CommandPalette {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.tokens;
        let palette_entity = cx.entity().clone();

        // 遮罩：点击空白处关闭。`occlude` 阻止事件穿透到下面的界面。
        let mut scrim = div()
            .id("command-palette-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_start()
            .justify_center()
            .pt(px(120.0))
            .bg(tokens.background.opacity(0.55))
            .on_mouse_down(gpui_kit::MouseButton::Left, {
                let palette = palette_entity.clone();
                move |_, _, app| {
                    palette.update(app, |state, cx| state.close(cx));
                }
            })
            .on_key_down(cx.listener(|state, event: &gpui_kit::KeyDownEvent, _, cx| {
                match event.keystroke.key.as_str() {
                    "up" => {
                        state.move_selection(-1, cx);
                        cx.stop_propagation();
                    }
                    "down" => {
                        state.move_selection(1, cx);
                        cx.stop_propagation();
                    }
                    "enter" => {
                        state.execute_selected(cx);
                        cx.stop_propagation();
                    }
                    "escape" => {
                        state.close(cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }));

        // 面板本体。`on_mouse_down` 阻止冒泡，否则点面板内部会被遮罩当成「点空白」关掉。
        let panel = div()
            .id("command-palette-panel")
            .w(px(PANEL_WIDTH))
            .max_h(px(PANEL_MAX_HEIGHT + 96.0))
            .rounded(px(14.0))
            .border(px(1.0))
            .border_color(tokens.palette.border)
            .bg(tokens.palette.surface)
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
                cx.stop_propagation()
            })
            .child(
                // 输入行：搜索图标 + 输入框 + Esc 徽章。
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(14.0))
                    .h(px(48.0))
                    .flex_none()
                    .border_b(px(1.0))
                    .border_color(tokens.palette.border)
                    .child(
                        Icon::default()
                            .data(icons::SEARCH)
                            .with_size(px(16.0))
                            .text_color(tokens.palette.text_3),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(Input::new(&self.input).appearance(false).bordered(false)),
                    )
                    .child(kbd_badge(tokens, "Esc")),
            );

        // 命令列表：按分组插入小标题。
        let mut list = div()
            .id("command-palette-list")
            .flex()
            .flex_col()
            .py(px(6.0))
            .max_h(px(PANEL_MAX_HEIGHT))
            .overflow_y_scroll();

        if self.matches.is_empty() {
            list = list.child(
                div()
                    .px(px(14.0))
                    .py(px(18.0))
                    .text_size(tokens.font_small())
                    .text_color(tokens.palette.text_3)
                    .child("没有匹配的命令"),
            );
        } else {
            let mut last_group = "";
            for (index, spec) in self.matches.iter().enumerate() {
                if spec.group != last_group {
                    last_group = spec.group;
                    list = list.child(
                        div()
                            .px(px(14.0))
                            .pt(px(8.0))
                            .pb(px(4.0))
                            .text_size(tokens.font_micro())
                            .text_color(tokens.palette.text_3)
                            .child(spec.group),
                    );
                }
                list = list.child(command_row(
                    tokens,
                    spec,
                    index == self.selected,
                    palette_entity.clone(),
                    index,
                ));
            }
        }

        let panel = panel.child(list).child(
            // 底部提示条。
            div()
                .flex()
                .items_center()
                .gap(px(14.0))
                .px(px(14.0))
                .h(px(34.0))
                .flex_none()
                .border_t(px(1.0))
                .border_color(tokens.palette.border)
                .child(hint(tokens, "↑↓", "选择"))
                .child(hint(tokens, "↵", "执行"))
                .child(hint(tokens, "Esc", "关闭")),
        );

        scrim = scrim.child(panel);
        scrim
    }
}

/// 单条命令行。
fn command_row(
    tokens: ThemeTokens,
    spec: &'static CommandSpec,
    selected: bool,
    palette: Entity<CommandPalette>,
    index: usize,
) -> impl IntoElement {
    let spec_label = spec.label;
    let icon = spec.icon;
    let entity_for_click = palette.clone();
    let entity_for_hover = palette;

    div()
        .id(SharedString::from(format!("command-row-{index}")))
        .flex()
        .items_center()
        .gap(px(10.0))
        .h(px(ROW_HEIGHT))
        .mx(px(6.0))
        .px(px(8.0))
        .rounded(px(7.0))
        .cursor_pointer()
        // 选中态：accent-soft 底 + accent 前景，与设计稿一致。
        .when(selected, |this| {
            this.bg(tokens.palette.accent_soft)
                .text_color(tokens.palette.accent)
        })
        .when(!selected, |this| {
            this.text_color(tokens.palette.text)
                .hover(move |style| style.bg(tokens.palette.surface_hover))
        })
        // 鼠标移上去就同步选中项，键盘与鼠标的焦点不会打架。
        .on_hover(move |hovered, _, app| {
            if *hovered {
                entity_for_hover.update(app, |state, cx| {
                    if state.selected != index {
                        state.selected = index;
                        cx.notify();
                    }
                });
            }
        })
        .on_click(move |_, _, app| {
            entity_for_click.update(app, |state, cx| {
                state.selected = index;
                state.execute_selected(cx);
                cx.notify();
            });
        })
        .child(
            Icon::default()
                .data(icon)
                .with_size(px(16.0))
                .text_color(if selected {
                    tokens.palette.accent
                } else {
                    tokens.palette.text_2
                }),
        )
        .child(
            div()
                .text_size(tokens.font_small())
                .text_color(if selected {
                    tokens.palette.accent
                } else {
                    tokens.palette.text
                })
                .child(spec_label),
        )
}

/// 键帽样式的小徽章（Esc / ↑↓ 等）。
fn kbd_badge(tokens: ThemeTokens, text: &'static str) -> impl IntoElement {
    div()
        .flex_none()
        .px(px(6.0))
        .py(px(2.0))
        .rounded(px(6.0))
        .border(px(1.0))
        .border_color(tokens.palette.border)
        .text_size(tokens.font_micro())
        .text_color(tokens.palette.text_3)
        .child(text)
}

/// 底部提示「键帽 + 说明」。
fn hint(tokens: ThemeTokens, keys: &'static str, label: &'static str) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(5.0))
        .child(kbd_badge(tokens, keys))
        .child(
            div()
                .text_size(tokens.font_micro())
                .text_color(tokens.palette.text_3)
                .child(label),
        )
}

#[cfg(test)]
mod tests {
    use super::{COMMANDS, filter_commands};

    #[test]
    fn empty_query_lists_every_command() {
        assert_eq!(filter_commands("").len(), COMMANDS.len());
    }

    #[test]
    fn filters_by_title_and_keywords() {
        // 中文标题直接命中。
        let library = filter_commands("音乐库");
        assert_eq!(library.len(), 1);
        assert_eq!(library[0].label, "前往 音乐库");

        // 拼音首字母也能命中（keywords 里预置了常用缩写）。
        let initial = filter_commands("yyk");
        assert_eq!(initial.len(), 1);

        // 英文单词命中。
        let queue = filter_commands("queue");
        assert_eq!(queue.len(), 1);
    }

    #[test]
    fn unmatched_query_returns_nothing() {
        assert!(filter_commands("zzzz-not-a-command").is_empty());
    }
}
