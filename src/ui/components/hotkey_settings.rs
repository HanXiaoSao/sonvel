use std::collections::{HashMap, HashSet};
use std::str::FromStr;

use global_hotkey::hotkey::HotKey;
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    App, ClickEvent, Context, FocusHandle, InteractiveElement, IntoElement, ParentElement, Render,
    Styled, Subscription, Window, div, px,
};

use crate::base::config::{Config, HotkeyAction};
use crate::ui::context::ThemeTokens;
use crate::ui::theme::control_radius;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShortcutScope {
    App,
    Global,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CaptureTarget {
    scope: ShortcutScope,
    action: HotkeyAction,
}

type SaveCallback = Box<
    dyn Fn(
            HashMap<HotkeyAction, String>,
            HashMap<HotkeyAction, String>,
            &mut App,
        ) -> Result<(), String>
        + 'static,
>;
type CaptureModeCallback = Box<dyn Fn(bool, &mut App) + 'static>;
type ProbeCallback = Box<
    dyn Fn(&HashMap<HotkeyAction, String>, &HashMap<HotkeyAction, String>) -> Result<(), String>
        + 'static,
>;

pub struct HotkeySettings {
    app_bindings: HashMap<HotkeyAction, String>,
    global_bindings: HashMap<HotkeyAction, String>,
    capture_target: Option<CaptureTarget>,
    capture_focus: Vec<FocusHandle>,
    panel_focus: FocusHandle,
    tokens: ThemeTokens,
    on_save: SaveCallback,
    on_capture_mode: CaptureModeCallback,
    on_probe: ProbeCallback,
    message: Option<(String, bool)>,
    _keystroke_interceptor: Option<Subscription>,
}

impl HotkeySettings {
    pub fn new(
        cx: &mut Context<Self>,
        tokens: ThemeTokens,
        app_bindings: HashMap<HotkeyAction, String>,
        global_bindings: HashMap<HotkeyAction, String>,
        on_save: impl Fn(
            HashMap<HotkeyAction, String>,
            HashMap<HotkeyAction, String>,
            &mut App,
        ) -> Result<(), String>
        + 'static,
        on_probe: impl Fn(
            &HashMap<HotkeyAction, String>,
            &HashMap<HotkeyAction, String>,
        ) -> Result<(), String>
        + 'static,
        on_capture_mode: impl Fn(bool, &mut App) + 'static,
    ) -> Self {
        let mut settings = Self {
            app_bindings,
            global_bindings,
            capture_target: None,
            capture_focus: (0..HotkeyAction::ALL.len() * 2)
                .map(|_| cx.focus_handle().tab_stop(true))
                .collect(),
            panel_focus: cx.focus_handle(),
            tokens,
            on_save: Box::new(on_save),
            on_capture_mode: Box::new(on_capture_mode),
            on_probe: Box::new(on_probe),
            message: None,
            _keystroke_interceptor: None,
        };

        let weak_settings = cx.weak_entity();
        settings._keystroke_interceptor =
            Some(cx.intercept_keystrokes(move |event, window, app| {
                let Some(settings) = weak_settings.upgrade() else {
                    return;
                };
                let target = settings.read(app).capture_target;
                let Some(target) = target else {
                    return;
                };
                if !settings
                    .read(app)
                    .capture_focus_for(target)
                    .is_focused(window)
                {
                    settings.update(app, |settings, cx| settings.cancel_capture(cx));
                    return;
                }

                app.stop_propagation();
                let keystroke = event.keystroke.clone();
                settings.update(app, |settings, cx| {
                    settings.capture_keystroke(keystroke, window, cx);
                });
            }));

        settings
    }

    pub fn update_tokens(&mut self, tokens: ThemeTokens, cx: &mut Context<Self>) {
        if self.tokens.font_scale != tokens.font_scale
            || self.tokens.control_style != tokens.control_style
            || self.tokens.input_background != tokens.input_background
            || self.tokens.muted_foreground != tokens.muted_foreground
            || self.tokens.foreground != tokens.foreground
            || self.tokens.border != tokens.border
            || self.tokens.surface != tokens.surface
            || self.tokens.accent != tokens.accent
            || self.tokens.accent_foreground != tokens.accent_foreground
            || self.tokens.danger != tokens.danger
        {
            self.tokens = tokens;
            cx.notify();
        }
    }

    pub(crate) fn cancel_capture(&mut self, cx: &mut Context<Self>) {
        if self.capture_target.take().is_some() {
            (self.on_capture_mode)(false, cx);
            self.message = None;
            cx.notify();
        }
    }

    fn start_capture(
        &mut self,
        target: CaptureTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.capture_target.replace(target).is_none() {
            (self.on_capture_mode)(true, cx);
        }
        self.message = Some((
            match target.scope {
                ShortcutScope::App => "请按下应用内快捷键；按 Esc 取消".to_owned(),
                ShortcutScope::Global => "请按下全局快捷键；按 Esc 取消".to_owned(),
            },
            false,
        ));
        self.capture_focus_for(target).focus(window, cx);
        cx.notify();
    }

    fn capture_keystroke(
        &mut self,
        keystroke: gpui_kit::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.capture_target else {
            return;
        };
        let key = keystroke.key.to_ascii_lowercase();
        if is_modifier_key(&key) {
            return;
        }
        if key == "escape" && !keystroke.modifiers.modified() {
            self.finish_capture(window, cx);
            self.message = None;
            cx.notify();
            return;
        }

        let binding = match binding_from_keystroke(&keystroke, target.scope) {
            Ok(binding) => binding,
            Err(error) => {
                self.message = Some((error, true));
                cx.notify();
                return;
            }
        };
        self.bindings_mut(target.scope)
            .insert(target.action, binding.clone());
        self.finish_capture(window, cx);
        self.message = if let Some((first, second)) = find_duplicate(self.bindings(target.scope)) {
            Some((
                format!(
                    "{}快捷键冲突：{} 与 {} 重复",
                    scope_label(target.scope),
                    first.label(),
                    second.label()
                ),
                true,
            ))
        } else {
            let single_key_warning = target.scope == ShortcutScope::App && !binding.contains('+');
            Some((
                if single_key_warning {
                    format!(
                        "已捕获 {}；单键可能影响打字，保存后生效",
                        display_binding(&binding)
                    )
                } else {
                    format!("已捕获 {}；保存后生效", display_binding(&binding))
                },
                false,
            ))
        };
        cx.notify();
    }

    fn finish_capture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.capture_target.take().is_some() {
            (self.on_capture_mode)(false, cx);
            self.panel_focus.focus(window, cx);
        }
    }

    fn capture_focus_for(&self, target: CaptureTarget) -> &FocusHandle {
        &self.capture_focus
            [scope_index(target.scope) * HotkeyAction::ALL.len() + action_index(target.action)]
    }

    fn clear_binding(&mut self, target: CaptureTarget, cx: &mut Context<Self>) {
        self.cancel_capture(cx);
        self.bindings_mut(target.scope)
            .insert(target.action, String::new());
        self.message = find_duplicate(self.bindings(target.scope)).map(|(first, second)| {
            (
                format!(
                    "{}快捷键冲突：{} 与 {} 重复",
                    scope_label(target.scope),
                    first.label(),
                    second.label()
                ),
                true,
            )
        });
        cx.notify();
    }

    fn save(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.persist_bindings(self.app_bindings.clone(), self.global_bindings.clone(), cx);
    }

    fn restore_defaults(
        &mut self,
        scope: ShortcutScope,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let defaults = Config::default();
        let (app_bindings, global_bindings) = match scope {
            ShortcutScope::App => (defaults.app_hotkeys, self.global_bindings.clone()),
            ShortcutScope::Global => (self.app_bindings.clone(), defaults.global_hotkeys),
        };
        self.persist_bindings(app_bindings, global_bindings, cx);
    }

    fn clear_all_global(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let global_bindings = HotkeyAction::ALL
            .iter()
            .map(|action| (*action, String::new()))
            .collect();
        self.persist_bindings(self.app_bindings.clone(), global_bindings, cx);
    }

    fn persist_bindings(
        &mut self,
        app_bindings: HashMap<HotkeyAction, String>,
        global_bindings: HashMap<HotkeyAction, String>,
        cx: &mut Context<Self>,
    ) {
        self.cancel_capture(cx);
        if let Some(error) = validate_bindings(&app_bindings, ShortcutScope::App) {
            self.message = Some((error, true));
            cx.notify();
            return;
        }
        if let Some(error) = validate_bindings(&global_bindings, ShortcutScope::Global) {
            self.message = Some((error, true));
            cx.notify();
            return;
        }

        if let Err(error) = (self.on_probe)(&app_bindings, &global_bindings) {
            self.message = Some((format!("绑定未保存：{error}"), true));
            cx.notify();
            return;
        }

        match (self.on_save)(app_bindings.clone(), global_bindings.clone(), cx) {
            Ok(()) => {
                self.app_bindings = app_bindings;
                self.global_bindings = global_bindings;
                self.message = Some(("快捷键配置已保存".to_owned(), false));
            }
            Err(error) => self.message = Some((error, true)),
        }
        cx.notify();
    }

    fn bindings(&self, scope: ShortcutScope) -> &HashMap<HotkeyAction, String> {
        match scope {
            ShortcutScope::App => &self.app_bindings,
            ShortcutScope::Global => &self.global_bindings,
        }
    }

    fn bindings_mut(&mut self, scope: ShortcutScope) -> &mut HashMap<HotkeyAction, String> {
        match scope {
            ShortcutScope::App => &mut self.app_bindings,
            ShortcutScope::Global => &mut self.global_bindings,
        }
    }

    fn capture_is_active(&self, target: CaptureTarget) -> bool {
        self.capture_target == Some(target)
    }

    pub(crate) fn is_capturing(&self) -> bool {
        self.capture_target.is_some()
    }

    pub(crate) fn report_registration_failure(
        &mut self,
        action: HotkeyAction,
        binding: &str,
        reason: &str,
        cx: &mut Context<Self>,
    ) {
        self.message = Some((
            format!(
                "全局快捷键注册失败（可能被占用）：{} {}；{}",
                action.label(),
                display_binding(binding),
                reason
            ),
            true,
        ));
        cx.notify();
    }

    fn has_duplicate(&self, target: CaptureTarget) -> bool {
        duplicate_actions(self.bindings(target.scope)).contains(&target.action)
    }
}

