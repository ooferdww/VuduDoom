//! Native Windows Win32 backend (`CreateWindowExW` + `StretchDIBits` + Raw Input `WM_INPUT`).
//!
//! Zero external crates; all Win32 FFI is isolated here.

#[cfg(not(target_os = "windows"))]
use crate::{
    Key, KeyState, MonitorBounds, MouseButton, PlatformError, PresentFit, PresentProfile,
    ScalingFilter, WindowConfig, WindowMode,
};

#[cfg(not(target_os = "windows"))]
pub struct Win32Window;

#[cfg(not(target_os = "windows"))]
pub fn primary_window_client_area() -> Option<(usize, usize)> {
    None
}

#[cfg(not(target_os = "windows"))]
pub fn primary_monitor_bounds() -> Option<MonitorBounds> {
    None
}

#[cfg(not(target_os = "windows"))]
impl Win32Window {
    pub fn open(_config: WindowConfig) -> Result<Self, PlatformError> {
        Err(PlatformError::UnsupportedBackend("win32"))
    }
    pub fn poll_events(&mut self) {}
    pub fn is_open(&self) -> bool {
        false
    }
    pub fn escape_pressed(&self) -> bool {
        false
    }
    pub fn keys(&self) -> KeyState {
        KeyState::default()
    }
    pub fn is_key_down(&self, _key: Key) -> bool {
        false
    }
    pub fn take_key_events(&mut self) -> Vec<Key> {
        Vec::new()
    }
    pub fn set_mouse_capture(&mut self, _captured: bool) {}
    pub fn is_mouse_captured(&self) -> bool {
        false
    }
    pub fn take_mouse_delta(&mut self) -> (f64, f64) {
        (0.0, 0.0)
    }
    pub fn is_mouse_button_down(&self, _button: MouseButton) -> bool {
        false
    }
    pub fn take_mouse_wheel(&mut self) -> i32 {
        0
    }
    pub fn has_focus(&self) -> bool {
        false
    }
    pub fn window_mode(&self) -> WindowMode {
        WindowMode::Windowed
    }
    pub fn present_fit(&self) -> PresentFit {
        PresentFit::Fill
    }
    pub fn client_size(&self) -> (usize, usize) {
        (0, 0)
    }
    pub fn current_monitor_bounds(&self) -> Option<MonitorBounds> {
        None
    }
    pub fn windowed_client_area(&self) -> Option<(usize, usize)> {
        None
    }
    pub fn resize_windowed_client(
        &mut self,
        _width: usize,
        _height: usize,
    ) -> Result<(), PlatformError> {
        Ok(())
    }
    pub fn set_window_mode(&mut self, _mode: WindowMode) -> Result<(), PlatformError> {
        Ok(())
    }
    pub fn set_vsync(&mut self, _enabled: bool) {}
    pub fn set_pixel_scaling(&mut self, _filter: ScalingFilter) {}
    pub fn current_display_refresh_hz(&self) -> Option<u32> {
        None
    }
    pub fn present_argb(&mut self, _pixels: &[u32], _width: usize, _height: usize) {}
    pub fn set_present_profiling(&mut self, _enabled: bool) {}
    pub fn take_present_profile(&mut self) -> PresentProfile {
        PresentProfile::default()
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use std::collections::HashSet;
    use std::ffi::{c_char, c_void};
    use std::mem::{size_of, zeroed};
    use std::ptr;
    use std::sync::Once;
    use std::time::Instant;

    use crate::backend::d3d11::D3d11Presenter;
    use crate::backend::vulkan::VulkanPresenter;
    use crate::backend::{
        gpu_present_preference, GpuPresentPreference, GpuPresentResult,
    };
    use crate::present::{compose_present_argb_filtered, BLACK_PIXEL, ScalingFilter};
    use crate::scaler::Scaler;
    use crate::{
        DisplayRect, Key, KeyState, MonitorBounds, MouseButton, PlatformError, PresentFit,
        PresentPath, PresentProfile, WindowConfig, WindowMode,
    };

    #[inline]
    fn profile_elapsed_ns(start: Instant) -> u64 {
        start.elapsed().as_nanos().min(u64::MAX as u128) as u64
    }

    type Hwnd = *mut c_void;
    type Hdc = *mut c_void;
    type Hinstance = *mut c_void;
    type Hcursor = *mut c_void;
    type Hbrush = *mut c_void;
    type Hicon = *mut c_void;
    type Hmenu = *mut c_void;
    type Hrawinput = *mut c_void;
    type Hmonitor = *mut c_void;
    type Wparam = usize;
    type Lparam = isize;
    type Lresult = isize;

    const CS_OWNDC: u32 = 0x0020;
    const WS_OVERLAPPED: u32 = 0x0000_0000;
    const WS_POPUP: u32 = 0x8000_0000;
    const WS_CAPTION: u32 = 0x00C0_0000;
    const WS_SYSMENU: u32 = 0x0008_0000;
    const WS_MINIMIZEBOX: u32 = 0x0002_0000;
    const WS_CLIPSIBLINGS: u32 = 0x0400_0000;
    const WS_CLIPCHILDREN: u32 = 0x0200_0000;
    const WINDOW_STYLE: u32 = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    const SW_SHOWNORMAL: i32 = 1;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_FRAMECHANGED: u32 = 0x0020;
    const SWP_SHOWWINDOW: u32 = 0x0040;
    const SPI_GETWORKAREA: u32 = 0x0030;
    const SM_CXSCREEN: i32 = 0;
    const SM_CYSCREEN: i32 = 1;
    const MONITOR_DEFAULTTOPRIMARY: u32 = 1;
    const MONITOR_DEFAULTTONEAREST: u32 = 2;
    const MONITORINFOF_PRIMARY: u32 = 1;
    const IDC_ARROW: *const u16 = 32512 as *const u16;
    const GWL_STYLE: i32 = -16;
    const GWL_EXSTYLE: i32 = -20;
    const GWLP_USERDATA: i32 = -21;
    const PM_REMOVE: u32 = 0x0001;
    const WM_DISPLAYCHANGE: u32 = 0x007E;

    const WM_DESTROY: u32 = 0x0002;
    const WM_SETFOCUS: u32 = 0x0007;
    const WM_KILLFOCUS: u32 = 0x0008;
    const WM_CLOSE: u32 = 0x0010;
    const WM_INPUT: u32 = 0x00FF;
    const WM_KEYDOWN: u32 = 0x0100;
    const WM_KEYUP: u32 = 0x0101;
    const WM_SYSKEYDOWN: u32 = 0x0104;
    const WM_SYSKEYUP: u32 = 0x0105;
    const WM_LBUTTONDOWN: u32 = 0x0201;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_RBUTTONDOWN: u32 = 0x0204;
    const WM_RBUTTONUP: u32 = 0x0205;
    const WM_MBUTTONDOWN: u32 = 0x0207;
    const WM_MBUTTONUP: u32 = 0x0208;
    const WM_MOUSEWHEEL: u32 = 0x020A;
    const WM_XBUTTONDOWN: u32 = 0x020B;
    const WM_XBUTTONUP: u32 = 0x020C;

    const XBUTTON1: u16 = 0x0001;
    const XBUTTON2: u16 = 0x0002;

    const VK_LBUTTON: i32 = 0x01;
    const VK_RBUTTON: i32 = 0x02;
    const VK_MBUTTON: i32 = 0x04;
    const VK_XBUTTON1: i32 = 0x05;
    const VK_XBUTTON2: i32 = 0x06;
    const MOUSE_BUTTON_VKS: [(i32, MouseButton); 5] = [
        (VK_LBUTTON, MouseButton::Left),
        (VK_RBUTTON, MouseButton::Right),
        (VK_MBUTTON, MouseButton::Middle),
        (VK_XBUTTON1, MouseButton::X1),
        (VK_XBUTTON2, MouseButton::X2),
    ];

    const RID_INPUT: u32 = 0x1000_0003;
    const RIM_TYPEMOUSE: u32 = 0;
    const MOUSE_MOVE_ABSOLUTE: u16 = 0x01;
    const HID_USAGE_PAGE_GENERIC: u16 = 0x01;
    const HID_USAGE_GENERIC_MOUSE: u16 = 0x02;

    const BI_RGB: u32 = 0;
    const DIB_RGB_COLORS: u32 = 0;
    const SRCCOPY: u32 = 0x00CC_0020;

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct MonitorInfo {
        cb_size: u32,
        rc_monitor: Rect,
        rc_work: Rect,
        dw_flags: u32,
    }

    #[repr(C)]
    struct Msg {
        hwnd: Hwnd,
        message: u32,
        w_param: Wparam,
        l_param: Lparam,
        time: u32,
        pt: Point,
    }

    #[repr(C)]
    struct WndClassExW {
        cb_size: u32,
        style: u32,
        lpfn_wnd_proc: unsafe extern "system" fn(Hwnd, u32, Wparam, Lparam) -> Lresult,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: Hinstance,
        h_icon: Hicon,
        h_cursor: Hcursor,
        hbr_background: Hbrush,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
        h_icon_sm: Hicon,
    }

    #[repr(C)]
    struct RawInputDevice {
        us_usage_page: u16,
        us_usage: u16,
        dw_flags: u32,
        hwnd_target: Hwnd,
    }

    #[repr(C)]
    struct RawInputHeader {
        dw_type: u32,
        dw_size: u32,
        h_device: *mut c_void,
        w_param: Wparam,
    }

    #[repr(C)]
    struct RawMouse {
        us_flags: u16,
        us_button_flags: u16,
        us_button_data: u16,
        ul_raw_buttons: u32,
        l_last_x: i32,
        l_last_y: i32,
        ul_extra_information: u32,
    }

    #[repr(C)]
    struct RawInput {
        header: RawInputHeader,
        mouse: RawMouse,
    }

    #[repr(C)]
    struct BitmapInfoHeader {
        bi_size: u32,
        bi_width: i32,
        bi_height: i32,
        bi_planes: u16,
        bi_bit_count: u16,
        bi_compression: u32,
        bi_size_image: u32,
        bi_x_pels_per_meter: i32,
        bi_y_pels_per_meter: i32,
        bi_clr_used: u32,
        bi_clr_important: u32,
    }

    #[repr(C)]
    struct BitmapInfo {
        bmi_header: BitmapInfoHeader,
        bmi_colors: [u32; 1],
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> Hinstance;
        fn GetProcAddress(module: Hinstance, name: *const c_char) -> *mut c_void;
        fn GetCurrentThreadId() -> u32;
    }

    #[link(name = "winmm")]
    extern "system" {
        fn timeBeginPeriod(u_period: u32) -> u32;
        fn timeEndPeriod(u_period: u32) -> u32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassExW(wc: *const WndClassExW) -> u16;
        fn AdjustWindowRectEx(rect: *mut Rect, style: u32, menu: i32, ex_style: u32) -> i32;
        fn CreateWindowExW(
            ex_style: u32,
            class_name: *const u16,
            window_name: *const u16,
            style: u32,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            parent: Hwnd,
            menu: Hmenu,
            instance: Hinstance,
            param: *mut c_void,
        ) -> Hwnd;
        fn DestroyWindow(hwnd: Hwnd) -> i32;
        fn DefWindowProcW(hwnd: Hwnd, msg: u32, wp: Wparam, lp: Lparam) -> Lresult;
        fn PeekMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32, remove: u32) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> Lresult;
        fn GetDC(hwnd: Hwnd) -> Hdc;
        fn ReleaseDC(hwnd: Hwnd, hdc: Hdc) -> i32;
        fn LoadCursorW(instance: Hinstance, name: *const u16) -> Hcursor;
        fn SetWindowLongPtrW(hwnd: Hwnd, index: i32, new_long: isize) -> isize;
        fn GetWindowLongPtrW(hwnd: Hwnd, index: i32) -> isize;
        fn RegisterRawInputDevices(devices: *const RawInputDevice, num: u32, size: u32) -> i32;
        fn GetRawInputData(
            hraw: Hrawinput,
            cmd: u32,
            data: *mut c_void,
            size: *mut u32,
            header_size: u32,
        ) -> u32;
        fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
        fn GetWindowRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
        fn ClientToScreen(hwnd: Hwnd, pt: *mut Point) -> i32;
        fn SetCapture(hwnd: Hwnd) -> Hwnd;
        fn ReleaseCapture() -> i32;
        fn GetCapture() -> Hwnd;
        fn ClipCursor(rect: *const Rect) -> i32;
        fn ShowCursor(show: i32) -> i32;
        fn GetAsyncKeyState(vk: i32) -> i16;
        fn GetForegroundWindow() -> Hwnd;
        fn SetForegroundWindow(hwnd: Hwnd) -> i32;
        fn GetFocus() -> Hwnd;
        fn SetFocus(hwnd: Hwnd) -> Hwnd;
        fn ShowWindow(hwnd: Hwnd, cmd_show: i32) -> i32;
        fn BringWindowToTop(hwnd: Hwnd) -> i32;
        fn SetActiveWindow(hwnd: Hwnd) -> Hwnd;
        fn SetWindowPos(
            hwnd: Hwnd,
            insert_after: Hwnd,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
        fn AttachThreadInput(id_attach: u32, id_attach_to: u32, attach: i32) -> i32;
        fn GetWindowThreadProcessId(hwnd: Hwnd, process_id: *mut u32) -> u32;
        fn SwitchToThisWindow(hwnd: Hwnd, alt_tab: i32);
        fn GetSystemMetrics(index: i32) -> i32;
        fn SystemParametersInfoW(
            action: u32,
            param: u32,
            vparam: *mut c_void,
            win_ini: u32,
        ) -> i32;
        fn MonitorFromWindow(hwnd: Hwnd, flags: u32) -> Hmonitor;
        fn MonitorFromPoint(pt: Point, flags: u32) -> Hmonitor;
        fn MonitorFromRect(rect: *const Rect, flags: u32) -> Hmonitor;
        fn GetMonitorInfoW(monitor: Hmonitor, info: *mut MonitorInfo) -> i32;
        fn SetProcessDPIAware() -> i32;
    }

    const VREFRESH: i32 = 116;

    #[link(name = "gdi32")]
    extern "system" {
        fn GetDeviceCaps(hdc: Hdc, index: i32) -> i32;
        fn StretchDIBits(
            hdc: Hdc,
            x_dest: i32,
            y_dest: i32,
            dest_w: i32,
            dest_h: i32,
            x_src: i32,
            y_src: i32,
            src_w: i32,
            src_h: i32,
            bits: *const c_void,
            bmi: *const BitmapInfo,
            usage: u32,
            rop: u32,
        ) -> i32;
    }

    /// Heap-allocated state pointed to by `GWLP_USERDATA` so `Win32Window` can move safely.
    struct Win32State {
        hwnd: Hwnd,
        open: bool,
        focused: bool,
        escape: bool,
        keys: KeyState,
        pressed_keys: HashSet<Key>,
        key_events: Vec<Key>,
        capture_requested: bool,
        reacquire_after_release: bool,
        mouse_captured: bool,
        cursor_hidden: bool,
        raw_dx: f64,
        raw_dy: f64,
        pressed_buttons: HashSet<MouseButton>,
        // Buttons physically down during a focus-gain activation click
        // (taskbar / Start menu / another window). Ignored until released so
        // the activation click cannot start or stick in-game firing.
        suppressed_buttons: HashSet<MouseButton>,
        wheel_delta: i32,
        window_mode: WindowMode,
        windowed_rect: Option<Rect>,
        windowed_client_size: Option<(i32, i32)>,
        windowed_style: Option<isize>,
        pinned_monitor: Option<MonitorBounds>,
    }

    impl Win32State {
        fn has_os_focus(&self) -> bool {
            unsafe { GetForegroundWindow() == self.hwnd && GetFocus() == self.hwnd }
        }

        fn screen_client_rect(&self) -> Option<Rect> {
            unsafe {
                let mut rc: Rect = zeroed();
                if GetClientRect(self.hwnd, &mut rc) == 0 {
                    return None;
                }
                let mut tl = Point { x: rc.left, y: rc.top };
                let mut br = Point { x: rc.right, y: rc.bottom };
                if ClientToScreen(self.hwnd, &mut tl) == 0
                    || ClientToScreen(self.hwnd, &mut br) == 0
                {
                    return None;
                }
                Some(Rect {
                    left: tl.x,
                    top: tl.y,
                    right: br.x,
                    bottom: br.y,
                })
            }
        }

        fn restore_focus_for_capture(&mut self) {
            unsafe {
                if GetForegroundWindow() != self.hwnd {
                    SetForegroundWindow(self.hwnd);
                }
                if GetFocus() != self.hwnd {
                    SetFocus(self.hwnd);
                }
            }
            if self.has_os_focus() {
                self.focused = true;
            }
        }

        fn apply_capture(&mut self, capture: bool) -> bool {
            unsafe {
                if capture {
                    // Returning from the pause/menu releases the clip, and Windows
                    // automatically drops a clip on focus changes. Re-establish focus
                    // only on this post-release capture cycle (not initial launch).
                    if self.reacquire_after_release {
                        self.restore_focus_for_capture();
                    }
                    if !self.has_os_focus() {
                        self.focused = false;
                        return false;
                    }
                    self.focused = true;
                    let Some(screen_rc) = self.screen_client_rect() else {
                        return false;
                    };
                    // Capture and confine; check ClipCursor so a failed re-clip never
                    // leaves the backend marked captured while the pointer is free.
                    SetCapture(self.hwnd);
                    if ClipCursor(&screen_rc) == 0 {
                        if GetCapture() == self.hwnd {
                            ReleaseCapture();
                        }
                        return false;
                    }
                    if !self.cursor_hidden {
                        ShowCursor(0);
                        self.cursor_hidden = true;
                    }
                    let allow_held_as_pressed = self.reacquire_after_release;
                    self.mouse_captured = true;
                    self.reacquire_after_release = false;
                    self.raw_dx = 0.0;
                    self.raw_dy = 0.0;
                    // On a UI-return capture (pause/menu/intermission while still
                    // focused), pick up genuinely held buttons so releases while
                    // uncaptured never stick. On focus-gain capture (taskbar/Start
                    // menu/other window), any button already down is the activation
                    // click, not gameplay input: suppress it until released.
                    self.sync_buttons_after_capture(allow_held_as_pressed);
                    true
                } else {
                    if GetCapture() == self.hwnd {
                        ReleaseCapture();
                    }
                    ClipCursor(ptr::null());
                    if self.cursor_hidden {
                        ShowCursor(1);
                        self.cursor_hidden = false;
                    }
                    self.mouse_captured = false;
                    self.pressed_buttons.clear();
                    self.suppressed_buttons.clear();
                    self.raw_dx = 0.0;
                    self.raw_dy = 0.0;
                    false
                }
            }
        }

        fn refresh_capture(&mut self) {
            if !self.mouse_captured {
                return;
            }
            if !self.has_os_focus() {
                self.focused = false;
                self.pressed_buttons.clear();
                self.raw_dx = 0.0;
                self.raw_dy = 0.0;
                self.apply_capture(false);
                return;
            }
            self.focused = true;
            self.clear_released_buttons();
            let Some(screen_rc) = self.screen_client_rect() else {
                self.apply_capture(false);
                return;
            };
            unsafe {
                if GetCapture() != self.hwnd {
                    SetCapture(self.hwnd);
                }
                // Focus changes and other applications can clear the shared clip;
                // keep it reapplied while gameplay wants capture.
                if ClipCursor(&screen_rc) == 0 {
                    self.apply_capture(false);
                }
            }
        }

        fn sync_buttons_after_capture(&mut self, allow_held_as_pressed: bool) {
            self.pressed_buttons.clear();
            self.suppressed_buttons.clear();
            for (vk, btn) in MOUSE_BUTTON_VKS {
                if mouse_vk_down(vk) {
                    if allow_held_as_pressed {
                        self.pressed_buttons.insert(btn);
                    } else {
                        self.suppressed_buttons.insert(btn);
                    }
                }
            }
        }

        fn clear_released_buttons(&mut self) {
            for (vk, btn) in MOUSE_BUTTON_VKS {
                if !mouse_vk_down(vk) {
                    self.pressed_buttons.remove(&btn);
                    self.suppressed_buttons.remove(&btn);
                }
            }
        }
    }

    fn mouse_vk_down(vk: i32) -> bool {
        unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 }
    }

