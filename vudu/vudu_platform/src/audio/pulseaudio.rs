//! Native Linux PulseAudio backend via runtime-loaded `libpulse-simple.so.0`.
//!
//! Spawns a dedicated audio pump thread that invokes the user's `AudioCallback`
//! and writes interleaved 16-bit signed PCM frames to `pa_simple_write`.
//! PulseAudio handles hardware sample-rate and bit-depth conversion natively.

use std::ffi::{c_char, c_int, c_void};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use crate::audio::dl::DynLib;
use crate::audio::{AudioCallback, AudioSpec};
use crate::PlatformError;

const PA_STREAM_PLAYBACK: c_int = 1;
const PA_SAMPLE_S16LE: c_int = 3;

#[repr(C)]
struct PaSampleSpec {
    format: c_int,
    rate: u32,
    channels: u8,
}

#[repr(C)]
struct PaBufferAttr {
    maxlength: u32,
    tlength: u32,
    prebuf: u32,
    minreq: u32,
    fragsize: u32,
}

type PaSimpleNewFn = unsafe extern "C" fn(
    server: *const c_char,
    name: *const c_char,
    dir: c_int,
    dev: *const c_char,
    stream_name: *const c_char,
    ss: *const PaSampleSpec,
    map: *const c_void,
    attr: *const PaBufferAttr,
    error: *mut c_int,
) -> *mut c_void;

type PaSimpleWriteFn = unsafe extern "C" fn(
    s: *mut c_void,
    data: *const c_void,
    bytes: usize,
    error: *mut c_int,
) -> c_int;

type PaSimpleFlushFn = unsafe extern "C" fn(s: *mut c_void, error: *mut c_int) -> c_int;
type PaSimpleFreeFn = unsafe extern "C" fn(s: *mut c_void);

struct PaApi {
    _lib: DynLib,
    simple_new: PaSimpleNewFn,
    simple_write: PaSimpleWriteFn,
    simple_flush: PaSimpleFlushFn,
    simple_free: PaSimpleFreeFn,
}

impl PaApi {
    fn load() -> Option<Self> {
        let lib = DynLib::open(c"libpulse-simple.so.0")?;
        // Safety: C ABI signatures match `<pulse/simple.h>`.
        unsafe {
            Some(Self {
                simple_new: lib.symbol(c"pa_simple_new")?,
                simple_write: lib.symbol(c"pa_simple_write")?,
                simple_flush: lib.symbol(c"pa_simple_flush")?,
                simple_free: lib.symbol(c"pa_simple_free")?,
                _lib: lib,
            })
        }
    }
}

/// Wrapper to send the opaque `pa_simple*` handle to the dedicated pump thread.
struct SendPtr(*mut c_void);
unsafe impl Send for SendPtr {}

pub struct PulseAudio {
    spec: AudioSpec,
    running: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl PulseAudio {
    pub fn open(spec: AudioSpec, mut callback: AudioCallback) -> Result<Self, PlatformError> {
        let api = PaApi::load().ok_or(PlatformError::AudioInitFailed("pulseaudio: libpulse-simple.so.0 not found"))?;

        let ss = PaSampleSpec {
            format: PA_SAMPLE_S16LE,
            rate: spec.sample_rate,
            channels: spec.channels as u8,
        };

        let bytes_per_frame = (spec.channels as u32) * 2;
        let chunk_bytes = spec.buffer_frames.max(256) * bytes_per_frame;
        let attr = PaBufferAttr {
            maxlength: u32::MAX,
            tlength: chunk_bytes * 2,
            prebuf: u32::MAX,
            minreq: chunk_bytes,
            fragsize: u32::MAX,
        };

        let mut err: c_int = 0;
        // Safety: All pointers are valid or NULL as permitted by `pa_simple_new`.
        let stream = unsafe {
            (api.simple_new)(
                ptr::null(),
                c"vudu-engine".as_ptr(),
                PA_STREAM_PLAYBACK,
                ptr::null(),
                c"Game Audio".as_ptr(),
                &ss,
                ptr::null(),
                &attr,
                &mut err,
            )
        };
        if stream.is_null() {
            return Err(PlatformError::AudioInitFailed("pulseaudio: pa_simple_new failed"));
        }

        let running = Arc::new(AtomicBool::new(true));
        let running_clone = Arc::clone(&running);
        let stream_ptr = SendPtr(stream);
        let sample_count = (spec.buffer_frames.max(256) as usize) * (spec.channels as usize);

        let thread = thread::Builder::new()
            .name("vudu-pulseaudio".into())
            .spawn(move || {
                let stream_ptr = stream_ptr;
                let s = stream_ptr.0;
                let mut buf = vec![0i16; sample_count];
                let byte_len = buf.len() * std::mem::size_of::<i16>();
                let mut write_err: c_int = 0;

                while running_clone.load(Ordering::Relaxed) {
                    buf.fill(0);
                    callback(&mut buf);
                    // Safety: `s` is a valid `pa_simple*` owned by this thread; `buf` is `byte_len` bytes.
                    let rc = unsafe {
                        (api.simple_write)(s, buf.as_ptr() as *const c_void, byte_len, &mut write_err)
                    };
                    if rc < 0 {
                        break;
                    }
                }

                // Safety: Stream is still valid and owned exclusively by this thread.
                unsafe {
                    (api.simple_flush)(s, &mut write_err);
                    (api.simple_free)(s);
                }
            })
            .map_err(|_| {
                unsafe { (api.simple_free)(stream) };
                PlatformError::AudioInitFailed("pulseaudio: failed to spawn audio thread")
            })?;

        Ok(Self {
            spec,
            running,
            thread: Some(thread),
        })
    }

    pub fn spec(&self) -> AudioSpec {
        self.spec
    }
}

impl Drop for PulseAudio {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}
