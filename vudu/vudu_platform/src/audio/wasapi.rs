//! Native Windows WASAPI Shared-mode audio backend (zero external crates).
//!
//! Uses `IAudioClient` in event-driven shared mode with `AUTOCONVERTPCM` so
//! Windows natively handles resampling and hardware format conversion from `i16`.

#[cfg(not(target_os = "windows"))]
use crate::audio::{AudioCallback, AudioSpec};
#[cfg(not(target_os = "windows"))]
use crate::PlatformError;

#[cfg(not(target_os = "windows"))]
pub struct WasapiAudio {
    spec: AudioSpec,
}

#[cfg(not(target_os = "windows"))]
impl WasapiAudio {
    pub fn open(_spec: AudioSpec, _callback: AudioCallback) -> Result<Self, PlatformError> {
        Err(PlatformError::UnsupportedBackend("wasapi"))
    }

    pub fn spec(&self) -> AudioSpec {
        self.spec
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use std::ffi::c_void;
    use std::ptr;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread::{self, JoinHandle};

    use crate::audio::{AudioCallback, AudioSpec};
    use crate::PlatformError;

    type HResult = i32;
    type Handle = *mut c_void;

    const S_OK: HResult = 0;
    const S_FALSE: HResult = 1;
    const RPC_E_CHANGED_MODE: HResult = 0x8001_0106u32 as i32;
    const COINIT_MULTITHREADED: u32 = 0x0;
    const CLSCTX_ALL: u32 = 0x17;
    const E_RENDER: u32 = 0;
    const E_CONSOLE: u32 = 0;

    const AUDCLNT_SHAREMODE_SHARED: u32 = 0;
    const AUDCLNT_STREAMFLAGS_EVENTCALLBACK: u32 = 0x0004_0000;
    const AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM: u32 = 0x8000_0000;
    const AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY: u32 = 0x0800_0000;

    const WAVE_FORMAT_PCM: u16 = 1;
    const WAIT_OBJECT_0: u32 = 0;
    const THREAD_PRIORITY_TIME_CRITICAL: i32 = 15;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    const CLSID_MM_DEVICE_ENUMERATOR: Guid = Guid {
        data1: 0xBCDE_0395,
        data2: 0xE52F,
        data3: 0x467C,
        data4: [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E],
    };
    const IID_IMM_DEVICE_ENUMERATOR: Guid = Guid {
        data1: 0xA956_64D2,
        data2: 0x9614,
        data3: 0x4F35,
        data4: [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6],
    };
    const IID_IAUDIO_CLIENT: Guid = Guid {
        data1: 0x1CB9_AD4C,
        data2: 0xDBFA,
        data3: 0x4C32,
        data4: [0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2],
    };
    const IID_IAUDIO_RENDER_CLIENT: Guid = Guid {
        data1: 0xF294_ACFC,
        data2: 0x3146,
        data3: 0x4483,
        data4: [0xA7, 0xBF, 0xAD, 0xDC, 0xA7, 0xC2, 0x60, 0xE2],
    };

    #[repr(C, packed)]
    struct WaveFormatEx {
        w_format_tag: u16,
        n_channels: u16,
        n_samples_per_sec: u32,
        n_avg_bytes_per_sec: u32,
        n_block_align: u16,
        w_bits_per_sample: u16,
        cb_size: u16,
    }

    // Minimal COM vtables (only slots we call + placeholders for preceding slots).
    #[repr(C)]
    struct IMMDeviceEnumerator {
        vtbl: *const IMMDeviceEnumeratorVtbl,
    }
    #[repr(C)]
    struct IMMDeviceEnumeratorVtbl {
        _qi: *const c_void,
        _add_ref: *const c_void,
        release: unsafe extern "system" fn(*mut IMMDeviceEnumerator) -> u32,
        _enum_audio_endpoints: *const c_void,
        get_default_audio_endpoint: unsafe extern "system" fn(
            *mut IMMDeviceEnumerator,
            u32,
            u32,
            *mut *mut IMMDevice,
        ) -> HResult,
    }

    #[repr(C)]
    struct IMMDevice {
        vtbl: *const IMMDeviceVtbl,
    }
    #[repr(C)]
    struct IMMDeviceVtbl {
        _qi: *const c_void,
        _add_ref: *const c_void,
        release: unsafe extern "system" fn(*mut IMMDevice) -> u32,
        activate: unsafe extern "system" fn(
            *mut IMMDevice,
            *const Guid,
            u32,
            *mut c_void,
            *mut *mut c_void,
        ) -> HResult,
    }

    #[repr(C)]
    struct IAudioClient {
        vtbl: *const IAudioClientVtbl,
    }
    #[repr(C)]
    struct IAudioClientVtbl {
        _qi: *const c_void,
        _add_ref: *const c_void,
        release: unsafe extern "system" fn(*mut IAudioClient) -> u32,
        initialize: unsafe extern "system" fn(
            *mut IAudioClient,
            u32,
            u32,
            i64,
            i64,
            *const WaveFormatEx,
            *const Guid,
        ) -> HResult,
        get_buffer_size: unsafe extern "system" fn(*mut IAudioClient, *mut u32) -> HResult,
        _get_stream_latency: *const c_void,
        get_current_padding: unsafe extern "system" fn(*mut IAudioClient, *mut u32) -> HResult,
        _is_format_supported: *const c_void,
        _get_mix_format: *const c_void,
        _get_device_period: *const c_void,
        start: unsafe extern "system" fn(*mut IAudioClient) -> HResult,
        stop: unsafe extern "system" fn(*mut IAudioClient) -> HResult,
        _reset: *const c_void,
        set_event_handle: unsafe extern "system" fn(*mut IAudioClient, Handle) -> HResult,
        get_service:
            unsafe extern "system" fn(*mut IAudioClient, *const Guid, *mut *mut c_void) -> HResult,
    }

    #[repr(C)]
    struct IAudioRenderClient {
        vtbl: *const IAudioRenderClientVtbl,
    }
    #[repr(C)]
    struct IAudioRenderClientVtbl {
        _qi: *const c_void,
        _add_ref: *const c_void,
        release: unsafe extern "system" fn(*mut IAudioRenderClient) -> u32,
        get_buffer:
            unsafe extern "system" fn(*mut IAudioRenderClient, u32, *mut *mut u8) -> HResult,
        release_buffer: unsafe extern "system" fn(*mut IAudioRenderClient, u32, u32) -> HResult,
    }

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> HResult;
        fn CoUninitialize();
        fn CoCreateInstance(
            rclsid: *const Guid,
            p_unk_outer: *mut c_void,
            dw_cls_context: u32,
            riid: *const Guid,
            ppv: *mut *mut c_void,
        ) -> HResult;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateEventW(
            attrs: *mut c_void,
            manual_reset: i32,
            initial_state: i32,
            name: *const u16,
        ) -> Handle;
        fn SetEvent(handle: Handle) -> i32;
        fn WaitForSingleObject(handle: Handle, ms: u32) -> u32;
        fn CloseHandle(handle: Handle) -> i32;
        fn GetCurrentThread() -> Handle;
        fn SetThreadPriority(thread: Handle, priority: i32) -> i32;
    }

