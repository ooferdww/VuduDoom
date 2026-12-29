#[cfg(target_os = "windows")]
pub mod d3d11;
#[cfg(any(target_os = "windows", target_os = "linux"))]
pub mod vulkan;
#[cfg(any(target_os = "windows", target_os = "linux"))]
mod vulkan_shaders;
#[cfg(target_os = "linux")]
pub mod x11;
#[cfg(target_os = "linux")]
pub mod wayland;
#[cfg(target_os = "windows")]
pub mod win32;

use crate::{
    Key, KeyState, MonitorBounds, MouseButton, PlatformError, PresentFit, PresentProfile,
    ScalingFilter, WindowConfig, WindowMode,
};

/// Result of one hardware-present attempt, shared by D3D11 and Vulkan.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum GpuPresentResult {
    /// The frame was submitted/presented by the GPU backend.
    Presented,
    /// Transient issue (e.g. minimized/out-of-date); present this frame via the
    /// software path but retain the GPU presenter for later frames.
    Fallback,
    /// Unrecoverable device/swap-chain failure; retire the presenter and use
    /// the software path from now on.
    Failed,
}

/// Present backend preference from `VUDU_PRESENT_BACKEND` (default: auto).
/// `software` (or `off`/`0`) disables hardware acceleration explicitly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GpuPresentPreference {
    Auto,
    D3d11,
    Vulkan,
    Software,
}

fn parse_gpu_present_preference(value: &str) -> GpuPresentPreference {
    match value.trim().to_ascii_lowercase().as_str() {
        "d3d11" => GpuPresentPreference::D3d11,
        "vulkan" | "vk" => GpuPresentPreference::Vulkan,
        "software" | "off" | "0" | "gdi" | "x11" => GpuPresentPreference::Software,
        _ => GpuPresentPreference::Auto,
    }
}

pub(crate) fn gpu_present_preference() -> GpuPresentPreference {
    match std::env::var("VUDU_PRESENT_BACKEND") {
        Ok(value) => parse_gpu_present_preference(&value),
        Err(_) => GpuPresentPreference::Auto,
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_gpu_present_preference, GpuPresentPreference};

    #[test]
    fn present_backend_override_parsing() {
        assert_eq!(
            parse_gpu_present_preference("d3d11"),
            GpuPresentPreference::D3d11
        );
        assert_eq!(
            parse_gpu_present_preference(" VULKAN "),
            GpuPresentPreference::Vulkan
        );
        assert_eq!(
            parse_gpu_present_preference("vk"),
            GpuPresentPreference::Vulkan
        );
        assert_eq!(
            parse_gpu_present_preference("software"),
            GpuPresentPreference::Software
        );
        assert_eq!(
            parse_gpu_present_preference("off"),
            GpuPresentPreference::Software
        );
        assert_eq!(
            parse_gpu_present_preference("0"),
            GpuPresentPreference::Software
        );
        assert_eq!(
            parse_gpu_present_preference("auto"),
            GpuPresentPreference::Auto
        );
        assert_eq!(
            parse_gpu_present_preference("unknown"),
            GpuPresentPreference::Auto
        );
    }
}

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

