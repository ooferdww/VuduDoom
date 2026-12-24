//! Vanilla Doom SFX engine (`doom_og/s_sound.c`, `chocaudio/s_sound.c`, `doom_og/i_sound.c`)
//! wired to Vudu Engine's OS-agnostic `vudu_platform::AudioDevice`.
//!
//! Incorporates Chocolate Doom's Vanilla DOS / DMX fixes:
//! - `S_CLOSE_DIST = 200 * FRACUNIT` (Vanilla DOS value)
//! - Single unified 8-channel allocator (`NUM_CHANNELS = 8`)
//! - Pitch-shifting off by default (Vanilla Doom 1.4+/1.9 DMX behavior)
//! - Clean `origin` clearing on channel stop
//! - DMX 16-byte start/end pad stripping

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

use doom_sim::deh::DehState;
use doom_sim::fixed::{Fixed, FRACBITS, FRACUNIT};
use doom_sim::intermission::GameMode;
use doom_sim::level::point_to_angle;
use doom_sim::sound::{
    SfxId, SoundEvent, SoundOrigin, NULL_ORIGIN_ID, PLAYER_ORIGIN_ID,
};
use doom_sim::tables::fine_sine;
use doom_wad::stack::WadStack;
use vudu_platform::{AudioDevice, AudioSpec, MusicPlayer};

/// Vanilla Doom / Doom II music tracks (`chocaudio/sounds.h` / `sounds.c`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(dead_code)]
pub enum MusicId {
    None,
    E1m1, E1m2, E1m3, E1m4, E1m5, E1m6, E1m7, E1m8, E1m9,
    E2m1, E2m2, E2m3, E2m4, E2m5, E2m6, E2m7, E2m8, E2m9,
    E3m1, E3m2, E3m3, E3m4, E3m5, E3m6, E3m7, E3m8, E3m9,
    Inter,
    Intro,
    Bunny,
    Victor,
    Introa,
    Runnin, Stalks, Countd, Betwee, Doom, TheDa, Shawn, Ddtblu,
    InCit, Dead, Stlks2, Theda2, Doom2, Ddtbl2, Runni2, Dead2,
    Stlks3, Romero, Shawn2, Messag, Count2, Ddtbl3, Ampie, Theda3,
    Adrian, Messg2, Romer2, Tense, Shawn3, Openin, Evil, Ultima,
    ReadM,
    Dm2ttl,
    Dm2int,
}

impl MusicId {
    /// Returns the WAD lump name (`D_<NAME>`) for this music track.
    pub fn lump_name(self) -> Option<&'static str> {
        let name = match self {
            Self::None => return None,
            Self::E1m1 => "D_E1M1", Self::E1m2 => "D_E1M2", Self::E1m3 => "D_E1M3",
            Self::E1m4 => "D_E1M4", Self::E1m5 => "D_E1M5", Self::E1m6 => "D_E1M6",
            Self::E1m7 => "D_E1M7", Self::E1m8 => "D_E1M8", Self::E1m9 => "D_E1M9",
            Self::E2m1 => "D_E2M1", Self::E2m2 => "D_E2M2", Self::E2m3 => "D_E2M3",
            Self::E2m4 => "D_E2M4", Self::E2m5 => "D_E2M5", Self::E2m6 => "D_E2M6",
            Self::E2m7 => "D_E2M7", Self::E2m8 => "D_E2M8", Self::E2m9 => "D_E2M9",
            Self::E3m1 => "D_E3M1", Self::E3m2 => "D_E3M2", Self::E3m3 => "D_E3M3",
            Self::E3m4 => "D_E3M4", Self::E3m5 => "D_E3M5", Self::E3m6 => "D_E3M6",
            Self::E3m7 => "D_E3M7", Self::E3m8 => "D_E3M8", Self::E3m9 => "D_E3M9",
            Self::Inter => "D_INTER",
            Self::Intro => "D_INTRO",
            Self::Bunny => "D_BUNNY",
            Self::Victor => "D_VICTOR",
            Self::Introa => "D_INTROA",
            Self::Runnin => "D_RUNNIN", Self::Stalks => "D_STALKS", Self::Countd => "D_COUNTD",
            Self::Betwee => "D_BETWEE", Self::Doom => "D_DOOM", Self::TheDa => "D_THE_DA",
            Self::Shawn => "D_SHAWN", Self::Ddtblu => "D_DDTBLU", Self::InCit => "D_IN_CIT",
            Self::Dead => "D_DEAD", Self::Stlks2 => "D_STLKS2", Self::Theda2 => "D_THEDA2",
            Self::Doom2 => "D_DOOM2", Self::Ddtbl2 => "D_DDTBL2", Self::Runni2 => "D_RUNNI2",
            Self::Dead2 => "D_DEAD2", Self::Stlks3 => "D_STLKS3", Self::Romero => "D_ROMERO",
            Self::Shawn2 => "D_SHAWN2", Self::Messag => "D_MESSAG", Self::Count2 => "D_COUNT2",
            Self::Ddtbl3 => "D_DDTBL3", Self::Ampie => "D_AMPIE", Self::Theda3 => "D_THEDA3",
            Self::Adrian => "D_ADRIAN", Self::Messg2 => "D_MESSG2", Self::Romer2 => "D_ROMER2",
            Self::Tense => "D_TENSE", Self::Shawn3 => "D_SHAWN3", Self::Openin => "D_OPENIN",
            Self::Evil => "D_EVIL", Self::Ultima => "D_ULTIMA",
            Self::ReadM => "D_READ_M",
            Self::Dm2ttl => "D_DM2TTL",
            Self::Dm2int => "D_DM2INT",
        };
        Some(name)
    }
}

