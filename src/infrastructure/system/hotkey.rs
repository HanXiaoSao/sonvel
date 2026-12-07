use std::collections::HashMap;
use std::io;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;

use crossbeam_channel::{Receiver, Sender, bounded};

use crate::base::bus::{self, AppEvent, EventSender, HotkeyCommand};
use crate::base::config::HotkeyAction;

pub struct HotkeyRuntime {
    updates: Sender<HotkeyCommand>,
    shutdown: Arc<AtomicBool>,
}

impl HotkeyRuntime {
    pub fn spawn(
        events: EventSender,
        initial_app_bindings: HashMap<HotkeyAction, String>,
        initial_global_bindings: HashMap<HotkeyAction, String>,
    ) -> io::Result<Self> {
        #[cfg(windows)]
        {
            let (updates, receiver) = bounded(100);
            let shutdown = Arc::new(AtomicBool::new(false));
            let worker_shutdown = Arc::clone(&shutdown);
            thread::Builder::new()
                .name("sonvel-global-hotkeys".to_owned())
                .spawn(move || {
                    run_hotkey_thread(
                        events,
                        initial_app_bindings,
                        initial_global_bindings,
                        receiver,
                        worker_shutdown,
                    )
                })?;
            Ok(Self { updates, shutdown })
        }

        #[cfg(not(windows))]
        {
            let _ = (events, initial_app_bindings, initial_global_bindings);
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "global hotkeys are currently supported only on Windows",
            ))
        }
    }

    pub fn update_sender(&self) -> Sender<HotkeyCommand> {
        self.updates.clone()
    }
}

impl Drop for HotkeyRuntime {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
    }
}

#[cfg(windows)]
fn run_hotkey_thread(
    events: EventSender,
    initial_app_bindings: HashMap<HotkeyAction, String>,
    initial_global_bindings: HashMap<HotkeyAction, String>,
    updates: Receiver<HotkeyCommand>,
    shutdown: Arc<AtomicBool>,
) {
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, QS_ALLINPUT,
        TranslateMessage, WM_QUIT,
    };

    let manager = match GlobalHotKeyManager::new() {
        Ok(manager) => manager,
        Err(error) => {
            tracing::error!(error = %error, "failed to initialize global hotkey manager");
            return;
        }
    };
    let event_receiver = GlobalHotKeyEvent::receiver().clone();
    let mut hotkeys_by_id: HashMap<u32, HotkeyAction> = HashMap::new();
    let mut registered_hotkeys = Vec::new();
    let mut app_bindings = initial_app_bindings;
    let mut global_bindings = initial_global_bindings;
    let mut capture_mode = false;
    let mut window_focused = true;
    replace_hotkeys(
        &manager,
        &mut registered_hotkeys,
        &mut hotkeys_by_id,
        &events,
        &app_bindings,
        &global_bindings,
        capture_mode,
        window_focused,
    );

    let mut message: MSG = unsafe { std::mem::zeroed() };
    while !shutdown.load(Ordering::Acquire) {
        while unsafe { PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
            if message.message == WM_QUIT {
                return;
            }
            unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }

        for event in event_receiver.try_iter() {
            if event.state() != HotKeyState::Pressed {
                continue;
            }
            if let Some(action) = hotkeys_by_id.get(&event.id()) {
                bus::emit(&events, AppEvent::HotkeyPressed(*action));
            }
        }

        match updates.try_recv() {
            Ok(HotkeyCommand::ReplaceBindings {
                app_bindings: new_app_bindings,
                global_bindings: new_global_bindings,
            }) => {
                app_bindings = new_app_bindings;
                global_bindings = new_global_bindings;
                if !capture_mode {
                    replace_hotkeys(
                        &manager,
                        &mut registered_hotkeys,
                        &mut hotkeys_by_id,
                        &events,
                        &app_bindings,
                        &global_bindings,
                        capture_mode,
                        window_focused,
                    );
                }
            }
            Ok(HotkeyCommand::SetCaptureMode(enabled)) => {
                if capture_mode != enabled {
                    capture_mode = enabled;
                    replace_hotkeys(
                        &manager,
                        &mut registered_hotkeys,
                        &mut hotkeys_by_id,
                        &events,
                        &app_bindings,
                        &global_bindings,
                        capture_mode,
                        window_focused,
                    );
                }
            }
            Ok(HotkeyCommand::ProbeBindings {
                app_bindings: candidate_app,
                global_bindings: candidate_global,
                response,
            }) => {
                // 临时卸载当前热键，避免把软件自己的占用误判为外部冲突。
                replace_hotkeys(
                    &manager,
                    &mut registered_hotkeys,
                    &mut hotkeys_by_id,
                    &events,
                    &app_bindings,
                    &global_bindings,
                    true,
                    window_focused,
                );
                let result = probe_global_bindings(&manager, &candidate_app, &candidate_global);
                replace_hotkeys(
                    &manager,
                    &mut registered_hotkeys,
                    &mut hotkeys_by_id,
                    &events,
                    &app_bindings,
                    &global_bindings,
                    capture_mode,
                    window_focused,
                );
                let _ = response.send(result);
            }
            Ok(HotkeyCommand::SetWindowFocused(focused)) => {
                if window_focused != focused {
                    window_focused = focused;
                    if !capture_mode {
                        replace_hotkeys(
                            &manager,
                            &mut registered_hotkeys,
                            &mut hotkeys_by_id,
                            &events,
                            &app_bindings,
                            &global_bindings,
                            capture_mode,
                            window_focused,
                        );
                    }
                }
            }
            Err(crossbeam_channel::TryRecvError::Disconnected) => return,
            Err(crossbeam_channel::TryRecvError::Empty) => {}
        }

        // 阻塞到「有窗口消息」或 50ms 超时。
        //
        // 这里**不能**改成阻塞在 channel 上：`global_hotkey` 的 WM_HOTKEY 是投递到
        // 本线程消息队列的，消息泵一旦停摆，全局快捷键就彻底失效。用
        // `MsgWaitForMultipleObjectsEx` 既保持消息泵活着，又不会像 `sleep(8ms)`
        // 那样空闲时每秒唤醒 125 次。
        //
        // 代价：配置类命令（换绑定、切捕获模式）最多延迟 50ms 生效，用户无感。
        unsafe {
            MsgWaitForMultipleObjectsEx(0, std::ptr::null(), 50, QS_ALLINPUT, 0);
        }
    }
}

