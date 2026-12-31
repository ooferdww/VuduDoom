//! Native Vulkan hardware presentation (raw FFI, dynamically loaded loader).
//!
//! Supports Win32 (`VK_KHR_win32_surface`) and X11 (`VK_KHR_xlib_surface`).
//! The software renderer still produces the full `0x00RRGGBB` frame on the
//! CPU; this presenter copies it into a host-visible staging buffer, issues a
//! buffer-to-image copy into the swap-chain image, and presents without
//! vsync/blocking (mailbox/immediate preferred, FIFO only as a last resort).
//! Missing loader/device/driver or device loss returns `Failed` so the native
//! window backend falls back to its software present path.

use std::ffi::{c_char, c_void, CStr};
use std::mem::{size_of, transmute_copy, zeroed};
use std::ptr;

#[cfg(target_os = "windows")]
mod loader {
    use std::ffi::{c_char, c_void, CStr};
    use std::mem::transmute_copy;
    use std::ptr;

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryA(name: *const c_char) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
        fn FreeLibrary(module: *mut c_void) -> i32;
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    }

    pub struct VulkanLibrary(*mut c_void);

    impl VulkanLibrary {
        pub fn open() -> Option<Self> {
            // SAFETY: NUL-terminated static DLL name; loader handle owned here.
            let handle = unsafe { LoadLibraryA(c"vulkan-1.dll".as_ptr()) };
            if handle.is_null() {
                None
            } else {
                Some(Self(handle))
            }
        }

        pub unsafe fn symbol<T: Copy>(&self, name: &CStr) -> Option<T> {
            let ptr = GetProcAddress(self.0, name.as_ptr());
            if ptr.is_null() {
                None
            } else {
                Some(transmute_copy(&ptr))
            }
        }
    }

    impl Drop for VulkanLibrary {
        fn drop(&mut self) {
            unsafe {
                FreeLibrary(self.0);
            }
        }
    }

    pub fn module_handle() -> *mut c_void {
        unsafe { GetModuleHandleW(ptr::null()) }
    }
}

#[cfg(target_os = "linux")]
mod loader {
    use std::ffi::{c_void, CStr};

    use crate::audio::dl::DynLib;

    pub struct VulkanLibrary(DynLib);

    impl VulkanLibrary {
        pub fn open() -> Option<Self> {
            DynLib::open(c"libvulkan.so.1").map(Self)
        }

        pub unsafe fn symbol<T: Copy>(&self, name: &CStr) -> Option<T> {
            self.0.symbol(name)
        }
    }
}

use loader::VulkanLibrary;

use super::vulkan_shaders::{PS_NEAREST_SPV, PS_SMOOTH_SPV, VS_FULLSCREEN_SPV};
use crate::present::{present_rect, PresentFit, ScalingFilter};

// Vulkan handles. Dispatchable handles are pointers; non-dispatchable handles
// are pointer-sized on every target we support.
type VkInstance = *mut c_void;
type VkPhysicalDevice = *mut c_void;
type VkDevice = *mut c_void;
type VkQueue = *mut c_void;
type VkCommandBuffer = *mut c_void;
type VkSemaphore = usize;
type VkFence = usize;
type VkDeviceMemory = usize;
type VkBuffer = usize;
type VkImage = usize;
type VkCommandPool = usize;
type VkSurfaceKHR = usize;
type VkSwapchainKHR = usize;
type VkImageView = usize;
type VkSampler = usize;
type VkDescriptorSetLayout = usize;
type VkPipelineLayout = usize;
type VkShaderModule = usize;
type VkPipeline = usize;
type VkRenderPass = usize;
type VkFramebuffer = usize;
type VkDescriptorPool = usize;
type VkDescriptorSet = usize;
type VkResult = i32;

const VK_SUCCESS: VkResult = 0;
const VK_TIMEOUT: VkResult = 2;
const VK_INCOMPLETE: VkResult = 5;
const VK_SUBOPTIMAL_KHR: VkResult = 1000001003;
const VK_ERROR_OUT_OF_DATE_KHR: VkResult = -1000001004;

const VK_API_VERSION_1_0: u32 = 1 << 22;

const FRAMES_IN_FLIGHT: usize = 2;

const VK_PHYSICAL_DEVICE_TYPE_OTHER: u32 = 0;
const VK_PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU: u32 = 1;
const VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU: u32 = 2;
const VK_PHYSICAL_DEVICE_TYPE_VIRTUAL_GPU: u32 = 3;
const VK_PHYSICAL_DEVICE_TYPE_CPU: u32 = 4;

const VK_STRUCTURE_TYPE_APPLICATION_INFO: i32 = 0;
const VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO: i32 = 1;
const VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO: i32 = 2;
const VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO: i32 = 3;
const VK_STRUCTURE_TYPE_SUBMIT_INFO: i32 = 4;
const VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO: i32 = 5;
const VK_STRUCTURE_TYPE_MAPPED_MEMORY_RANGE: i32 = 6;
const VK_STRUCTURE_TYPE_FENCE_CREATE_INFO: i32 = 8;
const VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO: i32 = 9;
const VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO: i32 = 12;
const VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO: i32 = 13;
const VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO: i32 = 14;
const VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO: i32 = 15;
const VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO: i32 = 17;
const VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO: i32 = 18;
const VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO: i32 = 19;
const VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO: i32 = 21;
const VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO: i32 = 22;
const VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO: i32 = 23;
const VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO: i32 = 25;
const VK_STRUCTURE_TYPE_PIPELINE_DYNAMIC_STATE_CREATE_INFO: i32 = 26;
const VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO: i32 = 28;
const VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO: i32 = 30;
const VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO: i32 = 31;
const VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO: i32 = 32;
const VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO: i32 = 33;
const VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO: i32 = 34;
const VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET: i32 = 35;
const VK_STRUCTURE_TYPE_FRAMEBUFFER_CREATE_INFO: i32 = 37;
const VK_STRUCTURE_TYPE_RENDER_PASS_CREATE_INFO: i32 = 38;
const VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO: i32 = 39;
const VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO: i32 = 40;
const VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO: i32 = 42;
const VK_STRUCTURE_TYPE_RENDER_PASS_BEGIN_INFO: i32 = 43;
const VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER: i32 = 45;
const VK_STRUCTURE_TYPE_SWAPCHAIN_CREATE_INFO_KHR: i32 = 1000001000;
const VK_STRUCTURE_TYPE_PRESENT_INFO_KHR: i32 = 1000001001;
#[cfg(target_os = "linux")]
const VK_STRUCTURE_TYPE_XLIB_SURFACE_CREATE_INFO_KHR: i32 = 1000004000;
#[cfg(target_os = "windows")]
const VK_STRUCTURE_TYPE_WIN32_SURFACE_CREATE_INFO_KHR: i32 = 1000009000;

const VK_QUEUE_GRAPHICS_BIT: u32 = 0x1;
const VK_IMAGE_USAGE_TRANSFER_DST_BIT: u32 = 0x2;
const VK_IMAGE_USAGE_SAMPLED_BIT: u32 = 0x4;
const VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT: u32 = 0x10;
const VK_BUFFER_USAGE_TRANSFER_SRC_BIT: u32 = 0x1;
const VK_SHARING_MODE_EXCLUSIVE: i32 = 0;
const VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR: u32 = 0x1;
const VK_COMPOSITE_ALPHA_PRE_MULTIPLIED_BIT_KHR: u32 = 0x2;
const VK_COMPOSITE_ALPHA_POST_MULTIPLIED_BIT_KHR: u32 = 0x4;
const VK_COMPOSITE_ALPHA_INHERIT_BIT_KHR: u32 = 0x8;
const VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR: u32 = 0x1;

const VK_FORMAT_B8G8R8A8_UNORM: i32 = 44;
const VK_FORMAT_B8G8R8A8_SRGB: i32 = 50;
const VK_COLOR_SPACE_SRGB_NONLINEAR_KHR: i32 = 0;
const VK_PRESENT_MODE_IMMEDIATE_KHR: i32 = 0;
const VK_PRESENT_MODE_MAILBOX_KHR: i32 = 1;
const VK_PRESENT_MODE_FIFO_KHR: i32 = 2;
const VK_PRESENT_MODE_FIFO_RELAXED_KHR: i32 = 3;

const VK_IMAGE_LAYOUT_UNDEFINED: i32 = 0;
const VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL: i32 = 2;
const VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL: i32 = 5;
const VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL: i32 = 7;
const VK_IMAGE_LAYOUT_PRESENT_SRC_KHR: i32 = 1000001002;

const VK_IMAGE_ASPECT_COLOR_BIT: u32 = 0x1;
const VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT: u32 = 0x1;
const VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT: u32 = 0x80;
const VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT: u32 = 0x400;
const VK_PIPELINE_STAGE_TRANSFER_BIT: u32 = 0x1000;
const VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT: u32 = 0x2000;
const VK_ACCESS_SHADER_READ_BIT: u32 = 0x20;
const VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT: u32 = 0x400;
const VK_ACCESS_TRANSFER_WRITE_BIT: u32 = 0x1000;
const VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT: u32 = 0x1;
const VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT: u32 = 0x2;
const VK_MEMORY_PROPERTY_HOST_COHERENT_BIT: u32 = 0x4;
const VK_MEMORY_PROPERTY_HOST_CACHED_BIT: u32 = 0x8;
const VK_COMMAND_BUFFER_LEVEL_PRIMARY: i32 = 0;
const VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT: u32 = 0x1;
const VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT: u32 = 0x2;
const VK_QUEUE_FAMILY_IGNORED: u32 = u32::MAX;
const VK_WHOLE_SIZE: u64 = !0u64;

const VK_IMAGE_TYPE_2D: i32 = 1;
const VK_IMAGE_TILING_OPTIMAL: i32 = 0;
const VK_IMAGE_VIEW_TYPE_2D: i32 = 1;
const VK_SAMPLE_COUNT_1_BIT: i32 = 1;
const VK_ATTACHMENT_LOAD_OP_CLEAR: i32 = 1;
const VK_ATTACHMENT_STORE_OP_STORE: i32 = 0;
const VK_ATTACHMENT_LOAD_OP_DONT_CARE: i32 = 2;
const VK_ATTACHMENT_STORE_OP_DONT_CARE: i32 = 1;
const VK_PIPELINE_BIND_POINT_GRAPHICS: i32 = 0;
const VK_SUBPASS_EXTERNAL: u32 = u32::MAX;
const VK_SUBPASS_CONTENTS_INLINE: i32 = 0;
const VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST: i32 = 3;
const VK_POLYGON_MODE_FILL: i32 = 0;
const VK_CULL_MODE_NONE: i32 = 0;
const VK_FRONT_FACE_COUNTER_CLOCKWISE: i32 = 0;
const VK_COMPARE_OP_NEVER: i32 = 0;
const VK_FILTER_NEAREST: i32 = 0;
const VK_FILTER_LINEAR: i32 = 1;
const VK_SAMPLER_MIPMAP_MODE_NEAREST: i32 = 0;
const VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE: i32 = 2;
const VK_BORDER_COLOR_FLOAT_OPAQUE_BLACK: i32 = 2;
const VK_DYNAMIC_STATE_VIEWPORT: i32 = 0;
const VK_DYNAMIC_STATE_SCISSOR: i32 = 1;
const VK_SHADER_STAGE_VERTEX_BIT: u32 = 0x1;
const VK_SHADER_STAGE_FRAGMENT_BIT: u32 = 0x10;
const VK_DESCRIPTOR_TYPE_SAMPLER: i32 = 0;
const VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE: i32 = 2;
const VK_BLEND_FACTOR_ZERO: i32 = 0;
const VK_BLEND_FACTOR_ONE: i32 = 1;
const VK_BLEND_OP_ADD: i32 = 0;

const MAX_MEMORY_TYPES: usize = 32;
const MAX_MEMORY_HEAPS: usize = 16;

#[repr(C)]
#[derive(Clone, Copy)]
struct VkApplicationInfo {
    s_type: i32,
    p_next: *const c_void,
    p_application_name: *const c_char,
    application_version: u32,
    p_engine_name: *const c_char,
    engine_version: u32,
    api_version: u32,
}

#[repr(C)]
struct VkInstanceCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    p_application_info: *const VkApplicationInfo,
    enabled_layer_count: u32,
    pp_enabled_layer_names: *const *const c_char,
    enabled_extension_count: u32,
    pp_enabled_extension_names: *const *const c_char,
}

#[repr(C)]
struct VkDeviceQueueCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    queue_family_index: u32,
    queue_count: u32,
    p_queue_priorities: *const f32,
}

