//! Native Linux Wayland backend (stub — ready for future native `wl_shm` / `xdg_shell` implementation).

use crate::{Key, KeyState, MouseButton, PlatformError, WindowConfig};

pub struct WaylandWindow;

/// Wayland does not expose a global display size to clients.
pub fn primary_window_client_area() -> Option<(usize, usize)> {
    None
}

impl WaylandWindow {
    #[allow(dead_code)]
    pub fn open(_config: WindowConfig) -> Result<Self, PlatformError> {
        Err(PlatformError::UnsupportedBackend("wayland"))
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
    /// Future: `zwp_pointer_constraints_v1` + `zwp_relative_pointer_manager_v1` (`dx_unaccel`/`dy_unaccel`).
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