    static DPI_AWARENESS: Once = Once::new();

    /// Enable per-monitor DPI awareness (V2) before creating/measuring windows.
    /// `SetProcessDpiAwarenessContext` is resolved dynamically from user32 so
    /// older Windows versions fall back to `SetProcessDPIAware`.
    fn ensure_dpi_awareness() {
        DPI_AWARENESS.call_once(|| unsafe {
            let user32_name: Vec<u16> = "user32.dll\0".encode_utf16().collect();
            let user32 = GetModuleHandleW(user32_name.as_ptr());
            if !user32.is_null() {
                let proc_name = b"SetProcessDpiAwarenessContext\0";
                let proc = GetProcAddress(user32, proc_name.as_ptr() as *const c_char);
                if !proc.is_null() {
                    let set_context: unsafe extern "system" fn(*mut c_void) -> i32 =
                        std::mem::transmute(proc);
                    // DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 == (HANDLE)-4.
                    if set_context((-4isize) as *mut c_void) != 0 {
                        return;
                    }
                }
            }
            SetProcessDPIAware();
        });
    }

    fn display_rect(rc: Rect) -> Option<DisplayRect> {
        let width = rc.right.checked_sub(rc.left)?;
        let height = rc.bottom.checked_sub(rc.top)?;
        if width <= 0 || height <= 0 {
            return None;
        }
        Some(DisplayRect {
            x: rc.left,
            y: rc.top,
            width: width as usize,
            height: height as usize,
        })
    }

