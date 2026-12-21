//! Native Win32 D3D11/DXGI hardware presentation (raw COM FFI, no crates).
//!
//! The software renderer still writes the full `0x00RRGGBB` frame in system
//! memory. This presenter uploads that frame into the swap-chain back buffer
//! and presents it with DXGI's flip model, replacing the synchronous GDI
//! `StretchDIBits` path. Any device/swap-chain failure returns `Failed` so the
//! Win32 backend can fall back to GDI without panicking.

use std::ffi::c_void;
use std::mem::transmute_copy;
use std::ptr;

use super::GpuPresentResult;

type Hresult = i32;
type ComPtr = *mut c_void;
type Hwnd = *mut c_void;

const _S_OK: Hresult = 0;
const D3D_DRIVER_TYPE_HARDWARE: u32 = 1;
const D3D11_SDK_VERSION: u32 = 7;

const D3D_FEATURE_LEVEL_11_0: u32 = 0xb000;
const D3D_FEATURE_LEVEL_10_1: u32 = 0xa100;
const D3D_FEATURE_LEVEL_10_0: u32 = 0xa000;
const FEATURE_LEVELS: [u32; 3] = [
    D3D_FEATURE_LEVEL_11_0,
    D3D_FEATURE_LEVEL_10_1,
    D3D_FEATURE_LEVEL_10_0,
];

const DXGI_FORMAT_B8G8R8A8_UNORM: u32 = 87;
const DXGI_USAGE_RENDER_TARGET_OUTPUT: u32 = 0x20;
const DXGI_SWAP_EFFECT_DISCARD: u32 = 0;
const DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL: u32 = 3;
const DXGI_SWAP_EFFECT_FLIP_DISCARD: u32 = 4;
const SWAP_EFFECTS: [u32; 3] = [
    DXGI_SWAP_EFFECT_FLIP_DISCARD,
    DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_SWAP_EFFECT_DISCARD,
];

// COM vtable slots (verified against Windows SDK d3d11.h / dxgi.h):
// IUnknown::Release = 2;
// ID3D11DeviceContext::UpdateSubresource = 48;
// IDXGISwapChain::Present = 8, GetBuffer = 9, ResizeBuffers = 13.
const COM_RELEASE: usize = 2;
const SWAPCHAIN_PRESENT: usize = 8;
const SWAPCHAIN_GET_BUFFER: usize = 9;
const SWAPCHAIN_RESIZE_BUFFERS: usize = 13;
const CONTEXT_UPDATE_SUBRESOURCE: usize = 48;

#[repr(C)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const IID_ID3D11_TEXTURE2D: Guid = Guid {
    data1: 0x6f15_aaf2,
    data2: 0xd208,
    data3: 0x4e89,
    data4: [0x9a, 0xb4, 0x48, 0x95, 0x35, 0xd3, 0x4f, 0x9c],
};

#[repr(C)]
struct DxgiRational {
    numerator: u32,
    denominator: u32,
}

#[repr(C)]
struct DxgiModeDesc {
    width: u32,
    height: u32,
    refresh_rate: DxgiRational,
    format: u32,
    scanline_ordering: u32,
    scaling: u32,
}

#[repr(C)]
struct DxgiSampleDesc {
    count: u32,
    quality: u32,
}

#[repr(C)]
struct DxgiSwapChainDesc {
    buffer_desc: DxgiModeDesc,
    sample_desc: DxgiSampleDesc,
    buffer_usage: u32,
    buffer_count: u32,
    output_window: Hwnd,
    windowed: i32,
    swap_effect: u32,
    flags: u32,
}

#[link(name = "d3d11")]
extern "system" {
    fn D3D11CreateDeviceAndSwapChain(
        adapter: ComPtr,
        driver_type: u32,
        software: *mut c_void,
        flags: u32,
        feature_levels: *const u32,
        feature_levels_count: u32,
        sdk_version: u32,
        swap_chain_desc: *const DxgiSwapChainDesc,
        swap_chain: *mut ComPtr,
        device: *mut ComPtr,
        feature_level: *mut u32,
        immediate_context: *mut ComPtr,
    ) -> Hresult;
}

