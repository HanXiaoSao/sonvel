//! 沉浸式全屏播放页。
//!
//! 作为 Root 的绝对定位覆盖层铺满整个窗口：背景不透明、事件不穿透。
//! **播放条不是复制品**：Root 在沉浸态不生成 mini bar，沉浸页渲染同一个
//! `PlayerBarView` Entity，因此控件位置与功能完全不变，只有背景变成全屏。
//! 右下角控制簇（AppUI v1）：播放条显隐、队列抽屉、播放页设置列表。
//! 设置列表含显示布局（双栏 / 仅封面 / 仅歌词）、封面旋转与歌词样式
//! （字号 / 行距 / 对齐 / 内容模式 / 逐行逐字 / 高亮色 / 重置），全部写入 Config。

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt, App, Context, DispatchPhase, Entity, InteractiveElement, IntoElement,
    MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, canvas, div, px, relative,
};

use crate::base::config::{Config, LyricsAlign, LyricsDisplayMode, LyricsMode};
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
const MENU_WIDTH: f32 = 306.0;
/// 歌词字号设置范围（px）。
const LYRIC_FONT_MIN: f32 = 15.0;
const LYRIC_FONT_MAX: f32 = 30.0;
/// 歌词行距倍率范围。
const LYRIC_SPACING_MIN: f32 = 1.0;
const LYRIC_SPACING_MAX: f32 = 2.2;
/// 高亮颜色预设（AppUI v1 播放页设置）：(色值, 名称)。
const LYRIC_HIGHLIGHT_PRESETS: [(&str, &str); 4] = [
    ("#D6F26B", "青柠"),
    ("#FF9A62", "珊瑚"),
    ("#7DB7FF", "天蓝"),
    ("#F2C879", "暖金"),
];

/// 沉浸页显示布局（AppUI v1）：默认专辑 + 歌词双栏，可切换仅封面 / 仅歌词。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ImmersiveLayout {
    #[default]
    Split,
    CoverOnly,
    LyricsOnly,
}

/// 设置列表里可拖动的两个滑块。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LyricSlider {
    FontSize,
    LineSpacing,
}

type ViewCallback = Arc<dyn Fn(&mut App) + 'static>;