impl Render for HotkeySettings {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.tokens;
        let text_size = px(13.0 * tokens.font_scale);
        let mut app_section = settings_section(
            "应用内快捷键（仅在软件聚焦时生效）",
            "应用内按键只在主窗口聚焦时处理；单键可能影响打字。",
            tokens,
        );
        let mut global_section = settings_section(
            "全局快捷键（后台控制）",
            "全局快捷键至少使用三个键的组合，例如 Ctrl+Alt+X。",
            tokens,
        );

        for action in HotkeyAction::ALL {
            let app_target = CaptureTarget {
                scope: ShortcutScope::App,
                action,
            };
            let app_focus = self.capture_focus_for(app_target).clone();
            app_section = app_section.child(hotkey_row(
                app_target,
                self.app_bindings
                    .get(&action)
                    .map(String::as_str)
                    .unwrap_or(""),
                self.capture_is_active(app_target),
                self.has_duplicate(app_target),
                &app_focus,
                tokens,
                cx.listener(move |settings, _, window, cx| {
                    settings.start_capture(app_target, window, cx);
                }),
                cx.listener(move |settings, _, _, cx| settings.clear_binding(app_target, cx)),
            ));

            let global_target = CaptureTarget {
                scope: ShortcutScope::Global,
                action,
            };
            let global_focus = self.capture_focus_for(global_target).clone();
            global_section = global_section.child(hotkey_row(
                global_target,
                self.global_bindings
                    .get(&action)
                    .map(String::as_str)
                    .unwrap_or(""),
                self.capture_is_active(global_target),
                self.has_duplicate(global_target),
                &global_focus,
                tokens,
                cx.listener(move |settings, _, window, cx| {
                    settings.start_capture(global_target, window, cx);
                }),
                cx.listener(move |settings, _, _, cx| settings.clear_binding(global_target, cx)),
            ));
        }