// 热键替换需要同时操作 manager、注册表、映射与事件发送端，参数无法自然合并。
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
fn replace_hotkeys(
    manager: &global_hotkey::GlobalHotKeyManager,
    registered_hotkeys: &mut Vec<global_hotkey::hotkey::HotKey>,
    hotkeys_by_id: &mut HashMap<u32, HotkeyAction>,
    events: &EventSender,
    app_bindings: &HashMap<HotkeyAction, String>,
    global_bindings: &HashMap<HotkeyAction, String>,
    capture_mode: bool,
    window_focused: bool,
) {
    use global_hotkey::hotkey::HotKey;
    use std::collections::HashSet;
    use std::str::FromStr;

    for hotkey in registered_hotkeys.drain(..) {
        if let Err(error) = manager.unregister(hotkey) {
            tracing::warn!(?hotkey, error = %error, "failed to unregister previous global hotkey");
        }
    }
    hotkeys_by_id.clear();

    if capture_mode {
        return;
    }

    let app_hotkey_ids = app_bindings
        .values()
        .filter_map(|binding| HotKey::from_str(binding).ok().map(|hotkey| hotkey.id()))
        .collect::<HashSet<_>>();

    for action in HotkeyAction::ALL {
        let binding = global_bindings
            .get(&action)
            .map(|value| value.trim())
            .unwrap_or("");
        if binding.is_empty() {
            continue;
        }

        let hotkey = match HotKey::from_str(binding) {
            Ok(hotkey) => hotkey,
            Err(error) => {
                report_registration_failure(events, action, binding, error.to_string());
                continue;
            }
        };
        if hotkeys_by_id.contains_key(&hotkey.id()) {
            report_registration_failure(
                events,
                action,
                binding,
                "duplicate global shortcut".to_owned(),
            );
            continue;
        }
        if window_focused && app_hotkey_ids.contains(&hotkey.id()) {
            tracing::debug!(
                action = ?action,
                binding,
                "global hotkey conflicts with a focused-window shortcut; app shortcut takes priority"
            );
            continue;
        }
        match manager.register(hotkey) {
            Ok(()) => {
                registered_hotkeys.push(hotkey);
                hotkeys_by_id.insert(hotkey.id(), action);
            }
            Err(error) => {
                report_registration_failure(events, action, binding, error.to_string());
            }
        }
    }
}

#[cfg(windows)]
fn report_registration_failure(
    events: &EventSender,
    action: HotkeyAction,
    binding: &str,
    reason: String,
) {
    tracing::error!(
        action = ?action,
        binding,
        reason = %reason,
        "failed to register global hotkey"
    );
    bus::emit(
        events,
        AppEvent::HotkeyRegistrationFailed {
            action,
            binding: binding.to_owned(),
            reason,
        },
    );
}

/// 在后台试注册候选全局热键；无论成功与否都不保留注册，结果仅用于拦截保存。
#[cfg(windows)]
fn probe_global_bindings(
    manager: &global_hotkey::GlobalHotKeyManager,
    _app_bindings: &HashMap<HotkeyAction, String>,
    global_bindings: &HashMap<HotkeyAction, String>,
) -> Result<(), String> {
    use global_hotkey::hotkey::HotKey;
    use std::collections::HashSet;
    use std::str::FromStr;

    let mut registered = Vec::new();
    let mut seen = HashSet::new();
    let mut result = Ok(());

    for action in HotkeyAction::ALL {
        let binding = global_bindings
            .get(&action)
            .map(|value| value.trim())
            .unwrap_or("");
        if binding.is_empty() {
            continue;
        }
        let hotkey = match HotKey::from_str(binding) {
            Ok(hotkey) => hotkey,
            Err(error) => {
                result = Err(format!("{} {}：{}", action.label(), binding, error));
                break;
            }
        };
        if !seen.insert(hotkey.id()) {
            result = Err(format!("{} {}：全局快捷键重复", action.label(), binding));
            break;
        }
        if let Err(error) = manager.register(hotkey) {
            result = Err(format!(
                "注册失败（可能被其他软件占用）：{} {}；{}",
                action.label(),
                binding,
                error
            ));
            break;
        }
        registered.push(hotkey);
    }

    for hotkey in registered {
        let _ = manager.unregister(hotkey);
    }
    result
}
