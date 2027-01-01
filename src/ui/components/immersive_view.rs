//! 沉浸式全屏播放页。
//!
//! 作为 Root 的绝对定位覆盖层铺满整个窗口：背景不透明、事件不穿透。
//! **播放条不是复制品**：Root 在沉浸态不生成 mini bar，沉浸页渲染同一个
//! `PlayerBarView` Entity，因此控件位置与功能完全不变，只有背景变成全屏。
//! 右下角控制簇可切换播放条的显隐，以及打开歌词显示菜单。

use std::sync::Arc;

use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt, App, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::base::config::{Config, LyricsDisplayMode, LyricsMode};
use crate::ui::components::common::{HoverTracker, IconButtonSpec, icon_button};
use crate::ui::components::lyrics_view::LyricsView;
use crate::ui::components::now_playing::{TrackTextLayout, cover_art, track_info};
use crate::ui::components::player_bar::PlayerBarView;
use crate::ui::context::ThemeTokens;
use crate::ui::icons;
use crate::ui::state::NowPlayingState;
use crate::ui::theme::cubic_bezier;

const IMMERSIVE_COVER_SIZE: f32 = 360.0;
const IMMERSIVE_COVER_ONLY_SIZE: f32 = 420.0;
const IMMERSIVE_INFO_WIDTH: f32 = 520.0;
const IMMERSIVE_LYRICS_ONLY_WIDTH: f32 = 600.0;
const BAR_HEIGHT: f32 = 72.0;

/// 沉浸页显示布局（AppUI v1）：默认专辑 + 歌词双栏，可切换仅封面 / 仅歌词。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ImmersiveLayout {
    #[default]
    Split,
    CoverOnly,
    LyricsOnly,
}

type ViewCallback = Arc<dyn Fn(&mut App) + 'static>;

pub struct ImmersiveView {
    state: Entity<NowPlayingState>,
    lyrics: Entity<LyricsView>,
    player_bar: Entity<PlayerBarView>,
    config: Entity<Config>,
    tokens: ThemeTokens,
    on_exit: ViewCallback,
    on_toggle_mode: ViewCallback,
    on_toggle_display: ViewCallback,
    /// 底部播放条（含进度条）是否显示；会话内状态，不写配置。
    controls_visible: bool,
    menu_open: bool,
    layout: ImmersiveLayout,
    /// 按钮的悬停跟踪器，供悬停渐变使用。
    hover_tracker: HoverTracker,
}

impl ImmersiveView {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        state: Entity<NowPlayingState>,
        lyrics: Entity<LyricsView>,
        player_bar: Entity<PlayerBarView>,
        config: Entity<Config>,
        tokens: ThemeTokens,
        on_exit: impl Fn(&mut App) + 'static,
        on_toggle_mode: impl Fn(&mut App) + 'static,
        on_toggle_display: impl Fn(&mut App) + 'static,
    ) -> Self {
        Self {
            state,
            lyrics,
            player_bar,
            config,
            tokens,
            on_exit: Arc::new(on_exit),
            on_toggle_mode: Arc::new(on_toggle_mode),
            on_toggle_display: Arc::new(on_toggle_display),
            controls_visible: true,
            menu_open: false,
            layout: ImmersiveLayout::Split,
            hover_tracker: HoverTracker::default(),
        }
    }

    /// 菜单的选中态直接读 Config，变化后只重绘本组件。
    pub(crate) fn watch_config(&mut self, cx: &mut Context<Self>) {
        cx.observe(&self.config, |_, _, cx| cx.notify()).detach();
    }

    pub(crate) fn update_tokens(&mut self, tokens: ThemeTokens, cx: &mut Context<Self>) {
        if self.tokens.font_scale != tokens.font_scale
            || self.tokens.accent != tokens.accent
            || self.tokens.foreground != tokens.foreground
            || self.tokens.muted_foreground != tokens.muted_foreground
            || self.tokens.surface != tokens.surface
        {
            self.tokens = tokens;
            cx.notify();
        }
    }

    fn toggle_controls(&mut self, cx: &mut Context<Self>) {
        self.controls_visible = !self.controls_visible;
        self.menu_open = false;
        cx.notify();
    }

    /// 退出沉浸态。
    ///
    /// 这里**不做淡出**：覆盖层必须在同一帧卸载，否则「先置 closing、等定时器
    /// 再卸载」的写法一旦定时器或回调没跑成，就会留下一个透明但 occlude 的
    /// 覆盖层，把主界面（包括播放条）挡在后面，表现为"退出后界面没了"。
    /// 进场动画保留，退场直接切，宁可少一段动画也不能把界面弄丢。
    fn begin_exit(&mut self, cx: &mut Context<Self>) {
        let exit = Arc::clone(&self.on_exit);
        exit(cx);
    }

    /// 记录按钮悬停变化，只影响按钮底色。
    fn set_hovered_button(&mut self, id: Option<&'static str>, cx: &mut Context<Self>) {
        if self.hover_tracker.update(id) {
            cx.notify();
        }
    }

    fn close_menu(&mut self, cx: &mut Context<Self>) {
        self.menu_open = false;
        cx.notify();
    }
}