        app_section = app_section.child(
            Button::new("restore-app-hotkeys")
                .label("还原应用内默认")
                .on_click(cx.listener(|settings, event, window, cx| {
                    settings.restore_defaults(ShortcutScope::App, event, window, cx);
                })),
        );
        global_section = global_section
            .child(
                Button::new("restore-global-hotkeys")
                    .label("还原全局默认")
                    .on_click(cx.listener(|settings, event, window, cx| {
                        settings.restore_defaults(ShortcutScope::Global, event, window, cx);
                    })),
            )
            .child(
                Button::new("clear-global-hotkeys")
                    .label("清空全部全局快捷键")
                    .on_click(cx.listener(Self::clear_all_global)),
            );

        let mut content = div()
            .w_full()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .gap_3()
            .overflow_y_scrollbar()
            .rounded(control_radius(tokens.control_style))
            .border(px(1.0))
            .border_color(tokens.border)
            .bg(tokens.surface)
            .p_4()
            .track_focus(&self.panel_focus)
            .child(
                div()
                    .text_size(text_size)
                    .text_color(tokens.foreground)
                    .child("快捷键"),
            )
            .child(app_section)
            .child(global_section);

        content = content.child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    Button::new("save-hotkey-settings")
                        .label("保存快捷键")
                        .primary()
                        .on_click(cx.listener(Self::save)),
                )
                .when_some(self.message.as_ref(), |this, (message, is_error)| {
                    this.child(
                        div()
                            .text_size(px(12.0 * tokens.font_scale))
                            .text_color(if *is_error {
                                tokens.danger
                            } else {
                                tokens.accent
                            })
                            .child(message.clone()),
                    )
                }),
        );
        content
    }
}

