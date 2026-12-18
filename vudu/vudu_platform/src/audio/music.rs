//! OS-agnostic MUS and MIDI music synthesizer for Vudu Engine, powered by `rustysynth-ext`.
//!
//! Supports:
//! - Direct DMX `"MUS\x1a"` playback at 140 Hz without intermediate `.mid` serialization.
//! - Standard `"MThd"` MIDI file playback via `rustysynth_ext::MidiFileSequencer`.
//! - SoundFont 2 (`.sf2`) and SoundFont 3 (`.sf3`) instruments with automatic system path probing.
//! - Zero-allocation stereo rendering directly into an interleaved `i16` mix buffer.

use std::fs::File;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustysynth_ext::{MidiFile, MidiFileSequencer, SoundFont, Synthesizer, SynthesizerSettings};

use crate::PlatformError;

/// DMX MUS tick rate: 140 ticks per second.
const MUS_TICKS_PER_SEC: f64 = 140.0;

/// Bundled default General MIDI SoundFont (`TimGM6mb.sf2`).
const BUNDLED_SOUNDFONT: &[u8] = include_bytes!("../../../vudu_assets/soundfonts/TimGM6mb.sf2");

/// Map a DMX MUS channel (`0..=15`) to a General MIDI channel (`0..=15`).
///
/// In DMX MUS, channel 15 is percussion (General MIDI channel 9).
/// Channels 0..=8 stay 0..=8; channels 9..=14 shift to 10..=15 to avoid colliding with percussion.
#[inline]
pub fn mus_channel_to_midi(mus_ch: u8) -> i32 {
    match mus_ch & 0x0F {
        15 => 9,
        c if c < 9 => c as i32,
        c => (c + 1) as i32,
    }
}

/// A single decoded DMX MUS event with its delta delay (in MUS ticks) *after* this event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MusEvent {
    channel: i32,
    command: i32,
    data1: i32,
    data2: i32,
    /// Delay in 140 Hz MUS ticks to wait *after* dispatching this event.
    delay_ticks: u32,
}

/// Parsed DMX MUS sequence ready for direct sample-accurate playback.
struct MusTrack {
    events: Vec<MusEvent>,
    cursor: usize,
    looping: bool,
    /// Remaining samples before dispatching `events[cursor]`.
    samples_until_next: f64,
    samples_per_tick: f64,
    finished: bool,
}

impl MusTrack {
    fn parse(data: &[u8], sample_rate: u32, looping: bool) -> Result<Self, &'static str> {
        if data.len() < 16 || &data[0..4] != b"MUS\x1a" {
            return Err("invalid MUS header");
        }
        let score_len = u16::from_le_bytes([data[4], data[5]]) as usize;
        let score_start = u16::from_le_bytes([data[6], data[7]]) as usize;
        if score_start >= data.len() {
            return Err("MUS score_start out of bounds");
        }
        let score_end = score_start.saturating_add(score_len).min(data.len());
        let score = &data[score_start..score_end];

        let mut events = Vec::with_capacity(score.len() / 2);
        let mut last_vol = [127u8; 16];
        let mut pos = 0usize;

