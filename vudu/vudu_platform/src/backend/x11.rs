//! Native Linux X11 backend (`libX11` FFI, zero external Rust crates).
//!
//! All `unsafe` FFI calls are isolated here and follow strict ownership rules:
//! - `scaled_buf` is owned by Rust (`Vec<u32>`).
//! - `XImage` points into `scaled_buf` and is freed with `XFree` on `Drop` (never freeing `scaled_buf`).

use std::collections::HashSet;
use std::ffi::{
    c_char, c_int, c_long, c_short, c_uchar, c_uint, c_ulong, c_ushort, c_void, CStr, CString,
};
use std::mem::zeroed;
use std::ptr;
use std::time::Instant;

use super::vulkan::VulkanPresenter;
use super::{gpu_present_preference, GpuPresentPreference, GpuPresentResult};
use crate::audio::dl::DynLib;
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
const CONFIGURE_NOTIFY: c_int = 22;
const PROPERTY_NOTIFY: c_int = 28;
const CLIENT_MESSAGE: c_int = 33;
const GENERIC_EVENT: c_int = 35;

const KEY_PRESS_MASK: c_long = 1 << 0;
const KEY_RELEASE_MASK: c_long = 1 << 1;
const BUTTON_PRESS_MASK: c_long = 1 << 2;
const BUTTON_RELEASE_MASK: c_long = 1 << 3;
const STRUCTURE_NOTIFY_MASK: c_long = 1 << 17;
const SUBSTRUCTURE_NOTIFY_MASK: c_long = 1 << 19;
const SUBSTRUCTURE_REDIRECT_MASK: c_long = 1 << 20;
const FOCUS_CHANGE_MASK: c_long = 1 << 21;
const PROPERTY_CHANGE_MASK: c_long = 1 << 22;

const XA_ATOM: Atom = 4;
const XA_CARDINAL: Atom = 6;
const PROP_MODE_REPLACE: c_int = 0;
const NET_WM_STATE_REMOVE: c_long = 0;
const NET_WM_STATE_ADD: c_long = 1;
const SOURCE_APPLICATION: c_long = 1;

const COPY_FROM_PARENT: c_int = 0;
const INPUT_OUTPUT: c_uint = 1;
const CW_BACK_PIXEL: c_ulong = 1 << 1;
const CW_OVERRIDE_REDIRECT: c_ulong = 1 << 9;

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
struct XConfigureEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut Display,
    event: Window,
    window: Window,
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
    border_width: c_int,
    above: Window,
    override_redirect: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XPropertyEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut Display,
    window: Window,
    atom: Atom,
    time: c_ulong,
    state: c_int,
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
struct XSetWindowAttributes {
    background_pixmap: Pixmap,
    background_pixel: c_ulong,
    border_pixmap: Pixmap,
    border_pixel: c_ulong,
    bit_gravity: c_int,
    win_gravity: c_int,
    backing_store: c_int,
    backing_planes: c_ulong,
    backing_pixel: c_ulong,
    save_under: c_int,
    event_mask: c_long,
    do_not_propagate_mask: c_long,
    override_redirect: c_int,
    colormap: c_ulong,
    cursor: Cursor,
}

#[repr(C)]
struct XRRMonitorInfo {
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
    mwidth: c_int,
    mheight: c_int,
    name: Atom,
    primary: c_int,
    automatic: c_int,
    noutput: c_int,
    outputs: *mut c_void,
}

#[repr(C)]
struct XineramaScreenInfo {
    screen_number: c_int,
    x_org: c_short,
    y_org: c_short,
    width: c_short,
    height: c_short,
}

#[derive(Clone, Copy, Debug)]
struct WindowGeometry {
    x: c_int,
    y: c_int,
    width: c_uint,
    height: c_uint,
}