pub struct ImmersiveView {
    state: Entity<NowPlayingState>,
    lyrics: Entity<LyricsView>,
    player_bar: Entity<PlayerBarView>,
    config: Entity<Config>,
    tokens: ThemeTokens,
    on_exit: ViewCallback,
    on_toggle_queue: ViewCallback,
    /// 底部播放条（含进度条）是否显示；会话内状态，不写配置。
    controls_visible: bool,
    menu_open: bool,
    layout: ImmersiveLayout,
    /// 正在拖动的歌词样式滑块；窗口级鼠标事件靠它判断是否接管。
    dragging_slider: Option<LyricSlider>,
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
        on_toggle_queue: impl Fn(&mut App) + 'static,
    ) -> Self {
        Self {
            state,
            lyrics,
            player_bar,
            config,
            tokens,
            on_exit: Arc::new(on_exit),
            on_toggle_queue: Arc::new(on_toggle_queue),
            controls_visible: true,
            menu_open: false,
            layout: ImmersiveLayout::Split,
            dragging_slider: None,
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

    /// 修改并保存配置；`Config` 的观察者会驱动 LyricsView 同步刷新。
    fn mutate_config(&mut self, cx: &mut Context<Self>, mutate: impl FnOnce(&mut Config)) {
        self.config.update(cx, |config, _| {
            mutate(config);
            if let Err(error) = config.save() {
                tracing::warn!(error = %error, "failed to persist playback page setting");
            }
        });
        cx.notify();
    }

    fn apply_slider(&mut self, slider: LyricSlider, fraction: f32, cx: &mut Context<Self>) {
        let fraction = fraction.clamp(0.0, 1.0);
        match slider {
            LyricSlider::FontSize => {
                let value = (LYRIC_FONT_MIN + fraction * (LYRIC_FONT_MAX - LYRIC_FONT_MIN)).round();
                self.mutate_config(cx, |config| config.lyric_font_size = value);
            }
            LyricSlider::LineSpacing => {
                let value = ((LYRIC_SPACING_MIN
                    + fraction * (LYRIC_SPACING_MAX - LYRIC_SPACING_MIN))
                    * 10.0)
                    .round()
                    / 10.0;
                self.mutate_config(cx, |config| config.lyric_line_spacing = value);
            }
        }
    }

    fn reset_lyric_style(&mut self, cx: &mut Context<Self>) {
        self.mutate_config(cx, |config| {
            config.lyric_font_size = 20.0;
            config.lyric_line_spacing = 1.4;
            config.lyric_align = LyricsAlign::Left;
            config.lyric_offset_ms = 0;
            config.lyric_active_color = None;
            config.lyrics_display_mode = LyricsDisplayMode::Original;
            config.lyrics_mode = LyricsMode::Line;
            config.lyric_cover_spin = false;
        });
    }
}

/// 设置列表读取的一份配置快照。
#[derive(Clone)]
struct MenuSnapshot {
    mode: LyricsMode,
    display: LyricsDisplayMode,
    font_size: f32,
    line_spacing: f32,
    align: LyricsAlign,
    offset_ms: i32,
    cover_spin: bool,
    active_color: Option<String>,
}

impl Render for ImmersiveView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.tokens;
        let viewport_height = f32::from(window.viewport_size().height);
        let this = cx.entity().clone();
        let toggle_queue = Arc::clone(&self.on_toggle_queue);

        let hover_tracker = self.hover_tracker;
        let snapshot = {
            let config = self.config.read(cx);
            MenuSnapshot {
                mode: config.lyrics_mode,
                display: config.lyrics_display_mode,
                font_size: config.lyric_font_size,
                line_spacing: config.lyric_line_spacing,
                align: config.lyric_align,
                offset_ms: config.lyric_offset_ms,
                cover_spin: config.lyric_cover_spin,
                active_color: config.lyric_active_color.clone(),
            }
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

        // 右下角控制簇：播放条显隐 + 队列 + 播放页设置。始终浮在最上层，不受播放条显隐影响。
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
                IconButtonSpec::new_data("immersive-queue-toggle", icons::QUEUE, "播放队列")
                    .hit_size(34.0)
                    .icon_size(18.0),
                hover_tracker.state_for("immersive-queue-toggle"),
                {
                    let this = this.clone();
                    move |hovered, app| {
                        this.update(app, |view, cx| {
                            view.set_hovered_button(
                                if hovered {
                                    Some("immersive-queue-toggle")
                                } else {
                                    None
                                },
                                cx,
                            );
                        });
                    }
                },
                {
                    let toggle = Arc::clone(&toggle_queue);
                    move |_, app| toggle(app)
                },
            ))
            .child(icon_button(
                &tokens,
                IconButtonSpec::new_data("immersive-lyrics-menu", icons::SETTINGS, "播放页设置")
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
            let menu = build_menu(&tokens, &this, &snapshot, self.layout);
            root = root.child(
                div()
                    .absolute()
                    .bottom(if self.controls_visible {
                        px(BAR_HEIGHT + 56.0)
                    } else {
                        px(64.0)
                    })
                    .right(px(20.0))
                    .w(px(MENU_WIDTH))
                    .occlude()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .p(px(10.0))
                    .rounded(px(12.0))
                    .border(px(1.0))
                    .border_color(tokens.palette.border)
                    .bg(tokens.palette.surface)
                    .child(menu),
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

/// 组装播放页设置列表（显示布局 / 封面旋转 / 歌词样式）。
fn build_menu(
    tokens: &ThemeTokens,
    this: &Entity<ImmersiveView>,
    snapshot: &MenuSnapshot,
    current_layout: ImmersiveLayout,
) -> gpui_kit::AnyElement {
    let tokens = *tokens;
    let mut items: Vec<gpui_kit::AnyElement> = Vec::new();

    items.push(menu_title(&tokens, "播放页设置").into_any_element());

    // 显示布局：三选一，选中后自动收起列表（与原型一致）。
    items.push(menu_caption(&tokens, "显示布局").into_any_element());
    for (label, icon, layout) in [
        ("双栏 · 专辑与歌词", icons::LAYOUT, ImmersiveLayout::Split),
        ("仅显示封面", icons::IMAGE, ImmersiveLayout::CoverOnly),
        ("仅显示歌词", icons::TYPE, ImmersiveLayout::LyricsOnly),
    ] {
        let this = this.clone();
        let selected = current_layout == layout;
        items.push(
            menu_row(&tokens, label, icon, selected, move |app| {
                this.update(app, |view, cx| {
                    view.layout = layout;
                    view.close_menu(cx);
                });
            })
            .into_any_element(),
        );
    }

    // 封面旋转开关。
    items.push(menu_separator(&tokens).into_any_element());
    items.push(
        menu_toggle_row(&tokens, "封面旋转", snapshot.cover_spin, {
            let this = this.clone();
            move |app| {
                this.update(app, |view, cx| {
                    view.mutate_config(cx, |config| {
                        config.lyric_cover_spin = !config.lyric_cover_spin;
                    });
                });
            }
        })
        .into_any_element(),
    );

    // 歌词样式：标题 + 重置。
    items.push(menu_separator(&tokens).into_any_element());
    let reset_this = this.clone();
    items.push(
        menu_title_with_reset(&tokens, "歌词样式", move |app| {
            reset_this.update(app, |view, cx| view.reset_lyric_style(cx));
        })
        .into_any_element(),
    );

    // 字号滑块。
    let font_fraction = (snapshot.font_size - LYRIC_FONT_MIN) / (LYRIC_FONT_MAX - LYRIC_FONT_MIN);
    items.push(
        menu_slider_row(
            &tokens,
            "字号",
            &format!("{} px", snapshot.font_size.round() as i32),
            this.clone(),
            LyricSlider::FontSize,
            "lyric-size-slider",
            font_fraction,
        )
        .into_any_element(),
    );

    // 行距滑块。
    let spacing_fraction =
        (snapshot.line_spacing - LYRIC_SPACING_MIN) / (LYRIC_SPACING_MAX - LYRIC_SPACING_MIN);
    items.push(
        menu_slider_row(
            &tokens,
            "行距",
            &format!("{:.1} ×", snapshot.line_spacing),
            this.clone(),
            LyricSlider::LineSpacing,
            "lyric-spacing-slider",
            spacing_fraction,
        )
        .into_any_element(),
    );

    // 歌词偏移：步进 100 ms（正数延后、负数提前）。
    let minus_this = this.clone();
    let plus_this = this.clone();
    let offset_label = if snapshot.offset_ms == 0 {
        "0 ms".to_owned()
    } else {
        format!("{:+} ms", snapshot.offset_ms)
    };
    items.push(
        div()
            .flex()
            .items_center()
            .justify_between()
            .px(px(6.0))
            .pt(px(4.0))
            .pb(px(2.0))
            .child(
                div()
                    .text_size(tokens.font_caption())
                    .text_color(tokens.palette.text_2)
                    .child("歌词偏移"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(offset_step_button(
                        &tokens,
                        "lyric-offset-minus",
                        "-",
                        move |app| {
                            minus_this.update(app, |view, cx| {
                                view.mutate_config(cx, |config| {
                                    config.lyric_offset_ms =
                                        (config.lyric_offset_ms - 100).clamp(-5000, 5000);
                                });
                            });
                        },
                    ))
                    .child(
                        div()
                            .w(px(58.0))
                            .flex()
                            .justify_center()
                            .when_some(tokens.font_mono, |this, mono| this.font_family(mono))
                            .text_size(tokens.font_caption())
                            .text_color(tokens.palette.text)
                            .child(offset_label),
                    )
                    .child(offset_step_button(
                        &tokens,
                        "lyric-offset-plus",
                        "+",
                        move |app| {
                            plus_this.update(app, |view, cx| {
                                view.mutate_config(cx, |config| {
                                    config.lyric_offset_ms =
                                        (config.lyric_offset_ms + 100).clamp(-5000, 5000);
                                });
                            });
                        },
                    )),
            )
            .into_any_element(),
    );

    // 对齐：左对齐 / 居中。
    items.push(menu_caption(&tokens, "对齐").into_any_element());
    items.push(
        menu_segmented(
            &tokens,
            "lyric-align",
            &[
                ("左对齐", snapshot.align == LyricsAlign::Left),
                ("居中", snapshot.align == LyricsAlign::Center),
            ],
            {
                let this = this.clone();
                move |index, app| {
                    let align = if index == 1 {
                        LyricsAlign::Center
                    } else {
                        LyricsAlign::Left
                    };
                    this.update(app, |view, cx| {
                        view.mutate_config(cx, |config| config.lyric_align = align);
                    });
                }
            },
        )
        .into_any_element(),
    );

    // 歌词内容：原文 / 双语 / 翻译。
    items.push(menu_caption(&tokens, "内容").into_any_element());
    items.push(
        menu_segmented(
            &tokens,
            "lyric-content",
            &[
                ("原文", snapshot.display == LyricsDisplayMode::Original),
                ("双语", snapshot.display == LyricsDisplayMode::Bilingual),
                ("翻译", snapshot.display == LyricsDisplayMode::Translation),
            ],
            {
                let this = this.clone();
                move |index, app| {
                    let target = match index {
                        1 => LyricsDisplayMode::Bilingual,
                        2 => LyricsDisplayMode::Translation,
                        _ => LyricsDisplayMode::Original,
                    };
                    this.update(app, |view, cx| {
                        if view.config.read(cx).lyrics_display_mode == target {
                            return;
                        }
                        view.mutate_config(cx, |config| config.lyrics_display_mode = target);
                    });
                }
            },
        )
        .into_any_element(),
    );

    // 逐行 / 逐字。
    items.push(
        menu_segmented(
            &tokens,
            "lyric-mode",
            &[
                ("逐行", snapshot.mode == LyricsMode::Line),
                ("逐字", snapshot.mode == LyricsMode::Word),
            ],
            {
                let this = this.clone();
                move |index, app| {
                    let target = if index == 1 {
                        LyricsMode::Word
                    } else {
                        LyricsMode::Line
                    };
                    this.update(app, |view, cx| {
                        if view.config.read(cx).lyrics_mode == target {
                            return;
                        }
                        view.mutate_config(cx, |config| config.lyrics_mode = target);
                    });
                }
            },
        )
        .into_any_element(),
    );

    // 高亮颜色：跟随主题 + 4 个预设。
    let swatch_this = this.clone();
    let active_color = snapshot.active_color.clone();
    items.push(
        div()
            .flex()
            .items_center()
            .justify_between()
            .pt(px(6.0))
            .pb(px(2.0))
            .child(
                div()
                    .text_size(tokens.font_caption())
                    .text_color(tokens.palette.text_2)
                    .child("高亮颜色"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(highlight_swatch(
                        &tokens,
                        "theme",
                        tokens.palette.accent,
                        active_color.is_none(),
                        {
                            let this = swatch_this.clone();
                            move |app| {
                                this.update(app, |view, cx| {
                                    view.mutate_config(cx, |config| {
                                        config.lyric_active_color = None;
                                    });
                                });
                            }
                        },
                    ))
                    .children(LYRIC_HIGHLIGHT_PRESETS.iter().map(|(hex, name)| {
                        let selected = active_color
                            .as_deref()
                            .is_some_and(|value| value.eq_ignore_ascii_case(hex));
                        let value = (*hex).to_owned();
                        let this = swatch_this.clone();
                        let color = crate::ui::context::resolve_lyric_color(
                            Some(hex),
                            tokens.palette.accent,
                        );
                        highlight_swatch(&tokens, name, color, selected, move |app| {
                            this.update(app, |view, cx| {
                                view.mutate_config(cx, |config| {
                                    config.lyric_active_color = Some(value.clone());
                                });
                            });
                        })
                    })),
            )
            .into_any_element(),
    );

    div()
        .flex()
        .flex_col()
        .gap(px(1.0))
        .children(items)
        .into_any_element()
}

fn menu_title(tokens: &ThemeTokens, label: &'static str) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .px(px(6.0))
        .pt(px(2.0))
        .pb(px(4.0))
        .child(
            div()
                .text_size(tokens.font_small())
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(tokens.palette.text)
                .child(label),
        )
}

fn menu_title_with_reset(
    tokens: &ThemeTokens,
    label: &'static str,
    on_reset: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .px(px(6.0))
        .pt(px(2.0))
        .pb(px(4.0))
        .child(
            div()
                .text_size(tokens.font_small())
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(tokens.palette.text)
                .child(label),
        )
        .child(
            div()
                .id("immersive-lyric-reset")
                .px(px(6.0))
                .py(px(2.0))
                .rounded(px(5.0))
                .text_size(tokens.font_caption())
                .text_color(tokens.palette.accent)
                .cursor_pointer()
                .hover(move |style| style.bg(tokens.hover))
                .on_click(move |_, _, app| on_reset(app))
                .child("重置"),
        )
}

fn menu_caption(tokens: &ThemeTokens, label: &'static str) -> impl IntoElement {
    div()
        .px(px(6.0))
        .pt(px(4.0))
        .pb(px(2.0))
        .text_size(tokens.font_micro())
        .text_color(tokens.palette.text_3)
        .child(label)
}

fn menu_separator(tokens: &ThemeTokens) -> impl IntoElement {
    div()
        .h(px(1.0))
        .w_full()
        .my(px(5.0))
        .bg(tokens.palette.border)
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
        .px(px(8.0))
        .rounded(px(7.0))
        .text_size(tokens.font_caption())
        .text_color(if selected {
            tokens.palette.accent
        } else {
            tokens.palette.text
        })
        .cursor_pointer()
        .hover(move |style| style.bg(tokens.hover))
        .on_click(move |_, _, app| on_click(app))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(Icon::default().data(icon).with_size(px(15.0)))
                .child(label),
        )
        .when(selected, |this| {
            this.child(Icon::default().data(icons::CHECK).with_size(px(15.0)))
        })
}

fn menu_toggle_row(
    tokens: &ThemeTokens,
    label: &'static str,
    on: bool,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    div()
        .id(SharedString::from(format!("lyrics-menu-toggle-{label}")))
        .h(px(30.0))
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .px(px(8.0))
        .rounded(px(7.0))
        .cursor_pointer()
        .hover(move |style| style.bg(tokens.hover))
        .on_click(move |_, _, app| on_click(app))
        .child(
            div()
                .text_size(tokens.font_caption())
                .text_color(tokens.palette.text)
                .child(label),
        )
        .child(toggle_switch(&tokens, on))
}

/// 只读展示用的小开关（点击由外层整行接管）。
fn toggle_switch(tokens: &ThemeTokens, on: bool) -> impl IntoElement {
    const TRACK_W: f32 = 34.0;
    const TRACK_H: f32 = 19.0;
    const KNOB: f32 = 15.0;
    div()
        .flex_none()
        .w(px(TRACK_W))
        .h(px(TRACK_H))
        .relative()
        .rounded_full()
        .bg(if on {
            tokens.palette.accent
        } else {
            tokens.palette.text.opacity(0.20)
        })
        .child(
            div()
                .absolute()
                .top(px(2.0))
                .left(px(if on { TRACK_W - KNOB - 2.0 } else { 2.0 }))
                .size(px(KNOB))
                .rounded_full()
                .bg(tokens.palette.bg),
        )
}

fn menu_segmented(
    tokens: &ThemeTokens,
    id: &'static str,
    options: &[(&'static str, bool)],
    on_pick: impl Fn(usize, &mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    let on_pick = Rc::new(on_pick);
    let buttons = options
        .iter()
        .enumerate()
        .map(|(index, (label, selected))| {
            let on_pick = Rc::clone(&on_pick);
            let selected = *selected;
            let label = *label;
            div()
                .id(SharedString::from(format!("{id}-{index}")))
                .flex_1()
                .h(px(26.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(7.0))
                .cursor_pointer()
                .text_size(tokens.font_caption())
                .when(selected, |this| {
                    this.bg(tokens.palette.surface_3)
                        .text_color(tokens.palette.text)
                })
                .when(!selected, |this| {
                    this.text_color(tokens.palette.text_3)
                        .hover(move |style| style.text_color(tokens.palette.text))
                })
                .on_click(move |_, _, app| on_pick(index, app))
                .child(label)
        });
    div()
        .w_full()
        .flex()
        .gap(px(2.0))
        .p(px(3.0))
        .rounded(px(10.0))
        .border(px(1.0))
        .border_color(tokens.palette.border)
        .bg(tokens.palette.surface_2)
        .children(buttons)
}

fn menu_slider_row(
    tokens: &ThemeTokens,
    label: &'static str,
    value_text: &str,
    view: Entity<ImmersiveView>,
    slider: LyricSlider,
    id: &'static str,
    fraction: f32,
) -> impl IntoElement {
    let tokens = *tokens;
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .px(px(6.0))
        .pt(px(4.0))
        .pb(px(2.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(tokens.font_caption())
                        .text_color(tokens.palette.text_2)
                        .child(label),
                )
                .child(
                    div()
                        .text_size(tokens.font_caption())
                        .when_some(tokens.font_mono, |this, mono| this.font_family(mono))
                        .text_color(tokens.palette.text)
                        .child(value_text.to_owned()),
                ),
        )
        .child(style_slider(&tokens, view, slider, id, fraction))
}

/// 紧凑横向滑块：点击定位 + 按住拖动，窗口级鼠标捕获与音量滑块同一套机制。
fn style_slider(
    tokens: &ThemeTokens,
    view: Entity<ImmersiveView>,
    slider: LyricSlider,
    id: &'static str,
    fraction: f32,
) -> impl IntoElement {
    let tokens = *tokens;
    let fraction = fraction.clamp(0.0, 1.0);
    let bounds = Rc::new(Cell::new((0.0_f32, 1.0_f32)));
    let prepaint_bounds = Rc::clone(&bounds);
    let paint_bounds = Rc::clone(&bounds);
    let down_bounds = Rc::clone(&bounds);

    let move_view = view.clone();
    let up_view = view.clone();
    let down_view = view;

    div()
        .id(id)
        .relative()
        .w_full()
        .h(px(18.0))
        .flex()
        .items_center()
        .cursor_pointer()
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(7.0))
                .h(px(4.0))
                .rounded_full()
                .bg(tokens.palette.surface_3),
        )
        .child(
            div()
                .absolute()
                .left_0()
                .top(px(7.0))
                .w(relative(fraction))
                .h(px(4.0))
                .rounded_full()
                .bg(tokens.palette.accent),
        )
        .child(
            div()
                .absolute()
                .top(px(3.0))
                .left(relative(fraction))
                .ml(px(-6.0))
                .size(px(12.0))
                .rounded_full()
                .bg(tokens.palette.text)
                .border(px(1.0))
                .border_color(tokens.palette.border_strong),
        )
        .child(
            canvas(
                move |bounds, _, _| {
                    prepaint_bounds.set((bounds.origin.x.as_f32(), bounds.size.width.as_f32()));
                },
                move |_, _, window, _| {
                    let (left, width) = paint_bounds.get();
                    let move_view = move_view.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, app| {
                        if phase != DispatchPhase::Capture || !event.dragging() {
                            return;
                        }
                        if move_view.read(app).dragging_slider != Some(slider) {
                            return;
                        }
                        let fraction = slider_fraction(event.position.x.as_f32(), left, width);
                        move_view.update(app, |view, cx| view.apply_slider(slider, fraction, cx));
                    });

                    let up_view = up_view.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, app| {
                        if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                            return;
                        }
                        if up_view.read(app).dragging_slider == Some(slider) {
                            up_view.update(app, |view, cx| {
                                view.dragging_slider = None;
                                cx.notify();
                            });
                        }
                    });
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .on_mouse_down(MouseButton::Left, move |event, _, app| {
            let (left, width) = down_bounds.get();
            let fraction = slider_fraction(event.position.x.as_f32(), left, width);
            down_view.update(app, |view, cx| {
                view.dragging_slider = Some(slider);
                view.apply_slider(slider, fraction, cx);
            });
        })
}

fn slider_fraction(mouse_x: f32, bar_left: f32, bar_width: f32) -> f32 {
    ((mouse_x - bar_left) / bar_width.max(1.0)).clamp(0.0, 1.0)
}

fn offset_step_button(
    tokens: &ThemeTokens,
    id: &'static str,
    label: &'static str,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    div()
        .id(id)
        .size(px(22.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.0))
        .border(px(1.0))
        .border_color(tokens.palette.border)
        .bg(tokens.palette.surface_2)
        .text_size(tokens.font_caption())
        .text_color(tokens.palette.text_2)
        .cursor_pointer()
        .hover(move |style| {
            style
                .border_color(tokens.palette.border_strong)
                .text_color(tokens.palette.text)
        })
        .on_click(move |_, _, app| on_click(app))
        .child(label)
}

fn highlight_swatch(
    tokens: &ThemeTokens,
    name: &'static str,
    color: gpui_kit::Hsla,
    selected: bool,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens;
    div()
        .id(SharedString::from(format!("lyric-highlight-{name}")))
        .size(px(20.0))
        .rounded_full()
        .bg(color)
        .border(px(if selected { 2.0 } else { 1.0 }))
        .border_color(if selected {
            tokens.palette.text
        } else {
            tokens.palette.border
        })
        .cursor_pointer()
        .hover(move |style| style.border_color(tokens.palette.text.opacity(0.7)))
        .on_click(move |_, _, app| on_click(app))
}
