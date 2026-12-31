//! Native Win32 D3D11/DXGI hardware presentation (raw COM FFI, no crates).
//!
//! The software renderer still writes the full `0x00RRGGBB` frame in system
//! memory. This presenter uploads the raw source frame into a source texture
//! and draws a fullscreen triangle into the swap-chain back buffer through
//! nearest-neighbour or SDL-style pixel-art (`SMOOTH`) shaders, scaling into
//! the centered `Contain` destination rectangle with black bars. It replaces
//! both the CPU compose copy and the synchronous GDI `StretchDIBits` path.
//! Any device/swap-chain failure returns `Failed` so the Win32 backend can
//! fall back to GDI without panicking.

use std::ffi::{c_char, c_void};
use std::mem::{size_of, transmute_copy};
use std::ptr;

use super::GpuPresentResult;
use crate::present::{present_rect, PresentFit, ScalingFilter};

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
const DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING: u32 = 0x800;
const DXGI_PRESENT_ALLOW_TEARING: u32 = 0x200;
const DXGI_FEATURE_PRESENT_ALLOW_TEARING: u32 = 0;
const SWAP_EFFECTS: [u32; 3] = [
    DXGI_SWAP_EFFECT_FLIP_DISCARD,
    DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_SWAP_EFFECT_DISCARD,
];

const D3D11_BIND_SHADER_RESOURCE: u32 = 0x8;
const D3D11_BIND_CONSTANT_BUFFER: u32 = 0x4;
const D3D11_USAGE_DEFAULT: u32 = 0;
const D3D11_USAGE_DYNAMIC: u32 = 2;
const D3D11_CPU_ACCESS_WRITE: u32 = 0x10000;
const D3D11_MAP_WRITE_DISCARD: u32 = 4;
const D3D11_FILTER_MIN_MAG_MIP_POINT: u32 = 0;
const D3D11_FILTER_MIN_MAG_MIP_LINEAR: u32 = 0x15;
const D3D11_TEXTURE_ADDRESS_CLAMP: u32 = 3;
const D3D11_COMPARISON_NEVER: u32 = 1;
const D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST: u32 = 4;

// COM vtable slots (verified against Windows SDK d3d11.h / dxgi.h / dxgi1_5.h):
// IUnknown::Release = 2;
// ID3D11Device::CreateBuffer = 3, CreateTexture2D = 5,
//   CreateShaderResourceView = 7, CreateRenderTargetView = 9,
//   CreateVertexShader = 12, CreatePixelShader = 15, CreateSamplerState = 23;
// ID3D11DeviceContext::VSSetConstantBuffers = 7, PSSetShaderResources = 8,
//   PSSetShader = 9, PSSetSamplers = 10, VSSetShader = 11, Draw = 13,
//   Map = 14, Unmap = 15, PSSetConstantBuffers = 16, IASetInputLayout = 17,
//   IASetPrimitiveTopology = 24, OMSetRenderTargets = 33, RSSetViewports = 44,
//   UpdateSubresource = 48, ClearRenderTargetView = 50;
// IDXGISwapChain::Present = 8, GetBuffer = 9, ResizeBuffers = 13;
// IDXGIFactory5::CheckFeatureSupport = 28.
const COM_RELEASE: usize = 2;
const DEVICE_CREATE_BUFFER: usize = 3;
const DEVICE_CREATE_TEXTURE2D: usize = 5;
const DEVICE_CREATE_SRV: usize = 7;
const DEVICE_CREATE_RTV: usize = 9;
const DEVICE_CREATE_VERTEX_SHADER: usize = 12;
const DEVICE_CREATE_PIXEL_SHADER: usize = 15;
const DEVICE_CREATE_SAMPLER: usize = 23;
const CONTEXT_PS_SET_SHADER_RESOURCES: usize = 8;
const CONTEXT_PS_SET_SHADER: usize = 9;
const CONTEXT_PS_SET_SAMPLERS: usize = 10;
const CONTEXT_VS_SET_SHADER: usize = 11;
const CONTEXT_DRAW: usize = 13;
const CONTEXT_MAP: usize = 14;
const CONTEXT_UNMAP: usize = 15;
const CONTEXT_PS_SET_CONSTANT_BUFFERS: usize = 16;
const CONTEXT_IA_SET_INPUT_LAYOUT: usize = 17;
const CONTEXT_IA_SET_PRIMITIVE_TOPOLOGY: usize = 24;
const CONTEXT_OM_SET_RENDER_TARGETS: usize = 33;
const CONTEXT_RS_SET_VIEWPORTS: usize = 44;
const CONTEXT_UPDATE_SUBRESOURCE: usize = 48;
const CONTEXT_CLEAR_RENDER_TARGET_VIEW: usize = 50;
const SWAPCHAIN_PRESENT: usize = 8;
const SWAPCHAIN_GET_BUFFER: usize = 9;
const SWAPCHAIN_RESIZE_BUFFERS: usize = 13;
const FACTORY5_CHECK_FEATURE_SUPPORT: usize = 28;