/// Bounds of the primary display monitor.
pub fn primary_monitor_bounds() -> Option<MonitorBounds> {
    #[cfg(target_os = "linux")]
    {
        x11::primary_monitor_bounds()
    }
    #[cfg(target_os = "windows")]
    {
        win32::primary_monitor_bounds()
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

    pub fn window_mode(&self) -> WindowMode {
        match self {
            #[cfg(target_os = "linux")]
            Self::X11(w) => w.window_mode(),
            #[cfg(target_os = "linux")]
            Self::Wayland(w) => w.window_mode(),
            #[cfg(target_os = "windows")]
            Self::Win32(w) => w.window_mode(),
        }
    }

    pub fn present_fit(&self) -> PresentFit {
        match self {
            #[cfg(target_os = "linux")]
            Self::X11(w) => w.present_fit(),
            #[cfg(target_os = "linux")]
            Self::Wayland(w) => w.present_fit(),
            #[cfg(target_os = "windows")]
            Self::Win32(w) => w.present_fit(),
        }
    }

    pub fn client_size(&self) -> (usize, usize) {
        match self {
            #[cfg(target_os = "linux")]
            Self::X11(w) => w.client_size(),
            #[cfg(target_os = "linux")]
            Self::Wayland(w) => w.client_size(),
            #[cfg(target_os = "windows")]
            Self::Win32(w) => w.client_size(),
        }
    }

    pub fn current_monitor_bounds(&self) -> Option<MonitorBounds> {
        match self {
            #[cfg(target_os = "linux")]
            Self::X11(w) => w.current_monitor_bounds(),
            #[cfg(target_os = "linux")]
            Self::Wayland(w) => w.current_monitor_bounds(),
            #[cfg(target_os = "windows")]
            Self::Win32(w) => w.current_monitor_bounds(),
        }
    }

    pub fn windowed_client_area(&self) -> Option<(usize, usize)> {
        match self {
            #[cfg(target_os = "linux")]
            Self::X11(w) => w.windowed_client_area(),
            #[cfg(target_os = "linux")]
            Self::Wayland(w) => w.windowed_client_area(),
            #[cfg(target_os = "windows")]
            Self::Win32(w) => w.windowed_client_area(),
        }
    }

    pub fn resize_windowed_client(
        &mut self,
        width: usize,
        height: usize,
    ) -> Result<(), PlatformError> {
        match self {
            #[cfg(target_os = "linux")]
            Self::X11(w) => w.resize_windowed_client(width, height),
            #[cfg(target_os = "linux")]
            Self::Wayland(w) => w.resize_windowed_client(width, height),
            #[cfg(target_os = "windows")]
            Self::Win32(w) => w.resize_windowed_client(width, height),
        }
    }

    pub fn set_window_mode(&mut self, mode: WindowMode) -> Result<(), PlatformError> {
        match self {
            #[cfg(target_os = "linux")]
            Self::X11(w) => w.set_window_mode(mode),
            #[cfg(target_os = "linux")]
            Self::Wayland(w) => w.set_window_mode(mode),
            #[cfg(target_os = "windows")]
            Self::Win32(w) => w.set_window_mode(mode),
        }
    }

    pub fn set_vsync(&mut self, enabled: bool) {
        match self {
            #[cfg(target_os = "linux")]
            Self::X11(w) => w.set_vsync(enabled),
            #[cfg(target_os = "linux")]
            Self::Wayland(w) => w.set_vsync(enabled),
            #[cfg(target_os = "windows")]
            Self::Win32(w) => w.set_vsync(enabled),
        }
    }

    pub fn set_pixel_scaling(&mut self, filter: ScalingFilter) {
        match self {
            #[cfg(target_os = "linux")]
            Self::X11(w) => w.set_pixel_scaling(filter),
            #[cfg(target_os = "linux")]
            Self::Wayland(w) => w.set_pixel_scaling(filter),
            #[cfg(target_os = "windows")]
            Self::Win32(w) => w.set_pixel_scaling(filter),
        }
    }

    pub fn current_display_refresh_hz(&self) -> Option<u32> {
        match self {
            #[cfg(target_os = "linux")]
            Self::X11(w) => w.current_display_refresh_hz(),
            #[cfg(target_os = "linux")]
            Self::Wayland(w) => w.current_display_refresh_hz(),
            #[cfg(target_os = "windows")]
            Self::Win32(w) => w.current_display_refresh_hz(),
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

    pub fn set_present_profiling(&mut self, enabled: bool) {
        match self {
            #[cfg(target_os = "linux")]
            Self::X11(w) => w.set_present_profiling(enabled),
            #[cfg(target_os = "linux")]
            Self::Wayland(w) => w.set_present_profiling(enabled),
            #[cfg(target_os = "windows")]
            Self::Win32(w) => w.set_present_profiling(enabled),
        }
    }

    pub fn take_present_profile(&mut self) -> PresentProfile {
        match self {
            #[cfg(target_os = "linux")]
            Self::X11(w) => w.take_present_profile(),
            #[cfg(target_os = "linux")]
            Self::Wayland(w) => w.take_present_profile(),
            #[cfg(target_os = "windows")]
            Self::Win32(w) => w.take_present_profile(),
        }
    }

}
