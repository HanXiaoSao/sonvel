//! 设置页（AppUI v1：13 分区）。
//!
//! 分区顺序：常规、外观、界面与导航、播放底栏、切歌卡片、音频输出、均衡器、
//! 快捷键、本地音乐库、扫描与归类、工具箱、远程与网络、关于。
//! **不包含桌面歌词与铃动窗**（D-19 决策）。
//!
//! 所有可持久化的选项都通过 `EditConfig` 写回 `Config` 并立即保存；
//! 依赖阶段 C–E 的能力在对应卡片上明确标注，不放假按钮。

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::Disableable;
use gpui_kit::component::Sizable;
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Entity, FontWeight, InteractiveElement, IntoElement, MouseButton, MouseMoveEvent,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, canvas, div, px, relative,
};

use crate::base::config::{
    BackgroundMode, Config, CoverShape, EQUALIZER_BAND_FREQS, FooterInfoMode, LyricsAlign,
    LyricsDisplayMode, LyricsMode, OnlineLyricsSource, ReplayGainMode, ScanScope, SongCardPosition,
    SpectrumPlace, WindowMaterial, default_eq_gains,
};
use crate::ui::components::hotkey_settings::HotkeySettings;
use crate::ui::context::{ACCENT_PRESETS, ThemeTokens, hex_rgb_color, resolve_lyric_color};
use crate::ui::icons;
use crate::ui::theme::ThemeChoice;

pub use crate::ui::state::SettingsTab;

/// 写配置的统一口径：`mutate` 修改字段后立即保存并通知观察者。
pub type EditConfig = Arc<dyn Fn(Box<dyn FnOnce(&mut Config)>, &mut App) + 'static>;
pub type ToastCallback = Arc<dyn Fn(&'static str, &mut App) + 'static>;
pub type ThemeChangeCallback = Arc<dyn Fn(ThemeChoice, &mut App) + 'static>;
/// 添加 / 移除音乐目录与触发扫描的回调（`Arc` 以便在 `'static` 按钮闭包中复用）。
pub type DirCallback = Arc<dyn Fn(&mut App) + 'static>;
pub type DirRemoveCallback = Arc<dyn Fn(usize, &mut App) + 'static>;
type ToggleCallback = Arc<dyn Fn(bool, &mut App) + 'static>;

/// 启动与关闭行为开关：三个布尔值 + 各自回调。
#[derive(Clone)]
pub struct BehaviorSettings {
    pub auto_scan: bool,
    pub launch_on_startup: bool,
    pub minimize_to_tray: bool,
    pub on_auto_scan: ToggleCallback,
    pub on_launch_on_startup: ToggleCallback,
    pub on_minimize_to_tray: ToggleCallback,
}

/// 设置页主入口。
///
/// `config` 是当前帧快照：只要 Root 订阅配置变化，任何 `edit_config` 都会触发重绘。
#[allow(clippy::too_many_arguments)]
pub fn settings_view(
    tokens: &ThemeTokens,
    config: &Config,
    library_path: Option<&Path>,
    is_scanning: bool,
    selected_tab: SettingsTab,
    theme_choice: ThemeChoice,
    hotkey_settings: Entity<HotkeySettings>,
    edit_config: EditConfig,
    on_theme_change: impl Fn(ThemeChoice, &mut App) + 'static,
    behavior: BehaviorSettings,
    on_select_dir: DirCallback,
    on_remove_dir: DirRemoveCallback,
    on_scan: DirCallback,
    on_toast: ToastCallback,
    on_pick_background: Arc<dyn Fn(&mut App) + 'static>,
) -> impl IntoElement {
    let tokens = *tokens;
    let on_theme_change: ThemeChangeCallback = Arc::new(on_theme_change);

    let content = match selected_tab {
        SettingsTab::General => general_panel(&tokens, config, &edit_config, behavior, &on_toast),
        SettingsTab::Appearance => appearance_panel(
            &tokens,
            config,
            &edit_config,
            theme_choice,
            &on_theme_change,
            &on_toast,
            &on_pick_background,
        ),
        SettingsTab::Interface => interface_panel(&tokens, config, &edit_config),
        SettingsTab::PlayerBar => player_bar_panel(&tokens, config, &edit_config),
        SettingsTab::SongCard => song_card_panel(&tokens, config, &edit_config, &on_toast),
        SettingsTab::Audio => audio_panel(&tokens, config, &edit_config),
        SettingsTab::Equalizer => equalizer_panel(&tokens, config, &edit_config),
        SettingsTab::Hotkeys => {
            let mut column = div().w_full().flex().flex_col().gap(px(14.0));
            column = column.child(card(
                tokens,
                Some("开关"),
                vec![
                    config_toggle(
                        tokens,
                        &edit_config,
                        "toggle-app-hotkeys",
                        "启用窗口内快捷键",
                        "关闭后不再响应当前窗口内的所有快捷键。",
                        config.app_hotkeys_enabled,
                        |c, v| c.app_hotkeys_enabled = v,
                    ),
                    divider(tokens),
                    config_toggle(
                        tokens,
                        &edit_config,
                        "toggle-global-hotkeys",
                        "启用全局快捷键",
                        "开启后在后台也可响应下方设置的全局组合键（下次启动生效）。",
                        config.global_hotkeys_enabled,
                        |c, v| c.global_hotkeys_enabled = v,
                    ),
                    divider(tokens),
                    config_toggle(
                        tokens,
                        &edit_config,
                        "toggle-media-keys",
                        "使用系统媒体键",
                        "播放/暂停、上一首、下一首等系统媒体键入口（随系统媒体键接入）。",
                        config.media_keys_enabled,
                        |c, v| c.media_keys_enabled = v,
                    ),
                ],
            ));
            column = column.child(hotkey_settings);
            column.into_any_element()
        }
        SettingsTab::Library => library_panel(
            &tokens,
            config,
            library_path,
            is_scanning,
            &on_select_dir,
            &on_remove_dir,
            &on_scan,
        ),
        SettingsTab::Scan => scan_panel(&tokens, config, &edit_config, &on_toast),
        SettingsTab::Tools => tools_panel(&tokens, config, &edit_config, &on_toast),
        SettingsTab::Remote => remote_panel(&tokens, config, &edit_config, &on_toast),
        SettingsTab::About => about_panel(&tokens, &on_toast),
    };

    div()
        .flex_1()
        .h_full()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .bg(tokens.background)
        .px(px(32.0))
        .pt(px(22.0))
        .child(page_head(
            &tokens,
            selected_tab.label(),
            selected_tab_description(selected_tab),
        ))
        .child(
            div()
                .id("settings-scroll")
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .overflow_y_scroll()
                .pt(px(16.0))
                .pb(px(32.0))
                .child(content),
        )
}

fn selected_tab_description(tab: SettingsTab) -> &'static str {
    match tab {
        SettingsTab::General => "启动、关闭、提示与数据维护。",
        SettingsTab::Appearance => {
            "主题、强调色、背景与窗口材质。所有颜色都来自主题令牌，组件不写死颜色。"
        }
        SettingsTab::Interface => "侧栏宽度、状态卡与首页模块显示。",
        SettingsTab::PlayerBar => "播放底栏的封面、信息、进度与频谱；部分视觉项随阶段 C 接入。",
        SettingsTab::SongCard => {
            "切歌时显示当前曲目，可在歌曲结束前预告下一首；实际弹出在阶段 C 接入。"
        }
        SettingsTab::Audio => "输出设备、播放衔接与响度处理；解码链处理在阶段 C 接入。",
        SettingsTab::Equalizer => {
            "10 段图示均衡器，±12 dB；预设与增益已持久化，实时处理在阶段 C 接入。"
        }
        SettingsTab::Hotkeys => "应用内与全局双轨快捷键；保存前自动预检冲突。",
        SettingsTab::Library => "支持添加多个音乐目录；不可访问的目录保留已有曲目记录。",
        SettingsTab::Scan => {
            "扫描范围、短音频过滤、文件夹封面优先级与艺术家归类规则；规则引擎在阶段 D 生效。"
        }
        SettingsTab::Tools => {
            "批量重命名歌曲文件、外部标签工具与重复歌曲清理；执行能力在阶段 D 接入。"
        }
        SettingsTab::Remote => "WebDAV 远程音乐库、在线歌词与更新检查；需要网络栈，在阶段 E 接入。",
        SettingsTab::About => "本地音乐播放器 · 纯 Rust · 无 WebView。",
    }
}

// ────────────────────────────── 常规 ──────────────────────────────

fn general_panel(
    tokens: &ThemeTokens,
    config: &Config,
    edit_config: &EditConfig,
    behavior: BehaviorSettings,
    on_toast: &ToastCallback,
) -> gpui_kit::AnyElement {
    let data_dir = Config::app_dir().display().to_string();
    let toast_data_dir = Arc::clone(on_toast);
    let toast_cache = Arc::clone(on_toast);
    let toast_reset = Arc::clone(on_toast);
    let launch_toggle = Arc::clone(&behavior.on_launch_on_startup);
    let auto_scan_toggle = Arc::clone(&behavior.on_auto_scan);
    let tray_toggle = Arc::clone(&behavior.on_minimize_to_tray);

    let mut column = div().w_full().flex().flex_col().gap(px(14.0));
    column = column.child(card(
        tokens,
        Some("启动与关闭"),
        vec![
            toggle_row(
                tokens,
                "toggle-launch-on-startup",
                "开机自动运行",
                "写入当前用户启动项（HKCU\\…\\Run），登录 Windows 后自动打开。",
                behavior.launch_on_startup,
                move |value, app| launch_toggle(value, app),
            ),
            divider(tokens),
            toggle_row(
                tokens,
                "toggle-auto-scan",
                "启动时自动扫描音乐库",
                "后台比对目录，仅解析新增或修改过的文件（增量扫描）。",
                behavior.auto_scan,
                move |value, app| auto_scan_toggle(value, app),
            ),
            divider(tokens),
            toggle_row(
                tokens,
                "toggle-minimize-to-tray",
                "关闭主窗口时最小化到托盘",
                "最小化窗口保留播放；从托盘菜单恢复。",
                behavior.minimize_to_tray,
                move |value, app| tray_toggle(value, app),
            ),
            divider(tokens),
            config_toggle(
                tokens,
                edit_config,
                "toggle-check-update-start",
                "启动时检查更新",
                "联网检查新版本（需网络栈，阶段 E 接入；可稍后在关于页手动检查）。",
                config.check_update_on_start,
                |c, v| c.check_update_on_start = v,
            ),
        ],
    ));
    column = column.child(card(
        tokens,
        Some("提示与写入"),
        vec![
            config_toggle(
                tokens,
                edit_config,
                "toggle-change-toast",
                "切歌提示",
                "切歌时显示切歌卡片；与「切歌卡片」页的开关同步。",
                config.toast_on_track_change,
                |c, v| c.toast_on_track_change = v,
            ),
            divider(tokens),
            config_toggle(
                tokens,
                edit_config,
                "toggle-avatar-write-tag",
                "修改歌手头像时同步写回音频标签",
                "使用 lofty 将头像嵌入该歌手的曲目文件，可能修改原文件（阶段 D 接入）。",
                config.write_artist_avatar_to_tag,
                |c, v| c.write_artist_avatar_to_tag = v,
            ),
        ],
    ));
    column = column.child(card(
        tokens,
        Some("数据与缓存"),
        vec![
            setting_row(
                tokens,
                "数据目录",
                data_dir,
                Button::new("open-data-dir")
                    .label("说明")
                    .on_click(move |_, _, app| {
                        toast_data_dir("数据目录迁移需重启后生效，阶段 D 接入", app);
                    }),
            ),
            divider(tokens),
            setting_row(
                tokens,
                "清除缓存",
                "缩略图缓存在当前会话内存中，重启即释放，暂无需手动清理。",
                Button::new("clear-cache")
                    .label("清除")
                    .on_click(move |_, _, app| {
                        toast_cache("当前没有可清除的磁盘缓存", app);
                    }),
            ),
            divider(tokens),
            setting_row(
                tokens,
                "重置数据",
                "清空曲库数据库、歌单与配置；音乐文件本身不会被删除（阶段 D 提供，带二次确认）。",
                Button::new("reset-data")
                    .label("重置…")
                    .disabled(true)
                    .on_click(move |_, _, app| {
                        toast_reset("重置数据将在阶段 D 接入（带二次确认）", app);
                    }),
            ),
        ],
    ));
    column.into_any_element()
}