/// Read a COM method pointer from an object's vtable.
unsafe fn com_method<T: Copy>(object: ComPtr, index: usize) -> T {
    let vtable = *(object as *const *const *const c_void);
    transmute_copy(&*vtable.add(index))
}

unsafe fn com_release(object: ComPtr) {
    if !object.is_null() {
        let release: unsafe extern "system" fn(ComPtr) -> u32 = com_method(object, COM_RELEASE);
        release(object);
    }
}

unsafe fn swapchain_present(swapchain: ComPtr, sync_interval: u32, flags: u32) -> Hresult {
    let present: unsafe extern "system" fn(ComPtr, u32, u32) -> Hresult =
        com_method(swapchain, SWAPCHAIN_PRESENT);
    present(swapchain, sync_interval, flags)
}

unsafe fn swapchain_get_buffer(
    swapchain: ComPtr,
    buffer: u32,
    riid: *const Guid,
    surface: *mut ComPtr,
) -> Hresult {
    let get_buffer: unsafe extern "system" fn(ComPtr, u32, *const Guid, *mut ComPtr) -> Hresult =
        com_method(swapchain, SWAPCHAIN_GET_BUFFER);
    get_buffer(swapchain, buffer, riid, surface)
}

unsafe fn swapchain_resize_buffers(
    swapchain: ComPtr,
    buffer_count: u32,
    width: u32,
    height: u32,
    format: u32,
    flags: u32,
) -> Hresult {
    let resize: unsafe extern "system" fn(ComPtr, u32, u32, u32, u32, u32) -> Hresult =
        com_method(swapchain, SWAPCHAIN_RESIZE_BUFFERS);
    resize(swapchain, buffer_count, width, height, format, flags)
}

unsafe fn context_update_subresource(
    context: ComPtr,
    destination: ComPtr,
    subresource: u32,
    destination_box: *const c_void,
    source_data: *const c_void,
    source_row_pitch: u32,
    source_depth_pitch: u32,
) {
    let update: unsafe extern "system" fn(
        ComPtr,
        ComPtr,
        u32,
        *const c_void,
        *const c_void,
        u32,
        u32,
    ) = com_method(context, CONTEXT_UPDATE_SUBRESOURCE);
    update(
        context,
        destination,
        subresource,
        destination_box,
        source_data,
        source_row_pitch,
        source_depth_pitch,
    );
}

pub struct D3d11Presenter {
    device: ComPtr,
    context: ComPtr,
    swapchain: ComPtr,
    backbuffer: ComPtr,
    width: usize,
    height: usize,
}

impl D3d11Presenter {
    pub fn new(hwnd: Hwnd, width: usize, height: usize) -> Option<Self> {
        if hwnd.is_null() || width == 0 || height == 0 {
            return None;
        }
        let width_u32 = u32::try_from(width).ok()?;
        let height_u32 = u32::try_from(height).ok()?;
        if width_u32 > 16384 || height_u32 > 16384 {
            return None;
        }

        unsafe {
            for swap_effect in SWAP_EFFECTS {
                let desc = DxgiSwapChainDesc {
                    buffer_desc: DxgiModeDesc {
                        width: width_u32,
                        height: height_u32,
                        refresh_rate: DxgiRational {
                            numerator: 0,
                            denominator: 0,
                        },
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        scanline_ordering: 0,
                        scaling: 0,
                    },
                    sample_desc: DxgiSampleDesc {
                        count: 1,
                        quality: 0,
                    },
                    buffer_usage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    buffer_count: 2,
                    output_window: hwnd,
                    windowed: 1,
                    swap_effect,
                    flags: 0,
                };
                let mut swapchain: ComPtr = ptr::null_mut();
                let mut device: ComPtr = ptr::null_mut();
                let mut context: ComPtr = ptr::null_mut();
                let mut feature_level: u32 = 0;
                let hr = D3D11CreateDeviceAndSwapChain(
                    ptr::null_mut(),
                    D3D_DRIVER_TYPE_HARDWARE,
                    ptr::null_mut(),
                    0,
                    FEATURE_LEVELS.as_ptr(),
                    FEATURE_LEVELS.len() as u32,
                    D3D11_SDK_VERSION,
                    &desc,
                    &mut swapchain,
                    &mut device,
                    &mut feature_level,
                    &mut context,
                );
                if hr < 0 || swapchain.is_null() || device.is_null() || context.is_null() {
                    com_release(swapchain);
                    com_release(context);
                    com_release(device);
                    continue;
                }
                let mut backbuffer: ComPtr = ptr::null_mut();
                let get_hr =
                    swapchain_get_buffer(swapchain, 0, &IID_ID3D11_TEXTURE2D, &mut backbuffer);
                if get_hr < 0 || backbuffer.is_null() {
                    com_release(backbuffer);
                    com_release(swapchain);
                    com_release(context);
                    com_release(device);
                    continue;
                }
                return Some(Self {
                    device,
                    context,
                    swapchain,
                    backbuffer,
                    width,
                    height,
                });
            }
        }
        None
    }

