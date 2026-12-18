//! Minimal dynamic library loader (`dlopen` / `dlsym` / `dlclose`) for Linux.
//!
//! Used by Vudu's Linux audio backends so binaries can probe PipeWire and
//! PulseAudio at runtime without requiring both libraries at link time.

use std::ffi::{c_char, c_int, c_void, CStr};

const RTLD_NOW: c_int = 0x00002;
const RTLD_LOCAL: c_int = 0x00000;

extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> c_int;
}

/// Owned handle to a dynamically loaded shared library.
pub struct DynLib {
    handle: *mut c_void,
}

// Safety: `dlopen` handles are process-global opaque pointers.
unsafe impl Send for DynLib {}
unsafe impl Sync for DynLib {}

impl DynLib {
    /// Open a shared library by SONAME (e.g. `c"libpipewire-0.3.so.0"`).
    pub fn open(name: &CStr) -> Option<Self> {
        // Safety: `name` is a valid NUL-terminated C string.
        let handle = unsafe { dlopen(name.as_ptr(), RTLD_NOW | RTLD_LOCAL) };
        if handle.is_null() {
            None
        } else {
            Some(Self { handle })
        }
    }

    /// Resolve a symbol from the library and transmute it to `T` (a function pointer).
    ///
    /// # Safety
    /// Caller must ensure `T` matches the exact C ABI signature of `symbol`.
    pub unsafe fn symbol<T: Copy>(&self, symbol: &CStr) -> Option<T> {
        let ptr = dlsym(self.handle, symbol.as_ptr());
        if ptr.is_null() {
            None
        } else {
            Some(std::mem::transmute_copy(&ptr))
        }
    }
}

impl Drop for DynLib {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // Safety: `self.handle` was returned by `dlopen`.
            unsafe {
                dlclose(self.handle);
            }
        }
    }
}