// ────────────────────────────── 外观 ──────────────────────────────

fn appearance_panel(
    tokens: &ThemeTokens,
    config: &Config,
    edit_config: &EditConfig,
    theme_choice: ThemeChoice,
    on_theme_change: &ThemeChangeCallback,
    _on_toast: &ToastCallback,
    on_pick_background: &Arc<dyn Fn(&mut App) + 'static>,
) -> gpui_kit::AnyElement {
    let tokens = *tokens;
    let mut column = div().w_full().flex().flex_col().gap(px(14.0));

    // 主题卡片。
    let mut cards = div().flex().w_full().gap(px(12.0));
    for choice in ThemeChoice::ALL {
        let on_theme_change = Arc::clone(on_theme_change);
        let selected = choice == theme_choice;
        cards = cards.child(theme_card(tokens, choice, selected, move |app| {
            on_theme_change(choice, app);
        }));
    }
    column = column.child(card(tokens, Some("主题"), vec![cards.into_any_element()]));

    // 强调色。
    let accent_swatches = ACCENT_PRESETS
        .iter()
        .map(|(key, _name, dark_hex, light_hex)| {
            let selected = config.accent_color.eq_ignore_ascii_case(key);
            let color = hex_rgb_color(if tokens.is_dark {
                *dark_hex
            } else {
                *light_hex
            });
            let edit = Arc::clone(edit_config);
            let key = (*key).to_owned();
            div()
                .id(SharedString::from(format!("accent-swatch-{key}")))
                .size(px(24.0))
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
                .on_click(move |_, _, app| {
                    let key = key.clone();
                    edit(
                        Box::new(move |c| {
                            c.accent_color = key;
                        }),
                        app,
                    );
                })
        });
    column = column.child(card(
        tokens,
        Some("强调色"),
        vec![setting_row(
            tokens,
            "界面强调色",
            "用于主按钮、当前行、进度条与高亮；自定义取色器在阶段 C 接入。",
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .children(accent_swatches),
        )],
    ));

    // 背景与材质。
    let mut bg_cards = div().w_full().flex().gap(px(10.0));
    for mode in BackgroundMode::ALL {
        let selected = config.background_mode == mode;
        let edit = Arc::clone(edit_config);
        bg_cards = bg_cards.child(
            div()
                .id(SharedString::from(format!("bg-mode-{}", mode.as_str())))
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(3.0))
                .p(px(12.0))
                .rounded(px(11.0))
                .border(px(if selected { 2.0 } else { 1.0 }))
                .border_color(if selected {
                    tokens.palette.accent
                } else {
                    tokens.palette.border
                })
                .bg(if selected {
                    tokens.palette.accent_soft
                } else {
                    tokens.palette.surface_2
                })
                .cursor_pointer()
                .on_click(move |_, _, app| {
                    edit(Box::new(move |c| c.background_mode = mode), app);
                })
                .child(
                    div()
                        .text_size(tokens.font_small())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if selected {
                            tokens.palette.accent
                        } else {
                            tokens.palette.text
                        })
                        .child(mode.label()),
                )
                .child(
                    div()
                        .text_size(tokens.font_micro())
                        .text_color(tokens.palette.text_3)
                        .child(mode.description()),
                ),
        );
    }
    column = column.child(card(
        tokens,
        Some("背景与材质"),
        vec![
            bg_cards.into_any_element(),
            divider(tokens),
            setting_row(
                tokens,
                "窗口材质",
                "GPUI 原生 WindowBackgroundAppearance；Windows 10 上自动降级为纯色。",
                config_segmented(
                    tokens,
                    edit_config,
                    "window-material",
                    &[
                        ("纯色", WindowMaterial::Solid),
                        ("磨砂", WindowMaterial::Frosted),
                        ("Mica", WindowMaterial::Mica),
                    ],
                    config.window_material,
                    |c, v| c.window_material = v,
                ),
            ),
            divider(tokens),
            config_slider_row(
                tokens,
                edit_config,
                "background-blur",
                "背景模糊度",
                "静态模糊模式使用；由 image crate 预模糊后缓存。",
                SliderSpec {
                    min: 0.0,
                    max: 40.0,
                    step: 1.0,
                    value: config.background_blur,
                    suffix: " px",
                    decimals: 0,
                },
                |c, v| c.background_blur = v,
            ),
            divider(tokens),
            config_slider_row(
                tokens,
                edit_config,
                "background-brightness",
                "背景亮度",
                "以半透明遮罩叠加，保证歌词与文字对比度。",
                SliderSpec {
                    min: 20.0,
                    max: 80.0,
                    step: 1.0,
                    value: config.background_brightness,
                    suffix: "%",
                    decimals: 0,
                },
                |c, v| c.background_brightness = v,
            ),
            divider(tokens),
            {
                let edit = Arc::clone(edit_config);
                let pick = Arc::clone(on_pick_background);
                let has_image = config.background_image.is_some();
                setting_row(
                    tokens,
                    "自定义背景图片",
                    "支持 PNG / JPG / WebP；只用于沉浸页与标题栏留白区域。",
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            Button::new("pick-background-image")
                                .label(if has_image {
                                    "更换图片…"
                                } else {
                                    "选择图片…"
                                })
                                .on_click(move |_, _, app| {
                                    pick(app);
                                }),
                        )
                        .child(
                            Button::new("clear-background-image")
                                .label("清除")
                                .disabled(!has_image)
                                .on_click(move |_, _, app| {
                                    edit(Box::new(|c| c.background_image = None), app);
                                }),
                        ),
                )
            },
        ],
    ));

    // 动效。
    column = column.child(card(
        tokens,
        Some("动效"),
        vec![
            config_toggle(
                tokens,
                edit_config,
                "toggle-motion",
                "界面过渡动画",
                "页面切换淡入、悬停过渡、队列抽屉与弹层；120–240 ms，统一缓动曲线。",
                config.motion_enabled,
                |c, v| c.motion_enabled = v,
            ),
            divider(tokens),
            config_toggle(
                tokens,
                edit_config,
                "toggle-lyric-anim",
                "歌词滚动与逐字动画",
                "当前行滚动缓动；关闭后直接跳转，降低重绘开销。",
                config.lyric_animations,
                |c, v| c.lyric_animations = v,
            ),
        ],
    ));

    // 歌词样式（沿用原有能力：内容模式、逐行/逐字、当前行与其它行颜色）。
    let mut lyric_card = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .rounded(px(14.0))
        .border(px(1.0))
        .border_color(tokens.palette.border)
        .bg(tokens.palette.surface)
        .px(px(18.0))
        .py(px(14.0))
        .child(
            div()
                .text_size(tokens.font_small())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.palette.text)
                .child("歌词样式"),
        )
        .child(
            div()
                .text_size(tokens.font_caption())
                .text_color(tokens.palette.text_2)
                .child("字号、行距与对齐在沉浸页右下角设置列表中实时调整；这里管理内容与配色。"),
        )
        .child(setting_row(
            tokens,
            "歌词内容",
            "原文 / 原文 + 翻译 / 仅翻译。",
            config_segmented(
                tokens,
                edit_config,
                "lyrics-display-mode",
                &[
                    ("原文", LyricsDisplayMode::Original),
                    ("双语", LyricsDisplayMode::Bilingual),
                    ("翻译", LyricsDisplayMode::Translation),
                ],
                config.lyrics_display_mode,
                |c, v| c.lyrics_display_mode = v,
            ),
        ))
        .child(setting_row(
            tokens,
            "高亮方式",
            "逐行高亮或逐字高亮（需要逐字歌词）。",
            config_segmented(
                tokens,
                edit_config,
                "lyrics-mode",
                &[("逐行", LyricsMode::Line), ("逐字", LyricsMode::Word)],
                config.lyrics_mode,
                |c, v| c.lyrics_mode = v,
            ),
        ))
        .child(setting_row(
            tokens,
            "歌词对齐",
            "左对齐或居中。",
            config_segmented(
                tokens,
                edit_config,
                "lyrics-align",
                &[("左对齐", LyricsAlign::Left), ("居中", LyricsAlign::Center)],
                config.lyric_align,
                |c, v| c.lyric_align = v,
            ),
        ))
        .child(lyric_color_row(
            tokens,
            edit_config,
            "当前行 / 当前字",
            config.lyric_active_color.clone(),
            true,
        ))
        .child(lyric_color_row(
            tokens,
            edit_config,
            "其他行文字",
            config.lyric_inactive_color.clone(),
            false,
        ));
    // 顶部间隔由卡片自身承担。
    lyric_card = lyric_card.mt(px(2.0));
    column = column.child(lyric_card);

    column.into_any_element()
}

const LYRIC_COLOR_PRESETS: [(&str, Option<&str>); 6] = [
    ("跟随主题", None),
    ("白", Some("#FFFFFF")),
    ("蓝", Some("#4A9EFF")),
    ("绿", Some("#34D399")),
    ("粉", Some("#F472B6")),
    ("橙", Some("#F59E0B")),
];