/// Vanilla level music lookup (`chocaudio/s_sound.c:232-261`), including Ultimate Doom E4 `spmus[]`.
pub fn music_for_level(mode: GameMode, episode: u8, map: u8) -> MusicId {
    if mode == GameMode::Commercial {
        const DOOM2_MUS: [MusicId; 32] = [
            MusicId::Runnin, MusicId::Stalks, MusicId::Countd, MusicId::Betwee,
            MusicId::Doom,   MusicId::TheDa,  MusicId::Shawn,  MusicId::Ddtblu,
            MusicId::InCit,  MusicId::Dead,   MusicId::Stlks2, MusicId::Theda2,
            MusicId::Doom2,  MusicId::Ddtbl2, MusicId::Runni2, MusicId::Dead2,
            MusicId::Stlks3, MusicId::Romero, MusicId::Shawn2, MusicId::Messag,
            MusicId::Count2, MusicId::Ddtbl3, MusicId::Ampie,  MusicId::Theda3,
            MusicId::Adrian, MusicId::Messg2, MusicId::Romer2, MusicId::Tense,
            MusicId::Shawn3, MusicId::Openin, MusicId::Evil,   MusicId::Ultima,
        ];
        let idx = (map.saturating_sub(1) as usize).min(DOOM2_MUS.len() - 1);
        DOOM2_MUS[idx]
    } else if episode < 4 {
        const DOOM1_MUS: [MusicId; 27] = [
            MusicId::E1m1, MusicId::E1m2, MusicId::E1m3, MusicId::E1m4, MusicId::E1m5,
            MusicId::E1m6, MusicId::E1m7, MusicId::E1m8, MusicId::E1m9,
            MusicId::E2m1, MusicId::E2m2, MusicId::E2m3, MusicId::E2m4, MusicId::E2m5,
            MusicId::E2m6, MusicId::E2m7, MusicId::E2m8, MusicId::E2m9,
            MusicId::E3m1, MusicId::E3m2, MusicId::E3m3, MusicId::E3m4, MusicId::E3m5,
            MusicId::E3m6, MusicId::E3m7, MusicId::E3m8, MusicId::E3m9,
        ];
        let ep = episode.saturating_sub(1) as usize;
        let m = map.saturating_sub(1) as usize;
        let idx = (ep * 9 + m).min(DOOM1_MUS.len() - 1);
        DOOM1_MUS[idx]
    } else {
        // Ultimate Doom Episode 4 `spmus[]` (`chocaudio/s_sound.c:238-251`)
        const E4_SPMUS: [MusicId; 9] = [
            MusicId::E3m4, // E4M1
            MusicId::E3m2, // E4M2
            MusicId::E3m3, // E4M3
            MusicId::E1m5, // E4M4
            MusicId::E2m7, // E4M5
            MusicId::E2m4, // E4M6
            MusicId::E2m6, // E4M7
            MusicId::E2m5, // E4M8
            MusicId::E1m9, // E4M9
        ];
        let idx = (map.saturating_sub(1) as usize).min(E4_SPMUS.len() - 1);
        E4_SPMUS[idx]
    }
}

/// Boom `musicenum_t` index (`S_SOUND.H:104-172`) to `MusicId`. Indices
/// 1..=67 match `MusicId`'s declaration order (`mus_None` = 0 is excluded).
pub fn music_for_boom_idmusnum(idmusnum: i32) -> Option<MusicId> {
    const BOOM_MUSIC: [MusicId; 67] = [
        MusicId::E1m1, MusicId::E1m2, MusicId::E1m3, MusicId::E1m4, MusicId::E1m5,
        MusicId::E1m6, MusicId::E1m7, MusicId::E1m8, MusicId::E1m9,
        MusicId::E2m1, MusicId::E2m2, MusicId::E2m3, MusicId::E2m4, MusicId::E2m5,
        MusicId::E2m6, MusicId::E2m7, MusicId::E2m8, MusicId::E2m9,
        MusicId::E3m1, MusicId::E3m2, MusicId::E3m3, MusicId::E3m4, MusicId::E3m5,
        MusicId::E3m6, MusicId::E3m7, MusicId::E3m8, MusicId::E3m9,
        MusicId::Inter, MusicId::Intro, MusicId::Bunny, MusicId::Victor, MusicId::Introa,
        MusicId::Runnin, MusicId::Stalks, MusicId::Countd, MusicId::Betwee, MusicId::Doom,
        MusicId::TheDa, MusicId::Shawn, MusicId::Ddtblu, MusicId::InCit, MusicId::Dead,
        MusicId::Stlks2, MusicId::Theda2, MusicId::Doom2, MusicId::Ddtbl2, MusicId::Runni2,
        MusicId::Dead2, MusicId::Stlks3, MusicId::Romero, MusicId::Shawn2, MusicId::Messag,
        MusicId::Count2, MusicId::Ddtbl3, MusicId::Ampie, MusicId::Theda3, MusicId::Adrian,
        MusicId::Messg2, MusicId::Romer2, MusicId::Tense, MusicId::Shawn3, MusicId::Openin,
        MusicId::Evil, MusicId::Ultima, MusicId::ReadM, MusicId::Dm2ttl, MusicId::Dm2int,
    ];
    if (1..=67).contains(&idmusnum) {
        Some(BOOM_MUSIC[(idmusnum - 1) as usize])
    } else {
        None
    }
}

/// Vanilla title/demo screen music (`doom_og/d_main.c:476-479`).
pub fn title_music(mode: GameMode) -> MusicId {
    if mode == GameMode::Commercial {
        MusicId::Dm2ttl
    } else {
        MusicId::Intro
    }
}

/// Vanilla intermission music (`doom_og/wi_stuff.c:1511-1514`).
pub fn intermission_music(mode: GameMode) -> MusicId {
    if mode == GameMode::Commercial {
        MusicId::Dm2int
    } else {
        MusicId::Inter
    }
}

const NUM_CHANNELS: usize = 8;
const S_CLIPPING_DIST: i32 = 1200 * FRACUNIT;
const S_CLOSE_DIST: i32 = 200 * FRACUNIT;
const S_ATTENUATOR: i32 = (S_CLIPPING_DIST - S_CLOSE_DIST) >> FRACBITS; // 1000
const S_STEREO_SWING: i32 = 96 * FRACUNIT;
const NORM_SEP: i32 = 128;

struct SfxMeta {
    lump_suffix: &'static str,
    priority: i32,
}

/// Vanilla `S_sfx[]` link target used by `I_GetSfxLumpNum`
/// (`doom_sfx.h`/`sounds.c`): `sfx_chgun` links to `sfx_pistol`.
#[inline]
fn sfx_linked_lump_id(id: SfxId) -> SfxId {
    match id {
        SfxId::Chgun => SfxId::Pistol,
        _ => id,
    }
}

/// Current `DS<name>` WAD lump for a sound, applying `[SOUNDS]`/legacy `Text`
/// renames from `deh`. DeH sound names are stored without DSDA's internal `ds`
/// prefix, and `chgun` resolves through its Vanilla `pistol` link.
fn sfx_lump_name(deh: &DehState, id: SfxId) -> String {
    let source = sfx_linked_lump_id(id);
    let meta = sfx_meta(source);
    let raw = deh.sfx_name(source as usize).unwrap_or(meta.lump_suffix.as_bytes());
    let mut out = String::with_capacity(2 + raw.len());
    out.push_str("DS");
    out.push_str(&String::from_utf8_lossy(raw).to_ascii_uppercase());
    out
}

