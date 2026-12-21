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
type VkResult = i32;

const VK_SUCCESS: VkResult = 0;
const VK_TIMEOUT: VkResult = 2;
const VK_INCOMPLETE: VkResult = 5;
const VK_SUBOPTIMAL_KHR: VkResult = 1000001003;
const VK_ERROR_OUT_OF_DATE_KHR: VkResult = -1000001004;

const VK_API_VERSION_1_0: u32 = 1 << 22;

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
const VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO: i32 = 39;
const VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO: i32 = 40;
const VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO: i32 = 42;
const VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER: i32 = 45;
const VK_STRUCTURE_TYPE_SWAPCHAIN_CREATE_INFO_KHR: i32 = 1000001000;
const VK_STRUCTURE_TYPE_PRESENT_INFO_KHR: i32 = 1000001001;
#[cfg(target_os = "linux")]
const VK_STRUCTURE_TYPE_XLIB_SURFACE_CREATE_INFO_KHR: i32 = 1000004000;
#[cfg(target_os = "windows")]
const VK_STRUCTURE_TYPE_WIN32_SURFACE_CREATE_INFO_KHR: i32 = 1000009000;

const VK_QUEUE_GRAPHICS_BIT: u32 = 0x1;
const VK_IMAGE_USAGE_TRANSFER_DST_BIT: u32 = 0x2;
const VK_BUFFER_USAGE_TRANSFER_SRC_BIT: u32 = 0x1;
const VK_SHARING_MODE_EXCLUSIVE: i32 = 0;
const VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR: u32 = 0x1;
const VK_COMPOSITE_ALPHA_PRE_MULTIPLIED_BIT_KHR: u32 = 0x2;
const VK_COMPOSITE_ALPHA_POST_MULTIPLIED_BIT_KHR: u32 = 0x4;
const VK_COMPOSITE_ALPHA_INHERIT_BIT_KHR: u32 = 0x8;

const VK_FORMAT_B8G8R8A8_UNORM: i32 = 44;
const VK_FORMAT_B8G8R8A8_SRGB: i32 = 50;
const VK_COLOR_SPACE_SRGB_NONLINEAR_KHR: i32 = 0;
const VK_PRESENT_MODE_IMMEDIATE_KHR: i32 = 0;
const VK_PRESENT_MODE_MAILBOX_KHR: i32 = 1;
const VK_PRESENT_MODE_FIFO_KHR: i32 = 2;
const VK_PRESENT_MODE_FIFO_RELAXED_KHR: i32 = 3;

const VK_IMAGE_LAYOUT_UNDEFINED: i32 = 0;
const VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL: i32 = 7;
const VK_IMAGE_LAYOUT_PRESENT_SRC_KHR: i32 = 1000001002;

const VK_IMAGE_ASPECT_COLOR_BIT: u32 = 0x1;
const VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT: u32 = 0x1;
const VK_PIPELINE_STAGE_TRANSFER_BIT: u32 = 0x1000;
const VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT: u32 = 0x2000;
const VK_ACCESS_TRANSFER_WRITE_BIT: u32 = 0x1000;
const VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT: u32 = 0x2;
const VK_MEMORY_PROPERTY_HOST_COHERENT_BIT: u32 = 0x4;
const VK_COMMAND_BUFFER_LEVEL_PRIMARY: i32 = 0;
const VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT: u32 = 0x1;
const VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT: u32 = 0x2;
const VK_QUEUE_FAMILY_IGNORED: u32 = u32::MAX;
const VK_WHOLE_SIZE: u64 = !0u64;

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