fn lyric_color_row(
    tokens: impl std::borrow::Borrow<ThemeTokens>,
    edit_config: &EditConfig,
    label: &'static str,
    current: Option<String>,
    active: bool,
) -> impl IntoElement {
    let tokens = *tokens.borrow();
    let swatches = LYRIC_COLOR_PRESETS.iter().map(move |(name, value)| {
        let selected = match (current.as_deref(), value) {
            (None, None) => true,
            (Some(left), Some(right)) => left.eq_ignore_ascii_case(right),
            _ => false,
        };
        let background = match value {
            Some(hex) => resolve_lyric_color(Some(hex), tokens.palette.accent),
            None => tokens.palette.accent,
        };
        let preset = value.map(str::to_owned);
        let edit = Arc::clone(edit_config);
        div()
            .id(SharedString::from(format!("lyric-swatch-{label}-{name}")))
            .size(px(22.0))
            .rounded_full()
            .border(px(if selected { 2.0 } else { 1.0 }))
            .border_color(if selected {
                tokens.palette.text
            } else {
                tokens.palette.border
            })
            .bg(background)
            .cursor_pointer()
            .hover(move |style| style.border_color(tokens.palette.text.opacity(0.6)))
            .on_click(move |_, _, app| {
                let preset = preset.clone();
                edit(
                    Box::new(move |c| {
                        if active {
                            c.lyric_active_color = preset;
                        } else {
                            c.lyric_inactive_color = preset;
                        }
                    }),
                    app,
                );
            })
    });

    div()
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(tokens.font_caption())
                .text_color(tokens.palette.text)
                .child(label),
        )
        .child(div().flex().items_center().gap(px(8.0)).children(swatches))
}

// ────────────────────────────── 界面与导航 ──────────────────────────────

fn interface_panel(
    tokens: &ThemeTokens,
    config: &Config,
    edit_config: &EditConfig,
) -> gpui_kit::AnyElement {
    let tokens = *tokens;
    let mut column = div().w_full().flex().flex_col().gap(px(14.0));

    column = column.child(card(
        tokens,
        Some("侧栏"),
        vec![
            config_slider_row(
                tokens,
                edit_config,
                "sidebar-width",
                "侧栏宽度",
                "范围 200–280 px；修改后立即生效（拖动分隔线在阶段 C 接入）。",
                SliderSpec {
                    min: 200.0,
                    max: 280.0,
                    step: 1.0,
                    value: config.sidebar_width,
                    suffix: " px",
                    decimals: 0,
                },
                |c, v| c.sidebar_width = v,
            ),
            divider(tokens),
            config_toggle(
                tokens,
                edit_config,
                "toggle-sidebar-status-card",
                "显示本地曲库状态卡片",
                "在侧栏底部显示曲目数量、占用空间与扫描入口。",
                config.sidebar_status_card,
                |c, v| c.sidebar_status_card = v,
            ),
            divider(tokens),
            config_toggle(
                tokens,
                edit_config,
                "toggle-az-index",
                "A-Z 索引条",
                "在歌曲列表右侧显示 A-Z 快速跳转索引；默认隐藏，按需开启。",
                config.az_index_enabled,
                |c, v| c.az_index_enabled = v,
            ),
        ],
    ));

    column = column.child(card(
        tokens,
        Some("首页模块"),
        vec![
            config_toggle(
                tokens,
                edit_config,
                "toggle-home-hero",
                "编辑精选 Hero",
                "展示每周精选卡片，带播放 / 随机播放操作。",
                config.home_hero_enabled,
                |c, v| c.home_hero_enabled = v,
            ),
            divider(tokens),
            config_toggle(
                tokens,
                edit_config,
                "toggle-home-recent",
                "最近添加",
                "横向展示最近入库的专辑。",
                config.home_recent_enabled,
                |c, v| c.home_recent_enabled = v,
            ),
            divider(tokens),
            setting_row(
                tokens,
                "最近添加每行数量",
                "根据窗口宽度自动收缩，最多显示所选数量。",
                config_segmented(
                    tokens,
                    edit_config,
                    "home-recent-count",
                    &[("4", 4u8), ("5", 5u8), ("6", 6u8)],
                    config.home_recent_count,
                    |c, v| c.home_recent_count = v,
                ),
            ),
        ],
    ));

    column = column.child(soft_hint(
        tokens,
        "导航入口显隐与拖拽排序在阶段 C 接入；当前侧栏固定显示 发现 / 资料库 / 歌单 分组，不包含最近播放。",
    ));

    column.into_any_element()
}

// ────────────────────────────── 播放底栏 ──────────────────────────────

fn player_bar_panel(
    tokens: &ThemeTokens,
    config: &Config,
    edit_config: &EditConfig,
) -> gpui_kit::AnyElement {
    let tokens = *tokens;
    let mut column = div().w_full().flex().flex_col().gap(px(14.0));

    // 布局预览（静态示意，不伪造数据）。
    let preview = div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .h(px(64.0))
        .px(px(14.0))
        .rounded(px(12.0))
        .border(px(1.0))
        .border_color(tokens.palette.border)
        .bg(tokens.palette.surface_2)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .size(px(40.0))
                        .rounded(px(10.0))
                        .bg(tokens.palette.surface_3)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            gpui_kit::component::Icon::default()
                                .data(icons::MUSIC)
                                .with_size(px(18.0))
                                .text_color(tokens.palette.text_3),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .text_size(tokens.font_caption())
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.palette.text)
                                .child("歌曲信息"),
                        )
                        .child(
                            div()
                                .text_size(tokens.font_micro())
                                .text_color(tokens.palette.text_3)
                                .child("歌名 / 歌手 / 音质徽章"),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .size(px(28.0))
                        .rounded_full()
                        .bg(tokens.palette.surface_3)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            gpui_kit::component::Icon::default()
                                .data(icons::PLAY)
                                .with_size(px(13.0))
                                .text_color(tokens.palette.text_2),
                        ),
                )
                .child(
                    div()
                        .w(px(140.0))
                        .h(px(4.0))
                        .rounded_full()
                        .bg(tokens.palette.surface_3)
                        .child(
                            div()
                                .w(relative(0.38))
                                .h_full()
                                .rounded_full()
                                .bg(tokens.progress),
                        ),
                ),
        )
        .child(badge(tokens, "预览", Tone::Neutral));

    let reset_edit = Arc::clone(edit_config);
    column = column.child(card(
        tokens,
        Some("场景与布局"),
        vec![
            setting_row(
                tokens,
                "布局预览",
                "主窗口与沉浸页共用同一个播放条组件，修改立即在两处生效。",
                reset_edit_button(reset_edit),
            ),
            preview.into_any_element(),
            divider(tokens),
            config_toggle(
                tokens,
                edit_config,
                "toggle-sync-footer",
                "两个场景保持一致",
                "同步封面形状与旋转、按钮布局、间距和进度条设置。",
                config.sync_footer_scenes,
                |c, v| c.sync_footer_scenes = v,
            ),
        ],
    ));

    column = column.child(card(
        tokens,
        Some("封面与信息"),
        vec![
            setting_row(
                tokens,
                "封面形状",
                "方形 / 圆形 / 黑胶（黑胶样式在阶段 C 完善）。",
                config_segmented(
                    tokens,
                    edit_config,
                    "cover-shape",
                    &[
                        ("方形", CoverShape::Square),
                        ("圆形", CoverShape::Circle),
                        ("黑胶", CoverShape::Vinyl),
                    ],
                    config.player_bar_cover_shape,
                    |c, v| c.player_bar_cover_shape = v,
                ),
            ),
            divider(tokens),
            config_toggle(
                tokens,
                edit_config,
                "toggle-footer-cover-spin",
                "播放时旋转封面",
                "暂停时停在当前角度；受 GPUI 元素变换能力限制，旋转动画在阶段 C 接入。",
                config.player_bar_cover_spin,
                |c, v| c.player_bar_cover_spin = v,
            ),
            divider(tokens),
            setting_row(
                tokens,
                "歌曲信息",
                "歌名 / 歌手 / 音质徽章 / 喜欢按钮 / 更多操作。",
                config_segmented(
                    tokens,
                    edit_config,
                    "footer-info-mode",
                    &[
                        ("歌名 + 歌手", FooterInfoMode::Full),
                        ("歌名", FooterInfoMode::Title),
                        ("隐藏", FooterInfoMode::Hidden),
                    ],
                    config.player_bar_info_mode,
                    |c, v| c.player_bar_info_mode = v,
                ),
            ),
        ],
    ));

    let progress_swatches = [
        ("accent", "主题", tokens.palette.accent),
        ("amber", "琥珀", hex_rgb_color(0xFFB35C)),
        ("sky", "天青", hex_rgb_color(0x74C8FF)),
        ("white", "白", hex_rgb_color(0xF3F5F8)),
    ]
    .into_iter()
    .map(|(key, _name, color)| {
        let selected = config.player_bar_progress_color.eq_ignore_ascii_case(key);
        let edit = Arc::clone(edit_config);
        let key = key.to_owned();
        div()
            .id(SharedString::from(format!("progress-color-{key}")))
            .size(px(22.0))
            .rounded_full()
            .bg(color)
            .border(px(if selected { 2.0 } else { 1.0 }))
            .border_color(if selected {
                tokens.palette.text
            } else {
                tokens.palette.border
            })
            .cursor_pointer()
            .on_click(move |_, _, app| {
                let key = key.clone();
                edit(Box::new(move |c| c.player_bar_progress_color = key), app);
            })
    });

    column = column.child(card(
        tokens,
        Some("控制与进度"),
        vec![
            setting_row(
                tokens,
                "进度条颜色",
                "立即改变播放底栏与沉浸页的进度条填充色。",
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .children(progress_swatches),
            ),
            divider(tokens),
            config_slider_row(
                tokens,
                edit_config,
                "footer-button-gap",
                "按钮间距",
                "播放 / 暂停与上一首 / 下一首之间的间距。",
                SliderSpec {
                    min: 0.0,
                    max: 16.0,
                    step: 1.0,
                    value: config.player_bar_button_gap,
                    suffix: " px",
                    decimals: 0,
                },
                |c, v| c.player_bar_button_gap = v,
            ),
            divider(tokens),
            setting_row(
                tokens,
                "音频频谱",
                "在底栏或沉浸页显示 32 段迷你频谱（需要 FFT tap，阶段 C 接入）。",
                config_segmented(
                    tokens,
                    edit_config,
                    "spectrum-place",
                    &[
                        ("底栏", SpectrumPlace::Footer),
                        ("沉浸页", SpectrumPlace::Immersive),
                        ("关闭", SpectrumPlace::Off),
                    ],
                    config.spectrum_place,
                    |c, v| c.spectrum_place = v,
                ),
            ),
            divider(tokens),
            config_toggle(
                tokens,
                edit_config,
                "toggle-footer-idle-hide",
                "闲置时隐藏底栏",
                "沉浸页 5 秒无操作后淡出，移动鼠标唤回（阶段 C 接入）。",
                config.player_bar_idle_hide,
                |c, v| c.player_bar_idle_hide = v,
            ),
        ],
    ));

    column.into_any_element()
}

fn reset_edit_button(edit_config: EditConfig) -> impl IntoElement {
    Button::new("reset-footer-layout")
        .label("恢复默认")
        .on_click(move |_, _, app| {
            edit_config(
                Box::new(|c| {
                    c.player_bar_cover_shape = CoverShape::Square;
                    c.player_bar_cover_spin = false;
                    c.player_bar_info_mode = FooterInfoMode::Full;
                    c.player_bar_progress_color = "accent".to_owned();
                    c.player_bar_button_gap = 6.0;
                    c.sync_footer_scenes = false;
                    c.player_bar_idle_hide = false;
                    c.spectrum_place = SpectrumPlace::Off;
                }),
                app,
            );
        })
}