// ID3DBlob::GetBufferPointer = 3, GetBufferSize = 4 (Release = 2).
const BLOB_GET_BUFFER_POINTER: usize = 3;
const BLOB_GET_BUFFER_SIZE: usize = 4;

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

// DEFINE_GUID(IID_IDXGIFactory5, 0x7632e1f5, 0xee65, 0x4dca, 0x87, 0xfd, 0x84, 0xcd, 0x75, 0xf8, 0x83, 0x8d)
const IID_IDXGIFACTORY5: Guid = Guid {
    data1: 0x7632_e1f5,
    data2: 0xee65,
    data3: 0x4dca,
    data4: [0x87, 0xfd, 0x84, 0xcd, 0x75, 0xf8, 0x83, 0x8d],
};

#[repr(C)]
struct D3d11MappedSubresource {
    p_data: *mut c_void,
    row_pitch: u32,
    depth_pitch: u32,
}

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

#[repr(C)]
struct D3d11Texture2dDesc {
    width: u32,
    height: u32,
    mip_levels: u32,
    array_size: u32,
    format: u32,
    sample_desc: DxgiSampleDesc,
    usage: u32,
    bind_flags: u32,
    cpu_access_flags: u32,
    misc_flags: u32,
}

#[repr(C)]
struct D3d11BufferDesc {
    byte_width: u32,
    usage: u32,
    bind_flags: u32,
    cpu_access_flags: u32,
    misc_flags: u32,
    structure_byte_stride: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3d11SamplerDesc {
    filter: u32,
    address_u: u32,
    address_v: u32,
    address_w: u32,
    mip_lod_bias: f32,
    max_anisotropy: u32,
    comparison_func: u32,
    border_color: [f32; 4],
    min_lod: f32,
    max_lod: f32,
}

#[repr(C)]
struct D3d11Viewport {
    top_left_x: f32,
    top_left_y: f32,
    width: f32,
    height: f32,
    min_depth: f32,
    max_depth: f32,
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

#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryA(name: *const c_char) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
    fn FreeLibrary(module: *mut c_void) -> i32;
}

type FnD3dCompile = unsafe extern "system" fn(
    src_data: *const c_void,
    src_data_size: usize,
    source_name: *const c_char,
    defines: *const c_void,
    include: *mut c_void,
    entrypoint: *const c_char,
    target: *const c_char,
    flags1: u32,
    flags2: u32,
    code: *mut ComPtr,
    error_messages: *mut ComPtr,
) -> Hresult;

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

unsafe fn context_map(
    context: ComPtr,
    resource: ComPtr,
    subresource: u32,
    map_type: u32,
    map_flags: u32,
    mapped: *mut D3d11MappedSubresource,
) -> Hresult {
    let map: unsafe extern "system" fn(
        ComPtr,
        ComPtr,
        u32,
        u32,
        u32,
        *mut D3d11MappedSubresource,
    ) -> Hresult = com_method(context, CONTEXT_MAP);
    map(context, resource, subresource, map_type, map_flags, mapped)
}

unsafe fn context_unmap(context: ComPtr, resource: ComPtr, subresource: u32) {
    let unmap: unsafe extern "system" fn(ComPtr, ComPtr, u32) =
        com_method(context, CONTEXT_UNMAP);
    unmap(context, resource, subresource);
}

/// Query DXGI 1.5 for windowed flip-model tearing (`DXGI_PRESENT_ALLOW_TEARING`).
/// Returns `false` safely on older Windows / missing `dxgi.dll` or `IDXGIFactory5`.
unsafe fn query_allow_tearing() -> bool {
    let library = LoadLibraryA(b"dxgi.dll\0".as_ptr() as *const c_char);
    if library.is_null() {
        return false;
    }
    let supported = (|| -> bool {
        let proc = GetProcAddress(library, b"CreateDXGIFactory1\0".as_ptr() as *const c_char);
        if proc.is_null() {
            return false;
        }
        let create_factory1: unsafe extern "system" fn(*const Guid, *mut ComPtr) -> Hresult =
            transmute_copy(&proc);
        let mut factory5: ComPtr = ptr::null_mut();
        if create_factory1(&IID_IDXGIFACTORY5, &mut factory5) < 0 || factory5.is_null() {
            com_release(factory5);
            return false;
        }
        let check: unsafe extern "system" fn(ComPtr, u32, *mut c_void, u32) -> Hresult =
            com_method(factory5, FACTORY5_CHECK_FEATURE_SUPPORT);
        let mut allow_tearing: u32 = 0;
        let hr = check(
            factory5,
            DXGI_FEATURE_PRESENT_ALLOW_TEARING,
            (&mut allow_tearing as *mut u32) as *mut c_void,
            size_of::<u32>() as u32,
        );
        com_release(factory5);
        hr >= 0 && allow_tearing != 0
    })();
    FreeLibrary(library);
    supported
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

unsafe fn device_create_texture2d(
    device: ComPtr,
    desc: *const D3d11Texture2dDesc,
    initial_data: *const c_void,
    texture: *mut ComPtr,
) -> Hresult {
    let create: unsafe extern "system" fn(
        ComPtr,
        *const D3d11Texture2dDesc,
        *const c_void,
        *mut ComPtr,
    ) -> Hresult = com_method(device, DEVICE_CREATE_TEXTURE2D);
    create(device, desc, initial_data, texture)
}

unsafe fn device_create_srv(
    device: ComPtr,
    resource: ComPtr,
    desc: *const c_void,
    srv: *mut ComPtr,
) -> Hresult {
    let create: unsafe extern "system" fn(
        ComPtr,
        ComPtr,
        *const c_void,
        *mut ComPtr,
    ) -> Hresult = com_method(device, DEVICE_CREATE_SRV);
    create(device, resource, desc, srv)
}

unsafe fn device_create_rtv(
    device: ComPtr,
    resource: ComPtr,
    desc: *const c_void,
    rtv: *mut ComPtr,
) -> Hresult {
    let create: unsafe extern "system" fn(
        ComPtr,
        ComPtr,
        *const c_void,
        *mut ComPtr,
    ) -> Hresult = com_method(device, DEVICE_CREATE_RTV);
    create(device, resource, desc, rtv)
}

unsafe fn device_create_vertex_shader(
    device: ComPtr,
    bytecode: *const c_void,
    bytecode_len: usize,
    class_linkage: *mut c_void,
    shader: *mut ComPtr,
) -> Hresult {
    let create: unsafe extern "system" fn(
        ComPtr,
        *const c_void,
        usize,
        *mut c_void,
        *mut ComPtr,
    ) -> Hresult = com_method(device, DEVICE_CREATE_VERTEX_SHADER);
    create(device, bytecode, bytecode_len, class_linkage, shader)
}

unsafe fn device_create_pixel_shader(
    device: ComPtr,
    bytecode: *const c_void,
    bytecode_len: usize,
    class_linkage: *mut c_void,
    shader: *mut ComPtr,
) -> Hresult {
    let create: unsafe extern "system" fn(
        ComPtr,
        *const c_void,
        usize,
        *mut c_void,
        *mut ComPtr,
    ) -> Hresult = com_method(device, DEVICE_CREATE_PIXEL_SHADER);
    create(device, bytecode, bytecode_len, class_linkage, shader)
}

unsafe fn device_create_sampler(
    device: ComPtr,
    desc: *const D3d11SamplerDesc,
    sampler: *mut ComPtr,
) -> Hresult {
    let create: unsafe extern "system" fn(
        ComPtr,
        *const D3d11SamplerDesc,
        *mut ComPtr,
    ) -> Hresult = com_method(device, DEVICE_CREATE_SAMPLER);
    create(device, desc, sampler)
}

unsafe fn device_create_buffer(
    device: ComPtr,
    desc: *const D3d11BufferDesc,
    initial_data: *const c_void,
    buffer: *mut ComPtr,
) -> Hresult {
    let create: unsafe extern "system" fn(
        ComPtr,
        *const D3d11BufferDesc,
        *const c_void,
        *mut ComPtr,
    ) -> Hresult = com_method(device, DEVICE_CREATE_BUFFER);
    create(device, desc, initial_data, buffer)
}

unsafe fn context_ps_set_shader_resources(
    context: ComPtr,
    start_slot: u32,
    count: u32,
    views: *const ComPtr,
) {
    let set: unsafe extern "system" fn(ComPtr, u32, u32, *const ComPtr) =
        com_method(context, CONTEXT_PS_SET_SHADER_RESOURCES);
    set(context, start_slot, count, views);
}

unsafe fn context_ps_set_shader(context: ComPtr, shader: ComPtr) {
    let set: unsafe extern "system" fn(ComPtr, ComPtr, *const c_void, u32) =
        com_method(context, CONTEXT_PS_SET_SHADER);
    set(context, shader, ptr::null(), 0);
}

unsafe fn context_vs_set_shader(context: ComPtr, shader: ComPtr) {
    let set: unsafe extern "system" fn(ComPtr, ComPtr, *const c_void, u32) =
        com_method(context, CONTEXT_VS_SET_SHADER);
    set(context, shader, ptr::null(), 0);
}

unsafe fn context_ps_set_samplers(
    context: ComPtr,
    start_slot: u32,
    count: u32,
    samplers: *const ComPtr,
) {
    let set: unsafe extern "system" fn(ComPtr, u32, u32, *const ComPtr) =
        com_method(context, CONTEXT_PS_SET_SAMPLERS);
    set(context, start_slot, count, samplers);
}

unsafe fn context_ps_set_constant_buffers(
    context: ComPtr,
    start_slot: u32,
    count: u32,
    buffers: *const ComPtr,
) {
    let set: unsafe extern "system" fn(ComPtr, u32, u32, *const ComPtr) =
        com_method(context, CONTEXT_PS_SET_CONSTANT_BUFFERS);
    set(context, start_slot, count, buffers);
}

unsafe fn context_ia_set_input_layout(context: ComPtr, input_layout: ComPtr) {
    let set: unsafe extern "system" fn(ComPtr, ComPtr) =
        com_method(context, CONTEXT_IA_SET_INPUT_LAYOUT);
    set(context, input_layout);
}

unsafe fn context_ia_set_primitive_topology(context: ComPtr, topology: u32) {
    let set: unsafe extern "system" fn(ComPtr, u32) =
        com_method(context, CONTEXT_IA_SET_PRIMITIVE_TOPOLOGY);
    set(context, topology);
}

unsafe fn context_draw(context: ComPtr, vertex_count: u32, start_vertex: u32) {
    let draw: unsafe extern "system" fn(ComPtr, u32, u32) = com_method(context, CONTEXT_DRAW);
    draw(context, vertex_count, start_vertex);
}

unsafe fn context_om_set_render_targets(
    context: ComPtr,
    count: u32,
    rtvs: *const ComPtr,
    depth_stencil: ComPtr,
) {
    let set: unsafe extern "system" fn(ComPtr, u32, *const ComPtr, ComPtr) =
        com_method(context, CONTEXT_OM_SET_RENDER_TARGETS);
    set(context, count, rtvs, depth_stencil);
}

unsafe fn context_rs_set_viewports(
    context: ComPtr,
    count: u32,
    viewports: *const D3d11Viewport,
) {
    let set: unsafe extern "system" fn(ComPtr, u32, *const D3d11Viewport) =
        com_method(context, CONTEXT_RS_SET_VIEWPORTS);
    set(context, count, viewports);
}

unsafe fn context_clear_render_target_view(
    context: ComPtr,
    rtv: ComPtr,
    color_rgba: *const f32,
) {
    let clear: unsafe extern "system" fn(ComPtr, ComPtr, *const f32) =
        com_method(context, CONTEXT_CLEAR_RENDER_TARGET_VIEW);
    clear(context, rtv, color_rgba);
}

const VS_SRC: &[u8] = b"struct VSOut { float4 pos : SV_Position; float2 uv : TEXCOORD0; };\n\
VSOut main(uint id : SV_VertexID) {\n\
    float2 p = float2(id == 2 ? 3.0 : -1.0, id == 1 ? 3.0 : -1.0);\n\
    VSOut o;\n\
    o.pos = float4(p, 0.0, 1.0);\n\
    o.uv = float2((p.x + 1.0) * 0.5, (1.0 - p.y) * 0.5);\n\
    return o;\n\
}\0";

const PS_NEAREST_SRC: &[u8] = b"Texture2D src : register(t0);\n\
SamplerState samp : register(s0);\n\
struct VSOut { float4 pos : SV_Position; float2 uv : TEXCOORD0; };\n\
float4 main(VSOut i) : SV_Target {\n\
    return src.Sample(samp, i.uv);\n\
}\0";

const PS_SMOOTH_SRC: &[u8] = b"Texture2D src : register(t0);\n\
SamplerState samp : register(s0);\n\
cbuffer Params : register(b0) { float2 src_dims; float2 pad; };\n\
struct VSOut { float4 pos : SV_Position; float2 uv : TEXCOORD0; };\n\
float4 main(VSOut i) : SV_Target {\n\
    float2 box = clamp(fwidth(i.uv) * src_dims, 1e-5, 1.0);\n\
    float2 tx = i.uv * src_dims - 0.5 * box;\n\
    float2 txoff = smoothstep(float2(1.0, 1.0) - box, float2(1.0, 1.0), frac(tx));\n\
    float2 uv = (floor(tx) + 0.5 + txoff) / src_dims;\n\
    return src.Sample(samp, uv);\n\
}\0";

unsafe fn compile_shader(
    compile: FnD3dCompile,
    source: &[u8],
    target: &[u8],
) -> Option<Vec<u8>> {
    let mut blob: ComPtr = ptr::null_mut();
    let mut errors: ComPtr = ptr::null_mut();
    let hr = compile(
        source.as_ptr() as *const c_void,
        source.len(),
        ptr::null(),
        ptr::null(),
        ptr::null_mut(),
        c"main".as_ptr(),
        target.as_ptr() as *const c_char,
        0,
        0,
        &mut blob,
        &mut errors,
    );
    if errors != ptr::null_mut() {
        let get_len: unsafe extern "system" fn(ComPtr) -> usize =
            com_method(errors, BLOB_GET_BUFFER_SIZE);
        let get_ptr: unsafe extern "system" fn(ComPtr) -> *const c_void =
            com_method(errors, BLOB_GET_BUFFER_POINTER);
        let len = get_len(errors);
        let ptr = get_ptr(errors) as *const u8;
        if !ptr.is_null() && len > 0 {
            let bytes = std::slice::from_raw_parts(ptr, len);
            let text = String::from_utf8_lossy(bytes);
            eprintln!("vudu_platform: D3D11 shader compile: {}", text.trim());
        }
        com_release(errors);
    }
    if hr < 0 || blob.is_null() {
        com_release(blob);
        return None;
    }
    let get_len: unsafe extern "system" fn(ComPtr) -> usize =
        com_method(blob, BLOB_GET_BUFFER_SIZE);
    let get_ptr: unsafe extern "system" fn(ComPtr) -> *const c_void =
        com_method(blob, BLOB_GET_BUFFER_POINTER);
    let len = get_len(blob);
    let ptr = get_ptr(blob) as *const u8;
    if ptr.is_null() || len == 0 {
        com_release(blob);
        return None;
    }
    let bytecode = std::slice::from_raw_parts(ptr, len).to_vec();
    com_release(blob);
    Some(bytecode)
}

/// Compile the three small presentation shaders through `d3dcompiler_47.dll`.
unsafe fn compile_presentation_shaders() -> Option<(Vec<u8>, Vec<u8>, Vec<u8>)> {
    let library = LoadLibraryA(c"d3dcompiler_47.dll".as_ptr());
    if library.is_null() {
        eprintln!("vudu_platform: d3dcompiler_47.dll unavailable");
        return None;
    }
    let proc = GetProcAddress(library, c"D3DCompile".as_ptr());
    if proc.is_null() {
        FreeLibrary(library);
        eprintln!("vudu_platform: D3DCompile entry point missing");
        return None;
    }
    let compile: FnD3dCompile = transmute_copy(&proc);
    let result = (|| {
        let vs = compile_shader(compile, VS_SRC, b"vs_4_0\0")?;
        let ps_nearest = compile_shader(compile, PS_NEAREST_SRC, b"ps_4_0\0")?;
        let ps_smooth = compile_shader(compile, PS_SMOOTH_SRC, b"ps_4_0\0")?;
        Some((vs, ps_nearest, ps_smooth))
    })();
    FreeLibrary(library);
    result
}

pub struct D3d11Presenter {
    device: ComPtr,
    context: ComPtr,
    swapchain: ComPtr,
    backbuffer: ComPtr,
    rtv: ComPtr,
    width: usize,
    height: usize,
    /// DXGI present sync interval: 0 = immediate/unsynced (default), 1 = vsync.
    sync_interval: u32,
    /// True when flip-model swap chain was created with
    /// `DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING` and `Present(0, ALLOW_TEARING)` is valid.
    allow_tearing: bool,
    /// Flags passed to swap-chain creation and preserved across `ResizeBuffers`.
    swapchain_flags: u32,
    src_texture: ComPtr,
    src_srv: ComPtr,
    src_width: usize,
    src_height: usize,
    vertex_shader: ComPtr,
    pixel_shader_nearest: ComPtr,
    pixel_shader_smooth: ComPtr,
    sampler_nearest: ComPtr,
    sampler_smooth: ComPtr,
    params_buffer: ComPtr,
    params_dims: (usize, usize),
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
            let tearing_supported = query_allow_tearing();
            for swap_effect in SWAP_EFFECTS {
                let is_flip_model = swap_effect == DXGI_SWAP_EFFECT_FLIP_DISCARD
                    || swap_effect == DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL;
                let buffer_count = if is_flip_model { 3 } else { 2 };
                // Prefer tearing-enabled flip-model when supported, falling back
                // cleanly to flags=0 on drivers that reject ALLOW_TEARING.
                let flag_attempts: &[u32] = if is_flip_model && tearing_supported {
                    &[DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING, 0]
                } else {
                    &[0]
                };
                for &swapchain_flags in flag_attempts {
                    let allow_tearing = swapchain_flags & DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING != 0;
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
                        buffer_count,
                        output_window: hwnd,
                        windowed: 1,
                        swap_effect,
                        flags: swapchain_flags,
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
                    let mut presenter = Self {
                        device,
                        context,
                        swapchain,
                        backbuffer,
                        rtv: ptr::null_mut(),
                        width,
                        height,
                        sync_interval: 0,
                        allow_tearing,
                        swapchain_flags,
                        src_texture: ptr::null_mut(),
                        src_srv: ptr::null_mut(),
                        src_width: 0,
                        src_height: 0,
                        vertex_shader: ptr::null_mut(),
                        pixel_shader_nearest: ptr::null_mut(),
                        pixel_shader_smooth: ptr::null_mut(),
                        sampler_nearest: ptr::null_mut(),
                        sampler_smooth: ptr::null_mut(),
                        params_buffer: ptr::null_mut(),
                        params_dims: (0, 0),
                    };
                    if presenter.init_pipeline() {
                        return Some(presenter);
                    }
                    // Next attempt (or final failure) drops the partially
                    // initialized presenter through its Drop impl.
                }
            }
        }
        None
    }