fn settings_section(
    title: &'static str,
    description: &'static str,
    tokens: ThemeTokens,
) -> gpui_kit::Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_2()
        .rounded(control_radius(tokens.control_style))
        .border(px(1.0))
        .border_color(tokens.border)
        .p_3()
        .child(
            div()
                .text_size(px(13.0 * tokens.font_scale))
                .text_color(tokens.foreground)
                .child(title),
        )
        .child(
            div()
                .text_size(px(11.0 * tokens.font_scale))
                .text_color(tokens.muted_foreground)
                .child(description),
        )
}

// UI 行构建函数，参数即布局输入，拆结构体反而降低可读性。
#[allow(clippy::too_many_arguments)]
fn hotkey_row(
    target: CaptureTarget,
    binding: &str,
    is_capturing: bool,
    has_duplicate: bool,
    focus: &FocusHandle,
    tokens: ThemeTokens,
    on_capture: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_clear: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let (border_color, text_color, label) = if is_capturing {
        (tokens.accent, tokens.accent_foreground, "按下快捷键…")
    } else if has_duplicate {
        (tokens.danger, tokens.foreground, "快捷键重复")
    } else if binding.is_empty() {
        (tokens.border, tokens.muted_foreground, "未设置")
    } else {
        (tokens.border, tokens.foreground, "")
    };
    let shown_binding = if is_capturing || has_duplicate || binding.is_empty() {
        label.to_owned()
    } else {
        display_binding(binding)
    };

    div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .w(px(90.0))
                .text_size(px(12.0 * tokens.font_scale))
                .text_color(tokens.foreground)
                .child(target.action.label()),
        )
        .child(
            div()
                .h(px(32.0))
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .items_center()
                .px_2()
                .rounded(control_radius(tokens.control_style))
                .border(px(if is_capturing { 2.0 } else { 1.0 }))
                .border_color(border_color)
                .bg(if is_capturing {
                    tokens.accent
                } else {
                    tokens.input_background
                })
                .text_size(px(12.0 * tokens.font_scale))
                .text_color(text_color)
                .track_focus(focus)
                .child(shown_binding),
        )
        .child(
            Button::new(format!(
                "capture-hotkey-{:?}-{:?}",
                target.scope, target.action
            ))
            .label(if is_capturing {
                "等待按键…"
            } else {
                "捕获/修改"
            })
            .on_click(on_capture),
        )
        .child(
            Button::new(format!(
                "clear-hotkey-{:?}-{:?}",
                target.scope, target.action
            ))
            .label("清除")
            .on_click(on_clear),
        )
}