// ────────────────────────────── 切歌卡片 ──────────────────────────────

fn song_card_panel(
    tokens: &ThemeTokens,
    config: &Config,
    edit_config: &EditConfig,
    on_toast: &ToastCallback,
) -> gpui_kit::AnyElement {
    let tokens = *tokens;
    let mut column = div().w_full().flex().flex_col().gap(px(14.0));

    // 静态样式预览：卡片位置与背景跟随配置。
    let card_background = match config.song_card_background.as_str() {
        "violet" => tokens.palette.violet.opacity(0.22),
        "accent" => tokens.palette.accent_soft,
        _ => tokens.palette.surface_2,
    };
    let preview = div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .h(px(64.0))
        .px(px(14.0))
        .rounded(px(12.0))
        .border(px(1.0))
        .border_color(tokens.palette.border)
        .bg(card_background)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .size(px(40.0))
                        .rounded(px(10.0))
                        .bg(tokens.palette.surface_3)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            gpui_kit::component::Icon::default()
                                .data(icons::MUSIC)
                                .with_size(px(18.0))
                                .text_color(tokens.palette.text_3),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(tokens.font_small())
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.palette.text)
                                .child("切歌卡片"),
                        )
                        .child(
                            div()
                                .text_size(tokens.font_micro())
                                .text_color(tokens.palette.text_3)
                                .child(format!(
                                    "位置：{} · 预览样式",
                                    config.song_card_position.label()
                                )),
                        ),
                ),
        )
        .child(badge(tokens, "正在播放", Tone::Accent));

    let toast_test = Arc::clone(on_toast);
    column = column.child(card(
        tokens,
        Some("样式预览"),
        vec![
            preview.into_any_element(),
            setting_row(
                tokens,
                "预览效果",
                "切歌卡片将在阶段 C 接入播放事件后按此样式弹出。",
                Button::new("preview-song-card")
                    .label("发送测试")
                    .on_click(move |_, _, app| {
                        toast_test("切歌卡片将在阶段 C 接入播放事件后弹出", app);
                    }),
            ),
        ],
    ));

    let card_bg_swatches = [
        ("surface", "深灰", tokens.palette.surface_2),
        ("violet", "雾紫", tokens.palette.violet.opacity(0.45)),
        ("accent", "主题", tokens.palette.accent),
    ]
    .into_iter()
    .map(|(key, _name, color)| {
        let selected = config.song_card_background.eq_ignore_ascii_case(key);
        let edit = Arc::clone(edit_config);
        let key = key.to_owned();
        div()
            .id(SharedString::from(format!("song-card-bg-{key}")))
            .size(px(22.0))
            .rounded_full()
            .bg(color)
            .border(px(if selected { 2.0 } else { 1.0 }))
            .border_color(if selected {
                tokens.palette.text
            } else {
                tokens.palette.border
            })
            .cursor_pointer()
            .on_click(move |_, _, app| {
                let key = key.clone();
                edit(Box::new(move |c| c.song_card_background = key), app);
            })
    });

    column = column.child(card(
        tokens,
        Some("行为与外观"),
        vec![
            config_toggle(
                tokens,
                edit_config,
                "toggle-song-card",
                "启用切歌卡片",
                "切歌时弹出卡片（阶段 C 生效）。",
                config.song_card_enabled,
                |c, v| c.song_card_enabled = v,
            ),
            divider(tokens),
            config_toggle(
                tokens,
                edit_config,
                "toggle-song-card-next",
                "歌曲结束前预告下一首",
                "单曲循环时不显示预告。",
                config.song_card_preview_next,
                |c, v| c.song_card_preview_next = v,
            ),
            divider(tokens),
            config_toggle(
                tokens,
                edit_config,
                "toggle-song-card-peek",
                "鼠标悬停在上一首 / 下一首时预览",
                "移开后隐藏，仅显示目标曲目信息。",
                config.song_card_hover_peek,
                |c, v| c.song_card_hover_peek = v,
            ),
            divider(tokens),
            setting_row(
                tokens,
                "显示位置",
                "卡片出现的屏幕角落。",
                config_segmented(
                    tokens,
                    edit_config,
                    "song-card-position",
                    &[
                        ("右下角", SongCardPosition::BottomRight),
                        ("右上角", SongCardPosition::TopRight),
                        ("底部居中", SongCardPosition::BottomCenter),
                    ],
                    config.song_card_position,
                    |c, v| c.song_card_position = v,
                ),
            ),
            divider(tokens),
            setting_row(
                tokens,
                "卡片背景",
                "深灰 / 雾紫 / 主题强调色。",
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .children(card_bg_swatches),
            ),
            divider(tokens),
            setting_row(
                tokens,
                "触发来源",
                "本地播放会触发切歌卡片；外部媒体与开机首次在阶段 C 接入。",
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(badge(tokens, "本地播放", Tone::Accent))
                    .child(badge(tokens, "外部媒体", Tone::Neutral))
                    .child(badge(tokens, "开机首次", Tone::Neutral)),
            ),
        ],
    ));

    column.into_any_element()
}

// ────────────────────────────── 音频输出 ──────────────────────────────

fn audio_panel(
    tokens: &ThemeTokens,
    config: &Config,
    edit_config: &EditConfig,
) -> gpui_kit::AnyElement {
    let tokens = *tokens;
    let mut column = div().w_full().flex().flex_col().gap(px(14.0));

    column = column.child(soft_hint(
        tokens,
        "输出设备枚举与播放衔接（淡入淡出 / 交叉淡化 / 歌曲间隔 / ReplayGain / 声道平衡）的解码链处理在阶段 C 接入；以下设置会持久化并在接入后生效。",
    ));

    column = column.child(card(
        tokens,
        Some("输出设备"),
        vec![
            setting_row(
                tokens,
                "输出设备",
                "当前使用系统默认输出设备；设备枚举与切换需要阶段 C 批准引入 cpal / WASAPI 扩展。",
                Button::new("audio-output-device")
                    .label(config.audio_device.as_deref().unwrap_or("系统默认"))
                    .disabled(true),
            ),
            divider(tokens),
            config_toggle(
                tokens,
                edit_config,
                "toggle-eq-footer-button",
                "均衡器面板快捷入口",
                "在播放底栏显示均衡器按钮，点击弹出精简面板（随阶段 C 均衡器接入）。",
                config.equalizer_footer_button,
                |c, v| c.equalizer_footer_button = v,
            ),
        ],
    ));

    column = column.child(card(
        tokens,
        Some("播放衔接"),
        vec![
            config_toggle(
                tokens,
                edit_config,
                "toggle-fade-in-out",
                "淡入淡出",
                "播放、暂停与切歌时的短增益过渡。",
                config.fade_in_out,
                |c, v| c.fade_in_out = v,
            ),
            divider(tokens),
            config_slider_row(
                tokens,
                edit_config,
                "crossfade-seconds",
                "交叉淡化时长",
                "上一首结束前与新曲交叠淡入（双源混音）。",
                SliderSpec {
                    min: 0.0,
                    max: 12.0,
                    step: 0.5,
                    value: config.crossfade_seconds,
                    suffix: " s",
                    decimals: 1,
                },
                |c, v| c.crossfade_seconds = v,
            ),
            divider(tokens),
            config_slider_row(
                tokens,
                edit_config,
                "track-gap-seconds",
                "歌曲间隔",
                "自动切歌之间插入的静音时长；设为 0 即无缝播放。",
                SliderSpec {
                    min: 0.0,
                    max: 8.0,
                    step: 0.5,
                    value: config.track_gap_seconds,
                    suffix: " s",
                    decimals: 1,
                },
                |c, v| c.track_gap_seconds = v,
            ),
        ],
    ));

    column = column.child(card(
        tokens,
        Some("响度与声道"),
        vec![
            setting_row(
                tokens,
                "音量归一化",
                "读取 ReplayGain 标签；无标签时保持原音量（可选离线分析）。",
                config_segmented(
                    tokens,
                    edit_config,
                    "replay-gain",
                    &[
                        ("关闭", ReplayGainMode::Off),
                        ("音轨", ReplayGainMode::Track),
                        ("专辑", ReplayGainMode::Album),
                    ],
                    config.replay_gain,
                    |c, v| c.replay_gain = v,
                ),
            ),
            divider(tokens),
            config_toggle(
                tokens,
                edit_config,
                "toggle-peak-protection",
                "峰值保护",
                "增益后做软限幅，避免削波。",
                config.peak_protection,
                |c, v| c.peak_protection = v,
            ),
            divider(tokens),
            config_slider_row(
                tokens,
                edit_config,
                "channel-balance",
                "声道平衡",
                "左右平衡 -100 ～ +100（左负右正）。",
                SliderSpec {
                    min: -1.0,
                    max: 1.0,
                    step: 0.05,
                    value: config.channel_balance,
                    suffix: "",
                    decimals: 2,
                },
                |c, v| c.channel_balance = v,
            ),
        ],
    ));

    column.into_any_element()
}

// ────────────────────────────── 均衡器 ──────────────────────────────