    unsafe fn init_pipeline(&mut self) -> bool {
        if device_create_rtv(self.device, self.backbuffer, ptr::null(), &mut self.rtv) < 0
            || self.rtv.is_null()
        {
            return false;
        }
        let Some((vs_bytes, ps_nearest_bytes, ps_smooth_bytes)) =
            compile_presentation_shaders()
        else {
            return false;
        };
        if device_create_vertex_shader(
            self.device,
            vs_bytes.as_ptr() as *const c_void,
            vs_bytes.len(),
            ptr::null_mut(),
            &mut self.vertex_shader,
        ) < 0
            || self.vertex_shader.is_null()
        {
            return false;
        }
        if device_create_pixel_shader(
            self.device,
            ps_nearest_bytes.as_ptr() as *const c_void,
            ps_nearest_bytes.len(),
            ptr::null_mut(),
            &mut self.pixel_shader_nearest,
        ) < 0
            || self.pixel_shader_nearest.is_null()
        {
            return false;
        }
        if device_create_pixel_shader(
            self.device,
            ps_smooth_bytes.as_ptr() as *const c_void,
            ps_smooth_bytes.len(),
            ptr::null_mut(),
            &mut self.pixel_shader_smooth,
        ) < 0
            || self.pixel_shader_smooth.is_null()
        {
            return false;
        }
        let nearest_desc = D3d11SamplerDesc {
            filter: D3D11_FILTER_MIN_MAG_MIP_POINT,
            address_u: D3D11_TEXTURE_ADDRESS_CLAMP,
            address_v: D3D11_TEXTURE_ADDRESS_CLAMP,
            address_w: D3D11_TEXTURE_ADDRESS_CLAMP,
            mip_lod_bias: 0.0,
            max_anisotropy: 1,
            comparison_func: D3D11_COMPARISON_NEVER,
            border_color: [0.0; 4],
            min_lod: 0.0,
            max_lod: f32::MAX,
        };
        let linear_desc = D3d11SamplerDesc {
            filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
            ..nearest_desc
        };
        if device_create_sampler(self.device, &nearest_desc, &mut self.sampler_nearest) < 0
            || self.sampler_nearest.is_null()
        {
            return false;
        }
        if device_create_sampler(self.device, &linear_desc, &mut self.sampler_smooth) < 0
            || self.sampler_smooth.is_null()
        {
            return false;
        }
        let buffer_desc = D3d11BufferDesc {
            byte_width: 16,
            usage: D3D11_USAGE_DEFAULT,
            bind_flags: D3D11_BIND_CONSTANT_BUFFER,
            cpu_access_flags: 0,
            misc_flags: 0,
            structure_byte_stride: 0,
        };
        if device_create_buffer(
            self.device,
            &buffer_desc,
            ptr::null(),
            &mut self.params_buffer,
        ) < 0
            || self.params_buffer.is_null()
        {
            return false;
        }
        true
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
            // Unbind the RTV from the immediate context before releasing the
            // swap-chain back-buffer references; otherwise ResizeBuffers can
            // fail with DXGI_ERROR_INVALID_CALL after a scaled draw.
            context_om_set_render_targets(self.context, 0, ptr::null(), ptr::null_mut());
            com_release(self.rtv);
            self.rtv = ptr::null_mut();
            com_release(self.backbuffer);
            self.backbuffer = ptr::null_mut();
            let hr = swapchain_resize_buffers(
                self.swapchain,
                0,
                width_u32,
                height_u32,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                self.swapchain_flags,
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
            let mut rtv: ComPtr = ptr::null_mut();
            if device_create_rtv(self.device, backbuffer, ptr::null(), &mut rtv) < 0
                || rtv.is_null()
            {
                com_release(rtv);
                com_release(backbuffer);
                return Err(GpuPresentResult::Failed);
            }
            self.backbuffer = backbuffer;
            self.rtv = rtv;
            self.width = width;
            self.height = height;
        }
        Ok(())
    }