/// Current `D_<name>` WAD lump for a music track, applying `[MUSIC]`/legacy
/// `Text` renames from `deh` (DSDA `dsda_LegacyMusicIndexToLumpNum`).
fn music_lump_name(deh: &DehState, id: MusicId) -> Option<String> {
    let default_name = id.lump_name()?;
    let raw = deh.music_name(id as usize);
    match raw {
        Some(bytes) if !bytes.is_empty() => {
            let name = String::from_utf8_lossy(bytes);
            Some(format!("D_{}", name.to_ascii_uppercase()))
        }
        _ => Some(default_name.to_string()),
    }
}

/// DSDA pitch-step lookup (`i_sound.c:steptable`): `1.2^((pitch - 128)/64)`.
/// Vanilla `NORM_PITCH` is 128 and negative `S_sfx[]::pitch` means normal pitch.
fn pitch_scaled_step_fp(sample_rate: u32, output_rate: u32, pitch: i32) -> u64 {
    let base = ((sample_rate as u64) << 16) / (output_rate.max(1) as u64);
    let pitch = if pitch < 0 { 128 } else { pitch.clamp(0, 255) };
    if pitch == 128 {
        return base;
    }
    let factor = 1.2_f64.powf((pitch as f64 - 128.0) / 64.0);
    ((sample_rate as f64 / output_rate.max(1) as f64) * factor * 65536.0) as u64
}

