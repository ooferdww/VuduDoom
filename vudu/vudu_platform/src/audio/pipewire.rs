//! Native Linux PipeWire backend via runtime-loaded `libpipewire-0.3.so.0`.
//!
//! Uses `pw_thread_loop` + `pw_stream_new_simple` with a pure-Rust SPA
//! `SPA_AUDIO_FORMAT_S16_LE` format pod so PipeWire natively handles sample-rate
//! resampling and hardware bit-depth conversion.

use std::ffi::{c_char, c_int, c_void};
use std::ptr;

use crate::audio::dl::DynLib;
use crate::audio::{AudioCallback, AudioSpec};
use crate::PlatformError;

// PipeWire constants (from `<pipewire/stream.h>` and `<spa/param/audio/raw.h>`)
const PW_VERSION_STREAM_EVENTS: u32 = 2;
const PW_DIRECTION_OUTPUT: c_int = 1;
const PW_ID_ANY: u32 = 0xffff_ffff;
const PW_STREAM_FLAG_AUTOCONNECT: u32 = 1 << 0;
const PW_STREAM_FLAG_MAP_BUFFERS: u32 = 1 << 2;
const PW_STREAM_FLAG_RT_PROCESS: u32 = 1 << 4;

// SPA Pod constants (from `<spa/pod/pod.h>` and `<spa/param/format.h>`)
const SPA_TYPE_ID: u32 = 3;
const SPA_TYPE_INT: u32 = 4;
const SPA_TYPE_OBJECT: u32 = 15;
const SPA_TYPE_OBJECT_FORMAT: u32 = 0x40003;
const SPA_PARAM_ENUM_FORMAT: u32 = 3;
const SPA_FORMAT_MEDIA_TYPE: u32 = 1;
const SPA_FORMAT_MEDIA_SUBTYPE: u32 = 2;
const SPA_FORMAT_AUDIO_FORMAT: u32 = 0x10001;
const SPA_FORMAT_AUDIO_RATE: u32 = 0x10003;
const SPA_FORMAT_AUDIO_CHANNELS: u32 = 0x10004;
const SPA_MEDIA_TYPE_AUDIO: u32 = 1;
const SPA_MEDIA_SUBTYPE_RAW: u32 = 1;
const SPA_AUDIO_FORMAT_S16_LE: u32 = 259; // SPA_AUDIO_FORMAT_S16_LE

#[repr(C)]
struct PwStreamEvents {
    version: u32,
    destroy: Option<unsafe extern "C" fn(*mut c_void)>,
    state_changed: Option<unsafe extern "C" fn(*mut c_void, c_int, c_int, *const c_char)>,
    control_info: Option<unsafe extern "C" fn(*mut c_void, u32, *const c_void)>,
    io_changed: Option<unsafe extern "C" fn(*mut c_void, u32, *mut c_void, u32)>,
    param_changed: Option<unsafe extern "C" fn(*mut c_void, u32, *const c_void)>,
    add_buffer: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    remove_buffer: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    process: Option<unsafe extern "C" fn(*mut c_void)>,
    drained: Option<unsafe extern "C" fn(*mut c_void)>,
    command: Option<unsafe extern "C" fn(*mut c_void, *const c_void)>,
    trigger_done: Option<unsafe extern "C" fn(*mut c_void)>,
}

#[repr(C)]
struct SpaChunk {
    offset: u32,
    size: u32,
    stride: i32,
    flags: i32,
}

#[repr(C)]
struct SpaData {
    type_: u32,
    flags: u32,
    fd: i64,
    mapoffset: u32,
    maxsize: u32,
    data: *mut c_void,
    chunk: *mut SpaChunk,
}

#[repr(C)]
struct SpaBuffer {
    n_metas: u32,
    n_datas: u32,
    metas: *mut c_void,
    datas: *mut SpaData,
}

#[repr(C)]
struct PwBuffer {
    buffer: *mut SpaBuffer,
    user_data: *mut c_void,
    size: u64,
    requested: u64,
    time: u64,
}

