//! OS-agnostic audio output subsystem for Vudu Engine.
//!
//! Exposes a pull-callback `AudioDevice` (similar to SDL's audio callback)
//! backed directly by PipeWire and PulseAudio on Linux, and a WASAPI stub on
//! Windows. Sample-rate and bit-depth adaptation are handled natively by the
//! OS audio server.

#[cfg(target_os = "linux")]
pub(crate) mod dl;
pub mod music;
#[cfg(target_os = "linux")]
mod pipewire;
#[cfg(target_os = "linux")]
mod pulseaudio;
#[cfg(target_os = "windows")]
mod wasapi;

use crate::PlatformError;

/// Sample representation for `AudioDevice` callbacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleFormat {
    /// Signed 16-bit little-endian PCM (`i16`).
    I16,
}

/// Requested / negotiated audio stream specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioSpec {
    /// Output sample rate in Hz (e.g. 44100 or 48000).
    pub sample_rate: u32,
    /// Number of interleaved channels (2 = stereo).
    pub channels: u16,
    /// Sample format.
    pub format: SampleFormat,
    /// Preferred callback buffer size in frames (e.g. 512 ≈ 11.6 ms at 44100 Hz).
    pub buffer_frames: u32,
}

impl Default for AudioSpec {
    fn default() -> Self {
        Self {
            sample_rate: 44100,
            channels: 2,
            format: SampleFormat::I16,
            buffer_frames: 512,
        }
    }
}

/// Pull-model audio callback invoked on the OS audio thread to fill interleaved
/// `i16` PCM samples (pre-zeroed before each call).
pub type AudioCallback = Box<dyn FnMut(&mut [i16]) + Send + 'static>;

#[cfg(target_os = "linux")]
enum NativeAudio {
    PipeWire(pipewire::PipeWireAudio),
    PulseAudio(pulseaudio::PulseAudio),
}

#[cfg(target_os = "windows")]
enum NativeAudio {
    Wasapi(wasapi::WasapiAudio),
}

/// Active OS audio output device. Dropping stops playback and releases OS resources.
pub struct AudioDevice {
    inner: NativeAudio,
}

impl AudioDevice {
    /// Open a native audio output stream using the best available OS backend.
    ///
    /// On Linux, probes PipeWire first and falls back to PulseAudio.
    pub fn open(spec: AudioSpec, callback: AudioCallback) -> Result<Self, PlatformError> {
        if spec.sample_rate == 0 || spec.channels == 0 {
            return Err(PlatformError::AudioInitFailed("invalid audio spec"));
        }

        #[cfg(target_os = "linux")]
        {
            match pipewire::PipeWireAudio::open(spec, callback) {
                Ok(pw) => Ok(Self {
                    inner: NativeAudio::PipeWire(pw),
                }),
                Err((_pw_err, cb)) => {
                    let pa = pulseaudio::PulseAudio::open(spec, cb)?;
                    Ok(Self {
                        inner: NativeAudio::PulseAudio(pa),
                    })
                }
            }
        }

        #[cfg(target_os = "windows")]
        {
            let w = wasapi::WasapiAudio::open(spec, callback)?;
            Ok(Self {
                inner: NativeAudio::Wasapi(w),
            })
        }
    }

    /// Returns the active audio stream specification.
    pub fn spec(&self) -> AudioSpec {
        match &self.inner {
            #[cfg(target_os = "linux")]
            NativeAudio::PipeWire(pw) => pw.spec(),
            #[cfg(target_os = "linux")]
            NativeAudio::PulseAudio(pa) => pa.spec(),
            #[cfg(target_os = "windows")]
            NativeAudio::Wasapi(w) => w.spec(),
        }
    }

    /// Returns the human-readable name of the active OS audio backend.
    pub fn backend_name(&self) -> &'static str {
        match &self.inner {
            #[cfg(target_os = "linux")]
            NativeAudio::PipeWire(_) => "pipewire",
            #[cfg(target_os = "linux")]
            NativeAudio::PulseAudio(_) => "pulseaudio",
            #[cfg(target_os = "windows")]
            NativeAudio::Wasapi(_) => "wasapi",
        }
    }
}