#[derive(Clone, Copy, Debug)]
struct XMonitor {
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
    primary: bool,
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
    configure: XConfigureEvent,
    property: XPropertyEvent,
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
    fn XMoveResizeWindow(
        display: *mut Display,
        window: Window,
        x: c_int,
        y: c_int,
        width: c_uint,
        height: c_uint,
    ) -> c_int;
    fn XMapWindow(display: *mut Display, window: Window) -> c_int;
    fn XRaiseWindow(display: *mut Display, window: Window) -> c_int;
    fn XReparentWindow(
        display: *mut Display,
        window: Window,
        parent: Window,
        x: c_int,
        y: c_int,
    ) -> c_int;
    fn XCreateWindow(
        display: *mut Display,
        parent: Window,
        x: c_int,
        y: c_int,
        width: c_uint,
        height: c_uint,
        border_width: c_uint,
        depth: c_int,
        class: c_uint,
        visual: *mut Visual,
        valuemask: c_ulong,
        attributes: *mut XSetWindowAttributes,
    ) -> Window;
    fn XChangeProperty(
        display: *mut Display,
        window: Window,
        property: Atom,
        type_: Atom,
        format: c_int,
        mode: c_int,
        data: *const c_uchar,
        nelements: c_int,
    ) -> c_int;
    fn XDeleteProperty(display: *mut Display, window: Window, property: Atom) -> c_int;
    fn XGetWindowProperty(
        display: *mut Display,
        window: Window,
        property: Atom,
        long_offset: c_long,
        long_length: c_long,
        delete: c_int,
        req_type: Atom,
        actual_type_return: *mut Atom,
        actual_format_return: *mut c_int,
        nitems_return: *mut c_ulong,
        bytes_after_return: *mut c_ulong,
        prop_return: *mut *mut c_uchar,
    ) -> c_int;
    fn XSendEvent(
        display: *mut Display,
        window: Window,
        propagate: c_int,
        event_mask: c_long,
        event: *mut XEvent,
    ) -> c_int;
    fn XTranslateCoordinates(
        display: *mut Display,
        src_window: Window,
        dest_window: Window,
        src_x: c_int,
        src_y: c_int,
        dest_x_return: *mut c_int,
        dest_y_return: *mut c_int,
        child_return: *mut Window,
    ) -> c_int;
    fn XSync(display: *mut Display, discard: c_int) -> c_int;
    fn XFlush(display: *mut Display) -> c_int;
    fn XDisplayWidth(display: *mut Display, screen: c_int) -> c_int;
    fn XDisplayHeight(display: *mut Display, screen: c_int) -> c_int;
    fn XGetGeometry(
        display: *mut Display,
        drawable: Window,
        root_return: *mut Window,
        x_return: *mut c_int,
        y_return: *mut c_int,
        width_return: *mut c_uint,
        height_return: *mut c_uint,
        border_width_return: *mut c_uint,
        depth_return: *mut c_uint,
    ) -> c_int;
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

unsafe fn intern_atom(display: *mut Display, name: &str) -> Atom {
    match CString::new(name) {
        Ok(c) => XInternAtom(display, c.as_ptr(), 0),
        Err(_) => 0,
    }
}

type XRRGetScreenInfoFn = unsafe extern "C" fn(*mut Display, Window) -> *mut c_void;
type XRRConfigCurrentRateFn = unsafe extern "C" fn(*mut c_void) -> c_short;
type XRRFreeScreenConfigInfoFn = unsafe extern "C" fn(*mut c_void);
type XRRGetMonitorsFn =
    unsafe extern "C" fn(*mut Display, Window, c_int, *mut c_int) -> *mut XRRMonitorInfo;
type XRRFreeMonitorsFn = unsafe extern "C" fn(*mut XRRMonitorInfo);
type XineramaQueryScreensFn =
    unsafe extern "C" fn(*mut Display, *mut c_int) -> *mut XineramaScreenInfo;

/// Enumerate monitors with XRandR 1.5 when available, then Xinerama, then the
/// default X screen as a single-monitor fallback.
unsafe fn query_monitors(display: *mut Display, root: Window, screen: c_int) -> Vec<XMonitor> {
    // XRandR 1.5+: XRRGetMonitors on the root window.
    let randr_name = CStr::from_bytes_with_nul(b"RANDR\0").unwrap();
    let mut opcode: c_int = 0;
    let mut first_event: c_int = 0;
    let mut first_error: c_int = 0;
    if XQueryExtension(
        display,
        randr_name.as_ptr(),
        &mut opcode,
        &mut first_event,
        &mut first_error,
    ) != 0
    {
        if let Some(lib) = DynLib::open(CStr::from_bytes_with_nul(b"libXrandr.so.2\0").unwrap()) {
            let get: Option<XRRGetMonitorsFn> =
                lib.symbol(CStr::from_bytes_with_nul(b"XRRGetMonitors\0").unwrap());
            let free: Option<XRRFreeMonitorsFn> =
                lib.symbol(CStr::from_bytes_with_nul(b"XRRFreeMonitors\0").unwrap());
            if let (Some(get), Some(free)) = (get, free) {
                for active in [1, 0] {
                    let mut count: c_int = 0;
                    let monitors = get(display, root, active, &mut count);
                    if monitors.is_null() {
                        continue;
                    }
                    let mut out = Vec::new();
                    if count > 0 {
                        let slice = std::slice::from_raw_parts(monitors, count as usize);
                        out.reserve(slice.len());
                        for m in slice {
                            if m.width > 0 && m.height > 0 {
                                out.push(XMonitor {
                                    x: m.x,
                                    y: m.y,
                                    width: m.width,
                                    height: m.height,
                                    primary: m.primary != 0,
                                });
                            }
                        }
                    }
                    free(monitors);
                    if !out.is_empty() {
                        return out;
                    }
                }
            }
        }
    }

    // Xinerama fallback (ordering matches the traditional Xinerama monitor
    // indices used by EWMH `_NET_WM_FULLSCREEN_MONITORS`).
    if let Some(lib) = DynLib::open(CStr::from_bytes_with_nul(b"libXinerama.so.1\0").unwrap()) {
        let query: Option<XineramaQueryScreensFn> =
            lib.symbol(CStr::from_bytes_with_nul(b"XineramaQueryScreens\0").unwrap());
        if let Some(query) = query {
            let mut count: c_int = 0;
            let screens = query(display, &mut count);
            if !screens.is_null() {
                let mut out = Vec::new();
                if count > 0 {
                    let slice = std::slice::from_raw_parts(screens, count as usize);
                    out.reserve(slice.len());
                    for (i, m) in slice.iter().enumerate() {
                        if m.width > 0 && m.height > 0 {
                            out.push(XMonitor {
                                x: m.x_org as c_int,
                                y: m.y_org as c_int,
                                width: m.width as c_int,
                                height: m.height as c_int,
                                primary: i == 0,
                            });
                        }
                    }
                }
                XFree(screens as *mut c_void);
                if !out.is_empty() {
                    return out;
                }
            }
        }
    }

    // Single-screen fallback.
    let width = XDisplayWidth(display, screen);
    let height = XDisplayHeight(display, screen);
    if width > 0 && height > 0 {
        vec![XMonitor {
            x: 0,
            y: 0,
            width,
            height,
            primary: true,
        }]
    } else {
        Vec::new()
    }
}

fn monitor_bounds_from_xmonitor(m: XMonitor) -> MonitorBounds {
    let full = DisplayRect {
        x: m.x,
        y: m.y,
        width: m.width.max(1) as usize,
        height: m.height.max(1) as usize,
    };
    MonitorBounds {
        full,
        work: full,
        primary: m.primary,
    }
}

/// Pick the monitor containing the window center, otherwise the largest
/// intersection, otherwise the nearest monitor (ties prefer primary).
fn select_monitor_for_rect(
    monitors: &[XMonitor],
    x: c_int,
    y: c_int,
    width: c_uint,
    height: c_uint,
) -> Option<(usize, XMonitor)> {
    if monitors.is_empty() {
        return None;
    }
    let cx = x as i64 + width as i64 / 2;
    let cy = y as i64 + height as i64 / 2;

    // Center containment (prefer the smaller containing monitor on overlap).
    let mut contained: Option<(usize, XMonitor, i64)> = None;
    for (i, m) in monitors.iter().copied().enumerate() {
        let left = m.x as i64;
        let top = m.y as i64;
        let right = left + m.width as i64;
        let bottom = top + m.height as i64;
        if cx >= left && cx < right && cy >= top && cy < bottom {
            let area = (m.width as i64) * (m.height as i64);
            if contained.map_or(true, |(_, _, best)| area < best) {
                contained = Some((i, m, area));
            }
        }
    }
    if let Some((i, m, _)) = contained {
        return Some((i, m));
    }

    // Largest intersection with the window rectangle.
    let mut best_intersection: Option<(usize, XMonitor, i64)> = None;
    for (i, m) in monitors.iter().copied().enumerate() {
        let ix0 = (x as i64).max(m.x as i64);
        let iy0 = (y as i64).max(m.y as i64);
        let ix1 = (x as i64 + width as i64).min(m.x as i64 + m.width as i64);
        let iy1 = (y as i64 + height as i64).min(m.y as i64 + m.height as i64);
        if ix1 > ix0 && iy1 > iy0 {
            let area = (ix1 - ix0) * (iy1 - iy0);
            let better = match best_intersection {
                None => true,
                Some((_, _, best)) => area > best,
            };
            if better {
                best_intersection = Some((i, m, area));
            }
        }
    }
    if let Some((i, m, _)) = best_intersection {
        return Some((i, m));
    }

    // Nearest monitor to the window center.
    let mut best_distance: Option<(usize, XMonitor, i64)> = None;
    for (i, m) in monitors.iter().copied().enumerate() {
        let left = m.x as i64;
        let top = m.y as i64;
        let right = left + m.width as i64;
        let bottom = top + m.height as i64;
        let dx = if cx < left {
            left - cx
        } else if cx >= right {
            cx - (right - 1)
        } else {
            0
        };
        let dy = if cy < top {
            top - cy
        } else if cy >= bottom {
            cy - (bottom - 1)
        } else {
            0
        };
        let distance = dx * dx + dy * dy;
        let better = match best_distance {
            None => true,
            Some((_, best_m, best_d)) => {
                distance < best_d || (distance == best_d && m.primary && !best_m.primary)
            }
        };
        if better {
            best_distance = Some((i, m, distance));
        }
    }
    best_distance.map(|(i, m, _)| (i, m))
}

/// True if a window property (format 32, type ATOM) contains `wanted`.
unsafe fn property_contains_atom(
    display: *mut Display,
    window: Window,
    property: Atom,
    wanted: Atom,
) -> bool {
    if property == 0 || wanted == 0 {
        return false;
    }
    let mut actual_type: Atom = 0;
    let mut actual_format: c_int = 0;
    let mut nitems: c_ulong = 0;
    let mut bytes_after: c_ulong = 0;
    let mut prop: *mut c_uchar = ptr::null_mut();
    let status = XGetWindowProperty(
        display,
        window,
        property,
        0,
        4096,
        0,
        XA_ATOM,
        &mut actual_type,
        &mut actual_format,
        &mut nitems,
        &mut bytes_after,
        &mut prop,
    );
    let mut found = false;
    if status == 0 && actual_format == 32 && !prop.is_null() && nitems > 0 {
        // For format 32 Xlib returns an array of C `long` elements.
        let items = prop as *const c_ulong;
        for i in 0..nitems as usize {
            if *items.add(i) == wanted {
                found = true;
                break;
            }
        }
    }
    if !prop.is_null() {
        XFree(prop as *mut c_void);
    }
    found
}

pub struct X11Window {
    display: *mut Display,
    window: Window,
    root: Window,
    screen: c_int,
    black: c_ulong,
    visual: *mut Visual,
    depth: c_uint,
    gc: *mut GC,
    wm_delete: Atom,
    wm_take_focus: Atom,
    net_wm_state: Atom,
    net_wm_state_fullscreen: Atom,
    net_wm_fullscreen_monitors: Atom,
    ewmh_fullscreen_supported: bool,
    ewmh_monitors_supported: bool,
    ewmh_fullscreen_active: bool,
    need_initial_focus: bool,
    ximage: *mut XImage,
    scaler: Scaler,
    scaled_buf: Vec<u32>,
    /// Current present target (client) dimensions; kept in sync with `XImage`.
    out_width: usize,
    out_height: usize,
    last_present_layout: Option<(usize, usize, usize, usize, PresentFit, ScalingFilter)>,
    window_mode: WindowMode,
    present_fit: PresentFit,
    scaling_filter: ScalingFilter,
    vsync: bool,
    present_profiling: bool,
    present_profile: PresentProfile,
    gpu: Option<VulkanPresenter>,
    windowed_geometry: Option<WindowGeometry>,
    last_windowed_geometry: Option<WindowGeometry>,
    fullscreen_monitor: Option<XMonitor>,
    fullscreen_monitor_index: Option<usize>,
    override_parent: Window,
    using_override_redirect: bool,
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
    primary_monitor_bounds().map(|m| (m.work.width, m.work.height))
}

/// Primary monitor bounds (XRandR/Xinerama enumeration with a single-screen
/// fallback).
pub fn primary_monitor_bounds() -> Option<MonitorBounds> {
    // SAFETY: Standard X11 display query with null checks; display is closed
    // before returning.
    unsafe {
        let display = XOpenDisplay(ptr::null());
        if display.is_null() {
            return None;
        }
        let screen = XDefaultScreen(display);
        let root = XRootWindow(display, screen);
        let monitors = query_monitors(display, root, screen);
        let chosen = monitors
            .iter()
            .copied()
            .find(|m| m.primary)
            .or_else(|| monitors.first().copied());
        let result = chosen.map(monitor_bounds_from_xmonitor);
        XCloseDisplay(display);
        result
    }
}

impl X11Window {
    pub fn open(config: WindowConfig) -> Result<Self, PlatformError> {
        let requested_mode = config.window_mode;
        let present_fit = config.present_fit;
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
                    | FOCUS_CHANGE_MASK
                    | PROPERTY_CHANGE_MASK,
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
            let wm_delete = XInternAtom(display, wm_delete_name.as_ptr(), 0);
            let wm_take_focus_name = CString::new("WM_TAKE_FOCUS").unwrap();
            let wm_take_focus = XInternAtom(display, wm_take_focus_name.as_ptr(), 0);
            let mut protocols = [wm_delete, wm_take_focus];
            XSetWMProtocols(display, window, protocols.as_mut_ptr(), 2);

            let net_wm_state = intern_atom(display, "_NET_WM_STATE");
            let net_wm_state_fullscreen = intern_atom(display, "_NET_WM_STATE_FULLSCREEN");
            let net_wm_fullscreen_monitors = intern_atom(display, "_NET_WM_FULLSCREEN_MONITORS");
            let net_supported = intern_atom(display, "_NET_SUPPORTED");
            let ewmh_fullscreen_supported = property_contains_atom(
                display,
                root,
                net_supported,
                net_wm_state_fullscreen,
            );
            let ewmh_monitors_supported = property_contains_atom(
                display,
                root,
                net_supported,
                net_wm_fullscreen_monitors,
            );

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

            let mut win = Self {
                display,
                window,
                root,
                screen,
                black,
                visual,
                depth,
                gc,
                wm_delete,
                wm_take_focus,
                net_wm_state,
                net_wm_state_fullscreen,
                net_wm_fullscreen_monitors,
                ewmh_fullscreen_supported,
                ewmh_monitors_supported,
                ewmh_fullscreen_active: false,
                need_initial_focus: true,
                ximage,
                scaler,
                scaled_buf,
                out_width,
                out_height,
                last_present_layout: None,
                window_mode: WindowMode::Windowed,
                present_fit,
                scaling_filter: ScalingFilter::Nearest,
                vsync: false,
                present_profiling: false,
                present_profile: PresentProfile::default(),
                gpu: None,
                windowed_geometry: None,
                last_windowed_geometry: None,
                fullscreen_monitor: None,
                fullscreen_monitor_index: None,
                override_parent: 0,
                using_override_redirect: false,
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
            };
            if requested_mode != WindowMode::Windowed {
                // Requested fullscreen at open: enter after the window exists.
                // WM state/geometry is still asynchronous; present reads the
                // live client size on each frame.
                win.set_window_mode(requested_mode)?;
            }
            win.init_gpu_present();
            Ok(win)
        }
    }