        while pos < score.len() {
            let desc = score[pos];
            pos += 1;

            let has_delay = (desc & 0x80) != 0;
            let event_type = (desc >> 4) & 0x07;
            let mus_ch = desc & 0x0F;
            let midi_ch = mus_channel_to_midi(mus_ch);

            let mut decoded: Option<(i32, i32, i32)> = None;

            match event_type {
                // 0: Release Note
                0 => {
                    if pos >= score.len() {
                        break;
                    }
                    let key = (score[pos] & 0x7F) as i32;
                    pos += 1;
                    decoded = Some((0x80, key, 0));
                }
                // 1: Play Note
                1 => {
                    if pos >= score.len() {
                        break;
                    }
                    let b = score[pos];
                    pos += 1;
                    let key = (b & 0x7F) as i32;
                    let vel = if (b & 0x80) != 0 {
                        if pos >= score.len() {
                            break;
                        }
                        let v = score[pos] & 0x7F;
                        pos += 1;
                        last_vol[mus_ch as usize] = v;
                        v
                    } else {
                        last_vol[mus_ch as usize]
                    };
                    decoded = Some((0x90, key, vel as i32));
                }
                // 2: Pitch Bend (MUS 0..255 -> MIDI 14-bit 0..16383)
                2 => {
                    if pos >= score.len() {
                        break;
                    }
                    let bend = score[pos] as i32;
                    pos += 1;
                    let val14 = bend << 6;
                    decoded = Some((0xE0, val14 & 0x7F, (val14 >> 7) & 0x7F));
                }
                // 3: System Event
                3 => {
                    if pos >= score.len() {
                        break;
                    }
                    let sys = score[pos] & 0x7F;
                    pos += 1;
                    let cc = match sys {
                        10 => Some(120), // All Sounds Off
                        11 => Some(123), // All Notes Off
                        12 => Some(126), // Mono
                        13 => Some(127), // Poly
                        14 => Some(121), // Reset All Controllers
                        _ => None,
                    };
                    if let Some(c) = cc {
                        decoded = Some((0xB0, c, 0));
                    }
                }
                // 4: Controller / Program Change
                4 => {
                    if pos + 1 >= score.len() {
                        break;
                    }
                    let ctrl = score[pos] & 0x7F;
                    let val = (score[pos + 1] & 0x7F) as i32;
                    pos += 2;
                    match ctrl {
                        0 => decoded = Some((0xC0, val, 0)), // Program Change
                        1 => decoded = Some((0xB0, 0, val)), // Bank Select
                        2 => decoded = Some((0xB0, 1, val)), // Modulation Wheel
                        3 => decoded = Some((0xB0, 7, val)), // Volume
                        4 => decoded = Some((0xB0, 10, val)), // Pan
                        5 => decoded = Some((0xB0, 11, val)), // Expression
                        6 => decoded = Some((0xB0, 91, val)), // Reverb
                        7 => decoded = Some((0xB0, 93, val)), // Chorus
                        8 => decoded = Some((0xB0, 64, val)), // Sustain Pedal
                        9 => decoded = Some((0xB0, 67, val)), // Soft Pedal
                        _ => {}
                    }
                }
                // 5: End of Measure (no data bytes)
                5 => {}
                // 6: End of Score
                6 => {
                    break;
                }
                // 7: Unused (1 byte in some tools)
                _ => {
                    if pos < score.len() {
                        pos += 1;
                    }
                }
            }

            let mut delay_ticks: u32 = 0;
            if has_delay {
                loop {
                    if pos >= score.len() {
                        break;
                    }
                    let b = score[pos];
                    pos += 1;
                    delay_ticks = delay_ticks.saturating_mul(128).saturating_add((b & 0x7F) as u32);
                    if (b & 0x80) == 0 {
                        break;
                    }
                }
            }

            if let Some((command, data1, data2)) = decoded {
                events.push(MusEvent {
                    channel: midi_ch,
                    command,
                    data1,
                    data2,
                    delay_ticks,
                });
            } else if delay_ticks > 0 {
                if let Some(prev) = events.last_mut() {
                    prev.delay_ticks = prev.delay_ticks.saturating_add(delay_ticks);
                }
            }
        }

        Ok(Self {
            events,
            cursor: 0,
            looping,
            samples_until_next: 0.0,
            samples_per_tick: (sample_rate as f64) / MUS_TICKS_PER_SEC,
            finished: false,
        })
    }

    /// Render `left.len()` stereo samples by advancing MUS events directly into `synth`.
    fn render(&mut self, synth: &mut Synthesizer, left: &mut [f32], right: &mut [f32]) {
        let total = left.len();
        let mut offset = 0usize;

        while offset < total {
            if self.finished {
                synth.render(&mut left[offset..], &mut right[offset..]);
                break;
            }

            // Dispatch all events due at the current sample boundary.
            while self.samples_until_next <= 0.0 {
                if self.cursor >= self.events.len() {
                    if self.looping && !self.events.is_empty() {
                        synth.reset();
                        self.cursor = 0;
                        self.samples_until_next = 0.0;
                    } else {
                        self.finished = true;
                        break;
                    }
                }

                let ev = self.events[self.cursor];
                self.cursor += 1;
                synth.process_midi_message(ev.channel, ev.command, ev.data1, ev.data2);

                if ev.delay_ticks > 0 {
                    self.samples_until_next += (ev.delay_ticks as f64) * self.samples_per_tick;
                }
            }

            let remaining = total - offset;
            let chunk = if self.finished {
                remaining
            } else {
                let due = self.samples_until_next.ceil() as usize;
                due.max(1).min(remaining)
            };

            synth.render(&mut left[offset..offset + chunk], &mut right[offset..offset + chunk]);
            if !self.finished {
                self.samples_until_next -= chunk as f64;
            }
            offset += chunk;
        }
    }
}