fn sfx_meta(id: SfxId) -> SfxMeta {
    match id {
        SfxId::None => SfxMeta { lump_suffix: "pistol", priority: 0 },
        SfxId::Pistol => SfxMeta { lump_suffix: "pistol", priority: 64 },
        SfxId::Shotgn => SfxMeta { lump_suffix: "shotgn", priority: 64 },
        SfxId::Sgcock => SfxMeta { lump_suffix: "sgcock", priority: 64 },
        SfxId::Dshtgn => SfxMeta { lump_suffix: "dshtgn", priority: 64 },
        SfxId::Dbopn => SfxMeta { lump_suffix: "dbopn", priority: 64 },
        SfxId::Dbcls => SfxMeta { lump_suffix: "dbcls", priority: 64 },
        SfxId::Dbload => SfxMeta { lump_suffix: "dbload", priority: 64 },
        SfxId::Plasma => SfxMeta { lump_suffix: "plasma", priority: 64 },
        SfxId::Bfg => SfxMeta { lump_suffix: "bfg", priority: 64 },
        SfxId::Sawup => SfxMeta { lump_suffix: "sawup", priority: 64 },
        SfxId::Sawidl => SfxMeta { lump_suffix: "sawidl", priority: 118 },
        SfxId::Sawful => SfxMeta { lump_suffix: "sawful", priority: 64 },
        SfxId::Sawhit => SfxMeta { lump_suffix: "sawhit", priority: 64 },
        SfxId::Rlaunc => SfxMeta { lump_suffix: "rlaunc", priority: 64 },
        SfxId::Rxplod => SfxMeta { lump_suffix: "rxplod", priority: 70 },
        SfxId::Firsht => SfxMeta { lump_suffix: "firsht", priority: 70 },
        SfxId::Firxpl => SfxMeta { lump_suffix: "firxpl", priority: 70 },
        SfxId::Pstart => SfxMeta { lump_suffix: "pstart", priority: 100 },
        SfxId::Pstop => SfxMeta { lump_suffix: "pstop", priority: 100 },
        SfxId::Doropn => SfxMeta { lump_suffix: "doropn", priority: 100 },
        SfxId::Dorcls => SfxMeta { lump_suffix: "dorcls", priority: 100 },
        SfxId::Stnmov => SfxMeta { lump_suffix: "stnmov", priority: 119 },
        SfxId::Swtchn => SfxMeta { lump_suffix: "swtchn", priority: 78 },
        SfxId::Swtchx => SfxMeta { lump_suffix: "swtchx", priority: 78 },
        SfxId::Plpain => SfxMeta { lump_suffix: "plpain", priority: 96 },
        SfxId::Dmpain => SfxMeta { lump_suffix: "dmpain", priority: 96 },
        SfxId::Popain => SfxMeta { lump_suffix: "popain", priority: 96 },
        SfxId::Vipain => SfxMeta { lump_suffix: "vipain", priority: 96 },
        SfxId::Mnpain => SfxMeta { lump_suffix: "mnpain", priority: 96 },
        SfxId::Pepain => SfxMeta { lump_suffix: "pepain", priority: 96 },
        SfxId::Slop => SfxMeta { lump_suffix: "slop", priority: 78 },
        SfxId::Itemup => SfxMeta { lump_suffix: "itemup", priority: 78 },
        SfxId::Wpnup => SfxMeta { lump_suffix: "wpnup", priority: 78 },
        SfxId::Oof => SfxMeta { lump_suffix: "oof", priority: 96 },
        SfxId::Telept => SfxMeta { lump_suffix: "telept", priority: 32 },
        SfxId::Posit1 => SfxMeta { lump_suffix: "posit1", priority: 98 },
        SfxId::Posit2 => SfxMeta { lump_suffix: "posit2", priority: 98 },
        SfxId::Posit3 => SfxMeta { lump_suffix: "posit3", priority: 98 },
        SfxId::Bgsit1 => SfxMeta { lump_suffix: "bgsit1", priority: 98 },
        SfxId::Bgsit2 => SfxMeta { lump_suffix: "bgsit2", priority: 98 },
        SfxId::Sgtsit => SfxMeta { lump_suffix: "sgtsit", priority: 98 },
        SfxId::Cacsit => SfxMeta { lump_suffix: "cacsit", priority: 98 },
        SfxId::Brssit => SfxMeta { lump_suffix: "brssit", priority: 94 },
        SfxId::Cybsit => SfxMeta { lump_suffix: "cybsit", priority: 92 },
        SfxId::Spisit => SfxMeta { lump_suffix: "spisit", priority: 90 },
        SfxId::Bspsit => SfxMeta { lump_suffix: "bspsit", priority: 90 },
        SfxId::Kntsit => SfxMeta { lump_suffix: "kntsit", priority: 90 },
        SfxId::Vilsit => SfxMeta { lump_suffix: "vilsit", priority: 90 },
        SfxId::Mansit => SfxMeta { lump_suffix: "mansit", priority: 90 },
        SfxId::Pesit => SfxMeta { lump_suffix: "pesit", priority: 90 },
        SfxId::Sklatk => SfxMeta { lump_suffix: "sklatk", priority: 70 },
        SfxId::Sgtatk => SfxMeta { lump_suffix: "sgtatk", priority: 70 },
        SfxId::Skepch => SfxMeta { lump_suffix: "skepch", priority: 70 },
        SfxId::Vilatk => SfxMeta { lump_suffix: "vilatk", priority: 70 },
        SfxId::Claw => SfxMeta { lump_suffix: "claw", priority: 70 },
        SfxId::Skeswg => SfxMeta { lump_suffix: "skeswg", priority: 70 },
        SfxId::Pldeth => SfxMeta { lump_suffix: "pldeth", priority: 32 },
        SfxId::Pdiehi => SfxMeta { lump_suffix: "pdiehi", priority: 32 },
        SfxId::Podth1 => SfxMeta { lump_suffix: "podth1", priority: 70 },
        SfxId::Podth2 => SfxMeta { lump_suffix: "podth2", priority: 70 },
        SfxId::Podth3 => SfxMeta { lump_suffix: "podth3", priority: 70 },
        SfxId::Bgdth1 => SfxMeta { lump_suffix: "bgdth1", priority: 70 },
        SfxId::Bgdth2 => SfxMeta { lump_suffix: "bgdth2", priority: 70 },
        SfxId::Sgtdth => SfxMeta { lump_suffix: "sgtdth", priority: 70 },
        SfxId::Cacdth => SfxMeta { lump_suffix: "cacdth", priority: 70 },
        SfxId::Skldth => SfxMeta { lump_suffix: "skldth", priority: 70 },
        SfxId::Brsdth => SfxMeta { lump_suffix: "brsdth", priority: 32 },
        SfxId::Cybdth => SfxMeta { lump_suffix: "cybdth", priority: 32 },
        SfxId::Spidth => SfxMeta { lump_suffix: "spidth", priority: 32 },
        SfxId::Bspdth => SfxMeta { lump_suffix: "bspdth", priority: 32 },
        SfxId::Vildth => SfxMeta { lump_suffix: "vildth", priority: 32 },
        SfxId::Kntdth => SfxMeta { lump_suffix: "kntdth", priority: 32 },
        SfxId::Pedth => SfxMeta { lump_suffix: "pedth", priority: 32 },
        SfxId::Skedth => SfxMeta { lump_suffix: "skedth", priority: 32 },
        SfxId::Posact => SfxMeta { lump_suffix: "posact", priority: 120 },
        SfxId::Bgact => SfxMeta { lump_suffix: "bgact", priority: 120 },
        SfxId::Dmact => SfxMeta { lump_suffix: "dmact", priority: 120 },
        SfxId::Bspact => SfxMeta { lump_suffix: "bspact", priority: 100 },
        SfxId::Bspwlk => SfxMeta { lump_suffix: "bspwlk", priority: 100 },
        SfxId::Vilact => SfxMeta { lump_suffix: "vilact", priority: 100 },
        SfxId::Noway => SfxMeta { lump_suffix: "noway", priority: 78 },
        SfxId::Barexp => SfxMeta { lump_suffix: "barexp", priority: 60 },
        SfxId::Punch => SfxMeta { lump_suffix: "punch", priority: 64 },
        SfxId::Hoof => SfxMeta { lump_suffix: "hoof", priority: 70 },
        SfxId::Metal => SfxMeta { lump_suffix: "metal", priority: 70 },
        SfxId::Chgun => SfxMeta { lump_suffix: "pistol", priority: 64 },
        SfxId::Tink => SfxMeta { lump_suffix: "tink", priority: 60 },
        SfxId::Bdopn => SfxMeta { lump_suffix: "bdopn", priority: 100 },
        SfxId::Bdcls => SfxMeta { lump_suffix: "bdcls", priority: 100 },
        SfxId::Itmbk => SfxMeta { lump_suffix: "itmbk", priority: 100 },
        SfxId::Flame => SfxMeta { lump_suffix: "flame", priority: 32 },
        SfxId::Flamst => SfxMeta { lump_suffix: "flamst", priority: 32 },
        SfxId::Getpow => SfxMeta { lump_suffix: "getpow", priority: 60 },
        SfxId::Bospit => SfxMeta { lump_suffix: "bospit", priority: 70 },
        SfxId::Boscub => SfxMeta { lump_suffix: "boscub", priority: 70 },
        SfxId::Bossit => SfxMeta { lump_suffix: "bossit", priority: 70 },
        SfxId::Bospn => SfxMeta { lump_suffix: "bospn", priority: 70 },
        SfxId::Bosdth => SfxMeta { lump_suffix: "bosdth", priority: 70 },
        SfxId::Manatk => SfxMeta { lump_suffix: "manatk", priority: 70 },
        SfxId::Mandth => SfxMeta { lump_suffix: "mandth", priority: 70 },
        SfxId::Sssit => SfxMeta { lump_suffix: "sssit", priority: 70 },
        SfxId::Ssdth => SfxMeta { lump_suffix: "ssdth", priority: 70 },
        SfxId::Keenpn => SfxMeta { lump_suffix: "keenpn", priority: 70 },
        SfxId::Keendt => SfxMeta { lump_suffix: "keendt", priority: 70 },
        SfxId::Skeact => SfxMeta { lump_suffix: "skeact", priority: 70 },
        SfxId::Skesit => SfxMeta { lump_suffix: "skesit", priority: 70 },
        SfxId::Skeatk => SfxMeta { lump_suffix: "skeatk", priority: 70 },
        SfxId::Radio => SfxMeta { lump_suffix: "radio", priority: 60 },
    }
}

/// Decoded DMX 8-bit unsigned PCM lump.
struct SfxData {
    sample_rate: u32,
    samples: Vec<u8>,
}

fn parse_dmx_lump(raw: &[u8]) -> Option<SfxData> {
    if raw.len() < 8 {
        return None;
    }
    let format = u16::from_le_bytes([raw[0], raw[1]]);
    let sample_rate = u16::from_le_bytes([raw[2], raw[3]]) as u32;
    let num_samples = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]) as usize;
    if format != 3 || sample_rate == 0 {
        return None;
    }
    let avail = raw.len() - 8;
    let len = num_samples.min(avail);
    // Strip 16-byte DMX start/end pad bytes when present (Chocolate Doom `i_sdlsound.c`).
    let slice = if len > 32 {
        &raw[8 + 16..8 + len - 16]
    } else {
        &raw[8..8 + len]
    };
    Some(SfxData {
        sample_rate,
        samples: slice.to_vec(),
    })
}