    /// Select hardware present once at window creation. A missing loader,
    /// driver, or compatible device leaves `gpu = None` and the existing X11
    /// `XPutImage` path handles every frame. `VUDU_PRESENT_BACKEND=software`
    /// disables GPU present.
    fn init_gpu_present(&mut self) {
        self.gpu = None;
        let width = self.out_width;
        let height = self.out_height;
        match gpu_present_preference() {
            GpuPresentPreference::Software => {}
            GpuPresentPreference::D3d11 => {
                eprintln!(
                    "vudu_platform: D3D11 present is Windows-only; using software present"
                );
            }
            GpuPresentPreference::Vulkan | GpuPresentPreference::Auto => {
                match VulkanPresenter::new_xlib(self.display, self.window, width, height) {
                    Some(presenter) => self.gpu = Some(presenter),
                    None => eprintln!(
                        "vudu_platform: Vulkan present unavailable; using software present"
                    ),
                }
            }
        }
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.set_vsync(self.vsync);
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
                    CONFIGURE_NOTIFY => {
                        self.handle_configure_notify(&ev.configure);
                    }
                    PROPERTY_NOTIFY => {
                        if ev.property.window == self.window
                            && ev.property.atom == self.net_wm_state
                        {
                            let fullscreen = self.ewmh_state_is_fullscreen();
                            self.handle_ewmh_fullscreen_state(fullscreen);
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

    pub fn window_mode(&self) -> WindowMode {
        self.window_mode
    }

    pub fn present_fit(&self) -> PresentFit {
        self.present_fit
    }

    pub fn client_size(&self) -> (usize, usize) {
        // SAFETY: `self.display`/`self.window` are valid while open.
        unsafe {
            let mut root_ret: Window = 0;
            let mut x: c_int = 0;
            let mut y: c_int = 0;
            let mut width: c_uint = 0;
            let mut height: c_uint = 0;
            let mut border: c_uint = 0;
            let mut depth: c_uint = 0;
            if XGetGeometry(
                self.display,
                self.window,
                &mut root_ret,
                &mut x,
                &mut y,
                &mut width,
                &mut height,
                &mut border,
                &mut depth,
            ) != 0
            {
                return (width.max(1) as usize, height.max(1) as usize);
            }
        }
        (self.out_width, self.out_height)
    }

    pub fn current_monitor_bounds(&self) -> Option<MonitorBounds> {
        if let Some(monitor) = self.fullscreen_monitor {
            return Some(monitor_bounds_from_xmonitor(monitor));
        }
        // SAFETY: `self.display`/`self.window` are valid while open.
        unsafe {
            let geom = self.root_geometry()?;
            let monitors = query_monitors(self.display, self.root, self.screen);
            select_monitor_for_rect(&monitors, geom.x, geom.y, geom.width, geom.height)
                .map(|(_, m)| monitor_bounds_from_xmonitor(m))
                .or_else(|| monitors.first().copied().map(monitor_bounds_from_xmonitor))
        }
    }

    pub fn windowed_client_area(&self) -> Option<(usize, usize)> {
        let bounds = self.current_monitor_bounds()?;
        if bounds.work.width == 0 || bounds.work.height == 0 {
            None
        } else {
            Some((bounds.work.width, bounds.work.height))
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
        if !self.open
            || self.window_mode != WindowMode::Windowed
            || self.using_override_redirect
        {
            return Ok(());
        }
        let Some(geom) = self.root_geometry() else {
            return Ok(());
        };
        // SAFETY: display/root/screen are valid while open; monitor geometry is
        // queried through the same XRandR/Xinerama path used for fullscreen.
        let monitors = unsafe { query_monitors(self.display, self.root, self.screen) };
        let Some((_, monitor)) =
            select_monitor_for_rect(&monitors, geom.x, geom.y, geom.width, geom.height)
                .or_else(|| monitors.first().copied().map(|m| (0, m)))
        else {
            return Ok(());
        };
        let width_i = width as c_int;
        let height_i = height as c_int;
        let x = monitor.x + (monitor.width - width_i).max(0) / 2;
        let y = monitor.y + (monitor.height - height_i).max(0) / 2;
        // SAFETY: `self.display`/`self.window` are valid while open.
        unsafe {
            XMoveResizeWindow(
                self.display,
                self.window,
                x,
                y,
                width as c_uint,
                height as c_uint,
            );
            XFlush(self.display);
        }
        Ok(())
    }

    pub fn set_window_mode(&mut self, mode: WindowMode) -> Result<(), PlatformError> {
        if !self.open {
            return Ok(());
        }
        match mode {
            WindowMode::Windowed => {
                if self.using_override_redirect {
                    self.exit_override_fullscreen();
                } else if self.ewmh_fullscreen_active
                    || self.window_mode == WindowMode::BorderlessFullscreen
                {
                    self.exit_ewmh_fullscreen();
                } else {
                    self.window_mode = WindowMode::Windowed;
                }
            }
            WindowMode::BorderlessFullscreen => {
                if self.window_mode == WindowMode::BorderlessFullscreen
                    && (self.using_override_redirect || self.ewmh_fullscreen_active)
                {
                    return Ok(());
                }
                self.enter_fullscreen();
            }
        }
        Ok(())
    }

    /// Current client origin in root coordinates plus client size.
    fn root_geometry(&self) -> Option<WindowGeometry> {
        // SAFETY: `self.display`/`self.window` are valid while open.
        unsafe {
            let mut x: c_int = 0;
            let mut y: c_int = 0;
            let mut child: Window = 0;
            if XTranslateCoordinates(
                self.display,
                self.window,
                self.root,
                0,
                0,
                &mut x,
                &mut y,
                &mut child,
            ) == 0
            {
                return None;
            }
            let mut root_ret: Window = 0;
            let mut gx: c_int = 0;
            let mut gy: c_int = 0;
            let mut width: c_uint = 0;
            let mut height: c_uint = 0;
            let mut border: c_uint = 0;
            let mut depth: c_uint = 0;
            if XGetGeometry(
                self.display,
                self.window,
                &mut root_ret,
                &mut gx,
                &mut gy,
                &mut width,
                &mut height,
                &mut border,
                &mut depth,
            ) == 0
            {
                return None;
            }
            Some(WindowGeometry {
                x,
                y,
                width: width.max(1),
                height: height.max(1),
            })
        }
    }

    fn ewmh_state_is_fullscreen(&self) -> bool {
        if !self.ewmh_fullscreen_supported {
            return false;
        }
        // SAFETY: `self.display`/`self.window` are valid while open.
        unsafe {
            property_contains_atom(
                self.display,
                self.window,
                self.net_wm_state,
                self.net_wm_state_fullscreen,
            )
        }
    }

    fn handle_configure_notify(&mut self, ev: &XConfigureEvent) {
        // EWMH state transitions are driven by PropertyNotify so a ConfigureNotify
        // that races ahead of the WM updating `_NET_WM_STATE` cannot undo our
        // pending fullscreen request.
        let mut target_resized = false;
        if ev.window == self.window && ev.width > 0 && ev.height > 0 {
            let new_w = ev.width as usize;
            let new_h = ev.height as usize;
            if new_w != self.out_width || new_h != self.out_height {
                self.recreate_target(new_w, new_h);
                target_resized = true;
            }
        }

        if self.window_mode == WindowMode::Windowed && !self.using_override_redirect {
            if let Some(geom) = self.root_geometry() {
                self.last_windowed_geometry = Some(geom);
            }
        } else if self.window_mode == WindowMode::BorderlessFullscreen
            && self.fullscreen_monitor.is_some()
        {
            self.refresh_fullscreen_monitor();
        }

        // Pointer confinement follows the resized X window. Release and
        // reacquire only when the target size changed while captured, and
        // clear held input if focus was lost during the transition.
        if self.mouse_captured {
            if !self.has_input_focus() {
                self.focused = false;
                self.clear_held_input();
                self.apply_pointer_grab(false);
            } else if target_resized {
                self.refresh_pointer_grab_for_resize();
            }
        }
    }

    /// Reallocate the XImage/scaled_buf target after a client resize. The old
    /// XImage is freed before its Rust buffer is dropped; the new image is
    /// created against the new buffer before either is installed.
    fn recreate_target(&mut self, width: usize, height: usize) -> bool {
        if width == 0 || height == 0 || width > 16384 || height > 16384 {
            return false;
        }
        let Some(total_px) = width.checked_mul(height) else {
            return false;
        };
        if total_px > 64 * 1024 * 1024 {
            return false;
        }
        if width == self.out_width
            && height == self.out_height
            && !self.ximage.is_null()
        {
            return true;
        }
        let Some(bytes_per_line) = width.checked_mul(4).and_then(|v| c_int::try_from(v).ok())
        else {
            return false;
        };

        let mut new_buf = vec![0u32; total_px];
        // SAFETY: All handles come from this live display; `new_buf` stays
        // allocated until the old image has been freed and the new image is
        // installed. `XCreateImage` only stores the data pointer.
        unsafe {
            let visual = XDefaultVisual(self.display, self.screen);
            let depth = XDefaultDepth(self.display, self.screen) as c_uint;
            let new_image = XCreateImage(
                self.display,
                visual,
                depth,
                Z_PIXMAP,
                0,
                new_buf.as_mut_ptr() as *mut c_char,
                width as c_uint,
                height as c_uint,
                32,
                bytes_per_line,
            );
            if new_image.is_null() {
                return false;
            }
            if !self.ximage.is_null() {
                XFree(self.ximage);
            }
            self.scaled_buf = new_buf;
            self.ximage = new_image;
            self.out_width = width;
            self.out_height = height;
            self.last_present_layout = None;
        }
        true
    }

    /// Re-query monitor geometry while fullscreen. If the monitor pinned at
    /// entry disappeared, fall back to the monitor under the window (or the
    /// primary/first remaining monitor), updating bounds and the override
    /// container or EWMH monitor pin.
    fn refresh_fullscreen_monitor(&mut self) {
        let Some(saved) = self.fullscreen_monitor else {
            return;
        };
        // SAFETY: display/root/screen are valid while open.
        let monitors = unsafe { query_monitors(self.display, self.root, self.screen) };
        if monitors.is_empty() {
            return;
        }
        if let Some((index, monitor)) = monitors.iter().copied().enumerate().find(|(_, m)| {
            m.x == saved.x && m.y == saved.y && m.width == saved.width && m.height == saved.height
        }) {
            if self.fullscreen_monitor_index != Some(index) {
                self.fullscreen_monitor_index = Some(index);
            }
            self.fullscreen_monitor = Some(monitor);
            return;
        }

        let geom = self.root_geometry();
        let chosen = geom
            .and_then(|g| {
                select_monitor_for_rect(&monitors, g.x, g.y, g.width, g.height)
            })
            .or_else(|| {
                monitors
                    .iter()
                    .copied()
                    .enumerate()
                    .find(|(_, m)| m.primary)
                    .map(|(i, m)| (i, m))
            })
            .or_else(|| monitors.first().copied().map(|m| (0, m)));
        let Some((index, monitor)) = chosen else {
            return;
        };
        self.fullscreen_monitor = Some(monitor);
        self.fullscreen_monitor_index = Some(index);
        if self.using_override_redirect && self.override_parent != 0 {
            // SAFETY: override_parent and self.window belong to this display.
            unsafe {
                XMoveResizeWindow(
                    self.display,
                    self.override_parent,
                    monitor.x,
                    monitor.y,
                    monitor.width.max(1) as c_uint,
                    monitor.height.max(1) as c_uint,
                );
                XMoveResizeWindow(
                    self.display,
                    self.window,
                    0,
                    0,
                    monitor.width.max(1) as c_uint,
                    monitor.height.max(1) as c_uint,
                );
                XFlush(self.display);
            }
        } else if self.ewmh_fullscreen_active && self.ewmh_monitors_supported {
            self.set_ewmh_fullscreen_monitors(index);
        }
    }

    fn handle_ewmh_fullscreen_state(&mut self, fullscreen: bool) {
        if fullscreen == self.ewmh_fullscreen_active {
            return;
        }
        if fullscreen {
            // A WM shortcut or startup request can enter fullscreen without
            // going through `enter_fullscreen`; preserve the last windowed
            // geometry so exit still has a restore target.
            if self.windowed_geometry.is_none() {
                self.windowed_geometry = self.last_windowed_geometry;
            }
            self.ewmh_fullscreen_active = true;
            self.window_mode = WindowMode::BorderlessFullscreen;
            self.using_override_redirect = false;
        } else {
            self.ewmh_fullscreen_active = false;
            self.window_mode = WindowMode::Windowed;
            self.fullscreen_monitor = None;
            self.fullscreen_monitor_index = None;
            self.windowed_geometry = None;
            self.using_override_redirect = false;
        }
    }

    fn enter_fullscreen(&mut self) {
        let Some(geom) = self.root_geometry() else {
            return;
        };
        let monitors = unsafe { query_monitors(self.display, self.root, self.screen) };
        let Some((index, monitor)) =
            select_monitor_for_rect(&monitors, geom.x, geom.y, geom.width, geom.height)
                .or_else(|| monitors.first().copied().map(|m| (0, m)))
        else {
            return;
        };
        self.windowed_geometry = Some(geom);
        self.last_windowed_geometry = Some(geom);
        self.fullscreen_monitor = Some(monitor);
        self.fullscreen_monitor_index = Some(index);
        if self.ewmh_fullscreen_supported {
            self.enter_ewmh_fullscreen(index);
        } else {
            self.enter_override_fullscreen(monitor);
        }
    }

    fn send_ewmh_state(&self, add: bool) {
        // SAFETY: `self.display`/`self.window` are valid while open. XSendEvent
        // takes a stack-owned XEvent and returns immediately.
        unsafe {
            let mut ev: XEvent = zeroed();
            ev.client.type_ = CLIENT_MESSAGE;
            ev.client.display = self.display;
            ev.client.window = self.window;
            ev.client.message_type = self.net_wm_state;
            ev.client.format = 32;
            ev.client.data = [
                if add {
                    NET_WM_STATE_ADD
                } else {
                    NET_WM_STATE_REMOVE
                },
                self.net_wm_state_fullscreen as c_long,
                0,
                SOURCE_APPLICATION,
                0,
            ];
            XSendEvent(
                self.display,
                self.root,
                0,
                SUBSTRUCTURE_REDIRECT_MASK | SUBSTRUCTURE_NOTIFY_MASK,
                &mut ev,
            );
            XFlush(self.display);
        }
    }

    fn set_ewmh_fullscreen_monitors(&self, monitor_index: usize) {
        // SAFETY: `self.display`/`self.window` are valid while open; property
        // data is an array of four C longs for format 32.
        unsafe {
            let values = [monitor_index as c_long; 4];
            XChangeProperty(
                self.display,
                self.window,
                self.net_wm_fullscreen_monitors,
                XA_CARDINAL,
                32,
                PROP_MODE_REPLACE,
                values.as_ptr() as *const c_uchar,
                values.len() as c_int,
            );
            let mut ev: XEvent = zeroed();
            ev.client.type_ = CLIENT_MESSAGE;
            ev.client.display = self.display;
            ev.client.window = self.window;
            ev.client.message_type = self.net_wm_fullscreen_monitors;
            ev.client.format = 32;
            ev.client.data = [
                monitor_index as c_long,
                monitor_index as c_long,
                monitor_index as c_long,
                monitor_index as c_long,
                SOURCE_APPLICATION,
            ];
            XSendEvent(
                self.display,
                self.root,
                0,
                SUBSTRUCTURE_REDIRECT_MASK | SUBSTRUCTURE_NOTIFY_MASK,
                &mut ev,
            );
            XFlush(self.display);
        }
    }

    fn enter_ewmh_fullscreen(&mut self, monitor_index: usize) {
        self.window_mode = WindowMode::BorderlessFullscreen;
        self.using_override_redirect = false;
        if self.ewmh_monitors_supported {
            self.set_ewmh_fullscreen_monitors(monitor_index);
        }
        self.ewmh_fullscreen_active = true;
        self.send_ewmh_state(true);
    }

    fn exit_ewmh_fullscreen(&mut self) {
        self.send_ewmh_state(false);
        // SAFETY: `self.display`/`self.window` are valid while open.
        unsafe {
            if self.net_wm_fullscreen_monitors != 0 {
                XDeleteProperty(
                    self.display,
                    self.window,
                    self.net_wm_fullscreen_monitors,
                );
            }
            if let Some(geom) = self.windowed_geometry {
                XMoveResizeWindow(
                    self.display,
                    self.window,
                    geom.x,
                    geom.y,
                    geom.width,
                    geom.height,
                );
            }
            XFlush(self.display);
        }
        self.ewmh_fullscreen_active = false;
        self.window_mode = WindowMode::Windowed;
        self.fullscreen_monitor = None;
        self.fullscreen_monitor_index = None;
        self.windowed_geometry = None;
        self.using_override_redirect = false;
        if self.focused || self.capture_requested {
            self.request_input_focus(CURRENT_TIME);
        }
        if self.mouse_captured {
            self.refresh_pointer_grab_for_resize();
        }
    }

    fn enter_override_fullscreen(&mut self, monitor: XMonitor) {
        let width = monitor.width.max(1) as c_uint;
        let height = monitor.height.max(1) as c_uint;
        // SAFETY: All XIDs and pointers come from this live display/window.
        unsafe {
            let mut attrs: XSetWindowAttributes = zeroed();
            attrs.background_pixel = self.black;
            attrs.override_redirect = 1;
            let parent = XCreateWindow(
                self.display,
                self.root,
                monitor.x,
                monitor.y,
                width,
                height,
                0,
                COPY_FROM_PARENT,
                INPUT_OUTPUT,
                ptr::null_mut(),
                CW_BACK_PIXEL | CW_OVERRIDE_REDIRECT,
                &mut attrs,
            );
            if parent == 0 {
                // Could not create the override-redirect container; stay
                // windowed rather than leaving the window in a half state.
                self.window_mode = WindowMode::Windowed;
                self.fullscreen_monitor = None;
                self.fullscreen_monitor_index = None;
                self.windowed_geometry = None;
                return;
            }
            self.override_parent = parent;
            XMapWindow(self.display, parent);
            XRaiseWindow(self.display, parent);
            XReparentWindow(self.display, self.window, parent, 0, 0);
            XMoveResizeWindow(self.display, self.window, 0, 0, width, height);
            XMapWindow(self.display, self.window);
            XRaiseWindow(self.display, self.window);
            XSync(self.display, 0);
        }
        self.using_override_redirect = true;
        self.ewmh_fullscreen_active = false;
        self.window_mode = WindowMode::BorderlessFullscreen;
        if self.focused || self.capture_requested {
            self.request_input_focus(CURRENT_TIME);
        }
        if self.mouse_captured {
            self.refresh_pointer_grab_for_resize();
        }
    }

    fn exit_override_fullscreen(&mut self) {
        let parent = self.override_parent;
        let geom = self.windowed_geometry;
        // SAFETY: `parent` and `self.window` belong to `self.display`.
        unsafe {
            XReparentWindow(
                self.display,
                self.window,
                self.root,
                geom.map_or(0, |g| g.x),
                geom.map_or(0, |g| g.y),
            );
            if let Some(geom) = geom {
                XMoveResizeWindow(
                    self.display,
                    self.window,
                    geom.x,
                    geom.y,
                    geom.width,
                    geom.height,
                );
            }
            XMapWindow(self.display, self.window);
            XRaiseWindow(self.display, self.window);
            if parent != 0 {
                XDestroyWindow(self.display, parent);
            }
            XSync(self.display, 0);
        }
        self.override_parent = 0;
        self.using_override_redirect = false;
        self.window_mode = WindowMode::Windowed;
        self.fullscreen_monitor = None;
        self.fullscreen_monitor_index = None;
        self.windowed_geometry = None;
        if self.focused || self.capture_requested {
            self.request_input_focus(CURRENT_TIME);
        }
        if self.mouse_captured {
            self.refresh_pointer_grab_for_resize();
        }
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

    fn clear_held_input(&mut self) {
        self.keys = KeyState::default();
        self.pressed_keys.clear();
        self.pressed_buttons.clear();
        self.suppressed_buttons.clear();
        self.raw_dx = 0.0;
        self.raw_dy = 0.0;
    }

    /// Refresh the active pointer grab after the client geometry changes
    /// (fullscreen entry/exit or resize). Unlike a focus-gain grab this keeps
    /// currently held buttons/raw state intact; only a real focus loss clears
    /// input in the caller.
    fn refresh_pointer_grab_for_resize(&mut self) {
        if !self.mouse_captured {
            return;
        }
        if !self.has_input_focus() {
            self.focused = false;
            self.clear_held_input();
            self.apply_pointer_grab(false);
            return;
        }
        // SAFETY: display/window/blank_cursor are valid while open.
        unsafe {
            XUngrabPointer(self.display, CURRENT_TIME);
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
                XFlush(self.display);
            } else {
                self.mouse_captured = false;
                self.pressed_buttons.clear();
                self.suppressed_buttons.clear();
                self.raw_dx = 0.0;
                self.raw_dy = 0.0;
                XUndefineCursor(self.display, self.window);
                XFlush(self.display);
            }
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
        // SAFETY: `self.display`/`self.root` are valid while the window is open;
        // XRandR is loaded dynamically and only queried for its current rate.
        unsafe {
            let lib = DynLib::open(CStr::from_bytes_with_nul(b"libXrandr.so.2\0").unwrap())?;
            let get: XRRGetScreenInfoFn =
                lib.symbol(CStr::from_bytes_with_nul(b"XRRGetScreenInfo\0").unwrap())?;
            let rate: XRRConfigCurrentRateFn =
                lib.symbol(CStr::from_bytes_with_nul(b"XRRConfigCurrentRate\0").unwrap())?;
            let free: XRRFreeScreenConfigInfoFn = lib
                .symbol(CStr::from_bytes_with_nul(b"XRRFreeScreenConfigInfo\0").unwrap())?;
            let config = get(self.display, self.root);
            if config.is_null() {
                return None;
            }
            let hz = rate(config);
            free(config);
            (hz > 0).then_some(hz as u32)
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
        if !self.open || width == 0 || height == 0 {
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
        // Preferred path: raw source frame straight to the Vulkan presenter,
        // which uploads the source image and scales/blits it into the
        // centered destination rectangle on the GPU.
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
        if self.ximage.is_null() {
            return;
        }
        // Full-target identity presentation: wrap the caller's source buffer
        // in a temporary XImage header and hand it straight to XPutImage,
        // skipping the full-frame copy into `scaled_buf`. XCreateImage only
        // stores the data pointer; we free just the header with XFree (never
        // XDestroyImage) so the caller's buffer remains owned by Rust. If the
        // temporary header cannot be allocated, fall through to the compose
        // path so presentation still succeeds.
        if identity {
            let bytes_per_line = match width.checked_mul(4).and_then(|v| c_int::try_from(v).ok()) {
                Some(v) => v,
                None => return,
            };
            let blit_start = self.present_profiling.then(Instant::now);
            let mut presented = false;
            // SAFETY: `self.display`/`self.visual`/`self.gc` stay valid for the
            // lifetime of the window; `pixels` outlives this call and is only
            // read during XPutImage. The temporary XImage owns no data and is
            // freed with XFree (header only).
            unsafe {
                let direct = XCreateImage(
                    self.display,
                    self.visual,
                    self.depth,
                    Z_PIXMAP,
                    0,
                    pixels.as_ptr() as *mut c_char,
                    width as c_uint,
                    height as c_uint,
                    32,
                    bytes_per_line,
                );
                if !direct.is_null() {
                    XPutImage(
                        self.display,
                        self.window,
                        self.gc,
                        direct,
                        0,
                        0,
                        0,
                        0,
                        self.out_width as c_uint,
                        self.out_height as c_uint,
                    );
                    XFlush(self.display);
                    XFree(direct);
                    presented = true;
                }
            }
            if presented {
                if let Some(start) = profile_start {
                    let now = Instant::now();
                    self.present_profile = PresentProfile {
                        total_ns: profile_elapsed_ns(start),
                        compose_ns: 0,
                        blit_ns: blit_start
                            .map(|b| {
                                now.saturating_duration_since(b)
                                    .as_nanos()
                                    .min(u64::MAX as u128)
                                    as u64
                            })
                            .unwrap_or(0),
                        path: PresentPath::Identity,
                    };
                }
                return;
            }
        }
        let compose_start = self.present_profiling.then(Instant::now);
        let layout = (
            width,
            height,
            self.out_width,
            self.out_height,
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
            && self.out_width == self.scaler.out_width()
            && self.out_height == self.scaler.out_height();
        if legacy_fast_path {
            if !self.scaler.scale_argb(pixels, &mut self.scaled_buf) {
                return;
            }
        } else if !compose_present_argb_filtered(
            pixels,
            width,
            height,
            &mut self.scaled_buf,
            self.out_width,
            self.out_height,
            self.present_fit,
            self.scaling_filter,
        ) {
            return;
        }
        let compose_ns = compose_start.map(profile_elapsed_ns).unwrap_or(0);
        let blit_start = self.present_profiling.then(Instant::now);

        // SAFETY: `self.ximage` points to `self.scaled_buf`; resize paths free
        // the old XImage before replacing `scaled_buf` and recreate the image.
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
                out_width as c_uint,
                out_height as c_uint,
            );
            XFlush(self.display);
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

impl Drop for X11Window {
    fn drop(&mut self) {
        // Destroy the Vulkan surface while the X11 display/window are still
        // valid; `VulkanPresenter::drop` calls vkDestroySurfaceKHR.
        self.gpu = None;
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
                if self.override_parent != 0 {
                    XDestroyWindow(self.display, self.override_parent);
                    self.override_parent = 0;
                }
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
