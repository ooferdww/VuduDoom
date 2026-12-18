//! Simulation-side sound event definitions (`doom_og/sounds.h`).
//!
//! `doom_sim` never touches OS audio or mutates `P_Random()` for sound;
//! it purely records `SoundEvent`s onto `Level` for the host application
//! (`doom_app`) to spatialize and mix.

/// Vanilla Doom SFX identifiers (`sfxenum_t` in `doom_og/sounds.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum SfxId {
    None = 0,
    Pistol,
    Shotgn,
    Sgcock,
    Dshtgn,
    Dbopn,
    Dbcls,
    Dbload,
    Plasma,
    Bfg,
    Sawup,
    Sawidl,
    Sawful,
    Sawhit,
    Rlaunc,
    Rxplod,
    Firsht,
    Firxpl,
    Pstart,
    Pstop,
    Doropn,
    Dorcls,
    Stnmov,
    Swtchn,
    Swtchx,
    Plpain,
    Dmpain,
    Popain,
    Vipain,
    Mnpain,
    Pepain,
    Slop,
    Itemup,
    Wpnup,
    Oof,
    Telept,
    Posit1,
    Posit2,
    Posit3,
    Bgsit1,
    Bgsit2,
    Sgtsit,
    Cacsit,
    Brssit,
    Cybsit,
    Spisit,
    Bspsit,
    Kntsit,
    Vilsit,
    Mansit,
    Pesit,
    Sklatk,
    Sgtatk,
    Skepch,
    Vilatk,
    Claw,
    Skeswg,
    Pldeth,
    Pdiehi,
    Podth1,
    Podth2,
    Podth3,
    Bgdth1,
    Bgdth2,
    Sgtdth,
    Cacdth,
    Skldth,
    Brsdth,
    Cybdth,
    Spidth,
    Bspdth,
    Vildth,
    Kntdth,
    Pedth,
    Skedth,
    Posact,
    Bgact,
    Dmact,
    Bspact,
    Bspwlk,
    Vilact,
    Noway,
    Barexp,
    Punch,
    Hoof,
    Metal,
    Chgun,
    Tink,
    Bdopn,
    Bdcls,
    Itmbk,
    Flame,
    Flamst,
    Getpow,
    Bospit,
    Boscub,
    Bossit,
    Bospn,
    Bosdth,
    Manatk,
    Mandth,
    Sssit,
    Ssdth,
    Keenpn,
    Keendt,
    Skeact,
    Skesit,
    Skeatk,
    Radio,
}

/// Vanilla `S_StartSound(NULL, ...)` / `S_StopSound(NULL)` origin (global/UI/pickup).
/// All sounds with this origin share one `NULL` slot, matching Chocolate `s_sound.c`.
pub const NULL_ORIGIN_ID: u32 = 0;
/// Console/active player mobj origin (`player->mo`).
pub const PLAYER_ORIGIN_ID: u32 = 0x1000_0000;
/// Stable origin namespace for `Level::things` mobj indices.
pub const MOBJ_ORIGIN_ID_BASE: u32 = 0x3000_0000;
/// Stable origin namespace for sector `soundorg` (bounding-box midpoint).
pub const SECTOR_ORIGIN_ID_BASE: u32 = 0x6000_0000;
/// Stable origin namespace for synthetic visual-only emitters (e.g. teleport fogs).
pub const SYNTHETIC_ORIGIN_ID_BASE: u32 = 0x7000_0000;

/// Stable sound origin ID for a `Level::things` mobj index.
#[inline]
pub fn mobj_origin_id(idx: usize) -> u32 {
    MOBJ_ORIGIN_ID_BASE.wrapping_add(idx as u32)
}

/// Stable sound origin ID for a sector `soundorg`.
#[inline]
pub fn sector_origin_id(sec_idx: usize) -> u32 {
    SECTOR_ORIGIN_ID_BASE.wrapping_add(sec_idx as u32)
}

/// Origin of a sound effect for spatial attenuation and channel replacement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundOrigin {
    /// Vanilla `NULL` origin (`S_StartSound(NULL, ...)`): UI, pickups, boss shouts.
    /// Full volume, centered stereo; one active sound shared across this origin.
    Global,
    /// Player's own mobj (`player->mo`): full volume, centered stereo, 1 sound per origin.
    Player,
    /// World-space sound at fixed-point `(x, y)` with a stable `id` so
    /// `S_StopSound(origin)` replaces/stops the previous sound from the same emitter.
    World { x: i32, y: i32, id: u32 },
}

/// Discrete sound event emitted by simulation thinkers/actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundEvent {
    Start { sfx: SfxId, origin: SoundOrigin },
    Stop { origin_id: u32 },
}
