//! 让窗口外框与当前应用主题保持一致。
//!
//! 自绘标题栏后，客户区只覆盖到窗口顶部：`WM_NCCALCSIZE` 只把顶边还原，
//! 左右下三边各留 1px 非客户区。这 1px 由 DWM 按「沉浸式深色模式」着色，
//! 而 GPUI 只在创建窗口时按**系统**外观设置一次该属性。
//!
//! 于是「系统深色 + 应用浅色」时，浅色界面周围会露出一圈近黑的细边。
//! 这里把深色模式与边框色都对齐到应用主题，浅色像浅色、深色像深色。
//!
//! 仅 Windows 生效；其他平台是空实现。

use gpui_kit::{Hsla, Window};

/// 把窗口的 DWM 外观（深色模式 + 1px 边框色）对齐到给定主题。
pub fn sync(window: &Window, is_dark: bool, background: Hsla) {
    #[cfg(windows)]
    {
        use std::mem::size_of;

        use windows_sys::Win32::Graphics::Dwm::{
            DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
        };

        let Some(hwnd) = window_hwnd(window) else {
            return;
        };
        let dark: i32 = i32::from(is_dark);
        let border = colorref(background);

        // 旧系统可能不支持这两个属性，失败就直接忽略：最坏情况是保留原来的 1px 边。
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                std::ptr::from_ref(&dark).cast(),
                size_of::<i32>() as u32,
            );
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR as u32,
                std::ptr::from_ref(&border).cast(),
                size_of::<u32>() as u32,
            );
        }
    }

    #[cfg(not(windows))]
    {
        let _ = (window, is_dark, background);
    }
}

/// 把当前主题的外观同步到所有已打开的窗口。
///
/// 主题切换时调用；`Root` 只持有一个窗口，这里仍然按窗口列表处理，
/// 避免将来加了设置窗口后漏同步。
pub fn sync_all(app: &mut gpui_kit::App) {
    use gpui_kit::component::ActiveTheme as _;

    let is_dark = app.theme().mode.is_dark();
    let background = app.theme().background;
    for handle in app.windows() {
        let _ = handle.update(app, |_, window, _| {
            sync(window, is_dark, background);
        });
    }
}

#[cfg(windows)]
fn window_hwnd(window: &Window) -> Option<windows_sys::Win32::Foundation::HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    // `Window` 自带同名方法返回 `AnyWindowHandle`，这里必须走 trait 拿原始句柄。
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(handle) => {
            Some(handle.hwnd.get() as windows_sys::Win32::Foundation::HWND)
        }
        _ => None,
    }
}

/// `Hsla` 转 Windows 的 `COLORREF`（0x00BBGGRR）。
#[cfg(windows)]
fn colorref(color: Hsla) -> u32 {
    let rgb = color.to_rgb();
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
    (channel(rgb.b) << 16) | (channel(rgb.g) << 8) | channel(rgb.r)
}
