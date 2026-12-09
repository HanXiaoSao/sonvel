//! 窗口外壳的 Windows 适配：客户区铺满窗口 + 外观跟随主题。
//!
//! # 为什么要接管 `WM_NCCALCSIZE`
//!
//! 自绘标题栏时 GPUI 只把客户区往上扩到窗口顶部，左右下三边各留约 1px
//! 非客户区。那一圈既没有 UI 绘制，也不是想要的描边——浅色主题下会露出
//! 一条深色细线，而且**只有三条边**，看起来像漏画了顶边。
//!
//! DWM 的 `DWMWA_BORDER_COLOR` 改不动它（实测无效），因为那块像素根本不在
//! 客户区里。所以这里直接接管 `WM_NCCALCSIZE`，把客户区扩到整个窗口矩形；
//! 作为交换，边缘缩放的命中区必须自己算（`WM_NCHITTEST`），否则窗口拖不动大小。
//!
//! 其余消息一律原样转发给 GPUI 自己的窗口过程，不改变任何输入行为。
//! 仅 Windows 生效；其他平台为空实现。

use gpui_kit::Window;

/// 边缘缩放的可抓取宽度（DIP，实际物理像素按 DPI 换算）。
const RESIZE_BAND_DIP: i32 = 5;

/// 把窗口外观与主题对齐，并在首次调用时安装客户区铺满所需的窗口过程。
///
/// 外框重算（`SetWindowPos` + `SWP_FRAMECHANGED`）必须**推迟到当前事件之后**：
/// 它会在同一调用栈里同步派发 `WM_MOVE` / `WM_SIZE`，而窗口创建阶段
/// GPUI 正持有 `App` 的可变借用，平台回调再去借就会报
/// "RefCell already borrowed / handling move for window"。
pub fn sync(window: &Window, cx: &mut gpui_kit::App, is_dark: bool) {
    #[cfg(windows)]
    {
        // 全部推迟到当前事件之后：窗口创建阶段 GPUI 仍持有 App 的可变借用，
        // 此时安装窗口过程或触发外框重算都会同步派发 WM_MOVE / WM_SIZE，
        // 平台回调再去借 App 就会报 "RefCell already borrowed"。
        window.defer(cx, move |window, _| {
            let Some(hwnd) = window_hwnd(window) else {
                return;
            };
            imp::install(hwnd);
            imp::apply_appearance(hwnd, is_dark);
            imp::refresh_frame(hwnd);
        });
    }

    #[cfg(not(windows))]
    {
        let _ = (window, cx, is_dark);
    }
}

