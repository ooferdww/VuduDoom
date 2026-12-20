//! Native Linux X11 backend (`libX11` FFI, zero external Rust crates).
//!
//! All `unsafe` FFI calls are isolated here and follow strict ownership rules:
//! - `scaled_buf` is owned by Rust (`Vec<u32>`).
//! - `XImage` points into `scaled_buf` and is freed with `XFree` on `Drop` (never freeing `scaled_buf`).

use std::collections::HashSet;
use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_ushort, c_void, CStr, CString};
use std::ptr;

use crate::audio::dl::DynLib;
use crate::scaler::Scaler;
use crate::{Key, KeyState, MouseButton, PlatformError, WindowConfig};

type Display = c_void;
type Visual = c_void;
type GC = c_void;
type XImage = c_void;
type Window = c_ulong;
type Pixmap = c_ulong;
type Cursor = c_ulong;
type Atom = c_ulong;
type KeySym = c_ulong;

const KEY_PRESS: c_int = 2;
const KEY_RELEASE: c_int = 3;
const BUTTON_PRESS: c_int = 4;
const BUTTON_RELEASE: c_int = 5;
const FOCUS_IN: c_int = 9;
const FOCUS_OUT: c_int = 10;
const DESTROY_NOTIFY: c_int = 17;
const MAP_NOTIFY: c_int = 19;
const CLIENT_MESSAGE: c_int = 33;
const GENERIC_EVENT: c_int = 35;

const KEY_PRESS_MASK: c_long = 1 << 0;
const KEY_RELEASE_MASK: c_long = 1 << 1;
const BUTTON_PRESS_MASK: c_long = 1 << 2;
const BUTTON_RELEASE_MASK: c_long = 1 << 3;
const STRUCTURE_NOTIFY_MASK: c_long = 1 << 17;
const FOCUS_CHANGE_MASK: c_long = 1 << 21;

const GRAB_MODE_ASYNC: c_int = 1;
const GRAB_SUCCESS: c_int = 0;
const CURRENT_TIME: c_ulong = 0;
const REVERT_TO_POINTER_ROOT: c_int = 1;

const BUTTON1_MASK: c_uint = 1 << 8;
const BUTTON2_MASK: c_uint = 1 << 9;
const BUTTON3_MASK: c_uint = 1 << 10;

const XI_ALL_MASTER_DEVICES: c_int = 1;
const XI_RAW_MOTION: c_int = 17;

const Z_PIXMAP: c_int = 2;
const INPUT_HINT: c_long = 1 << 0;
const XK_BACKSPACE: KeySym = 0xff08;
const XK_TAB: KeySym = 0xff09;
const XK_RETURN: KeySym = 0xff0d;
const XK_PAUSE: KeySym = 0xff13;
const XK_KP_ENTER: KeySym = 0xff8d;
const XK_ESCAPE: KeySym = 0xff1b;
const XK_DELETE: KeySym = 0xffff;
const XK_LEFT: KeySym = 0xff51;
const XK_UP: KeySym = 0xff52;
const XK_RIGHT: KeySym = 0xff53;
const XK_DOWN: KeySym = 0xff54;
const XK_F1: KeySym = 0xffbe;
const XK_F12: KeySym = 0xffc9;
const XK_SPACE: KeySym = 0x0020;
const XK_MINUS: KeySym = 0x002d;
const XK_EQUAL: KeySym = 0x003d;
const XK_PLUS: KeySym = 0x002b;
const XK_KP_ADD: KeySym = 0xffab;
const XK_KP_SUBTRACT: KeySym = 0xffad;
const XK_KP_EQUAL: KeySym = 0xffbd;
const XK_SHIFT_L: KeySym = 0xffe1;
const XK_SHIFT_R: KeySym = 0xffe2;
const XK_CONTROL_L: KeySym = 0xffe3;
const XK_CONTROL_R: KeySym = 0xffe4;
const XK_META_L: KeySym = 0xffe7;
const XK_META_R: KeySym = 0xffe8;
const XK_ALT_L: KeySym = 0xffe9;
const XK_ALT_R: KeySym = 0xffea;