type PwInitFn = unsafe extern "C" fn(*mut c_int, *mut *mut *mut c_char);
type PwThreadLoopNewFn = unsafe extern "C" fn(*const c_char, *const c_void) -> *mut c_void;
type PwThreadLoopGetLoopFn = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
type PwThreadLoopStartFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type PwThreadLoopStopFn = unsafe extern "C" fn(*mut c_void);
type PwThreadLoopLockFn = unsafe extern "C" fn(*mut c_void);
type PwThreadLoopUnlockFn = unsafe extern "C" fn(*mut c_void);
type PwThreadLoopDestroyFn = unsafe extern "C" fn(*mut c_void);
type PwPropertiesNewFn = unsafe extern "C" fn(*const c_char, ...) -> *mut c_void;
type PwStreamNewSimpleFn = unsafe extern "C" fn(
    loop_: *mut c_void,
    name: *const c_char,
    props: *mut c_void,
    events: *const PwStreamEvents,
    data: *mut c_void,
) -> *mut c_void;
type PwStreamConnectFn = unsafe extern "C" fn(
    stream: *mut c_void,
    direction: c_int,
    target_id: u32,
    flags: u32,
    params: *mut *const c_void,
    n_params: u32,
) -> c_int;
type PwStreamDequeueBufferFn = unsafe extern "C" fn(*mut c_void) -> *mut PwBuffer;
type PwStreamQueueBufferFn = unsafe extern "C" fn(*mut c_void, *mut PwBuffer) -> c_int;
type PwStreamDestroyFn = unsafe extern "C" fn(*mut c_void);

struct PwApi {
    _lib: DynLib,
    init: PwInitFn,
    thread_loop_new: PwThreadLoopNewFn,
    thread_loop_get_loop: PwThreadLoopGetLoopFn,
    thread_loop_start: PwThreadLoopStartFn,
    thread_loop_stop: PwThreadLoopStopFn,
    thread_loop_lock: PwThreadLoopLockFn,
    thread_loop_unlock: PwThreadLoopUnlockFn,
    thread_loop_destroy: PwThreadLoopDestroyFn,
    properties_new: PwPropertiesNewFn,
    stream_new_simple: PwStreamNewSimpleFn,
    stream_connect: PwStreamConnectFn,
    stream_dequeue_buffer: PwStreamDequeueBufferFn,
    stream_queue_buffer: PwStreamQueueBufferFn,
    stream_destroy: PwStreamDestroyFn,
}

impl PwApi {
    fn load() -> Option<Self> {
        let lib = DynLib::open(c"libpipewire-0.3.so.0")?;
        // Safety: C ABI signatures match `<pipewire/pipewire.h>`.
        unsafe {
            Some(Self {
                init: lib.symbol(c"pw_init")?,
                thread_loop_new: lib.symbol(c"pw_thread_loop_new")?,
                thread_loop_get_loop: lib.symbol(c"pw_thread_loop_get_loop")?,
                thread_loop_start: lib.symbol(c"pw_thread_loop_start")?,
                thread_loop_stop: lib.symbol(c"pw_thread_loop_stop")?,
                thread_loop_lock: lib.symbol(c"pw_thread_loop_lock")?,
                thread_loop_unlock: lib.symbol(c"pw_thread_loop_unlock")?,
                thread_loop_destroy: lib.symbol(c"pw_thread_loop_destroy")?,
                properties_new: lib.symbol(c"pw_properties_new")?,
                stream_new_simple: lib.symbol(c"pw_stream_new_simple")?,
                stream_connect: lib.symbol(c"pw_stream_connect")?,
                stream_dequeue_buffer: lib.symbol(c"pw_stream_dequeue_buffer")?,
                stream_queue_buffer: lib.symbol(c"pw_stream_queue_buffer")?,
                stream_destroy: lib.symbol(c"pw_stream_destroy")?,
                _lib: lib,
            })
        }
    }
}