impl Render for ImmersiveView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.tokens;
        let viewport_height = f32::from(window.viewport_size().height);
        let this = cx.entity().clone();
        let toggle_mode = Arc::clone(&self.on_toggle_mode);
        let toggle_display = Arc::clone(&self.on_toggle_display);

        let hover_tracker = self.hover_tracker;
        let (mode, display) = {
            let config = self.config.read(cx);
            (config.lyrics_mode, config.lyrics_display_mode)
        };

        // 顶栏：无分割线；两个图标都走统一的 icon_button（tokens 控色 + hover + tooltip）。
        let header = div()
            .h(px(64.0))
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .px_6()
            .child(icon_button(
                &tokens,
                IconButtonSpec::new_data("immersive-exit", icons::CHEVRON_DOWN, "退出沉浸页")
                    .hit_size(34.0)
                    .icon_size(19.0),
                hover_tracker.state_for("immersive-exit"),
                {
                    let this = this.clone();
                    move |hovered, app| {
                        this.update(app, |view, cx| {
                            view.set_hovered_button(
                                if hovered {
                                    Some("immersive-exit")
                                } else {
                                    None
                                },
                                cx,
                            );
                        });
                    }
                },
                {
                    let this = this.clone();
                    move |_, app| {
                        this.update(app, |view, cx| view.begin_exit(cx));
                    }
                },
            ))
            .child(icon_button(
                &tokens,
                IconButtonSpec::new_data("immersive-to-main", icons::ARROW_RIGHT, "返回主界面")
                    .hit_size(34.0)
                    .icon_size(19.0),
                hover_tracker.state_for("immersive-to-main"),
                {
                    let this = this.clone();
                    move |hovered, app| {
                        this.update(app, |view, cx| {
                            view.set_hovered_button(
                                if hovered {
                                    Some("immersive-to-main")
                                } else {
                                    None
                                },
                                cx,
                            );
                        });
                    }
                },
                {
                    let this = this.clone();
                    move |_, app| {
                        this.update(app, |view, cx| view.begin_exit(cx));
                    }
                },
            ));

        let content = match self.layout {
            ImmersiveLayout::Split => div()
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .gap_10()
                .px_10()
                .pb(px(BAR_HEIGHT + 16.0))
                .child(cover_art(
                    &tokens,
                    self.state.read(cx),
                    IMMERSIVE_COVER_SIZE,
                ))
                .child(
                    div()
                        .w(px(IMMERSIVE_INFO_WIDTH))
                        .flex_none()
                        .flex()
                        .flex_col()
                        .justify_center()
                        .gap_6()
                        .child(track_info(
                            &tokens,
                            self.state.read(cx),
                            TrackTextLayout {
                                max_width: IMMERSIVE_INFO_WIDTH,
                                title_size: 34.0,
                                artist_size: 17.0,
                                album_size: 13.0,
                                centered: false,
                            },
                        ))
                        .child(
                            div()
                                .w_full()
                                .h(px(320.0))
                                .flex_none()
                                .child(self.lyrics.clone()),
                        ),
                )
                .into_any_element(),
            ImmersiveLayout::CoverOnly => div()
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_6()
                .px_10()
                .pb(px(BAR_HEIGHT + 16.0))
                .child(cover_art(
                    &tokens,
                    self.state.read(cx),
                    IMMERSIVE_COVER_ONLY_SIZE,
                ))
                .child(track_info(
                    &tokens,
                    self.state.read(cx),
                    TrackTextLayout {
                        max_width: 640.0,
                        title_size: 30.0,
                        artist_size: 16.0,
                        album_size: 13.0,
                        centered: true,
                    },
                ))
                .into_any_element(),
            ImmersiveLayout::LyricsOnly => div()
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .px_10()
                .pb(px(BAR_HEIGHT + 16.0))
                .child(
                    div()
                        .w(px(IMMERSIVE_LYRICS_ONLY_WIDTH))
                        .h_full()
                        .max_h(px(460.0))
                        .flex_none()
                        .child(self.lyrics.clone()),
                )
                .into_any_element(),
        };

        // 右下角控制簇：歌词设置 + 播放条显隐。始终浮在最上层，不受播放条显隐影响。
        let cluster_bottom = if self.controls_visible {
            px(BAR_HEIGHT + 12.0)
        } else {
            px(16.0)
        };
        let cluster = div()
            .absolute()
            .bottom(cluster_bottom)
            .right(px(20.0))
            .flex()
            .items_center()
            .gap_2()
            .child(icon_button(
                &tokens,
                IconButtonSpec::new_data(
                    "immersive-controls-toggle",
                    icons::PANEL_BOTTOM,
                    if self.controls_visible {
                        "隐藏播放控件"
                    } else {
                        "显示播放控件"
                    },
                )
                .hit_size(34.0)
                .icon_size(18.0),
                hover_tracker.state_for("immersive-controls-toggle"),
                {
                    let this = this.clone();
                    move |hovered, app| {
                        this.update(app, |view, cx| {
                            view.set_hovered_button(
                                if hovered {
                                    Some("immersive-controls-toggle")
                                } else {
                                    None
                                },
                                cx,
                            );
                        });
                    }
                },
                {
                    let this = this.clone();
                    move |_, app| {
                        this.update(app, |view, cx| view.toggle_controls(cx));
                    }
                },
            ))
            .child(icon_button(
                &tokens,
                IconButtonSpec::new_data("immersive-lyrics-menu", icons::TRANSLATE, "歌词显示设置")
                    .hit_size(34.0)
                    .icon_size(18.0),
                hover_tracker.state_for("immersive-lyrics-menu"),
                {
                    let this = this.clone();
                    move |hovered, app| {
                        this.update(app, |view, cx| {
                            view.set_hovered_button(
                                if hovered {
                                    Some("immersive-lyrics-menu")
                                } else {
                                    None
                                },
                                cx,
                            );
                        });
                    }
                },
                {
                    let this = this.clone();
                    move |_, app| {
                        this.update(app, |view, cx| {
                            view.menu_open = !view.menu_open;
                            cx.notify();
                        });
                    }
                },
            ));

        let mut root = div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .occlude()
            .flex()
            .flex_col()
            .bg(tokens.background)
            .child(header)
            .child(content);

        if self.controls_visible {
            root = root.child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .h(px(BAR_HEIGHT))
                    .child(self.player_bar.clone()),
            );
        }

        root = root.child(cluster);

        if self.menu_open {
            let mut items: Vec<gpui_kit::AnyElement> = Vec::new();

            for (label, value) in [
                ("双栏 · 专辑与歌词", ImmersiveLayout::Split),
                ("仅显示封面", ImmersiveLayout::CoverOnly),
                ("仅显示歌词", ImmersiveLayout::LyricsOnly),
            ] {
                let this = this.clone();
                let selected = self.layout == value;
                items.push(
                    menu_row(&tokens, label, icons::LYRICS_LINE, selected, move |app| {
                        this.update(app, |view, cx| {
                            view.layout = value;
                            view.close_menu(cx);
                        });
                    })
                    .into_any_element(),
                );
            }
            items.push(
                div()
                    .h(px(1.0))
                    .w_full()
                    .my_1()
                    .bg(tokens.border)
                    .into_any_element(),
            );

            for (label, value) in [
                ("原文", LyricsDisplayMode::Original),
                ("双语", LyricsDisplayMode::Bilingual),
                ("翻译", LyricsDisplayMode::Translation),
            ] {
                let this = this.clone();
                let toggle = Arc::clone(&toggle_display);
                let selected = display == value;
                items.push(
                    menu_row(&tokens, label, icons::TRANSLATE, selected, move |app| {
                        toggle(app);
                        this.update(app, |view, cx| view.close_menu(cx));
                    })
                    .into_any_element(),
                );
            }
            items.push(
                div()
                    .h(px(1.0))
                    .w_full()
                    .my_1()
                    .bg(tokens.border)
                    .into_any_element(),
            );
            for (label, value) in [("逐行", LyricsMode::Line), ("逐字", LyricsMode::Word)] {
                let this = this.clone();
                let toggle = Arc::clone(&toggle_mode);
                let selected = mode == value;
                let icon = match value {
                    LyricsMode::Line => icons::LYRICS_LINE,
                    LyricsMode::Word => icons::LYRICS_WORD,
                };
                items.push(
                    menu_row(&tokens, label, icon, selected, move |app| {
                        toggle(app);
                        this.update(app, |view, cx| view.close_menu(cx));
                    })
                    .into_any_element(),
                );
            }

            root = root.child(
                div()
                    .absolute()
                    .bottom(px(BAR_HEIGHT + 56.0))
                    .right(px(20.0))
                    .w(px(210.0))
                    .occlude()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_2()
                    .rounded(px(10.0))
                    .border(px(1.0))
                    .border_color(tokens.border)
                    .bg(tokens.surface)
                    .children(items),
            );
        }

        // 铃音 PlayerDetail 的配方：600ms、cubic-bezier(0.22, 1, 0.36, 1)、
        // translateY(100%) → 0 同时 opacity 0 → 1。
        //
        // GPUI 的 Div 没有 transform，位移只能改 `top`；为了让盒子尺寸不变，
        // `bottom` 同时反向偏移同样的距离（top = d, bottom = -d 时高度不变）。
        let slide = std::rc::Rc::new(cubic_bezier(0.22, 1.0, 0.36, 1.0));
        root.with_animation(
            "immersive-fade-in",
            Animation::new(std::time::Duration::from_millis(600)).with_easing({
                let slide = std::rc::Rc::clone(&slide);
                move |delta| slide(delta)
            }),
            move |el, delta| {
                let offset = viewport_height * (1.0 - delta);
                el.top(px(offset)).bottom(px(-offset)).opacity(delta)
            },
        )
    }
}

fn menu_row(
    tokens: &ThemeTokens,
    label: &'static str,
    icon: &'static [u8],
    selected: bool,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    div()
        .id(SharedString::from(format!("lyrics-menu-{label}")))
        .h(px(30.0))
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .px_2()
        .rounded(px(6.0))
        .text_size(tokens.font_caption())
        .text_color(if selected {
            tokens.accent
        } else {
            tokens.foreground
        })
        .cursor_pointer()
        .hover(move |style| style.bg(tokens.foreground.opacity(0.08)))
        .on_click(move |_, _, app| on_click(app))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(Icon::default().data(icon).with_size(px(16.0)))
                .child(label),
        )
        .when(selected, |this| {
            this.child(Icon::default().data(icons::CHECK).with_size(px(16.0)))
        })
}