const EQ_PRESETS: [(&str, &str, [f32; 10]); 6] = [
    (
        "flat",
        "均衡",
        [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    ),
    (
        "pop",
        "流行",
        [-1.0, 1.0, 3.0, 4.0, 2.0, 0.0, -1.0, -1.0, 1.0, 2.0],
    ),
    (
        "rock",
        "摇滚",
        [4.0, 3.0, 1.0, -1.0, -2.0, 0.0, 2.0, 3.0, 4.0, 3.0],
    ),
    (
        "vocal",
        "人声",
        [-2.0, -1.0, 0.0, 2.0, 4.0, 4.0, 3.0, 1.0, 0.0, -1.0],
    ),
    (
        "bass",
        "低音",
        [6.0, 5.0, 4.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    ),
    (
        "night",
        "夜间",
        [3.0, 2.0, 1.0, 0.0, -1.0, -2.0, -2.0, -1.0, 0.0, 1.0],
    ),
];

fn equalizer_panel(
    tokens: &ThemeTokens,
    config: &Config,
    edit_config: &EditConfig,
) -> gpui_kit::AnyElement {
    let tokens = *tokens;
    let mut column = div().w_full().flex().flex_col().gap(px(14.0));

    column = column.child(soft_hint(
        tokens,
        "10 段均衡器预设与增益会持久化到配置；实时 Biquad 处理在阶段 C 接入 rodio 解码链后生效。",
    ));

    let gains = if config.equalizer_gains.len() == EQUALIZER_BAND_FREQS.len() {
        config.equalizer_gains.clone()
    } else {
        default_eq_gains()
    };

    let presets = EQ_PRESETS.iter().map(|(key, label, values)| {
        let selected = config.equalizer_preset.eq_ignore_ascii_case(key);
        let edit = Arc::clone(edit_config);
        let key = (*key).to_owned();
        let values = *values;
        div()
            .id(SharedString::from(format!("eq-preset-{key}")))
            .h(px(26.0))
            .px(px(11.0))
            .flex()
            .items_center()
            .rounded_full()
            .border(px(1.0))
            .border_color(if selected {
                tokens.palette.accent_line
            } else {
                tokens.palette.border
            })
            .bg(if selected {
                tokens.palette.accent_soft
            } else {
                tokens.palette.surface_2
            })
            .text_size(tokens.font_caption())
            .text_color(if selected {
                tokens.palette.accent
            } else {
                tokens.palette.text_2
            })
            .cursor_pointer()
            .hover(move |style| style.border_color(tokens.palette.border_strong))
            .on_click(move |_, _, app| {
                let key = key.clone();
                edit(
                    Box::new(move |c| {
                        c.equalizer_preset = key;
                        c.equalizer_gains = values.to_vec();
                    }),
                    app,
                );
            })
            .child(*label)
    });

    let bands = (0..EQUALIZER_BAND_FREQS.len()).map(|index| {
        let value = gains.get(index).copied().unwrap_or(0.0);
        eq_band(tokens, edit_config, index, value)
    });

    column = column.child(card(
        tokens,
        None,
        vec![
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(toggle_switch(
                            tokens,
                            "toggle-equalizer",
                            config.equalizer_enabled,
                            {
                                let edit = Arc::clone(edit_config);
                                move |value, app| {
                                    edit(Box::new(move |c| c.equalizer_enabled = value), app);
                                }
                            },
                        ))
                        .child(
                            div()
                                .text_size(tokens.font_small())
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.palette.text)
                                .child("10 段均衡器"),
                        )
                        .child(badge(tokens, "实时生效 · 阶段 C", Tone::Accent)),
                )
                .child(div().flex().items_center().gap(px(6.0)).children(presets))
                .into_any_element(),
            div()
                .w_full()
                .flex()
                .items_end()
                .gap(px(4.0))
                .pt(px(14.0))
                .pb(px(6.0))
                .children(bands)
                .into_any_element(),
            div()
                .flex()
                .items_center()
                .justify_between()
                .pt(px(6.0))
                .child(
                    div()
                        .text_size(tokens.font_micro())
                        .text_color(tokens.palette.text_3)
                        .child("点击或按住拖动滑块调整（±12 dB）；0 dB 为中位线。"),
                )
                .child(Button::new("eq-reset").label("恢复均衡").on_click({
                    let edit = Arc::clone(edit_config);
                    move |_, _, app| {
                        edit(
                            Box::new(|c| {
                                c.equalizer_preset = "flat".to_owned();
                                c.equalizer_gains = default_eq_gains();
                            }),
                            app,
                        );
                    }
                }))
                .into_any_element(),
        ],
    ));

    column = column.child(card(
        tokens,
        Some("可视化"),
        vec![
            setting_row(
                tokens,
                "音频频谱",
                "从输出链 tap 采样 → 手写 FFT → 30 fps 柱状图，显示在底栏或沉浸页（阶段 C 接入）。",
                config_segmented(
                    tokens,
                    edit_config,
                    "eq-spectrum-place",
                    &[
                        ("底栏", SpectrumPlace::Footer),
                        ("沉浸页", SpectrumPlace::Immersive),
                        ("关闭", SpectrumPlace::Off),
                    ],
                    config.spectrum_place,
                    |c, v| c.spectrum_place = v,
                ),
            ),
            divider(tokens),
            config_toggle(
                tokens,
                edit_config,
                "toggle-eq-footer-button",
                "均衡器面板快捷入口",
                "在播放底栏显示均衡器按钮，点击弹出精简面板。",
                config.equalizer_footer_button,
                |c, v| c.equalizer_footer_button = v,
            ),
        ],
    ));

    column.into_any_element()
}

fn eq_band(
    tokens: impl std::borrow::Borrow<ThemeTokens>,
    edit_config: &EditConfig,
    index: usize,
    value: f32,
) -> gpui_kit::AnyElement {
    const BAND_HEIGHT: f32 = 112.0;
    let tokens = *tokens.borrow();
    let value = value.clamp(-12.0, 12.0);
    let fraction = ((value + 12.0) / 24.0).clamp(0.0, 1.0);
    let bounds = Rc::new(Cell::new((0.0_f32, 1.0_f32)));
    let prepaint_bounds = Rc::clone(&bounds);
    let down_bounds = Rc::clone(&bounds);
    let move_bounds = Rc::clone(&bounds);
    let down_edit = Arc::clone(edit_config);
    let move_edit = Arc::clone(edit_config);

    let apply = move |app: &mut App, edit: &EditConfig, fraction_from_top: f32| {
        let raw = 12.0 - fraction_from_top.clamp(0.0, 1.0) * 24.0;
        let db = (raw * 2.0).round() / 2.0;
        edit(
            Box::new(move |c| {
                if c.equalizer_gains.len() != EQUALIZER_BAND_FREQS.len() {
                    c.equalizer_gains = default_eq_gains();
                }
                if let Some(slot) = c.equalizer_gains.get_mut(index) {
                    *slot = db;
                }
                c.equalizer_preset = "custom".to_owned();
            }),
            app,
        );
    };
    let apply_down = apply;
    let apply_move = apply;

    let value_label = if value.abs() < 0.05 {
        "0".to_owned()
    } else {
        format!("{:+}", value.round() as i32)
    };
    let freq_label = match EQUALIZER_BAND_FREQS[index] {
        1000 => "1k".to_owned(),
        2000 => "2k".to_owned(),
        4000 => "4k".to_owned(),
        8000 => "8k".to_owned(),
        16000 => "16k".to_owned(),
        other => other.to_string(),
    };

    let fill_bottom = fraction.min(0.5);
    let fill_height = (fraction - 0.5).abs();

    div()
        .id(SharedString::from(format!("eq-band-{index}")))
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .text_size(tokens.font_micro())
                .when_some(tokens.font_mono, |this, mono| this.font_family(mono))
                .text_color(tokens.palette.text_2)
                .child(value_label),
        )
        .child(
            div()
                .relative()
                .w(px(26.0))
                .h(px(BAND_HEIGHT))
                .cursor_pointer()
                .child(
                    div()
                        .absolute()
                        .left(px(11.0))
                        .top_0()
                        .bottom_0()
                        .w(px(4.0))
                        .rounded_full()
                        .bg(tokens.palette.surface_3),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(11.0))
                        .bottom(px(BAND_HEIGHT / 2.0))
                        .w(px(4.0))
                        .h(px(1.0))
                        .bg(tokens.palette.border_strong),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(11.0))
                        .bottom(relative(fill_bottom))
                        .w(px(4.0))
                        .h(relative(fill_height))
                        .bg(tokens.palette.accent),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(7.0))
                        .bottom(relative(fraction))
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
                            prepaint_bounds
                                .set((bounds.origin.y.as_f32(), bounds.size.height.as_f32()));
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                )
                .on_mouse_down(MouseButton::Left, move |event, _, app| {
                    let (top, height) = down_bounds.get();
                    let f = ((event.position.y.as_f32() - top) / height.max(1.0)).clamp(0.0, 1.0);
                    apply_down(app, &down_edit, f);
                })
                .on_mouse_move(move |event: &MouseMoveEvent, _, app| {
                    if !event.dragging() {
                        return;
                    }
                    let (top, height) = move_bounds.get();
                    let f = ((event.position.y.as_f32() - top) / height.max(1.0)).clamp(0.0, 1.0);
                    apply_move(app, &move_edit, f);
                }),
        )
        .child(
            div()
                .text_size(tokens.font_micro())
                .when_some(tokens.font_mono, |this, mono| this.font_family(mono))
                .text_color(tokens.palette.text_3)
                .child(freq_label),
        )
        .into_any_element()
}

// ────────────────────────────── 本地音乐库 ──────────────────────────────