    fn monitor_bounds_from_handle(monitor: Hmonitor) -> Option<MonitorBounds> {
        if monitor.is_null() {
            return None;
        }
        let mut info = MonitorInfo {
            cb_size: size_of::<MonitorInfo>() as u32,
            rc_monitor: Rect {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            rc_work: Rect {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            dw_flags: 0,
        };
        // SAFETY: `monitor` came from a Win32 monitor query and `info` is a
        // properly sized stack-owned MONITORINFO.
        if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
            return None;
        }
        let full = display_rect(info.rc_monitor)?;
        Some(MonitorBounds {
            full,
            work: display_rect(info.rc_work).unwrap_or(full),
            primary: (info.dw_flags & MONITORINFOF_PRIMARY) != 0,
        })
    }

    fn display_rect_to_rect(rect: DisplayRect) -> Rect {
        Rect {
            left: rect.x,
            top: rect.y,
            right: rect.x.saturating_add(rect.width as i32),
            bottom: rect.y.saturating_add(rect.height as i32),
        }
    }

    fn rect_intersects(a: Rect, b: Rect) -> bool {
        a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top
    }

    fn center_outer_rect_in_work(
        work: DisplayRect,
        client_width: i32,
        client_height: i32,
        style: u32,
        ex_style: u32,
    ) -> Rect {
        let mut rc = Rect {
            left: 0,
            top: 0,
            right: client_width.max(1),
            bottom: client_height.max(1),
        };
        // SAFETY: `rc` is a valid stack-owned RECT; metrics are read-only.
        unsafe {
            AdjustWindowRectEx(&mut rc, style, 0, ex_style);
        }
        let outer_w = (rc.right - rc.left).max(1);
        let outer_h = (rc.bottom - rc.top).max(1);
        let left = work.x + ((work.width as i32 - outer_w).max(0) / 2);
        let top = work.y + ((work.height as i32 - outer_h).max(0) / 2);
        Rect {
            left,
            top,
            right: left.saturating_add(outer_w),
            bottom: top.saturating_add(outer_h),
        }
    }

    /// Bounds of the primary display monitor.
    pub fn primary_monitor_bounds() -> Option<MonitorBounds> {
        ensure_dpi_awareness();
        // SAFETY: Standard monitor query with stack-owned POINT/MONITORINFO.
        unsafe {
            let monitor = MonitorFromPoint(Point { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
            monitor_bounds_from_handle(monitor)
        }
    }

    enum Win32GpuPresenter {
        D3d11(D3d11Presenter),
        Vulkan(VulkanPresenter),
    }

    impl Win32GpuPresenter {
        #[allow(clippy::too_many_arguments)]
        fn present(
            &mut self,
            pixels: &[u32],
            src_width: usize,
            src_height: usize,
            target_width: usize,
            target_height: usize,
            fit: PresentFit,
            filter: ScalingFilter,
        ) -> GpuPresentResult {
            match self {
                Self::D3d11(presenter) => presenter.present(
                    pixels,
                    src_width,
                    src_height,
                    target_width,
                    target_height,
                    fit,
                    filter,
                ),
                Self::Vulkan(presenter) => presenter.present(
                    pixels,
                    src_width,
                    src_height,
                    target_width,
                    target_height,
                    fit,
                    filter,
                ),
            }
        }

        fn set_vsync(&mut self, enabled: bool) {
            match self {
                Self::D3d11(presenter) => presenter.set_vsync(enabled),
                Self::Vulkan(presenter) => presenter.set_vsync(enabled),
            }
        }
    }

    pub struct Win32Window {
        hwnd: Hwnd,
        hdc: Hdc,
        state: Box<Win32State>,
        scaler: Scaler,
        scaled_buf: Vec<u32>,
        out_width: usize,
        out_height: usize,
        bmi: BitmapInfo,
        last_present_layout: Option<(usize, usize, usize, usize, PresentFit, ScalingFilter)>,
        present_fit: PresentFit,
        scaling_filter: ScalingFilter,
        vsync: bool,
        present_profiling: bool,
        present_profile: PresentProfile,
        gpu: Option<Win32GpuPresenter>,
    }

    /// Largest client area `(width, height)` fitting the primary work area
    /// with the standard decorated window frame removed.
    pub fn primary_window_client_area() -> Option<(usize, usize)> {
        ensure_dpi_awareness();
        // SAFETY: Read-only Win32 metric queries with stack-owned RECT.
        unsafe {
            let mut work: Rect = zeroed();
            let (avail_w, avail_h) = if SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                (&mut work as *mut Rect) as *mut c_void,
                0,
            ) != 0
                && work.right > work.left
                && work.bottom > work.top
            {
                (work.right - work.left, work.bottom - work.top)
            } else {
                let w = GetSystemMetrics(SM_CXSCREEN);
                let h = GetSystemMetrics(SM_CYSCREEN);
                if w <= 0 || h <= 0 {
                    return None;
                }
                (w, h)
            };
            let mut frame = Rect {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            AdjustWindowRectEx(&mut frame, WINDOW_STYLE, 0, 0);
            let frame_w = frame.right - frame.left;
            let frame_h = frame.bottom - frame.top;
            let client_w = avail_w - frame_w;
            let client_h = avail_h - frame_h;
            if client_w > 0 && client_h > 0 {
                Some((client_w as usize, client_h as usize))
            } else {
                None
            }
        }
    }

    impl Win32Window {
        pub fn open(config: WindowConfig) -> Result<Self, PlatformError> {
            ensure_dpi_awareness();
            let requested_mode = config.window_mode;
            let present_fit = config.present_fit;
            let scaler = Scaler::new(config.width, config.height, config.scale, config.aspect_mode)
                .ok_or(PlatformError::InvalidDimensions)?;
            let out_width = scaler.out_width();
            let out_height = scaler.out_height();
            let total_px = out_width
                .checked_mul(out_height)
                .ok_or(PlatformError::InvalidDimensions)?;

            unsafe {
                timeBeginPeriod(1);

                let h_instance = GetModuleHandleW(ptr::null());
                let class_name: Vec<u16> = "VuduWin32Class\0".encode_utf16().collect();
                let title_w: Vec<u16> = config
                    .title
                    .encode_utf16()
                    .chain(std::iter::once(0))
                    .collect();

                let wc = WndClassExW {
                    cb_size: size_of::<WndClassExW>() as u32,
                    style: CS_OWNDC,
                    lpfn_wnd_proc: wnd_proc,
                    cb_cls_extra: 0,
                    cb_wnd_extra: 0,
                    h_instance,
                    h_icon: ptr::null_mut(),
                    h_cursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
                    hbr_background: ptr::null_mut(),
                    lpsz_menu_name: ptr::null(),
                    lpsz_class_name: class_name.as_ptr(),
                    h_icon_sm: ptr::null_mut(),
                };
                // Ignore "already registered" error if opening a second window.
                RegisterClassExW(&wc);

                let style = WINDOW_STYLE;
                let mut rc = Rect {
                    left: 0,
                    top: 0,
                    right: out_width as i32,
                    bottom: out_height as i32,
                };
                AdjustWindowRectEx(&mut rc, style, 0, 0);
                let win_w = rc.right - rc.left;
                let win_h = rc.bottom - rc.top;

                // Center the outer window rect in the primary work area (falls back
                // to full screen metrics if SPI_GETWORKAREA fails).
                let mut work: Rect = zeroed();
                let area = if SystemParametersInfoW(
                    SPI_GETWORKAREA,
                    0,
                    (&mut work as *mut Rect) as *mut c_void,
                    0,
                ) != 0
                    && work.right > work.left
                    && work.bottom > work.top
                {
                    (work.left, work.top, work.right - work.left, work.bottom - work.top)
                } else {
                    (
                        0,
                        0,
                        GetSystemMetrics(SM_CXSCREEN),
                        GetSystemMetrics(SM_CYSCREEN),
                    )
                };
                let x = area.0 + ((area.2 - win_w).max(0) / 2);
                let y = area.1 + ((area.3 - win_h).max(0) / 2);

                let hwnd = CreateWindowExW(
                    0,
                    class_name.as_ptr(),
                    title_w.as_ptr(),
                    style,
                    x,
                    y,
                    win_w,
                    win_h,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    h_instance,
                    ptr::null_mut(),
                );
                if hwnd.is_null() {
                    timeEndPeriod(1);
                    return Err(PlatformError::CreateWindowFailed);
                }

                let hdc = GetDC(hwnd);
                if hdc.is_null() {
                    DestroyWindow(hwnd);
                    timeEndPeriod(1);
                    return Err(PlatformError::CreateWindowFailed);
                }

                // Register Raw Input for unaccelerated mouse deltas.
                let rid = RawInputDevice {
                    us_usage_page: HID_USAGE_PAGE_GENERIC,
                    us_usage: HID_USAGE_GENERIC_MOUSE,
                    dw_flags: 0,
                    hwnd_target: hwnd,
                };
                RegisterRawInputDevices(&rid, 1, size_of::<RawInputDevice>() as u32);

                let mut state = Box::new(Win32State {
                    hwnd,
                    open: true,
                    focused: false,
                    escape: false,
                    keys: KeyState::default(),
                    pressed_keys: HashSet::new(),
                    key_events: Vec::new(),
                    capture_requested: false,
                    reacquire_after_release: false,
                    mouse_captured: false,
                    cursor_hidden: false,
                    raw_dx: 0.0,
                    raw_dy: 0.0,
                    pressed_buttons: HashSet::new(),
                    suppressed_buttons: HashSet::new(),
                    wheel_delta: 0,
                    window_mode: WindowMode::Windowed,
                    windowed_rect: None,
                    windowed_client_size: None,
                    windowed_style: None,
                    pinned_monitor: None,
                });

                SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&mut *state as *mut Win32State) as isize);
                // Show and activate/focus the centered window on launch. State is
                // already attached so WM_SETFOCUS updates the backend focus flag.
                // Launches from a terminal/MSYS2 can hit the Windows foreground lock,
                // so temporarily attach to the current foreground thread's input
                // queue and explicitly activate; first ShowWindow may also be
                // overridden by STARTUPINFO when launched from a terminal.
                let fg = GetForegroundWindow();
                let fg_thread = if fg.is_null() {
                    0
                } else {
                    GetWindowThreadProcessId(fg, ptr::null_mut())
                };
                let cur_thread = GetCurrentThreadId();
                let attached = fg_thread != 0
                    && fg_thread != cur_thread
                    && AttachThreadInput(cur_thread, fg_thread, 1) != 0;
                ShowWindow(hwnd, SW_SHOWNORMAL);
                ShowWindow(hwnd, SW_SHOWNORMAL);
                BringWindowToTop(hwnd);
                SetWindowPos(
                    hwnd,
                    ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                );
                SetForegroundWindow(hwnd);
                SetActiveWindow(hwnd);
                SetFocus(hwnd);
                if GetForegroundWindow() != hwnd {
                    // Foreground lock fallback: briefly toggle topmost and switch.
                    let topmost = (-1isize) as Hwnd;
                    let not_topmost = (-2isize) as Hwnd;
                    SetWindowPos(
                        hwnd,
                        topmost,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                    );
                    SetWindowPos(
                        hwnd,
                        not_topmost,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE,
                    );
                    SwitchToThisWindow(hwnd, 1);
                    SetForegroundWindow(hwnd);
                    SetActiveWindow(hwnd);
                    SetFocus(hwnd);
                }
                if attached {
                    AttachThreadInput(cur_thread, fg_thread, 0);
                }
                state.focused = GetForegroundWindow() == hwnd && GetFocus() == hwnd;

                let bmi = BitmapInfo {
                    bmi_header: BitmapInfoHeader {
                        bi_size: size_of::<BitmapInfoHeader>() as u32,
                        bi_width: out_width as i32,
                        // Negative height = top-down DIB matching Vudu's row order.
                        bi_height: -(out_height as i32),
                        bi_planes: 1,
                        bi_bit_count: 32,
                        bi_compression: BI_RGB,
                        bi_size_image: 0,
                        bi_x_pels_per_meter: 0,
                        bi_y_pels_per_meter: 0,
                        bi_clr_used: 0,
                        bi_clr_important: 0,
                    },
                    bmi_colors: [0],
                };

                let mut win = Self {
                    hwnd,
                    hdc,
                    state,
                    scaler,
                    scaled_buf: vec![0u32; total_px],
                    out_width,
                    out_height,
                    bmi,
                    last_present_layout: None,
                    present_fit,
                    scaling_filter: ScalingFilter::Nearest,
                    vsync: false,
                    present_profiling: false,
                    present_profile: PresentProfile::default(),
                    gpu: None,
                };
                if requested_mode != WindowMode::Windowed {
                    win.set_window_mode(requested_mode)?;
                }
                win.init_gpu_present();
                Ok(win)
            }
        }

        /// Select hardware present once at window creation. A missing/incompatible
        /// device or loader leaves `gpu = None` and the existing GDI path handles
        /// every frame. `VUDU_PRESENT_BACKEND=software` disables GPU present.
        fn init_gpu_present(&mut self) {
            self.gpu = None;
            // Sync to the real client size first: the window manager may have
            // clamped the initial window (for example to the work area).
            self.sync_target_size();
            let width = self.out_width;
            let height = self.out_height;
            match gpu_present_preference() {
                GpuPresentPreference::Software => {}
                GpuPresentPreference::D3d11 => {
                    match D3d11Presenter::new(self.hwnd, width, height) {
                        Some(presenter) => {
                            self.gpu = Some(Win32GpuPresenter::D3d11(presenter))
                        }
                        None => eprintln!(
                            "vudu_platform: D3D11 present unavailable; using software present"
                        ),
                    }
                }
                GpuPresentPreference::Vulkan => {
                    match VulkanPresenter::new_win32(self.hwnd, width, height) {
                        Some(presenter) => {
                            self.gpu = Some(Win32GpuPresenter::Vulkan(presenter))
                        }
                        None => eprintln!(
                            "vudu_platform: Vulkan present unavailable; using software present"
                        ),
                    }
                }
                GpuPresentPreference::Auto => {
                    // Vulkan is the default: its GPU scale/blit path measured
                    // ~16x faster than D3D11's shader pass on Windows (~0.2 ms
                    // vs ~3.3 ms at 1765x993 with a 50% internal buffer), with
                    // comparable 1:1 identity cost. D3D11 remains as fallback.
                    if let Some(presenter) = VulkanPresenter::new_win32(self.hwnd, width, height) {
                        self.gpu = Some(Win32GpuPresenter::Vulkan(presenter));
                        return;
                    }
                    if let Some(presenter) = D3d11Presenter::new(self.hwnd, width, height) {
                        self.gpu = Some(Win32GpuPresenter::D3d11(presenter));
                        return;
                    }
                    eprintln!(
                        "vudu_platform: hardware present unavailable (Vulkan/D3D11); using software present"
                    );
                }
            }
            if let Some(gpu) = self.gpu.as_mut() {
                gpu.set_vsync(self.vsync);
            }
        }

        pub fn poll_events(&mut self) {
            if !self.state.open {
                return;
            }
            unsafe {
                let mut msg: Msg = zeroed();
                while PeekMessageW(&mut msg, self.hwnd, 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }

        pub fn is_open(&self) -> bool {
            self.state.open
        }

        pub fn escape_pressed(&self) -> bool {
            self.state.escape
        }

        pub fn keys(&self) -> KeyState {
            self.state.keys
        }

        pub fn is_key_down(&self, key: Key) -> bool {
            self.state.pressed_keys.contains(&key)
        }

        pub fn take_key_events(&mut self) -> Vec<Key> {
            std::mem::take(&mut self.state.key_events)
        }

        pub fn set_mouse_capture(&mut self, captured: bool) {
            let was_requested = self.state.capture_requested;
            if was_requested && !captured {
                // An explicit UI release (pause/menu/intermission) means the next
                // gameplay capture is a return from UI and should re-assert focus.
                self.state.reacquire_after_release = true;
            }
            self.state.capture_requested = captured;
            if !self.state.open {
                return;
            }
            // Keep focus state in sync with the OS instead of trusting stale
            // message state across menu/focus transitions.
            let os_focus = self.state.has_os_focus();
            if os_focus != self.state.focused {
                self.state.focused = os_focus;
                if !os_focus {
                    self.state.keys = KeyState::default();
                    self.state.pressed_keys.clear();
                    self.state.pressed_buttons.clear();
                    self.state.suppressed_buttons.clear();
                    self.state.raw_dx = 0.0;
                    self.state.raw_dy = 0.0;
                    if self.state.mouse_captured {
                        self.state.apply_capture(false);
                    }
                }
            }
            if captured && self.state.reacquire_after_release {
                self.state.restore_focus_for_capture();
            }
            let want = captured && self.state.focused;
            if want {
                if !self.state.mouse_captured {
                    self.state.apply_capture(true);
                } else {
                    self.state.refresh_capture();
                }
            } else if self.state.mouse_captured {
                self.state.apply_capture(false);
            }
        }

        pub fn is_mouse_captured(&self) -> bool {
            self.state.mouse_captured
        }

        pub fn take_mouse_delta(&mut self) -> (f64, f64) {
            let dx = self.state.raw_dx;
            let dy = self.state.raw_dy;
            self.state.raw_dx = 0.0;
            self.state.raw_dy = 0.0;
            (dx, dy)
        }

        pub fn is_mouse_button_down(&self, button: MouseButton) -> bool {
            self.state.pressed_buttons.contains(&button)
        }

        pub fn take_mouse_wheel(&mut self) -> i32 {
            std::mem::take(&mut self.state.wheel_delta)
        }

        pub fn has_focus(&self) -> bool {
            self.state.focused
        }

        pub fn window_mode(&self) -> WindowMode {
            self.state.window_mode
        }

        pub fn present_fit(&self) -> PresentFit {
            self.present_fit
        }

        pub fn client_size(&self) -> (usize, usize) {
            // SAFETY: `self.hwnd` is valid while the window is open.
            unsafe {
                let mut rc: Rect = zeroed();
                if GetClientRect(self.hwnd, &mut rc) != 0 {
                    let w = (rc.right - rc.left).max(1) as usize;
                    let h = (rc.bottom - rc.top).max(1) as usize;
                    return (w, h);
                }
            }
            (self.out_width, self.out_height)
        }

        pub fn current_monitor_bounds(&self) -> Option<MonitorBounds> {
            if self.state.window_mode == WindowMode::BorderlessFullscreen {
                if let Some(monitor) = self.state.pinned_monitor {
                    return Some(monitor);
                }
            }
            // SAFETY: `self.hwnd` is valid while the window is open.
            unsafe {
                let monitor = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
                monitor_bounds_from_handle(monitor)
            }
        }

        pub fn windowed_client_area(&self) -> Option<(usize, usize)> {
            if !self.state.open {
                return None;
            }
            let bounds = self
                .current_monitor_bounds()
                .or_else(primary_monitor_bounds)?;
            // While fullscreen, use the saved windowed style so the caller can
            // size the restored window on the pinned monitor.
            let style = self
                .state
                .windowed_style
                .map(|s| s as u32)
                .unwrap_or(WINDOW_STYLE);
            // SAFETY: `self.hwnd` is valid while the window is open.
            let ex_style = unsafe { GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) as u32 };
            let mut frame = Rect {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            // SAFETY: `frame` is a valid stack-owned RECT; metrics are read-only.
            unsafe {
                AdjustWindowRectEx(&mut frame, style, 0, ex_style);
            }
            let frame_w = frame.right - frame.left;
            let frame_h = frame.bottom - frame.top;
            let work_w = i32::try_from(bounds.work.width).ok()?;
            let work_h = i32::try_from(bounds.work.height).ok()?;
            let client_w = work_w.checked_sub(frame_w)?;
            let client_h = work_h.checked_sub(frame_h)?;
            if client_w > 0 && client_h > 0 {
                Some((client_w as usize, client_h as usize))
            } else {
                None
            }
        }

        pub fn resize_windowed_client(
            &mut self,
            width: usize,
            height: usize,
        ) -> Result<(), PlatformError> {
            if width == 0 || height == 0 || width > 16384 || height > 16384 {
                return Err(PlatformError::InvalidDimensions);
            }
            if !self.state.open || self.state.window_mode != WindowMode::Windowed {
                return Ok(());
            }
            let w = i32::try_from(width).map_err(|_| PlatformError::InvalidDimensions)?;
            let h = i32::try_from(height).map_err(|_| PlatformError::InvalidDimensions)?;
            let Some(bounds) = self
                .current_monitor_bounds()
                .or_else(primary_monitor_bounds)
            else {
                return Ok(());
            };
            // SAFETY: `self.hwnd` is valid while the window is open.
            let (style, ex_style) = unsafe {
                (
                    GetWindowLongPtrW(self.hwnd, GWL_STYLE) as u32,
                    GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) as u32,
                )
            };
            let outer = center_outer_rect_in_work(bounds.work, w, h, style, ex_style);
            let outer_w = (outer.right - outer.left).max(1);
            let outer_h = (outer.bottom - outer.top).max(1);
            let had_focus = self.state.has_os_focus() || self.state.focused;
            let had_capture = self.state.mouse_captured;
            // SAFETY: resizing the live window in place on its current monitor.
            unsafe {
                SetWindowPos(
                    self.hwnd,
                    ptr::null_mut(),
                    outer.left,
                    outer.top,
                    outer_w,
                    outer_h,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
            self.sync_target_size();
            if had_focus && !self.state.has_os_focus() {
                self.state.restore_focus_for_capture();
                self.state.focused = self.state.has_os_focus();
            }
            if had_capture && self.state.mouse_captured {
                self.state.refresh_capture();
            }
            Ok(())
        }

        pub fn set_window_mode(&mut self, mode: WindowMode) -> Result<(), PlatformError> {
            if !self.state.open {
                return Ok(());
            }
            match mode {
                WindowMode::Windowed => {
                    if self.state.window_mode != WindowMode::Windowed {
                        self.exit_fullscreen();
                    }
                }
                WindowMode::BorderlessFullscreen => {
                    if self.state.window_mode != WindowMode::BorderlessFullscreen {
                        self.enter_fullscreen();
                    }
                }
            }
            Ok(())
        }

        fn enter_fullscreen(&mut self) {
            // SAFETY: All handles/ranges are queried from the live window/OS.
            unsafe {
                let monitor = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
                let Some(monitor_bounds) = monitor_bounds_from_handle(monitor) else {
                    return;
                };
                let Some(width) = i32::try_from(monitor_bounds.full.width).ok() else {
                    return;
                };
                let Some(height) = i32::try_from(monitor_bounds.full.height).ok() else {
                    return;
                };

                let mut window_rect: Rect = zeroed();
                if GetWindowRect(self.hwnd, &mut window_rect) == 0 {
                    return;
                }
                let mut client_rect: Rect = zeroed();
                let client_size = if GetClientRect(self.hwnd, &mut client_rect) != 0 {
                    (
                        (client_rect.right - client_rect.left).max(1),
                        (client_rect.bottom - client_rect.top).max(1),
                    )
                } else {
                    (self.out_width as i32, self.out_height as i32)
                };
                let old_style = GetWindowLongPtrW(self.hwnd, GWL_STYLE);

                self.state.windowed_rect = Some(window_rect);
                self.state.windowed_client_size = Some(client_size);
                self.state.windowed_style = Some(old_style);

                let had_focus = self.state.has_os_focus() || self.state.focused;
                let had_capture = self.state.mouse_captured;

                let popup_style = (WS_POPUP | WS_CLIPSIBLINGS | WS_CLIPCHILDREN) as isize;
                SetWindowLongPtrW(self.hwnd, GWL_STYLE, popup_style);
                SetWindowPos(
                    self.hwnd,
                    ptr::null_mut(), // HWND_TOP
                    monitor_bounds.full.x,
                    monitor_bounds.full.y,
                    width,
                    height,
                    SWP_FRAMECHANGED | SWP_SHOWWINDOW | SWP_NOACTIVATE,
                );
                self.state.window_mode = WindowMode::BorderlessFullscreen;
                self.state.pinned_monitor = Some(monitor_bounds);

                if had_focus {
                    self.state.restore_focus_for_capture();
                    self.state.focused = self.state.has_os_focus();
                }
                if had_capture && self.state.mouse_captured {
                    self.state.refresh_capture();
                }
            }
            self.sync_target_size();
        }

        fn exit_fullscreen(&mut self) {
            let was_focused = self.state.has_os_focus() || self.state.focused;
            let had_capture = self.state.mouse_captured;
            let saved_style = self.state.windowed_style.take();
            let saved_rect = self.state.windowed_rect.take();
            let saved_client_size = self.state.windowed_client_size.take();
            let style_value = saved_style.unwrap_or(WINDOW_STYLE as isize);

            // SAFETY: All handles/ranges are queried from the live window/OS.
            let restore_rect = unsafe {
                let ex_style = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) as u32;
                let style_u32 = style_value as u32;
                if let Some(prev) = saved_rect {
                    let monitor = MonitorFromRect(&prev, MONITOR_DEFAULTTONEAREST);
                    if let Some(bounds) = monitor_bounds_from_handle(monitor) {
                        if rect_intersects(prev, display_rect_to_rect(bounds.work)) {
                            prev
                        } else {
                            let (cw, ch) = saved_client_size
                                .unwrap_or((self.out_width as i32, self.out_height as i32));
                            center_outer_rect_in_work(bounds.work, cw, ch, style_u32, ex_style)
                        }
                    } else {
                        prev
                    }
                } else {
                    let monitor = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
                    let bounds = monitor_bounds_from_handle(monitor)
                        .or_else(primary_monitor_bounds)
                        .unwrap_or(MonitorBounds {
                            full: DisplayRect {
                                x: 0,
                                y: 0,
                                width: self.out_width.max(1),
                                height: self.out_height.max(1),
                            },
                            work: DisplayRect {
                                x: 0,
                                y: 0,
                                width: self.out_width.max(1),
                                height: self.out_height.max(1),
                            },
                            primary: true,
                        });
                    let (cw, ch) = saved_client_size
                        .unwrap_or((self.out_width as i32, self.out_height as i32));
                    center_outer_rect_in_work(bounds.work, cw, ch, style_u32, ex_style)
                }
            };

            // SAFETY: restoring the saved style/rect on the live window.
            unsafe {
                if let Some(style) = saved_style {
                    SetWindowLongPtrW(self.hwnd, GWL_STYLE, style);
                }
                let width = (restore_rect.right - restore_rect.left).max(1);
                let height = (restore_rect.bottom - restore_rect.top).max(1);
                SetWindowPos(
                    self.hwnd,
                    ptr::null_mut(),
                    restore_rect.left,
                    restore_rect.top,
                    width,
                    height,
                    SWP_FRAMECHANGED | SWP_NOZORDER | SWP_SHOWWINDOW | SWP_NOACTIVATE,
                );
            }

            self.state.window_mode = WindowMode::Windowed;
            self.state.pinned_monitor = None;
            if was_focused {
                // SAFETY: foreground/focus helpers operate on the live window.
                self.state.restore_focus_for_capture();
                self.state.focused = self.state.has_os_focus();
            }
            if had_capture && self.state.mouse_captured {
                self.state.refresh_capture();
            }
            self.sync_target_size();
        }

        /// Keep the software present buffer and DIB header sized to the live
        /// window client rect (fullscreen monitor target or restored window).
        fn sync_target_size(&mut self) {
            let (width, height) = self.client_size();
            if width == 0 || height == 0 || (width == self.out_width && height == self.out_height) {
                return;
            }
            if width > 16384 || height > 16384 {
                return;
            }
            let Some(total_px) = width.checked_mul(height) else {
                return;
            };
            if total_px > 64 * 1024 * 1024 {
                return;
            }
            self.scaled_buf = vec![0u32; total_px];
            self.out_width = width;
            self.out_height = height;
            self.bmi.bmi_header.bi_width = width as i32;
            self.bmi.bmi_header.bi_height = -(height as i32);
            self.last_present_layout = None;
        }

        pub fn set_vsync(&mut self, enabled: bool) {
            self.vsync = enabled;
            if let Some(gpu) = self.gpu.as_mut() {
                gpu.set_vsync(enabled);
            }
        }

        pub fn set_pixel_scaling(&mut self, filter: ScalingFilter) {
            if self.scaling_filter != filter {
                self.scaling_filter = filter;
                self.last_present_layout = None;
            }
        }

        pub fn current_display_refresh_hz(&self) -> Option<u32> {
            // SAFETY: `self.hdc` is a valid window DC for the lifetime of the window.
            let hz = unsafe { GetDeviceCaps(self.hdc, VREFRESH) };
            if hz > 0 {
                Some(hz as u32)
            } else {
                None
            }
        }

        pub fn set_present_profiling(&mut self, enabled: bool) {
            self.present_profiling = enabled;
            if !enabled {
                self.present_profile = PresentProfile::default();
            }
        }

        pub fn take_present_profile(&mut self) -> PresentProfile {
            std::mem::take(&mut self.present_profile)
        }

        pub fn present_argb(&mut self, pixels: &[u32], width: usize, height: usize) {
            let profile_start = self.present_profiling.then(Instant::now);
            if !self.state.open {
                return;
            }
            self.sync_target_size();
            if width == 0 || height == 0 {
                return;
            }
            let Some(src_len) = width.checked_mul(height) else {
                return;
            };
            if pixels.len() < src_len {
                return;
            }
            let out_width = self.out_width;
            let out_height = self.out_height;
            let identity = width == out_width && height == out_height;

            // Preferred path: hand the raw render framebuffer to the GPU
            // presenter. It uploads only the source texture, then scales/blits
            // into the centered destination rectangle (clearing black bars)
            // with the selected filter, avoiding the CPU compose copy and the
            // full-target GPU upload.
            let mut gpu_result = None;
            if let Some(gpu) = self.gpu.as_mut() {
                gpu_result = Some(gpu.present(
                    pixels,
                    width,
                    height,
                    out_width,
                    out_height,
                    self.present_fit,
                    self.scaling_filter,
                ));
            }
            match gpu_result {
                Some(GpuPresentResult::Presented) => {
                    if let Some(start) = profile_start {
                        let elapsed = profile_elapsed_ns(start);
                        self.present_profile = PresentProfile {
                            total_ns: elapsed,
                            compose_ns: 0,
                            blit_ns: elapsed,
                            path: if identity {
                                PresentPath::Identity
                            } else {
                                PresentPath::GpuScale
                            },
                        };
                    }
                    return;
                }
                Some(GpuPresentResult::Failed) => {
                    self.gpu = None;
                    eprintln!(
                        "vudu_platform: GPU present failed; falling back to software present"
                    );
                }
                Some(GpuPresentResult::Fallback) | None => {}
            }

            // Software/GDI fallback: 1:1 frames go straight to StretchDIBits;
            // scaled frames are composed into `scaled_buf` first.
            if identity {
                let blit_start = self.present_profiling.then(Instant::now);
                unsafe {
                    StretchDIBits(
                        self.hdc,
                        0,
                        0,
                        out_width as i32,
                        out_height as i32,
                        0,
                        0,
                        out_width as i32,
                        out_height as i32,
                        pixels.as_ptr() as *const c_void,
                        &self.bmi,
                        DIB_RGB_COLORS,
                        SRCCOPY,
                    );
                }
                if let Some(start) = profile_start {
                    let now = Instant::now();
                    self.present_profile = PresentProfile {
                        total_ns: profile_elapsed_ns(start),
                        compose_ns: 0,
                        blit_ns: blit_start
                            .map(|b| now.saturating_duration_since(b).as_nanos().min(u64::MAX as u128) as u64)
                            .unwrap_or(0),
                        path: PresentPath::Identity,
                    };
                }
                return;
            }
            let compose_start = self.present_profiling.then(Instant::now);
            let layout = (
                width,
                height,
                out_width,
                out_height,
                self.present_fit,
                self.scaling_filter,
            );
            if self.last_present_layout != Some(layout) {
                self.scaled_buf.fill(BLACK_PIXEL);
                self.last_present_layout = Some(layout);
            }
            let legacy_fast_path = self.scaling_filter == ScalingFilter::Nearest
                && self.present_fit == PresentFit::Fill
                && width == self.scaler.src_width()
                && height == self.scaler.src_height()
                && out_width == self.scaler.out_width()
                && out_height == self.scaler.out_height();
            if legacy_fast_path {
                if !self.scaler.scale_argb(pixels, &mut self.scaled_buf) {
                    return;
                }
            } else if !compose_present_argb_filtered(
                pixels,
                width,
                height,
                &mut self.scaled_buf,
                out_width,
                out_height,
                self.present_fit,
                self.scaling_filter,
            ) {
                return;
            }
            let compose_ns = compose_start.map(profile_elapsed_ns).unwrap_or(0);
            let blit_start = self.present_profiling.then(Instant::now);
            unsafe {
                StretchDIBits(
                    self.hdc,
                    0,
                    0,
                    out_width as i32,
                    out_height as i32,
                    0,
                    0,
                    out_width as i32,
                    out_height as i32,
                    self.scaled_buf.as_ptr() as *const c_void,
                    &self.bmi,
                    DIB_RGB_COLORS,
                    SRCCOPY,
                );
            }
            if let Some(start) = profile_start {
                let now = Instant::now();
                self.present_profile = PresentProfile {
                    total_ns: profile_elapsed_ns(start),
                    compose_ns,
                    blit_ns: blit_start
                        .map(|b| now.saturating_duration_since(b).as_nanos().min(u64::MAX as u128) as u64)
                        .unwrap_or(0),
                    path: PresentPath::Compose,
                };
            }
        }
    }

    impl Drop for Win32Window {
        fn drop(&mut self) {
            // Release the swap chain while the HWND/HDC are still alive.
            self.gpu = None;
            unsafe {
                if self.state.mouse_captured {
                    self.state.apply_capture(false);
                }
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                if !self.hdc.is_null() {
                    ReleaseDC(self.hwnd, self.hdc);
                }
                if !self.hwnd.is_null() {
                    DestroyWindow(self.hwnd);
                }
                timeEndPeriod(1);
            }
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: Hwnd,
        msg: u32,
        wp: Wparam,
        lp: Lparam,
    ) -> Lresult {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Win32State;
        if ptr.is_null() {
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        let st = &mut *ptr;

        match msg {
            WM_CLOSE | WM_DESTROY => {
                st.open = false;
                if st.mouse_captured {
                    st.apply_capture(false);
                }
                return 0;
            }
            WM_SETFOCUS => {
                // Let DefWindowProc finish its default focus handling first; it can
                // clear the shared cursor clip, so capture/clip must be applied after.
                let res = DefWindowProcW(hwnd, msg, wp, lp);
                st.focused = true;
                if st.capture_requested && !st.mouse_captured {
                    st.apply_capture(true);
                }
                return res;
            }
            WM_KILLFOCUS => {
                let res = DefWindowProcW(hwnd, msg, wp, lp);
                st.focused = false;
                st.keys = KeyState::default();
                st.pressed_keys.clear();
                st.pressed_buttons.clear();
                st.suppressed_buttons.clear();
                st.raw_dx = 0.0;
                st.raw_dy = 0.0;
                if st.mouse_captured {
                    st.apply_capture(false);
                }
                return res;
            }
            WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP => {
                let pressed = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
                let vk = wp as u32;
                match vk {
                    0x1B => {
                        st.keys.escape = pressed;
                        if pressed {
                            st.escape = true;
                        }
                    }
                    0x57 => st.keys.w = pressed,
                    0x41 => st.keys.a = pressed,
                    0x53 => st.keys.s = pressed,
                    0x44 => st.keys.d = pressed,
                    0x45 => st.keys.e = pressed,
                    0x25 => st.keys.left = pressed,
                    0x27 => st.keys.right = pressed,
                    0x20 => st.keys.space = pressed,
                    0x11 | 0xA2 | 0xA3 => st.keys.ctrl = pressed,
                    _ => {}
                }
                if let Some(key) = vk_to_key(vk) {
                    if pressed {
                        st.pressed_keys.insert(key);
                        st.key_events.push(key);
                    } else {
                        st.pressed_keys.remove(&key);
                    }
                }
                // Consume F10 / Alt system menu activation so gameplay isn't paused.
                if msg == WM_SYSKEYDOWN || msg == WM_SYSKEYUP {
                    return 0;
                }
            }
            WM_LBUTTONDOWN | WM_LBUTTONUP => {
                handle_button(st, MouseButton::Left, msg == WM_LBUTTONDOWN);
            }
            WM_RBUTTONDOWN | WM_RBUTTONUP => {
                handle_button(st, MouseButton::Right, msg == WM_RBUTTONDOWN);
            }
            WM_MBUTTONDOWN | WM_MBUTTONUP => {
                handle_button(st, MouseButton::Middle, msg == WM_MBUTTONDOWN);
            }
            WM_XBUTTONDOWN | WM_XBUTTONUP => {
                let xbtn = ((wp >> 16) & 0xFFFF) as u16;
                let pressed = msg == WM_XBUTTONDOWN;
                if xbtn == XBUTTON1 {
                    handle_button(st, MouseButton::X1, pressed);
                } else if xbtn == XBUTTON2 {
                    handle_button(st, MouseButton::X2, pressed);
                }
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp >> 16) & 0xFFFF) as i16;
                st.wheel_delta += (delta / 120) as i32;
            }
            WM_INPUT => {
                if st.mouse_captured && st.focused {
                    let mut raw: RawInput = zeroed();
                    let mut size = size_of::<RawInput>() as u32;
                    let res = GetRawInputData(
                        lp as Hrawinput,
                        RID_INPUT,
                        (&mut raw as *mut RawInput) as *mut c_void,
                        &mut size,
                        size_of::<RawInputHeader>() as u32,
                    );
                    if res != u32::MAX
                        && raw.header.dw_type == RIM_TYPEMOUSE
                        && (raw.mouse.us_flags & MOUSE_MOVE_ABSOLUTE) == 0
                    {
                        st.raw_dx += raw.mouse.l_last_x as f64;
                        st.raw_dy += raw.mouse.l_last_y as f64;
                    }
                }
                return 0;
            }
            WM_DISPLAYCHANGE => {
                if st.window_mode == WindowMode::BorderlessFullscreen {
                    // Re-query the monitor nearest the fullscreen window; if the
                    // pinned monitor disappeared, this naturally falls back to
                    // the nearest remaining monitor.
                    unsafe {
                        let monitor = MonitorFromWindow(st.hwnd, MONITOR_DEFAULTTONEAREST);
                        if let Some(bounds) = monitor_bounds_from_handle(monitor) {
                            if let (Ok(width), Ok(height)) = (
                                i32::try_from(bounds.full.width),
                                i32::try_from(bounds.full.height),
                            ) {
                                let had_focus = st.has_os_focus() || st.focused;
                                let had_capture = st.mouse_captured;
                                st.pinned_monitor = Some(bounds);
                                SetWindowPos(
                                    st.hwnd,
                                    ptr::null_mut(),
                                    bounds.full.x,
                                    bounds.full.y,
                                    width,
                                    height,
                                    SWP_FRAMECHANGED | SWP_SHOWWINDOW | SWP_NOACTIVATE,
                                );
                                if had_focus {
                                    st.restore_focus_for_capture();
                                    st.focused = st.has_os_focus();
                                }
                                if had_capture && st.mouse_captured {
                                    st.refresh_capture();
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }

        DefWindowProcW(hwnd, msg, wp, lp)
    }

    fn handle_button(st: &mut Win32State, btn: MouseButton, pressed: bool) {
        if pressed {
            if !st.mouse_captured && st.capture_requested && st.focused {
                st.apply_capture(true);
            }
            if st.suppressed_buttons.contains(&btn) {
                st.pressed_buttons.remove(&btn);
            } else {
                st.pressed_buttons.insert(btn);
            }
        } else {
            st.suppressed_buttons.remove(&btn);
            st.pressed_buttons.remove(&btn);
        }
    }

    fn vk_to_key(vk: u32) -> Option<Key> {
        match vk {
            0x1B => Some(Key::Escape),
            0x0D => Some(Key::Enter),
            0x09 => Some(Key::Tab),
            0x08 => Some(Key::Backspace),
            0x2E => Some(Key::Delete),
            0x13 => Some(Key::Pause),
            0x20 => Some(Key::Space),
            0x26 => Some(Key::Up),
            0x28 => Some(Key::Down),
            0x25 => Some(Key::Left),
            0x27 => Some(Key::Right),
            0xBD | 0x6D => Some(Key::Minus),
            0xBB | 0x6B => Some(Key::Equals),
            0x10 | 0xA0 | 0xA1 => Some(Key::Shift),
            0x11 | 0xA2 | 0xA3 => Some(Key::Ctrl),
            0x12 | 0xA4 | 0xA5 => Some(Key::Alt),
            0x70 => Some(Key::F1),
            0x71 => Some(Key::F2),
            0x72 => Some(Key::F3),
            0x73 => Some(Key::F4),
            0x74 => Some(Key::F5),
            0x75 => Some(Key::F6),
            0x76 => Some(Key::F7),
            0x77 => Some(Key::F8),
            0x78 => Some(Key::F9),
            0x79 => Some(Key::F10),
            0x7A => Some(Key::F11),
            0x7B => Some(Key::F12),
            // '0'..'9'
            0x30..=0x39 => char::from_u32(vk).map(Key::Char),
            // 'A'..'Z' -> lowercase
            0x41..=0x5A => char::from_u32(vk + 32).map(Key::Char),
            0xBC => Some(Key::Char(',')),
            0xBE => Some(Key::Char('.')),
            0xBF => Some(Key::Char('/')),
            0xBA => Some(Key::Char(';')),
            0xDE => Some(Key::Char('\'')),
            0xDB => Some(Key::Char('[')),
            0xDD => Some(Key::Char(']')),
            0xDC => Some(Key::Char('\\')),
            0xC0 => Some(Key::Char('`')),
            _ => None,
        }
    }
}

#[cfg(target_os = "windows")]
pub use imp::{primary_monitor_bounds, primary_window_client_area, Win32Window};