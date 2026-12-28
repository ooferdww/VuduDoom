//! Native Linux Wayland backend (stub — ready for future native `wl_shm` / `xdg_shell` implementation).

use crate::{
    Key, KeyState, MonitorBounds, MouseButton, PlatformError, PresentFit, PresentProfile,
    ScalingFilter, WindowConfig, WindowMode,
};

pub struct WaylandWindow;

/// Wayland does not expose a global display size to clients.
pub fn primary_window_client_area() -> Option<(usize, usize)> {
    None
}

/// Wayland does not expose global monitor bounds to clients.
pub fn primary_monitor_bounds() -> Option<MonitorBounds> {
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
        Err(PlatformError::UnsupportedBackend("wayland"))
    }
    pub fn set_window_mode(&mut self, _mode: WindowMode) -> Result<(), PlatformError> {
        Err(PlatformError::UnsupportedBackend("wayland"))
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