fn library_panel(
    tokens: &ThemeTokens,
    config: &Config,
    library_path: Option<&Path>,
    is_scanning: bool,
    on_select_dir: &DirCallback,
    on_remove_dir: &DirRemoveCallback,
    on_scan: &DirCallback,
) -> gpui_kit::AnyElement {
    let tokens = *tokens;
    let mut column = div().w_full().flex().flex_col().gap(px(14.0));

    let mut rows: Vec<gpui_kit::AnyElement> = Vec::new();
    if config.library_paths.is_empty() {
        let path_text = library_path
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_else(|| "尚未选择音乐目录".to_owned());
        rows.push(
            div()
                .py(px(12.0))
                .text_size(tokens.font_small())
                .text_color(tokens.palette.text_2)
                .child(path_text)
                .into_any_element(),
        );
    } else {
        for (index, path) in config.library_paths.iter().enumerate() {
            if index > 0 {
                rows.push(divider(tokens).into_any_element());
            }
            let path_text = path.to_string_lossy().into_owned();
            let remove = Arc::clone(on_remove_dir);
            let control = div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .when(index == 0, |this| {
                    this.child(badge(tokens, "主目录", Tone::Accent))
                })
                .child(
                    Button::new(SharedString::from(format!("remove-library-dir-{index}")))
                        .label("移除")
                        .on_click(move |_, _, app| {
                            remove(index, app);
                        }),
                );
            rows.push(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .py(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .min_w(px(0.0))
                            .flex_1()
                            .child(
                                div()
                                    .size(px(36.0))
                                    .flex_none()
                                    .rounded(px(9.0))
                                    .bg(tokens.palette.surface_2)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        gpui_kit::component::Icon::default()
                                            .data(icons::FOLDER)
                                            .with_size(px(18.0))
                                            .text_color(tokens.palette.text_2),
                                    ),
                            )
                            .child(
                                div()
                                    .min_w(px(0.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .truncate()
                                            .when_some(tokens.font_mono, |this, mono| {
                                                this.font_family(mono)
                                            })
                                            .text_size(tokens.font_caption())
                                            .text_color(tokens.palette.text)
                                            .child(path_text.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(tokens.font_micro())
                                            .text_color(tokens.palette.text_3)
                                            .child("本地音乐目录 · 移除不会删除音乐文件"),
                                    ),
                            ),
                    )
                    .child(div().flex_none().child(control))
                    .into_any_element(),
            );
        }
    }

    let scan_label = if is_scanning {
        "扫描中..."
    } else {
        "立即扫描"
    };
    let can_scan = !is_scanning && !config.library_paths.is_empty();
    let add = Arc::clone(on_select_dir);
    let scan = Arc::clone(on_scan);
    // 底部的添加 / 扫描按钮行。
    rows.push(
        div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .pt(px(12.0))
            .child(
                Button::new("select-music-directory")
                    .label("添加音乐文件夹")
                    .primary()
                    .on_click(move |_, _, app| add(app)),
            )
            .child(
                Button::new("scan-music-directory")
                    .label(scan_label)
                    .disabled(!can_scan)
                    .on_click(move |_, _, app| scan(app)),
            )
            .child(
                div()
                    .text_size(tokens.font_micro())
                    .text_color(tokens.palette.text_3)
                    .child("也可以在选择对话框里一次选择多个文件夹"),
            )
            .into_any_element(),
    );

    let directory_card = card(tokens, Some("音乐目录"), rows);

    column = column.child(directory_card);
    column = column.child(soft_hint(
        tokens,
        "已存在的目录会被扫描并索引；移除目录只影响曲库记录，不会删除磁盘上的音乐文件。",
    ));

    column.into_any_element()
}

// ────────────────────────────── 扫描与归类 ──────────────────────────────

fn scan_panel(
    tokens: &ThemeTokens,
    config: &Config,
    edit_config: &EditConfig,
    on_toast: &ToastCallback,
) -> gpui_kit::AnyElement {
    let tokens = *tokens;
    let mut column = div().w_full().flex().flex_col().gap(px(14.0));

    let dir_chips = config
        .scan_exclude_dirs
        .iter()
        .enumerate()
        .map(|(index, dir)| {
            let edit = Arc::clone(edit_config);
            let dir = dir.clone();
            div()
                .id(SharedString::from(format!("exclude-dir-{index}")))
                .h(px(26.0))
                .px(px(10.0))
                .flex()
                .items_center()
                .gap(px(5.0))
                .rounded_full()
                .bg(tokens.palette.surface_3)
                .text_size(tokens.font_caption())
                .text_color(tokens.palette.text)
                .cursor_pointer()
                .on_click({
                    let dir = dir.clone();
                    move |_, _, app| {
                        let dir = dir.clone();
                        edit(
                            Box::new(move |c| c.scan_exclude_dirs.retain(|item| item != &dir)),
                            app,
                        );
                    }
                })
                .child(dir)
                .child(
                    gpui_kit::component::Icon::default()
                        .data(icons::X)
                        .with_size(px(11.0))
                        .text_color(tokens.palette.text_3),
                )
        });

    column = column.child(card(
        tokens,
        Some("扫描"),
        vec![
            config_toggle(
                tokens,
                edit_config,
                "toggle-scan-subdirs",
                "包含子文件夹",
                "递归扫描每个音乐目录下的子文件夹（规则引擎在阶段 D 生效）。",
                config.scan_include_subdirs,
                |c, v| c.scan_include_subdirs = v,
            ),
            divider(tokens),
            config_slider_row(
                tokens,
                edit_config,
                "scan-exclude-short",
                "排除短音频",
                "低于指定秒数的音频不加入曲库；0 表示关闭（阶段 D 扫描器生效）。",
                SliderSpec {
                    min: 0.0,
                    max: 120.0,
                    step: 5.0,
                    value: config.scan_exclude_short_seconds,
                    suffix: " 秒",
                    decimals: 0,
                },
                |c, v| c.scan_exclude_short_seconds = v,
            ),
            divider(tokens),
            config_toggle(
                tokens,
                edit_config,
                "toggle-scan-folder-cover",
                "优先使用文件夹封面",
                "同目录下的 cover / folder / front 图片优先于内嵌封面。",
                config.scan_prefer_folder_cover,
                |c, v| c.scan_prefer_folder_cover = v,
            ),
            divider(tokens),
            setting_row(
                tokens,
                "排除目录",
                "扫描时跳过这些文件夹名称；点击标签可移除。",
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .children(dir_chips)
                    .child(
                        Button::new("restore-exclude-dirs")
                            .label("恢复默认")
                            .on_click({
                                let edit = Arc::clone(edit_config);
                                move |_, _, app| {
                                    edit(
                                        Box::new(|c| {
                                            c.scan_exclude_dirs = vec![
                                                "$RECYCLE.BIN".to_owned(),
                                                ".git".to_owned(),
                                                "@eaDir".to_owned(),
                                            ];
                                        }),
                                        app,
                                    );
                                }
                            }),
                    ),
            ),
            divider(tokens),
            setting_row(
                tokens,
                "收录格式",
                "按解码能力收录（当前支持以下格式）。",
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .child(badge(tokens, "FLAC", Tone::Gold))
                    .child(badge(tokens, "MP3", Tone::Neutral))
                    .child(badge(tokens, "M4A", Tone::Neutral))
                    .child(badge(tokens, "OGG", Tone::Neutral))
                    .child(badge(tokens, "WAV", Tone::Neutral))
                    .child(badge(tokens, "OPUS", Tone::Neutral))
                    .child(badge(tokens, "AAC", Tone::Neutral))
                    .child(badge(tokens, "WMA", Tone::Neutral))
                    .child(badge(tokens, "APE", Tone::Neutral)),
            ),
        ],
    ));

    let artist_presets = ["、", " / ", " & ", " feat. ", " ×"];
    let separator_chips = artist_presets.iter().map(|sep| {
        let active = config.artist_separators.iter().any(|item| item == sep);
        let edit = Arc::clone(edit_config);
        let key = (*sep).to_owned();
        div()
            .id(SharedString::from(format!("artist-sep-{key}")))
            .h(px(26.0))
            .px(px(10.0))
            .flex()
            .items_center()
            .rounded_full()
            .border(px(1.0))
            .border_color(if active {
                tokens.palette.accent_line
            } else {
                tokens.palette.border
            })
            .bg(if active {
                tokens.palette.accent_soft
            } else {
                tokens.palette.surface_2
            })
            .text_size(tokens.font_caption())
            .text_color(if active {
                tokens.palette.accent
            } else {
                tokens.palette.text_2
            })
            .cursor_pointer()
            .on_click(move |_, _, app| {
                let key = key.clone();
                edit(
                    Box::new(move |c| {
                        if let Some(pos) = c.artist_separators.iter().position(|s| s == &key) {
                            c.artist_separators.remove(pos);
                        } else {
                            c.artist_separators.push(key);
                        }
                    }),
                    app,
                );
            })
            .child(*sep)
    });

    let toast_reclassify = Arc::clone(on_toast);
    column = column.child(card(
        tokens,
        Some("艺术家归类规则"),
        vec![
            config_toggle(
                tokens,
                edit_config,
                "toggle-artist-split",
                "拆分多歌手",
                "按分隔符把「艺人 A / 艺人 B」拆成两位歌手参与聚合（阶段 D 规则引擎生效）。",
                config.artist_split_enabled,
                |c, v| c.artist_split_enabled = v,
            ),
            divider(tokens),
            setting_row(
                tokens,
                "分隔符",
                "点击切换启用状态。",
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .children(separator_chips),
            ),
            divider(tokens),
            setting_row(
                tokens,
                "合辑归类",
                "专辑歌手为 Various Artists / 群星时，多歌手项目归入「群星」。",
                badge(tokens, "群星", Tone::Neutral),
            ),
            divider(tokens),
            setting_row(
                tokens,
                "规则预览",
                "江屿 / 林深 → 江屿、林深　·　NORA feat. 陈默 → NORA、陈默",
                Button::new("reclassify-artists")
                    .label("重新归类")
                    .disabled(true)
                    .on_click(move |_, _, app| {
                        toast_reclassify("艺术家重新归类将在阶段 D 规则引擎接入后执行", app);
                    }),
            ),
        ],
    ));

    column.into_any_element()
}

// ────────────────────────────── 工具箱 ──────────────────────────────

fn tools_panel(
    tokens: &ThemeTokens,
    config: &Config,
    edit_config: &EditConfig,
    on_toast: &ToastCallback,
) -> gpui_kit::AnyElement {
    let tokens = *tokens;
    let mut column = div().w_full().flex().flex_col().gap(px(14.0));

    column = column.child(soft_hint(
        tokens,
        "批量重命名、外部工具配置与重复歌曲扫描的执行能力在阶段 D 接入；模板与匹配规则会持久化到配置。",
    ));

    // 批量重命名。
    let templates = [
        ("{artist} - {title}", "艺人 - 歌名"),
        ("{track:02} - {title}", "序号 - 歌名"),
        ("{artist} - {album} - {title}", "艺人 - 专辑 - 歌名"),
    ];
    let template_chips = templates.iter().map(|(template, label)| {
        let selected = config.rename_template == *template;
        let edit = Arc::clone(edit_config);
        let template = (*template).to_owned();
        div()
            .id(SharedString::from(format!("rename-template-{template}")))
            .h(px(26.0))
            .px(px(10.0))
            .flex()
            .items_center()
            .rounded_full()
            .border(px(1.0))
            .border_color(if selected {
                tokens.palette.accent_line
            } else {
                tokens.palette.border
            })
            .bg(if selected {
                tokens.palette.accent_soft
            } else {
                tokens.palette.surface_2
            })
            .text_size(tokens.font_caption())
            .text_color(if selected {
                tokens.palette.accent
            } else {
                tokens.palette.text_2
            })
            .cursor_pointer()
            .on_click(move |_, _, app| {
                let template = template.clone();
                edit(Box::new(move |c| c.rename_template = template), app);
            })
            .child(*label)
    });

    let rename_preview = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .p(px(12.0))
        .rounded(px(10.0))
        .bg(tokens.palette.surface_2)
        .child(
            div()
                .text_size(tokens.font_micro())
                .text_color(tokens.palette.text_3)
                .child("当前命名模板"),
        )
        .child(
            div()
                .when_some(tokens.font_mono, |this, mono| this.font_family(mono))
                .text_size(tokens.font_caption())
                .text_color(tokens.palette.text)
                .child(config.rename_template.clone()),
        )
        .child(
            div()
                .text_size(tokens.font_micro())
                .text_color(tokens.palette.text_3)
                .child("变量：{artist} {title} {album} {track} {year} {bitrate} · 自定义输入在阶段 D 接入"),
        );

    column = column.child(card(
        tokens,
        Some("批量重命名"),
        vec![
            setting_row(
                tokens,
                "命名模板",
                "选择常用模板；重命名执行、冲突检测与撤销在阶段 D 接入。",
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .children(template_chips),
            ),
            divider(tokens),
            config_toggle(
                tokens,
                edit_config,
                "toggle-rename-subdirs",
                "包含子文件夹",
                "整理范围保持原目录结构。",
                config.rename_include_subdirs,
                |c, v| c.rename_include_subdirs = v,
            ),
            divider(tokens),
            rename_preview.into_any_element(),
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap(px(8.0))
                .pt(px(8.0))
                .child(Button::new("rename-undo").label("撤销上次").disabled(true))
                .child(
                    Button::new("rename-apply")
                        .label("应用重命名")
                        .primary()
                        .disabled(true),
                )
                .into_any_element(),
        ],
    ));

    column = column.child(card(
        tokens,
        Some("外部工具"),
        vec![
            setting_row(
                tokens,
                "MusicTag",
                "配置后可打开当前文件夹或勾选歌曲，批量抓取标签信息（阶段 D 接入）。",
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(badge(tokens, "未配置", Tone::Neutral))
                    .child(
                        Button::new("pick-musictag")
                            .label("选择程序…")
                            .disabled(true),
                    ),
            ),
            divider(tokens),
            setting_row(
                tokens,
                "LDDC",
                "用 LDDC 获取歌词，完成后自动重新加载同名歌词文件（阶段 D 接入）。",
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(badge(tokens, "未配置", Tone::Neutral))
                    .child(Button::new("pick-lddc").label("选择程序…").disabled(true)),
            ),
        ],
    ));

    // 重复歌曲。
    let inline_switch =
        |id: &'static str, title: &'static str, on: bool, mutate: fn(&mut Config, bool)| {
            let edit = Arc::clone(edit_config);
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(tokens.font_micro())
                        .text_color(tokens.palette.text_2)
                        .child(title),
                )
                .child(toggle_switch(tokens, id, on, move |value, app| {
                    edit(Box::new(move |c| mutate(c, value)), app);
                }))
        };
    let toast_dup = Arc::clone(on_toast);

    column = column.child(card(
        tokens,
        Some("重复歌曲扫描"),
        vec![
            setting_row(
                tokens,
                "匹配规则",
                "歌名 + 歌手相同，或文件名相同；最终用文件内容哈希确认（扫描在阶段 D 接入）。",
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(inline_switch(
                        "dup-match-title-artist",
                        "歌名+歌手",
                        config.dup_match_title_artist,
                        |c, v| c.dup_match_title_artist = v,
                    ))
                    .child(inline_switch(
                        "dup-match-filename",
                        "文件名",
                        config.dup_match_filename,
                        |c, v| c.dup_match_filename = v,
                    ))
                    .child(inline_switch(
                        "dup-match-hash",
                        "哈希",
                        config.dup_match_hash,
                        |c, v| c.dup_match_hash = v,
                    )),
            ),
            divider(tokens),
            config_slider_row(
                tokens,
                edit_config,
                "dup-duration-tolerance",
                "时长容差",
                "时长差不超过该秒数才视为候选。",
                SliderSpec {
                    min: 0.0,
                    max: 10.0,
                    step: 1.0,
                    value: config.dup_duration_tolerance,
                    suffix: " 秒",
                    decimals: 0,
                },
                |c, v| c.dup_duration_tolerance = v,
            ),
            divider(tokens),
            setting_row(
                tokens,
                "扫描范围",
                "选择查重范围。",
                config_segmented(
                    tokens,
                    edit_config,
                    "dup-scope",
                    &[
                        ("整个曲库", ScanScope::Library),
                        ("当前文件夹", ScanScope::Folder),
                        ("选定歌单", ScanScope::Playlist),
                    ],
                    config.dup_scope,
                    |c, v| c.dup_scope = v,
                ),
            ),
            divider(tokens),
            setting_row(
                tokens,
                "操作",
                "扫描完成后会列出重复组，删除操作进入回收站并二次确认。",
                Button::new("scan-duplicates")
                    .label("开始扫描")
                    .disabled(true)
                    .on_click(move |_, _, app| {
                        toast_dup("重复歌曲扫描将在阶段 D 接入", app);
                    }),
            ),
        ],
    ));

    column.into_any_element()
}