enum PlaybackMode {
    Idle,
    Mus(MusTrack),
    Midi,
}

/// Vudu Engine's OS-agnostic MUS/MIDI music player backed by `rustysynth-ext`.
pub struct MusicPlayer {
    synth: Synthesizer,
    sequencer: MidiFileSequencer,
    sample_rate: u32,
    mode: PlaybackMode,
    paused: bool,
    volume: f32,
    soundfont_path: PathBuf,
    left_buf: Vec<f32>,
    right_buf: Vec<f32>,
}

impl MusicPlayer {
    /// Create a new `MusicPlayer` at `sample_rate` Hz.
    ///
    /// If `soundfont_path` is `Some` and exists on disk, loads that external `.sf2`/`.sf3` file;
    /// otherwise uses Vudu's bundled `TimGM6mb.sf2` SoundFont.
    pub fn new(sample_rate: u32, soundfont_path: Option<&Path>) -> Result<Self, PlatformError> {
        let (sf, resolved) = match soundfont_path.filter(|p| !p.as_os_str().is_empty() && p.is_file()) {
            Some(p) => {
                let mut file = File::open(p)
                    .map_err(|_| PlatformError::AudioInitFailed("failed to open SoundFont file"))?;
                let sf = SoundFont::new(&mut file)
                    .map_err(|_| PlatformError::AudioInitFailed("failed to parse SoundFont"))?;
                (Arc::new(sf), p.to_path_buf())
            }
            None => {
                let mut cursor = Cursor::new(BUNDLED_SOUNDFONT);
                let sf = SoundFont::new(&mut cursor).map_err(|_| {
                    PlatformError::AudioInitFailed("failed to parse bundled SoundFont")
                })?;
                (Arc::new(sf), PathBuf::from("bundled:TimGM6mb.sf2"))
            }
        };

        let settings = SynthesizerSettings::new(sample_rate as i32);
        let mut synth = Synthesizer::new(&sf, &settings)
            .map_err(|_| PlatformError::AudioInitFailed("failed to initialize synthesizer"))?;
        synth.set_master_volume(synth.get_master_volume() * 2.0);

        let mut midi_synth = Synthesizer::new(&sf, &settings)
            .map_err(|_| PlatformError::AudioInitFailed("failed to initialize MIDI synthesizer"))?;
        midi_synth.set_master_volume(midi_synth.get_master_volume() * 2.0);
        let sequencer = MidiFileSequencer::new(midi_synth);

        Ok(Self {
            synth,
            sequencer,
            sample_rate,
            mode: PlaybackMode::Idle,
            paused: false,
            volume: 0.5,
            soundfont_path: resolved,
            left_buf: vec![0.0; 2048],
            right_buf: vec![0.0; 2048],
        })
    }

    /// Returns the path of the loaded SoundFont.
    pub fn soundfont_path(&self) -> &Path {
        &self.soundfont_path
    }

    /// Start playing a raw DMX `"MUS\x1a"` or standard `"MThd"` MIDI buffer.
    pub fn play(&mut self, data: &[u8], looping: bool) -> Result<(), &'static str> {
        self.stop();