struct Channel {
    active: bool,
    sfx_id: SfxId,
    priority: i32,
    origin_id: Option<u32>,
    origin_xy: Option<(i32, i32)>,
    data: Option<Arc<SfxData>>,
    pos_fp: u64,
    step_fp: u64,
    left_vol: i32,
    right_vol: i32,
}

impl Channel {
    fn empty() -> Self {
        Self {
            active: false,
            sfx_id: SfxId::None,
            priority: 0,
            origin_id: None,
            origin_xy: None,
            data: None,
            pos_fp: 0,
            step_fp: 0,
            left_vol: 0,
            right_vol: 0,
        }
    }

    fn stop(&mut self) {
        self.active = false;
        self.sfx_id = SfxId::None;
        self.origin_id = None;
        self.origin_xy = None;
        self.data = None;
    }
}

struct MixerState {
    channels: [Channel; NUM_CHANNELS],
}

impl MixerState {
    fn new() -> Self {
        Self {
            channels: std::array::from_fn(|_| Channel::empty()),
        }
    }

    /// Mix all active channels into an interleaved stereo `i16` buffer.
    fn mix_stereo(&mut self, out: &mut [i16]) {
        for frame in out.chunks_exact_mut(2) {
            let mut dl: i32 = 0;
            let mut dr: i32 = 0;

            for ch in &mut self.channels {
                if !ch.active {
                    continue;
                }
                let Some(ref data) = ch.data else {
                    ch.stop();
                    continue;
                };
                let idx = (ch.pos_fp >> 16) as usize;
                if idx >= data.samples.len() {
                    ch.stop();
                    continue;
                }
                let sample = (data.samples[idx] as i32) - 128;
                dl += sample * ch.left_vol;
                dr += sample * ch.right_vol;
                ch.pos_fp += ch.step_fp;
            }

            // Scale (sample ∈ [-128, 127], vol ∈ [0, 127] -> product ∈ [-16256, 16129];
            // shift << 1 puts a single full-volume sound nicely in i16 range).
            frame[0] = (dl << 1).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
            frame[1] = (dr << 1).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
        }
    }
}

/// Vanilla quadratic stereo separation (`doom_og/i_sound.c:350-358`).
fn stereo_vols(vol: i32, sep: i32) -> (i32, i32) {
    let v = vol.clamp(0, 127);
    let s = sep.clamp(0, 255);
    let left = v - ((v * s * s) >> 16);
    let inv = 255 - s;
    let right = v - ((v * inv * inv) >> 16);
    (left.max(0), right.max(0))
}

/// Vanilla `S_AdjustSoundParams` (`chocaudio/s_sound.c:346-412`).
fn adjust_sound_params(
    listener_x: i32,
    listener_y: i32,
    listener_angle: u32,
    src_x: i32,
    src_y: i32,
    map_num: u8,
    snd_sfx_volume: i32,
) -> Option<(i32, i32)> {
    let adx = (listener_x - src_x).abs();
    let ady = (listener_y - src_y).abs();
    let mut approx_dist = adx + ady - (adx.min(ady) >> 1);

    if map_num != 8 && approx_dist > S_CLIPPING_DIST {
        return None;
    }

    let sep = if src_x == listener_x && src_y == listener_y {
        NORM_SEP
    } else {
        let mut angle = point_to_angle(Fixed(listener_x), Fixed(listener_y), Fixed(src_x), Fixed(src_y));
        angle = angle.wrapping_sub(listener_angle);
        let swing = Fixed(S_STEREO_SWING).mul(fine_sine(angle)).0 >> FRACBITS;
        (128 - swing).clamp(0, 255)
    };

    let vol = if approx_dist < S_CLOSE_DIST {
        snd_sfx_volume
    } else if map_num == 8 {
        if approx_dist > S_CLIPPING_DIST {
            approx_dist = S_CLIPPING_DIST;
        }
        15 + ((snd_sfx_volume - 15) * ((S_CLIPPING_DIST - approx_dist) >> FRACBITS)) / S_ATTENUATOR
    } else {
        (snd_sfx_volume * ((S_CLIPPING_DIST - approx_dist) >> FRACBITS)) / S_ATTENUATOR
    };

    if vol > 0 {
        Some((vol, sep))
    } else {
        None
    }
}

/// Host-side Vanilla Doom SFX + Music engine backed by `vudu_platform::AudioDevice`
/// and `vudu_platform::MusicPlayer`.
pub struct DoomSound {
    _device: Option<AudioDevice>,
    output_rate: u32,
    mixer: Arc<Mutex<MixerState>>,
    music: Arc<Mutex<Option<MusicPlayer>>>,
    cache: HashMap<SfxId, Arc<SfxData>>,
    /// Internal Vanilla SFX volume `0..=127` (from menu `0..=15` * 8).
    snd_sfx_volume: i32,
    /// Internal Vanilla music volume `0..=127` (from menu `0..=15` * 8).
    snd_music_volume: i32,
    /// Currently playing music track (`mus_playing` in `s_sound.c`).
    mus_playing: Option<MusicId>,
    /// Whether music is currently paused (`mus_paused` in `s_sound.c`).
    mus_paused: bool,
    /// Active mixing channel limit (`1..=NUM_CHANNELS`, from `snd_channels`).
    num_channels: usize,
    /// Active DeH/BEX sound/music name tables and SFX priority/pitch overrides.
    deh: DehState,
    /// Renamed music lumps already reported missing, so fallback warnings are
    /// emitted once per track rather than on every map change.
    warned_missing_music: HashSet<String>,
}