    fn resize(&mut self, width: usize, height: usize) -> Result<(), GpuPresentResult> {
        if width == 0 || height == 0 || width > 16384 || height > 16384 {
            return Err(GpuPresentResult::Fallback);
        }
        if width == self.width && height == self.height && !self.backbuffer.is_null() {
            return Ok(());
        }
        let Ok(width_u32) = u32::try_from(width) else {
            return Err(GpuPresentResult::Fallback);
        };
        let Ok(height_u32) = u32::try_from(height) else {
            return Err(GpuPresentResult::Fallback);
        };
        unsafe {
            // The swap-chain back-buffer reference must be released before
            // ResizeBuffers, then reacquired for the new extent.
            com_release(self.backbuffer);
            self.backbuffer = ptr::null_mut();
            let hr = swapchain_resize_buffers(
                self.swapchain,
                0,
                width_u32,
                height_u32,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                0,
            );
            if hr < 0 {
                return Err(GpuPresentResult::Failed);
            }
            let mut backbuffer: ComPtr = ptr::null_mut();
            let get_hr = swapchain_get_buffer(
                self.swapchain,
                0,
                &IID_ID3D11_TEXTURE2D,
                &mut backbuffer,
            );
            if get_hr < 0 || backbuffer.is_null() {
                com_release(backbuffer);
                return Err(GpuPresentResult::Failed);
            }
            self.backbuffer = backbuffer;
            self.width = width;
            self.height = height;
        }
        Ok(())
    }

    /// Upload one tightly-packed `0x00RRGGBB` full-target frame and present.
    /// `Fallback` asks the caller to present through GDI for this frame while
    /// retaining the presenter; `Failed` retires it permanently.
    pub fn present(
        &mut self,
        pixels: &[u32],
        width: usize,
        height: usize,
    ) -> GpuPresentResult {
        if self.device.is_null()
            || self.context.is_null()
            || self.swapchain.is_null()
            || self.backbuffer.is_null()
        {
            return GpuPresentResult::Failed;
        }
        let Some(required) = width.checked_mul(height) else {
            return GpuPresentResult::Fallback;
        };
        if pixels.len() < required {
            return GpuPresentResult::Fallback;
        }
        if let Err(result) = self.resize(width, height) {
            return result;
        }
        let Some(row_pitch) = width.checked_mul(4).and_then(|v| u32::try_from(v).ok()) else {
            return GpuPresentResult::Fallback;
        };
        unsafe {
            // `0x00RRGGBB` u32 little-endian bytes are B,G,R,X, matching
            // DXGI_FORMAT_B8G8R8A8_UNORM directly (alpha is ignored on an
            // opaque HWND swap chain).
            context_update_subresource(
                self.context,
                self.backbuffer,
                0,
                ptr::null(),
                pixels.as_ptr() as *const c_void,
                row_pitch,
                0,
            );
            let hr = swapchain_present(self.swapchain, 0, 0);
            if hr >= 0 {
                GpuPresentResult::Presented
            } else {
                GpuPresentResult::Failed
            }
        }
    }
}

impl Drop for D3d11Presenter {
    fn drop(&mut self) {
        unsafe {
            com_release(self.backbuffer);
            com_release(self.swapchain);
            com_release(self.context);
            com_release(self.device);
        }
    }
}
