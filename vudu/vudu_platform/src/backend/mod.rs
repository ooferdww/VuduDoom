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

/// CPU copy strategy for the full-frame CPU -> GPU staging upload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StreamingCopyTier {
    Scalar,
    Sse2,
    Avx,
}

fn parse_streaming_copy_tier(raw: &str) -> Option<StreamingCopyTier> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "scalar" | "copy" | "memcpy" | "off" | "0" => Some(StreamingCopyTier::Scalar),
        "sse2" => Some(StreamingCopyTier::Sse2),
        "avx" | "avx1" => Some(StreamingCopyTier::Avx),
        "auto" | "max" => None,
        _ => None,
    }
}

fn streaming_copy_tier() -> StreamingCopyTier {
    static TIER: std::sync::OnceLock<StreamingCopyTier> = std::sync::OnceLock::new();
    *TIER.get_or_init(|| {
        #[cfg(target_arch = "x86_64")]
        let detected = if std::arch::is_x86_feature_detected!("avx") {
            StreamingCopyTier::Avx
        } else if std::arch::is_x86_feature_detected!("sse2") {
            StreamingCopyTier::Sse2
        } else {
            StreamingCopyTier::Scalar
        };
        #[cfg(not(target_arch = "x86_64"))]
        let detected = StreamingCopyTier::Scalar;

        // Optional benchmark override (same boundary-local style as
        // `VUDU_PRESENT_BACKEND`); unsupported tiers fall back cleanly.
        let forced = std::env::var("VUDU_PRESENT_COPY")
            .ok()
            .and_then(|v| parse_streaming_copy_tier(&v));
        match forced {
            Some(StreamingCopyTier::Avx) if cfg!(target_arch = "x86_64") => {
                #[cfg(target_arch = "x86_64")]
                {
                    if std::arch::is_x86_feature_detected!("avx") {
                        return StreamingCopyTier::Avx;
                    }
                }
                detected
            }
            Some(StreamingCopyTier::Sse2) if cfg!(target_arch = "x86_64") => {
                #[cfg(target_arch = "x86_64")]
                {
                    if std::arch::is_x86_feature_detected!("sse2") {
                        return StreamingCopyTier::Sse2;
                    }
                }
                StreamingCopyTier::Scalar
            }
            Some(tier) => tier,
            None => detected,
        }
    })
}