// ────────────────────────────── 远程与网络 ──────────────────────────────

fn remote_panel(
    tokens: &ThemeTokens,
    config: &Config,
    edit_config: &EditConfig,
    on_toast: &ToastCallback,
) -> gpui_kit::AnyElement {
    let tokens = *tokens;
    let mut column = div().w_full().flex().flex_col().gap(px(14.0));
    let toast_remote = Arc::clone(on_toast);

    column = column.child(soft_hint(
        tokens,
        "这些能力需要在现有依赖外引入 HTTP / XML / 凭据保护（ureq 或 reqwest、quick-xml、DPAPI 或 keyring），属于阶段 E 单独评审；默认保持关闭，以下设置会持久化。",
    ));

    column = column.child(card(
        tokens,
        Some("WebDAV 远程音乐库"),
        vec![
            config_toggle(
                tokens,
                edit_config,
                "toggle-remote-library",
                "启用远程音乐库",
                "扫描远程目录并按需缓存到本地播放，离线时保留已有记录（阶段 E 接入）。",
                config.remote_enabled,
                |c, v| c.remote_enabled = v,
            ),
            divider(tokens),
            setting_row(
                tokens,
                "添加远程源",
                "凭据保存到 Windows 凭据管理器（DPAPI 保护），不写入配置文件。",
                Button::new("add-webdav-source")
                    .label("添加 WebDAV 源…")
                    .disabled(true)
                    .on_click(move |_, _, app| {
                        toast_remote("WebDAV 远程音乐库将在阶段 E 接入", app);
                    }),
            ),
            divider(tokens),
            config_slider_row(
                tokens,
                edit_config,
                "remote-cache-limit",
                "本地缓存上限",
                "远程曲目本地缓存占用的磁盘上限。",
                SliderSpec {
                    min: 1.0,
                    max: 50.0,
                    step: 1.0,
                    value: config.remote_cache_limit_gb,
                    suffix: " GB",
                    decimals: 0,
                },
                |c, v| c.remote_cache_limit_gb = v,
            ),
        ],
    ));

    column = column.child(card(
        tokens,
        Some("在线歌词与更新"),
        vec![
            setting_row(
                tokens,
                "在线歌词搜索",
                "本地没有歌词时从公开来源检索候选，可保存为 .lrc 或写回标签（阶段 E 接入）。",
                config_segmented(
                    tokens,
                    edit_config,
                    "online-lyrics-source",
                    &[
                        ("关闭", OnlineLyricsSource::Off),
                        ("LRCLIB", OnlineLyricsSource::Lrclib),
                        ("手动搜索", OnlineLyricsSource::Manual),
                    ],
                    config.online_lyrics_source,
                    |c, v| c.online_lyrics_source = v,
                ),
            ),
            divider(tokens),
            config_toggle(
                tokens,
                edit_config,
                "toggle-check-update-remote",
                "启动时检查更新",
                "版本比较、下载安装器与校验；需要发布渠道配合（阶段 E 接入）。",
                config.check_update_on_start,
                |c, v| c.check_update_on_start = v,
            ),
        ],
    ));

    column.into_any_element()
}

// ────────────────────────────── 关于 ──────────────────────────────

fn about_panel(tokens: &ThemeTokens, on_toast: &ToastCallback) -> gpui_kit::AnyElement {
    let tokens = *tokens;
    let mut column = div().w_full().flex().flex_col().gap(px(14.0));
    let toast_repo = Arc::clone(on_toast);
    let toast_update = Arc::clone(on_toast);
    let toast_spec = Arc::clone(on_toast);

    let brand = div()
        .flex()
        .items_center()
        .gap(px(14.0))
        .child(
            div()
                .size(px(52.0))
                .rounded(px(14.0))
                .bg(tokens.palette.accent_soft)
                .border(px(1.0))
                .border_color(tokens.palette.accent_line)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    gpui_kit::component::Icon::default()
                        .data(icons::LOGO)
                        .with_size(px(26.0))
                        .text_color(tokens.palette.accent),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(tokens.font_h2())
                        .font_weight(FontWeight::BOLD)
                        .text_color(tokens.palette.text)
                        .child("sonvel"),
                )
                .child(
                    div()
                        .text_size(tokens.font_caption())
                        .text_color(tokens.palette.text_2)
                        .child(format!(
                            "{} · 本地音乐播放器 · 纯 Rust · 无 WebView",
                            env!("CARGO_PKG_VERSION")
                        )),
                ),
        );

    column =
        column.child(card(
            tokens,
            None,
            vec![
                brand.into_any_element(),
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .pt(px(12.0))
                    .child(Button::new("about-github").label("GitHub").on_click(
                        move |_, _, app| {
                            toast_repo("仓库地址：github.com/HanXiaoSao/sonvel", app);
                        },
                    ))
                    .child(
                        Button::new("about-check-update")
                            .label("检查更新")
                            .on_click(move |_, _, app| {
                                toast_update("更新检查需要网络栈，阶段 E 接入", app);
                            }),
                    )
                    .child(Button::new("about-spec").label("查看设计规范").on_click(
                        move |_, _, app| {
                            toast_spec("设计规范：AppUI/spec.html 与 docs/UI_SPEC.md", app);
                        },
                    ))
                    .into_any_element(),
            ],
        ));

    column = column.child(card(
        tokens,
        None,
        vec![
            info_row(tokens, "版本", env!("CARGO_PKG_VERSION")),
            divider(tokens),
            info_row(tokens, "仓库", "github.com/HanXiaoSao/sonvel"),
            divider(tokens),
            info_row(tokens, "许可", "MIT License"),
            divider(tokens),
            info_row(tokens, "数据目录", &Config::app_dir().display().to_string()),
            divider(tokens),
            setting_row(
                tokens,
                "技术栈",
                "界面自绘与原生解码均由 Rust 完成，不依赖 WebView。",
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .child(badge(tokens, "Rust 2024", Tone::Neutral))
                    .child(badge(tokens, "gpui-kit 0.11", Tone::Neutral))
                    .child(badge(tokens, "rodio 0.21", Tone::Neutral))
                    .child(badge(tokens, "lofty 0.25", Tone::Neutral))
                    .child(badge(tokens, "SQLite", Tone::Neutral)),
            ),
            divider(tokens),
            setting_row(
                tokens,
                "界面渲染",
                "GPUI 自绘 · DirectX",
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .child(badge(tokens, "GPUI 自绘 · DirectX", Tone::Accent))
                    .child(badge(tokens, "无 WebView", Tone::Neutral)),
            ),
        ],
    ));

    column.into_any_element()
}

// ────────────────────────────── 基础组件 ──────────────────────────────

fn page_head(
    tokens: &ThemeTokens,
    title: &'static str,
    description: &'static str,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(5.0))
        .child(
            div()
                .text_size(tokens.font_page_title())
                .font_weight(FontWeight::BOLD)
                .text_color(tokens.palette.text)
                .child(title),
        )
        .child(
            div()
                .text_size(tokens.font_caption())
                .text_color(tokens.palette.text_2)
                .child(description),
        )
}

fn card(
    tokens: impl std::borrow::Borrow<ThemeTokens>,
    title: Option<&'static str>,
    children: Vec<gpui_kit::AnyElement>,
) -> impl IntoElement {
    let tokens = *tokens.borrow();
    let mut card = div()
        .w_full()
        .flex()
        .flex_col()
        .rounded(px(14.0))
        .border(px(1.0))
        .border_color(tokens.palette.border)
        .bg(tokens.palette.surface)
        .px(px(18.0))
        .py(px(14.0));
    if let Some(title) = title {
        card = card.child(
            div()
                .pb(px(4.0))
                .text_size(tokens.font_small())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.palette.text)
                .child(title),
        );
    }
    card.children(children)
}

fn soft_hint(
    tokens: impl std::borrow::Borrow<ThemeTokens>,
    text: &'static str,
) -> gpui_kit::AnyElement {
    let tokens = *tokens.borrow();
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(10.0))
        .p(px(12.0))
        .rounded(px(12.0))
        .border(px(1.0))
        .border_color(tokens.palette.border)
        .bg(tokens.palette.surface_2)
        .child(
            gpui_kit::component::Icon::default()
                .data(icons::INFO)
                .with_size(px(16.0))
                .text_color(tokens.palette.text_3),
        )
        .child(
            div()
                .flex_1()
                .text_size(tokens.font_caption())
                .text_color(tokens.palette.text_2)
                .child(text),
        )
        .into_any_element()
}

