//! 沉浸式全屏播放页（AppUI v1 `now-playing.html` 1:1 视觉）。
//!
//! 背景为深色渐变光晕；顶栏 62px 含返回 + 「Now Playing · 正在播放」+ 全屏 / 主题 / 窗口控制；
//! 主体左右两栏：左列封面光晕、标题、信息 chips、进度条、控制按钮与次操作；
//! 右列歌词；底部提示与右下角圆形停靠按钮（队列 + 播放页设置列表）。
//! 视觉优先：控制按钮 / 次操作当前为空占位，不改动既有播放语义。

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt, App, Context, DispatchPhase, Entity, FontWeight, InteractiveElement,
    IntoElement, MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, WindowControlArea, canvas, div, linear_color_stop,
    linear_gradient, px, relative, rgba,
};

use crate::base::config::{Config, LyricsAlign, LyricsDisplayMode, LyricsMode};
use crate::ui::components::common::{HoverTracker, IconButtonSpec, icon_button};
use crate::ui::components::lyrics_view::LyricsView;
use crate::ui::components::now_playing::cover_art_with_radius;
use crate::ui::components::player_bar::PlayerBarState;
use crate::ui::components::progress_bar::ProgressBarView;
use crate::ui::context::ThemeTokens;
use crate::ui::format::format_time;
use crate::ui::icons;
use crate::ui::state::NowPlayingState;
use crate::ui::theme::cubic_bezier;