struct InstanceFns {
    destroy_instance: FnDestroyInstance,
    create_device: FnCreateDevice,
    destroy_device: FnDestroyDevice,
    enumerate_physical_devices: FnEnumeratePhysicalDevices,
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

unsafe fn select_present_mode(
    ifns: &InstanceFns,
    physical_device: VkPhysicalDevice,
    surface: VkSurfaceKHR,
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
    // Prefer non-blocking present modes so Vudu's own pacer controls frame
    // timing; FIFO is last because it blocks on vblank.
    for wanted in [
        VK_PRESENT_MODE_MAILBOX_KHR,
        VK_PRESENT_MODE_IMMEDIATE_KHR,
        VK_PRESENT_MODE_FIFO_RELAXED_KHR,
        VK_PRESENT_MODE_FIFO_KHR,
    ] {
        if modes.contains(&wanted) {
            return Some(wanted);
        }
    }
    modes.first().copied()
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
        if caps.supported_usage_flags & VK_IMAGE_USAGE_TRANSFER_DST_BIT == 0 {
            continue;
        }
        if caps.max_image_extent.width == 0 || caps.max_image_extent.height == 0 {
            continue;
        }
        if select_surface_format(ifns, physical_device, surface).is_none() {
            continue;
        }
        if select_present_mode(ifns, physical_device, surface).is_none() {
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
                return Some((physical_device, index as u32, memory_props));
            }
        }
    }
    None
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
    present_mode: i32,
    images: Vec<VkImage>,
    acquire_semaphore: VkSemaphore,
    render_finished: Vec<VkSemaphore>,
    needs_recreate: bool,

    command_pool: VkCommandPool,
    command_buffer: VkCommandBuffer,
    fence: VkFence,
    fence_pending: bool,

    staging_buffer: VkBuffer,
    staging_memory: VkDeviceMemory,
    staging_mapped: *mut c_void,
    staging_size: u64,
    staging_coherent: bool,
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
            present_mode: 0,
            images: Vec::new(),
            acquire_semaphore: 0,
            render_finished: Vec::new(),
            needs_recreate: false,
            command_pool: 0,
            command_buffer: ptr::null_mut(),
            fence: 0,
            fence_pending: false,
            staging_buffer: 0,
            staging_memory: 0,
            staging_mapped: ptr::null_mut(),
            staging_size: 0,
            staging_coherent: false,
        };
        if !presenter.create_command_resources() {
            eprintln!("vudu_platform: Vulkan command resource creation failed");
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
            command_buffer_count: 1,
        };
        if (self.device_fns.allocate_command_buffers)(
            self.device,
            &alloc_info,
            &mut self.command_buffer,
        ) != VK_SUCCESS
            || self.command_buffer.is_null()
        {
            return false;
        }
        let fence_info = VkFenceCreateInfo {
            s_type: VK_STRUCTURE_TYPE_FENCE_CREATE_INFO,
            p_next: ptr::null(),
            flags: 0,
        };
        if (self.device_fns.create_fence)(
            self.device,
            &fence_info,
            ptr::null(),
            &mut self.fence,
        ) != VK_SUCCESS
            || self.fence == 0
        {
            return false;
        }
        let semaphore_info = VkSemaphoreCreateInfo {
            s_type: VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO,
            p_next: ptr::null(),
            flags: 0,
        };
        if (self.device_fns.create_semaphore)(
            self.device,
            &semaphore_info,
            ptr::null(),
            &mut self.acquire_semaphore,
        ) != VK_SUCCESS
            || self.acquire_semaphore == 0
        {
            return false;
        }
        true
    }

    unsafe fn wait_pending_fence(&mut self) -> bool {
        if !self.fence_pending {
            return true;
        }
        let fences = [self.fence];
        let res = (self.device_fns.wait_for_fences)(self.device, 1, fences.as_ptr(), 1, u64::MAX);
        if res != VK_SUCCESS {
            return false;
        }
        let res = (self.device_fns.reset_fences)(self.device, 1, fences.as_ptr());
        if res != VK_SUCCESS {
            return false;
        }
        self.fence_pending = false;
        true
    }

    unsafe fn destroy_swapchain_objects(&mut self) {
        if !self.device.is_null() {
            if self.swapchain != 0 {
                (self.device_fns.destroy_swapchain_khr)(
                    self.device,
                    self.swapchain,
                    ptr::null(),
                );
                self.swapchain = 0;
            }
            for semaphore in self.render_finished.drain(..) {
                if semaphore != 0 {
                    (self.device_fns.destroy_semaphore)(self.device, semaphore, ptr::null());
                }
            }
        } else {
            self.render_finished.clear();
        }
        self.images.clear();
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
        if !self.wait_pending_fence() {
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
        if caps.supported_usage_flags & VK_IMAGE_USAGE_TRANSFER_DST_BIT == 0 {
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
        let Some(present_mode) =
            select_present_mode(&self.instance_fns, self.physical_device, self.surface)
        else {
            return Err(GpuPresentResult::Failed);
        };
        let min_count = caps.min_image_count.max(1);
        let image_count = if caps.max_image_count == 0 {
            min_count.max(2)
        } else {
            min_count
                .saturating_add(1)
                .min(caps.max_image_count)
                .max(min_count)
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
            image_usage: VK_IMAGE_USAGE_TRANSFER_DST_BIT,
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
        self.present_mode = present_mode;
        self.needs_recreate = false;
        Ok(())
    }

    unsafe fn destroy_staging(&mut self) {
        if !self.device.is_null() {
            if !self.staging_mapped.is_null() {
                (self.device_fns.unmap_memory)(self.device, self.staging_memory);
                self.staging_mapped = ptr::null_mut();
            }
            if self.staging_buffer != 0 {
                (self.device_fns.destroy_buffer)(self.device, self.staging_buffer, ptr::null());
                self.staging_buffer = 0;
            }
            if self.staging_memory != 0 {
                (self.device_fns.free_memory)(self.device, self.staging_memory, ptr::null());
                self.staging_memory = 0;
            }
        }
        self.staging_size = 0;
        self.staging_coherent = false;
    }

    unsafe fn ensure_staging(&mut self, width: usize, height: usize) -> Result<(), GpuPresentResult> {
        let Some(bytes) = width
            .checked_mul(height)
            .and_then(|px| px.checked_mul(4))
            .and_then(|b| u64::try_from(b).ok())
        else {
            return Err(GpuPresentResult::Fallback);
        };
        if self.staging_buffer != 0
            && !self.staging_mapped.is_null()
            && self.staging_size >= bytes
        {
            return Ok(());
        }
        self.destroy_staging();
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
            &mut self.staging_buffer,
        ) != VK_SUCCESS
            || self.staging_buffer == 0
        {
            return Err(GpuPresentResult::Failed);
        }
        let mut requirements: VkMemoryRequirements = zeroed();
        (self.device_fns.get_buffer_memory_requirements)(
            self.device,
            self.staging_buffer,
            &mut requirements,
        );
        let Some((memory_type_index, coherent)) = find_memory_type(
            &self.memory_props,
            requirements.memory_type_bits,
            VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT,
            VK_MEMORY_PROPERTY_HOST_COHERENT_BIT,
        ) else {
            self.destroy_staging();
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
            &mut self.staging_memory,
        ) != VK_SUCCESS
            || self.staging_memory == 0
        {
            self.destroy_staging();
            return Err(GpuPresentResult::Failed);
        }
        if (self.device_fns.bind_buffer_memory)(
            self.device,
            self.staging_buffer,
            self.staging_memory,
            0,
        ) != VK_SUCCESS
        {
            self.destroy_staging();
            return Err(GpuPresentResult::Failed);
        }
        if (self.device_fns.map_memory)(
            self.device,
            self.staging_memory,
            0,
            requirements.size,
            0,
            &mut self.staging_mapped,
        ) != VK_SUCCESS
            || self.staging_mapped.is_null()
        {
            self.destroy_staging();
            return Err(GpuPresentResult::Failed);
        }
        self.staging_size = bytes;
        self.staging_coherent = coherent;
        Ok(())
    }

    /// Upload the full-target frame and present it. On `Fallback`, the caller
    /// presents this frame via its software path and keeps this presenter for
    /// the next frame. On `Failed`, the caller retires it permanently.
    pub fn present(
        &mut self,
        pixels: &[u32],
        width: usize,
        height: usize,
    ) -> GpuPresentResult {
        if self.device.is_null()
            || self.queue.is_null()
            || self.command_pool == 0
            || self.command_buffer.is_null()
            || self.fence == 0
            || self.acquire_semaphore == 0
        {
            return GpuPresentResult::Failed;
        }
        let Some(required) = width.checked_mul(height) else {
            return GpuPresentResult::Fallback;
        };
        if required == 0 || pixels.len() < required {
            return GpuPresentResult::Fallback;
        }
        if width > 16384 || height > 16384 {
            return GpuPresentResult::Fallback;
        }
        unsafe {
            if !self.wait_pending_fence() {
                return GpuPresentResult::Failed;
            }
            if self.needs_recreate
                || self.swapchain == 0
                || self.images.is_empty()
                || self.swapchain_extent.width as usize != width
                || self.swapchain_extent.height as usize != height
            {
                if let Err(result) = self.rebuild_swapchain(width, height) {
                    return result;
                }
            }
            if let Err(result) = self.ensure_staging(width, height) {
                return result;
            }

            let mut image_index: u32 = 0;
            // Short timeout keeps a minimized/hidden window from stalling the
            // main loop; transient timeout falls back to software for this frame.
            let acquire_res = (self.device_fns.acquire_next_image_khr)(
                self.device,
                self.swapchain,
                1_000_000,
                self.acquire_semaphore,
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
            if image_slot >= self.images.len() || image_slot >= self.render_finished.len() {
                return GpuPresentResult::Failed;
            }

            let byte_len = width * height * 4;
            ptr::copy_nonoverlapping(
                pixels.as_ptr() as *const u8,
                self.staging_mapped as *mut u8,
                byte_len,
            );
            if !self.staging_coherent {
                let range = VkMappedMemoryRange {
                    s_type: VK_STRUCTURE_TYPE_MAPPED_MEMORY_RANGE,
                    p_next: ptr::null(),
                    memory: self.staging_memory,
                    offset: 0,
                    size: VK_WHOLE_SIZE,
                };
                if (self.device_fns.flush_mapped_memory_ranges)(
                    self.device,
                    1,
                    &range,
                ) != VK_SUCCESS
                {
                    return GpuPresentResult::Failed;
                }
            }

            if (self.device_fns.reset_command_buffer)(self.command_buffer, 0) != VK_SUCCESS {
                return GpuPresentResult::Failed;
            }
            let begin_info = VkCommandBufferBeginInfo {
                s_type: VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO,
                p_next: ptr::null(),
                flags: VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT,
                p_inheritance_info: ptr::null(),
            };
            if (self.device_fns.begin_command_buffer)(self.command_buffer, &begin_info)
                != VK_SUCCESS
            {
                return GpuPresentResult::Failed;
            }
            let image = self.images[image_slot];
            let subresource_range = VkImageSubresourceRange {
                aspect_mask: VK_IMAGE_ASPECT_COLOR_BIT,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            };
            let to_transfer = VkImageMemoryBarrier {
                s_type: VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER,
                p_next: ptr::null(),
                src_access_mask: 0,
                dst_access_mask: VK_ACCESS_TRANSFER_WRITE_BIT,
                old_layout: VK_IMAGE_LAYOUT_UNDEFINED,
                new_layout: VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                src_queue_family_index: VK_QUEUE_FAMILY_IGNORED,
                dst_queue_family_index: VK_QUEUE_FAMILY_IGNORED,
                image,
                subresource_range,
            };
            (self.device_fns.cmd_pipeline_barrier)(
                self.command_buffer,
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
                    width: width as u32,
                    height: height as u32,
                    depth: 1,
                },
            };
            (self.device_fns.cmd_copy_buffer_to_image)(
                self.command_buffer,
                self.staging_buffer,
                image,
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
                image,
                subresource_range,
            };
            (self.device_fns.cmd_pipeline_barrier)(
                self.command_buffer,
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
            if (self.device_fns.end_command_buffer)(self.command_buffer) != VK_SUCCESS {
                return GpuPresentResult::Failed;
            }

            let wait_semaphores = [self.acquire_semaphore];
            let wait_stages = [VK_PIPELINE_STAGE_TRANSFER_BIT];
            let signal_semaphores = [self.render_finished[image_slot]];
            let command_buffers = [self.command_buffer];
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
            if (self.device_fns.queue_submit)(
                self.queue,
                1,
                &submit_info,
                self.fence,
            ) != VK_SUCCESS
            {
                return GpuPresentResult::Failed;
            }
            self.fence_pending = true;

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
                if self.fence_pending {
                    let fences = [self.fence];
                    let _ = (self.device_fns.wait_for_fences)(
                        self.device,
                        1,
                        fences.as_ptr(),
                        1,
                        u64::MAX,
                    );
                    self.fence_pending = false;
                }
                let _ = (self.device_fns.device_wait_idle)(self.device);
                self.destroy_swapchain_objects();
                self.destroy_staging();
                if self.command_pool != 0 {
                    (self.device_fns.destroy_command_pool)(
                        self.device,
                        self.command_pool,
                        ptr::null(),
                    );
                    self.command_pool = 0;
                }
                if self.fence != 0 {
                    (self.device_fns.destroy_fence)(self.device, self.fence, ptr::null());
                    self.fence = 0;
                }
                if self.acquire_semaphore != 0 {
                    (self.device_fns.destroy_semaphore)(
                        self.device,
                        self.acquire_semaphore,
                        ptr::null(),
                    );
                    self.acquire_semaphore = 0;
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