pub(crate) fn app_action_for_keystroke(
    bindings: &HashMap<HotkeyAction, String>,
    keystroke: &gpui_kit::Keystroke,
) -> Option<HotkeyAction> {
    let pressed_binding = binding_from_keystroke(keystroke, ShortcutScope::App).ok()?;
    let pressed = HotKey::from_str(&pressed_binding).ok()?;
    HotkeyAction::ALL.into_iter().find(|action| {
        bindings
            .get(action)
            .and_then(|binding| HotKey::from_str(binding).ok())
            .is_some_and(|binding| binding.id() == pressed.id())
    })
}

pub(crate) fn app_global_binding_conflicts(
    app_bindings: &HashMap<HotkeyAction, String>,
    global_binding: &str,
) -> bool {
    let Ok(global_hotkey) = HotKey::from_str(global_binding) else {
        return false;
    };
    app_bindings.values().any(|binding| {
        HotKey::from_str(binding).is_ok_and(|app_hotkey| app_hotkey.id() == global_hotkey.id())
    })
}

fn binding_from_keystroke(
    keystroke: &gpui_kit::Keystroke,
    scope: ShortcutScope,
) -> Result<String, String> {
    let key = normalized_key_token(&keystroke.key)
        .ok_or_else(|| format!("无法识别按键「{}」，请尝试其他按键", keystroke.key))?;
    if keystroke.modifiers.function {
        return Err("不支持 Fn 修饰键".to_owned());
    }

    let mut parts = Vec::with_capacity(5);
    let modifiers = keystroke.modifiers;
    if modifiers.control {
        parts.push("Ctrl");
    }
    if modifiers.alt {
        parts.push("Alt");
    }
    if modifiers.shift {
        parts.push("Shift");
    }
    if modifiers.platform {
        parts.push("Meta");
    }
    parts.push(key.as_str());

    if scope == ShortcutScope::Global && parts.len() < 3 {
        return Err("全局快捷键需至少 3 个按键组合".to_owned());
    }

    let binding = parts.join("+");
    HotKey::from_str(&binding)
        .map(|_| binding.clone())
        .map_err(|error| format!("此按键组合不受支持：{error}"))
}

fn normalized_key_token(key: &str) -> Option<String> {
    let lower = key.trim().to_ascii_lowercase();
    let token = match lower.as_str() {
        " " | "space" => "Space",
        "esc" | "escape" => "Escape",
        "return" | "enter" => "Enter",
        "left" | "arrowleft" => "Left",
        "right" | "arrowright" => "Right",
        "up" | "arrowup" => "Up",
        "down" | "arrowdown" => "Down",
        "pageup" | "page_up" => "PageUp",
        "pagedown" | "page_down" => "PageDown",
        "minus" | "-" => "Minus",
        "equal" | "=" => "Equal",
        "comma" | "," => "Comma",
        "period" | "." => "Period",
        "slash" | "/" => "Slash",
        "semicolon" | ";" => "Semicolon",
        "quote" | "'" => "Quote",
        "backquote" | "`" => "Backquote",
        "backslash" | "\\" => "Backslash",
        "bracketleft" | "[" => "BracketLeft",
        "bracketright" | "]" => "BracketRight",
        "control" | "ctrl" | "controlleft" | "controlright" | "alt" | "altleft" | "altright"
        | "shift" | "shiftleft" | "shiftright" | "meta" | "metaleft" | "metaright" | "super"
        | "fn" | "" => return None,
        _ if lower.len() == 1
            && lower
                .chars()
                .all(|character| character.is_ascii_alphanumeric()) =>
        {
            return Some(lower.to_ascii_uppercase());
        }
        _ if lower.starts_with('f')
            && lower[1..]
                .parse::<u8>()
                .is_ok_and(|number| (1..=24).contains(&number)) =>
        {
            return Some(lower.to_ascii_uppercase());
        }
        _ if lower
            .chars()
            .all(|character| character.is_ascii_alphanumeric()) =>
        {
            return Some(lower);
        }
        _ => return None,
    };
    Some(token.to_owned())
}