fn keysym_to_key(sym: KeySym) -> Option<Key> {
    match sym {
        XK_ESCAPE => Some(Key::Escape),
        XK_RETURN | XK_KP_ENTER => Some(Key::Enter),
        XK_TAB => Some(Key::Tab),
        XK_BACKSPACE => Some(Key::Backspace),
        XK_DELETE => Some(Key::Delete),
        XK_PAUSE => Some(Key::Pause),
        XK_SPACE => Some(Key::Space),
        XK_UP => Some(Key::Up),
        XK_DOWN => Some(Key::Down),
        XK_LEFT => Some(Key::Left),
        XK_RIGHT => Some(Key::Right),
        XK_MINUS | XK_KP_SUBTRACT => Some(Key::Minus),
        XK_EQUAL | XK_PLUS | XK_KP_EQUAL | XK_KP_ADD => Some(Key::Equals),
        XK_SHIFT_L | XK_SHIFT_R => Some(Key::Shift),
        XK_CONTROL_L | XK_CONTROL_R => Some(Key::Ctrl),
        XK_ALT_L | XK_ALT_R | XK_META_L | XK_META_R => Some(Key::Alt),
        s if (XK_F1..=XK_F12).contains(&s) => Some(match s - XK_F1 {
            0 => Key::F1,
            1 => Key::F2,
            2 => Key::F3,
            3 => Key::F4,
            4 => Key::F5,
            5 => Key::F6,
            6 => Key::F7,
            7 => Key::F8,
            8 => Key::F9,
            9 => Key::F10,
            10 => Key::F11,
            _ => Key::F12,
        }),
        s if (0x0021..=0x007e).contains(&s) => {
            char::from_u32(s as u32).map(|c| Key::Char(c.to_ascii_lowercase()))
        }
        _ => None,
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XKeyEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut Display,
    window: Window,
    root: Window,
    subwindow: Window,
    time: c_ulong,
    x: c_int,
    y: c_int,
    x_root: c_int,
    y_root: c_int,
    state: c_uint,
    keycode: c_uint,
    same_screen: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XButtonEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut Display,
    window: Window,
    root: Window,
    subwindow: Window,
    time: c_ulong,
    x: c_int,
    y: c_int,
    x_root: c_int,
    y_root: c_int,
    state: c_uint,
    button: c_uint,
    same_screen: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XClientMessageEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut Display,
    window: Window,
    message_type: Atom,
    format: c_int,
    data: [c_long; 5],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XGenericEventCookie {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut Display,
    extension: c_int,
    evtype: c_int,
    cookie: c_uint,
    data: *mut c_void,
}

#[repr(C)]
struct XWMHints {
    flags: c_long,
    input: c_int,
    initial_state: c_int,
    icon_pixmap: Pixmap,
    icon_window: Window,
    icon_x: c_int,
    icon_y: c_int,
    icon_mask: Pixmap,
    window_group: Window,
}

#[repr(C)]
struct XColor {
    pixel: c_ulong,
    red: c_ushort,
    green: c_ushort,
    blue: c_ushort,
    flags: c_char,
    pad: c_char,
}

#[repr(C)]
struct XIEventMask {
    deviceid: c_int,
    mask_len: c_int,
    mask: *mut u8,
}

#[repr(C)]
struct XIValuatorState {
    mask_len: c_int,
    mask: *mut u8,
    values: *mut f64,
}

#[repr(C)]
struct XIRawEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut Display,
    extension: c_int,
    evtype: c_int,
    time: c_ulong,
    deviceid: c_int,
    sourceid: c_int,
    detail: c_int,
    flags: c_int,
    valuators: XIValuatorState,
    raw_values: *mut f64,
}

type XIQueryVersionFn =
    unsafe extern "C" fn(*mut Display, *mut c_int, *mut c_int) -> c_int;
type XISelectEventsFn =
    unsafe extern "C" fn(*mut Display, Window, *mut XIEventMask, c_int) -> c_int;

#[repr(C)]
union XEvent {
    type_: c_int,
    key: XKeyEvent,
    button: XButtonEvent,
    client: XClientMessageEvent,
    xcookie: XGenericEventCookie,
    pad: [c_long; 24],
}

#[link(name = "X11")]
extern "C" {
    fn XOpenDisplay(display_name: *const c_char) -> *mut Display;
    fn XCloseDisplay(display: *mut Display) -> c_int;
    fn XDefaultScreen(display: *mut Display) -> c_int;
    fn XRootWindow(display: *mut Display, screen: c_int) -> Window;
    fn XDefaultVisual(display: *mut Display, screen: c_int) -> *mut Visual;
    fn XDefaultDepth(display: *mut Display, screen: c_int) -> c_int;
    fn XDefaultGC(display: *mut Display, screen: c_int) -> *mut GC;
    fn XBlackPixel(display: *mut Display, screen: c_int) -> c_ulong;
    fn XCreateSimpleWindow(
        display: *mut Display,
        parent: Window,
        x: c_int,
        y: c_int,
        width: c_uint,
        height: c_uint,
        border_width: c_uint,
        border: c_ulong,
        background: c_ulong,
    ) -> Window;
    fn XDestroyWindow(display: *mut Display, window: Window) -> c_int;
    fn XStoreName(display: *mut Display, window: Window, name: *const c_char) -> c_int;
    fn XSelectInput(display: *mut Display, window: Window, event_mask: c_long) -> c_int;
    fn XInternAtom(display: *mut Display, name: *const c_char, only_if_exists: c_int) -> Atom;
    fn XSetWMProtocols(
        display: *mut Display,
        window: Window,
        protocols: *mut Atom,
        count: c_int,
    ) -> c_int;
    fn XSetWMHints(display: *mut Display, window: Window, hints: *mut XWMHints) -> c_int;
    fn XMoveWindow(display: *mut Display, window: Window, x: c_int, y: c_int) -> c_int;
    fn XMapWindow(display: *mut Display, window: Window) -> c_int;
    fn XSync(display: *mut Display, discard: c_int) -> c_int;
    fn XFlush(display: *mut Display) -> c_int;
    fn XDisplayWidth(display: *mut Display, screen: c_int) -> c_int;
    fn XDisplayHeight(display: *mut Display, screen: c_int) -> c_int;
    fn XPending(display: *mut Display) -> c_int;
    fn XNextEvent(display: *mut Display, event: *mut XEvent) -> c_int;
    fn XLookupKeysym(key_event: *mut XKeyEvent, index: c_int) -> KeySym;
    fn XCreateImage(
        display: *mut Display,
        visual: *mut Visual,
        depth: c_uint,
        format: c_int,
        offset: c_int,
        data: *mut c_char,
        width: c_uint,
        height: c_uint,
        bitmap_pad: c_int,
        bytes_per_line: c_int,
    ) -> *mut XImage;
    fn XPutImage(
        display: *mut Display,
        drawable: Window,
        gc: *mut GC,
        image: *mut XImage,
        src_x: c_int,
        src_y: c_int,
        dest_x: c_int,
        dest_y: c_int,
        width: c_uint,
        height: c_uint,
    ) -> c_int;
    fn XFree(data: *mut c_void) -> c_int;
    fn XQueryExtension(
        display: *mut Display,
        name: *const c_char,
        major_opcode_return: *mut c_int,
        first_event_return: *mut c_int,
        first_error_return: *mut c_int,
    ) -> c_int;
    fn XGetEventData(display: *mut Display, cookie: *mut XGenericEventCookie) -> c_int;
    fn XFreeEventData(display: *mut Display, cookie: *mut XGenericEventCookie);
    fn XCreateBitmapFromData(
        display: *mut Display,
        drawable: Window,
        data: *const c_char,
        width: c_uint,
        height: c_uint,
    ) -> Pixmap;
    fn XFreePixmap(display: *mut Display, pixmap: Pixmap) -> c_int;
    fn XCreatePixmapCursor(
        display: *mut Display,
        source: Pixmap,
        mask: Pixmap,
        foreground_color: *mut XColor,
        background_color: *mut XColor,
        x: c_uint,
        y: c_uint,
    ) -> Cursor;
    fn XFreeCursor(display: *mut Display, cursor: Cursor) -> c_int;
    fn XDefineCursor(display: *mut Display, window: Window, cursor: Cursor) -> c_int;
    fn XUndefineCursor(display: *mut Display, window: Window) -> c_int;
    fn XGrabPointer(
        display: *mut Display,
        grab_window: Window,
        owner_events: c_int,
        event_mask: c_uint,
        pointer_mode: c_int,
        keyboard_mode: c_int,
        confine_to: Window,
        cursor: Cursor,
        time: c_ulong,
    ) -> c_int;
    fn XUngrabPointer(display: *mut Display, time: c_ulong) -> c_int;
    fn XQueryPointer(
        display: *mut Display,
        window: Window,
        root_return: *mut Window,
        child_return: *mut Window,
        root_x_return: *mut c_int,
        root_y_return: *mut c_int,
        win_x_return: *mut c_int,
        win_y_return: *mut c_int,
        mask_return: *mut c_uint,
    ) -> c_int;
    fn XSetInputFocus(
        display: *mut Display,
        focus: Window,
        revert_to: c_int,
        time: c_ulong,
    ) -> c_int;
    fn XGetInputFocus(
        display: *mut Display,
        focus_return: *mut Window,
        revert_to_return: *mut c_int,
    ) -> c_int;
}

pub struct X11Window {
    display: *mut Display,
    window: Window,
    gc: *mut GC,
    wm_delete: Atom,
    wm_take_focus: Atom,
    need_initial_focus: bool,
    ximage: *mut XImage,
    scaler: Scaler,
    scaled_buf: Vec<u32>,
    out_width: usize,
    out_height: usize,
    open: bool,
    focused: bool,
    escape: bool,
    keys: KeyState,
    pressed_keys: HashSet<Key>,
    key_events: Vec<Key>,
    // Raw mouse / XInput2 state
    _xi_lib: Option<DynLib>,
    xi_opcode: Option<c_int>,
    blank_cursor: Cursor,
    capture_requested: bool,
    reacquire_after_release: bool,
    mouse_captured: bool,
    raw_dx: f64,
    raw_dy: f64,
    pressed_buttons: HashSet<MouseButton>,
    // Buttons physically down during a focus-gain activation click (taskbar /
    // menu panel / another window). Ignored until released so the activation
    // click cannot start or stick in-game firing.
    suppressed_buttons: HashSet<MouseButton>,
    wheel_delta: i32,
}

/// Largest client area on the primary X11 screen. Window-manager decorations
/// are not known here, so the full screen dimensions are reported.
pub fn primary_window_client_area() -> Option<(usize, usize)> {
    // SAFETY: Standard X11 display query with null checks; display is closed
    // before returning.
    unsafe {
        let display = XOpenDisplay(ptr::null());
        if display.is_null() {
            return None;
        }
        let screen = XDefaultScreen(display);
        let width = XDisplayWidth(display, screen);
        let height = XDisplayHeight(display, screen);
        XCloseDisplay(display);
        if width > 0 && height > 0 {
            Some((width as usize, height as usize))
        } else {
            None
        }
    }
}

impl X11Window {
    pub fn open(config: WindowConfig) -> Result<Self, PlatformError> {
        let scaler = Scaler::new(config.width, config.height, config.scale, config.aspect_mode)
            .ok_or(PlatformError::InvalidDimensions)?;
        let out_width = scaler.out_width();
        let out_height = scaler.out_height();
        let total_px = out_width
            .checked_mul(out_height)
            .ok_or(PlatformError::InvalidDimensions)?;

        // SAFETY: Standard X11 display/window creation with null checks.
        unsafe {
            let display = XOpenDisplay(ptr::null());
            if display.is_null() {
                return Err(PlatformError::OpenDisplayFailed);
            }

            let screen = XDefaultScreen(display);
            let root = XRootWindow(display, screen);
            let black = XBlackPixel(display, screen);
            let screen_w = XDisplayWidth(display, screen);
            let screen_h = XDisplayHeight(display, screen);
            let win_x = (screen_w - out_width as c_int).max(0) / 2;
            let win_y = (screen_h - out_height as c_int).max(0) / 2;
            let window = XCreateSimpleWindow(
                display,
                root,
                win_x,
                win_y,
                out_width as c_uint,
                out_height as c_uint,
                0,
                black,
                black,
            );
            if window == 0 {
                XCloseDisplay(display);
                return Err(PlatformError::CreateWindowFailed);
            }
            // Explicit centered placement (some WMs ignore create-time x/y otherwise).
            XMoveWindow(display, window, win_x, win_y);

            if let Ok(c_title) = CString::new(config.title) {
                XStoreName(display, window, c_title.as_ptr());
            }

            XSelectInput(
                display,
                window,
                KEY_PRESS_MASK
                    | KEY_RELEASE_MASK
                    | BUTTON_PRESS_MASK
                    | BUTTON_RELEASE_MASK
                    | STRUCTURE_NOTIFY_MASK
                    | FOCUS_CHANGE_MASK,
            );

            // Ask the WM to give this window input focus on launch as well as on
            // WM_TAKE_FOCUS.
            let mut hints = XWMHints {
                flags: INPUT_HINT,
                input: 1,
                initial_state: 0,
                icon_pixmap: 0,
                icon_window: 0,
                icon_x: 0,
                icon_y: 0,
                icon_mask: 0,
                window_group: 0,
            };
            XSetWMHints(display, window, &mut hints);

            let wm_delete_name = CString::new("WM_DELETE_WINDOW").unwrap();
            let mut wm_delete = XInternAtom(display, wm_delete_name.as_ptr(), 0);
            let wm_take_focus_name = CString::new("WM_TAKE_FOCUS").unwrap();
            let mut wm_take_focus = XInternAtom(display, wm_take_focus_name.as_ptr(), 0);
            let mut protocols = [wm_delete, wm_take_focus];
            XSetWMProtocols(display, window, protocols.as_mut_ptr(), 2);

            // Create a 1x1 invisible cursor for captured gameplay mode.
            let zero_bit: [c_char; 1] = [0];
            let blank_pixmap = XCreateBitmapFromData(display, window, zero_bit.as_ptr(), 1, 1);
            let blank_cursor = if blank_pixmap != 0 {
                let mut black_color = XColor {
                    pixel: 0,
                    red: 0,
                    green: 0,
                    blue: 0,
                    flags: 0,
                    pad: 0,
                };
                let cur = XCreatePixmapCursor(
                    display,
                    blank_pixmap,
                    blank_pixmap,
                    &mut black_color,
                    &mut black_color,
                    0,
                    0,
                );
                XFreePixmap(display, blank_pixmap);
                cur
            } else {
                0
            };

            // Initialize XInput2 for true unaccelerated raw mouse motion (`XI_RawMotion`).
            let (xi_lib, xi_opcode) = init_xinput2_raw_motion(display, root);

            XMapWindow(display, window);
            XFlush(display);
            XSync(display, 0);

            let mut scaled_buf = vec![0u32; total_px];
            let visual = XDefaultVisual(display, screen);
            let depth = XDefaultDepth(display, screen) as c_uint;
            let gc = XDefaultGC(display, screen);
            let ximage = XCreateImage(
                display,
                visual,
                depth,
                Z_PIXMAP,
                0,
                scaled_buf.as_mut_ptr() as *mut c_char,
                out_width as c_uint,
                out_height as c_uint,
                32,
                (out_width * 4) as c_int,
            );
            if ximage.is_null() {
                if blank_cursor != 0 {
                    XFreeCursor(display, blank_cursor);
                }
                XDestroyWindow(display, window);
                XCloseDisplay(display);
                return Err(PlatformError::CreateWindowFailed);
            }

            Ok(Self {
                display,
                window,
                gc,
                wm_delete,
                wm_take_focus,
                need_initial_focus: true,
                ximage,
                scaler,
                scaled_buf,
                out_width,
                out_height,
                open: true,
                focused: false,
                escape: false,
                keys: KeyState::default(),
                pressed_keys: HashSet::new(),
                key_events: Vec::new(),
                _xi_lib: xi_lib,
                xi_opcode,
                blank_cursor,
                capture_requested: false,
                reacquire_after_release: false,
                mouse_captured: false,
                raw_dx: 0.0,
                raw_dy: 0.0,
                pressed_buttons: HashSet::new(),
                suppressed_buttons: HashSet::new(),
                wheel_delta: 0,
            })
        }
    }

    pub fn poll_events(&mut self) {
        if !self.open {
            return;
        }
        // SAFETY: `self.display` is valid until `Drop`.
        unsafe {
            while XPending(self.display) > 0 {
                let mut ev = XEvent { pad: [0; 24] };
                XNextEvent(self.display, &mut ev);
                match ev.type_ {
                    KEY_PRESS | KEY_RELEASE => {
                        let pressed = ev.type_ == KEY_PRESS;
                        let sym = XLookupKeysym(&mut ev.key, 0);
                        match sym {
                            XK_ESCAPE => {
                                self.keys.escape = pressed;
                                if pressed {
                                    self.escape = true;
                                }
                            }
                            0x0077 | 0x0057 => self.keys.w = pressed, // 'w' / 'W'
                            0x0061 | 0x0041 => self.keys.a = pressed, // 'a' / 'A'
                            0x0073 | 0x0053 => self.keys.s = pressed, // 's' / 'S'
                            0x0064 | 0x0044 => self.keys.d = pressed, // 'd' / 'D'
                            0x0065 | 0x0045 => self.keys.e = pressed, // 'e' / 'E'
                            XK_LEFT => self.keys.left = pressed,
                            XK_RIGHT => self.keys.right = pressed,
                            XK_SPACE => self.keys.space = pressed,
                            XK_CONTROL_L | XK_CONTROL_R => self.keys.ctrl = pressed,
                            _ => {}
                        }
                        if let Some(key) = keysym_to_key(sym) {
                            if pressed {
                                self.pressed_keys.insert(key);
                                self.key_events.push(key);
                            } else {
                                self.pressed_keys.remove(&key);
                            }
                        }
                    }
                    BUTTON_PRESS | BUTTON_RELEASE => {
                        let pressed = ev.type_ == BUTTON_PRESS;
                        let btn = ev.button.button;
                        if pressed && btn == 4 {
                            self.wheel_delta += 1;
                        } else if pressed && btn == 5 {
                            self.wheel_delta -= 1;
                        } else if let Some(mb) = x11_button_to_mouse_button(btn) {
                            if pressed {
                                // Re-acquire capture on click if gameplay wants capture.
                                if !self.mouse_captured && self.capture_requested && self.focused {
                                    self.apply_pointer_grab(true);
                                }
                                if self.suppressed_buttons.contains(&mb) {
                                    self.pressed_buttons.remove(&mb);
                                } else {
                                    self.pressed_buttons.insert(mb);
                                }
                            } else {
                                self.suppressed_buttons.remove(&mb);
                                self.pressed_buttons.remove(&mb);
                            }
                        }
                    }
                    FOCUS_IN => {
                        self.focused = true;
                        if self.capture_requested && !self.mouse_captured {
                            self.apply_pointer_grab(true);
                        }
                    }
                    FOCUS_OUT => {
                        // Salvaged from lynxui: clear held input & release pointer grab on focus loss
                        // so Alt-Tab never traps the cursor or leaves fire/strafe stuck.
                        self.focused = false;
                        self.keys = KeyState::default();
                        self.pressed_keys.clear();
                        self.pressed_buttons.clear();
                        self.suppressed_buttons.clear();
                        self.raw_dx = 0.0;
                        self.raw_dy = 0.0;
                        if self.mouse_captured {
                            self.apply_pointer_grab(false);
                        }
                    }
                    GENERIC_EVENT => {
                        // Coalesce all XInput2 `XI_RawMotion` deltas across the drain pass
                        // (adapted from lynxui's per-drain motion coalescing for 1000Hz-8000Hz mice).
                        if let Some(opcode) = self.xi_opcode {
                            if ev.xcookie.extension == opcode
                                && ev.xcookie.evtype == XI_RAW_MOTION
                                && XGetEventData(self.display, &mut ev.xcookie) != 0
                            {
                                if self.mouse_captured
                                    && self.focused
                                    && !ev.xcookie.data.is_null()
                                {
                                    let raw = &*(ev.xcookie.data as *const XIRawEvent);
                                    if !raw.valuators.mask.is_null() && !raw.raw_values.is_null() {
                                        let mask_len = raw.valuators.mask_len.max(0) as usize;
                                        let max_axes = (mask_len * 8).min(8);
                                        let mut idx = 0usize;
                                        for axis in 0..max_axes {
                                            let byte = *raw.valuators.mask.add(axis >> 3);
                                            if (byte & (1u8 << (axis & 7))) != 0 {
                                                let val = *raw.raw_values.add(idx);
                                                if axis == 0 {
                                                    self.raw_dx += val;
                                                } else if axis == 1 {
                                                    self.raw_dy += val;
                                                }
                                                idx += 1;
                                            }
                                        }
                                    }
                                }
                                XFreeEventData(self.display, &mut ev.xcookie);
                            }
                        }
                    }
                    MAP_NOTIFY => {
                        if self.need_initial_focus {
                            self.need_initial_focus = false;
                            self.request_input_focus(CURRENT_TIME);
                        }
                    }
                    CLIENT_MESSAGE => {
                        let proto = ev.client.data[0] as Atom;
                        if proto == self.wm_delete {
                            self.open = false;
                        } else if proto == self.wm_take_focus {
                            let timestamp = ev.client.data[1] as c_ulong;
                            self.request_input_focus(if timestamp == 0 {
                                CURRENT_TIME
                            } else {
                                timestamp
                            });
                        }
                    }
                    DESTROY_NOTIFY => {
                        self.open = false;
                    }
                    _ => {}
                }
            }
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn escape_pressed(&self) -> bool {
        self.escape
    }

    pub fn keys(&self) -> KeyState {
        self.keys
    }

    pub fn is_key_down(&self, key: Key) -> bool {
        self.pressed_keys.contains(&key)
    }

    pub fn take_key_events(&mut self) -> Vec<Key> {
        std::mem::take(&mut self.key_events)
    }

    pub fn set_mouse_capture(&mut self, captured: bool) {
        let was_requested = self.capture_requested;
        if was_requested && !captured {
            // Returning to gameplay after an explicit UI release (pause/menu/
            // intermission) must re-establish input focus before regrabbing.
            self.reacquire_after_release = true;
        }
        self.capture_requested = captured;
        if !self.open {
            return;
        }
        if captured && self.reacquire_after_release {
            self.restore_focus_for_capture();
        }
        let os_focus = self.has_input_focus();
        if os_focus != self.focused {
            self.focused = os_focus;
            if !os_focus {
                self.keys = KeyState::default();
                self.pressed_keys.clear();
                self.pressed_buttons.clear();
                self.suppressed_buttons.clear();
                self.raw_dx = 0.0;
                self.raw_dy = 0.0;
                if self.mouse_captured {
                    self.apply_pointer_grab(false);
                }
            }
        }
        let want = captured && self.focused;
        if want {
            if !self.mouse_captured {
                self.apply_pointer_grab(true);
            } else {
                self.clear_released_buttons();
            }
        } else if self.mouse_captured {
            self.apply_pointer_grab(false);
        }
    }

    pub fn is_mouse_captured(&self) -> bool {
        self.mouse_captured
    }

    pub fn take_mouse_delta(&mut self) -> (f64, f64) {
        let dx = self.raw_dx;
        let dy = self.raw_dy;
        self.raw_dx = 0.0;
        self.raw_dy = 0.0;
        (dx, dy)
    }

    pub fn is_mouse_button_down(&self, button: MouseButton) -> bool {
        self.pressed_buttons.contains(&button)
    }

    pub fn take_mouse_wheel(&mut self) -> i32 {
        std::mem::take(&mut self.wheel_delta)
    }

    pub fn has_focus(&self) -> bool {
        self.focused
    }

    fn has_input_focus(&self) -> bool {
        // SAFETY: `self.display` is valid while `self.open`; XGetInputFocus is synchronous.
        unsafe {
            let mut focus: Window = 0;
            let mut revert_to: c_int = 0;
            if XGetInputFocus(self.display, &mut focus, &mut revert_to) == 0 {
                return false;
            }
            focus == self.window
        }
    }

    fn request_input_focus(&mut self, timestamp: c_ulong) {
        // SAFETY: `self.display` and `self.window` are valid while `self.open`.
        unsafe {
            XSetInputFocus(
                self.display,
                self.window,
                REVERT_TO_POINTER_ROOT,
                timestamp,
            );
            XFlush(self.display);
            // XGetInputFocus is a round-trip, so focus is settled before regrab.
            self.focused = self.has_input_focus();
        }
        if self.focused && self.capture_requested && !self.mouse_captured {
            self.apply_pointer_grab(true);
        }
    }

    fn restore_focus_for_capture(&mut self) {
        self.request_input_focus(CURRENT_TIME);
    }

    fn pointer_button_mask(&self) -> Option<c_uint> {
        // SAFETY: `self.display` and `self.window` are valid while `self.open`.
        unsafe {
            let mut root_ret: Window = 0;
            let mut child_ret: Window = 0;
            let mut rx: c_int = 0;
            let mut ry: c_int = 0;
            let mut wx: c_int = 0;
            let mut wy: c_int = 0;
            let mut mask: c_uint = 0;
            if XQueryPointer(
                self.display,
                self.window,
                &mut root_ret,
                &mut child_ret,
                &mut rx,
                &mut ry,
                &mut wx,
                &mut wy,
                &mut mask,
            ) != 0
            {
                Some(mask)
            } else {
                None
            }
        }
    }

    fn clear_released_buttons(&mut self) {
        let Some(mask) = self.pointer_button_mask() else {
            return;
        };
        if (mask & BUTTON1_MASK) == 0 {
            self.pressed_buttons.remove(&MouseButton::Left);
            self.suppressed_buttons.remove(&MouseButton::Left);
        }
        if (mask & BUTTON2_MASK) == 0 {
            self.pressed_buttons.remove(&MouseButton::Middle);
            self.suppressed_buttons.remove(&MouseButton::Middle);
        }
        if (mask & BUTTON3_MASK) == 0 {
            self.pressed_buttons.remove(&MouseButton::Right);
            self.suppressed_buttons.remove(&MouseButton::Right);
        }
    }

    fn apply_pointer_grab(&mut self, grab: bool) {
        // SAFETY: `self.display` and `self.window` are valid while `self.open`.
        unsafe {
            if grab {
                if !self.has_input_focus() {
                    self.focused = false;
                    return;
                }
                let allow_held_as_pressed = self.reacquire_after_release;
                let status = XGrabPointer(
                    self.display,
                    self.window,
                    1,
                    (BUTTON_PRESS_MASK | BUTTON_RELEASE_MASK) as c_uint,
                    GRAB_MODE_ASYNC,
                    GRAB_MODE_ASYNC,
                    self.window,
                    self.blank_cursor,
                    CURRENT_TIME,
                );
                if status == GRAB_SUCCESS {
                    if self.blank_cursor != 0 {
                        XDefineCursor(self.display, self.window, self.blank_cursor);
                    }
                    self.mouse_captured = true;
                    self.reacquire_after_release = false;
                    self.raw_dx = 0.0;
                    self.raw_dy = 0.0;
                    // UI-return capture: sync released/held button state from the live
                    // mask so buttons released while ungrabbed never stick. Focus-gain
                    // capture: any button already down is the activation click, so
                    // suppress it until released instead of starting gameplay fire.
                    self.pressed_buttons.clear();
                    self.suppressed_buttons.clear();
                    if let Some(mask) = self.pointer_button_mask() {
                        for (bit, btn) in [
                            (BUTTON1_MASK, MouseButton::Left),
                            (BUTTON2_MASK, MouseButton::Middle),
                            (BUTTON3_MASK, MouseButton::Right),
                        ] {
                            if (mask & bit) != 0 {
                                if allow_held_as_pressed {
                                    self.pressed_buttons.insert(btn);
                                } else {
                                    self.suppressed_buttons.insert(btn);
                                }
                            }
                        }
                    }
                    XFlush(self.display);
                }
            } else {
                XUngrabPointer(self.display, CURRENT_TIME);
                XUndefineCursor(self.display, self.window);
                self.mouse_captured = false;
                self.pressed_buttons.clear();
                self.suppressed_buttons.clear();
                self.raw_dx = 0.0;
                self.raw_dy = 0.0;
                XFlush(self.display);
            }
        }
    }

    pub fn present_argb(&mut self, pixels: &[u32], width: usize, height: usize) {
        if !self.open {
            return;
        }
        if width != self.scaler.src_width() || height != self.scaler.src_height() {
            return;
        }
        if !self.scaler.scale_argb(pixels, &mut self.scaled_buf) {
            return;
        }

        // SAFETY: `self.ximage` points to `self.scaled_buf`, which is never reallocated.
        unsafe {
            XPutImage(
                self.display,
                self.window,
                self.gc,
                self.ximage,
                0,
                0,
                0,
                0,
                self.out_width as c_uint,
                self.out_height as c_uint,
            );
            XFlush(self.display);
        }
    }
}

impl Drop for X11Window {
    fn drop(&mut self) {
        // SAFETY: `XFree` frees only the `XImage` header struct, leaving Rust to drop `scaled_buf`.
        unsafe {
            if !self.display.is_null() {
                if self.mouse_captured {
                    XUngrabPointer(self.display, CURRENT_TIME);
                    XUndefineCursor(self.display, self.window);
                }
                if self.blank_cursor != 0 {
                    XFreeCursor(self.display, self.blank_cursor);
                    self.blank_cursor = 0;
                }
            }
            if !self.ximage.is_null() {
                XFree(self.ximage);
                self.ximage = ptr::null_mut();
            }
            if !self.display.is_null() {
                XDestroyWindow(self.display, self.window);
                XCloseDisplay(self.display);
                self.display = ptr::null_mut();
            }
        }
    }
}

fn x11_button_to_mouse_button(button: c_uint) -> Option<MouseButton> {
    match button {
        1 => Some(MouseButton::Left),
        2 => Some(MouseButton::Middle),
        3 => Some(MouseButton::Right),
        8 => Some(MouseButton::X1),
        9 => Some(MouseButton::X2),
        _ => None,
    }
}

/// Dynamically load `libXi.so.6` and subscribe to `XI_RawMotion` on the root window.
/// Returns `(Some(lib), Some(xi_opcode))` on success, or `(None, None)` if unavailable.
unsafe fn init_xinput2_raw_motion(
    display: *mut Display,
    root: Window,
) -> (Option<DynLib>, Option<c_int>) {
    let ext_name = CStr::from_bytes_with_nul(b"XInputExtension\0").unwrap();
    let mut opcode: c_int = 0;
    let mut first_event: c_int = 0;
    let mut first_error: c_int = 0;
    if XQueryExtension(
        display,
        ext_name.as_ptr(),
        &mut opcode,
        &mut first_event,
        &mut first_error,
    ) == 0
    {
        return (None, None);
    }

    let Some(lib) = DynLib::open(CStr::from_bytes_with_nul(b"libXi.so.6\0").unwrap()) else {
        eprintln!("vudu_platform: libXi.so.6 not found; raw mouse input disabled");
        return (None, None);
    };

    let Some(xi_query_version): Option<XIQueryVersionFn> =
        lib.symbol(CStr::from_bytes_with_nul(b"XIQueryVersion\0").unwrap())
    else {
        return (None, None);
    };
    let Some(xi_select_events): Option<XISelectEventsFn> =
        lib.symbol(CStr::from_bytes_with_nul(b"XISelectEvents\0").unwrap())
    else {
        return (None, None);
    };

    let mut major: c_int = 2;
    let mut minor: c_int = 0;
    if xi_query_version(display, &mut major, &mut minor) != 0 || major < 2 {
        return (None, None);
    }

    let mut mask = [0u8; 4];
    mask[(XI_RAW_MOTION >> 3) as usize] |= 1u8 << (XI_RAW_MOTION & 7);
    let mut evmask = XIEventMask {
        deviceid: XI_ALL_MASTER_DEVICES,
        mask_len: mask.len() as c_int,
        mask: mask.as_mut_ptr(),
    };
    xi_select_events(display, root, &mut evmask, 1);

    (Some(lib), Some(opcode))
}