const MENU_WIDTH: f32 = 306.0;
const LYRIC_FONT_MIN: f32 = 15.0;
const LYRIC_FONT_MAX: f32 = 30.0;
const LYRIC_SPACING_MIN: f32 = 1.0;
const LYRIC_SPACING_MAX: f32 = 2.2;
const LYRIC_HIGHLIGHT_PRESETS: [(&str, &str); 4] = [
    ("#D6F26B", "青柠"),
    ("#FF9A62", "珊瑚"),
    ("#7DB7FF", "天蓝"),
    ("#F2C879", "暖金"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ImmersiveLayout {
    #[default]
    Split,
    CoverOnly,
    LyricsOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LyricSlider {
    FontSize,
    LineSpacing,
}

type ViewCallback = Arc<dyn Fn(&mut App) + 'static>;

pub struct ImmersiveView {
    state: Entity<NowPlayingState>,
    lyrics: Entity<LyricsView>,
    progress_bar: Entity<ProgressBarView>,
    bar_state: Entity<PlayerBarState>,
    config: Entity<Config>,
    tokens: ThemeTokens,
    on_exit: ViewCallback,
    on_toggle_queue: ViewCallback,
    on_toggle_theme: ViewCallback,
    on_toggle_play: ViewCallback,
    on_previous: ViewCallback,
    on_next: ViewCallback,
    on_cycle_mode: ViewCallback,
    on_like: ViewCallback,
    on_add_playlist: ViewCallback,
    on_track_info: ViewCallback,
    menu_open: bool,
    layout: ImmersiveLayout,
    dragging_slider: Option<LyricSlider>,
    hover_tracker: HoverTracker,
    /// 沉浸页闲置 5 秒后隐藏底部提示与停靠按钮；鼠标移动唤回。
    idle_hidden: bool,
    idle_seq: u64,
}

impl ImmersiveView {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        state: Entity<NowPlayingState>,
        lyrics: Entity<LyricsView>,
        progress_bar: Entity<ProgressBarView>,
        bar_state: Entity<PlayerBarState>,
        config: Entity<Config>,
        tokens: ThemeTokens,
        on_exit: impl Fn(&mut App) + 'static,
        on_toggle_queue: impl Fn(&mut App) + 'static,
        on_toggle_theme: impl Fn(&mut App) + 'static,
        on_toggle_play: impl Fn(&mut App) + 'static,
        on_previous: impl Fn(&mut App) + 'static,
        on_next: impl Fn(&mut App) + 'static,
        on_cycle_mode: impl Fn(&mut App) + 'static,
        on_like: impl Fn(&mut App) + 'static,
        on_add_playlist: impl Fn(&mut App) + 'static,
        on_track_info: impl Fn(&mut App) + 'static,
    ) -> Self {
        Self {
            state,
            lyrics,
            progress_bar,
            bar_state,
            config,
            tokens,
            on_exit: Arc::new(on_exit),
            on_toggle_queue: Arc::new(on_toggle_queue),
            on_toggle_theme: Arc::new(on_toggle_theme),
            on_toggle_play: Arc::new(on_toggle_play),
            on_previous: Arc::new(on_previous),
            on_next: Arc::new(on_next),
            on_cycle_mode: Arc::new(on_cycle_mode),
            on_like: Arc::new(on_like),
            on_add_playlist: Arc::new(on_add_playlist),
            on_track_info: Arc::new(on_track_info),
            menu_open: false,
            layout: ImmersiveLayout::Split,
            dragging_slider: None,
            hover_tracker: HoverTracker::default(),
            idle_hidden: false,
            idle_seq: 0,
        }
    }

    pub(crate) fn watch_config(&mut self, cx: &mut Context<Self>) {
        cx.observe(&self.config, |view, _, cx| {
            view.reset_idle_timer(cx);
        })
        .detach();
        // 播放进度 / 状态变化时刷新沉浸页时间码与播放图标。
        cx.observe(&self.bar_state, |_, _, cx| cx.notify()).detach();
        self.reset_idle_timer(cx);
    }

    /// 重置闲置计时：开启「闲置时隐藏底栏」时 5 秒无操作隐藏底部停靠区。
    fn reset_idle_timer(&mut self, cx: &mut Context<Self>) {
        self.idle_hidden = false;
        self.idle_seq = self.idle_seq.wrapping_add(1);
        let seq = self.idle_seq;
        if !self.config.read(cx).player_bar_idle_hide {
            cx.notify();
            return;
        }
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            executor.timer(std::time::Duration::from_secs(5)).await;
            let _ = this.update(cx, |view, cx| {
                if view.idle_seq == seq && view.config.read(cx).player_bar_idle_hide {
                    view.idle_hidden = true;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn update_tokens(&mut self, tokens: ThemeTokens, cx: &mut Context<Self>) {
        if self.tokens.font_scale != tokens.font_scale
            || self.tokens.accent != tokens.accent
            || self.tokens.foreground != tokens.foreground
            || self.tokens.muted_foreground != tokens.muted_foreground
            || self.tokens.surface != tokens.surface
            || self.tokens.is_dark != tokens.is_dark
        {
            self.tokens = tokens;
            cx.notify();
        }
    }

    fn begin_exit(&mut self, cx: &mut Context<Self>) {
        let exit = Arc::clone(&self.on_exit);
        exit(cx);
    }

    fn close_menu(&mut self, cx: &mut Context<Self>) {
        self.menu_open = false;
        cx.notify();
    }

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
        let cover_size = (f32::from(window.viewport_size().height) * 0.40).clamp(220.0, 348.0);
        let palette = tokens.palette;
        let this = cx.entity().clone();
        let toggle_queue = Arc::clone(&self.on_toggle_queue);
        let toggle_theme = Arc::clone(&self.on_toggle_theme);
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

        let is_dark = tokens.is_dark;
        let np_text = palette.text;
        let np_text_2 = palette.text_2;
        let np_text_3 = palette.text_3;
        let np_line = palette.border;
        let np_hover = palette.surface_hover;
        let np_bg = if is_dark {
            rgba(0x0B0C10FF)
        } else {
            rgba(0xEDEFF3FF)
        };
        let np_accent = palette.accent;
        // 背景模式与亮度：纯色模式用不透明底色覆盖光晕；其余模式按亮度叠加暗/亮遮罩。
        let (bg_mode, bg_brightness) = {
            let config = self.config.read(cx);
            (config.background_mode, config.background_brightness)
        };
        let bg_overlay: gpui_kit::Hsla = if bg_mode == crate::base::config::BackgroundMode::Solid {
            np_bg.into()
        } else {
            let alpha = ((1.0 - (bg_brightness.clamp(20.0, 80.0) / 100.0)) * 255.0).round() as u32;
            let rgb = if is_dark { 0x08090C00 } else { 0xF3F4F700 };
            gpui_kit::Hsla::from(rgba(rgb | alpha.clamp(16, 204)))
        };

        // ---- 背景：底色 + 斜向暖色 / 紫色光晕 + 两颗光球 + 底部压暗 ----
        let background = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(np_bg)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(linear_gradient(
                        122.0,
                        linear_color_stop(
                            if is_dark {
                                rgba(0xFF8A545C)
                            } else {
                                rgba(0xFF8A5470)
                            },
                            0.0,
                        ),
                        linear_color_stop(rgba(0x00000000), 1.0),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(linear_gradient(
                        304.0,
                        linear_color_stop(
                            if is_dark {
                                rgba(0x8B5CF65C)
                            } else {
                                rgba(0x8B5CF657)
                            },
                            0.0,
                        ),
                        linear_color_stop(rgba(0x00000000), 1.0),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .size(px(420.0))
                    .left(relative(0.08))
                    .top(relative(0.24))
                    .rounded_full()
                    .bg(rgba(0xFF8A5429)),
            )
            .child(
                div()
                    .absolute()
                    .size(px(360.0))
                    .right(relative(0.12))
                    .bottom(relative(0.08))
                    .rounded_full()
                    .bg(rgba(0x8B5CF62B)),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(linear_gradient(
                        180.0,
                        linear_color_stop(rgba(0x00000000), 0.0),
                        linear_color_stop(
                            if is_dark {
                                rgba(0x08090CC7)
                            } else {
                                rgba(0xF3F4F7D9)
                            },
                            1.0,
                        ),
                    )),
            )
            .child(div().absolute().top_0().left_0().size_full().bg(bg_overlay));

        // ---- 顶栏 62px ----
        let theme_icon = if is_dark {
            IconName::Sun
        } else {
            IconName::Moon
        };
        let theme_label = if is_dark {
            "切换到浅色"
        } else {
            "切换到深色"
        };
        let back_button = div()
            .id("immersive-inline-back")
            .size(px(38.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border(px(1.0))
            .border_color(np_line)
            .bg(if is_dark {
                rgba(0xFFFFFF0F)
            } else {
                rgba(0xFFFFFF80)
            })
            .text_color(np_text)
            .cursor_pointer()
            .hover(move |style| style.bg(np_hover))
            .on_click({
                let this = this.clone();
                move |_, _, app| {
                    this.update(app, |view, cx| view.begin_exit(cx));
                }
            })
            .child(
                Icon::default()
                    .data(icons::CHEVRON_LEFT)
                    .with_size(px(18.0)),
            );

        let header = div()
            .h(px(62.0))
            .w_full()
            .flex_none()
            .relative()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.0))
            .pl(px(18.0))
            .pr(px(22.0))
            .window_control_area(WindowControlArea::Drag)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .min_w(px(0.0))
                    .child(back_button)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(1.0))
                            .min_w(px(0.0))
                            .child(
                                div()
                                    .text_size(px(10.5 * tokens.font_scale))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(np_text_3)
                                    .child("NOW PLAYING · 正在播放"),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(13.0 * tokens.font_scale))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(np_text)
                                    .child("本地曲库 · 正在播放"),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        // 全屏
                        div()
                            .id("immersive-fullscreen")
                            .h(px(34.0))
                            .px(px(12.0))
                            .flex()
                            .items_center()
                            .gap(px(7.0))
                            .rounded(px(10.0))
                            .text_size(px(12.5 * tokens.font_scale))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(np_text_2)
                            .cursor_pointer()
                            .hover(move |style| style.bg(np_hover).text_color(np_text))
                            .on_click(move |_, window, _app| window.toggle_fullscreen())
                            .child(Icon::default().data(icons::EXPAND).with_size(px(16.0)))
                            .child("全屏"),
                    )
                    .child(icon_button(
                        &tokens,
                        IconButtonSpec::new("immersive-theme", theme_icon, theme_label)
                            .hit_size(34.0)
                            .icon_size(18.0),
                        hover_tracker.state_for("immersive-theme"),
                        {
                            let this = this.clone();
                            move |hovered, app| {
                                let id = if hovered {
                                    Some("immersive-theme")
                                } else {
                                    None
                                };
                                this.update(app, |view, cx| {
                                    if view.hover_tracker.update(id) {
                                        cx.notify();
                                    }
                                });
                            }
                        },
                        move |_, app| toggle_theme(app),
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .ml(px(4.0))
                            .child(window_control_button(
                                np_text_2,
                                np_text,
                                np_hover,
                                "immersive-win-min",
                                Icon::new(IconName::Minus).with_size(px(15.0)),
                                WindowControlArea::Min,
                                false,
                            ))
                            .child(window_control_button(
                                np_text_2,
                                np_text,
                                np_hover,
                                "immersive-win-max",
                                Icon::new(IconName::Square).with_size(px(15.0)),
                                WindowControlArea::Max,
                                false,
                            ))
                            .child(window_control_button(
                                np_text_2,
                                np_text,
                                np_hover,
                                "immersive-win-close",
                                Icon::default().data(icons::X).with_size(px(15.0)),
                                WindowControlArea::Close,
                                true,
                            )),
                    ),
            );

        // ---- 左列（专辑 + 信息 + 进度 + 控制 + 次操作） ----
        let (title, artist, album) = {
            let state = self.state.read(cx);
            if state.is_empty() {
                (
                    "尚未播放".to_owned(),
                    "从曲库中选择一首歌".to_owned(),
                    String::new(),
                )
            } else {
                (
                    state.title().to_owned(),
                    state.artist().to_owned(),
                    state.album().to_owned(),
                )
            }
        };
        let artist_line = if album.is_empty() {
            artist.clone()
        } else {
            format!("{artist} · 专辑《{album}》")
        };

        let cover_spin = self.config.read(cx).lyric_cover_spin;
        let cover_radius = if cover_spin { cover_size / 2.0 } else { 30.0 };
        let cover = cover_art_with_radius(&tokens, self.state.read(cx), cover_size, cover_radius);
        let art_wrap = div()
            .relative()
            .flex_none()
            .w(px(cover_size))
            .h(px(cover_size))
            .child(
                div()
                    .absolute()
                    .top(px(18.0))
                    .left(px(18.0))
                    .right(px(18.0))
                    .bottom(px(18.0))
                    .rounded_full()
                    .bg(rgba(0xE0507E3D)),
            )
            .child(cover);

        let chips = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(np_badge(
                np_accent,
                if is_dark {
                    rgba(0xD6F26B1A)
                } else {
                    rgba(0x5F8F0F1A)
                },
                if is_dark {
                    rgba(0xD6F26B2E)
                } else {
                    rgba(0x5F8F0F33)
                },
                "FLAC 无损",
                true,
            ))
            .child(np_badge(
                np_text_2,
                rgba(0xFFFFFF14),
                np_line,
                "96 kHz / 24 bit",
                false,
            ))
            .child(np_badge(
                np_text_2,
                rgba(0xFFFFFF14),
                np_line,
                "流行",
                false,
            ))
            .child(np_badge(
                np_text_2,
                rgba(0xFFFFFF14),
                np_line,
                "2025",
                false,
            ));

        let (position, total, is_playing) = self.bar_state.read(cx).immersive_progress();
        let progress = div()
            .w_full()
            .max_w(px(520.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(div().w_full().child(self.progress_bar.clone()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(11.0 * tokens.font_scale))
                    .text_color(np_text_3)
                    .when_some(tokens.font_mono, |this, mono| this.font_family(mono))
                    .child(format_time(position))
                    .child(format_time(total)),
            );

        let on_previous = Arc::clone(&self.on_previous);
        let on_next = Arc::clone(&self.on_next);
        let on_toggle_play = Arc::clone(&self.on_toggle_play);
        let on_cycle_mode = Arc::clone(&self.on_cycle_mode);
        let controls = div()
            .flex()
            .items_center()
            .gap(px(12.0))
            .child(round_control(
                tokens,
                "immersive-prev",
                icons::SKIP_BACK,
                42.0,
                20.0,
                np_text_2,
                np_hover,
                move |app| on_previous(app),
            ))
            .child(
                div()
                    .id("immersive-play")
                    .size(px(58.0))
                    .mx(px(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(if is_dark {
                        np_text
                    } else {
                        gpui_kit::Hsla::from(rgba(0x14161CFF))
                    })
                    .text_color(if is_dark {
                        gpui_kit::Hsla::from(rgba(0x0B0C10FF))
                    } else {
                        gpui_kit::Hsla::from(rgba(0xFFFFFFFF))
                    })
                    .cursor_pointer()
                    .on_click(move |_, _, app| on_toggle_play(app))
                    .child(
                        Icon::new(if is_playing {
                            IconName::Pause
                        } else {
                            IconName::Play
                        })
                        .with_size(px(23.0)),
                    ),
            )
            .child(round_control(
                tokens,
                "immersive-next",
                icons::SKIP_FORWARD,
                42.0,
                20.0,
                np_text_2,
                np_hover,
                move |app| on_next(app),
            ))
            .child(round_control(
                tokens,
                "immersive-mode",
                icons::REPEAT,
                42.0,
                18.0,
                np_text_2,
                np_hover,
                move |app| on_cycle_mode(app),
            ));

        let on_like = Arc::clone(&self.on_like);
        let on_add_playlist = Arc::clone(&self.on_add_playlist);
        let on_track_info = Arc::clone(&self.on_track_info);
        let secondary = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(np_secondary_button(
                tokens,
                "immersive-like",
                icons::HEART,
                "喜欢",
                np_text_2,
                np_hover,
                move |app| on_like(app),
            ))
            .child(np_secondary_button(
                tokens,
                "immersive-add-playlist",
                icons::PLUS,
                "加入歌单",
                np_text_2,
                np_hover,
                move |app| on_add_playlist(app),
            ))
            .child(np_secondary_button(
                tokens,
                "immersive-info",
                icons::INFO,
                "歌曲信息",
                np_text_2,
                np_hover,
                move |app| on_track_info(app),
            ));

        let left = div()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(16.0))
            .child(art_wrap)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.0))
                    .max_w(px(560.0))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(32.0 * tokens.font_scale))
                            .font_weight(FontWeight::BOLD)
                            .text_color(np_text)
                            .child(title),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(14.5 * tokens.font_scale))
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .text_color(np_text_2)
                            .child(artist_line),
                    )
                    .child(div().mt(px(2.0)).child(chips)),
            )
            .child(progress)
            .child(controls)
            .child(secondary);

        // ---- 右列（歌词） ----
        let right = div()
            .w(px(432.0))
            .flex_none()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .relative()
            .pt(px(6.0))
            .pb(px(42.0))
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .px(px(4.0))
                    .child(self.lyrics.clone()),
            );

        let body = match self.layout {
            ImmersiveLayout::Split => div()
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .relative()
                .flex()
                .gap(px(44.0))
                .px(px(48.0))
                .pt(px(6.0))
                .pb(px(26.0))
                .child(left)
                .child(right),
            ImmersiveLayout::CoverOnly => div()
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .relative()
                .flex()
                .justify_center()
                .px(px(48.0))
                .pt(px(6.0))
                .pb(px(26.0))
                .child(left),
            ImmersiveLayout::LyricsOnly => div()
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .relative()
                .flex()
                .justify_center()
                .px(px(48.0))
                .pt(px(6.0))
                .pb(px(26.0))
                .child(
                    div()
                        .w(px(600.0))
                        .h_full()
                        .max_h(px(460.0))
                        .flex()
                        .flex_col()
                        .pt(px(18.0))
                        .child(self.lyrics.clone()),
                ),
        };

        // ---- 底部提示（左下） ----
        let hint = div()
            .absolute()
            .left(px(48.0))
            .bottom(px(22.0))
            .flex()
            .items_center()
            .gap(px(16.0))
            .text_size(px(11.0 * tokens.font_scale))
            .text_color(np_text_3)
            .child("点击歌词跳转到对应时间 · 拖动歌词可手动浏览")
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .child(div().size(px(5.0)).rounded_full().bg(np_accent))
                    .child("逐字高亮"),
            );

        // ---- 右下角圆形停靠按钮：队列 + 设置 ----
        let dock_button =
            |id: &'static str, icon: &'static [u8], label: &'static str, action: ViewCallback| {
                let this = this.clone();
                div()
                    .id(id)
                    .size(px(40.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .border(px(1.0))
                    .border_color(np_line)
                    .bg(if is_dark {
                        rgba(0xFFFFFF12)
                    } else {
                        rgba(0xFFFFFF8C)
                    })
                    .text_color(np_text)
                    .cursor_pointer()
                    .hover(move |style| style.bg(np_hover))
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(label).build(window, cx)
                    })
                    .on_click(move |_, _, app| {
                        let action = Arc::clone(&action);
                        action(app);
                        this.update(app, |_view, cx| cx.notify());
                    })
                    .child(Icon::default().data(icon).with_size(px(18.0)))
            };
        let dock = div()
            .absolute()
            .right(px(26.0))
            .bottom(px(18.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(dock_button(
                "immersive-queue-toggle",
                icons::QUEUE,
                "播放队列",
                toggle_queue,
            ))
            .child(
                div()
                    .id("immersive-lyrics-menu")
                    .size(px(40.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .border(px(1.0))
                    .border_color(if self.menu_open {
                        np_accent.opacity(0.45)
                    } else {
                        np_line
                    })
                    .bg(if self.menu_open {
                        np_accent.opacity(0.16)
                    } else if is_dark {
                        gpui_kit::Hsla::from(rgba(0xFFFFFF12))
                    } else {
                        gpui_kit::Hsla::from(rgba(0xFFFFFF8C))
                    })
                    .text_color(if self.menu_open { np_accent } else { np_text })
                    .cursor_pointer()
                    .hover(move |style| style.bg(np_hover))
                    .on_click({
                        let this = this.clone();
                        move |_, _, app| {
                            this.update(app, |view, cx| {
                                view.menu_open = !view.menu_open;
                                cx.notify();
                            });
                        }
                    })
                    .child(Icon::default().data(icons::SETTINGS).with_size(px(18.0))),
            );

        let mut root = div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .occlude()
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(background)
            .child(header)
            .child(body)
            .when(!self.idle_hidden, |this| this.child(hint).child(dock))
            .on_mouse_move(cx.listener(|view, _: &MouseMoveEvent, _, cx| {
                if view.config.read(cx).player_bar_idle_hide || view.idle_hidden {
                    view.reset_idle_timer(cx);
                }
            }));

        if self.menu_open {
            let menu = build_menu(&tokens, &this, &snapshot, self.layout);
            root = root.child(
                div()
                    .absolute()
                    .bottom(px(64.0))
                    .right(px(26.0))
                    .w(px(MENU_WIDTH))
                    .occlude()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .p(px(10.0))
                    .rounded(px(12.0))
                    .border(px(1.0))
                    .border_color(palette.border)
                    .bg(palette.surface)
                    .child(menu),
            );
        }

        let slide = std::rc::Rc::new(cubic_bezier(0.22, 1.0, 0.36, 1.0));
        let viewport_height = 0.0_f32;
        let _ = viewport_height;
        root.with_animation(
            "immersive-fade-in",
            Animation::new(std::time::Duration::from_millis(420)).with_easing({
                let slide = std::rc::Rc::clone(&slide);
                move |delta| slide(delta)
            }),
            move |el, delta| el.opacity(delta),
        )
    }
}

fn window_control_button(
    idle: gpui_kit::Hsla,
    hover_fg: gpui_kit::Hsla,
    hover_bg: gpui_kit::Hsla,
    id: &'static str,
    icon: Icon,
    area: WindowControlArea,
    danger: bool,
) -> impl IntoElement {
    div()
        .id(id)
        .size(px(40.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(10.0))
        .text_color(idle)
        .cursor_pointer()
        .hover(move |style| {
            if danger {
                style.bg(rgba(0xE5484DFF)).text_color(rgba(0xFFFFFFFF))
            } else {
                style.bg(hover_bg).text_color(hover_fg)
            }
        })
        .window_control_area(area)
        .child(icon)
}

fn np_badge(
    fg: gpui_kit::Hsla,
    bg: impl Into<gpui_kit::Hsla>,
    border: impl Into<gpui_kit::Hsla>,
    label: &'static str,
    strong: bool,
) -> impl IntoElement {
    let fg: gpui_kit::Hsla = fg;
    let bg: gpui_kit::Hsla = bg.into();
    let border: gpui_kit::Hsla = border.into();
    div()
        .h(px(24.0))
        .px(px(9.0))
        .flex()
        .items_center()
        .rounded(px(7.0))
        .border(px(1.0))
        .border_color(border)
        .bg(bg)
        .text_size(px(10.5))
        .font_weight(if strong {
            FontWeight::BOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(fg)
        .child(label)
}

#[allow(clippy::too_many_arguments)]
fn round_control(
    tokens: ThemeTokens,
    id: &'static str,
    icon: &'static [u8],
    size: f32,
    icon_size: f32,
    idle: gpui_kit::Hsla,
    hover: gpui_kit::Hsla,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .text_color(idle)
        .cursor_pointer()
        .hover(move |style| style.bg(hover).text_color(tokens.palette.text))
        .on_click(move |_, _, app| on_click(app))
        .child(Icon::default().data(icon).with_size(px(icon_size)))
}

fn np_secondary_button(
    tokens: ThemeTokens,
    id: &'static str,
    icon: &'static [u8],
    label: &'static str,
    idle: gpui_kit::Hsla,
    hover: gpui_kit::Hsla,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(32.0))
        .px(px(12.0))
        .flex()
        .items_center()
        .gap(px(7.0))
        .rounded(px(9.0))
        .text_size(px(12.5 * tokens.font_scale))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(idle)
        .cursor_pointer()
        .hover(move |style| style.bg(hover).text_color(tokens.palette.text))
        .on_click(move |_, _, app| on_click(app))
        .child(Icon::default().data(icon).with_size(px(15.0)))
        .child(label)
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
