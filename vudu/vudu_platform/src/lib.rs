//! Platform boundary for Vudu Engine.
//!
//! All OS windowing, display blitting, and raw input handling is isolated behind
//! `DisplayWindow` so higher-level engine and game crates have zero OS leakage.

pub mod audio;
mod backend;
pub mod scaler;

pub use audio::music::MusicPlayer;
pub use audio::{AudioCallback, AudioDevice, AudioSpec, SampleFormat};
pub use scaler::AspectMode;

use std::fmt;

/// Directory containing the running executable, if the OS can resolve it.
/// Kept in the platform boundary so game/app code has no direct OS-path leakage.
pub fn executable_dir() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.parent().map(std::path::Path::to_path_buf)
}

/// Largest client area `(width, height)` that a standard Vudu window can occupy
/// on the primary display without extending past the usable work area (window
/// decoration is accounted for). Used by games to pick a native framebuffer
/// resolution without touching OS display APIs directly.
pub fn primary_window_client_area() -> Option<(usize, usize)> {
    backend::primary_window_client_area()
}

/// Configuration for opening a native Vudu display window.
#[derive(Debug, Clone)]
pub struct WindowConfig {
    pub title: String,
    /// Logical framebuffer width (e.g., 320).
    pub width: usize,
    /// Logical framebuffer height (e.g., 200).
    pub height: usize,
    /// Integer presentation scale factor (e.g., 2 -> 640x480 at 4:3, 3 -> 960x720 at 4:3).
    pub scale: usize,
    /// Presentation aspect ratio mode (defaults to 4:3 CRT aspect ratio correction).
    pub aspect_mode: AspectMode,
}

impl WindowConfig {
    pub fn new(title: impl Into<String>, width: usize, height: usize, scale: usize) -> Self {
        Self {
            title: title.into(),
            width,
            height,
            scale: scale.max(1),
            aspect_mode: AspectMode::Correct4x3,
        }
    }
}

/// OS-agnostic platform errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlatformError {
    InvalidDimensions,
    OpenDisplayFailed,
    CreateWindowFailed,
    UnsupportedBackend(&'static str),
    AudioInitFailed(&'static str),
}

impl fmt::Display for PlatformError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDimensions => write!(f, "invalid window dimensions"),
            Self::OpenDisplayFailed => write!(f, "failed to connect to native display server"),
            Self::CreateWindowFailed => write!(f, "failed to create native window"),
            Self::UnsupportedBackend(name) => write!(f, "platform backend '{}' not yet implemented", name),
            Self::AudioInitFailed(msg) => write!(f, "audio initialization failed: {}", msg),
        }
    }
}

impl std::error::Error for PlatformError {}

/// OS-agnostic discrete key-down event for menus, prompts, and UI shortcuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    Escape,
    Enter,
    Tab,
    Backspace,
    Delete,
    Pause,
    Space,
    Up,
    Down,
    Left,
    Right,
    Minus,
    Equals,
    Shift,
    Ctrl,
    Alt,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    Char(char),
}

/// OS-agnostic mouse button identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    X1,
    X2,
}

/// OS-agnostic live keyboard state polled from the platform window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KeyState {
    pub w: bool,
    pub a: bool,
    pub s: bool,
    pub d: bool,
    pub left: bool,
    pub right: bool,
    pub space: bool,
    pub e: bool,
    pub ctrl: bool,
    pub escape: bool,
}

/// Native OS display window with software 32-bit ARGB presentation.
pub struct DisplayWindow {
    inner: backend::NativeWindow,
}

impl DisplayWindow {
    /// Open a native display window using the active OS backend.
    pub fn open(config: WindowConfig) -> Result<Self, PlatformError> {
        if config.width == 0 || config.height == 0 || config.scale == 0 {
            return Err(PlatformError::InvalidDimensions);
        }
        let inner = backend::NativeWindow::open(config)?;
        Ok(Self { inner })
    }

    /// Poll pending OS events (close button, Escape key, etc.).
    pub fn poll_events(&mut self) {
        self.inner.poll_events();
    }

    /// Returns `true` while the window is still open.
    pub fn is_open(&self) -> bool {
        self.inner.is_open()
    }

    /// Returns `true` if the Escape key was pressed.
    pub fn escape_pressed(&self) -> bool {
        self.inner.escape_pressed()
    }

    /// Returns the current snapshot of held keys.
    pub fn keys(&self) -> KeyState {
        self.inner.keys()
    }

    /// Returns `true` if `key` is currently held down.
    pub fn is_key_down(&self, key: Key) -> bool {
        self.inner.is_key_down(key)
    }

    /// Drain discrete key-down events queued since the last call.
    pub fn take_key_events(&mut self) -> Vec<Key> {
        self.inner.take_key_events()
    }

    /// Enable or disable pointer capture (hides cursor, confines pointer, and collects
    /// unaccelerated raw mouse motion).
    pub fn set_mouse_capture(&mut self, captured: bool) {
        self.inner.set_mouse_capture(captured);
    }

    /// Returns `true` if the pointer is currently captured by this window.
    pub fn is_mouse_captured(&self) -> bool {
        self.inner.is_mouse_captured()
    }

    /// Return and reset accumulated unaccelerated raw mouse delta `(dx, dy)` since the last call.
    pub fn take_mouse_delta(&mut self) -> (f64, f64) {
        self.inner.take_mouse_delta()
    }

    /// Returns `true` if `button` is currently held down.
    pub fn is_mouse_button_down(&self, button: MouseButton) -> bool {
        self.inner.is_mouse_button_down(button)
    }

    /// Return and reset accumulated mouse wheel ticks (+up, -down) since the last call.
    pub fn take_mouse_wheel(&mut self) -> i32 {
        self.inner.take_mouse_wheel()
    }

    /// Returns `true` if the window currently has OS input focus.
    pub fn has_focus(&self) -> bool {
        self.inner.has_focus()
    }

    /// Present a 32-bit `0xAARRGGBB` framebuffer of size `width * height` to the window.
    pub fn present_argb(&mut self, pixels: &[u32], width: usize, height: usize) {
        self.inner.present_argb(pixels, width, height);
    }
}