    unsafe fn ensure_source_texture(
        &mut self,
        width: usize,
        height: usize,
    ) -> Result<(), GpuPresentResult> {
        if self.src_texture != ptr::null_mut()
            && self.src_srv != ptr::null_mut()
            && self.src_width == width
            && self.src_height == height
        {
            return Ok(());
        }
        let Ok(width_u32) = u32::try_from(width) else {
            return Err(GpuPresentResult::Fallback);
        };
        let Ok(height_u32) = u32::try_from(height) else {
            return Err(GpuPresentResult::Fallback);
        };
        if width_u32 == 0 || height_u32 == 0 || width_u32 > 16384 || height_u32 > 16384 {
            return Err(GpuPresentResult::Fallback);
        }
        let desc = D3d11Texture2dDesc {
            width: width_u32,
            height: height_u32,
            mip_levels: 1,
            array_size: 1,
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            sample_desc: DxgiSampleDesc {
                count: 1,
                quality: 0,
            },
            usage: D3D11_USAGE_DYNAMIC,
            bind_flags: D3D11_BIND_SHADER_RESOURCE,
            cpu_access_flags: D3D11_CPU_ACCESS_WRITE,
            misc_flags: 0,
        };
        let mut texture: ComPtr = ptr::null_mut();
        if device_create_texture2d(self.device, &desc, ptr::null(), &mut texture) < 0
            || texture.is_null()
        {
            com_release(texture);
            return Err(GpuPresentResult::Failed);
        }
        let mut srv: ComPtr = ptr::null_mut();
        if device_create_srv(self.device, texture, ptr::null(), &mut srv) < 0 || srv.is_null() {
            com_release(srv);
            com_release(texture);
            return Err(GpuPresentResult::Failed);
        }
        com_release(self.src_srv);
        com_release(self.src_texture);
        self.src_texture = texture;
        self.src_srv = srv;
        self.src_width = width;
        self.src_height = height;
        Ok(())
    }