impl DoomSound {
    /// Initialize the audio + music subsystem and pre-cache SFX lumps from the WAD stack.
    ///
    /// If no OS audio backend or SoundFont is available, gracefully degrades to silent mode.
    pub fn new(
        stack: &WadStack,
        menu_sfx_volume: u8,
        menu_music_volume: u8,
        soundfont_path: Option<&Path>,
        deh: &DehState,
    ) -> Self {
        let mixer = Arc::new(Mutex::new(MixerState::new()));
        let music: Arc<Mutex<Option<MusicPlayer>>> = Arc::new(Mutex::new(None));
        let mixer_cb = Arc::clone(&mixer);
        let music_cb = Arc::clone(&music);
        let spec = AudioSpec::default();

        let (device, output_rate) = match AudioDevice::open(
            spec,
            Box::new(move |buf: &mut [i16]| {
                if let Ok(mut m) = mixer_cb.lock() {
                    m.mix_stereo(buf);
                }
                if let Ok(mut mp) = music_cb.lock() {
                    if let Some(player) = mp.as_mut() {
                        player.render_add_i16(buf);
                    }
                }
            }),
        ) {
            Ok(dev) => {
                let actual = dev.spec();
                eprintln!(
                    "Vudu Audio: initialized '{}' backend ({} Hz, {} ch)",
                    dev.backend_name(),
                    actual.sample_rate,
                    actual.channels
                );
                (Some(dev), actual.sample_rate)
            }
            Err(err) => {
                eprintln!("Vudu Audio: running silent ({})", err);
                (None, spec.sample_rate)
            }
        };

        if device.is_some() {
            match MusicPlayer::new(output_rate, soundfont_path) {
                Ok(player) => {
                    eprintln!(
                        "Vudu Music: initialized rustysynth-ext with '{}'",
                        player.soundfont_path().display()
                    );
                    if let Ok(mut mp) = music.lock() {
                        *mp = Some(player);
                    }
                }
                Err(err) => {
                    eprintln!("Vudu Music: disabled ({})", err);
                }
            }
        }

        let mut sound = Self {
            _device: device,
            output_rate,
            mixer,
            music,
            cache: HashMap::new(),
            snd_sfx_volume: 0,
            snd_music_volume: 0,
            mus_playing: None,
            mus_paused: false,
            num_channels: NUM_CHANNELS,
            deh: deh.clone(),
            warned_missing_music: HashSet::new(),
        };
        sound.set_sfx_volume(menu_sfx_volume);
        sound.set_music_volume(menu_music_volume);
        sound.precache_all(stack);
        sound
    }

    /// Set SFX volume from Vanilla menu slider (`0..=15`).
    pub fn set_sfx_volume(&mut self, menu_vol: u8) {
        self.snd_sfx_volume = ((menu_vol.min(15) as i32) * 8).min(127);
    }

    /// Set music volume from Vanilla menu slider (`0..=15`, `S_SetMusicVolume`).
    pub fn set_music_volume(&mut self, menu_vol: u8) {
        let vol = ((menu_vol.min(15) as i32) * 8).min(127);
        if vol == self.snd_music_volume && self.mus_playing.is_some() {
            return;
        }
        self.snd_music_volume = vol;
        let gain = (vol as f32) / 127.0;
        if let Ok(mut mp) = self.music.lock() {
            if let Some(player) = mp.as_mut() {
                player.set_volume(gain);
            }
        }
    }

    /// Set active SFX channel limit (`1..=8`, from Vanilla `snd_channels`).
    pub fn set_num_channels(&mut self, n: usize) {
        self.num_channels = n.clamp(1, NUM_CHANNELS);
    }

    /// Start a music track non-looping (`S_StartMusic`).
    pub fn start_music(&mut self, stack: &WadStack, id: MusicId) {
        self.change_music(stack, id, false);
    }

    /// Change music track (`S_ChangeMusic` in `chocaudio/s_sound.c:654-701`).
    ///
    /// Preserves Vanilla's `if (mus_playing == music) return;` guard so restarting
    /// the same level on death does not restart the music from the beginning.
    pub fn change_music(&mut self, stack: &WadStack, id: MusicId, looping: bool) {
        if id == MusicId::None {
            return;
        }
        if self.mus_playing == Some(id) {
            return;
        }

        self.stop_music();

        let Some(lump_name) = music_lump_name(&self.deh, id) else {
            return;
        };
        let default_name = id.lump_name();
        let data = match stack.lump_data_by_name(&lump_name) {
            Some(data) => data,
            None => {
                let Some(default_name) = default_name else {
                    return;
                };
                if default_name.eq_ignore_ascii_case(&lump_name) {
                    return;
                }
                if self.warned_missing_music.insert(lump_name.clone()) {
                    eprintln!(
                        "Vudu Music: missing renamed lump '{}', falling back to '{}'",
                        lump_name, default_name
                    );
                }
                let Some(data) = stack.lump_data_by_name(default_name) else {
                    return;
                };
                data
            }
        };

        if let Ok(mut mp) = self.music.lock() {
            if let Some(player) = mp.as_mut() {
                player.set_volume((self.snd_music_volume as f32) / 127.0);
                if let Err(err) = player.play(data, looping) {
                    eprintln!("Vudu Music: failed to play '{}': {}", lump_name, err);
                    return;
                }
            }
        }

        self.mus_playing = Some(id);
        self.mus_paused = false;
    }

    /// Stop currently playing music (`S_StopMusic` in `chocaudio/s_sound.c:708-723`).
    pub fn stop_music(&mut self) {
        if self.mus_playing.is_some() {
            if let Ok(mut mp) = self.music.lock() {
                if let Some(player) = mp.as_mut() {
                    if self.mus_paused {
                        player.resume();
                    }
                    player.stop();
                }
            }
            self.mus_playing = None;
            self.mus_paused = false;
        }
    }

    /// Pause music playback (`S_PauseSound` in `chocaudio/s_sound.c:533-542`).
    #[allow(dead_code)]
    pub fn pause_music(&mut self) {
        if self.mus_playing.is_some() && !self.mus_paused {
            if let Ok(mut mp) = self.music.lock() {
                if let Some(player) = mp.as_mut() {
                    player.pause();
                }
            }
            self.mus_paused = true;
        }
    }

    /// Resume paused music playback (`S_ResumeSound` in `chocaudio/s_sound.c:544-551`).
    #[allow(dead_code)]
    pub fn resume_music(&mut self) {
        if self.mus_playing.is_some() && self.mus_paused {
            if let Ok(mut mp) = self.music.lock() {
                if let Some(player) = mp.as_mut() {
                    player.resume();
                }
            }
            self.mus_paused = false;
        }
    }