        if data.len() >= 4 && &data[0..4] == b"MUS\x1a" {
            let track = MusTrack::parse(data, self.sample_rate, looping)?;
            self.synth.reset();
            self.mode = PlaybackMode::Mus(track);
            self.paused = false;
            Ok(())
        } else if data.len() >= 4 && &data[0..4] == b"MThd" {
            let mut cursor = Cursor::new(data);
            let midi = MidiFile::new(&mut cursor).map_err(|_| "failed to parse MIDI file")?;
            self.sequencer.play(&Arc::new(midi), looping);
            self.mode = PlaybackMode::Midi;
            self.paused = false;
            Ok(())
        } else {
            Err("unrecognized music format (expected MUS or MThd)")
        }
    }

    /// Stop music playback and silence all active voices.
    pub fn stop(&mut self) {
        self.sequencer.stop();
        self.synth.note_off_all(true);
        self.synth.reset();
        self.mode = PlaybackMode::Idle;
        self.paused = false;
    }

    /// Pause music playback and silence held notes.
    pub fn pause(&mut self) {
        if !matches!(self.mode, PlaybackMode::Idle) && !self.paused {
            self.paused = true;
            self.synth.note_off_all(true);
        }
    }

    /// Resume paused music playback.
    pub fn resume(&mut self) {
        if !matches!(self.mode, PlaybackMode::Idle) && self.paused {
            self.paused = false;
        }
    }

    /// Set output music volume (`0.0..=1.0`).
    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
    }

    /// Returns `true` if a song is currently active and has not reached its end.
    pub fn is_playing(&self) -> bool {
        match &self.mode {
            PlaybackMode::Idle => false,
            PlaybackMode::Mus(track) => !track.finished,
            PlaybackMode::Midi => !self.sequencer.end_of_sequence(),
        }
    }

    /// Render music and saturating-add it into an interleaved stereo `i16` buffer.
    ///
    /// Designed to be called directly from the OS audio callback after SFX mixing.
    pub fn render_add_i16(&mut self, out: &mut [i16]) {
        if self.paused || matches!(self.mode, PlaybackMode::Idle) || self.volume <= 0.0 {
            return;
        }
        let frames = out.len() / 2;
        if frames == 0 {
            return;
        }
        if self.left_buf.len() < frames {
            self.left_buf.resize(frames, 0.0);
            self.right_buf.resize(frames, 0.0);
        }

        let left = &mut self.left_buf[..frames];
        let right = &mut self.right_buf[..frames];

        match &mut self.mode {
            PlaybackMode::Idle => return,
            PlaybackMode::Mus(track) => {
                track.render(&mut self.synth, left, right);
            }
            PlaybackMode::Midi => {
                self.sequencer.render(left, right);
            }
        }

        let gain = self.volume * 32767.0;
        for (i, frame) in out.chunks_exact_mut(2).enumerate() {
            let ml = (left[i] * gain).clamp(i16::MIN as f32, i16::MAX as f32) as i32;
            let mr = (right[i] * gain).clamp(i16::MIN as f32, i16::MAX as f32) as i32;
            frame[0] = (frame[0] as i32 + ml).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
            frame[1] = (frame[1] as i32 + mr).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mus_channel_mapping_matches_dmx() {
        assert_eq!(mus_channel_to_midi(0), 0);
        assert_eq!(mus_channel_to_midi(8), 8);
        assert_eq!(mus_channel_to_midi(9), 10);
        assert_eq!(mus_channel_to_midi(14), 15);
        assert_eq!(mus_channel_to_midi(15), 9); // percussion
    }

    #[test]
    fn parse_minimal_mus_track() {
        // Minimal valid MUS lump:
        // Header (16 bytes): "MUS\x1a", score_len=9, score_start=16
        // Score:
        //   Play Note ch=15 (percussion), key=36, vol=100, delay=140 (0x81 0x0C)
        //   Release Note ch=15, key=36
        //   End of Score (0x60)
        let mut data = Vec::new();
        data.extend_from_slice(b"MUS\x1a");
        data.extend_from_slice(&9u16.to_le_bytes()); // score_len
        data.extend_from_slice(&16u16.to_le_bytes()); // score_start
        data.extend_from_slice(&[0u8; 8]); // channels/instrs/padding
        // Event 1: play note with delay (0x80 | 0x10 | 0x0F = 0x9F), key=36|0x80, vel=100, delay=140 (0x81, 0x0C)
        data.extend_from_slice(&[0x9F, 36 | 0x80, 100, 0x81, 0x0C]);
        // Event 2: release note (0x00 | 0x0F = 0x0F), key=36
        data.extend_from_slice(&[0x0F, 36]);
        // Event 3: end of score (0x60)
        data.push(0x60);

        let track = MusTrack::parse(&data, 44100, true).expect("valid MUS");
        assert_eq!(track.events.len(), 2);
        assert_eq!(track.events[0].channel, 9);
        assert_eq!(track.events[0].command, 0x90);
        assert_eq!(track.events[0].data1, 36);
        assert_eq!(track.events[0].data2, 100);
        assert_eq!(track.events[0].delay_ticks, 140);
        assert_eq!(track.events[1].channel, 9);
        assert_eq!(track.events[1].command, 0x80);
        assert_eq!(track.events[1].data1, 36);
    }
}