    pub fn set_vsync(&mut self, enabled: bool) {
        self.sync_interval = u32::from(enabled);
    }

    /// Upload one tightly-packed `0x00RRGGBB` source frame and present it,
    /// scaling into the centered destination rectangle for `fit` on the GPU.
    /// `Fallback` asks the caller to present through GDI for this frame while
    /// retaining the presenter; `Failed` retires it permanently.
    pub fn present(
        &mut self,
        pixels: &[u32],
        src_width: usize,
        src_height: usize,
        target_width: usize,
        target_height: usize,
        fit: PresentFit,
        filter: ScalingFilter,
    ) -> GpuPresentResult {
        if self.device.is_null()
            || self.context.is_null()
            || self.swapchain.is_null()
            || self.backbuffer.is_null()
        {
            return GpuPresentResult::Failed;
        }
        let Some(required) = src_width.checked_mul(src_height) else {
            return GpuPresentResult::Fallback;
        };
        if required == 0 || pixels.len() < required {
            return GpuPresentResult::Fallback;
        }
        if let Err(result) = self.resize(target_width, target_height) {
            return result;
        }
        if self.rtv.is_null() {
            return GpuPresentResult::Failed;
        }
        let Some(row_pitch) = src_width
            .checked_mul(4)
            .and_then(|v| u32::try_from(v).ok())
        else {
            return GpuPresentResult::Fallback;
        };
        let present_flags = if self.sync_interval == 0 && self.allow_tearing {
            DXGI_PRESENT_ALLOW_TEARING
        } else {
            0
        };
        // 1:1 presentation needs no shader pass: upload straight to the
        // back buffer (identical for both filters at integer scale).
        if src_width == target_width && src_height == target_height {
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
                let hr = swapchain_present(self.swapchain, self.sync_interval, present_flags);
                return if hr >= 0 {
                    GpuPresentResult::Presented
                } else {
                    GpuPresentResult::Failed
                };
            }
        }
        let Some(rect) = present_rect(
            src_width,
            src_height,
            target_width,
            target_height,
            fit,
        ) else {
            return GpuPresentResult::Fallback;
        };
        if let Err(result) = unsafe { self.ensure_source_texture(src_width, src_height) } {
            return result;
        }
        unsafe {
            let mut mapped = D3d11MappedSubresource {
                p_data: ptr::null_mut(),
                row_pitch: 0,
                depth_pitch: 0,
            };
            if context_map(
                self.context,
                self.src_texture,
                0,
                D3D11_MAP_WRITE_DISCARD,
                0,
                &mut mapped,
            ) < 0
            {
                return GpuPresentResult::Fallback;
            }
            if mapped.p_data.is_null() || mapped.row_pitch < row_pitch {
                context_unmap(self.context, self.src_texture, 0);
                return GpuPresentResult::Fallback;
            }
            let src_bytes = pixels.as_ptr() as *const u8;
            let dst_bytes = mapped.p_data as *mut u8;
            let row_bytes = row_pitch as usize;
            let dst_pitch = mapped.row_pitch as usize;
            if dst_pitch == row_bytes {
                ptr::copy_nonoverlapping(src_bytes, dst_bytes, row_bytes * src_height);
            } else {
                for y in 0..src_height {
                    ptr::copy_nonoverlapping(
                        src_bytes.add(y * row_bytes),
                        dst_bytes.add(y * dst_pitch),
                        row_bytes,
                    );
                }
            }
            context_unmap(self.context, self.src_texture, 0);
            if self.params_dims != (src_width, src_height) {
                let params: [f32; 4] = [src_width as f32, src_height as f32, 0.0, 0.0];
                context_update_subresource(
                    self.context,
                    self.params_buffer,
                    0,
                    ptr::null(),
                    params.as_ptr() as *const c_void,
                    16,
                    0,
                );
                self.params_dims = (src_width, src_height);
            }
            let full_target_rect = rect.x == 0
                && rect.y == 0
                && rect.width == target_width
                && rect.height == target_height;
            if !full_target_rect {
                let clear = [0.0f32, 0.0, 0.0, 1.0];
                context_clear_render_target_view(self.context, self.rtv, clear.as_ptr());
            }
            let rtv = self.rtv;
            context_om_set_render_targets(self.context, 1, &rtv, ptr::null_mut());
            let viewport = D3d11Viewport {
                top_left_x: rect.x as f32,
                top_left_y: rect.y as f32,
                width: rect.width as f32,
                height: rect.height as f32,
                min_depth: 0.0,
                max_depth: 1.0,
            };
            context_rs_set_viewports(self.context, 1, &viewport);
            context_ia_set_input_layout(self.context, ptr::null_mut());
            context_ia_set_primitive_topology(
                self.context,
                D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
            );
            context_vs_set_shader(self.context, self.vertex_shader);
            let pixel_shader = match filter {
                ScalingFilter::Nearest => self.pixel_shader_nearest,
                ScalingFilter::Smooth => self.pixel_shader_smooth,
            };
            context_ps_set_shader(self.context, pixel_shader);
            let sampler = match filter {
                ScalingFilter::Nearest => self.sampler_nearest,
                ScalingFilter::Smooth => self.sampler_smooth,
            };
            context_ps_set_shader_resources(self.context, 0, 1, &self.src_srv);
            context_ps_set_samplers(self.context, 0, 1, &sampler);
            if filter == ScalingFilter::Smooth {
                context_ps_set_constant_buffers(self.context, 0, 1, &self.params_buffer);
            }
            context_draw(self.context, 3, 0);
            // Unbind the source view before the next frame's upload.
            let null_srv: ComPtr = ptr::null_mut();
            context_ps_set_shader_resources(self.context, 0, 1, &null_srv);
            let hr = swapchain_present(self.swapchain, self.sync_interval, present_flags);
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
            com_release(self.params_buffer);
            com_release(self.sampler_smooth);
            com_release(self.sampler_nearest);
            com_release(self.pixel_shader_smooth);
            com_release(self.pixel_shader_nearest);
            com_release(self.vertex_shader);
            com_release(self.src_srv);
            com_release(self.src_texture);
            com_release(self.rtv);
            com_release(self.backbuffer);
            com_release(self.swapchain);
            com_release(self.context);
            com_release(self.device);
        }
    }
}