    fn precache_all(&mut self, stack: &WadStack) {
        let all_ids = [
            SfxId::Pistol, SfxId::Shotgn, SfxId::Sgcock, SfxId::Dshtgn,
            SfxId::Dbopn, SfxId::Dbcls, SfxId::Dbload, SfxId::Plasma,
            SfxId::Bfg, SfxId::Sawup, SfxId::Sawidl, SfxId::Sawful,
            SfxId::Sawhit, SfxId::Rlaunc, SfxId::Rxplod, SfxId::Firsht,
            SfxId::Firxpl, SfxId::Pstart, SfxId::Pstop, SfxId::Doropn,
            SfxId::Dorcls, SfxId::Stnmov, SfxId::Swtchn, SfxId::Swtchx,
            SfxId::Plpain, SfxId::Dmpain, SfxId::Popain, SfxId::Vipain,
            SfxId::Mnpain, SfxId::Pepain, SfxId::Slop, SfxId::Itemup,
            SfxId::Wpnup, SfxId::Oof, SfxId::Telept, SfxId::Posit1,
            SfxId::Posit2, SfxId::Posit3, SfxId::Bgsit1, SfxId::Bgsit2,
            SfxId::Sgtsit, SfxId::Cacsit, SfxId::Brssit, SfxId::Cybsit,
            SfxId::Spisit, SfxId::Bspsit, SfxId::Kntsit, SfxId::Vilsit,
            SfxId::Mansit, SfxId::Pesit, SfxId::Sklatk, SfxId::Sgtatk,
            SfxId::Skepch, SfxId::Vilatk, SfxId::Claw, SfxId::Skeswg,
            SfxId::Pldeth, SfxId::Pdiehi, SfxId::Podth1, SfxId::Podth2,
            SfxId::Podth3, SfxId::Bgdth1, SfxId::Bgdth2, SfxId::Sgtdth,
            SfxId::Cacdth, SfxId::Skldth, SfxId::Brsdth, SfxId::Cybdth,
            SfxId::Spidth, SfxId::Bspdth, SfxId::Vildth, SfxId::Kntdth,
            SfxId::Pedth, SfxId::Skedth, SfxId::Posact, SfxId::Bgact,
            SfxId::Dmact, SfxId::Bspact, SfxId::Bspwlk, SfxId::Vilact,
            SfxId::Noway, SfxId::Barexp, SfxId::Punch, SfxId::Hoof,
            SfxId::Metal, SfxId::Chgun, SfxId::Tink, SfxId::Bdopn,
            SfxId::Bdcls, SfxId::Itmbk, SfxId::Flame, SfxId::Flamst,
            SfxId::Getpow, SfxId::Bospit, SfxId::Boscub, SfxId::Bossit,
            SfxId::Bospn, SfxId::Bosdth, SfxId::Manatk, SfxId::Mandth,
            SfxId::Sssit, SfxId::Ssdth, SfxId::Keenpn, SfxId::Keendt,
            SfxId::Skeact, SfxId::Skesit, SfxId::Skeatk, SfxId::Radio,
        ];
        let fallback = stack
            .lump_data_by_name("DSPISTOL")
            .and_then(parse_dmx_lump)
            .map(Arc::new);

        for id in all_ids {
            let meta = sfx_meta(sfx_linked_lump_id(id));
            let default_lump = format!("DS{}", meta.lump_suffix.to_ascii_uppercase());
            let lump_name = sfx_lump_name(&self.deh, id);
            let mut data = stack
                .lump_data_by_name(&lump_name)
                .and_then(parse_dmx_lump)
                .map(Arc::new);
            if data.is_none() && !lump_name.eq_ignore_ascii_case(&default_lump) {
                eprintln!(
                    "Vudu Audio: missing renamed sound lump '{}', falling back to '{}'",
                    lump_name, default_lump
                );
                data = stack
                    .lump_data_by_name(&default_lump)
                    .and_then(parse_dmx_lump)
                    .map(Arc::new);
            }
            let data = data.or_else(|| fallback.clone());
            if let Some(d) = data {
                self.cache.insert(id, d);
            }
        }
    }

    /// Stop all playing world/level sounds and start level music (`S_Start`).
    pub fn start_level(&mut self, stack: &WadStack, mode: GameMode, episode: u8, map: u8) {
        self.start_level_with_idmus(stack, mode, episode, map, -1);
    }

    /// Boom `S_Start` (`S_SOUND.C:161-207`): when `idmusnum != -1`, the
    /// remembered IDMUS track overrides the level's default music.
    pub fn start_level_with_idmus(
        &mut self,
        stack: &WadStack,
        mode: GameMode,
        episode: u8,
        map: u8,
        idmusnum: i32,
    ) {
        if let Ok(mut m) = self.mixer.lock() {
            for ch in &mut m.channels {
                ch.stop();
            }
        }
        self.mus_paused = false;
        let mnum = if idmusnum != -1 {
            music_for_boom_idmusnum(idmusnum)
                .unwrap_or_else(|| music_for_level(mode, episode, map))
        } else {
            music_for_level(mode, episode, map)
        };
        self.change_music(stack, mnum, true);
    }

    /// Play a global/UI sound (menu, player-local weapon/pickup).
    pub fn play_global(&mut self, sfx: SfxId) {
        self.handle_event(
            SoundEvent::Start {
                sfx,
                origin: SoundOrigin::Global,
            },
            0,
            0,
            0,
            1,
        );
    }