/// Pure-Rust SPA `SPA_TYPE_OBJECT_Format` pod for raw S16_LE audio.
///
/// Layout matches `<spa/pod/pod.h>`:
/// - `spa_pod` (size: u32, type: u32)
/// - `spa_pod_object_body` (type: u32, id: u32)
/// - 5 `spa_pod_prop` entries (each 24 bytes, 8-byte aligned):
///   `[key: u32, flags: u32, value.size: u32 (4), value.type: u32, value: u32, pad: u32]`
#[repr(C, align(8))]
struct SpaAudioFormatPod {
    pod_size: u32,
    pod_type: u32,
    obj_type: u32,
    obj_id: u32,
    props: [[u32; 6]; 5],
}

impl SpaAudioFormatPod {
    fn new_s16_le(rate: u32, channels: u16) -> Self {
        let prop = |key: u32, val_type: u32, val: u32| -> [u32; 6] {
            [key, 0, 4, val_type, val, 0]
        };
        Self {
            // Body size = 8 (obj_type + obj_id) + 5 * 24 = 128 bytes
            pod_size: 8 + 5 * 24,
            pod_type: SPA_TYPE_OBJECT,
            obj_type: SPA_TYPE_OBJECT_FORMAT,
            obj_id: SPA_PARAM_ENUM_FORMAT,
            props: [
                prop(SPA_FORMAT_MEDIA_TYPE, SPA_TYPE_ID, SPA_MEDIA_TYPE_AUDIO),
                prop(SPA_FORMAT_MEDIA_SUBTYPE, SPA_TYPE_ID, SPA_MEDIA_SUBTYPE_RAW),
                prop(SPA_FORMAT_AUDIO_FORMAT, SPA_TYPE_ID, SPA_AUDIO_FORMAT_S16_LE),
                prop(SPA_FORMAT_AUDIO_RATE, SPA_TYPE_INT, rate),
                prop(SPA_FORMAT_AUDIO_CHANNELS, SPA_TYPE_INT, channels as u32),
            ],
        }
    }
}

struct CallbackCtx {
    stream: *mut c_void,
    channels: usize,
    dequeue_buffer: PwStreamDequeueBufferFn,
    queue_buffer: PwStreamQueueBufferFn,
    callback: AudioCallback,
}

unsafe extern "C" fn on_process(userdata: *mut c_void) {
    let ctx = &mut *(userdata as *mut CallbackCtx);
    if ctx.stream.is_null() {
        return;
    }

    let pw_buf = (ctx.dequeue_buffer)(ctx.stream);
    if pw_buf.is_null() {
        return;
    }

    let spa_buf = (*pw_buf).buffer;
    if !spa_buf.is_null() && (*spa_buf).n_datas > 0 && !(*spa_buf).datas.is_null() {
        let data = &mut *(*spa_buf).datas;
        if !data.data.is_null() && !data.chunk.is_null() {
            let stride = ctx.channels * std::mem::size_of::<i16>();
            let max_frames = (data.maxsize as usize) / stride;
            let requested_frames = if (*pw_buf).requested > 0 {
                ((*pw_buf).requested as usize).min(max_frames)
            } else {
                max_frames
            };
            let sample_count = requested_frames * ctx.channels;
            if sample_count > 0 {
                let dst = std::slice::from_raw_parts_mut(data.data as *mut i16, sample_count);
                dst.fill(0);
                (ctx.callback)(dst);
            }
            let chunk = &mut *data.chunk;
            chunk.offset = 0;
            chunk.stride = stride as i32;
            chunk.size = (requested_frames * stride) as u32;
        }
    }

    (ctx.queue_buffer)(ctx.stream, pw_buf);
}

pub struct PipeWireAudio {
    api: PwApi,
    spec: AudioSpec,
    thread_loop: *mut c_void,
    stream: *mut c_void,
    _events: Box<PwStreamEvents>,
    ctx: *mut CallbackCtx,
}

// Safety: PipeWire `pw_thread_loop` is thread-safe when synchronized via lock/unlock.
unsafe impl Send for PipeWireAudio {}

