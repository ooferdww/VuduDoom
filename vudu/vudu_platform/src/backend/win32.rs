//! Native Windows Win32 backend (`CreateWindowExW` + `StretchDIBits` + Raw Input `WM_INPUT`).
//!
//! Zero external crates; all Win32 FFI is isolated here.

#[cfg(not(target_os = "windows"))]
use crate::{Key, KeyState, MouseButton, PlatformError, WindowConfig};

#[cfg(not(target_os = "windows"))]
pub struct Win32Window;

#[cfg(not(target_os = "windows"))]
pub fn primary_window_client_area() -> Option<(usize, usize)> {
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
    pub fn present_argb(&mut self, _pixels: &[u32], _width: usize, _height: usize) {}
}

#[cfg(target_os = "windows")]
mod imp {
    use std::collections::HashSet;
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::ptr;

    use crate::scaler::Scaler;
    use crate::{Key, KeyState, MouseButton, PlatformError, WindowConfig};

    type Hwnd = *mut c_void;
    type Hdc = *mut c_void;
    type Hinstance = *mut c_void;
    type Hcursor = *mut c_void;
    type Hbrush = *mut c_void;
    type Hicon = *mut c_void;
    type Hmenu = *mut c_void;
    type Hrawinput = *mut c_void;
    type Wparam = usize;
    type Lparam = isize;
    type Lresult = isize;

    const CS_OWNDC: u32 = 0x0020;
    const WS_OVERLAPPED: u32 = 0x0000_0000;
    const WS_CAPTION: u32 = 0x00C0_0000;
    const WS_SYSMENU: u32 = 0x0008_0000;
    const WS_MINIMIZEBOX: u32 = 0x0002_0000;
    const WINDOW_STYLE: u32 = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    const SW_SHOWNORMAL: i32 = 1;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_SHOWWINDOW: u32 = 0x0040;
    const SPI_GETWORKAREA: u32 = 0x0030;
    const SM_CXSCREEN: i32 = 0;
    const SM_CYSCREEN: i32 = 1;
    const IDC_ARROW: *const u16 = 32512 as *const u16;
    const GWLP_USERDATA: i32 = -21;
    const PM_REMOVE: u32 = 0x0001;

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
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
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
    }

    #[link(name = "gdi32")]
    extern "system" {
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

    pub struct Win32Window {
        hwnd: Hwnd,
        hdc: Hdc,
        state: Box<Win32State>,
        scaler: Scaler,
        scaled_buf: Vec<u32>,
        out_width: usize,
        out_height: usize,
        bmi: BitmapInfo,
    }

    /// Largest client area `(width, height)` fitting the primary work area
    /// with the standard decorated window frame removed.
    pub fn primary_window_client_area() -> Option<(usize, usize)> {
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

                Ok(Self {
                    hwnd,
                    hdc,
                    state,
                    scaler,
                    scaled_buf: vec![0u32; total_px],
                    out_width,
                    out_height,
                    bmi,
                })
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

        pub fn present_argb(&mut self, pixels: &[u32], width: usize, height: usize) {
            if !self.state.open {
                return;
            }
            if width != self.scaler.src_width() || height != self.scaler.src_height() {
                return;
            }
            if !self.scaler.scale_argb(pixels, &mut self.scaled_buf) {
                return;
            }
            unsafe {
                StretchDIBits(
                    self.hdc,
                    0,
                    0,
                    self.out_width as i32,
                    self.out_height as i32,
                    0,
                    0,
                    self.out_width as i32,
                    self.out_height as i32,
                    self.scaled_buf.as_ptr() as *const c_void,
                    &self.bmi,
                    DIB_RGB_COLORS,
                    SRCCOPY,
                );
            }
        }
    }

    impl Drop for Win32Window {
        fn drop(&mut self) {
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
pub use imp::{primary_window_client_area, Win32Window};