    pub struct WasapiAudio {
        spec: AudioSpec,
        stop_flag: Arc<AtomicBool>,
        wake_event: Handle,
        thread: Option<JoinHandle<()>>,
    }

    // Safety: `wake_event` is an OS `HANDLE` used only to signal thread exit.
    unsafe impl Send for WasapiAudio {}

    impl WasapiAudio {
        pub fn open(spec: AudioSpec, callback: AudioCallback) -> Result<Self, PlatformError> {
            let wake_event = unsafe { CreateEventW(ptr::null_mut(), 0, 0, ptr::null()) };
            if wake_event.is_null() {
                return Err(PlatformError::AudioInitFailed(
                    "wasapi: CreateEventW failed",
                ));
            }

            let stop_flag = Arc::new(AtomicBool::new(false));
            let stop_clone = Arc::clone(&stop_flag);
            let event_addr = wake_event as usize;

            // Synchronize initialization result back to the caller.
            let (tx, rx) = std::sync::mpsc::sync_channel::<Result<(), &'static str>>(1);

            let handle = thread::Builder::new()
                .name("vudu-wasapi".to_string())
                .spawn(move || {
                    let ev = event_addr as Handle;
                    run_wasapi_thread(spec, callback, stop_clone, ev, tx);
                })
                .map_err(|_| {
                    unsafe { CloseHandle(wake_event) };
                    PlatformError::AudioInitFailed("wasapi: failed to spawn audio thread")
                })?;

            match rx.recv() {
                Ok(Ok(())) => Ok(Self {
                    spec,
                    stop_flag,
                    wake_event,
                    thread: Some(handle),
                }),
                Ok(Err(msg)) => {
                    let _ = handle.join();
                    unsafe { CloseHandle(wake_event) };
                    Err(PlatformError::AudioInitFailed(msg))
                }
                Err(_) => {
                    let _ = handle.join();
                    unsafe { CloseHandle(wake_event) };
                    Err(PlatformError::AudioInitFailed(
                        "wasapi: audio thread aborted during init",
                    ))
                }
            }
        }