#[repr(C)]
struct VkDeviceCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    queue_create_info_count: u32,
    p_queue_create_infos: *const VkDeviceQueueCreateInfo,
    enabled_layer_count: u32,
    pp_enabled_layer_names: *const *const c_char,
    enabled_extension_count: u32,
    pp_enabled_extension_names: *const *const c_char,
    p_enabled_features: *const c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VkExtent2D {
    width: u32,
    height: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VkExtent3D {
    width: u32,
    height: u32,
    depth: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VkOffset3D {
    x: i32,
    y: i32,
    z: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VkSurfaceCapabilitiesKhr {
    min_image_count: u32,
    max_image_count: u32,
    current_extent: VkExtent2D,
    min_image_extent: VkExtent2D,
    max_image_extent: VkExtent2D,
    max_image_array_layers: u32,
    supported_transforms: u32,
    current_transform: i32,
    supported_composite_alpha: u32,
    supported_usage_flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VkSurfaceFormatKhr {
    format: i32,
    color_space: i32,
}

#[repr(C)]
struct VkSwapchainCreateInfoKhr {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    surface: VkSurfaceKHR,
    min_image_count: u32,
    image_format: i32,
    image_color_space: i32,
    image_extent: VkExtent2D,
    image_array_layers: u32,
    image_usage: u32,
    image_sharing_mode: i32,
    queue_family_index_count: u32,
    p_queue_family_indices: *const u32,
    pre_transform: u32,
    composite_alpha: u32,
    present_mode: i32,
    clipped: u32,
    old_swapchain: VkSwapchainKHR,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VkImageSubresourceRange {
    aspect_mask: u32,
    base_mip_level: u32,
    level_count: u32,
    base_array_layer: u32,
    layer_count: u32,
}

#[repr(C)]
struct VkImageMemoryBarrier {
    s_type: i32,
    p_next: *const c_void,
    src_access_mask: u32,
    dst_access_mask: u32,
    old_layout: i32,
    new_layout: i32,
    src_queue_family_index: u32,
    dst_queue_family_index: u32,
    image: VkImage,
    subresource_range: VkImageSubresourceRange,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VkImageSubresourceLayers {
    aspect_mask: u32,
    mip_level: u32,
    base_array_layer: u32,
    layer_count: u32,
}

#[repr(C)]
struct VkBufferImageCopy {
    buffer_offset: u64,
    buffer_row_length: u32,
    buffer_image_height: u32,
    image_subresource: VkImageSubresourceLayers,
    image_offset: VkOffset3D,
    image_extent: VkExtent3D,
}

#[repr(C)]
struct VkBufferCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    size: u64,
    usage: u32,
    sharing_mode: i32,
    queue_family_index_count: u32,
    p_queue_family_indices: *const u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VkMemoryRequirements {
    size: u64,
    alignment: u64,
    memory_type_bits: u32,
}

#[repr(C)]
struct VkMemoryAllocateInfo {
    s_type: i32,
    p_next: *const c_void,
    allocation_size: u64,
    memory_type_index: u32,
}

#[repr(C)]
struct VkMappedMemoryRange {
    s_type: i32,
    p_next: *const c_void,
    memory: VkDeviceMemory,
    offset: u64,
    size: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VkMemoryType {
    property_flags: u32,
    heap_index: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VkMemoryHeap {
    size: u64,
    flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VkPhysicalDeviceMemoryProperties {
    memory_type_count: u32,
    memory_types: [VkMemoryType; MAX_MEMORY_TYPES],
    memory_heap_count: u32,
    memory_heaps: [VkMemoryHeap; MAX_MEMORY_HEAPS],
}

#[repr(C)]
struct VkPhysicalDeviceProperties {
    api_version: u32,
    driver_version: u32,
    vendor_id: u32,
    device_id: u32,
    device_type: u32,
    device_name: [u8; 256],
    pipeline_cache_uuid: [u8; 16],
    // VkPhysicalDeviceLimits (504 bytes, 8-byte aligned) +
    // VkPhysicalDeviceSparseProperties (20 bytes) + generous safety tail.
    _rest: [u64; 128],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VkQueueFamilyProperties {
    queue_flags: u32,
    queue_count: u32,
    timestamp_valid_bits: u32,
    min_image_transfer_granularity: VkExtent3D,
}

#[repr(C)]
struct VkCommandPoolCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    queue_family_index: u32,
}

#[repr(C)]
struct VkCommandBufferAllocateInfo {
    s_type: i32,
    p_next: *const c_void,
    command_pool: VkCommandPool,
    level: i32,
    command_buffer_count: u32,
}

#[repr(C)]
struct VkCommandBufferBeginInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    p_inheritance_info: *const c_void,
}

#[repr(C)]
struct VkSubmitInfo {
    s_type: i32,
    p_next: *const c_void,
    wait_semaphore_count: u32,
    p_wait_semaphores: *const VkSemaphore,
    p_wait_dst_stage_mask: *const u32,
    command_buffer_count: u32,
    p_command_buffers: *const VkCommandBuffer,
    signal_semaphore_count: u32,
    p_signal_semaphores: *const VkSemaphore,
}

#[repr(C)]
struct VkPresentInfoKhr {
    s_type: i32,
    p_next: *const c_void,
    wait_semaphore_count: u32,
    p_wait_semaphores: *const VkSemaphore,
    swapchain_count: u32,
    p_swapchains: *const VkSwapchainKHR,
    p_image_indices: *const u32,
    p_results: *mut VkResult,
}

#[repr(C)]
struct VkFenceCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
}

#[repr(C)]
struct VkSemaphoreCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VkOffset2D {
    x: i32,
    y: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VkRect2D {
    offset: VkOffset2D,
    extent: VkExtent2D,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VkViewport {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    min_depth: f32,
    max_depth: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VkPushConstantRange {
    stage_flags: u32,
    offset: u32,
    size: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VkDescriptorSetLayoutBinding {
    binding: u32,
    descriptor_type: i32,
    descriptor_count: u32,
    stage_flags: u32,
    p_immutable_samplers: *const VkSampler,
}

#[repr(C)]
struct VkDescriptorSetLayoutCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    binding_count: u32,
    p_bindings: *const VkDescriptorSetLayoutBinding,
}

#[repr(C)]
struct VkPipelineLayoutCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    set_layout_count: u32,
    p_set_layouts: *const VkDescriptorSetLayout,
    push_constant_range_count: u32,
    p_push_constant_ranges: *const VkPushConstantRange,
}

#[repr(C)]
struct VkShaderModuleCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    code_size: usize,
    p_code: *const u32,
}

#[repr(C)]
struct VkImageCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    image_type: i32,
    format: i32,
    extent: VkExtent3D,
    mip_levels: u32,
    array_layers: u32,
    samples: i32,
    tiling: i32,
    usage: u32,
    sharing_mode: i32,
    queue_family_index_count: u32,
    p_queue_family_indices: *const u32,
    initial_layout: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VkComponentMapping {
    r: i32,
    g: i32,
    b: i32,
    a: i32,
}

#[repr(C)]
struct VkImageViewCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    image: VkImage,
    view_type: i32,
    format: i32,
    components: VkComponentMapping,
    subresource_range: VkImageSubresourceRange,
}

#[repr(C)]
struct VkSamplerCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    mag_filter: i32,
    min_filter: i32,
    mipmap_mode: i32,
    address_mode_u: i32,
    address_mode_v: i32,
    address_mode_w: i32,
    mip_lod_bias: f32,
    anisotropy_enable: u32,
    max_anisotropy: f32,
    compare_enable: u32,
    compare_op: i32,
    min_lod: f32,
    max_lod: f32,
    border_color: i32,
    unnormalized_coordinates: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VkDescriptorPoolSize {
    descriptor_type: i32,
    descriptor_count: u32,
}

#[repr(C)]
struct VkDescriptorPoolCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    max_sets: u32,
    pool_size_count: u32,
    p_pool_sizes: *const VkDescriptorPoolSize,
}

#[repr(C)]
struct VkDescriptorSetAllocateInfo {
    s_type: i32,
    p_next: *const c_void,
    descriptor_pool: VkDescriptorPool,
    descriptor_set_count: u32,
    p_set_layouts: *const VkDescriptorSetLayout,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VkDescriptorImageInfo {
    sampler: VkSampler,
    image_view: VkImageView,
    image_layout: i32,
}

#[repr(C)]
struct VkWriteDescriptorSet {
    s_type: i32,
    p_next: *const c_void,
    dst_set: VkDescriptorSet,
    dst_binding: u32,
    dst_array_element: u32,
    descriptor_count: u32,
    descriptor_type: i32,
    p_image_info: *const VkDescriptorImageInfo,
    p_buffer_info: *const c_void,
    p_texel_buffer_view: *const c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VkAttachmentDescription {
    flags: u32,
    format: i32,
    samples: i32,
    load_op: i32,
    store_op: i32,
    stencil_load_op: i32,
    stencil_store_op: i32,
    initial_layout: i32,
    final_layout: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VkAttachmentReference {
    attachment: u32,
    layout: i32,
}

#[repr(C)]
struct VkSubpassDescription {
    flags: u32,
    pipeline_bind_point: i32,
    input_attachment_count: u32,
    p_input_attachments: *const VkAttachmentReference,
    color_attachment_count: u32,
    p_color_attachments: *const VkAttachmentReference,
    p_resolve_attachments: *const VkAttachmentReference,
    p_depth_stencil_attachment: *const VkAttachmentReference,
    preserve_attachment_count: u32,
    p_preserve_attachments: *const u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VkSubpassDependency {
    src_subpass: u32,
    dst_subpass: u32,
    src_stage_mask: u32,
    dst_stage_mask: u32,
    src_access_mask: u32,
    dst_access_mask: u32,
    dependency_flags: u32,
}

#[repr(C)]
struct VkRenderPassCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    attachment_count: u32,
    p_attachments: *const VkAttachmentDescription,
    subpass_count: u32,
    p_subpasses: *const VkSubpassDescription,
    dependency_count: u32,
    p_dependencies: *const VkSubpassDependency,
}

#[repr(C)]
struct VkFramebufferCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    render_pass: VkRenderPass,
    attachment_count: u32,
    p_attachments: *const VkImageView,
    width: u32,
    height: u32,
    layers: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VkClearValue {
    color: [f32; 4],
}

#[repr(C)]
struct VkRenderPassBeginInfo {
    s_type: i32,
    p_next: *const c_void,
    render_pass: VkRenderPass,
    framebuffer: VkFramebuffer,
    render_area: VkRect2D,
    clear_value_count: u32,
    p_clear_values: *const VkClearValue,
}

#[repr(C)]
struct VkPipelineShaderStageCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    stage: u32,
    module: VkShaderModule,
    p_name: *const c_char,
    p_specialization_info: *const c_void,
}

#[repr(C)]
struct VkPipelineVertexInputStateCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    vertex_binding_description_count: u32,
    p_vertex_binding_descriptions: *const c_void,
    vertex_attribute_description_count: u32,
    p_vertex_attribute_descriptions: *const c_void,
}

#[repr(C)]
struct VkPipelineInputAssemblyStateCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    topology: i32,
    primitive_restart_enable: u32,
}

#[repr(C)]
struct VkPipelineViewportStateCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    viewport_count: u32,
    p_viewports: *const VkViewport,
    scissor_count: u32,
    p_scissors: *const VkRect2D,
}

#[repr(C)]
struct VkPipelineRasterizationStateCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    depth_clamp_enable: u32,
    rasterizer_discard_enable: u32,
    polygon_mode: i32,
    cull_mode: i32,
    front_face: i32,
    depth_bias_enable: u32,
    depth_bias_constant_factor: f32,
    depth_bias_clamp: f32,
    depth_bias_slope_factor: f32,
    line_width: f32,
}

#[repr(C)]
struct VkPipelineMultisampleStateCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    rasterization_samples: i32,
    sample_shading_enable: u32,
    min_sample_shading: f32,
    p_sample_mask: *const u32,
    alpha_to_coverage_enable: u32,
    alpha_to_one_enable: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VkPipelineColorBlendAttachmentState {
    blend_enable: u32,
    src_color_blend_factor: i32,
    dst_color_blend_factor: i32,
    color_blend_op: i32,
    src_alpha_blend_factor: i32,
    dst_alpha_blend_factor: i32,
    alpha_blend_op: i32,
    color_write_mask: u32,
}

#[repr(C)]
struct VkPipelineColorBlendStateCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    logic_op_enable: u32,
    logic_op: i32,
    attachment_count: u32,
    p_attachments: *const VkPipelineColorBlendAttachmentState,
    blend_constants: [f32; 4],
}

#[repr(C)]
struct VkPipelineDynamicStateCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    dynamic_state_count: u32,
    p_dynamic_states: *const i32,
}

#[repr(C)]
struct VkGraphicsPipelineCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    stage_count: u32,
    p_stages: *const VkPipelineShaderStageCreateInfo,
    p_vertex_input_state: *const VkPipelineVertexInputStateCreateInfo,
    p_input_assembly_state: *const VkPipelineInputAssemblyStateCreateInfo,
    p_tessellation_state: *const c_void,
    p_viewport_state: *const VkPipelineViewportStateCreateInfo,
    p_rasterization_state: *const VkPipelineRasterizationStateCreateInfo,
    p_multisample_state: *const VkPipelineMultisampleStateCreateInfo,
    p_depth_stencil_state: *const c_void,
    p_color_blend_state: *const VkPipelineColorBlendStateCreateInfo,
    p_dynamic_state: *const VkPipelineDynamicStateCreateInfo,
    layout: VkPipelineLayout,
    render_pass: VkRenderPass,
    subpass: u32,
    base_pipeline_handle: VkPipeline,
    base_pipeline_index: i32,
}

#[cfg(target_os = "windows")]
#[repr(C)]
struct VkWin32SurfaceCreateInfoKhr {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    hinstance: *mut c_void,
    hwnd: *mut c_void,
}

#[cfg(target_os = "linux")]
#[repr(C)]
struct VkXlibSurfaceCreateInfoKhr {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    dpy: *mut c_void,
    window: std::ffi::c_ulong,
}

type FnGetInstanceProcAddr =
    unsafe extern "system" fn(VkInstance, *const c_char) -> *const c_void;
type FnGetDeviceProcAddr = unsafe extern "system" fn(VkDevice, *const c_char) -> *const c_void;
type FnCreateInstance = unsafe extern "system" fn(
    *const VkInstanceCreateInfo,
    *const c_void,
    *mut VkInstance,
) -> VkResult;
type FnDestroyInstance = unsafe extern "system" fn(VkInstance, *const c_void);
type FnCreateDevice = unsafe extern "system" fn(
    VkPhysicalDevice,
    *const VkDeviceCreateInfo,
    *const c_void,
    *mut VkDevice,
) -> VkResult;
type FnDestroyDevice = unsafe extern "system" fn(VkDevice, *const c_void);
type FnEnumeratePhysicalDevices = unsafe extern "system" fn(
    VkInstance,
    *mut u32,
    *mut VkPhysicalDevice,
) -> VkResult;
type FnGetPhysicalDeviceQueueFamilyProperties =
    unsafe extern "system" fn(VkPhysicalDevice, *mut u32, *mut VkQueueFamilyProperties);
type FnGetPhysicalDeviceProperties =
    unsafe extern "system" fn(VkPhysicalDevice, *mut VkPhysicalDeviceProperties);
type FnGetPhysicalDeviceMemoryProperties =
    unsafe extern "system" fn(VkPhysicalDevice, *mut VkPhysicalDeviceMemoryProperties);
type FnGetPhysicalDeviceSurfaceSupportKhr =
    unsafe extern "system" fn(VkPhysicalDevice, u32, VkSurfaceKHR, *mut u32) -> VkResult;
type FnGetPhysicalDeviceSurfaceCapabilitiesKhr = unsafe extern "system" fn(
    VkPhysicalDevice,
    VkSurfaceKHR,
    *mut VkSurfaceCapabilitiesKhr,
) -> VkResult;
type FnGetPhysicalDeviceSurfaceFormatsKhr = unsafe extern "system" fn(
    VkPhysicalDevice,
    VkSurfaceKHR,
    *mut u32,
    *mut VkSurfaceFormatKhr,
) -> VkResult;
type FnGetPhysicalDeviceSurfacePresentModesKhr = unsafe extern "system" fn(
    VkPhysicalDevice,
    VkSurfaceKHR,
    *mut u32,
    *mut i32,
) -> VkResult;
type FnDestroySurfaceKhr = unsafe extern "system" fn(VkInstance, VkSurfaceKHR, *const c_void);

#[cfg(target_os = "windows")]
type FnCreateSurfaceKhr = unsafe extern "system" fn(
    VkInstance,
    *const VkWin32SurfaceCreateInfoKhr,
    *const c_void,
    *mut VkSurfaceKHR,
) -> VkResult;
#[cfg(target_os = "linux")]
type FnCreateSurfaceKhr = unsafe extern "system" fn(
    VkInstance,
    *const VkXlibSurfaceCreateInfoKhr,
    *const c_void,
    *mut VkSurfaceKHR,
) -> VkResult;

type FnGetDeviceQueue = unsafe extern "system" fn(VkDevice, u32, u32, *mut VkQueue);
type FnCreateSwapchainKhr = unsafe extern "system" fn(
    VkDevice,
    *const VkSwapchainCreateInfoKhr,
    *const c_void,
    *mut VkSwapchainKHR,
) -> VkResult;
type FnDestroySwapchainKhr = unsafe extern "system" fn(VkDevice, VkSwapchainKHR, *const c_void);
type FnGetSwapchainImagesKhr = unsafe extern "system" fn(
    VkDevice,
    VkSwapchainKHR,
    *mut u32,
    *mut VkImage,
) -> VkResult;
type FnAcquireNextImageKhr = unsafe extern "system" fn(
    VkDevice,
    VkSwapchainKHR,
    u64,
    VkSemaphore,
    VkFence,
    *mut u32,
) -> VkResult;
type FnQueuePresentKhr =
    unsafe extern "system" fn(VkQueue, *const VkPresentInfoKhr) -> VkResult;
type FnCreateSemaphore = unsafe extern "system" fn(
    VkDevice,
    *const VkSemaphoreCreateInfo,
    *const c_void,
    *mut VkSemaphore,
) -> VkResult;
type FnDestroySemaphore = unsafe extern "system" fn(VkDevice, VkSemaphore, *const c_void);
type FnCreateFence = unsafe extern "system" fn(
    VkDevice,
    *const VkFenceCreateInfo,
    *const c_void,
    *mut VkFence,
) -> VkResult;
type FnDestroyFence = unsafe extern "system" fn(VkDevice, VkFence, *const c_void);
type FnWaitForFences =
    unsafe extern "system" fn(VkDevice, u32, *const VkFence, u32, u64) -> VkResult;
type FnResetFences = unsafe extern "system" fn(VkDevice, u32, *const VkFence) -> VkResult;
type FnQueueSubmit =
    unsafe extern "system" fn(VkQueue, u32, *const VkSubmitInfo, VkFence) -> VkResult;
type FnDeviceWaitIdle = unsafe extern "system" fn(VkDevice) -> VkResult;
type FnCreateCommandPool = unsafe extern "system" fn(
    VkDevice,
    *const VkCommandPoolCreateInfo,
    *const c_void,
    *mut VkCommandPool,
) -> VkResult;
type FnDestroyCommandPool = unsafe extern "system" fn(VkDevice, VkCommandPool, *const c_void);
type FnAllocateCommandBuffers = unsafe extern "system" fn(
    VkDevice,
    *const VkCommandBufferAllocateInfo,
    *mut VkCommandBuffer,
) -> VkResult;
type FnBeginCommandBuffer =
    unsafe extern "system" fn(VkCommandBuffer, *const VkCommandBufferBeginInfo) -> VkResult;
type FnEndCommandBuffer = unsafe extern "system" fn(VkCommandBuffer) -> VkResult;
type FnResetCommandBuffer = unsafe extern "system" fn(VkCommandBuffer, u32) -> VkResult;
type FnCreateBuffer = unsafe extern "system" fn(
    VkDevice,
    *const VkBufferCreateInfo,
    *const c_void,
    *mut VkBuffer,
) -> VkResult;
type FnDestroyBuffer = unsafe extern "system" fn(VkDevice, VkBuffer, *const c_void);
type FnGetBufferMemoryRequirements =
    unsafe extern "system" fn(VkDevice, VkBuffer, *mut VkMemoryRequirements);
type FnAllocateMemory = unsafe extern "system" fn(
    VkDevice,
    *const VkMemoryAllocateInfo,
    *const c_void,
    *mut VkDeviceMemory,
) -> VkResult;
type FnFreeMemory = unsafe extern "system" fn(VkDevice, VkDeviceMemory, *const c_void);
type FnBindBufferMemory =
    unsafe extern "system" fn(VkDevice, VkBuffer, VkDeviceMemory, u64) -> VkResult;
type FnMapMemory = unsafe extern "system" fn(
    VkDevice,
    VkDeviceMemory,
    u64,
    u64,
    u32,
    *mut *mut c_void,
) -> VkResult;
type FnUnmapMemory = unsafe extern "system" fn(VkDevice, VkDeviceMemory);
type FnFlushMappedMemoryRanges =
    unsafe extern "system" fn(VkDevice, u32, *const VkMappedMemoryRange) -> VkResult;
type FnCmdPipelineBarrier = unsafe extern "system" fn(
    VkCommandBuffer,
    u32,
    u32,
    u32,
    u32,
    *const c_void,
    u32,
    *const c_void,
    u32,
    *const VkImageMemoryBarrier,
);
type FnCmdCopyBufferToImage = unsafe extern "system" fn(
    VkCommandBuffer,
    VkBuffer,
    VkImage,
    i32,
    u32,
    *const VkBufferImageCopy,
);
type FnCreateImage = unsafe extern "system" fn(
    VkDevice,
    *const VkImageCreateInfo,
    *const c_void,
    *mut VkImage,
) -> VkResult;
type FnDestroyImage = unsafe extern "system" fn(VkDevice, VkImage, *const c_void);
type FnGetImageMemoryRequirements =
    unsafe extern "system" fn(VkDevice, VkImage, *mut VkMemoryRequirements);
type FnBindImageMemory =
    unsafe extern "system" fn(VkDevice, VkImage, VkDeviceMemory, u64) -> VkResult;
type FnCreateImageView = unsafe extern "system" fn(
    VkDevice,
    *const VkImageViewCreateInfo,
    *const c_void,
    *mut VkImageView,
) -> VkResult;
type FnDestroyImageView = unsafe extern "system" fn(VkDevice, VkImageView, *const c_void);
type FnCreateSampler = unsafe extern "system" fn(
    VkDevice,
    *const VkSamplerCreateInfo,
    *const c_void,
    *mut VkSampler,
) -> VkResult;
type FnDestroySampler = unsafe extern "system" fn(VkDevice, VkSampler, *const c_void);
type FnCreateShaderModule = unsafe extern "system" fn(
    VkDevice,
    *const VkShaderModuleCreateInfo,
    *const c_void,
    *mut VkShaderModule,
) -> VkResult;
type FnDestroyShaderModule = unsafe extern "system" fn(VkDevice, VkShaderModule, *const c_void);
type FnCreateDescriptorSetLayout = unsafe extern "system" fn(
    VkDevice,
    *const VkDescriptorSetLayoutCreateInfo,
    *const c_void,
    *mut VkDescriptorSetLayout,
) -> VkResult;
type FnDestroyDescriptorSetLayout =
    unsafe extern "system" fn(VkDevice, VkDescriptorSetLayout, *const c_void);
type FnCreatePipelineLayout = unsafe extern "system" fn(
    VkDevice,
    *const VkPipelineLayoutCreateInfo,
    *const c_void,
    *mut VkPipelineLayout,
) -> VkResult;
type FnDestroyPipelineLayout =
    unsafe extern "system" fn(VkDevice, VkPipelineLayout, *const c_void);
type FnCreateRenderPass = unsafe extern "system" fn(
    VkDevice,
    *const VkRenderPassCreateInfo,
    *const c_void,
    *mut VkRenderPass,
) -> VkResult;
type FnDestroyRenderPass = unsafe extern "system" fn(VkDevice, VkRenderPass, *const c_void);
type FnCreateFramebuffer = unsafe extern "system" fn(
    VkDevice,
    *const VkFramebufferCreateInfo,
    *const c_void,
    *mut VkFramebuffer,
) -> VkResult;
type FnDestroyFramebuffer = unsafe extern "system" fn(VkDevice, VkFramebuffer, *const c_void);
type FnCreateDescriptorPool = unsafe extern "system" fn(
    VkDevice,
    *const VkDescriptorPoolCreateInfo,
    *const c_void,
    *mut VkDescriptorPool,
) -> VkResult;
type FnDestroyDescriptorPool =
    unsafe extern "system" fn(VkDevice, VkDescriptorPool, *const c_void);
type FnAllocateDescriptorSets = unsafe extern "system" fn(
    VkDevice,
    *const VkDescriptorSetAllocateInfo,
    *mut VkDescriptorSet,
) -> VkResult;
type FnUpdateDescriptorSets = unsafe extern "system" fn(
    VkDevice,
    u32,
    *const VkWriteDescriptorSet,
    u32,
    *const c_void,
);
type FnCreateGraphicsPipelines = unsafe extern "system" fn(
    VkDevice,
    VkPipeline,
    u32,
    *const VkGraphicsPipelineCreateInfo,
    *const c_void,
    *mut VkPipeline,
) -> VkResult;
type FnDestroyPipeline = unsafe extern "system" fn(VkDevice, VkPipeline, *const c_void);
type FnCmdBindPipeline = unsafe extern "system" fn(VkCommandBuffer, i32, VkPipeline);
type FnCmdBindDescriptorSets = unsafe extern "system" fn(
    VkCommandBuffer,
    i32,
    VkPipelineLayout,
    u32,
    u32,
    *const VkDescriptorSet,
    u32,
    *const u32,
);
type FnCmdSetViewport =
    unsafe extern "system" fn(VkCommandBuffer, u32, u32, *const VkViewport);
type FnCmdSetScissor = unsafe extern "system" fn(VkCommandBuffer, u32, u32, *const VkRect2D);
type FnCmdPushConstants = unsafe extern "system" fn(
    VkCommandBuffer,
    VkPipelineLayout,
    u32,
    u32,
    u32,
    *const c_void,
);
type FnCmdDraw = unsafe extern "system" fn(VkCommandBuffer, u32, u32, u32, u32);
type FnCmdBeginRenderPass = unsafe extern "system" fn(
    VkCommandBuffer,
    *const VkRenderPassBeginInfo,
    i32,
);
type FnCmdEndRenderPass = unsafe extern "system" fn(VkCommandBuffer);

struct InstanceFns {
    destroy_instance: FnDestroyInstance,
    create_device: FnCreateDevice,
    destroy_device: FnDestroyDevice,
    enumerate_physical_devices: FnEnumeratePhysicalDevices,
    get_physical_device_properties: FnGetPhysicalDeviceProperties,
    get_physical_device_queue_family_properties: FnGetPhysicalDeviceQueueFamilyProperties,
    get_physical_device_memory_properties: FnGetPhysicalDeviceMemoryProperties,
    get_physical_device_surface_support_khr: FnGetPhysicalDeviceSurfaceSupportKhr,
    get_physical_device_surface_capabilities_khr: FnGetPhysicalDeviceSurfaceCapabilitiesKhr,
    get_physical_device_surface_formats_khr: FnGetPhysicalDeviceSurfaceFormatsKhr,
    get_physical_device_surface_present_modes_khr: FnGetPhysicalDeviceSurfacePresentModesKhr,
    destroy_surface_khr: FnDestroySurfaceKhr,
    get_device_proc_addr: FnGetDeviceProcAddr,
}

struct DeviceFns {
    get_device_queue: FnGetDeviceQueue,
    create_swapchain_khr: FnCreateSwapchainKhr,
    destroy_swapchain_khr: FnDestroySwapchainKhr,
    get_swapchain_images_khr: FnGetSwapchainImagesKhr,
    acquire_next_image_khr: FnAcquireNextImageKhr,
    queue_present_khr: FnQueuePresentKhr,
    create_semaphore: FnCreateSemaphore,
    destroy_semaphore: FnDestroySemaphore,
    create_fence: FnCreateFence,
    destroy_fence: FnDestroyFence,
    wait_for_fences: FnWaitForFences,
    reset_fences: FnResetFences,
    queue_submit: FnQueueSubmit,
    device_wait_idle: FnDeviceWaitIdle,
    create_command_pool: FnCreateCommandPool,
    destroy_command_pool: FnDestroyCommandPool,
    allocate_command_buffers: FnAllocateCommandBuffers,
    begin_command_buffer: FnBeginCommandBuffer,
    end_command_buffer: FnEndCommandBuffer,
    reset_command_buffer: FnResetCommandBuffer,
    create_buffer: FnCreateBuffer,
    destroy_buffer: FnDestroyBuffer,
    get_buffer_memory_requirements: FnGetBufferMemoryRequirements,
    allocate_memory: FnAllocateMemory,
    free_memory: FnFreeMemory,
    bind_buffer_memory: FnBindBufferMemory,
    map_memory: FnMapMemory,
    unmap_memory: FnUnmapMemory,
    flush_mapped_memory_ranges: FnFlushMappedMemoryRanges,
    cmd_pipeline_barrier: FnCmdPipelineBarrier,
    cmd_copy_buffer_to_image: FnCmdCopyBufferToImage,
    create_image: FnCreateImage,
    destroy_image: FnDestroyImage,
    get_image_memory_requirements: FnGetImageMemoryRequirements,
    bind_image_memory: FnBindImageMemory,
    create_image_view: FnCreateImageView,
    destroy_image_view: FnDestroyImageView,
    create_sampler: FnCreateSampler,
    destroy_sampler: FnDestroySampler,
    create_shader_module: FnCreateShaderModule,
    destroy_shader_module: FnDestroyShaderModule,
    create_descriptor_set_layout: FnCreateDescriptorSetLayout,
    destroy_descriptor_set_layout: FnDestroyDescriptorSetLayout,
    create_pipeline_layout: FnCreatePipelineLayout,
    destroy_pipeline_layout: FnDestroyPipelineLayout,
    create_render_pass: FnCreateRenderPass,
    destroy_render_pass: FnDestroyRenderPass,
    create_framebuffer: FnCreateFramebuffer,
    destroy_framebuffer: FnDestroyFramebuffer,
    create_descriptor_pool: FnCreateDescriptorPool,
    destroy_descriptor_pool: FnDestroyDescriptorPool,
    allocate_descriptor_sets: FnAllocateDescriptorSets,
    update_descriptor_sets: FnUpdateDescriptorSets,
    create_graphics_pipelines: FnCreateGraphicsPipelines,
    destroy_pipeline: FnDestroyPipeline,
    cmd_bind_pipeline: FnCmdBindPipeline,
    cmd_bind_descriptor_sets: FnCmdBindDescriptorSets,
    cmd_set_viewport: FnCmdSetViewport,
    cmd_set_scissor: FnCmdSetScissor,
    cmd_push_constants: FnCmdPushConstants,
    cmd_draw: FnCmdDraw,
    cmd_begin_render_pass: FnCmdBeginRenderPass,
    cmd_end_render_pass: FnCmdEndRenderPass,
}

unsafe fn load_instance_fn<T: Copy>(
    gipa: FnGetInstanceProcAddr,
    instance: VkInstance,
    name: &CStr,
) -> Option<T> {
    let ptr = gipa(instance, name.as_ptr());
    if ptr.is_null() {
        None
    } else {
        Some(transmute_copy(&ptr))
    }
}

impl InstanceFns {
    unsafe fn load(instance: VkInstance, gipa: FnGetInstanceProcAddr) -> Option<Self> {
        let destroy_instance: FnDestroyInstance =
            load_instance_fn(gipa, instance, c"vkDestroyInstance")?;
        // Load all required instance/device-level queries via vkGetInstanceProcAddr.
        let load = |name: &CStr| -> Option<*const c_void> {
            let ptr = gipa(instance, name.as_ptr());
            if ptr.is_null() {
                destroy_instance(instance, ptr::null());
                None
            } else {
                Some(ptr)
            }
        };
        let ptr = load(c"vkCreateDevice")?;
        let create_device: FnCreateDevice = transmute_copy(&ptr);
        let ptr = load(c"vkDestroyDevice")?;
        let destroy_device: FnDestroyDevice = transmute_copy(&ptr);
        let ptr = load(c"vkEnumeratePhysicalDevices")?;
        let enumerate_physical_devices: FnEnumeratePhysicalDevices = transmute_copy(&ptr);
        let ptr = load(c"vkGetPhysicalDeviceProperties")?;
        let get_physical_device_properties: FnGetPhysicalDeviceProperties = transmute_copy(&ptr);
        let ptr = load(c"vkGetPhysicalDeviceQueueFamilyProperties")?;
        let get_physical_device_queue_family_properties: FnGetPhysicalDeviceQueueFamilyProperties =
            transmute_copy(&ptr);
        let ptr = load(c"vkGetPhysicalDeviceMemoryProperties")?;
        let get_physical_device_memory_properties: FnGetPhysicalDeviceMemoryProperties =
            transmute_copy(&ptr);
        let ptr = load(c"vkGetPhysicalDeviceSurfaceSupportKHR")?;
        let get_physical_device_surface_support_khr: FnGetPhysicalDeviceSurfaceSupportKhr =
            transmute_copy(&ptr);
        let ptr = load(c"vkGetPhysicalDeviceSurfaceCapabilitiesKHR")?;
        let get_physical_device_surface_capabilities_khr: FnGetPhysicalDeviceSurfaceCapabilitiesKhr =
            transmute_copy(&ptr);
        let ptr = load(c"vkGetPhysicalDeviceSurfaceFormatsKHR")?;
        let get_physical_device_surface_formats_khr: FnGetPhysicalDeviceSurfaceFormatsKhr =
            transmute_copy(&ptr);
        let ptr = load(c"vkGetPhysicalDeviceSurfacePresentModesKHR")?;
        let get_physical_device_surface_present_modes_khr: FnGetPhysicalDeviceSurfacePresentModesKhr =
            transmute_copy(&ptr);
        let ptr = load(c"vkDestroySurfaceKHR")?;
        let destroy_surface_khr: FnDestroySurfaceKhr = transmute_copy(&ptr);
        let ptr = load(c"vkGetDeviceProcAddr")?;
        let get_device_proc_addr: FnGetDeviceProcAddr = transmute_copy(&ptr);
        Some(Self {
            destroy_instance,
            create_device,
            destroy_device,
            enumerate_physical_devices,
            get_physical_device_properties,
            get_physical_device_queue_family_properties,
            get_physical_device_memory_properties,
            get_physical_device_surface_support_khr,
            get_physical_device_surface_capabilities_khr,
            get_physical_device_surface_formats_khr,
            get_physical_device_surface_present_modes_khr,
            destroy_surface_khr,
            get_device_proc_addr,
        })
    }
}

impl DeviceFns {
    unsafe fn load(device: VkDevice, gdpa: FnGetDeviceProcAddr) -> Option<Self> {
        macro_rules! load {
            ($name:expr, $ty:ty) => {{
                let ptr = gdpa(device, $name.as_ptr());
                if ptr.is_null() {
                    return None;
                }
                let f: $ty = transmute_copy(&ptr);
                f
            }};
        }
        Some(Self {
            get_device_queue: load!(c"vkGetDeviceQueue", FnGetDeviceQueue),
            create_swapchain_khr: load!(c"vkCreateSwapchainKHR", FnCreateSwapchainKhr),
            destroy_swapchain_khr: load!(c"vkDestroySwapchainKHR", FnDestroySwapchainKhr),
            get_swapchain_images_khr: load!(c"vkGetSwapchainImagesKHR", FnGetSwapchainImagesKhr),
            acquire_next_image_khr: load!(c"vkAcquireNextImageKHR", FnAcquireNextImageKhr),
            queue_present_khr: load!(c"vkQueuePresentKHR", FnQueuePresentKhr),
            create_semaphore: load!(c"vkCreateSemaphore", FnCreateSemaphore),
            destroy_semaphore: load!(c"vkDestroySemaphore", FnDestroySemaphore),
            create_fence: load!(c"vkCreateFence", FnCreateFence),
            destroy_fence: load!(c"vkDestroyFence", FnDestroyFence),
            wait_for_fences: load!(c"vkWaitForFences", FnWaitForFences),
            reset_fences: load!(c"vkResetFences", FnResetFences),
            queue_submit: load!(c"vkQueueSubmit", FnQueueSubmit),
            device_wait_idle: load!(c"vkDeviceWaitIdle", FnDeviceWaitIdle),
            create_command_pool: load!(c"vkCreateCommandPool", FnCreateCommandPool),
            destroy_command_pool: load!(c"vkDestroyCommandPool", FnDestroyCommandPool),
            allocate_command_buffers: load!(
                c"vkAllocateCommandBuffers",
                FnAllocateCommandBuffers
            ),
            begin_command_buffer: load!(c"vkBeginCommandBuffer", FnBeginCommandBuffer),
            end_command_buffer: load!(c"vkEndCommandBuffer", FnEndCommandBuffer),
            reset_command_buffer: load!(c"vkResetCommandBuffer", FnResetCommandBuffer),
            create_buffer: load!(c"vkCreateBuffer", FnCreateBuffer),
            destroy_buffer: load!(c"vkDestroyBuffer", FnDestroyBuffer),
            get_buffer_memory_requirements: load!(
                c"vkGetBufferMemoryRequirements",
                FnGetBufferMemoryRequirements
            ),
            allocate_memory: load!(c"vkAllocateMemory", FnAllocateMemory),
            free_memory: load!(c"vkFreeMemory", FnFreeMemory),
            bind_buffer_memory: load!(c"vkBindBufferMemory", FnBindBufferMemory),
            map_memory: load!(c"vkMapMemory", FnMapMemory),
            unmap_memory: load!(c"vkUnmapMemory", FnUnmapMemory),
            flush_mapped_memory_ranges: load!(
                c"vkFlushMappedMemoryRanges",
                FnFlushMappedMemoryRanges
            ),
            cmd_pipeline_barrier: load!(c"vkCmdPipelineBarrier", FnCmdPipelineBarrier),
            cmd_copy_buffer_to_image: load!(
                c"vkCmdCopyBufferToImage",
                FnCmdCopyBufferToImage
            ),
            create_image: load!(c"vkCreateImage", FnCreateImage),
            destroy_image: load!(c"vkDestroyImage", FnDestroyImage),
            get_image_memory_requirements: load!(
                c"vkGetImageMemoryRequirements",
                FnGetImageMemoryRequirements
            ),
            bind_image_memory: load!(c"vkBindImageMemory", FnBindImageMemory),
            create_image_view: load!(c"vkCreateImageView", FnCreateImageView),
            destroy_image_view: load!(c"vkDestroyImageView", FnDestroyImageView),
            create_sampler: load!(c"vkCreateSampler", FnCreateSampler),
            destroy_sampler: load!(c"vkDestroySampler", FnDestroySampler),
            create_shader_module: load!(c"vkCreateShaderModule", FnCreateShaderModule),
            destroy_shader_module: load!(c"vkDestroyShaderModule", FnDestroyShaderModule),
            create_descriptor_set_layout: load!(
                c"vkCreateDescriptorSetLayout",
                FnCreateDescriptorSetLayout
            ),
            destroy_descriptor_set_layout: load!(
                c"vkDestroyDescriptorSetLayout",
                FnDestroyDescriptorSetLayout
            ),
            create_pipeline_layout: load!(c"vkCreatePipelineLayout", FnCreatePipelineLayout),
            destroy_pipeline_layout: load!(
                c"vkDestroyPipelineLayout",
                FnDestroyPipelineLayout
            ),
            create_render_pass: load!(c"vkCreateRenderPass", FnCreateRenderPass),
            destroy_render_pass: load!(c"vkDestroyRenderPass", FnDestroyRenderPass),
            create_framebuffer: load!(c"vkCreateFramebuffer", FnCreateFramebuffer),
            destroy_framebuffer: load!(c"vkDestroyFramebuffer", FnDestroyFramebuffer),
            create_descriptor_pool: load!(c"vkCreateDescriptorPool", FnCreateDescriptorPool),
            destroy_descriptor_pool: load!(
                c"vkDestroyDescriptorPool",
                FnDestroyDescriptorPool
            ),
            allocate_descriptor_sets: load!(
                c"vkAllocateDescriptorSets",
                FnAllocateDescriptorSets
            ),
            update_descriptor_sets: load!(c"vkUpdateDescriptorSets", FnUpdateDescriptorSets),
            create_graphics_pipelines: load!(
                c"vkCreateGraphicsPipelines",
                FnCreateGraphicsPipelines
            ),
            destroy_pipeline: load!(c"vkDestroyPipeline", FnDestroyPipeline),
            cmd_bind_pipeline: load!(c"vkCmdBindPipeline", FnCmdBindPipeline),
            cmd_bind_descriptor_sets: load!(
                c"vkCmdBindDescriptorSets",
                FnCmdBindDescriptorSets
            ),
            cmd_set_viewport: load!(c"vkCmdSetViewport", FnCmdSetViewport),
            cmd_set_scissor: load!(c"vkCmdSetScissor", FnCmdSetScissor),
            cmd_push_constants: load!(c"vkCmdPushConstants", FnCmdPushConstants),
            cmd_draw: load!(c"vkCmdDraw", FnCmdDraw),
            cmd_begin_render_pass: load!(c"vkCmdBeginRenderPass", FnCmdBeginRenderPass),
            cmd_end_render_pass: load!(c"vkCmdEndRenderPass", FnCmdEndRenderPass),
        })
    }
}

unsafe fn select_surface_format(
    ifns: &InstanceFns,
    physical_device: VkPhysicalDevice,
    surface: VkSurfaceKHR,
) -> Option<(i32, i32)> {
    let mut count: u32 = 0;
    if (ifns.get_physical_device_surface_formats_khr)(
        physical_device,
        surface,
        &mut count,
        ptr::null_mut(),
    ) != VK_SUCCESS
        || count == 0
    {
        return None;
    }
    let zero = VkSurfaceFormatKhr {
        format: 0,
        color_space: 0,
    };
    let mut formats = vec![zero; count as usize];
    let res = (ifns.get_physical_device_surface_formats_khr)(
        physical_device,
        surface,
        &mut count,
        formats.as_mut_ptr(),
    );
    if res != VK_SUCCESS && res != VK_INCOMPLETE {
        return None;
    }
    let n = (count as usize).min(formats.len());
    formats.truncate(n);
    for wanted_format in [VK_FORMAT_B8G8R8A8_UNORM, VK_FORMAT_B8G8R8A8_SRGB] {
        if let Some(f) = formats
            .iter()
            .find(|f| f.format == wanted_format && f.color_space == VK_COLOR_SPACE_SRGB_NONLINEAR_KHR)
        {
            return Some((f.format, f.color_space));
        }
    }
    for wanted_format in [VK_FORMAT_B8G8R8A8_UNORM, VK_FORMAT_B8G8R8A8_SRGB] {
        if let Some(f) = formats.iter().find(|f| f.format == wanted_format) {
            return Some((f.format, f.color_space));
        }
    }
    None
}

/// Choose a present mode from the surface's supported list.
/// VSync ON prefers FIFO (blocking vblank, guaranteed by the Vulkan spec);
/// VSync OFF preserves the legacy non-blocking preference order.
fn choose_present_mode(modes: &[i32], vsync: bool) -> Option<i32> {
    let preference: &[i32] = if vsync {
        &[VK_PRESENT_MODE_FIFO_KHR, VK_PRESENT_MODE_FIFO_RELAXED_KHR]
    } else {
        &[
            VK_PRESENT_MODE_MAILBOX_KHR,
            VK_PRESENT_MODE_IMMEDIATE_KHR,
            VK_PRESENT_MODE_FIFO_RELAXED_KHR,
            VK_PRESENT_MODE_FIFO_KHR,
        ]
    };
    for &wanted in preference {
        if modes.contains(&wanted) {
            return Some(wanted);
        }
    }
    modes.first().copied()
}

unsafe fn select_present_mode(
    ifns: &InstanceFns,
    physical_device: VkPhysicalDevice,
    surface: VkSurfaceKHR,
    vsync: bool,
) -> Option<i32> {
    let mut count: u32 = 0;
    if (ifns.get_physical_device_surface_present_modes_khr)(
        physical_device,
        surface,
        &mut count,
        ptr::null_mut(),
    ) != VK_SUCCESS
        || count == 0
    {
        return None;
    }
    let mut modes = vec![0i32; count as usize];
    let res = (ifns.get_physical_device_surface_present_modes_khr)(
        physical_device,
        surface,
        &mut count,
        modes.as_mut_ptr(),
    );
    if res != VK_SUCCESS && res != VK_INCOMPLETE {
        return None;
    }
    let n = (count as usize).min(modes.len());
    modes.truncate(n);
    choose_present_mode(&modes, vsync)
}

unsafe fn pick_physical_device(
    instance: VkInstance,
    ifns: &InstanceFns,
    surface: VkSurfaceKHR,
) -> Option<(VkPhysicalDevice, u32, VkPhysicalDeviceMemoryProperties)> {
    let mut count: u32 = 0;
    if (ifns.enumerate_physical_devices)(instance, &mut count, ptr::null_mut()) != VK_SUCCESS
        || count == 0
    {
        return None;
    }
    let mut devices = vec![ptr::null_mut::<c_void>(); count as usize];
    let res = (ifns.enumerate_physical_devices)(instance, &mut count, devices.as_mut_ptr());
    if res != VK_SUCCESS && res != VK_INCOMPLETE {
        return None;
    }
    let n = (count as usize).min(devices.len());
    devices.truncate(n);
    let mut best: Option<(u8, VkPhysicalDevice, u32, VkPhysicalDeviceMemoryProperties)> = None;
    for physical_device in devices {
        let mut caps: VkSurfaceCapabilitiesKhr = zeroed();
        if (ifns.get_physical_device_surface_capabilities_khr)(
            physical_device,
            surface,
            &mut caps,
        ) != VK_SUCCESS
        {
            continue;
        }
        if caps.supported_usage_flags & VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT == 0 {
            continue;
        }
        if caps.max_image_extent.width == 0 || caps.max_image_extent.height == 0 {
            continue;
        }
        if select_surface_format(ifns, physical_device, surface).is_none() {
            continue;
        }
        if select_present_mode(ifns, physical_device, surface, false).is_none() {
            continue;
        }
        let mut memory_props: VkPhysicalDeviceMemoryProperties = zeroed();
        (ifns.get_physical_device_memory_properties)(physical_device, &mut memory_props);
        let mut queue_count: u32 = 0;
        (ifns.get_physical_device_queue_family_properties)(
            physical_device,
            &mut queue_count,
            ptr::null_mut(),
        );
        if queue_count == 0 {
            continue;
        }
        let zero_q: VkQueueFamilyProperties = zeroed();
        let mut queue_props = vec![zero_q; queue_count as usize];
        (ifns.get_physical_device_queue_family_properties)(
            physical_device,
            &mut queue_count,
            queue_props.as_mut_ptr(),
        );
        let qn = (queue_count as usize).min(queue_props.len());
        let mut graphics_queue = None;
        for (index, props) in queue_props.iter().take(qn).enumerate() {
            if props.queue_flags & VK_QUEUE_GRAPHICS_BIT == 0 || props.queue_count == 0 {
                continue;
            }
            let mut supported: u32 = 0;
            if (ifns.get_physical_device_surface_support_khr)(
                physical_device,
                index as u32,
                surface,
                &mut supported,
            ) == VK_SUCCESS
                && supported != 0
            {
                graphics_queue = Some(index as u32);
                break;
            }
        }
        let Some(queue_family_index) = graphics_queue else {
            continue;
        };
        let mut dev_props: VkPhysicalDeviceProperties = zeroed();
        (ifns.get_physical_device_properties)(physical_device, &mut dev_props);
        let rank: u8 = match dev_props.device_type {
            VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU => 0,
            VK_PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU => 1,
            VK_PHYSICAL_DEVICE_TYPE_VIRTUAL_GPU => 2,
            VK_PHYSICAL_DEVICE_TYPE_OTHER => 3,
            VK_PHYSICAL_DEVICE_TYPE_CPU => 4,
            _ => 5,
        };
        if best.as_ref().map_or(true, |(best_rank, _, _, _)| rank < *best_rank) {
            best = Some((rank, physical_device, queue_family_index, memory_props));
            if rank == 0 {
                break;
            }
        }
    }
    best.map(|(_, dev, q, mem)| (dev, q, mem))
}

use super::GpuPresentResult;

#[cfg(target_os = "windows")]
enum SurfaceTarget {
    Win32(*mut c_void),
}

#[cfg(target_os = "linux")]
enum SurfaceTarget {
    Xlib { display: *mut c_void, window: std::ffi::c_ulong },
}

#[cfg(target_os = "windows")]
unsafe fn create_surface(
    gipa: FnGetInstanceProcAddr,
    instance: VkInstance,
    target: SurfaceTarget,
) -> Option<VkSurfaceKHR> {
    let SurfaceTarget::Win32(hwnd) = target;
    let create_surface: FnCreateSurfaceKhr = load_instance_fn(gipa, instance, c"vkCreateWin32SurfaceKHR")?;
    let info = VkWin32SurfaceCreateInfoKhr {
        s_type: VK_STRUCTURE_TYPE_WIN32_SURFACE_CREATE_INFO_KHR,
        p_next: ptr::null(),
        flags: 0,
        hinstance: loader::module_handle(),
        hwnd,
    };
    let mut surface: VkSurfaceKHR = 0;
    if create_surface(instance, &info, ptr::null(), &mut surface) == VK_SUCCESS && surface != 0 {
        Some(surface)
    } else {
        None
    }
}

#[cfg(target_os = "linux")]
unsafe fn create_surface(
    gipa: FnGetInstanceProcAddr,
    instance: VkInstance,
    target: SurfaceTarget,
) -> Option<VkSurfaceKHR> {
    let SurfaceTarget::Xlib { display, window } = target;
    let create_surface: FnCreateSurfaceKhr = load_instance_fn(gipa, instance, c"vkCreateXlibSurfaceKHR")?;
    let info = VkXlibSurfaceCreateInfoKhr {
        s_type: VK_STRUCTURE_TYPE_XLIB_SURFACE_CREATE_INFO_KHR,
        p_next: ptr::null(),
        flags: 0,
        dpy: display,
        window,
    };
    let mut surface: VkSurfaceKHR = 0;
    if create_surface(instance, &info, ptr::null(), &mut surface) == VK_SUCCESS && surface != 0 {
        Some(surface)
    } else {
        None
    }
}

fn find_memory_type(
    props: &VkPhysicalDeviceMemoryProperties,
    type_bits: u32,
    required: u32,
    optional: u32,
) -> Option<(u32, bool)> {
    let mut fallback = None;
    let count = props.memory_type_count.min(MAX_MEMORY_TYPES as u32) as usize;
    for i in 0..count {
        if type_bits & (1u32 << i) == 0 {
            continue;
        }
        let flags = props.memory_types[i].property_flags;
        if flags & required != required {
            continue;
        }
        if flags & optional == optional {
            return Some((i as u32, true));
        }
        if fallback.is_none() {
            fallback = Some((i as u32, false));
        }
    }
    fallback
}

/// Pick host-visible memory for the CPU-written staging buffer.
///
/// Uploads are purely sequential write-only CPU copies (~8 MB/frame at 1080p).
/// Writing to `HOST_CACHED` memory triggers RFO cache-line fills and evicts
/// hot software-renderer data from L2/L3 every frame, while device-local PCIe
/// BAR heaps are often small/contended. Prefer uncached write-combining
/// coherent system RAM first, fall back to cached system RAM (e.g. on UMA/iGPU
/// drivers), and keep device-local BAR heaps last.
fn find_staging_memory_type(
    props: &VkPhysicalDeviceMemoryProperties,
    type_bits: u32,
) -> Option<(u32, bool)> {
    let mut best: Option<(u32, bool, u8)> = None;
    let count = props.memory_type_count.min(MAX_MEMORY_TYPES as u32) as usize;
    for i in 0..count {
        if type_bits & (1u32 << i) == 0 {
            continue;
        }
        let flags = props.memory_types[i].property_flags;
        if flags & VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT == 0 {
            continue;
        }
        let cached = flags & VK_MEMORY_PROPERTY_HOST_CACHED_BIT != 0;
        let coherent = flags & VK_MEMORY_PROPERTY_HOST_COHERENT_BIT != 0;
        let device_local = flags & VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT != 0;
        let rank = match (device_local, cached, coherent) {
            (false, false, true) => 0,
            (false, true, true) => 1,
            (false, false, false) => 2,
            (false, true, false) => 3,
            (true, false, true) => 4,
            (true, true, true) => 5,
            (true, false, false) => 6,
            (true, true, false) => 7,
        };
        if best.map_or(true, |(_, _, r)| rank < r) {
            best = Some((i as u32, coherent, rank));
        }
    }
    best.map(|(idx, coherent, _)| (idx, coherent))
}

struct FrameSlot {
    command_buffer: VkCommandBuffer,
    fence: VkFence,
    fence_pending: bool,
    acquire_semaphore: VkSemaphore,

    staging_buffer: VkBuffer,
    staging_memory: VkDeviceMemory,
    staging_mapped: *mut c_void,
    staging_size: u64,
    staging_coherent: bool,

    src_image: VkImage,
    src_memory: VkDeviceMemory,
    src_view: VkImageView,
    src_width: usize,
    src_height: usize,
    descriptor_nearest: VkDescriptorSet,
    descriptor_smooth: VkDescriptorSet,
}

impl FrameSlot {
    const fn empty() -> Self {
        Self {
            command_buffer: ptr::null_mut(),
            fence: 0,
            fence_pending: false,
            acquire_semaphore: 0,
            staging_buffer: 0,
            staging_memory: 0,
            staging_mapped: ptr::null_mut(),
            staging_size: 0,
            staging_coherent: false,
            src_image: 0,
            src_memory: 0,
            src_view: 0,
            src_width: 0,
            src_height: 0,
            descriptor_nearest: 0,
            descriptor_smooth: 0,
        }
    }
}

pub struct VulkanPresenter {
    _library: VulkanLibrary,
    instance: VkInstance,
    physical_device: VkPhysicalDevice,
    device: VkDevice,
    queue: VkQueue,
    queue_family_index: u32,
    surface: VkSurfaceKHR,
    instance_fns: InstanceFns,
    device_fns: DeviceFns,
    memory_props: VkPhysicalDeviceMemoryProperties,

    swapchain: VkSwapchainKHR,
    swapchain_format: i32,
    swapchain_color_space: i32,
    swapchain_extent: VkExtent2D,
    /// Swapchain images can be uploaded directly with `vkCmdCopyBufferToImage`
    /// for exact full-target identity frames (UNORM format, opaque composite
    /// alpha, and `TRANSFER_DST` usage supported by the surface).
    swapchain_direct_upload: bool,
    present_mode: i32,
    /// Desired vsync state; FIFO when true, legacy non-blocking modes when off.
    vsync: bool,
    images: Vec<VkImage>,
    /// Tracks which frame slot last submitted work referencing each swapchain
    /// image so two in-flight frames never race on the same swapchain image or
    /// its `render_finished` semaphore.
    image_in_flight: Vec<Option<usize>>,
    render_finished: Vec<VkSemaphore>,
    needs_recreate: bool,

    command_pool: VkCommandPool,
    frames: [FrameSlot; FRAMES_IN_FLIGHT],
    frame_index: usize,

    // GPU scaling pipeline resources.
    vertex_shader: VkShaderModule,
    fragment_shader_nearest: VkShaderModule,
    fragment_shader_smooth: VkShaderModule,
    descriptor_set_layout: VkDescriptorSetLayout,
    pipeline_layout: VkPipelineLayout,
    descriptor_pool: VkDescriptorPool,
    sampler_nearest: VkSampler,
    sampler_smooth: VkSampler,
    render_pass: VkRenderPass,
    /// Same attachment format/subpass as `render_pass` but with
    /// `LOAD_OP_DONT_CARE`; used when the fullscreen triangle covers the
    /// entire target and the load/clear is redundant.
    render_pass_full: VkRenderPass,
    render_pass_format: i32,
    pipeline_nearest: VkPipeline,
    pipeline_smooth: VkPipeline,
    swapchain_views: Vec<VkImageView>,
    framebuffers: Vec<VkFramebuffer>,
}

impl VulkanPresenter {
    #[cfg(target_os = "windows")]
    pub fn new_win32(
        hwnd: *mut c_void,
        width: usize,
        height: usize,
    ) -> Option<Self> {
        if hwnd.is_null() {
            return None;
        }
        unsafe { Self::new_with_surface(SurfaceTarget::Win32(hwnd), width, height) }
    }

    #[cfg(target_os = "linux")]
    pub fn new_xlib(
        display: *mut c_void,
        window: std::ffi::c_ulong,
        width: usize,
        height: usize,
    ) -> Option<Self> {
        if display.is_null() || window == 0 {
            return None;
        }
        unsafe {
            Self::new_with_surface(
                SurfaceTarget::Xlib { display, window },
                width,
                height,
            )
        }
    }

    unsafe fn new_with_surface(
        target: SurfaceTarget,
        width: usize,
        height: usize,
    ) -> Option<Self> {
        if width == 0 || height == 0 || width > 16384 || height > 16384 {
            return None;
        }
        let library = match VulkanLibrary::open() {
            Some(lib) => lib,
            None => {
                eprintln!("vudu_platform: Vulkan loader unavailable");
                return None;
            }
        };
        let Some(gipa): Option<FnGetInstanceProcAddr> = library.symbol(c"vkGetInstanceProcAddr") else {
            eprintln!("vudu_platform: Vulkan vkGetInstanceProcAddr missing");
            return None;
        };
        let create_instance_ptr = gipa(ptr::null_mut(), c"vkCreateInstance".as_ptr());
        if create_instance_ptr.is_null() {
            eprintln!("vudu_platform: Vulkan vkCreateInstance missing");
            return None;
        }
        let create_instance: FnCreateInstance = transmute_copy(&create_instance_ptr);

        let surface_ext = b"VK_KHR_surface\0";
        #[cfg(target_os = "windows")]
        let platform_ext = b"VK_KHR_win32_surface\0";
        #[cfg(target_os = "linux")]
        let platform_ext = b"VK_KHR_xlib_surface\0";
        let extensions: [*const c_char; 2] = [
            surface_ext.as_ptr() as *const c_char,
            platform_ext.as_ptr() as *const c_char,
        ];
        let app_info = VkApplicationInfo {
            s_type: VK_STRUCTURE_TYPE_APPLICATION_INFO,
            p_next: ptr::null(),
            p_application_name: b"Vudu\0".as_ptr() as *const c_char,
            application_version: 1,
            p_engine_name: b"Vudu\0".as_ptr() as *const c_char,
            engine_version: 1,
            api_version: VK_API_VERSION_1_0,
        };
        let instance_info = VkInstanceCreateInfo {
            s_type: VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO,
            p_next: ptr::null(),
            flags: 0,
            p_application_info: &app_info,
            enabled_layer_count: 0,
            pp_enabled_layer_names: ptr::null(),
            enabled_extension_count: extensions.len() as u32,
            pp_enabled_extension_names: extensions.as_ptr(),
        };
        let mut instance: VkInstance = ptr::null_mut();
        if create_instance(&instance_info, ptr::null(), &mut instance) != VK_SUCCESS
            || instance.is_null()
        {
            eprintln!("vudu_platform: Vulkan vkCreateInstance failed");
            return None;
        }
        let instance_fns = match InstanceFns::load(instance, gipa) {
            Some(fns) => fns,
            None => {
                eprintln!("vudu_platform: Vulkan instance function load failed");
                return None;
            }
        };
        let surface = match create_surface(gipa, instance, target) {
            Some(surface) => surface,
            None => {
                eprintln!("vudu_platform: Vulkan surface creation failed");
                (instance_fns.destroy_instance)(instance, ptr::null());
                return None;
            }
        };
        let (physical_device, queue_family_index, memory_props) =
            match pick_physical_device(instance, &instance_fns, surface) {
                Some(picked) => picked,
                None => {
                    eprintln!("vudu_platform: Vulkan physical device selection failed");
                    (instance_fns.destroy_surface_khr)(instance, surface, ptr::null());
                    (instance_fns.destroy_instance)(instance, ptr::null());
                    return None;
                }
            };
        let queue_priority: f32 = 1.0;
        let queue_info = VkDeviceQueueCreateInfo {
            s_type: VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO,
            p_next: ptr::null(),
            flags: 0,
            queue_family_index,
            queue_count: 1,
            p_queue_priorities: &queue_priority,
        };
        let device_ext_name = b"VK_KHR_swapchain\0";
        let device_extensions: [*const c_char; 1] = [device_ext_name.as_ptr() as *const c_char];
        let device_info = VkDeviceCreateInfo {
            s_type: VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO,
            p_next: ptr::null(),
            flags: 0,
            queue_create_info_count: 1,
            p_queue_create_infos: &queue_info,
            enabled_layer_count: 0,
            pp_enabled_layer_names: ptr::null(),
            enabled_extension_count: device_extensions.len() as u32,
            pp_enabled_extension_names: device_extensions.as_ptr(),
            p_enabled_features: ptr::null(),
        };
        let mut device: VkDevice = ptr::null_mut();
        if (instance_fns.create_device)(
            physical_device,
            &device_info,
            ptr::null(),
            &mut device,
        ) != VK_SUCCESS
            || device.is_null()
        {
            eprintln!("vudu_platform: Vulkan vkCreateDevice failed");
            (instance_fns.destroy_surface_khr)(instance, surface, ptr::null());
            (instance_fns.destroy_instance)(instance, ptr::null());
            return None;
        }
        let device_fns = match DeviceFns::load(device, instance_fns.get_device_proc_addr) {
            Some(fns) => fns,
            None => {
                eprintln!("vudu_platform: Vulkan device function load failed");
                (instance_fns.destroy_device)(device, ptr::null());
                (instance_fns.destroy_surface_khr)(instance, surface, ptr::null());
                (instance_fns.destroy_instance)(instance, ptr::null());
                return None;
            }
        };
        let mut queue: VkQueue = ptr::null_mut();
        (device_fns.get_device_queue)(device, queue_family_index, 0, &mut queue);
        if queue.is_null() {
            eprintln!("vudu_platform: Vulkan device queue missing");
            (instance_fns.destroy_device)(device, ptr::null());
            (instance_fns.destroy_surface_khr)(instance, surface, ptr::null());
            (instance_fns.destroy_instance)(instance, ptr::null());
            return None;
        }
        let mut presenter = Self {
            _library: library,
            instance,
            physical_device,
            device,
            queue,
            queue_family_index,
            surface,
            instance_fns,
            device_fns,
            memory_props,
            swapchain: 0,
            swapchain_format: 0,
            swapchain_color_space: 0,
            swapchain_extent: VkExtent2D {
                width: 0,
                height: 0,
            },
            swapchain_direct_upload: false,
            present_mode: 0,
            vsync: false,
            images: Vec::new(),
            image_in_flight: Vec::new(),
            render_finished: Vec::new(),
            needs_recreate: false,
            command_pool: 0,
            frames: [FrameSlot::empty(), FrameSlot::empty()],
            frame_index: 0,
            vertex_shader: 0,
            fragment_shader_nearest: 0,
            fragment_shader_smooth: 0,
            descriptor_set_layout: 0,
            pipeline_layout: 0,
            descriptor_pool: 0,
            sampler_nearest: 0,
            sampler_smooth: 0,
            render_pass: 0,
            render_pass_full: 0,
            render_pass_format: 0,
            pipeline_nearest: 0,
            pipeline_smooth: 0,
            swapchain_views: Vec::new(),
            framebuffers: Vec::new(),
        };
        if !presenter.create_command_resources() {
            eprintln!("vudu_platform: Vulkan command resource creation failed");
            return None;
        }
        if !presenter.create_graphics_resources() {
            eprintln!("vudu_platform: Vulkan graphics pipeline resource creation failed");
            return None;
        }
        match presenter.rebuild_swapchain(width, height) {
            Ok(()) => Some(presenter),
            // The surface size can still be settling (for example an async
            // fullscreen switch). Keep the presenter and retry swap-chain
            // creation on the next frame; the software path covers the gap.
            Err(GpuPresentResult::Fallback) => Some(presenter),
            Err(_) => {
                eprintln!("vudu_platform: Vulkan initial swapchain failed");
                None
            }
        }
    }

    unsafe fn create_command_resources(&mut self) -> bool {
        let pool_info = VkCommandPoolCreateInfo {
            s_type: VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO,
            p_next: ptr::null(),
            flags: VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT,
            queue_family_index: self.queue_family_index,
        };
        if (self.device_fns.create_command_pool)(
            self.device,
            &pool_info,
            ptr::null(),
            &mut self.command_pool,
        ) != VK_SUCCESS
            || self.command_pool == 0
        {
            return false;
        }
        let alloc_info = VkCommandBufferAllocateInfo {
            s_type: VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO,
            p_next: ptr::null(),
            command_pool: self.command_pool,
            level: VK_COMMAND_BUFFER_LEVEL_PRIMARY,
            command_buffer_count: FRAMES_IN_FLIGHT as u32,
        };
        let mut command_buffers: [VkCommandBuffer; FRAMES_IN_FLIGHT] =
            [ptr::null_mut(); FRAMES_IN_FLIGHT];
        if (self.device_fns.allocate_command_buffers)(
            self.device,
            &alloc_info,
            command_buffers.as_mut_ptr(),
        ) != VK_SUCCESS
        {
            return false;
        }
        let fence_info = VkFenceCreateInfo {
            s_type: VK_STRUCTURE_TYPE_FENCE_CREATE_INFO,
            p_next: ptr::null(),
            flags: 0,
        };
        let semaphore_info = VkSemaphoreCreateInfo {
            s_type: VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO,
            p_next: ptr::null(),
            flags: 0,
        };
        for slot in 0..FRAMES_IN_FLIGHT {
            if command_buffers[slot].is_null() {
                return false;
            }
            self.frames[slot].command_buffer = command_buffers[slot];
            if (self.device_fns.create_fence)(
                self.device,
                &fence_info,
                ptr::null(),
                &mut self.frames[slot].fence,
            ) != VK_SUCCESS
                || self.frames[slot].fence == 0
            {
                return false;
            }
            if (self.device_fns.create_semaphore)(
                self.device,
                &semaphore_info,
                ptr::null(),
                &mut self.frames[slot].acquire_semaphore,
            ) != VK_SUCCESS
                || self.frames[slot].acquire_semaphore == 0
            {
                return false;
            }
        }
        true
    }

    unsafe fn create_shader_module_from_spv(&self, code: &[u32]) -> Option<VkShaderModule> {
        let info = VkShaderModuleCreateInfo {
            s_type: VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO,
            p_next: ptr::null(),
            flags: 0,
            code_size: code.len() * size_of::<u32>(),
            p_code: code.as_ptr(),
        };
        let mut module: VkShaderModule = 0;
        if (self.device_fns.create_shader_module)(
            self.device,
            &info,
            ptr::null(),
            &mut module,
        ) == VK_SUCCESS
            && module != 0
        {
            Some(module)
        } else {
            None
        }
    }

    unsafe fn create_graphics_resources(&mut self) -> bool {
        let Some(vs) = self.create_shader_module_from_spv(&VS_FULLSCREEN_SPV) else {
            return false;
        };
        self.vertex_shader = vs;
        let Some(ps_nearest) = self.create_shader_module_from_spv(&PS_NEAREST_SPV) else {
            return false;
        };
        self.fragment_shader_nearest = ps_nearest;
        let Some(ps_smooth) = self.create_shader_module_from_spv(&PS_SMOOTH_SPV) else {
            return false;
        };
        self.fragment_shader_smooth = ps_smooth;

        let bindings = [
            VkDescriptorSetLayoutBinding {
                binding: 0,
                descriptor_type: VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE,
                descriptor_count: 1,
                stage_flags: VK_SHADER_STAGE_FRAGMENT_BIT,
                p_immutable_samplers: ptr::null(),
            },
            VkDescriptorSetLayoutBinding {
                binding: 1,
                descriptor_type: VK_DESCRIPTOR_TYPE_SAMPLER,
                descriptor_count: 1,
                stage_flags: VK_SHADER_STAGE_FRAGMENT_BIT,
                p_immutable_samplers: ptr::null(),
            },
        ];
        let set_layout_info = VkDescriptorSetLayoutCreateInfo {
            s_type: VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO,
            p_next: ptr::null(),
            flags: 0,
            binding_count: bindings.len() as u32,
            p_bindings: bindings.as_ptr(),
        };
        if (self.device_fns.create_descriptor_set_layout)(
            self.device,
            &set_layout_info,
            ptr::null(),
            &mut self.descriptor_set_layout,
        ) != VK_SUCCESS
            || self.descriptor_set_layout == 0
        {
            return false;
        }

        let set_layouts = [self.descriptor_set_layout];
        let push_range = VkPushConstantRange {
            stage_flags: VK_SHADER_STAGE_FRAGMENT_BIT,
            offset: 0,
            size: 16,
        };
        let pipeline_layout_info = VkPipelineLayoutCreateInfo {
            s_type: VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO,
            p_next: ptr::null(),
            flags: 0,
            set_layout_count: 1,
            p_set_layouts: set_layouts.as_ptr(),
            push_constant_range_count: 1,
            p_push_constant_ranges: &push_range,
        };
        if (self.device_fns.create_pipeline_layout)(
            self.device,
            &pipeline_layout_info,
            ptr::null(),
            &mut self.pipeline_layout,
        ) != VK_SUCCESS
            || self.pipeline_layout == 0
        {
            return false;
        }

        let make_sampler_desc = |filter: i32| VkSamplerCreateInfo {
            s_type: VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO,
            p_next: ptr::null(),
            flags: 0,
            mag_filter: filter,
            min_filter: filter,
            mipmap_mode: VK_SAMPLER_MIPMAP_MODE_NEAREST,
            address_mode_u: VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE,
            address_mode_v: VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE,
            address_mode_w: VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE,
            mip_lod_bias: 0.0,
            anisotropy_enable: 0,
            max_anisotropy: 1.0,
            compare_enable: 0,
            compare_op: VK_COMPARE_OP_NEVER,
            min_lod: 0.0,
            max_lod: 0.0,
            border_color: VK_BORDER_COLOR_FLOAT_OPAQUE_BLACK,
            unnormalized_coordinates: 0,
        };
        let nearest_desc = make_sampler_desc(VK_FILTER_NEAREST);
        if (self.device_fns.create_sampler)(
            self.device,
            &nearest_desc,
            ptr::null(),
            &mut self.sampler_nearest,
        ) != VK_SUCCESS
            || self.sampler_nearest == 0
        {
            return false;
        }
        let linear_desc = make_sampler_desc(VK_FILTER_LINEAR);
        if (self.device_fns.create_sampler)(
            self.device,
            &linear_desc,
            ptr::null(),
            &mut self.sampler_smooth,
        ) != VK_SUCCESS
            || self.sampler_smooth == 0
        {
            return false;
        }

        const TOTAL_SETS: usize = FRAMES_IN_FLIGHT * 2;
        let pool_sizes = [
            VkDescriptorPoolSize {
                descriptor_type: VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE,
                descriptor_count: TOTAL_SETS as u32,
            },
            VkDescriptorPoolSize {
                descriptor_type: VK_DESCRIPTOR_TYPE_SAMPLER,
                descriptor_count: TOTAL_SETS as u32,
            },
        ];
        let pool_info = VkDescriptorPoolCreateInfo {
            s_type: VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO,
            p_next: ptr::null(),
            flags: 0,
            max_sets: TOTAL_SETS as u32,
            pool_size_count: pool_sizes.len() as u32,
            p_pool_sizes: pool_sizes.as_ptr(),
        };
        if (self.device_fns.create_descriptor_pool)(
            self.device,
            &pool_info,
            ptr::null(),
            &mut self.descriptor_pool,
        ) != VK_SUCCESS
            || self.descriptor_pool == 0
        {
            return false;
        }
        let layouts = [self.descriptor_set_layout; TOTAL_SETS];
        let alloc_info = VkDescriptorSetAllocateInfo {
            s_type: VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO,
            p_next: ptr::null(),
            descriptor_pool: self.descriptor_pool,
            descriptor_set_count: TOTAL_SETS as u32,
            p_set_layouts: layouts.as_ptr(),
        };
        let mut sets: [VkDescriptorSet; TOTAL_SETS] = [0; TOTAL_SETS];
        if (self.device_fns.allocate_descriptor_sets)(
            self.device,
            &alloc_info,
            sets.as_mut_ptr(),
        ) != VK_SUCCESS
        {
            return false;
        }
        for slot in 0..FRAMES_IN_FLIGHT {
            let nearest = sets[slot * 2];
            let smooth = sets[slot * 2 + 1];
            if nearest == 0 || smooth == 0 {
                return false;
            }
            self.frames[slot].descriptor_nearest = nearest;
            self.frames[slot].descriptor_smooth = smooth;
        }
        true
    }

    unsafe fn create_presentation_pipeline(
        &self,
        fragment_module: VkShaderModule,
    ) -> Option<VkPipeline> {
        let entry_point = c"main".as_ptr();
        let stages = [
            VkPipelineShaderStageCreateInfo {
                s_type: VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO,
                p_next: ptr::null(),
                flags: 0,
                stage: VK_SHADER_STAGE_VERTEX_BIT,
                module: self.vertex_shader,
                p_name: entry_point,
                p_specialization_info: ptr::null(),
            },
            VkPipelineShaderStageCreateInfo {
                s_type: VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO,
                p_next: ptr::null(),
                flags: 0,
                stage: VK_SHADER_STAGE_FRAGMENT_BIT,
                module: fragment_module,
                p_name: entry_point,
                p_specialization_info: ptr::null(),
            },
        ];
        let vertex_input = VkPipelineVertexInputStateCreateInfo {
            s_type: VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO,
            p_next: ptr::null(),
            flags: 0,
            vertex_binding_description_count: 0,
            p_vertex_binding_descriptions: ptr::null(),
            vertex_attribute_description_count: 0,
            p_vertex_attribute_descriptions: ptr::null(),
        };
        let input_assembly = VkPipelineInputAssemblyStateCreateInfo {
            s_type: VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO,
            p_next: ptr::null(),
            flags: 0,
            topology: VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST,
            primitive_restart_enable: 0,
        };
        let viewport_state = VkPipelineViewportStateCreateInfo {
            s_type: VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO,
            p_next: ptr::null(),
            flags: 0,
            viewport_count: 1,
            p_viewports: ptr::null(),
            scissor_count: 1,
            p_scissors: ptr::null(),
        };
        let rasterization = VkPipelineRasterizationStateCreateInfo {
            s_type: VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO,
            p_next: ptr::null(),
            flags: 0,
            depth_clamp_enable: 0,
            rasterizer_discard_enable: 0,
            polygon_mode: VK_POLYGON_MODE_FILL,
            cull_mode: VK_CULL_MODE_NONE,
            front_face: VK_FRONT_FACE_COUNTER_CLOCKWISE,
            depth_bias_enable: 0,
            depth_bias_constant_factor: 0.0,
            depth_bias_clamp: 0.0,
            depth_bias_slope_factor: 0.0,
            line_width: 1.0,
        };
        let multisample = VkPipelineMultisampleStateCreateInfo {
            s_type: VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO,
            p_next: ptr::null(),
            flags: 0,
            rasterization_samples: VK_SAMPLE_COUNT_1_BIT,
            sample_shading_enable: 0,
            min_sample_shading: 0.0,
            p_sample_mask: ptr::null(),
            alpha_to_coverage_enable: 0,
            alpha_to_one_enable: 0,
        };
        let blend_attachment = VkPipelineColorBlendAttachmentState {
            blend_enable: 0,
            src_color_blend_factor: VK_BLEND_FACTOR_ONE,
            dst_color_blend_factor: VK_BLEND_FACTOR_ZERO,
            color_blend_op: VK_BLEND_OP_ADD,
            src_alpha_blend_factor: VK_BLEND_FACTOR_ONE,
            dst_alpha_blend_factor: VK_BLEND_FACTOR_ZERO,
            alpha_blend_op: VK_BLEND_OP_ADD,
            color_write_mask: 0xF,
        };
        let color_blend = VkPipelineColorBlendStateCreateInfo {
            s_type: VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO,
            p_next: ptr::null(),
            flags: 0,
            logic_op_enable: 0,
            logic_op: 0,
            attachment_count: 1,
            p_attachments: &blend_attachment,
            blend_constants: [0.0; 4],
        };
        let dynamic_states = [VK_DYNAMIC_STATE_VIEWPORT, VK_DYNAMIC_STATE_SCISSOR];
        let dynamic_state = VkPipelineDynamicStateCreateInfo {
            s_type: VK_STRUCTURE_TYPE_PIPELINE_DYNAMIC_STATE_CREATE_INFO,
            p_next: ptr::null(),
            flags: 0,
            dynamic_state_count: dynamic_states.len() as u32,
            p_dynamic_states: dynamic_states.as_ptr(),
        };
        let pipeline_info = VkGraphicsPipelineCreateInfo {
            s_type: VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO,
            p_next: ptr::null(),
            flags: 0,
            stage_count: stages.len() as u32,
            p_stages: stages.as_ptr(),
            p_vertex_input_state: &vertex_input,
            p_input_assembly_state: &input_assembly,
            p_tessellation_state: ptr::null(),
            p_viewport_state: &viewport_state,
            p_rasterization_state: &rasterization,
            p_multisample_state: &multisample,
            p_depth_stencil_state: ptr::null(),
            p_color_blend_state: &color_blend,
            p_dynamic_state: &dynamic_state,
            layout: self.pipeline_layout,
            render_pass: self.render_pass,
            subpass: 0,
            base_pipeline_handle: 0,
            base_pipeline_index: -1,
        };
        let mut pipeline: VkPipeline = 0;
        if (self.device_fns.create_graphics_pipelines)(
            self.device,
            0,
            1,
            &pipeline_info,
            ptr::null(),
            &mut pipeline,
        ) == VK_SUCCESS
            && pipeline != 0
        {
            Some(pipeline)
        } else {
            None
        }
    }

    unsafe fn destroy_render_pass_objects(&mut self) {
        if !self.device.is_null() {
            if self.pipeline_nearest != 0 {
                (self.device_fns.destroy_pipeline)(
                    self.device,
                    self.pipeline_nearest,
                    ptr::null(),
                );
            }
            if self.pipeline_smooth != 0 {
                (self.device_fns.destroy_pipeline)(
                    self.device,
                    self.pipeline_smooth,
                    ptr::null(),
                );
            }
            if self.render_pass != 0 {
                (self.device_fns.destroy_render_pass)(
                    self.device,
                    self.render_pass,
                    ptr::null(),
                );
            }
            if self.render_pass_full != 0 {
                (self.device_fns.destroy_render_pass)(
                    self.device,
                    self.render_pass_full,
                    ptr::null(),
                );
            }
        }
        self.pipeline_nearest = 0;
        self.pipeline_smooth = 0;
        self.render_pass = 0;
        self.render_pass_full = 0;
        self.render_pass_format = 0;
    }

    unsafe fn ensure_render_pass(&mut self, format: i32) -> bool {
        if self.render_pass != 0 && self.render_pass_format == format {
            return true;
        }
        self.destroy_render_pass_objects();
        let mut attachment = VkAttachmentDescription {
            flags: 0,
            format,
            samples: VK_SAMPLE_COUNT_1_BIT,
            load_op: VK_ATTACHMENT_LOAD_OP_CLEAR,
            store_op: VK_ATTACHMENT_STORE_OP_STORE,
            stencil_load_op: VK_ATTACHMENT_LOAD_OP_DONT_CARE,
            stencil_store_op: VK_ATTACHMENT_STORE_OP_DONT_CARE,
            initial_layout: VK_IMAGE_LAYOUT_UNDEFINED,
            final_layout: VK_IMAGE_LAYOUT_PRESENT_SRC_KHR,
        };
        let color_reference = VkAttachmentReference {
            attachment: 0,
            layout: VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL,
        };
        let subpass = VkSubpassDescription {
            flags: 0,
            pipeline_bind_point: VK_PIPELINE_BIND_POINT_GRAPHICS,
            input_attachment_count: 0,
            p_input_attachments: ptr::null(),
            color_attachment_count: 1,
            p_color_attachments: &color_reference,
            p_resolve_attachments: ptr::null(),
            p_depth_stencil_attachment: ptr::null(),
            preserve_attachment_count: 0,
            p_preserve_attachments: ptr::null(),
        };
        let dependency = VkSubpassDependency {
            src_subpass: VK_SUBPASS_EXTERNAL,
            dst_subpass: 0,
            src_stage_mask: VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT,
            dst_stage_mask: VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT,
            src_access_mask: 0,
            dst_access_mask: VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT,
            dependency_flags: 0,
        };
        let render_pass_info = VkRenderPassCreateInfo {
            s_type: VK_STRUCTURE_TYPE_RENDER_PASS_CREATE_INFO,
            p_next: ptr::null(),
            flags: 0,
            attachment_count: 1,
            p_attachments: &attachment,
            subpass_count: 1,
            p_subpasses: &subpass,
            dependency_count: 1,
            p_dependencies: &dependency,
        };
        let mut render_pass: VkRenderPass = 0;
        if (self.device_fns.create_render_pass)(
            self.device,
            &render_pass_info,
            ptr::null(),
            &mut render_pass,
        ) != VK_SUCCESS
            || render_pass == 0
        {
            return false;
        }
        // Full-target draws overwrite every pixel, so a second compatible
        // render pass skips the redundant full-target clear. Load/store ops
        // are not part of render-pass compatibility, so the same pipelines
        // and framebuffers remain valid for both variants.
        attachment.load_op = VK_ATTACHMENT_LOAD_OP_DONT_CARE;
        let render_pass_info_full = VkRenderPassCreateInfo {
            s_type: VK_STRUCTURE_TYPE_RENDER_PASS_CREATE_INFO,
            p_next: ptr::null(),
            flags: 0,
            attachment_count: 1,
            p_attachments: &attachment,
            subpass_count: 1,
            p_subpasses: &subpass,
            dependency_count: 1,
            p_dependencies: &dependency,
        };
        let mut render_pass_full: VkRenderPass = 0;
        if (self.device_fns.create_render_pass)(
            self.device,
            &render_pass_info_full,
            ptr::null(),
            &mut render_pass_full,
        ) != VK_SUCCESS
            || render_pass_full == 0
        {
            (self.device_fns.destroy_render_pass)(self.device, render_pass, ptr::null());
            return false;
        }
        self.render_pass = render_pass;
        self.render_pass_full = render_pass_full;
        self.render_pass_format = format;
        let Some(pipeline_nearest) =
            self.create_presentation_pipeline(self.fragment_shader_nearest)
        else {
            self.destroy_render_pass_objects();
            return false;
        };
        self.pipeline_nearest = pipeline_nearest;
        let Some(pipeline_smooth) = self.create_presentation_pipeline(self.fragment_shader_smooth)
        else {
            self.destroy_render_pass_objects();
            return false;
        };
        self.pipeline_smooth = pipeline_smooth;
        true
    }

    unsafe fn destroy_source_image(&mut self, slot: usize) {
        if !self.device.is_null() {
            if self.frames[slot].src_view != 0 {
                (self.device_fns.destroy_image_view)(
                    self.device,
                    self.frames[slot].src_view,
                    ptr::null(),
                );
                self.frames[slot].src_view = 0;
            }
            if self.frames[slot].src_image != 0 {
                (self.device_fns.destroy_image)(
                    self.device,
                    self.frames[slot].src_image,
                    ptr::null(),
                );
                self.frames[slot].src_image = 0;
            }
            if self.frames[slot].src_memory != 0 {
                (self.device_fns.free_memory)(
                    self.device,
                    self.frames[slot].src_memory,
                    ptr::null(),
                );
                self.frames[slot].src_memory = 0;
            }
        }
        self.frames[slot].src_width = 0;
        self.frames[slot].src_height = 0;
    }

    unsafe fn destroy_all_source_images(&mut self) {
        for slot in 0..FRAMES_IN_FLIGHT {
            self.destroy_source_image(slot);
        }
    }

    unsafe fn update_source_descriptors(&self, slot: usize) {
        let frame = &self.frames[slot];
        let infos = [
            VkDescriptorImageInfo {
                sampler: 0,
                image_view: frame.src_view,
                image_layout: VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL,
            },
            VkDescriptorImageInfo {
                sampler: self.sampler_nearest,
                image_view: 0,
                image_layout: 0,
            },
            VkDescriptorImageInfo {
                sampler: 0,
                image_view: frame.src_view,
                image_layout: VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL,
            },
            VkDescriptorImageInfo {
                sampler: self.sampler_smooth,
                image_view: 0,
                image_layout: 0,
            },
        ];
        let writes = [
            VkWriteDescriptorSet {
                s_type: VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET,
                p_next: ptr::null(),
                dst_set: frame.descriptor_nearest,
                dst_binding: 0,
                dst_array_element: 0,
                descriptor_count: 1,
                descriptor_type: VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE,
                p_image_info: &infos[0],
                p_buffer_info: ptr::null(),
                p_texel_buffer_view: ptr::null(),
            },
            VkWriteDescriptorSet {
                s_type: VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET,
                p_next: ptr::null(),
                dst_set: frame.descriptor_nearest,
                dst_binding: 1,
                dst_array_element: 0,
                descriptor_count: 1,
                descriptor_type: VK_DESCRIPTOR_TYPE_SAMPLER,
                p_image_info: &infos[1],
                p_buffer_info: ptr::null(),
                p_texel_buffer_view: ptr::null(),
            },
            VkWriteDescriptorSet {
                s_type: VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET,
                p_next: ptr::null(),
                dst_set: frame.descriptor_smooth,
                dst_binding: 0,
                dst_array_element: 0,
                descriptor_count: 1,
                descriptor_type: VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE,
                p_image_info: &infos[2],
                p_buffer_info: ptr::null(),
                p_texel_buffer_view: ptr::null(),
            },
            VkWriteDescriptorSet {
                s_type: VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET,
                p_next: ptr::null(),
                dst_set: frame.descriptor_smooth,
                dst_binding: 1,
                dst_array_element: 0,
                descriptor_count: 1,
                descriptor_type: VK_DESCRIPTOR_TYPE_SAMPLER,
                p_image_info: &infos[3],
                p_buffer_info: ptr::null(),
                p_texel_buffer_view: ptr::null(),
            },
        ];
        (self.device_fns.update_descriptor_sets)(self.device, 4, writes.as_ptr(), 0, ptr::null());
    }

    unsafe fn ensure_source_image(
        &mut self,
        slot: usize,
        width: usize,
        height: usize,
    ) -> Result<(), GpuPresentResult> {
        if self.frames[slot].src_view != 0
            && self.frames[slot].src_width == width
            && self.frames[slot].src_height == height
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
        self.destroy_source_image(slot);
        let image_info = VkImageCreateInfo {
            s_type: VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO,
            p_next: ptr::null(),
            flags: 0,
            image_type: VK_IMAGE_TYPE_2D,
            format: VK_FORMAT_B8G8R8A8_UNORM,
            extent: VkExtent3D {
                width: width_u32,
                height: height_u32,
                depth: 1,
            },
            mip_levels: 1,
            array_layers: 1,
            samples: VK_SAMPLE_COUNT_1_BIT,
            tiling: VK_IMAGE_TILING_OPTIMAL,
            usage: VK_IMAGE_USAGE_TRANSFER_DST_BIT | VK_IMAGE_USAGE_SAMPLED_BIT,
            sharing_mode: VK_SHARING_MODE_EXCLUSIVE,
            queue_family_index_count: 0,
            p_queue_family_indices: ptr::null(),
            initial_layout: VK_IMAGE_LAYOUT_UNDEFINED,
        };
        let mut image: VkImage = 0;
        if (self.device_fns.create_image)(
            self.device,
            &image_info,
            ptr::null(),
            &mut image,
        ) != VK_SUCCESS
            || image == 0
        {
            if image != 0 {
                (self.device_fns.destroy_image)(self.device, image, ptr::null());
            }
            return Err(GpuPresentResult::Failed);
        }
        let mut requirements: VkMemoryRequirements = zeroed();
        (self.device_fns.get_image_memory_requirements)(self.device, image, &mut requirements);
        let Some((memory_type_index, _)) = find_memory_type(
            &self.memory_props,
            requirements.memory_type_bits,
            VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT,
            0,
        ) else {
            (self.device_fns.destroy_image)(self.device, image, ptr::null());
            return Err(GpuPresentResult::Failed);
        };
        let alloc_info = VkMemoryAllocateInfo {
            s_type: VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,
            p_next: ptr::null(),
            allocation_size: requirements.size,
            memory_type_index,
        };
        let mut memory: VkDeviceMemory = 0;
        if (self.device_fns.allocate_memory)(
            self.device,
            &alloc_info,
            ptr::null(),
            &mut memory,
        ) != VK_SUCCESS
            || memory == 0
        {
            if memory != 0 {
                (self.device_fns.free_memory)(self.device, memory, ptr::null());
            }
            (self.device_fns.destroy_image)(self.device, image, ptr::null());
            return Err(GpuPresentResult::Failed);
        }
        if (self.device_fns.bind_image_memory)(self.device, image, memory, 0) != VK_SUCCESS {
            (self.device_fns.free_memory)(self.device, memory, ptr::null());
            (self.device_fns.destroy_image)(self.device, image, ptr::null());
            return Err(GpuPresentResult::Failed);
        }
        let view_info = VkImageViewCreateInfo {
            s_type: VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO,
            p_next: ptr::null(),
            flags: 0,
            image,
            view_type: VK_IMAGE_VIEW_TYPE_2D,
            format: VK_FORMAT_B8G8R8A8_UNORM,
            components: VkComponentMapping {
                r: 0,
                g: 0,
                b: 0,
                a: 0,
            },
            subresource_range: VkImageSubresourceRange {
                aspect_mask: VK_IMAGE_ASPECT_COLOR_BIT,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            },
        };
        let mut view: VkImageView = 0;
        if (self.device_fns.create_image_view)(
            self.device,
            &view_info,
            ptr::null(),
            &mut view,
        ) != VK_SUCCESS
            || view == 0
        {
            if view != 0 {
                (self.device_fns.destroy_image_view)(self.device, view, ptr::null());
            }
            (self.device_fns.free_memory)(self.device, memory, ptr::null());
            (self.device_fns.destroy_image)(self.device, image, ptr::null());
            return Err(GpuPresentResult::Failed);
        }
        self.frames[slot].src_image = image;
        self.frames[slot].src_memory = memory;
        self.frames[slot].src_view = view;
        self.frames[slot].src_width = width;
        self.frames[slot].src_height = height;
        self.update_source_descriptors(slot);
        Ok(())
    }

    unsafe fn wait_slot_fence(&mut self, slot: usize) -> bool {
        if !self.frames[slot].fence_pending {
            return true;
        }
        let fences = [self.frames[slot].fence];
        let res = (self.device_fns.wait_for_fences)(self.device, 1, fences.as_ptr(), 1, u64::MAX);
        if res != VK_SUCCESS {
            return false;
        }
        let res = (self.device_fns.reset_fences)(self.device, 1, fences.as_ptr());
        if res != VK_SUCCESS {
            return false;
        }
        self.frames[slot].fence_pending = false;
        true
    }

    unsafe fn wait_all_fences(&mut self) -> bool {
        for slot in 0..FRAMES_IN_FLIGHT {
            if !self.wait_slot_fence(slot) {
                return false;
            }
        }
        true
    }

    unsafe fn destroy_swapchain_objects(&mut self) {
        if !self.device.is_null() {
            for framebuffer in self.framebuffers.drain(..) {
                if framebuffer != 0 {
                    (self.device_fns.destroy_framebuffer)(
                        self.device,
                        framebuffer,
                        ptr::null(),
                    );
                }
            }
            for view in self.swapchain_views.drain(..) {
                if view != 0 {
                    (self.device_fns.destroy_image_view)(self.device, view, ptr::null());
                }
            }
            if self.swapchain != 0 {
                (self.device_fns.destroy_swapchain_khr)(
                    self.device,
                    self.swapchain,
                    ptr::null(),
                );
                self.swapchain = 0;
            }
            self.swapchain_direct_upload = false;
            for semaphore in self.render_finished.drain(..) {
                if semaphore != 0 {
                    (self.device_fns.destroy_semaphore)(self.device, semaphore, ptr::null());
                }
            }
        } else {
            self.framebuffers.clear();
            self.swapchain_views.clear();
            self.render_finished.clear();
        }
        self.images.clear();
        self.image_in_flight.clear();
    }

    unsafe fn rebuild_swapchain(
        &mut self,
        width: usize,
        height: usize,
    ) -> Result<(), GpuPresentResult> {
        if self.device.is_null() {
            return Err(GpuPresentResult::Failed);
        }
        if width == 0 || height == 0 || width > 16384 || height > 16384 {
            return Err(GpuPresentResult::Fallback);
        }
        if !self.wait_all_fences() {
            return Err(GpuPresentResult::Failed);
        }
        if (self.device_fns.device_wait_idle)(self.device) != VK_SUCCESS {
            return Err(GpuPresentResult::Failed);
        }
        self.destroy_swapchain_objects();

        let mut caps: VkSurfaceCapabilitiesKhr = zeroed();
        if (self.instance_fns.get_physical_device_surface_capabilities_khr)(
            self.physical_device,
            self.surface,
            &mut caps,
        ) != VK_SUCCESS
        {
            return Err(GpuPresentResult::Failed);
        }
        if caps.supported_usage_flags & VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT == 0 {
            return Err(GpuPresentResult::Failed);
        }
        if caps.max_image_extent.width == 0 || caps.max_image_extent.height == 0 {
            return Err(GpuPresentResult::Fallback);
        }
        let extent = if caps.current_extent.width != u32::MAX
            && caps.current_extent.height != u32::MAX
        {
            caps.current_extent
        } else {
            let max_w = (width as u32).min(caps.max_image_extent.width);
            let max_h = (height as u32).min(caps.max_image_extent.height);
            VkExtent2D {
                width: max_w.max(caps.min_image_extent.width),
                height: max_h.max(caps.min_image_extent.height),
            }
        };
        if extent.width == 0 || extent.height == 0 {
            return Err(GpuPresentResult::Fallback);
        }
        if extent.width as usize != width || extent.height as usize != height {
            // Window/present target is transiently out of sync (minimize or
            // configure race); draw this frame through the software fallback
            // and try again next frame.
            return Err(GpuPresentResult::Fallback);
        }
        let Some((format, color_space)) =
            select_surface_format(&self.instance_fns, self.physical_device, self.surface)
        else {
            return Err(GpuPresentResult::Failed);
        };
        let Some(present_mode) = select_present_mode(
            &self.instance_fns,
            self.physical_device,
            self.surface,
            self.vsync,
        ) else {
            return Err(GpuPresentResult::Failed);
        };
        let min_count = caps.min_image_count.max(1);
        let desired_count = min_count.saturating_add(1).max(3);
        let image_count = if caps.max_image_count == 0 {
            desired_count
        } else {
            desired_count.min(caps.max_image_count).max(min_count)
        };
        let composite_alpha = if caps.supported_composite_alpha
            & VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR
            != 0
        {
            VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR
        } else if caps.supported_composite_alpha & VK_COMPOSITE_ALPHA_PRE_MULTIPLIED_BIT_KHR != 0 {
            VK_COMPOSITE_ALPHA_PRE_MULTIPLIED_BIT_KHR
        } else if caps.supported_composite_alpha & VK_COMPOSITE_ALPHA_POST_MULTIPLIED_BIT_KHR != 0 {
            VK_COMPOSITE_ALPHA_POST_MULTIPLIED_BIT_KHR
        } else if caps.supported_composite_alpha & VK_COMPOSITE_ALPHA_INHERIT_BIT_KHR != 0 {
            VK_COMPOSITE_ALPHA_INHERIT_BIT_KHR
        } else {
            return Err(GpuPresentResult::Failed);
        };

        let supports_transfer_dst =
            caps.supported_usage_flags & VK_IMAGE_USAGE_TRANSFER_DST_BIT != 0;
        let swapchain_usage = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT
            | if supports_transfer_dst {
                VK_IMAGE_USAGE_TRANSFER_DST_BIT
            } else {
                0
            };
        let swapchain_info = VkSwapchainCreateInfoKhr {
            s_type: VK_STRUCTURE_TYPE_SWAPCHAIN_CREATE_INFO_KHR,
            p_next: ptr::null(),
            flags: 0,
            surface: self.surface,
            min_image_count: image_count,
            image_format: format,
            image_color_space: color_space,
            image_extent: extent,
            image_array_layers: 1,
            image_usage: swapchain_usage,
            image_sharing_mode: VK_SHARING_MODE_EXCLUSIVE,
            queue_family_index_count: 0,
            p_queue_family_indices: ptr::null(),
            pre_transform: caps.current_transform as u32,
            composite_alpha,
            present_mode,
            clipped: 1,
            old_swapchain: 0,
        };
        let mut swapchain: VkSwapchainKHR = 0;
        if (self.device_fns.create_swapchain_khr)(
            self.device,
            &swapchain_info,
            ptr::null(),
            &mut swapchain,
        ) != VK_SUCCESS
            || swapchain == 0
        {
            return Err(GpuPresentResult::Failed);
        }
        self.swapchain = swapchain;

        let mut image_count: u32 = 0;
        let res = (self.device_fns.get_swapchain_images_khr)(
            self.device,
            self.swapchain,
            &mut image_count,
            ptr::null_mut(),
        );
        if (res != VK_SUCCESS && res != VK_INCOMPLETE) || image_count == 0 {
            self.destroy_swapchain_objects();
            return Err(GpuPresentResult::Failed);
        }
        let mut images = vec![0usize; image_count as usize];
        let res = (self.device_fns.get_swapchain_images_khr)(
            self.device,
            self.swapchain,
            &mut image_count,
            images.as_mut_ptr(),
        );
        if res != VK_SUCCESS && res != VK_INCOMPLETE {
            self.destroy_swapchain_objects();
            return Err(GpuPresentResult::Failed);
        }
        images.truncate((image_count as usize).min(images.len()));
        if images.is_empty() {
            self.destroy_swapchain_objects();
            return Err(GpuPresentResult::Failed);
        }
        self.images = images;
        self.image_in_flight = vec![None; self.images.len()];

        // The color-attachment render pass and graphics pipelines depend on
        // the swap-chain format, so create them once the format is known.
        if !self.ensure_render_pass(format) {
            self.destroy_swapchain_objects();
            return Err(GpuPresentResult::Failed);
        }
        let view_range = VkImageSubresourceRange {
            aspect_mask: VK_IMAGE_ASPECT_COLOR_BIT,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        };
        let mut views = Vec::with_capacity(self.images.len());
        for &image in &self.images {
            let view_info = VkImageViewCreateInfo {
                s_type: VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO,
                p_next: ptr::null(),
                flags: 0,
                image,
                view_type: VK_IMAGE_VIEW_TYPE_2D,
                format,
                components: VkComponentMapping {
                    r: 0,
                    g: 0,
                    b: 0,
                    a: 0,
                },
                subresource_range: view_range,
            };
            let mut view: VkImageView = 0;
            if (self.device_fns.create_image_view)(
                self.device,
                &view_info,
                ptr::null(),
                &mut view,
            ) != VK_SUCCESS
                || view == 0
            {
                if view != 0 {
                    (self.device_fns.destroy_image_view)(self.device, view, ptr::null());
                }
                for created in views {
                    (self.device_fns.destroy_image_view)(self.device, created, ptr::null());
                }
                self.destroy_swapchain_objects();
                return Err(GpuPresentResult::Failed);
            }
            views.push(view);
        }
        self.swapchain_views = views;
        let mut framebuffers = Vec::with_capacity(self.swapchain_views.len());
        for &view in &self.swapchain_views {
            let framebuffer_info = VkFramebufferCreateInfo {
                s_type: VK_STRUCTURE_TYPE_FRAMEBUFFER_CREATE_INFO,
                p_next: ptr::null(),
                flags: 0,
                render_pass: self.render_pass,
                attachment_count: 1,
                p_attachments: &view,
                width: extent.width,
                height: extent.height,
                layers: 1,
            };
            let mut framebuffer: VkFramebuffer = 0;
            if (self.device_fns.create_framebuffer)(
                self.device,
                &framebuffer_info,
                ptr::null(),
                &mut framebuffer,
            ) != VK_SUCCESS
                || framebuffer == 0
            {
                if framebuffer != 0 {
                    (self.device_fns.destroy_framebuffer)(
                        self.device,
                        framebuffer,
                        ptr::null(),
                    );
                }
                for created in framebuffers {
                    (self.device_fns.destroy_framebuffer)(
                        self.device,
                        created,
                        ptr::null(),
                    );
                }
                self.destroy_swapchain_objects();
                return Err(GpuPresentResult::Failed);
            }
            framebuffers.push(framebuffer);
        }
        self.framebuffers = framebuffers;

        let semaphore_info = VkSemaphoreCreateInfo {
            s_type: VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO,
            p_next: ptr::null(),
            flags: 0,
        };
        for _ in 0..self.images.len() {
            let mut semaphore: VkSemaphore = 0;
            if (self.device_fns.create_semaphore)(
                self.device,
                &semaphore_info,
                ptr::null(),
                &mut semaphore,
            ) != VK_SUCCESS
                || semaphore == 0
            {
                self.destroy_swapchain_objects();
                return Err(GpuPresentResult::Failed);
            }
            self.render_finished.push(semaphore);
        }
        self.swapchain_format = format;
        self.swapchain_color_space = color_space;
        self.swapchain_extent = extent;
        self.swapchain_direct_upload = supports_transfer_dst
            && format == VK_FORMAT_B8G8R8A8_UNORM
            && composite_alpha == VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR
            && (caps.current_transform as u32) & VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR != 0;
        self.present_mode = present_mode;
        self.needs_recreate = false;
        Ok(())
    }

    unsafe fn destroy_staging(&mut self, slot: usize) {
        if !self.device.is_null() {
            if !self.frames[slot].staging_mapped.is_null() {
                (self.device_fns.unmap_memory)(self.device, self.frames[slot].staging_memory);
                self.frames[slot].staging_mapped = ptr::null_mut();
            }
            if self.frames[slot].staging_buffer != 0 {
                (self.device_fns.destroy_buffer)(
                    self.device,
                    self.frames[slot].staging_buffer,
                    ptr::null(),
                );
                self.frames[slot].staging_buffer = 0;
            }
            if self.frames[slot].staging_memory != 0 {
                (self.device_fns.free_memory)(
                    self.device,
                    self.frames[slot].staging_memory,
                    ptr::null(),
                );
                self.frames[slot].staging_memory = 0;
            }
        }
        self.frames[slot].staging_size = 0;
        self.frames[slot].staging_coherent = false;
    }

    unsafe fn destroy_all_staging(&mut self) {
        for slot in 0..FRAMES_IN_FLIGHT {
            self.destroy_staging(slot);
        }
    }

    unsafe fn ensure_staging(
        &mut self,
        slot: usize,
        width: usize,
        height: usize,
    ) -> Result<(), GpuPresentResult> {
        let Some(bytes) = width
            .checked_mul(height)
            .and_then(|px| px.checked_mul(4))
            .and_then(|b| u64::try_from(b).ok())
        else {
            return Err(GpuPresentResult::Fallback);
        };
        if self.frames[slot].staging_buffer != 0
            && !self.frames[slot].staging_mapped.is_null()
            && self.frames[slot].staging_size >= bytes
        {
            return Ok(());
        }
        self.destroy_staging(slot);
        let buffer_info = VkBufferCreateInfo {
            s_type: VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO,
            p_next: ptr::null(),
            flags: 0,
            size: bytes,
            usage: VK_BUFFER_USAGE_TRANSFER_SRC_BIT,
            sharing_mode: VK_SHARING_MODE_EXCLUSIVE,
            queue_family_index_count: 0,
            p_queue_family_indices: ptr::null(),
        };
        if (self.device_fns.create_buffer)(
            self.device,
            &buffer_info,
            ptr::null(),
            &mut self.frames[slot].staging_buffer,
        ) != VK_SUCCESS
            || self.frames[slot].staging_buffer == 0
        {
            return Err(GpuPresentResult::Failed);
        }
        let mut requirements: VkMemoryRequirements = zeroed();
        (self.device_fns.get_buffer_memory_requirements)(
            self.device,
            self.frames[slot].staging_buffer,
            &mut requirements,
        );
        let Some((memory_type_index, coherent)) =
            find_staging_memory_type(&self.memory_props, requirements.memory_type_bits)
        else {
            self.destroy_staging(slot);
            return Err(GpuPresentResult::Failed);
        };
        let alloc_info = VkMemoryAllocateInfo {
            s_type: VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,
            p_next: ptr::null(),
            allocation_size: requirements.size,
            memory_type_index,
        };
        if (self.device_fns.allocate_memory)(
            self.device,
            &alloc_info,
            ptr::null(),
            &mut self.frames[slot].staging_memory,
        ) != VK_SUCCESS
            || self.frames[slot].staging_memory == 0
        {
            self.destroy_staging(slot);
            return Err(GpuPresentResult::Failed);
        }
        if (self.device_fns.bind_buffer_memory)(
            self.device,
            self.frames[slot].staging_buffer,
            self.frames[slot].staging_memory,
            0,
        ) != VK_SUCCESS
        {
            self.destroy_staging(slot);
            return Err(GpuPresentResult::Failed);
        }
        if (self.device_fns.map_memory)(
            self.device,
            self.frames[slot].staging_memory,
            0,
            requirements.size,
            0,
            &mut self.frames[slot].staging_mapped,
        ) != VK_SUCCESS
            || self.frames[slot].staging_mapped.is_null()
        {
            self.destroy_staging(slot);
            return Err(GpuPresentResult::Failed);
        }
        self.frames[slot].staging_size = bytes;
        self.frames[slot].staging_coherent = coherent;
        Ok(())
    }

    /// Toggle FIFO/blocking-vblank versus non-blocking present modes at a safe
    /// next-frame boundary. The swapchain is recreated lazily by `present`
    /// after waiting for all in-flight fences.
    pub fn set_vsync(&mut self, enabled: bool) {
        if self.vsync != enabled {
            self.vsync = enabled;
            if self.swapchain != 0 {
                self.needs_recreate = true;
            }
        }
    }

    /// Upload the raw source frame, scale/blit it into the centered
    /// destination rectangle on the GPU, and present it. On `Fallback`, the
    /// caller presents this frame via its software path and keeps this
    /// presenter for the next frame. On `Failed`, the caller retires it.
    #[allow(clippy::too_many_arguments)]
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
        let slot = self.frame_index % FRAMES_IN_FLIGHT;
        if self.device.is_null()
            || self.queue.is_null()
            || self.command_pool == 0
            || self.frames[slot].command_buffer.is_null()
            || self.frames[slot].fence == 0
            || self.frames[slot].acquire_semaphore == 0
        {
            return GpuPresentResult::Failed;
        }
        let Some(required) = src_width.checked_mul(src_height) else {
            return GpuPresentResult::Fallback;
        };
        if required == 0 || pixels.len() < required {
            return GpuPresentResult::Fallback;
        }
        if src_width > 16384 || src_height > 16384 {
            return GpuPresentResult::Fallback;
        }
        let Some(rect) = present_rect(src_width, src_height, target_width, target_height, fit)
        else {
            return GpuPresentResult::Fallback;
        };

        unsafe {
            if !self.wait_slot_fence(slot) {
                return GpuPresentResult::Failed;
            }
            if self.needs_recreate
                || self.swapchain == 0
                || self.images.is_empty()
                || self.render_pass == 0
                || self.render_pass_full == 0
                || self.pipeline_nearest == 0
                || self.pipeline_smooth == 0
                || self.framebuffers.len() != self.images.len()
                || self.swapchain_extent.width as usize != target_width
                || self.swapchain_extent.height as usize != target_height
            {
                if let Err(result) = self.rebuild_swapchain(target_width, target_height) {
                    return result;
                }
            }
            let full_target_rect = rect.x == 0
                && rect.y == 0
                && rect.width == target_width
                && rect.height == target_height;
            let direct_upload = self.swapchain_direct_upload
                && src_width == target_width
                && src_height == target_height
                && full_target_rect;
            if let Err(result) = self.ensure_staging(slot, src_width, src_height) {
                return result;
            }
            if !direct_upload {
                if let Err(result) = self.ensure_source_image(slot, src_width, src_height) {
                    return result;
                }
            }

            let mut image_index: u32 = 0;
            // Wait up to 100 ms in FIFO/vsync mode so vblank (up to 16.67 ms at
            // 60 Hz) never triggers spurious VK_TIMEOUT frame drops; keep a
            // 1 ms timeout when vsync is off so backpressured/minimized
            // surfaces stay responsive.
            let acquire_timeout_ns = if self.vsync { 100_000_000 } else { 1_000_000 };
            let acquire_semaphore = self.frames[slot].acquire_semaphore;
            let acquire_res = (self.device_fns.acquire_next_image_khr)(
                self.device,
                self.swapchain,
                acquire_timeout_ns,
                acquire_semaphore,
                0,
                &mut image_index,
            );
            if acquire_res == VK_TIMEOUT {
                // Presentation is backpressured (for example a FIFO-only
                // surface at uncapped frame rates). Drop this frame rather
                // than blocking the pacer or mixing software drawing over the
                // GPU swap chain; the previous image stays on screen.
                return GpuPresentResult::Presented;
            }
            if acquire_res == VK_ERROR_OUT_OF_DATE_KHR {
                self.needs_recreate = true;
                return GpuPresentResult::Fallback;
            }
            if acquire_res != VK_SUCCESS && acquire_res != VK_SUBOPTIMAL_KHR {
                return GpuPresentResult::Failed;
            }
            if acquire_res == VK_SUBOPTIMAL_KHR {
                self.needs_recreate = true;
            }
            let image_slot = image_index as usize;
            if image_slot >= self.images.len()
                || image_slot >= self.render_finished.len()
                || image_slot >= self.framebuffers.len()
                || image_slot >= self.image_in_flight.len()
            {
                return GpuPresentResult::Failed;
            }
            if let Some(prev_slot) = self.image_in_flight[image_slot] {
                if prev_slot != slot && !self.wait_slot_fence(prev_slot) {
                    return GpuPresentResult::Failed;
                }
            }

            let command_buffer = self.frames[slot].command_buffer;
            let staging_buffer = self.frames[slot].staging_buffer;
            let staging_memory = self.frames[slot].staging_memory;
            let staging_mapped = self.frames[slot].staging_mapped;
            let staging_coherent = self.frames[slot].staging_coherent;
            let src_image = self.frames[slot].src_image;
            let descriptor_nearest = self.frames[slot].descriptor_nearest;
            let descriptor_smooth = self.frames[slot].descriptor_smooth;
            let fence = self.frames[slot].fence;

            let byte_len = required * 4;
            ptr::copy_nonoverlapping(
                pixels.as_ptr() as *const u8,
                staging_mapped as *mut u8,
                byte_len,
            );
            if !staging_coherent {
                let range = VkMappedMemoryRange {
                    s_type: VK_STRUCTURE_TYPE_MAPPED_MEMORY_RANGE,
                    p_next: ptr::null(),
                    memory: staging_memory,
                    offset: 0,
                    size: VK_WHOLE_SIZE,
                };
                if (self.device_fns.flush_mapped_memory_ranges)(self.device, 1, &range)
                    != VK_SUCCESS
                {
                    return GpuPresentResult::Failed;
                }
            }
            if (self.device_fns.reset_command_buffer)(command_buffer, 0) != VK_SUCCESS {
                return GpuPresentResult::Failed;
            }
            let begin_info = VkCommandBufferBeginInfo {
                s_type: VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO,
                p_next: ptr::null(),
                flags: VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT,
                p_inheritance_info: ptr::null(),
            };
            if (self.device_fns.begin_command_buffer)(command_buffer, &begin_info) != VK_SUCCESS {
                return GpuPresentResult::Failed;
            }
            let subresource_range = VkImageSubresourceRange {
                aspect_mask: VK_IMAGE_ASPECT_COLOR_BIT,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            };
            if direct_upload {
                // Full-target identity frame: copy the mapped staging buffer
                // straight into the acquired swapchain image. The raw BGRA
                // bytes are identical to what the scaling shader path uploads
                // and outputs, without src_image, render pass, or draw.
                let target_image = self.images[image_slot];
                let to_transfer = VkImageMemoryBarrier {
                    s_type: VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER,
                    p_next: ptr::null(),
                    src_access_mask: 0,
                    dst_access_mask: VK_ACCESS_TRANSFER_WRITE_BIT,
                    old_layout: VK_IMAGE_LAYOUT_UNDEFINED,
                    new_layout: VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                    src_queue_family_index: VK_QUEUE_FAMILY_IGNORED,
                    dst_queue_family_index: VK_QUEUE_FAMILY_IGNORED,
                    image: target_image,
                    subresource_range,
                };
                (self.device_fns.cmd_pipeline_barrier)(
                    command_buffer,
                    VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT,
                    VK_PIPELINE_STAGE_TRANSFER_BIT,
                    0,
                    0,
                    ptr::null(),
                    0,
                    ptr::null(),
                    1,
                    &to_transfer,
                );
                let copy_region = VkBufferImageCopy {
                    buffer_offset: 0,
                    buffer_row_length: 0,
                    buffer_image_height: 0,
                    image_subresource: VkImageSubresourceLayers {
                        aspect_mask: VK_IMAGE_ASPECT_COLOR_BIT,
                        mip_level: 0,
                        base_array_layer: 0,
                        layer_count: 1,
                    },
                    image_offset: VkOffset3D { x: 0, y: 0, z: 0 },
                    image_extent: VkExtent3D {
                        width: target_width as u32,
                        height: target_height as u32,
                        depth: 1,
                    },
                };
                (self.device_fns.cmd_copy_buffer_to_image)(
                    command_buffer,
                    staging_buffer,
                    target_image,
                    VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                    1,
                    &copy_region,
                );
                let to_present = VkImageMemoryBarrier {
                    s_type: VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER,
                    p_next: ptr::null(),
                    src_access_mask: VK_ACCESS_TRANSFER_WRITE_BIT,
                    dst_access_mask: 0,
                    old_layout: VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                    new_layout: VK_IMAGE_LAYOUT_PRESENT_SRC_KHR,
                    src_queue_family_index: VK_QUEUE_FAMILY_IGNORED,
                    dst_queue_family_index: VK_QUEUE_FAMILY_IGNORED,
                    image: target_image,
                    subresource_range,
                };
                (self.device_fns.cmd_pipeline_barrier)(
                    command_buffer,
                    VK_PIPELINE_STAGE_TRANSFER_BIT,
                    VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT,
                    0,
                    0,
                    ptr::null(),
                    0,
                    ptr::null(),
                    1,
                    &to_present,
                );
            } else {
                let to_transfer = VkImageMemoryBarrier {
                    s_type: VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER,
                    p_next: ptr::null(),
                    src_access_mask: 0,
                    dst_access_mask: VK_ACCESS_TRANSFER_WRITE_BIT,
                    old_layout: VK_IMAGE_LAYOUT_UNDEFINED,
                    new_layout: VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                    src_queue_family_index: VK_QUEUE_FAMILY_IGNORED,
                    dst_queue_family_index: VK_QUEUE_FAMILY_IGNORED,
                    image: src_image,
                    subresource_range,
                };
                (self.device_fns.cmd_pipeline_barrier)(
                    command_buffer,
                    VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT,
                    VK_PIPELINE_STAGE_TRANSFER_BIT,
                    0,
                    0,
                    ptr::null(),
                    0,
                    ptr::null(),
                    1,
                    &to_transfer,
                );
                let copy_region = VkBufferImageCopy {
                    buffer_offset: 0,
                    buffer_row_length: 0,
                    buffer_image_height: 0,
                    image_subresource: VkImageSubresourceLayers {
                        aspect_mask: VK_IMAGE_ASPECT_COLOR_BIT,
                        mip_level: 0,
                        base_array_layer: 0,
                        layer_count: 1,
                    },
                    image_offset: VkOffset3D { x: 0, y: 0, z: 0 },
                    image_extent: VkExtent3D {
                        width: src_width as u32,
                        height: src_height as u32,
                        depth: 1,
                    },
                };
                (self.device_fns.cmd_copy_buffer_to_image)(
                    command_buffer,
                    staging_buffer,
                    src_image,
                    VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                    1,
                    &copy_region,
                );
                let to_sampled = VkImageMemoryBarrier {
                    s_type: VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER,
                    p_next: ptr::null(),
                    src_access_mask: VK_ACCESS_TRANSFER_WRITE_BIT,
                    dst_access_mask: VK_ACCESS_SHADER_READ_BIT,
                    old_layout: VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                    new_layout: VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL,
                    src_queue_family_index: VK_QUEUE_FAMILY_IGNORED,
                    dst_queue_family_index: VK_QUEUE_FAMILY_IGNORED,
                    image: src_image,
                    subresource_range,
                };
                (self.device_fns.cmd_pipeline_barrier)(
                    command_buffer,
                    VK_PIPELINE_STAGE_TRANSFER_BIT,
                    VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT,
                    0,
                    0,
                    ptr::null(),
                    0,
                    ptr::null(),
                    1,
                    &to_sampled,
                );

                let clear_value = VkClearValue {
                    color: [0.0, 0.0, 0.0, 1.0],
                };
                let render_area = VkRect2D {
                    offset: VkOffset2D { x: 0, y: 0 },
                    extent: self.swapchain_extent,
                };
                let render_pass_begin = VkRenderPassBeginInfo {
                    s_type: VK_STRUCTURE_TYPE_RENDER_PASS_BEGIN_INFO,
                    p_next: ptr::null(),
                    render_pass: if full_target_rect {
                        self.render_pass_full
                    } else {
                        self.render_pass
                    },
                    framebuffer: self.framebuffers[image_slot],
                    render_area,
                    clear_value_count: 1,
                    p_clear_values: &clear_value,
                };
                (self.device_fns.cmd_begin_render_pass)(
                    command_buffer,
                    &render_pass_begin,
                    VK_SUBPASS_CONTENTS_INLINE,
                );
                let (pipeline, descriptor_set) = match filter {
                    ScalingFilter::Nearest => (self.pipeline_nearest, descriptor_nearest),
                    ScalingFilter::Smooth => (self.pipeline_smooth, descriptor_smooth),
                };
                (self.device_fns.cmd_bind_pipeline)(
                    command_buffer,
                    VK_PIPELINE_BIND_POINT_GRAPHICS,
                    pipeline,
                );
                (self.device_fns.cmd_bind_descriptor_sets)(
                    command_buffer,
                    VK_PIPELINE_BIND_POINT_GRAPHICS,
                    self.pipeline_layout,
                    0,
                    1,
                    &descriptor_set,
                    0,
                    ptr::null(),
                );
                let viewport = VkViewport {
                    x: rect.x as f32,
                    y: rect.y as f32,
                    width: rect.width as f32,
                    height: rect.height as f32,
                    min_depth: 0.0,
                    max_depth: 1.0,
                };
                (self.device_fns.cmd_set_viewport)(command_buffer, 0, 1, &viewport);
                let scissor = VkRect2D {
                    offset: VkOffset2D {
                        x: rect.x as i32,
                        y: rect.y as i32,
                    },
                    extent: VkExtent2D {
                        width: rect.width as u32,
                        height: rect.height as u32,
                    },
                };
                (self.device_fns.cmd_set_scissor)(command_buffer, 0, 1, &scissor);
                if filter == ScalingFilter::Smooth {
                    let params: [f32; 4] = [
                        src_width as f32,
                        src_height as f32,
                        1.0 / rect.width as f32,
                        1.0 / rect.height as f32,
                    ];
                    (self.device_fns.cmd_push_constants)(
                        command_buffer,
                        self.pipeline_layout,
                        VK_SHADER_STAGE_FRAGMENT_BIT,
                        0,
                        16,
                        params.as_ptr() as *const c_void,
                    );
                }
                (self.device_fns.cmd_draw)(command_buffer, 3, 1, 0, 0);
                (self.device_fns.cmd_end_render_pass)(command_buffer);
            }
            if (self.device_fns.end_command_buffer)(command_buffer) != VK_SUCCESS {
                return GpuPresentResult::Failed;
            }
            let wait_semaphores = [acquire_semaphore];
            let wait_stages = [if direct_upload {
                VK_PIPELINE_STAGE_TRANSFER_BIT
            } else {
                VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT
            }];
            let signal_semaphores = [self.render_finished[image_slot]];
            let command_buffers = [command_buffer];
            let submit_info = VkSubmitInfo {
                s_type: VK_STRUCTURE_TYPE_SUBMIT_INFO,
                p_next: ptr::null(),
                wait_semaphore_count: 1,
                p_wait_semaphores: wait_semaphores.as_ptr(),
                p_wait_dst_stage_mask: wait_stages.as_ptr(),
                command_buffer_count: 1,
                p_command_buffers: command_buffers.as_ptr(),
                signal_semaphore_count: 1,
                p_signal_semaphores: signal_semaphores.as_ptr(),
            };
            if (self.device_fns.queue_submit)(self.queue, 1, &submit_info, fence) != VK_SUCCESS {
                return GpuPresentResult::Failed;
            }
            self.frames[slot].fence_pending = true;
            self.image_in_flight[image_slot] = Some(slot);
            self.frame_index = (slot + 1) % FRAMES_IN_FLIGHT;

            let swapchains = [self.swapchain];
            let image_indices = [image_index];
            let present_info = VkPresentInfoKhr {
                s_type: VK_STRUCTURE_TYPE_PRESENT_INFO_KHR,
                p_next: ptr::null(),
                wait_semaphore_count: 1,
                p_wait_semaphores: signal_semaphores.as_ptr(),
                swapchain_count: 1,
                p_swapchains: swapchains.as_ptr(),
                p_image_indices: image_indices.as_ptr(),
                p_results: ptr::null_mut(),
            };
            let present_res = (self.device_fns.queue_present_khr)(self.queue, &present_info);
            if present_res == VK_ERROR_OUT_OF_DATE_KHR {
                self.needs_recreate = true;
                return GpuPresentResult::Fallback;
            }
            if present_res != VK_SUCCESS && present_res != VK_SUBOPTIMAL_KHR {
                return GpuPresentResult::Failed;
            }
            if present_res == VK_SUBOPTIMAL_KHR {
                self.needs_recreate = true;
            }
            GpuPresentResult::Presented
        }
    }
}