impl PipeWireAudio {
    pub fn open(
        spec: AudioSpec,
        callback: AudioCallback,
    ) -> Result<Self, (PlatformError, AudioCallback)> {
        let api = match PwApi::load() {
            Some(a) => a,
            None => {
                return Err((
                    PlatformError::AudioInitFailed("pipewire: libpipewire-0.3.so.0 not found"),
                    callback,
                ));
            }
        };

        // Safety: `pw_init(NULL, NULL)` is safe to call multiple times.
        unsafe { (api.init)(ptr::null_mut(), ptr::null_mut()) };

        let thread_loop = unsafe { (api.thread_loop_new)(c"vudu-pipewire".as_ptr(), ptr::null()) };
        if thread_loop.is_null() {
            return Err((
                PlatformError::AudioInitFailed("pipewire: pw_thread_loop_new failed"),
                callback,
            ));
        }

        let pw_loop = unsafe { (api.thread_loop_get_loop)(thread_loop) };

        let ctx = Box::into_raw(Box::new(CallbackCtx {
            stream: ptr::null_mut(),
            channels: spec.channels as usize,
            dequeue_buffer: api.stream_dequeue_buffer,
            queue_buffer: api.stream_queue_buffer,
            callback,
        }));

        let events = Box::new(PwStreamEvents {
            version: PW_VERSION_STREAM_EVENTS,
            destroy: None,
            state_changed: None,
            control_info: None,
            io_changed: None,
            param_changed: None,
            add_buffer: None,
            remove_buffer: None,
            process: Some(on_process),
            drained: None,
            command: None,
            trigger_done: None,
        });

        let props = unsafe {
            (api.properties_new)(
                c"media.type".as_ptr(),
                c"Audio".as_ptr(),
                c"media.category".as_ptr(),
                c"Playback".as_ptr(),
                c"media.role".as_ptr(),
                c"Game".as_ptr(),
                ptr::null::<c_char>(),
            )
        };

        let stream = unsafe {
            (api.stream_new_simple)(
                pw_loop,
                c"vudu-engine".as_ptr(),
                props,
                &*events,
                ctx as *mut c_void,
            )
        };
        if stream.is_null() {
            let cb = unsafe {
                let b = Box::from_raw(ctx);
                (api.thread_loop_destroy)(thread_loop);
                b.callback
            };
            return Err((
                PlatformError::AudioInitFailed("pipewire: pw_stream_new_simple failed"),
                cb,
            ));
        }

        unsafe { (*ctx).stream = stream };

        let format_pod = SpaAudioFormatPod::new_s16_le(spec.sample_rate, spec.channels);
        let mut param_ptr: *const c_void = (&format_pod as *const SpaAudioFormatPod) as *const c_void;

        let rc = unsafe {
            (api.stream_connect)(
                stream,
                PW_DIRECTION_OUTPUT,
                PW_ID_ANY,
                PW_STREAM_FLAG_AUTOCONNECT | PW_STREAM_FLAG_MAP_BUFFERS | PW_STREAM_FLAG_RT_PROCESS,
                &mut param_ptr,
                1,
            )
        };
        if rc < 0 {
            let cb = unsafe {
                (api.stream_destroy)(stream);
                let b = Box::from_raw(ctx);
                (api.thread_loop_destroy)(thread_loop);
                b.callback
            };
            return Err((
                PlatformError::AudioInitFailed("pipewire: pw_stream_connect failed"),
                cb,
            ));
        }

        let start_rc = unsafe { (api.thread_loop_start)(thread_loop) };
        if start_rc < 0 {
            let cb = unsafe {
                (api.stream_destroy)(stream);
                let b = Box::from_raw(ctx);
                (api.thread_loop_destroy)(thread_loop);
                b.callback
            };
            return Err((
                PlatformError::AudioInitFailed("pipewire: pw_thread_loop_start failed"),
                cb,
            ));
        }

        Ok(Self {
            api,
            spec,
            thread_loop,
            stream,
            _events: events,
            ctx,
        })
    }

    pub fn spec(&self) -> AudioSpec {
        self.spec
    }
}

impl Drop for PipeWireAudio {
    fn drop(&mut self) {
        unsafe {
            (self.api.thread_loop_lock)(self.thread_loop);
            (self.api.stream_destroy)(self.stream);
            (self.api.thread_loop_unlock)(self.thread_loop);
            (self.api.thread_loop_stop)(self.thread_loop);
            (self.api.thread_loop_destroy)(self.thread_loop);
            drop(Box::from_raw(self.ctx));
        }
    }
}