        pub fn spec(&self) -> AudioSpec {
            self.spec
        }
    }

    impl Drop for WasapiAudio {
        fn drop(&mut self) {
            self.stop_flag.store(true, Ordering::Release);
            unsafe { SetEvent(self.wake_event) };
            if let Some(handle) = self.thread.take() {
                let _ = handle.join();
            }
            unsafe { CloseHandle(self.wake_event) };
        }
    }

    fn run_wasapi_thread(
        spec: AudioSpec,
        mut callback: AudioCallback,
        stop_flag: Arc<AtomicBool>,
        event: Handle,
        init_tx: std::sync::mpsc::SyncSender<Result<(), &'static str>>,
    ) {
        unsafe {
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);

            let co_hr = CoInitializeEx(ptr::null_mut(), COINIT_MULTITHREADED);
            let should_uninit = co_hr == S_OK || co_hr == S_FALSE;
            if !should_uninit && co_hr != RPC_E_CHANGED_MODE {
                let _ = init_tx.send(Err("wasapi: CoInitializeEx failed"));
                return;
            }

            let mut enumerator: *mut IMMDeviceEnumerator = ptr::null_mut();
            let hr = CoCreateInstance(
                &CLSID_MM_DEVICE_ENUMERATOR,
                ptr::null_mut(),
                CLSCTX_ALL,
                &IID_IMM_DEVICE_ENUMERATOR,
                (&mut enumerator as *mut *mut IMMDeviceEnumerator) as *mut *mut c_void,
            );
            if hr < 0 || enumerator.is_null() {
                if should_uninit {
                    CoUninitialize();
                }
                let _ = init_tx.send(Err("wasapi: CoCreateInstance(MMDeviceEnumerator) failed"));
                return;
            }

            let mut device: *mut IMMDevice = ptr::null_mut();
            let hr = ((*(*enumerator).vtbl).get_default_audio_endpoint)(
                enumerator,
                E_RENDER,
                E_CONSOLE,
                &mut device,
            );
            ((*(*enumerator).vtbl).release)(enumerator);
            if hr < 0 || device.is_null() {
                if should_uninit {
                    CoUninitialize();
                }
                let _ = init_tx.send(Err("wasapi: no default audio render endpoint"));
                return;
            }

            let mut client: *mut IAudioClient = ptr::null_mut();
            let hr = ((*(*device).vtbl).activate)(
                device,
                &IID_IAUDIO_CLIENT,
                CLSCTX_ALL,
                ptr::null_mut(),
                (&mut client as *mut *mut IAudioClient) as *mut *mut c_void,
            );
            ((*(*device).vtbl).release)(device);
            if hr < 0 || client.is_null() {
                if should_uninit {
                    CoUninitialize();
                }
                let _ = init_tx.send(Err("wasapi: IMMDevice::Activate(IAudioClient) failed"));
                return;
            }

            let block_align = spec.channels * 2;
            let fmt = WaveFormatEx {
                w_format_tag: WAVE_FORMAT_PCM,
                n_channels: spec.channels,
                n_samples_per_sec: spec.sample_rate,
                n_avg_bytes_per_sec: spec.sample_rate * (block_align as u32),
                n_block_align: block_align,
                w_bits_per_sample: 16,
                cb_size: 0,
            };

            // 20 ms shared buffer (in 100-nanosecond units)
            let buffer_duration_hns: i64 = 200_000;
            let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;

            let hr = ((*(*client).vtbl).initialize)(
                client,
                AUDCLNT_SHAREMODE_SHARED,
                flags,
                buffer_duration_hns,
                0,
                &fmt,
                ptr::null(),
            );
            if hr < 0 {
                ((*(*client).vtbl).release)(client);
                if should_uninit {
                    CoUninitialize();
                }
                let _ = init_tx.send(Err("wasapi: IAudioClient::Initialize failed"));
                return;
            }

            let hr = ((*(*client).vtbl).set_event_handle)(client, event);
            if hr < 0 {
                ((*(*client).vtbl).release)(client);
                if should_uninit {
                    CoUninitialize();
                }
                let _ = init_tx.send(Err("wasapi: SetEventHandle failed"));
                return;
            }

            let mut buffer_frames: u32 = 0;
            let hr = ((*(*client).vtbl).get_buffer_size)(client, &mut buffer_frames);
            if hr < 0 || buffer_frames == 0 {
                ((*(*client).vtbl).release)(client);
                if should_uninit {
                    CoUninitialize();
                }
                let _ = init_tx.send(Err("wasapi: GetBufferSize failed"));
                return;
            }

            let mut render: *mut IAudioRenderClient = ptr::null_mut();
            let hr = ((*(*client).vtbl).get_service)(
                client,
                &IID_IAUDIO_RENDER_CLIENT,
                (&mut render as *mut *mut IAudioRenderClient) as *mut *mut c_void,
            );
            if hr < 0 || render.is_null() {
                ((*(*client).vtbl).release)(client);
                if should_uninit {
                    CoUninitialize();
                }
                let _ = init_tx.send(Err("wasapi: GetService(IAudioRenderClient) failed"));
                return;
            }

            // Pre-fill initial buffer with silence before starting.
            let mut data_ptr: *mut u8 = ptr::null_mut();
            if ((*(*render).vtbl).get_buffer)(render, buffer_frames, &mut data_ptr) >= 0
                && !data_ptr.is_null()
            {
                let samples = (buffer_frames as usize) * (spec.channels as usize);
                std::slice::from_raw_parts_mut(data_ptr as *mut i16, samples).fill(0);
                ((*(*render).vtbl).release_buffer)(render, buffer_frames, 0);
            }

            let hr = ((*(*client).vtbl).start)(client);
            if hr < 0 {
                ((*(*render).vtbl).release)(render);
                ((*(*client).vtbl).release)(client);
                if should_uninit {
                    CoUninitialize();
                }
                let _ = init_tx.send(Err("wasapi: IAudioClient::Start failed"));
                return;
            }

            let _ = init_tx.send(Ok(()));

            let channels = spec.channels as usize;
            while !stop_flag.load(Ordering::Acquire) {
                let wait = WaitForSingleObject(event, 100);
                if stop_flag.load(Ordering::Acquire) {
                    break;
                }
                if wait != WAIT_OBJECT_0 {
                    continue;
                }

                let mut padding: u32 = 0;
                if ((*(*client).vtbl).get_current_padding)(client, &mut padding) < 0 {
                    break;
                }
                let avail = buffer_frames.saturating_sub(padding);
                if avail == 0 {
                    continue;
                }

                let mut ptr_out: *mut u8 = ptr::null_mut();
                if ((*(*render).vtbl).get_buffer)(render, avail, &mut ptr_out) >= 0
                    && !ptr_out.is_null()
                {
                    let dst = std::slice::from_raw_parts_mut(
                        ptr_out as *mut i16,
                        (avail as usize) * channels,
                    );
                    dst.fill(0);
                    (callback)(dst);
                    ((*(*render).vtbl).release_buffer)(render, avail, 0);
                }
            }

            ((*(*client).vtbl).stop)(client);
            ((*(*render).vtbl).release)(render);
            ((*(*client).vtbl).release)(client);
            if should_uninit {
                CoUninitialize();
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub use imp::WasapiAudio;