fn is_modifier_key(key: &str) -> bool {
    matches!(
        key,
        "control"
            | "ctrl"
            | "controlleft"
            | "controlright"
            | "alt"
            | "altleft"
            | "altright"
            | "shift"
            | "shiftleft"
            | "shiftright"
            | "meta"
            | "metaleft"
            | "metaright"
            | "super"
            | "fn"
    )
}

fn validate_bindings(
    bindings: &HashMap<HotkeyAction, String>,
    scope: ShortcutScope,
) -> Option<String> {
    for action in HotkeyAction::ALL {
        let binding = bindings.get(&action).map(String::as_str).unwrap_or("");
        if binding.is_empty() {
            continue;
        }
        if scope == ShortcutScope::Global
            && binding
                .split('+')
                .filter(|part| !part.trim().is_empty())
                .count()
                < 3
        {
            return Some(format!(
                "{}{}",
                action.label(),
                "：全局快捷键需至少 3 个按键组合"
            ));
        }
        if let Err(error) = HotKey::from_str(binding) {
            return Some(format!("{}快捷键格式无效：{error}", action.label()));
        }
    }
    find_duplicate(bindings).map(|(first, second)| {
        format!(
            "{}快捷键冲突：{} 与 {} 重复",
            scope_label(scope),
            first.label(),
            second.label()
        )
    })
}

fn find_duplicate(
    bindings: &HashMap<HotkeyAction, String>,
) -> Option<(HotkeyAction, HotkeyAction)> {
    let mut ids = HashMap::with_capacity(HotkeyAction::ALL.len());
    for action in HotkeyAction::ALL {
        let binding = bindings.get(&action).map(String::as_str).unwrap_or("");
        if binding.is_empty() {
            continue;
        }
        if let Ok(hotkey) = HotKey::from_str(binding)
            && let Some(previous) = ids.insert(hotkey.id(), action)
        {
            return Some((previous, action));
        }
    }
    None
}

fn duplicate_actions(bindings: &HashMap<HotkeyAction, String>) -> HashSet<HotkeyAction> {
    let mut ids = HashMap::with_capacity(HotkeyAction::ALL.len());
    let mut duplicates = HashSet::new();
    for action in HotkeyAction::ALL {
        let binding = bindings.get(&action).map(String::as_str).unwrap_or("");
        if binding.is_empty() {
            continue;
        }
        if let Ok(hotkey) = HotKey::from_str(binding)
            && let Some(previous) = ids.insert(hotkey.id(), action)
        {
            duplicates.insert(previous);
            duplicates.insert(action);
        }
    }
    duplicates
}

fn display_binding(binding: &str) -> String {
    binding
        .split('+')
        .map(|part| match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => "Ctrl".to_owned(),
            "alt" | "option" => "Alt".to_owned(),
            "shift" => "Shift".to_owned(),
            "meta" | "super" | "cmd" | "command" => "Win".to_owned(),
            "space" => "Space".to_owned(),
            "left" | "arrowleft" => "Left".to_owned(),
            "right" | "arrowright" => "Right".to_owned(),
            "up" | "arrowup" => "Up".to_owned(),
            "down" | "arrowdown" => "Down".to_owned(),
            key => key.to_ascii_uppercase(),
        })
        .collect::<Vec<_>>()
        .join("+")
}

fn scope_label(scope: ShortcutScope) -> &'static str {
    match scope {
        ShortcutScope::App => "应用内",
        ShortcutScope::Global => "全局",
    }
}

fn scope_index(scope: ShortcutScope) -> usize {
    match scope {
        ShortcutScope::App => 0,
        ShortcutScope::Global => 1,
    }
}

fn action_index(action: HotkeyAction) -> usize {
    match action {
        HotkeyAction::PlayPause => 0,
        HotkeyAction::Prev => 1,
        HotkeyAction::Next => 2,
        HotkeyAction::SeekForward => 3,
        HotkeyAction::SeekBackward => 4,
        HotkeyAction::VolumeUp => 5,
        HotkeyAction::VolumeDown => 6,
    }
}