/// 把当前主题同步到所有窗口（主题切换时调用）。
pub fn sync_all(app: &mut gpui_kit::App) {
    use gpui_kit::component::ActiveTheme as _;

    let is_dark = app.theme().mode.is_dark();
    for handle in app.windows() {
        let _ = handle.update(app, |_, window, cx| {
            sync(window, cx, is_dark);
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

#[cfg(windows)]
mod imp {
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Dwm::{
        DWMNCRP_ENABLED, DWMWA_BORDER_COLOR, DWMWA_NCRENDERING_POLICY,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DEFAULT,
        DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
    };
    use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
    use windows_sys::Win32::UI::Controls::MARGINS;
    use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, GWLP_WNDPROC, GetClientRect, IsZoomed, NCCALCSIZE_PARAMS, PostMessageW,
        SM_CXPADDEDBORDER, SM_CXSIZEFRAME, SM_CYSIZEFRAME, SWP_FRAMECHANGED, SWP_NOACTIVATE,
        SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos,
    };

    use super::RESIZE_BAND_DIP;

    const WM_NCCALCSIZE: u32 = 0x0083;
    const WM_NCHITTEST: u32 = 0x0084;
    /// 自定义消息：把外框重算排到消息循环里执行，避开事件派发期间的借用。
    const WM_REFRESH_FRAME: u32 = 0x8000 + 1;

    const HTLEFT: LRESULT = 10;
    const HTRIGHT: LRESULT = 11;
    const HTTOP: LRESULT = 12;
    const HTTOPLEFT: LRESULT = 13;
    const HTTOPRIGHT: LRESULT = 14;
    const HTBOTTOM: LRESULT = 15;
    const HTBOTTOMLEFT: LRESULT = 16;
    const HTBOTTOMRIGHT: LRESULT = 17;

    /// 窗口原本的窗口过程；未拦截的消息全部转给它。
    static ORIGINAL_PROC: AtomicIsize = AtomicIsize::new(0);
    static INSTALLED: AtomicBool = AtomicBool::new(false);

    pub fn install(hwnd: HWND) {
        if INSTALLED.swap(true, Ordering::AcqRel) {
            return;
        }
        let previous =
            unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, window_proc as *const () as isize) };
        ORIGINAL_PROC.store(previous, Ordering::Release);
    }

    /// 请求一次外框重算。
    ///
    /// 不能直接调 `SetWindowPos`：它会在调用栈内同步派发 `WM_MOVE` / `WM_SIZE`，
    /// 而 GPUI 此时可能正持有 `App` 借用，平台回调再借就会报错。
    /// 这里改为投递自定义消息，由消息循环在安全时机处理。
    pub fn refresh_frame(hwnd: HWND) {
        unsafe {
            PostMessageW(hwnd, WM_REFRESH_FRAME, 0, 0);
        }
    }

    pub fn apply_appearance(hwnd: HWND, is_dark: bool) {
        unsafe {
            let value: i32 = i32::from(is_dark);
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                std::ptr::from_ref(&value).cast(),
                std::mem::size_of::<i32>() as u32,
            );
            // 客户区已经铺满整个窗口，DWM 不应该再画任何描边。
            const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR as u32,
                std::ptr::from_ref(&DWMWA_COLOR_NONE).cast(),
                std::mem::size_of::<u32>() as u32,
            );
        }
        apply_corner_preference(hwnd);
        restore_shadow(hwnd);
    }

    /// 窗口圆角跟随系统设置。
    ///
    /// `DWMWCP_DEFAULT` 的含义就是「用系统默认」：
    /// - Windows 11 → 系统会给窗口加圆角（4~8px，随 DPI 缩放）
    /// - Windows 10 → 该系统没有圆角能力，保持直角
    ///
    /// **不能写死 `DWMWCP_ROUND`**：那会在 Win10 上无效（属性不存在），
    /// 又会在 Win11 上强制圆角、覆盖用户可能关掉的系统选项。
    ///
    /// Windows 10 build 22000 之前没有这个属性，`DwmSetWindowAttribute`
    /// 会返回 `E_INVALIDARG`——这是预期行为，**不能当成错误上报**，
    /// 否则 Win10 用户每次启动都会看到一条红字。
    fn apply_corner_preference(hwnd: HWND) {
        unsafe {
            let preference: i32 = DWMWCP_DEFAULT;
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                std::ptr::from_ref(&preference).cast(),
                std::mem::size_of::<i32>() as u32,
            );
        }
    }

    /// 把系统窗口阴影加回来。
    ///
    /// 接管 `WM_NCCALCSIZE` 之后，窗口的非客户区被压缩到 0，DWM 认为这个窗口
    /// 「没有边框」，于是不再绘制窗口阴影和缩放动画——视觉上就是一块光秃秃
    /// 贴在桌面上的方块。两个属性缺一不可：
    ///
    /// - `DWMWA_NCRENDERING_POLICY = ENABLED`：显式要求 DWM 继续为非客户区
    ///   做渲染（阴影、投影都属于这部分），否则压缩后的窗口会被当成无框窗口；
    /// - `DwmExtendFrameIntoClientArea(1,1,1,1)`：留一条 1px 的边框区域给 DWM，
    ///   让它有东西可以挂阴影。传 0 会让阴影消失，传过大会重新露出系统边框。
    ///
    /// 不改 `DWMWA_BORDER_COLOR`：描边已经由上面的 `COLOR_NONE` 关掉，
    /// 这里只负责阴影。
    fn restore_shadow(hwnd: HWND) {
        unsafe {
            let policy: i32 = DWMNCRP_ENABLED;
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_NCRENDERING_POLICY as u32,
                std::ptr::from_ref(&policy).cast(),
                std::mem::size_of::<i32>() as u32,
            );

            // 四边各 1px：足够让 DWM 判定「这是有边框的窗口」，又不至于
            // 在客户区里露出一条可见的系统描边。
            let margins = MARGINS {
                cxLeftWidth: 1,
                cxRightWidth: 1,
                cyTopHeight: 1,
                cyBottomHeight: 1,
            };
            DwmExtendFrameIntoClientArea(hwnd, std::ptr::from_ref(&margins));
        }
    }

    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_NCCALCSIZE if wparam != 0 => {
                // 客户区 = 窗口矩形。最大化时窗口会被撑出屏幕一圈，需要按边框厚度缩回。
                let params = lparam as *mut NCCALCSIZE_PARAMS;
                let mut rect = unsafe { (*params).rgrc[0] };
                if unsafe { IsZoomed(hwnd) } != 0 {
                    let (frame_x, frame_y) = unsafe { frame_thickness(hwnd) };
                    rect.left += frame_x;
                    rect.top += frame_y;
                    rect.right -= frame_x;
                    rect.bottom -= frame_y;
                }
                unsafe { (*params).rgrc[0] = rect };
                0
            }
            WM_NCHITTEST if unsafe { IsZoomed(hwnd) } == 0 => {
                match unsafe { edge_hit(hwnd, lparam) } {
                    Some(hit) => hit,
                    None => unsafe { forward(hwnd, msg, wparam, lparam) },
                }
            }
            WM_REFRESH_FRAME => {
                // 在消息循环里重算外框，此时 GPUI 不持有 App 借用。
                unsafe {
                    SetWindowPos(
                        hwnd,
                        std::ptr::null_mut(),
                        0,
                        0,
                        0,
                        0,
                        SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                0
            }
            _ => unsafe { forward(hwnd, msg, wparam, lparam) },
        }
    }

    unsafe fn forward(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        let original = ORIGINAL_PROC.load(Ordering::Acquire);
        if original == 0 {
            return 0;
        }
        let proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT =
            unsafe { std::mem::transmute(original) };
        unsafe { CallWindowProcW(Some(proc), hwnd, msg, wparam, lparam) }
    }

    /// 鼠标是否落在窗口四边/四角的缩放带上。
    unsafe fn edge_hit(hwnd: HWND, lparam: LPARAM) -> Option<LRESULT> {
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        if dpi == 0 {
            return None;
        }
        let band = (RESIZE_BAND_DIP * dpi as i32 / 96).max(3);

        let mut point = POINT {
            x: (lparam & 0xFFFF) as u16 as i16 as i32,
            y: ((lparam >> 16) & 0xFFFF) as u16 as i16 as i32,
        };
        if unsafe { ScreenToClient(hwnd, &mut point) } == 0 {
            return None;
        }

        let mut client = RECT::default();
        if unsafe { GetClientRect(hwnd, &mut client) } == 0 {
            return None;
        }

        let on_left = point.x < band;
        let on_right = point.x >= client.right - band;
        let on_top = point.y < band;
        let on_bottom = point.y >= client.bottom - band;

        Some(match (on_left, on_right, on_top, on_bottom) {
            (true, _, true, _) => HTTOPLEFT,
            (_, true, true, _) => HTTOPRIGHT,
            (true, _, _, true) => HTBOTTOMLEFT,
            (_, true, _, true) => HTBOTTOMRIGHT,
            (true, ..) => HTLEFT,
            (_, true, ..) => HTRIGHT,
            (_, _, true, _) => HTTOP,
            (_, _, _, true) => HTBOTTOM,
            _ => return None,
        })
    }

    unsafe fn frame_thickness(hwnd: HWND) -> (i32, i32) {
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        if dpi == 0 {
            return (0, 0);
        }
        let padded = unsafe { GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) };
        let frame_x = unsafe { GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) } + padded;
        let frame_y = unsafe { GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) } + padded;
        (frame_x, frame_y)
    }
}