#[derive(Clone, Copy)]
enum Tone {
    Neutral,
    Accent,
    Gold,
}

fn badge(
    tokens: impl std::borrow::Borrow<ThemeTokens>,
    label: &'static str,
    tone: Tone,
) -> impl IntoElement {
    let tokens = *tokens.borrow();
    let (bg, fg) = match tone {
        Tone::Neutral => (tokens.palette.surface_3, tokens.palette.text_2),
        Tone::Accent => (tokens.palette.accent_soft, tokens.palette.accent),
        Tone::Gold => (tokens.palette.gold.opacity(0.16), tokens.palette.gold),
    };
    div()
        .h(px(20.0))
        .px(px(7.0))
        .flex()
        .items_center()
        .rounded(px(6.0))
        .bg(bg)
        .text_size(tokens.font_micro())
        .text_color(fg)
        .child(label)
}

fn divider(tokens: impl std::borrow::Borrow<ThemeTokens>) -> gpui_kit::AnyElement {
    let tokens = *tokens.borrow();
    div()
        .w_full()
        .h(px(1.0))
        .bg(tokens.palette.border.opacity(0.6))
        .into_any_element()
}

fn info_row(
    tokens: impl std::borrow::Borrow<ThemeTokens>,
    label: &'static str,
    value: &str,
) -> gpui_kit::AnyElement {
    let tokens = *tokens.borrow();
    div()
        .flex()
        .items_center()
        .justify_between()
        .py(px(4.0))
        .child(
            div()
                .text_size(tokens.font_caption())
                .text_color(tokens.palette.text_3)
                .child(label),
        )
        .child(
            div()
                .text_size(tokens.font_caption())
                .text_color(tokens.palette.text)
                .child(value.to_owned()),
        )
        .into_any_element()
}

fn setting_row(
    tokens: impl std::borrow::Borrow<ThemeTokens>,
    title: &'static str,
    description: impl Into<SharedString>,
    control: impl IntoElement,
) -> gpui_kit::AnyElement {
    let tokens = *tokens.borrow();
    let description = description.into();
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .py(px(10.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .min_w(px(0.0))
                .flex_1()
                .child(
                    div()
                        .text_size(tokens.font_small())
                        .text_color(tokens.palette.text)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(tokens.font_micro())
                        .text_color(tokens.palette.text_3)
                        .child(description),
                ),
        )
        .child(div().flex_none().child(control))
        .into_any_element()
}

fn toggle_row(
    tokens: impl std::borrow::Borrow<ThemeTokens>,
    id: &'static str,
    title: &'static str,
    description: &'static str,
    on: bool,
    on_toggle: impl Fn(bool, &mut App) + 'static,
) -> gpui_kit::AnyElement {
    let tokens = *tokens.borrow();
    setting_row(
        tokens,
        title,
        description,
        toggle_switch(tokens, id, on, on_toggle),
    )
}

fn config_toggle(
    tokens: impl std::borrow::Borrow<ThemeTokens>,
    edit_config: &EditConfig,
    id: &'static str,
    title: &'static str,
    description: &'static str,
    on: bool,
    mutate: impl Fn(&mut Config, bool) + 'static,
) -> gpui_kit::AnyElement {
    let tokens = *tokens.borrow();
    let edit = Arc::clone(edit_config);
    let mutate = Rc::new(mutate);
    toggle_row(tokens, id, title, description, on, move |value, app| {
        let edit = Arc::clone(&edit);
        let mutate = Rc::clone(&mutate);
        edit(Box::new(move |c| mutate(c, value)), app);
    })
}

fn toggle_switch(
    tokens: impl std::borrow::Borrow<ThemeTokens>,
    id: &'static str,
    on: bool,
    on_toggle: impl Fn(bool, &mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens.borrow();
    const TRACK_W: f32 = 36.0;
    const TRACK_H: f32 = 20.0;
    const KNOB: f32 = 16.0;
    let knob_left = if on { TRACK_W - KNOB - 2.0 } else { 2.0 };

    div()
        .id(id)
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
        .cursor_pointer()
        .on_click(move |_, _, app| on_toggle(!on, app))
        .child(
            div()
                .absolute()
                .top(px(2.0))
                .left(px(knob_left))
                .size(px(KNOB))
                .rounded_full()
                .bg(tokens.palette.bg),
        )
}

fn config_segmented<T: PartialEq + Copy + 'static>(
    tokens: impl std::borrow::Borrow<ThemeTokens>,
    edit_config: &EditConfig,
    id: &'static str,
    options: &[(&'static str, T)],
    current: T,
    mutate: impl Fn(&mut Config, T) + 'static,
) -> impl IntoElement {
    let tokens = *tokens.borrow();
    let mutate = Rc::new(mutate);
    let buttons = options.iter().enumerate().map(|(index, (label, value))| {
        let selected = *value == current;
        let value = *value;
        let mutate = Rc::clone(&mutate);
        let edit = Arc::clone(edit_config);
        div()
            .id(SharedString::from(format!("{id}-{index}")))
            .h(px(28.0))
            .px(px(11.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(7.0))
            .cursor_pointer()
            .text_size(tokens.font_caption())
            .when(selected, |this| {
                this.bg(tokens.palette.surface)
                    .text_color(tokens.palette.text)
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .when(!selected, |this| {
                this.text_color(tokens.palette.text_3)
                    .hover(move |style| style.text_color(tokens.palette.text))
            })
            .on_click(move |_, _, app| {
                let mutate = Rc::clone(&mutate);
                edit(Box::new(move |c| mutate(c, value)), app);
            })
            .child(*label)
    });
    div()
        .flex()
        .items_center()
        .gap(px(2.0))
        .p(px(3.0))
        .rounded(px(10.0))
        .border(px(1.0))
        .border_color(tokens.palette.border)
        .bg(tokens.palette.surface_2)
        .children(buttons)
}

fn theme_card(
    tokens: ThemeTokens,
    choice: ThemeChoice,
    selected: bool,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let border_color = if selected {
        tokens.palette.accent
    } else {
        tokens.palette.border
    };
    let background = if selected {
        tokens.palette.accent_soft
    } else {
        tokens.palette.surface_2
    };
    let title_color = if selected {
        tokens.palette.accent
    } else {
        tokens.palette.text
    };

    div()
        .id(SharedString::from(format!(
            "theme-card-{}",
            choice.as_str()
        )))
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(px(5.0))
        .p(px(14.0))
        .rounded(px(12.0))
        .border(px(if selected { 2.0 } else { 1.0 }))
        .border_color(border_color)
        .bg(background)
        .cursor_pointer()
        .on_click(move |_, _, app| on_click(app))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(tokens.font_body())
                        .font_weight(FontWeight::BOLD)
                        .text_color(title_color)
                        .child(choice.label()),
                )
                .child(if selected {
                    div()
                        .text_size(tokens.font_micro())
                        .text_color(tokens.palette.accent)
                        .child("当前使用")
                        .into_any_element()
                } else {
                    div().into_any_element()
                }),
        )
        .child(
            div()
                .text_size(tokens.font_micro())
                .text_color(tokens.palette.text_3)
                .child(choice.description()),
        )
}

/// 水平滑块配置：范围、步进与显示格式。
struct SliderSpec {
    min: f32,
    max: f32,
    step: f32,
    value: f32,
    suffix: &'static str,
    decimals: u8,
}

impl SliderSpec {
    fn fraction(&self) -> f32 {
        ((self.value - self.min) / (self.max - self.min).max(f32::EPSILON)).clamp(0.0, 1.0)
    }

    fn label(&self) -> String {
        if self.decimals == 0 {
            format!("{:.0}{}", self.value, self.suffix)
        } else {
            format!(
                "{:.*}{}",
                usize::from(self.decimals),
                self.value,
                self.suffix
            )
        }
    }
}

fn config_slider_row(
    tokens: impl std::borrow::Borrow<ThemeTokens>,
    edit_config: &EditConfig,
    id: &'static str,
    title: &'static str,
    description: &'static str,
    spec: SliderSpec,
    mutate: impl Fn(&mut Config, f32) + 'static,
) -> gpui_kit::AnyElement {
    let tokens = *tokens.borrow();
    let edit = Arc::clone(edit_config);
    let mutate = Rc::new(mutate);
    let value_label = spec.label();
    let fraction = spec.fraction();
    let min = spec.min;
    let max = spec.max;
    let step = spec.step;
    let slider = horizontal_slider(tokens, id, fraction, move |fraction, app| {
        let raw = min + fraction.clamp(0.0, 1.0) * (max - min);
        let stepped = ((raw / step).round() * step).clamp(min, max);
        let edit = Arc::clone(&edit);
        let mutate = Rc::clone(&mutate);
        edit(Box::new(move |c| mutate(c, stepped)), app);
    });
    setting_row(
        tokens,
        title,
        description,
        div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(div().w(px(170.0)).child(slider))
            .child(
                div()
                    .w(px(56.0))
                    .flex()
                    .justify_end()
                    .when_some(tokens.font_mono, |this, mono| this.font_family(mono))
                    .text_size(tokens.font_caption())
                    .text_color(tokens.palette.text)
                    .child(value_label),
            ),
    )
}

/// 横向滑块：点击定位并在按住时随鼠标拖动；元素内处理 move，不接管窗口。
fn horizontal_slider(
    tokens: impl std::borrow::Borrow<ThemeTokens>,
    id: &'static str,
    fraction: f32,
    on_change: impl Fn(f32, &mut App) + 'static,
) -> impl IntoElement {
    let tokens = *tokens.borrow();
    let fraction = fraction.clamp(0.0, 1.0);
    let bounds = Rc::new(Cell::new((0.0_f32, 1.0_f32)));
    let prepaint_bounds = Rc::clone(&bounds);
    let down_bounds = Rc::clone(&bounds);
    let move_bounds = Rc::clone(&bounds);
    let on_change_down = Rc::new(on_change);
    let on_change_move = Rc::clone(&on_change_down);

    div()
        .id(SharedString::from(format!("settings-slider-{id}")))
        .relative()
        .w_full()
        .h(px(18.0))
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
                .bg(tokens.palette.text),
        )
        .child(
            canvas(
                move |bounds, _, _| {
                    prepaint_bounds.set((bounds.origin.x.as_f32(), bounds.size.width.as_f32()));
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .on_mouse_down(MouseButton::Left, move |event, _, app| {
            let (left, width) = down_bounds.get();
            let f = ((event.position.x.as_f32() - left) / width.max(1.0)).clamp(0.0, 1.0);
            on_change_down(f, app);
        })
        .on_mouse_move(move |event: &MouseMoveEvent, _, app| {
            if !event.dragging() {
                return;
            }
            let (left, width) = move_bounds.get();
            let f = ((event.position.x.as_f32() - left) / width.max(1.0)).clamp(0.0, 1.0);
            on_change_move(f, app);
        })
}