impl Drop for VulkanPresenter {
    fn drop(&mut self) {
        unsafe {
            if !self.device.is_null() {
                for slot in 0..FRAMES_IN_FLIGHT {
                    if self.frames[slot].fence_pending {
                        let fences = [self.frames[slot].fence];
                        let _ = (self.device_fns.wait_for_fences)(
                            self.device,
                            1,
                            fences.as_ptr(),
                            1,
                            u64::MAX,
                        );
                        self.frames[slot].fence_pending = false;
                    }
                }
                let _ = (self.device_fns.device_wait_idle)(self.device);
                self.destroy_swapchain_objects();
                self.destroy_all_source_images();
                self.destroy_render_pass_objects();
                if self.descriptor_pool != 0 {
                    (self.device_fns.destroy_descriptor_pool)(
                        self.device,
                        self.descriptor_pool,
                        ptr::null(),
                    );
                    self.descriptor_pool = 0;
                }
                if self.pipeline_layout != 0 {
                    (self.device_fns.destroy_pipeline_layout)(
                        self.device,
                        self.pipeline_layout,
                        ptr::null(),
                    );
                    self.pipeline_layout = 0;
                }
                if self.descriptor_set_layout != 0 {
                    (self.device_fns.destroy_descriptor_set_layout)(
                        self.device,
                        self.descriptor_set_layout,
                        ptr::null(),
                    );
                    self.descriptor_set_layout = 0;
                }
                if self.vertex_shader != 0 {
                    (self.device_fns.destroy_shader_module)(
                        self.device,
                        self.vertex_shader,
                        ptr::null(),
                    );
                    self.vertex_shader = 0;
                }
                if self.fragment_shader_nearest != 0 {
                    (self.device_fns.destroy_shader_module)(
                        self.device,
                        self.fragment_shader_nearest,
                        ptr::null(),
                    );
                    self.fragment_shader_nearest = 0;
                }
                if self.fragment_shader_smooth != 0 {
                    (self.device_fns.destroy_shader_module)(
                        self.device,
                        self.fragment_shader_smooth,
                        ptr::null(),
                    );
                    self.fragment_shader_smooth = 0;
                }
                if self.sampler_nearest != 0 {
                    (self.device_fns.destroy_sampler)(
                        self.device,
                        self.sampler_nearest,
                        ptr::null(),
                    );
                    self.sampler_nearest = 0;
                }
                if self.sampler_smooth != 0 {
                    (self.device_fns.destroy_sampler)(
                        self.device,
                        self.sampler_smooth,
                        ptr::null(),
                    );
                    self.sampler_smooth = 0;
                }
                self.destroy_all_staging();
                if self.command_pool != 0 {
                    (self.device_fns.destroy_command_pool)(
                        self.device,
                        self.command_pool,
                        ptr::null(),
                    );
                    self.command_pool = 0;
                }
                for slot in 0..FRAMES_IN_FLIGHT {
                    if self.frames[slot].fence != 0 {
                        (self.device_fns.destroy_fence)(
                            self.device,
                            self.frames[slot].fence,
                            ptr::null(),
                        );
                        self.frames[slot].fence = 0;
                    }
                    if self.frames[slot].acquire_semaphore != 0 {
                        (self.device_fns.destroy_semaphore)(
                            self.device,
                            self.frames[slot].acquire_semaphore,
                            ptr::null(),
                        );
                        self.frames[slot].acquire_semaphore = 0;
                    }
                }
                (self.instance_fns.destroy_device)(self.device, ptr::null());
                self.device = ptr::null_mut();
            }
            if !self.instance.is_null() {
                if self.surface != 0 {
                    (self.instance_fns.destroy_surface_khr)(
                        self.instance,
                        self.surface,
                        ptr::null(),
                    );
                    self.surface = 0;
                }
                (self.instance_fns.destroy_instance)(self.instance, ptr::null());
                self.instance = ptr::null_mut();
            }
        }
    }
}