    /// Process a single `SoundEvent` emitted by `doom_sim`.
    pub fn handle_event(
        &mut self,
        event: SoundEvent,
        listener_x: i32,
        listener_y: i32,
        listener_angle: u32,
        map_num: u8,
    ) {
        match event {
            SoundEvent::Stop { origin_id } => {
                // `S_StopSound(origin)` stops the first matching channel,
                // including `NULL`/global origin (`origin_id == NULL_ORIGIN_ID`).
                if let Ok(mut m) = self.mixer.lock() {
                    for ch in &mut m.channels {
                        if ch.active && ch.origin_id == Some(origin_id) {
                            ch.stop();
                            break;
                        }
                    }
                }
            }
            SoundEvent::Start { sfx, origin } => {
                if self._device.is_none() || self.snd_sfx_volume <= 0 {
                    return;
                }
                if sfx == SfxId::None {
                    return;
                }
                let Some(data) = self.cache.get(&sfx).cloned() else {
                    return;
                };
                let priority = self
                    .deh
                    .sfx_priority(sfx as usize)
                    .unwrap_or_else(|| sfx_meta(sfx).priority);
                let (vol, sep, origin_id, origin_xy) = match origin {
                    SoundOrigin::Global => (
                        self.snd_sfx_volume,
                        NORM_SEP,
                        Some(NULL_ORIGIN_ID),
                        None,
                    ),
                    SoundOrigin::Player => (
                        self.snd_sfx_volume,
                        NORM_SEP,
                        Some(PLAYER_ORIGIN_ID),
                        None,
                    ),
                    SoundOrigin::World { x, y, id } => {
                        let Some((v, s)) = adjust_sound_params(
                            listener_x,
                            listener_y,
                            listener_angle,
                            x,
                            y,
                            map_num,
                            self.snd_sfx_volume,
                        ) else {
                            return;
                        };
                        (v, s, Some(id), Some((x, y)))
                    }
                };

                let (left_vol, right_vol) = stereo_vols(vol, sep);
                let step_fp = match self.deh.sfx_pitch(sfx as usize) {
                    Some(pitch) => pitch_scaled_step_fp(data.sample_rate, self.output_rate, pitch),
                    None => ((data.sample_rate as u64) << 16) / (self.output_rate.max(1) as u64),
                };

                if let Ok(mut m) = self.mixer.lock() {
                    // Vanilla `S_StartSound` calls `S_StopSound(origin)` before
                    // `S_GetChannel`, including for `NULL` (shared global slot).
                    if let Some(oid) = origin_id {
                        for ch in &mut m.channels {
                            if ch.active && ch.origin_id == Some(oid) {
                                ch.stop();
                                break;
                            }
                        }
                    }
                    // Find open channel or lower-priority channel (`S_GetChannel`)
                    let active_slice = &m.channels[..self.num_channels];
                    let mut slot = active_slice.iter().position(|c| !c.active);
                    if slot.is_none() {
                        slot = active_slice.iter().position(|c| c.priority >= priority);
                    }
                    if let Some(cnum) = slot {
                        let ch = &mut m.channels[cnum];
                        ch.active = true;
                        ch.sfx_id = sfx;
                        ch.priority = priority;
                        ch.origin_id = origin_id;
                        ch.origin_xy = origin_xy;
                        ch.data = Some(data);
                        ch.pos_fp = 0;
                        ch.step_fp = step_fp;
                        ch.left_vol = left_vol;
                        ch.right_vol = right_vol;
                    }
                }
            }
        }
    }

    /// Update spatial parameters of active world sounds each tic (`S_UpdateSounds`).
    pub fn update(&mut self, listener_x: i32, listener_y: i32, listener_angle: u32, map_num: u8) {
        if self._device.is_none() {
            return;
        }
        if let Ok(mut m) = self.mixer.lock() {
            for ch in &mut m.channels {
                if !ch.active {
                    continue;
                }
                if let Some((sx, sy)) = ch.origin_xy {
                    if let Some((vol, sep)) = adjust_sound_params(
                        listener_x,
                        listener_y,
                        listener_angle,
                        sx,
                        sy,
                        map_num,
                        self.snd_sfx_volume,
                    ) {
                        let (l, r) = stereo_vols(vol, sep);
                        ch.left_vol = l;
                        ch.right_vol = r;
                    } else {
                        ch.stop();
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_deh_sfx_and_music_lump_names_match_vanilla() {
        let deh = DehState::new();
        assert_eq!(sfx_lump_name(&deh, SfxId::Pistol), "DSPISTOL");
        // `sfx_chgun` links to `sfx_pistol` for its WAD lump.
        assert_eq!(sfx_lump_name(&deh, SfxId::Chgun), "DSPISTOL");
        assert_eq!(sfx_lump_name(&deh, SfxId::Sawidl), "DSSAWIDL");
        assert_eq!(music_lump_name(&deh, MusicId::None), None);
        assert_eq!(
            music_lump_name(&deh, MusicId::E1m1).as_deref(),
            Some("D_E1M1")
        );
        assert_eq!(
            music_lump_name(&deh, MusicId::ReadM).as_deref(),
            Some("D_READ_M")
        );
        assert_eq!(deh.sfx_priority(SfxId::Pistol as usize), None);
        assert_eq!(deh.sfx_pitch(SfxId::Pistol as usize), None);
    }

    #[test]
    fn deh_renamed_sfx_and_music_resolve_to_uppercase_lump_names() {
        let mut deh = DehState::new();
        deh.sfx_current[SfxId::Shotgn as usize] = b"newgun".to_vec();
        assert_eq!(sfx_lump_name(&deh, SfxId::Shotgn), "DSNEWGUN");
        // Renaming `chgun` does not change its linked `pistol` lump name.
        deh.sfx_current[SfxId::Chgun as usize] = b"other".to_vec();
        assert_eq!(sfx_lump_name(&deh, SfxId::Chgun), "DSPISTOL");

        deh.music_current[MusicId::E1m1 as usize] = b"newmus".to_vec();
        assert_eq!(
            music_lump_name(&deh, MusicId::E1m1).as_deref(),
            Some("D_NEWMUS")
        );
        // Default tracks remain unchanged.
        assert_eq!(
            music_lump_name(&deh, MusicId::E1m2).as_deref(),
            Some("D_E1M2")
        );
    }

    #[test]
    fn deh_sound_priority_and_pitch_overrides_apply_but_keep_normal_pitch() {
        let mut deh = DehState::new();
        deh.sfx_priority_override[SfxId::Shotgn as usize] = Some(96);
        deh.sfx_pitch_override[SfxId::Shotgn as usize] = Some(160);
        assert_eq!(deh.sfx_priority(SfxId::Shotgn as usize), Some(96));
        assert_eq!(deh.sfx_pitch(SfxId::Shotgn as usize), Some(160));

        // NORM_PITCH (128) and negative pitch use the exact existing integer
        // step formula, so no-DeH playback stays byte-for-byte unchanged.
        let base = (22_050u64 << 16) / 44_100u64;
        assert_eq!(pitch_scaled_step_fp(22_050, 44_100, 128), base);
        assert_eq!(pitch_scaled_step_fp(22_050, 44_100, -1), base);
        assert_eq!(pitch_scaled_step_fp(22_050, 44_100, 128), base);

        // DSDA `steptable[192] = 1.2^1 * 65536` at 1:1 sample/output rate.
        let step_192 = pitch_scaled_step_fp(44_100, 44_100, 192);
        assert!((78_640..=78_646).contains(&step_192), "step={step_192}");
        // Zero clamps cleanly at the low end of DSDA's pitch table.
        let step_0 = pitch_scaled_step_fp(44_100, 44_100, 0);
        assert!(step_0 > 0 && step_0 < 65_536);
    }
}