/// Copy one contiguous `u32` pixel span into a mapped staging destination.
/// Sse2/Avx use non-temporal streaming stores (`movntdq` / `vmovntdq`) for
/// the destination-aligned body followed by `sfence`; prefixes and remainders
/// use ordinary byte copies.
///
/// # Safety
/// `dst` must be valid for `src.len() * 4` writable bytes (any alignment) and
/// must not overlap `src`.
pub(crate) unsafe fn copy_pixels_streaming(src: &[u32], dst: *mut u8) {
    if src.is_empty() {
        return;
    }
    let len = src.len() * 4;
    let src_ptr = src.as_ptr() as *const u8;
    if len > isize::MAX as usize {
        std::ptr::copy_nonoverlapping(src_ptr, dst, len);
        return;
    }
    match streaming_copy_tier() {
        StreamingCopyTier::Scalar => {
            std::ptr::copy_nonoverlapping(src_ptr, dst, len);
        }
        #[cfg(target_arch = "x86_64")]
        StreamingCopyTier::Sse2 => stream_copy_sse2(src_ptr, dst, len),
        #[cfg(target_arch = "x86_64")]
        StreamingCopyTier::Avx => stream_copy_avx(src_ptr, dst, len),
        #[cfg(not(target_arch = "x86_64"))]
        _ => std::ptr::copy_nonoverlapping(src_ptr, dst, len),
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
unsafe fn stream_copy_sse2(src: *const u8, dst: *mut u8, len: usize) {
    use std::arch::x86_64::*;
    let align = 16usize;
    let misalign = (dst as usize) & (align - 1);
    let prefix = if misalign == 0 {
        0
    } else {
        (align - misalign).min(len)
    };
    let mut s = src;
    let mut d = dst;
    let mut rem = len;
    if prefix > 0 {
        std::ptr::copy_nonoverlapping(s, d, prefix);
        s = s.add(prefix);
        d = d.add(prefix);
        rem -= prefix;
    }
    let mut streamed = false;
    while rem >= 64 {
        let a0 = _mm_loadu_si128(s as *const __m128i);
        let a1 = _mm_loadu_si128(s.add(16) as *const __m128i);
        let a2 = _mm_loadu_si128(s.add(32) as *const __m128i);
        let a3 = _mm_loadu_si128(s.add(48) as *const __m128i);
        _mm_stream_si128(d as *mut __m128i, a0);
        _mm_stream_si128(d.add(16) as *mut __m128i, a1);
        _mm_stream_si128(d.add(32) as *mut __m128i, a2);
        _mm_stream_si128(d.add(48) as *mut __m128i, a3);
        s = s.add(64);
        d = d.add(64);
        rem -= 64;
        streamed = true;
    }
    while rem >= 16 {
        let a = _mm_loadu_si128(s as *const __m128i);
        _mm_stream_si128(d as *mut __m128i, a);
        s = s.add(16);
        d = d.add(16);
        rem -= 16;
        streamed = true;
    }
    if rem > 0 {
        std::ptr::copy_nonoverlapping(s, d, rem);
    }
    if streamed {
        _mm_sfence();
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx")]
unsafe fn stream_copy_avx(src: *const u8, dst: *mut u8, len: usize) {
    use std::arch::x86_64::*;
    let align = 32usize;
    let misalign = (dst as usize) & (align - 1);
    let prefix = if misalign == 0 {
        0
    } else {
        (align - misalign).min(len)
    };
    let mut s = src;
    let mut d = dst;
    let mut rem = len;
    if prefix > 0 {
        std::ptr::copy_nonoverlapping(s, d, prefix);
        s = s.add(prefix);
        d = d.add(prefix);
        rem -= prefix;
    }
    let mut streamed = false;
    while rem >= 128 {
        let a0 = _mm256_loadu_si256(s as *const __m256i);
        let a1 = _mm256_loadu_si256(s.add(32) as *const __m256i);
        let a2 = _mm256_loadu_si256(s.add(64) as *const __m256i);
        let a3 = _mm256_loadu_si256(s.add(96) as *const __m256i);
        _mm256_stream_si256(d as *mut __m256i, a0);
        _mm256_stream_si256(d.add(32) as *mut __m256i, a1);
        _mm256_stream_si256(d.add(64) as *mut __m256i, a2);
        _mm256_stream_si256(d.add(96) as *mut __m256i, a3);
        s = s.add(128);
        d = d.add(128);
        rem -= 128;
        streamed = true;
    }
    while rem >= 32 {
        let a = _mm256_loadu_si256(s as *const __m256i);
        _mm256_stream_si256(d as *mut __m256i, a);
        s = s.add(32);
        d = d.add(32);
        rem -= 32;
        streamed = true;
    }
    if rem > 0 {
        std::ptr::copy_nonoverlapping(s, d, rem);
    }
    if streamed {
        _mm_sfence();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        parse_gpu_present_preference, parse_streaming_copy_tier, GpuPresentPreference,
        StreamingCopyTier,
    };

    #[test]
    fn streaming_copy_tier_parses_overrides() {
        assert_eq!(
            parse_streaming_copy_tier("scalar"),
            Some(StreamingCopyTier::Scalar)
        );
        assert_eq!(
            parse_streaming_copy_tier(" SSE2 "),
            Some(StreamingCopyTier::Sse2)
        );
        assert_eq!(
            parse_streaming_copy_tier("avx"),
            Some(StreamingCopyTier::Avx)
        );
        assert_eq!(parse_streaming_copy_tier("auto"), None);
        assert_eq!(parse_streaming_copy_tier("bogus"), None);
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn streaming_copy_tiers_match_bytewise() {
        use super::{stream_copy_avx, stream_copy_sse2};
        let lengths = [
            0usize, 1, 3, 4, 15, 16, 17, 31, 32, 33, 63, 64, 65, 127, 128, 129, 1920, 7697,
        ];
        let src: Vec<u8> = (0..8000usize)
            .map(|i| (i.wrapping_mul(37) ^ (i >> 3)) as u8)
            .collect();
        let mut check = |name: &str, f: unsafe fn(*const u8, *mut u8, usize)| {
            for &len in &lengths {
                for dst_off in [0usize, 1, 7, 15, 16, 17, 31, 32, 33] {
                    let mut dst = vec![0xA5u8; dst_off + len + 32];
                    let dst_ptr = unsafe { dst.as_mut_ptr().add(dst_off) };
                    unsafe {
                        f(src.as_ptr(), dst_ptr, len);
                    }
                    assert_eq!(
                        &dst[dst_off..dst_off + len],
                        &src[..len],
                        "{name} len={len} off={dst_off}"
                    );
                    assert!(
                        dst[..dst_off].iter().all(|&b| b == 0xA5),
                        "{name} prefix clobber len={len} off={dst_off}"
                    );
                    assert!(
                        dst[dst_off + len..].iter().all(|&b| b == 0xA5),
                        "{name} suffix clobber len={len} off={dst_off}"
                    );
                }
            }
        };
        check("scalar", |s, d, n| unsafe {
            std::ptr::copy_nonoverlapping(s, d, n);
        });
        if std::arch::is_x86_feature_detected!("sse2") {
            check("sse2", stream_copy_sse2);
        }
        if std::arch::is_x86_feature_detected!("avx") {
            check("avx", stream_copy_avx);
        }
    }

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