#[allow(dead_code)]
const _ASSERT_STRUCT_SIZES: [usize; 3] = [
    size_of::<VkImageMemoryBarrier>(),
    size_of::<VkBufferImageCopy>(),
    size_of::<VkSwapchainCreateInfoKhr>(),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staging_memory_prefers_wc_system_ram_then_cached_then_bar() {
        let mut props: VkPhysicalDeviceMemoryProperties = unsafe { zeroed() };
        props.memory_type_count = 4;
        // 0: device-local VRAM only (not host-visible)
        props.memory_types[0].property_flags = VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT;
        // 1: device-local BAR (host-visible + coherent)
        props.memory_types[1].property_flags = VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT
            | VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT
            | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT;
        // 2: cached system RAM
        props.memory_types[2].property_flags = VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT
            | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT
            | VK_MEMORY_PROPERTY_HOST_CACHED_BIT;
        // 3: uncached write-combining system RAM
        props.memory_types[3].property_flags =
            VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT;

        assert_eq!(find_staging_memory_type(&props, 0b1111), Some((3, true)));
        // Without WC system RAM (e.g. UMA/iGPU), fall back to cached system RAM before BAR.
        assert_eq!(find_staging_memory_type(&props, 0b0111), Some((2, true)));
        // Only BAR left.
        assert_eq!(find_staging_memory_type(&props, 0b0011), Some((1, true)));
        // None host-visible.
        assert_eq!(find_staging_memory_type(&props, 0b0001), None);
    }
}
