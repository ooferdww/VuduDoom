#[cfg(target_os = "linux")]
pub mod x11;
#[cfg(target_os = "linux")]
pub mod wayland;
#[cfg(target_os = "windows")]
pub mod win32;

use crate::{Key, KeyState, MouseButton, PlatformError, WindowConfig};

/// Largest client area that a standard window can occupy on the primary display.
pub fn primary_window_client_area() -> Option<(usize, usize)> {
    #[cfg(target_os = "linux")]
    {
        x11::primary_window_client_area()
    }
    #[cfg(target_os = "windows")]
    {
        win32::primary_window_client_area()
    }
}

/// Active native window backend for the current target OS.
#[cfg(target_os = "linux")]
pub enum NativeWindow {
    X11(x11::X11Window),
    #[allow(dead_code)]
    Wayland(wayland::WaylandWindow),
}

#[cfg(target_os = "windows")]
pub enum NativeWindow {
    Win32(win32::Win32Window),
}

impl NativeWindow {
    pub fn open(config: WindowConfig) -> Result<Self, PlatformError> {
        #[cfg(target_os = "linux")]
        {
            // Prefer native X11 for now; Wayland will be wired in when implemented.
            x11::X11Window::open(config).map(Self::X11)
        }
        #[cfg(target_os = "windows")]
        {
            win32::Win32Window::open(config).map(Self::Win32)
        }
    }

    pub fn poll_events(&mut self) {
        match self {
            #[cfg(target_os = "linux")]
            Self::X11(w) => w.poll_events(),
            #[cfg(target_os = "linux")]
            Self::Wayland(w) => w.poll_events(),
            #[cfg(target_os = "windows")]
            Self::Win32(w) => w.poll_events(),
        }
    }

    pub fn is_open(&self) -> bool {
        match self {
            #[cfg(target_os = "linux")]
            Self::X11(w) => w.is_open(),
            #[cfg(target_os = "linux")]
            Self::Wayland(w) => w.is_open(),
            #[cfg(target_os = "windows")]
            Self::Win32(w) => w.is_open(),
        }
    }

    pub fn escape_pressed(&self) -> bool {
        match self {
            #[cfg(target_os = "linux")]
            Self::X11(w) => w.escape_pressed(),
            #[cfg(target_os = "linux")]
            Self::Wayland(w) => w.escape_pressed(),
            #[cfg(target_os = "windows")]
            Self::Win32(w) => w.escape_pressed(),
        }
    }

    pub fn keys(&self) -> KeyState {
        match self {
            #[cfg(target_os = "linux")]
            Self::X11(w) => w.keys(),
            #[cfg(target_os = "linux")]
            Self::Wayland(w) => w.keys(),
            #[cfg(target_os = "windows")]
            Self::Win32(w) => w.keys(),
        }
    }

    pub fn is_key_down(&self, key: Key) -> bool {
        match self {
            #[cfg(target_os = "linux")]
            Self::X11(w) => w.is_key_down(key),
            #[cfg(target_os = "linux")]
            Self::Wayland(w) => w.is_key_down(key),
            #[cfg(target_os = "windows")]
            Self::Win32(w) => w.is_key_down(key),
        }
    }

    pub fn take_key_events(&mut self) -> Vec<Key> {
        match self {
            #[cfg(target_os = "linux")]
            Self::X11(w) => w.take_key_events(),
            #[cfg(target_os = "linux")]
            Self::Wayland(w) => w.take_key_events(),
            #[cfg(target_os = "windows")]
            Self::Win32(w) => w.take_key_events(),
        }
    }

    pub fn set_mouse_capture(&mut self, captured: bool) {
        match self {
            #[cfg(target_os = "linux")]
            Self::X11(w) => w.set_mouse_capture(captured),
            #[cfg(target_os = "linux")]
            Self::Wayland(w) => w.set_mouse_capture(captured),
            #[cfg(target_os = "windows")]
            Self::Win32(w) => w.set_mouse_capture(captured),
        }
    }

    pub fn is_mouse_captured(&self) -> bool {
        match self {
            #[cfg(target_os = "linux")]
            Self::X11(w) => w.is_mouse_captured(),
            #[cfg(target_os = "linux")]
            Self::Wayland(w) => w.is_mouse_captured(),
            #[cfg(target_os = "windows")]
            Self::Win32(w) => w.is_mouse_captured(),
        }
    }

    pub fn take_mouse_delta(&mut self) -> (f64, f64) {
        match self {
            #[cfg(target_os = "linux")]
            Self::X11(w) => w.take_mouse_delta(),
            #[cfg(target_os = "linux")]
            Self::Wayland(w) => w.take_mouse_delta(),
            #[cfg(target_os = "windows")]
            Self::Win32(w) => w.take_mouse_delta(),
        }
    }

    pub fn is_mouse_button_down(&self, button: MouseButton) -> bool {
        match self {
            #[cfg(target_os = "linux")]
            Self::X11(w) => w.is_mouse_button_down(button),
            #[cfg(target_os = "linux")]
            Self::Wayland(w) => w.is_mouse_button_down(button),
            #[cfg(target_os = "windows")]
            Self::Win32(w) => w.is_mouse_button_down(button),
        }
    }

    pub fn take_mouse_wheel(&mut self) -> i32 {
        match self {
            #[cfg(target_os = "linux")]
            Self::X11(w) => w.take_mouse_wheel(),
            #[cfg(target_os = "linux")]
            Self::Wayland(w) => w.take_mouse_wheel(),
            #[cfg(target_os = "windows")]
            Self::Win32(w) => w.take_mouse_wheel(),
        }
    }

    pub fn has_focus(&self) -> bool {
        match self {
            #[cfg(target_os = "linux")]
            Self::X11(w) => w.has_focus(),
            #[cfg(target_os = "linux")]
            Self::Wayland(w) => w.has_focus(),
            #[cfg(target_os = "windows")]
            Self::Win32(w) => w.has_focus(),
        }
    }

    pub fn present_argb(&mut self, pixels: &[u32], width: usize, height: usize) {
        match self {
            #[cfg(target_os = "linux")]
            Self::X11(w) => w.present_argb(pixels, width, height),
            #[cfg(target_os = "linux")]
            Self::Wayland(w) => w.present_argb(pixels, width, height),
            #[cfg(target_os = "windows")]
            Self::Win32(w) => w.present_argb(pixels, width, height),
        }
    }
}
