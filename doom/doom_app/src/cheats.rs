//! Vanilla Doom cheat sequences and dispatcher (`doom_og/m_cheat.c`,
//! `doom_og/st_stuff.c:400-725`).
//!
//! Input/parser state is app-side. Player-state mutations go through the
//! deterministic helpers in `doom_sim::cheats`; the app handles presentation
//! and deferred level/music actions.

use doom_sim::cheats as sim;
use doom_sim::deh::{DehCheatTarget, DehState};
use doom_sim::game_tables::GameTables;
use doom_sim::intermission::GameMode;
use doom_sim::level::Level;
use doom_sim::player::{MessageKey, PlayerBody};
use doom_sim::rng::DoomRng;
use doom_sim::things::{
    IT_BLUECARD, IT_BLUESKULL, IT_REDCARD, IT_REDSKULL, IT_YELLOWCARD, IT_YELLOWSKULL,
};
use doom_wad::stack::WadStack;
use vudu_platform::Key;

use crate::sound::{music_for_boom_idmusnum, MusicId};

/// Explicit mode exclusion masks (bit set = cheat is disabled in that mode).
pub const NOT_DM: u32 = 1 << 0;
pub const NOT_COOP: u32 = 1 << 1;
pub const NOT_NET: u32 = 1 << 2;
pub const NOT_MENU: u32 = 1 << 3;
pub const NOT_DEMO: u32 = 1 << 4;
pub const NOT_NIGHTMARE: u32 = 1 << 5;

/// Every cheat-sequence entry is disabled in all excluded modes. This
/// intentionally closes the Vanilla gaps (Vanilla 1.10 left `gameskill !=
/// sk_nightmare` commented out and checked `idclev` outside the `!netgame`
/// block): per review, no `ST_Responder` cheat may fire on Nightmare, in demo
/// playback, or in any network/co-op/deathmatch game, in addition to menus.
/// DeHackEd no longer disables cheat input: `Cheat 0` plaintext replacements
/// mutate the sequences (suppressed only by `-nocheats`) while the same mode
/// exclusions still apply. Automap `iddt` is the per-bug-fix demo-playback
/// exception (`IDDT_MASK`).
pub const ALL_CHEAT_EXCLUSIONS: u32 =
    NOT_DM | NOT_COOP | NOT_NET | NOT_MENU | NOT_DEMO | NOT_NIGHTMARE;

/// Standard `ST_Responder` cheat block plus the explicit review exclusions.
pub const STANDARD_CHEAT_MASK: u32 = ALL_CHEAT_EXCLUSIONS;
/// `idclev` change-level cheat.
pub const CLEV_MASK: u32 = ALL_CHEAT_EXCLUSIONS;
/// Automap `iddt` cheat. Unlike the `ST_Responder` cheat sequences, Vanilla
/// handles `iddt` in `AM_Responder` and does not demo-gate it
/// (`doom_og/am_map.c:701`: only `!deathmatch`), so presentation-only `iddt`
/// remains available during demo playback.
pub const IDDT_MASK: u32 = ALL_CHEAT_EXCLUSIONS & !NOT_DEMO;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheatKind {
    Mus,
    Choppers,
    God,
    Ammo,
    AmmoNoKey,
    NoClip,
    CommercialNoClip,
    Powerup(usize),
    Clev,
    MyPos,
}

/// Per-cheat mode exclusion masks.
pub fn cheat_mask(kind: CheatKind) -> u32 {
    match kind {
        CheatKind::Mus
        | CheatKind::Choppers
        | CheatKind::God
        | CheatKind::Ammo
        | CheatKind::AmmoNoKey
        | CheatKind::NoClip
        | CheatKind::CommercialNoClip
        | CheatKind::Powerup(_)
        | CheatKind::MyPos => STANDARD_CHEAT_MASK,
        CheatKind::Clev => CLEV_MASK,
    }
}

/// Runtime context used for mode exclusion masks and parameterized cheats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheatContext {
    pub mode: GameMode,
    pub skill: u8,
    pub deathmatch: bool,
    pub coop: bool,
    pub netgame: bool,
    pub menu_active: bool,
    pub demo: bool,
    pub nightmare: bool,
}

impl CheatContext {
    pub fn allows(&self, mask: u32) -> bool {
        !((mask & NOT_DM) != 0 && self.deathmatch)
            && !((mask & NOT_COOP) != 0 && self.coop)
            && !((mask & NOT_NET) != 0 && self.netgame)
            && !((mask & NOT_MENU) != 0 && self.menu_active)
            && !((mask & NOT_DEMO) != 0 && self.demo)
            && !((mask & NOT_NIGHTMARE) != 0 && self.nightmare)
    }
}

/// Exact Vanilla `SCRAMBLE(a)` (`doom_og/m_cheat.h`).
pub const fn scramble(a: u8) -> u8 {
    (((a & 1) << 7)
        + ((a & 2) << 5)
        + (a & 4)
        + ((a & 8) << 1)
        + ((a & 16) >> 1)
        + (a & 32)
        + ((a & 64) >> 5)
        + ((a & 128) >> 7)) as u8
}

/// Full `cheat_xlate_table[256]` from `doom_og/m_cheat.c`.
pub const SCRAMBLE_TABLE: [u8; 256] = {
    let mut table = [0u8; 256];
    let mut i = 0usize;
    while i < 256 {
        table[i] = scramble(i as u8);
        i += 1;
    }
    table
};

#[inline]
pub(crate) fn key_to_doom_byte(key: Key) -> Option<u8> {
    match key {
        Key::Escape => Some(27),
        Key::Enter => Some(13),
        Key::Tab => Some(9),
        Key::Backspace => Some(127),
        Key::Space => Some(b' '),
        Key::Up => Some(0xad),
        Key::Down => Some(0xaf),
        Key::Left => Some(0xac),
        Key::Right => Some(0xae),
        Key::Minus => Some(b'-'),
        Key::Equals => Some(b'='),
        Key::Char(ch) if ch.is_ascii() => {
            let b = ch as u8;
            Some(if b.is_ascii_uppercase() {
                b.to_ascii_lowercase()
            } else {
                b
            })
        }
        _ => None,
    }
}

/// Vanilla `cheatseq_t` (`doom_og/m_cheat.h`): mutable encrypted sequence plus
/// the current cursor (`cht->p`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheatSeq {
    sequence: Vec<u8>,
    pos: usize,
}

impl CheatSeq {
    pub fn new(sequence: &[u8]) -> Self {
        Self {
            sequence: sequence.to_vec(),
            pos: 0,
        }
    }

    #[allow(dead_code)]
    pub fn sequence(&self) -> &[u8] {
        &self.sequence
    }

    /// Vanilla `cht_CheckCheat` (`doom_og/m_cheat.c:39-77`).
    pub fn check_cheat(&mut self, key: u8) -> bool {
        let cur = self.sequence.get(self.pos).copied().unwrap_or(0xff);
        if cur == 0 {
            if let Some(slot) = self.sequence.get_mut(self.pos) {
                *slot = key;
            }
            self.pos += 1;
        } else if cur != 0xff && SCRAMBLE_TABLE[key as usize] == cur {
            self.pos += 1;
        } else {
            self.pos = 0;
        }

        let next = self.sequence.get(self.pos).copied().unwrap_or(0xff);
        if next == 1 {
            self.pos += 1;
            false
        } else if next == 0xff {
            self.pos = 0;
            true
        } else {
            false
        }
    }

    /// Vanilla `cht_GetParam` (`doom_og/m_cheat.c:79-99`): copies argument bytes
    /// after the marker `1`, zeroes those sequence slots so the cheat can repeat,
    /// and NUL-terminates the returned buffer like the C `char buf[3]`.
    pub fn get_param(&mut self) -> Vec<u8> {
        let mut p = 0usize;
        loop {
            match self.sequence.get(p).copied() {
                Some(1) => {
                    p += 1;
                    break;
                }
                Some(_) => p += 1,
                None => return Vec::new(),
            }
        }

        let mut out = Vec::new();
        loop {
            let c = self.sequence.get(p).copied().unwrap_or(0);
            out.push(c);
            if let Some(slot) = self.sequence.get_mut(p) {
                *slot = 0;
            }
            p += 1;
            let next = self.sequence.get(p).copied().unwrap_or(0xff);
            if !(c != 0 && next != 0xff) {
                break;
            }
        }
        if self.sequence.get(p).copied() == Some(0xff) {
            out.push(0);
        }
        out
    }
}

// Exact Vanilla encrypted sequences (`doom_og/st_stuff.c:400-463`).
pub const CHEAT_MUS_SEQ: &[u8] = &[0xb2, 0x26, 0xb6, 0xae, 0xea, 1, 0, 0, 0xff];
pub const CHEAT_CHOPPERS_SEQ: &[u8] = &[
    0xb2, 0x26, 0xe2, 0x32, 0xf6, 0x2a, 0x2a, 0xa6, 0x6a, 0xea, 0xff,
];
pub const CHEAT_GOD_SEQ: &[u8] = &[0xb2, 0x26, 0x26, 0xaa, 0x26, 0xff];
pub const CHEAT_AMMO_SEQ: &[u8] = &[0xb2, 0x26, 0xf2, 0x66, 0xa2, 0xff];
pub const CHEAT_AMMONOKEY_SEQ: &[u8] = &[0xb2, 0x26, 0x66, 0xa2, 0xff];
pub const CHEAT_NOCLIP_SEQ: &[u8] = &[
    0xb2, 0x26, 0xea, 0x2a, 0xb2, 0xea, 0x2a, 0xf6, 0x2a, 0x26, 0xff,
];
pub const CHEAT_COMMERCIAL_NOCLIP_SEQ: &[u8] = &[0xb2, 0x26, 0xe2, 0x36, 0xb2, 0x2a, 0xff];
pub const CHEAT_POWERUP_SEQS: [[u8; 10]; 7] = [
    [0xb2, 0x26, 0x62, 0xa6, 0x32, 0xf6, 0x36, 0x26, 0x6e, 0xff], // beholdv
    [0xb2, 0x26, 0x62, 0xa6, 0x32, 0xf6, 0x36, 0x26, 0xea, 0xff], // beholds
    [0xb2, 0x26, 0x62, 0xa6, 0x32, 0xf6, 0x36, 0x26, 0xb2, 0xff], // beholdi
    [0xb2, 0x26, 0x62, 0xa6, 0x32, 0xf6, 0x36, 0x26, 0x6a, 0xff], // beholdr
    [0xb2, 0x26, 0x62, 0xa6, 0x32, 0xf6, 0x36, 0x26, 0xa2, 0xff], // beholda
    [0xb2, 0x26, 0x62, 0xa6, 0x32, 0xf6, 0x36, 0x26, 0x36, 0xff], // beholdl
    [0xb2, 0x26, 0x62, 0xa6, 0x32, 0xf6, 0x36, 0x26, 0xff, 0],       // behold
];
pub const CHEAT_CLEV_SEQ: &[u8] = &[0xb2, 0x26, 0xe2, 0x36, 0xa6, 0x6e, 1, 0, 0, 0xff];
pub const CHEAT_MYPOS_SEQ: &[u8] = &[0xb2, 0x26, 0xb6, 0xba, 0x2a, 0xf6, 0xea, 0xff];
/// Automap `iddt` sequence (`am_map.c:287`; mutable via DeH `Map cheat`).
pub const CHEAT_AMAP_SEQ: &[u8] = &[0xb2, 0x26, 0x26, 0x2e, 0xff];

/// Maximum accepted DeH cheat plaintext length. DSDA uses a dynamically
/// allocated string; this cap keeps hostile patches bounded while leaving
/// ample room over the longest Vanilla/BOOM sequence.
pub const MAX_DEH_CHEAT_LEN: usize = 128;

/// Re-encode a DeH `Cheat` plaintext value into Vudu's encrypted `CheatSeq`
/// format (`SCRAMBLE_TABLE` bytes + optional trailing parameter marker/slots
/// and the `0xff` terminator).
pub fn encode_deh_cheat(plaintext: &[u8], param_count: usize) -> Vec<u8> {
    let clamped = &plaintext[..plaintext.len().min(MAX_DEH_CHEAT_LEN)];
    let mut seq = Vec::with_capacity(clamped.len() + param_count + 2);
    for &b in clamped {
        seq.push(SCRAMBLE_TABLE[b as usize]);
    }
    if param_count > 0 {
        seq.push(1);
        seq.resize(seq.len() + param_count, 0);
    }
    seq.push(0xff);
    seq
}

/// Current encrypted sequence for automap `Map cheat` (`iddt`), applying any
/// active DeH `Cheat 0` replacement in load order.
pub fn map_cheat_sequence(deh: &DehState) -> Vec<u8> {
    let mut sequence = CHEAT_AMAP_SEQ.to_vec();
    for patch in &deh.cheat_patches {
        if patch.applied && patch.target == DehCheatTarget::MapCheat {
            sequence = encode_deh_cheat(&patch.sequence, 0);
        }
    }
    sequence
}

#[derive(Debug, Clone)]
pub struct CheatSystem {
    mus: CheatSeq,
    choppers: CheatSeq,
    god: CheatSeq,
    ammo: CheatSeq,
    ammonokey: CheatSeq,
    noclip: CheatSeq,
    commercial_noclip: CheatSeq,
    powerup: [CheatSeq; 7],
    clev: CheatSeq,
    mypos: CheatSeq,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheatOutcome {
    ChangeMusic { id: MusicId },
    Warp { skill: u8, episode: u8, map: u8 },
    DynamicMessage(String),
}

impl Default for CheatSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl CheatSystem {
    pub fn new() -> Self {
        Self {
            mus: CheatSeq::new(CHEAT_MUS_SEQ),
            choppers: CheatSeq::new(CHEAT_CHOPPERS_SEQ),
            god: CheatSeq::new(CHEAT_GOD_SEQ),
            ammo: CheatSeq::new(CHEAT_AMMO_SEQ),
            ammonokey: CheatSeq::new(CHEAT_AMMONOKEY_SEQ),
            noclip: CheatSeq::new(CHEAT_NOCLIP_SEQ),
            commercial_noclip: CheatSeq::new(CHEAT_COMMERCIAL_NOCLIP_SEQ),
            powerup: std::array::from_fn(|i| CheatSeq::new(&CHEAT_POWERUP_SEQS[i])),
            clev: CheatSeq::new(CHEAT_CLEV_SEQ),
            mypos: CheatSeq::new(CHEAT_MYPOS_SEQ),
        }
    }

    /// Build the Vanilla cheat table and apply each active DeH `Cheat 0`
    /// replacement in load order. A fresh `CheatSeq` resets all cursors, matching
    /// the parser/load boundary (DeH patches are applied before play starts).
    pub fn from_deh(deh: &DehState) -> Self {
        let mut system = Self::new();
        for patch in &deh.cheat_patches {
            if !patch.applied {
                continue;
            }
            let seq = match patch.target {
                DehCheatTarget::Mus => encode_deh_cheat(&patch.sequence, 2),
                DehCheatTarget::Clev => encode_deh_cheat(&patch.sequence, 2),
                _ => encode_deh_cheat(&patch.sequence, 0),
            };
            let cheats = &mut system;
            match patch.target {
                DehCheatTarget::Mus => cheats.mus = CheatSeq::new(&seq),
                DehCheatTarget::Choppers => cheats.choppers = CheatSeq::new(&seq),
                DehCheatTarget::God => cheats.god = CheatSeq::new(&seq),
                DehCheatTarget::Ammo => cheats.ammo = CheatSeq::new(&seq),
                DehCheatTarget::AmmoNoKey => cheats.ammonokey = CheatSeq::new(&seq),
                DehCheatTarget::NoClip => cheats.noclip = CheatSeq::new(&seq),
                DehCheatTarget::CommercialNoClip => {
                    cheats.commercial_noclip = CheatSeq::new(&seq)
                }
                DehCheatTarget::Powerup(i) => {
                    if let Some(slot) = cheats.powerup.get_mut(i) {
                        *slot = CheatSeq::new(&seq);
                    }
                }
                DehCheatTarget::Clev => cheats.clev = CheatSeq::new(&seq),
                DehCheatTarget::MyPos => cheats.mypos = CheatSeq::new(&seq),
                DehCheatTarget::MapCheat => {}
            }
        }
        system
    }

    /// Feed one Doom key byte through `ST_Responder`'s cheat dispatch order.
    pub fn handle_key(
        &mut self,
        key: u8,
        ctx: &CheatContext,
        body: &mut PlayerBody,
        tables: &GameTables,
    ) -> Option<CheatOutcome> {
        let mut outcome = None;

        // Vanilla dispatch order matters because all sequences share the "id" prefix.
        if ctx.allows(cheat_mask(CheatKind::God)) && self.god.check_cheat(key) {
            let on = sim::toggle_god(body, tables);
            body.message = Some(if on {
                MessageKey::CheatGodOn
            } else {
                MessageKey::CheatGodOff
            });
        } else if ctx.allows(cheat_mask(CheatKind::AmmoNoKey))
            && self.ammonokey.check_cheat(key)
        {
            sim::give_fa(body, tables);
            body.message = Some(MessageKey::CheatAmmoNoKey);
        } else if ctx.allows(cheat_mask(CheatKind::Ammo)) && self.ammo.check_cheat(key) {
            sim::give_kfa(body, tables);
            body.message = Some(MessageKey::CheatAmmoKeys);
        } else if ctx.allows(cheat_mask(CheatKind::Mus)) && self.mus.check_cheat(key) {
            let param = self.mus.get_param();
            if let Some(id) = music_for_cheat(ctx.mode, &param) {
                body.message = Some(MessageKey::CheatMusic);
                outcome = Some(CheatOutcome::ChangeMusic { id });
            } else {
                body.message = Some(MessageKey::CheatNoMusic);
            }
        } else if (ctx.allows(cheat_mask(CheatKind::NoClip))
            && self.noclip.check_cheat(key))
            || (ctx.allows(cheat_mask(CheatKind::CommercialNoClip))
                && self.commercial_noclip.check_cheat(key))
        {
            let on = sim::toggle_noclip(body);
            body.message = Some(if on {
                MessageKey::CheatNoClipOn
            } else {
                MessageKey::CheatNoClipOff
            });
        }

        // 'behold?' power-up cheats
        for i in 0..6 {
            if ctx.allows(cheat_mask(CheatKind::Powerup(i)))
                && self.powerup[i].check_cheat(key)
            {
                sim::toggle_power(body, tables, i);
                body.message = Some(MessageKey::CheatBeholdX);
            }
        }

        // 'behold' menu, 'choppers', 'mypos' (Vanilla if/else-if chain).
        if ctx.allows(cheat_mask(CheatKind::Powerup(6))) && self.powerup[6].check_cheat(key) {
            body.message = Some(MessageKey::CheatBehold);
        } else if ctx.allows(cheat_mask(CheatKind::Choppers)) && self.choppers.check_cheat(key) {
            sim::give_choppers(body);
            body.message = Some(MessageKey::CheatChoppers);
        } else if ctx.allows(cheat_mask(CheatKind::MyPos)) && self.mypos.check_cheat(key) {
            body.message = None;
            outcome = Some(CheatOutcome::DynamicMessage(format!(
                "ang=0x{:x};x,y=(0x{:x},0x{:x})",
                body.angle, body.x.0, body.y.0
            )));
        }

        // 'clev' change-level cheat (outside the Vanilla `!netgame` block).
        if ctx.allows(cheat_mask(CheatKind::Clev)) && self.clev.check_cheat(key) {
            let param = self.clev.get_param();
            if let Some((episode, map)) = parse_clev(ctx.mode, &param) {
                body.message = Some(MessageKey::CheatClev);
                outcome = Some(CheatOutcome::Warp {
                    skill: ctx.skill,
                    episode,
                    map,
                });
            }
        }

        outcome
    }
}

const COMMERCIAL_MUSIC: [MusicId; 35] = [
    MusicId::Runnin, MusicId::Stalks, MusicId::Countd, MusicId::Betwee, MusicId::Doom,
    MusicId::TheDa, MusicId::Shawn, MusicId::Ddtblu, MusicId::InCit, MusicId::Dead,
    MusicId::Stlks2, MusicId::Theda2, MusicId::Doom2, MusicId::Ddtbl2, MusicId::Runni2,
    MusicId::Dead2, MusicId::Stlks3, MusicId::Romero, MusicId::Shawn2, MusicId::Messag,
    MusicId::Count2, MusicId::Ddtbl3, MusicId::Ampie, MusicId::Theda3, MusicId::Adrian,
    MusicId::Messg2, MusicId::Romer2, MusicId::Tense, MusicId::Shawn3, MusicId::Openin,
    MusicId::Evil, MusicId::Ultima, MusicId::ReadM, MusicId::Dm2ttl, MusicId::Dm2int,
];

const DOOM1_MUSIC: [MusicId; 32] = [
    MusicId::E1m1, MusicId::E1m2, MusicId::E1m3, MusicId::E1m4, MusicId::E1m5,
    MusicId::E1m6, MusicId::E1m7, MusicId::E1m8, MusicId::E1m9,
    MusicId::E2m1, MusicId::E2m2, MusicId::E2m3, MusicId::E2m4, MusicId::E2m5,
    MusicId::E2m6, MusicId::E2m7, MusicId::E2m8, MusicId::E2m9,
    MusicId::E3m1, MusicId::E3m2, MusicId::E3m3, MusicId::E3m4, MusicId::E3m5,
    MusicId::E3m6, MusicId::E3m7, MusicId::E3m8, MusicId::E3m9,
    MusicId::Inter, MusicId::Intro, MusicId::Bunny, MusicId::Victor, MusicId::Introa,
];

fn music_for_cheat(mode: GameMode, param: &[u8]) -> Option<MusicId> {
    let b0 = *param.get(0)?;
    let b1 = *param.get(1)?;
    if !b0.is_ascii_digit() || !b1.is_ascii_digit() {
        return None;
    }
    match mode {
        GameMode::Commercial => {
            let n = (b0 - b'0') as usize * 10 + (b1 - b'0') as usize;
            if !(1..=35).contains(&n) {
                return None;
            }
            COMMERCIAL_MUSIC.get(n - 1).copied()
        }
        GameMode::Doom1 => {
            let offset = (b0 as i32 - b'1' as i32) * 9 + (b1 as i32 - b'1' as i32);
            if !(0..=31).contains(&offset) {
                return None;
            }
            DOOM1_MUSIC.get(offset as usize).copied()
        }
    }
}

fn parse_clev(mode: GameMode, param: &[u8]) -> Option<(u8, u8)> {
    let b0 = *param.get(0)?;
    let b1 = *param.get(1)?;
    if !b0.is_ascii_digit() || !b1.is_ascii_digit() {
        return None;
    }
    match mode {
        GameMode::Commercial => {
            // PrBoom/DSDA fix for Vanilla's `epsd = 0` typo: episode is 1-based.
            let map = (b0 - b'0') as i32 * 10 + (b1 - b'0') as i32;
            if !(1..=34).contains(&map) {
                return None;
            }
            Some((1, map as u8))
        }
        GameMode::Doom1 => {
            let ep = (b0 - b'0') as i32;
            let map = (b1 - b'0') as i32;
            if !(1..=4).contains(&ep) || !(1..=9).contains(&map) {
                return None;
            }
            Some((ep as u8, map as u8))
        }
    }
}

// ---------------------------------------------------------------------------
// Boom v2.02 table-driven cheats (`boom202/M_CHEAT.C`, `M_CHEAT.H`).
// ---------------------------------------------------------------------------

/// Boom `gamemode_t` (`boom202/DOOMDEF.H:54-60`) as used by `cheat_fa`,
/// `cheat_tntweapx`, `cheat_clev`, and `cheat_mus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoomGameMode {
    Shareware,
    Registered,
    Retail,
    Commercial,
}

impl BoomGameMode {
    /// Detect Boom's IWAD game mode from the loaded stack. Boom's DOS launcher
    /// inspected IWAD directory counts; Vudu's stack loader exposes equivalent
    /// map lumps (`E4M1` Ultimate/retail, `E2M1`/`E3M1` registered, otherwise
    /// shareware, `MAP01` commercial).
    pub fn detect(stack: &WadStack, mode: GameMode) -> Self {
        match mode {
            GameMode::Commercial => Self::Commercial,
            GameMode::Doom1 => {
                if stack.find_lump("E4M1").is_some() {
                    Self::Retail
                } else if stack.find_lump("E2M1").is_some()
                    || stack.find_lump("E3M1").is_some()
                {
                    Self::Registered
                } else {
                    Self::Shareware
                }
            }
        }
    }

    #[inline]
    pub fn is_commercial(self) -> bool {
        matches!(self, Self::Commercial)
    }

    #[inline]
    pub fn is_shareware(self) -> bool {
        matches!(self, Self::Shareware)
    }
}

/// Boom `cheat_s.when` masks (`boom202/M_CHEAT.H:38-47`). These bit values
/// differ from the vanilla app masks above and are intentionally kept in a
/// separate namespace so the two dispatchers can coexist.
pub const BOOM_ALWAYS: u32 = 0;
pub const BOOM_NOT_DM: u32 = 1 << 0;
pub const BOOM_NOT_COOP: u32 = 1 << 1;
pub const BOOM_NOT_NET: u32 = BOOM_NOT_DM | BOOM_NOT_COOP;
pub const BOOM_NOT_DEMO: u32 = 1 << 2;
pub const BOOM_NOT_MENU: u32 = 1 << 3;
pub const BOOM_NOT_DEH: u32 = 1 << 4;

/// Runtime context for Boom `M_FindCheats` masks and parameterized handlers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoomCheatContext {
    pub mode: BoomGameMode,
    pub skill: u8,
    pub deathmatch: bool,
    /// `netgame` flag (true in co-op and deathmatch).
    pub netgame: bool,
    pub menu_active: bool,
    /// `demorecording || demoplayback`.
    pub demo: bool,
    pub automap_active: bool,
    /// `M_CheckParm("-deh")` for the `not_deh` mask bit.
    pub deh_parm: bool,
}

#[inline]
fn boom_when_allowed(when: u32, ctx: &BoomCheatContext) -> bool {
    if (when & BOOM_NOT_DM) != 0 && ctx.deathmatch {
        return false;
    }
    if (when & BOOM_NOT_COOP) != 0 && ctx.netgame && !ctx.deathmatch {
        return false;
    }
    if (when & BOOM_NOT_DEMO) != 0 && ctx.demo {
        return false;
    }
    if (when & BOOM_NOT_MENU) != 0 && ctx.menu_active {
        return false;
    }
    if (when & BOOM_NOT_DEH) != 0 && ctx.deh_parm {
        return false;
    }
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BoomCheatAction {
    Mus,
    Choppers,
    God,
    Fa,
    Kfa,
    NoClip,
    Power(usize),
    Behold,
    Clev,
    MyPos,
    Comp,
    Massacre,
    Ddt,
    Hom,
    TntKey,
    TntKeyX,
    TntKeyXX(usize),
    TntKa,
    TntWeap,
    TntWeapX,
    TntAmmo,
    TntAmmoX,
    TntTran,
    TntSmart,
    TntPitch,
    TntFast,
    TntIce,
    TntPush,
}

#[derive(Debug, Clone)]
struct BoomCheatEntry {
    /// Current plaintext (mutable via DeH `Cheat 0` replacements).
    plaintext: Vec<u8>,
    /// Boom `cheat_s.deh_cheat` name (`None` = not DeH-patchable).
    deh_name: Option<&'static str>,
    when: u32,
    action: BoomCheatAction,
    /// Boom `cheat_s.arg`: `< 0` requests `-arg` argument characters.
    args: i32,
    code: u64,
    mask: u64,
}

/// Boom `M_FindCheats` packed shift-register codes (`boom202/M_CHEAT.C:557-580`).
fn boom_code_mask(plaintext: &[u8]) -> (u64, u64) {
    let mut code = 0u64;
    let mut mask = 0u64;
    for &b in plaintext {
        let lower = b.to_ascii_lowercase();
        let key = lower as i32 - b'a' as i32;
        if !(0..32).contains(&key) {
            continue;
        }
        code = code.wrapping_shl(5).wrapping_add(key as u64);
        mask = mask.wrapping_shl(5).wrapping_add(31);
    }
    (code, mask)
}

/// Mutable simulation/front-end handles needed by Boom cheat handlers.
/// Constructed transiently around `handle_key` so the app loop keeps its
/// existing ownership layout.
pub struct BoomCheatWorld<'a> {
    pub body: &'a mut PlayerBody,
    pub level: &'a mut Level,
    pub rng: &'a mut DoomRng,
    pub deh: &'a DehState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoomCheatWarp {
    pub skill: u8,
    pub episode: u8,
    pub map: u8,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BoomCheatEffects {
    pub change_music: Option<MusicId>,
    pub warp: Option<BoomCheatWarp>,
    pub hud_message: Option<String>,
    pub automap_ddt: bool,
    pub fast_parms: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BoomCheatResponse {
    pub eaten: bool,
    pub effects: BoomCheatEffects,
}

impl BoomCheatResponse {
    fn not_eaten() -> Self {
        Self::default()
    }
}

/// Boom v2.02 cheat parser (`M_FindCheats`) and handler table.
#[derive(Debug, Clone)]
pub struct BoomCheatSystem {
    table: Vec<BoomCheatEntry>,
    sr: u64,
    argbuf: [u8; 8],
    arg_pos: usize,
    argsleft: i32,
    cht: usize,
}

impl BoomCheatSystem {
    /// Build the exact `boom202/M_CHEAT.C` table order (including duplicate
    /// `tntweap`/`tntammo`/`tntamo` help + argument entries; `idk` is inside
    /// `#if 0` in Boom v2.02 and therefore absent).
    pub fn new() -> Self {
        let mut table: Vec<BoomCheatEntry> = Vec::new();
        let mut add = |plaintext: &[u8],
                       deh_name: Option<&'static str>,
                       when: u32,
                       action: BoomCheatAction,
                       args: i32| {
            let (code, mask) = boom_code_mask(plaintext);
            table.push(BoomCheatEntry {
                plaintext: plaintext.to_vec(),
                deh_name,
                when,
                action,
                args,
                code,
                mask,
            });
        };
        let net_demo = BOOM_NOT_NET | BOOM_NOT_DEMO;
        add(b"idmus", Some("Change music"), BOOM_ALWAYS, BoomCheatAction::Mus, -2);
        add(b"idchoppers", Some("Chainsaw"), net_demo, BoomCheatAction::Choppers, 0);
        add(b"iddqd", Some("God mode"), net_demo, BoomCheatAction::God, 0);
        add(b"idkfa", Some("Ammo & Keys"), net_demo, BoomCheatAction::Kfa, 0);
        add(b"idfa", Some("Ammo"), net_demo, BoomCheatAction::Fa, 0);
        add(b"idspispopd", Some("No Clipping 1"), net_demo, BoomCheatAction::NoClip, 0);
        add(b"idclip", Some("No Clipping 2"), net_demo, BoomCheatAction::NoClip, 0);
        add(b"idbeholdv", Some("Invincibility"), net_demo, BoomCheatAction::Power(0), 0);
        add(b"idbeholds", Some("Berserk"), net_demo, BoomCheatAction::Power(1), 0);
        add(b"idbeholdi", Some("Invisibility"), net_demo, BoomCheatAction::Power(2), 0);
        add(b"idbeholdr", Some("Radiation Suit"), net_demo, BoomCheatAction::Power(3), 0);
        add(b"idbeholda", Some("Auto-map"), net_demo, BoomCheatAction::Power(4), 0);
        add(b"idbeholdl", Some("Lite-Amp Goggles"), net_demo, BoomCheatAction::Power(5), 0);
        add(b"idbehold", Some("BEHOLD menu"), net_demo, BoomCheatAction::Behold, 0);
        add(
            b"idclev",
            Some("Level Warp"),
            net_demo | BOOM_NOT_MENU,
            BoomCheatAction::Clev,
            -2,
        );
        add(b"idmypos", Some("Player Position"), net_demo, BoomCheatAction::MyPos, 0);
        add(b"tntcomp", None, net_demo, BoomCheatAction::Comp, 0);
        add(b"tntem", None, net_demo, BoomCheatAction::Massacre, 0);
        add(
            b"iddt",
            Some("Map cheat"),
            BOOM_NOT_DM | BOOM_NOT_DEMO,
            BoomCheatAction::Ddt,
            0,
        );
        add(b"tnthom", None, net_demo, BoomCheatAction::Hom, 0);
        add(b"tntkey", None, net_demo, BoomCheatAction::TntKey, 0);
        add(b"tntkeyr", None, net_demo, BoomCheatAction::TntKeyX, 0);
        add(b"tntkeyy", None, net_demo, BoomCheatAction::TntKeyX, 0);
        add(b"tntkeyb", None, net_demo, BoomCheatAction::TntKeyX, 0);
        add(b"tntkeyrc", None, net_demo, BoomCheatAction::TntKeyXX(IT_REDCARD), 0);
        add(b"tntkeyyc", None, net_demo, BoomCheatAction::TntKeyXX(IT_YELLOWCARD), 0);
        add(b"tntkeybc", None, net_demo, BoomCheatAction::TntKeyXX(IT_BLUECARD), 0);
        add(b"tntkeyrs", None, net_demo, BoomCheatAction::TntKeyXX(IT_REDSKULL), 0);
        add(b"tntkeyys", None, net_demo, BoomCheatAction::TntKeyXX(IT_YELLOWSKULL), 0);
        add(b"tntkeybs", None, net_demo, BoomCheatAction::TntKeyXX(IT_BLUESKULL), 0);
        add(b"tntka", None, net_demo, BoomCheatAction::TntKa, 0);
        add(b"tntweap", None, net_demo, BoomCheatAction::TntWeap, 0);
        add(b"tntweap", None, net_demo, BoomCheatAction::TntWeapX, -1);
        add(b"tntammo", None, net_demo, BoomCheatAction::TntAmmo, 0);
        add(b"tntammo", None, net_demo, BoomCheatAction::TntAmmoX, -1);
        add(b"tnttran", None, BOOM_ALWAYS, BoomCheatAction::TntTran, 0);
        add(b"tntsmart", None, net_demo, BoomCheatAction::TntSmart, 0);
        add(b"tntpitch", None, BOOM_ALWAYS, BoomCheatAction::TntPitch, 0);
        add(b"tntran", None, BOOM_ALWAYS, BoomCheatAction::TntTran, 0);
        add(b"tntamo", None, net_demo, BoomCheatAction::TntAmmo, 0);
        add(b"tntamo", None, net_demo, BoomCheatAction::TntAmmoX, -1);
        add(b"tntfast", None, net_demo, BoomCheatAction::TntFast, 0);
        add(b"tntice", None, net_demo, BoomCheatAction::TntIce, 0);
        add(b"tntpush", None, net_demo, BoomCheatAction::TntPush, 0);
        Self {
            table,
            sr: 0,
            argbuf: [0; 8],
            arg_pos: 0,
            argsleft: 0,
            cht: 0,
        }
    }

    /// Build the Boom table and apply each active DeH `Cheat 0` replacement
    /// in load order, matching `deh_procCheat` (`D_DEH.C:2049-2070`). Boom
    /// matches against `cheat[].deh_cheat`; our parser emits canonical
    /// `deh_name` values from the same table, so the match is literal.
    pub fn from_deh(deh: &DehState) -> Self {
        let mut system = Self::new();
        for patch in &deh.cheat_patches {
            if !patch.applied {
                continue;
            }
            for entry in &mut system.table {
                if let Some(name) = entry.deh_name {
                    if name.eq_ignore_ascii_case(&patch.deh_name) {
                        entry.plaintext = patch.sequence.clone();
                        let (code, mask) = boom_code_mask(&entry.plaintext);
                        entry.code = code;
                        entry.mask = mask;
                    }
                }
            }
        }
        system
    }

    /// Feed one Doom key byte through Boom `M_FindCheats`.
    pub fn handle_key(
        &mut self,
        key: u8,
        ctx: &BoomCheatContext,
        world: &mut BoomCheatWorld<'_>,
    ) -> BoomCheatResponse {
        let mut effects = BoomCheatEffects::default();

        if self.argsleft != 0 {
            let lower = key.to_ascii_lowercase();
            if self.arg_pos < self.argbuf.len() {
                self.argbuf[self.arg_pos] = lower;
            }
            self.arg_pos += 1;
            self.argsleft -= 1;
            if self.argsleft == 0 {
                let action = self.table.get(self.cht).map(|e| e.action);
                if let Some(action) = action {
                    let len = self.arg_pos.min(self.argbuf.len());
                    let argbuf = self.argbuf;
                    Self::call_action(
                        action,
                        Some(&argbuf[..len]),
                        ctx,
                        world,
                        &mut effects,
                    );
                }
            }
            return BoomCheatResponse {
                eaten: true,
                effects,
            };
        }

        let lower = key.to_ascii_lowercase();
        let k = lower as i32 - b'a' as i32;
        if !(0..32).contains(&k) {
            self.sr = 0;
            return BoomCheatResponse::not_eaten();
        }
        self.sr = self.sr.wrapping_shl(5).wrapping_add(k as u64);

        let mut ret = false;
        let mut matched_before = false;
        let table_len = self.table.len();
        for i in 0..table_len {
            let (code, mask, when, args) = {
                let e = &self.table[i];
                (e.code, e.mask, e.when, e.args)
            };
            if (self.sr & mask) != code || !boom_when_allowed(when, ctx) {
                continue;
            }
            if args < 0 {
                self.cht = i;
                self.argbuf = [0; 8];
                self.arg_pos = 0;
                self.argsleft = -args;
                ret = true;
            } else if !matched_before {
                matched_before = true;
                ret = true;
                let action = self.table[i].action;
                Self::call_action(action, None, ctx, world, &mut effects);
            }
        }
        BoomCheatResponse {
            eaten: ret,
            effects,
        }
    }

    fn set_key(body: &mut PlayerBody, key: MessageKey) {
        body.message = Some(key);
    }

    fn set_literal(
        body: &mut PlayerBody,
        effects: &mut BoomCheatEffects,
        msg: impl Into<String>,
    ) {
        body.message = None;
        effects.hud_message = Some(msg.into());
    }

    fn call_action(
        action: BoomCheatAction,
        arg: Option<&[u8]>,
        ctx: &BoomCheatContext,
        world: &mut BoomCheatWorld<'_>,
        effects: &mut BoomCheatEffects,
    ) {
        let buf = arg.unwrap_or(&[]);
        match action {
            BoomCheatAction::Mus => {
                let b0 = buf.first().copied().unwrap_or(0);
                let b1 = buf.get(1).copied().unwrap_or(0);
                if !b0.is_ascii_digit() || !b1.is_ascii_digit() {
                    // Boom returns before touching `plyr->message` here.
                    return;
                }
                Self::set_key(world.body, MessageKey::CheatMusic);
                let idmusnum = if ctx.mode.is_commercial() {
                    let n = (b0 - b'0') as i32 * 10 + (b1 - b'0') as i32;
                    if n < 1 || n > 35 {
                        Self::set_key(world.body, MessageKey::CheatNoMusic);
                        return;
                    }
                    33 + n - 1 // mus_runnin + n - 1
                } else {
                    let off =
                        (b0 as i32 - b'1' as i32) * 9 + (b1 as i32 - b'1' as i32);
                    if b0 < b'1' || b1 < b'1' || off > 31 {
                        Self::set_key(world.body, MessageKey::CheatNoMusic);
                        return;
                    }
                    1 + off // mus_e1m1 + off
                };
                if let Some(id) = music_for_boom_idmusnum(idmusnum) {
                    world.level.boom.idmusnum = idmusnum;
                    effects.change_music = Some(id);
                } else {
                    Self::set_key(world.body, MessageKey::CheatNoMusic);
                }
            }
            BoomCheatAction::Choppers => {
                sim::give_choppers(world.body);
                Self::set_key(world.body, MessageKey::CheatChoppers);
            }
            BoomCheatAction::God => {
                let on = sim::toggle_god(world.body, &world.level.tables);
                Self::set_key(
                    world.body,
                    if on {
                        MessageKey::CheatGodOn
                    } else {
                        MessageKey::CheatGodOff
                    },
                );
            }
            BoomCheatAction::Fa => {
                sim::give_fa_boom(
                    world.body,
                    &world.level.tables,
                    ctx.mode.is_commercial(),
                    ctx.mode.is_shareware(),
                );
                Self::set_key(world.body, MessageKey::CheatAmmoNoKey);
            }
            BoomCheatAction::Kfa => {
                sim::give_kfa_boom(
                    world.body,
                    &world.level.tables,
                    ctx.mode.is_commercial(),
                    ctx.mode.is_shareware(),
                );
                Self::set_key(world.body, MessageKey::CheatAmmoKeys);
            }
            BoomCheatAction::NoClip => {
                let on = sim::toggle_noclip(world.body);
                Self::set_key(
                    world.body,
                    if on {
                        MessageKey::CheatNoClipOn
                    } else {
                        MessageKey::CheatNoClipOff
                    },
                );
            }
            BoomCheatAction::Power(power) => {
                sim::toggle_power_boom(world.body, &world.level.tables, power);
                Self::set_key(world.body, MessageKey::CheatBeholdX);
            }
            BoomCheatAction::Behold => {
                Self::set_key(world.body, MessageKey::CheatBehold);
            }
            BoomCheatAction::Clev => {
                let b0 = buf.first().copied().unwrap_or(0) as i32;
                let b1 = buf.get(1).copied().unwrap_or(0) as i32;
                let (epsd, map) = if ctx.mode.is_commercial() {
                    (1, (b0 - b'0' as i32) * 10 + (b1 - b'0' as i32))
                } else {
                    (b0 - b'0' as i32, b1 - b'0' as i32)
                };
                if epsd < 1 || map < 1 {
                    return;
                }
                let invalid = match ctx.mode {
                    BoomGameMode::Commercial => epsd > 1 || map > 32,
                    BoomGameMode::Retail => epsd > 4 || map > 9,
                    BoomGameMode::Registered => epsd > 3 || map > 9,
                    BoomGameMode::Shareware => epsd > 1 || map > 9,
                };
                if invalid {
                    return;
                }
                world.level.boom.idmusnum = -1;
                Self::set_key(world.body, MessageKey::CheatClev);
                effects.warp = Some(BoomCheatWarp {
                    skill: ctx.skill,
                    episode: epsd as u8,
                    map: map as u8,
                });
            }
            BoomCheatAction::MyPos => {
                let x = world.body.x.0 >> 16;
                let y = world.body.y.0 >> 16;
                let z = world.body.z.0 >> 16;
                let angle =
                    world.body.angle as f64 * (90.0 / 0x4000_0000u32 as f64);
                Self::set_literal(
                    world.body,
                    effects,
                    format!("Position ({},{},{})\tAngle {:.0}", x, y, z, angle),
                );
            }
            BoomCheatAction::Comp => {
                world.level.boom.compatibility = !world.level.boom.compatibility;
                let key = if world.level.boom.compatibility {
                    "STSTR_COMPON"
                } else {
                    "STSTR_COMPOFF"
                };
                let msg = world.deh.string_text(key);
                Self::set_literal(world.body, effects, msg);
            }
            BoomCheatAction::Massacre => {
                let count = sim::boom_massacre(world.level, world.body, world.rng);
                let plural = if count == 1 { "" } else { "s" };
                Self::set_literal(
                    world.body,
                    effects,
                    format!("{} Monster{} Killed", count, plural),
                );
            }
            BoomCheatAction::Ddt => {
                if ctx.automap_active {
                    effects.automap_ddt = true;
                }
            }
            BoomCheatAction::Hom => {
                world.level.boom.autodetect_hom = !world.level.boom.autodetect_hom;
                let msg = if world.level.boom.autodetect_hom {
                    "HOM Detection On"
                } else {
                    "HOM Detection Off"
                };
                Self::set_literal(world.body, effects, msg);
            }
            BoomCheatAction::TntKey => {
                Self::set_literal(world.body, effects, "Red, Yellow, Blue");
            }
            BoomCheatAction::TntKeyX => {
                Self::set_literal(world.body, effects, "Card, Skull");
            }
            BoomCheatAction::TntKeyXX(card) => {
                let added = sim::toggle_key_boom(world.body, card);
                Self::set_literal(
                    world.body,
                    effects,
                    if added { "Key Added" } else { "Key Removed" },
                );
            }
            BoomCheatAction::TntKa => {
                if sim::give_keys_boom(world.body) {
                    Self::set_literal(world.body, effects, "Keys Added");
                }
            }
            BoomCheatAction::TntWeap => {
                let msg = if ctx.mode.is_commercial() {
                    "Weapon number 1-9"
                } else {
                    "Weapon number 1-8"
                };
                Self::set_literal(world.body, effects, msg);
            }
            BoomCheatAction::TntWeapX => {
                let key = buf.first().copied().unwrap_or(0);
                let res = sim::toggle_weapon_boom(
                    world.body,
                    &world.level.tables,
                    key,
                    ctx.mode.is_commercial(),
                    ctx.mode.is_shareware(),
                );
                match res {
                    sim::BoomWeaponToggle::None => {}
                    sim::BoomWeaponToggle::StrengthToggled => {
                        Self::set_key(world.body, MessageKey::CheatBeholdX);
                    }
                    sim::BoomWeaponToggle::WeaponAdded => {
                        Self::set_literal(world.body, effects, "Weapon Added");
                    }
                    sim::BoomWeaponToggle::WeaponRemoved => {
                        Self::set_literal(world.body, effects, "Weapon Removed");
                    }
                }
            }
            BoomCheatAction::TntAmmo => {
                Self::set_literal(world.body, effects, "Ammo 1-4, Backpack");
            }
            BoomCheatAction::TntAmmoX => {
                let key = buf.first().copied().unwrap_or(0);
                let res = sim::toggle_ammo_boom(world.body, key);
                match res {
                    sim::BoomAmmoToggle::None => {}
                    sim::BoomAmmoToggle::BackpackAdded => {
                        Self::set_literal(world.body, effects, "Backpack Added");
                    }
                    sim::BoomAmmoToggle::BackpackRemoved => {
                        Self::set_literal(world.body, effects, "Backpack Removed");
                    }
                    sim::BoomAmmoToggle::AmmoAdded => {
                        Self::set_literal(world.body, effects, "Ammo Added");
                    }
                    sim::BoomAmmoToggle::AmmoRemoved => {
                        Self::set_literal(world.body, effects, "Ammo Removed");
                    }
                }
            }
            BoomCheatAction::TntTran => {
                world.level.boom.general_translucency =
                    !world.level.boom.general_translucency;
                let msg = if world.level.boom.general_translucency {
                    "Translucency enabled"
                } else {
                    "Translucency disabled"
                };
                Self::set_literal(world.body, effects, msg);
            }
            BoomCheatAction::TntSmart => {
                world.level.boom.options.monsters_remember =
                    !world.level.boom.options.monsters_remember;
                let msg = if world.level.boom.options.monsters_remember {
                    "Smart Monsters Enabled"
                } else {
                    "Smart Monsters Disabled"
                };
                Self::set_literal(world.body, effects, msg);
            }
            BoomCheatAction::TntPitch => {
                world.level.boom.pitched_sounds = !world.level.boom.pitched_sounds;
                let msg = if world.level.boom.pitched_sounds {
                    "Pitch Effects Enabled"
                } else {
                    "Pitch Effects Disabled"
                };
                Self::set_literal(world.body, effects, msg);
            }
            BoomCheatAction::TntFast => {
                world.level.boom.options.fastparm =
                    !world.level.boom.options.fastparm;
                let on = world.level.boom.options.fastparm;
                let msg = if on {
                    "Fast Monsters On"
                } else {
                    "Fast Monsters Off"
                };
                effects.fast_parms = Some(on);
                Self::set_literal(world.body, effects, msg);
            }
            BoomCheatAction::TntIce => {
                world.level.boom.options.variable_friction =
                    !world.level.boom.options.variable_friction;
                let msg = if world.level.boom.options.variable_friction {
                    "Variable Friction enabled"
                } else {
                    "Variable Friction disabled"
                };
                Self::set_literal(world.body, effects, msg);
            }
            BoomCheatAction::TntPush => {
                world.level.boom.options.allow_pushers =
                    !world.level.boom.options.allow_pushers;
                let msg = if world.level.boom.options.allow_pushers {
                    "Pushers enabled"
                } else {
                    "Pushers disabled"
                };
                Self::set_literal(world.body, effects, msg);
            }
        }
    }
}

impl Default for BoomCheatSystem {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doom_sim::fixed::Fixed;
    use doom_sim::weapons::WP_CHAINSAW;

    fn test_body() -> PlayerBody {
        PlayerBody::spawn(Fixed::ZERO, Fixed::ZERO, Fixed::ZERO, Fixed::from_int(128), 0)
    }

    fn ctx(mode: GameMode) -> CheatContext {
        CheatContext {
            mode,
            skill: 2,
            deathmatch: false,
            coop: false,
            netgame: false,
            menu_active: false,
            demo: false,
            nightmare: false,
        }
    }

    fn test_tables() -> GameTables {
        GameTables::vanilla()
    }

    fn feed(sys: &mut CheatSystem, text: &str, ctx: &CheatContext, body: &mut PlayerBody) {
        let tables = test_tables();
        for b in text.bytes() {
            let _ = sys.handle_key(b, ctx, body, &tables);
        }
    }

    #[test]
    fn scramble_table_matches_vanilla() {
        assert_eq!(SCRAMBLE_TABLE[0], 0);
        assert_eq!(SCRAMBLE_TABLE[1], 0x80);
        assert_eq!(SCRAMBLE_TABLE[2], 0x40);
        assert_eq!(SCRAMBLE_TABLE[4], 0x04);
        assert_eq!(SCRAMBLE_TABLE[8], 0x10);
        assert_eq!(SCRAMBLE_TABLE[16], 0x08);
        assert_eq!(SCRAMBLE_TABLE[32], 0x20);
        assert_eq!(SCRAMBLE_TABLE[64], 0x02);
        assert_eq!(SCRAMBLE_TABLE[128], 0x01);
        for i in 0..256usize {
            assert_eq!(SCRAMBLE_TABLE[i], scramble(i as u8));
        }
    }

    #[test]
    fn check_cheat_matches_sequence_and_resets_on_mismatch() {
        let mut seq = CheatSeq::new(&[0xb2, 0x26, 0x26, 0xaa, 0x26, 0xff]);
        for k in b"iddq" {
            assert!(!seq.check_cheat(*k));
        }
        assert!(seq.check_cheat(b'd'));
        // A fresh sequence requires a full match; a wrong key resets progress.
        assert!(!seq.check_cheat(b'i'));
        assert!(!seq.check_cheat(b'x'));
        for k in b"iddq" {
            assert!(!seq.check_cheat(*k));
        }
        assert!(seq.check_cheat(b'd'));
    }

    #[test]
    fn check_cheat_handles_argument_slots_and_end() {
        let mut seq = CheatSeq::new(&[0xb2, 0x26, 0xe2, 0x36, 0xa6, 0x6e, 1, 0, 0, 0xff]);
        for b in b"idclev" {
            assert!(!seq.check_cheat(*b));
        }
        assert!(!seq.check_cheat(b'1'));
        assert!(seq.check_cheat(b'2'));
        assert_eq!(seq.sequence(), &[0xb2, 0x26, 0xe2, 0x36, 0xa6, 0x6e, 1, b'1', b'2', 0xff]);

        // cht_GetParam copies arguments and clears them for repeat use.
        let param = seq.get_param();
        assert_eq!(param, vec![b'1', b'2', 0]);
        assert_eq!(seq.sequence(), &[0xb2, 0x26, 0xe2, 0x36, 0xa6, 0x6e, 1, 0, 0, 0xff]);
        for b in b"idclev" {
            assert!(!seq.check_cheat(*b));
        }
        assert!(!seq.check_cheat(b'3'));
        assert!(seq.check_cheat(b'4'));
        assert_eq!(seq.get_param(), vec![b'3', b'4', 0]);
    }

    #[test]
    fn encrypted_cheat_tables_match_vanilla_bytes() {
        let sys = CheatSystem::new();
        assert_eq!(sys.mus.sequence(), CHEAT_MUS_SEQ);
        assert_eq!(sys.choppers.sequence(), CHEAT_CHOPPERS_SEQ);
        assert_eq!(sys.god.sequence(), CHEAT_GOD_SEQ);
        assert_eq!(sys.ammo.sequence(), CHEAT_AMMO_SEQ);
        assert_eq!(sys.ammonokey.sequence(), CHEAT_AMMONOKEY_SEQ);
        assert_eq!(sys.noclip.sequence(), CHEAT_NOCLIP_SEQ);
        assert_eq!(sys.commercial_noclip.sequence(), CHEAT_COMMERCIAL_NOCLIP_SEQ);
        assert_eq!(sys.clev.sequence(), CHEAT_CLEV_SEQ);
        assert_eq!(sys.mypos.sequence(), CHEAT_MYPOS_SEQ);
        for i in 0..7 {
            assert_eq!(sys.powerup[i].sequence(), &CHEAT_POWERUP_SEQS[i]);
        }
        // Verify plaintext spellings decode through the Vanilla scramble table.
        let decode = |enc: &[u8]| -> String {
            enc.iter()
                .take_while(|&&b| b != 0xff && b != 1 && b != 0)
                .map(|&b| {
                    (0u8..=255)
                        .find(|&k| SCRAMBLE_TABLE[k as usize] == b)
                        .unwrap() as char
                })
                .collect()
        };
        assert_eq!(decode(CHEAT_MUS_SEQ), "idmus");
        assert_eq!(decode(CHEAT_CHOPPERS_SEQ), "idchoppers");
        assert_eq!(decode(CHEAT_GOD_SEQ), "iddqd");
        assert_eq!(decode(CHEAT_AMMO_SEQ), "idkfa");
        assert_eq!(decode(CHEAT_AMMONOKEY_SEQ), "idfa");
        assert_eq!(decode(CHEAT_NOCLIP_SEQ), "idspispopd");
        assert_eq!(decode(CHEAT_COMMERCIAL_NOCLIP_SEQ), "idclip");
        assert_eq!(decode(CHEAT_CLEV_SEQ), "idclev");
        assert_eq!(decode(CHEAT_MYPOS_SEQ), "idmypos");
        for i in 0..6 {
            let letter = ["v", "s", "i", "r", "a", "l"][i];
            assert_eq!(decode(&CHEAT_POWERUP_SEQS[i]), format!("idbehold{}", letter));
        }
        assert_eq!(decode(&CHEAT_POWERUP_SEQS[6]), "idbehold");
    }

    #[test]
    fn per_cheat_masks_exclude_modes() {
        assert!(cheat_mask(CheatKind::God) & NOT_DM != 0);
        assert!(cheat_mask(CheatKind::God) & NOT_COOP != 0);
        assert!(cheat_mask(CheatKind::God) & NOT_NET != 0);
        assert!(cheat_mask(CheatKind::God) & NOT_MENU != 0);
        assert!(cheat_mask(CheatKind::God) & NOT_DEMO != 0);
        assert!(cheat_mask(CheatKind::God) & NOT_NIGHTMARE != 0);
        assert_eq!(cheat_mask(CheatKind::Clev), CLEV_MASK);
        assert_eq!(cheat_mask(CheatKind::MyPos), STANDARD_CHEAT_MASK);
        assert_eq!(IDDT_MASK & NOT_DM, NOT_DM);
        assert_eq!(IDDT_MASK & NOT_DEMO, 0);
        // Cheat-sequence cheats and idclev are disabled in all modes, while
        // automap iddt is the demo-playback exception (Vanilla AM_Responder).
        assert_eq!(CLEV_MASK, ALL_CHEAT_EXCLUSIONS);
        assert_eq!(IDDT_MASK, ALL_CHEAT_EXCLUSIONS & !NOT_DEMO);
        assert_eq!(STANDARD_CHEAT_MASK, ALL_CHEAT_EXCLUSIONS);

        let mut body = test_body();
        let mut sys = CheatSystem::new();
        let dm = CheatContext {
            deathmatch: true,
            netgame: true,
            ..ctx(GameMode::Doom1)
        };
        feed(&mut sys, "iddqd", &dm, &mut body);
        assert_eq!(body.cheats & sim::CF_GODMODE, 0);
        let demo = CheatContext {
            demo: true,
            ..ctx(GameMode::Doom1)
        };
        assert!(demo.allows(IDDT_MASK));
        assert!(!demo.allows(STANDARD_CHEAT_MASK));
        assert!(!demo.allows(CLEV_MASK));
        feed(&mut sys, "idfa", &demo, &mut body);
        assert_eq!(body.armorpoints, 0);
        let nightmare = CheatContext {
            nightmare: true,
            skill: 4,
            ..ctx(GameMode::Doom1)
        };
        feed(&mut sys, "iddqd", &nightmare, &mut body);
        assert_eq!(body.cheats & sim::CF_GODMODE, 0);
        feed(&mut sys, "idfa", &nightmare, &mut body);
        assert_eq!(body.armorpoints, 0);
        // idclev is also part of the explicit network/nightmare exclusions.
        let tables = test_tables();
        let mut sys = CheatSystem::new();
        for b in b"idclev12" {
            let outcome = sys.handle_key(*b, &dm, &mut body, &tables);
            assert_eq!(outcome, None);
        }
        let mut sys = CheatSystem::new();
        for b in b"idclev12" {
            let outcome = sys.handle_key(*b, &nightmare, &mut body, &tables);
            assert_eq!(outcome, None);
        }
    }

    #[test]
    fn cheat_effects_mutate_player_body() {
        let mut body = test_body();
        let mut sys = CheatSystem::new();
        let c = ctx(GameMode::Doom1);

        body.health = 25;
        feed(&mut sys, "iddqd", &c, &mut body);
        assert_eq!(body.cheats & sim::CF_GODMODE, sim::CF_GODMODE);
        assert_eq!(body.health, 100);
        assert_eq!(body.message, Some(MessageKey::CheatGodOn));
        feed(&mut sys, "iddqd", &c, &mut body);
        assert_eq!(body.cheats & sim::CF_GODMODE, 0);
        assert_eq!(body.message, Some(MessageKey::CheatGodOff));

        feed(&mut sys, "idfa", &c, &mut body);
        assert_eq!(body.armorpoints, 200);
        assert_eq!(body.armortype, 2);
        assert!(body.weapons.owned.iter().all(|&o| o));
        assert_eq!(body.message, Some(MessageKey::CheatAmmoNoKey));

        feed(&mut sys, "idkfa", &c, &mut body);
        assert_eq!(body.cards, [true; 6]);
        assert_eq!(body.message, Some(MessageKey::CheatAmmoKeys));

        feed(&mut sys, "idclip", &c, &mut body);
        assert_eq!(body.cheats & sim::CF_NOCLIP, sim::CF_NOCLIP);
        assert_eq!(body.message, Some(MessageKey::CheatNoClipOn));
        feed(&mut sys, "idspispopd", &c, &mut body);
        assert_eq!(body.cheats & sim::CF_NOCLIP, 0);
        assert_eq!(body.message, Some(MessageKey::CheatNoClipOff));

        feed(&mut sys, "idbehold", &c, &mut body);
        assert_eq!(body.message, Some(MessageKey::CheatBehold));
        // A stray key clears the per-letter suffixes left waiting after `idbehold`.
        feed(&mut sys, "x", &c, &mut body);
        feed(&mut sys, "idbeholdv", &c, &mut body);
        assert_eq!(body.invulnerability_tics, sim::INVULNTICS);
        assert_eq!(body.message, Some(MessageKey::CheatBeholdX));
        feed(&mut sys, "idbeholdv", &c, &mut body);
        assert_eq!(body.invulnerability_tics, 1);

        feed(&mut sys, "idbeholds", &c, &mut body);
        assert_eq!(body.message, Some(MessageKey::CheatBeholdX));
        assert_eq!(body.strength_tics, 1);
        feed(&mut sys, "idbeholds", &c, &mut body);
        assert_eq!(body.strength_tics, 0);

        feed(&mut sys, "idchoppers", &c, &mut body);
        assert!(body.weapons.owned[WP_CHAINSAW]);
        assert_eq!(body.invulnerability_tics, 1);
        assert_eq!(body.message, Some(MessageKey::CheatChoppers));
    }

    #[test]
    fn mypos_returns_dynamic_message_without_static_message() {
        let mut body = test_body();
        body.angle = 0x4000_0000;
        body.x = Fixed(0x1234_5678);
        body.y = Fixed(-1);
        let mut sys = CheatSystem::new();
        let c = ctx(GameMode::Commercial);
        let tables = test_tables();
        let mut outcome = None;
        for b in b"idmypos" {
            outcome = sys.handle_key(*b, &c, &mut body, &tables);
        }
        assert_eq!(body.message, None);
        assert_eq!(
            outcome,
            Some(CheatOutcome::DynamicMessage(
                "ang=0x40000000;x,y=(0x12345678,0xffffffff)".to_string()
            ))
        );
    }

    #[test]
    fn idmus_selects_music_and_reports_invalid() {
        let mut body = test_body();
        let c = ctx(GameMode::Commercial);
        let tables = test_tables();
        let mut sys = CheatSystem::new();
        let mut outcome = None;
        for b in b"idmus03" {
            outcome = sys.handle_key(*b, &c, &mut body, &tables);
        }
        assert_eq!(outcome, Some(CheatOutcome::ChangeMusic { id: MusicId::Countd }));
        assert_eq!(body.message, Some(MessageKey::CheatMusic));

        let mut sys = CheatSystem::new();
        for b in b"idmus99" {
            outcome = sys.handle_key(*b, &c, &mut body, &tables);
        }
        assert_eq!(outcome, None);
        assert_eq!(body.message, Some(MessageKey::CheatNoMusic));

        let c1 = ctx(GameMode::Doom1);
        let mut sys = CheatSystem::new();
        for b in b"idmus21" {
            outcome = sys.handle_key(*b, &c1, &mut body, &tables);
        }
        assert_eq!(outcome, Some(CheatOutcome::ChangeMusic { id: MusicId::E2m1 }));
    }

    #[test]
    fn idclev_validates_parameters_and_reports_warp() {
        let mut body = test_body();
        let c1 = ctx(GameMode::Doom1);
        let tables = test_tables();
        let mut sys = CheatSystem::new();
        let mut outcome = None;
        for b in b"idclev23" {
            outcome = sys.handle_key(*b, &c1, &mut body, &tables);
        }
        assert_eq!(
            outcome,
            Some(CheatOutcome::Warp {
                skill: 2,
                episode: 2,
                map: 3
            })
        );
        assert_eq!(body.message, Some(MessageKey::CheatClev));

        let mut sys = CheatSystem::new();
        let mut outcome = None;
        for b in b"idclev59" {
            outcome = sys.handle_key(*b, &c1, &mut body, &tables);
        }
        assert_eq!(outcome, None);

        let cc = ctx(GameMode::Commercial);
        let mut sys = CheatSystem::new();
        for b in b"idclev32" {
            outcome = sys.handle_key(*b, &cc, &mut body, &tables);
        }
        assert_eq!(
            outcome,
            Some(CheatOutcome::Warp {
                skill: 2,
                episode: 1,
                map: 32
            })
        );
        let mut sys = CheatSystem::new();
        for b in b"idclev00" {
            outcome = sys.handle_key(*b, &cc, &mut body, &tables);
        }
        assert_eq!(outcome, None);
    }

    #[test]
    fn deh_cheat_plaintext_reencodes_with_parameter_slots_and_map_cheat() {
        use doom_sim::deh::{DehCheatPatch, DehSource, DehParserOptions};

        // Single target roundtrip.
        let encoded = encode_deh_cheat(b"mygod", 0);
        let mut seq = CheatSeq::new(&encoded);
        for b in b"mygo" {
            assert!(!seq.check_cheat(*b));
        }
        assert!(seq.check_cheat(b'd'));
        assert_eq!(encoded.last(), Some(&0xff));

        // Parameterized cheat: marker + two zero slots before terminator.
        let param = encode_deh_cheat(b"mymus", 2);
        assert_eq!(&param[param.len() - 4..], &[1, 0, 0, 0xff]);
        let mut seq = CheatSeq::new(&param);
        for b in b"mymu" {
            assert!(!seq.check_cheat(*b));
        }
        assert!(!seq.check_cheat(b's'));
        assert!(!seq.check_cheat(b'0'));
        assert!(seq.check_cheat(b'3'));
        assert_eq!(seq.get_param(), vec![b'0', b'3', 0]);

        // `Cheat 0` parsed patches drive from_deh; -nocheats leaves applied=false.
        let source = b"Patch File for DeHackEd v3.0\n\nCheat 0\nGod mode = mygod\nChange music = mymus\nPlayer Position = mypos\nMap cheat = ddtmap\n";
        let mut state = DehState::new();
        let mut tables = GameTables::vanilla();
        let mut options = DehParserOptions::default();
        options.apply_cheats = true;
        state.apply_source(
            &mut tables,
            DehSource::lump("TEST", source),
            None,
            &options,
        );
        let mut sys = CheatSystem::from_deh(&state);
        let ctx1 = ctx(GameMode::Doom1);
        let tables_v = GameTables::vanilla();
        let mut body = test_body();
        for b in b"mygod" {
            let _ = sys.handle_key(*b, &ctx1, &mut body, &tables_v);
        }
        assert_ne!(body.cheats & sim::CF_GODMODE, 0);
        // Vanilla `iddqd` no longer matches after replacement.
        let mut body2 = test_body();
        let mut sys = CheatSystem::from_deh(&state);
        for b in b"iddqd" {
            let _ = sys.handle_key(*b, &ctx1, &mut body2, &tables_v);
        }
        assert_eq!(body2.cheats & sim::CF_GODMODE, 0);

        // Vanilla/Chocolate `Player Position` renames the already-implemented
        // `idmypos` sequence instead of emitting an unknown-cheat warning.
        let mut body3 = test_body();
        let mut sys = CheatSystem::from_deh(&state);
        let mut mypos_outcome = None;
        for b in b"mypos" {
            mypos_outcome = sys.handle_key(*b, &ctx1, &mut body3, &tables_v);
        }
        assert!(matches!(
            mypos_outcome,
            Some(CheatOutcome::DynamicMessage(_))
        ));
        assert!(body3.message.is_none());

        let mut map_seq = CheatSeq::new(&map_cheat_sequence(&state));
        for b in b"ddtma" {
            assert!(!map_seq.check_cheat(*b));
        }
        assert!(map_seq.check_cheat(b'p'));

        // `-nocheats` records patches as not applied, leaving vanilla sequences.
        let mut state = DehState::new();
        let mut tables = GameTables::vanilla();
        options.apply_cheats = false;
        state.apply_source(
            &mut tables,
            DehSource::lump("TEST", source),
            None,
            &options,
        );
        assert!(state.cheat_patches.iter().all(|p| !p.applied));
        let mut sys = CheatSystem::from_deh(&state);
        let mut body = test_body();
        for b in b"iddqd" {
            let _ = sys.handle_key(*b, &ctx1, &mut body, &tables_v);
        }
        assert_ne!(body.cheats & sim::CF_GODMODE, 0);
        assert_eq!(map_cheat_sequence(&state), crate::cheats::CHEAT_AMAP_SEQ);
        // Ensure construct type is still referenced in tests.
        let _ = DehCheatPatch {
            target: DehCheatTarget::God,
            deh_name: "God mode".to_string(),
            sequence: b"x".to_vec(),
            applied: false,
        };
    }

    // -----------------------------------------------------------------------
    // Boom v2.02 table-driven cheats (`boom202/M_CHEAT.C`).
    // -----------------------------------------------------------------------

    use doom_sim::deh::{DehParserOptions, DehSource};
    use doom_sim::info::MobjType;
    use doom_sim::mobj::{spawn_mobj, ONFLOORZ};
    use doom_sim::weapons::{
        AM_CELL, AM_CLIP, AM_MISL, WP_BFG, WP_FIST, WP_PISTOL, WP_PLASMA, WP_SHOTGUN,
        WP_SUPERSHOTGUN,
    };

    fn boom_ctx(mode: BoomGameMode) -> BoomCheatContext {
        BoomCheatContext {
            mode,
            skill: 2,
            deathmatch: false,
            netgame: false,
            menu_active: false,
            demo: false,
            automap_active: false,
            deh_parm: false,
        }
    }

    fn boom_test_level() -> Level {
        use doom_wad::map::{MapLinedef, MapLumps, MapSector, MapSidedef, MapVertex, NO_INDEX};

        let side = MapSidedef {
            texture_offset: 0,
            row_offset: 0,
            top_texture: [0; 8],
            bottom_texture: [0; 8],
            mid_texture: [0; 8],
            sector: 0,
        };
        let line = |v1, v2| MapLinedef {
            v1,
            v2,
            flags: 0,
            special: 0,
            tag: 0,
            sidenum: [0, NO_INDEX],
        };
        // Minimal valid 1x1 blockmap header: org (0,0), width 1, height 1.
        let mut blockmap = vec![0u8; 8];
        blockmap[4..6].copy_from_slice(&1i16.to_le_bytes());
        blockmap[6..8].copy_from_slice(&1i16.to_le_bytes());
        let vertexes = vec![
            MapVertex::from_map_units(-128, -128),
            MapVertex::from_map_units(128, -128),
            MapVertex::from_map_units(128, 128),
            MapVertex::from_map_units(-128, 128),
        ];
        let lumps = MapLumps {
            things: vec![],
            linedefs: vec![line(0, 1), line(1, 2), line(2, 3), line(3, 0)],
            sidedefs: vec![side],
            blockmap_vertexes: vertexes.clone(),
            vertexes,
            segs: vec![],
            subsectors: vec![],
            nodes: vec![],
            sectors: vec![MapSector {
                floor_height: 0,
                ceiling_height: 128,
                floor_pic: [0; 8],
                ceiling_pic: [0; 8],
                light_level: 255,
                special: 0,
                tag: 0,
            }],
            reject: vec![],
            blockmap,
        };
        Level::from_map_lumps(&lumps).expect("minimal Boom cheat test level")
    }

    fn boom_feed(
        sys: &mut BoomCheatSystem,
        text: &[u8],
        ctx: &BoomCheatContext,
        body: &mut PlayerBody,
        level: &mut Level,
        rng: &mut DoomRng,
        deh: &DehState,
    ) -> BoomCheatResponse {
        let mut world = BoomCheatWorld {
            body,
            level,
            rng,
            deh,
        };
        let mut last = BoomCheatResponse::default();
        for &b in text {
            last = sys.handle_key(b, ctx, &mut world);
        }
        last
    }

    fn boom_key(
        sys: &mut BoomCheatSystem,
        key: u8,
        ctx: &BoomCheatContext,
        body: &mut PlayerBody,
        level: &mut Level,
        rng: &mut DoomRng,
        deh: &DehState,
    ) -> BoomCheatResponse {
        let mut world = BoomCheatWorld {
            body,
            level,
            rng,
            deh,
        };
        sys.handle_key(key, ctx, &mut world)
    }

    #[test]
    fn boom_cheat_table_matches_boom_v202() {
        let sys = BoomCheatSystem::new();
        assert_eq!(sys.table.len(), 44);
        assert_eq!(sys.table[0].plaintext, b"idmus".to_vec());
        assert_eq!(sys.table[0].deh_name, Some("Change music"));
        assert_eq!(sys.table[0].when, BOOM_ALWAYS);
        assert_eq!(sys.table[0].args, -2);
        assert!(sys.table.iter().all(|e| e.plaintext.as_slice() != b"idk"));
        assert_eq!(
            sys.table.iter().filter(|e| e.deh_name.is_some()).count(),
            17
        );

        let idx = |p: &[u8]| {
            sys.table
                .iter()
                .position(|e| e.plaintext.as_slice() == p)
                .unwrap_or_else(|| panic!("missing cheat {:?}", String::from_utf8_lossy(p)))
        };
        let clev = &sys.table[idx(b"idclev")];
        assert_eq!(clev.deh_name, Some("Level Warp"));
        assert_eq!(clev.when, BOOM_NOT_NET | BOOM_NOT_DEMO | BOOM_NOT_MENU);
        assert_eq!(clev.args, -2);
        let ddt = &sys.table[idx(b"iddt")];
        assert_eq!(ddt.deh_name, Some("Map cheat"));
        assert_eq!(ddt.when, BOOM_NOT_DM | BOOM_NOT_DEMO);
        for p in [b"idmus".as_slice(), b"tnttran", b"tntran", b"tntpitch"] {
            assert_eq!(sys.table[idx(p)].when, BOOM_ALWAYS);
        }
        for p in [b"tntcomp".as_slice(), b"tntem", b"tnthom", b"tntfast", b"tntice", b"tntpush"] {
            let e = &sys.table[idx(p)];
            assert_eq!(e.deh_name, None);
            assert_eq!(e.when, BOOM_NOT_NET | BOOM_NOT_DEMO);
        }

        let dup = |p: &[u8]| -> Vec<&BoomCheatEntry> {
            sys.table
                .iter()
                .filter(|e| e.plaintext.as_slice() == p)
                .collect()
        };
        let tw = dup(b"tntweap");
        assert_eq!(tw.len(), 2);
        assert_eq!((tw[0].args, tw[1].args), (0, -1));
        let ta = dup(b"tntammo");
        assert_eq!(ta.len(), 2);
        assert_eq!((ta[0].args, ta[1].args), (0, -1));
        let tam = dup(b"tntamo");
        assert_eq!(tam.len(), 2);
        assert_eq!((tam[0].args, tam[1].args), (0, -1));
    }

    #[test]
    fn boom_game_mode_detect_reads_stack_maps() {
        let mut stack = WadStack::new();
        assert_eq!(
            BoomGameMode::detect(&stack, GameMode::Doom1),
            BoomGameMode::Shareware
        );
        stack.add_single_lump("E2M1", Vec::new());
        assert_eq!(
            BoomGameMode::detect(&stack, GameMode::Doom1),
            BoomGameMode::Registered
        );
        stack.add_single_lump("E4M1", Vec::new());
        assert_eq!(
            BoomGameMode::detect(&stack, GameMode::Doom1),
            BoomGameMode::Retail
        );
        assert_eq!(
            BoomGameMode::detect(&stack, GameMode::Commercial),
            BoomGameMode::Commercial
        );
        assert!(BoomGameMode::Shareware.is_shareware());
        assert!(!BoomGameMode::Retail.is_shareware());
        assert!(BoomGameMode::Commercial.is_commercial());
    }

    #[test]
    fn boom_cheat_parser_captures_arguments_and_rejects_non_alpha() {
        let mut body = test_body();
        let mut level = boom_test_level();
        let mut rng = DoomRng::new();
        let deh = DehState::new();
        let c = boom_ctx(BoomGameMode::Commercial);
        let mut sys = BoomCheatSystem::new();

        for b in b"idmu" {
            assert!(!boom_key(&mut sys, *b, &c, &mut body, &mut level, &mut rng, &deh).eaten);
        }
        assert!(boom_key(&mut sys, b's', &c, &mut body, &mut level, &mut rng, &deh).eaten);
        assert_eq!(sys.argsleft, 2);
        let r = boom_key(&mut sys, b'0', &c, &mut body, &mut level, &mut rng, &deh);
        assert!(r.eaten);
        assert_eq!(level.boom.idmusnum, -1);
        let r = boom_key(&mut sys, b'3', &c, &mut body, &mut level, &mut rng, &deh);
        assert!(r.eaten);
        assert_eq!(level.boom.idmusnum, 35);
        assert_eq!(r.effects.change_music, Some(MusicId::Countd));
        assert_eq!(sys.argsleft, 0);
        // Once arguments are consumed the next key is ordinary input again.
        assert!(!boom_key(&mut sys, b'x', &c, &mut body, &mut level, &mut rng, &deh).eaten);

        // A non-alpha key resets the shift register (so digits break sequences).
        for b in b"iddq" {
            assert!(!boom_key(&mut sys, *b, &c, &mut body, &mut level, &mut rng, &deh).eaten);
        }
        assert!(!boom_key(&mut sys, b'0', &c, &mut body, &mut level, &mut rng, &deh).eaten);
        for b in b"dqd" {
            assert!(!boom_key(&mut sys, *b, &c, &mut body, &mut level, &mut rng, &deh).eaten);
        }
        assert_eq!(body.cheats & sim::CF_GODMODE, 0);

        // Uppercase input is folded to lowercase before matching.
        let r = boom_feed(&mut sys, b"IDFA", &c, &mut body, &mut level, &mut rng, &deh);
        assert!(r.eaten);
        assert_eq!(body.message, Some(MessageKey::CheatAmmoNoKey));
    }

    #[test]
    fn boom_cheat_duplicate_entries_show_help_and_take_argument() {
        let mut body = test_body();
        let mut level = boom_test_level();
        let mut rng = DoomRng::new();
        let deh = DehState::new();
        let c = boom_ctx(BoomGameMode::Commercial);
        let mut sys = BoomCheatSystem::new();

        // `tntweap` matches the no-arg help entry first and the -1 arg entry
        // second; both fire in the same key, leaving one pending argument key.
        let r = boom_feed(&mut sys, b"tntweap", &c, &mut body, &mut level, &mut rng, &deh);
        assert!(r.eaten);
        assert_eq!(r.effects.hud_message.as_deref(), Some("Weapon number 1-9"));
        assert_eq!(sys.argsleft, 1);
        let r = boom_key(&mut sys, b'9', &c, &mut body, &mut level, &mut rng, &deh);
        assert!(r.eaten);
        assert_eq!(r.effects.hud_message.as_deref(), Some("Weapon Added"));
        assert!(body.weapons.owned[WP_SUPERSHOTGUN]);
        assert_eq!(sys.argsleft, 0);

        // `tntamo` has the same duplicate helper pattern; args are lowercased.
        let r = boom_feed(&mut sys, b"tntamo", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(
            r.effects.hud_message.as_deref(),
            Some("Ammo 1-4, Backpack")
        );
        assert_eq!(sys.argsleft, 1);
        let before = body.weapons.max_ammo[AM_CLIP];
        let r = boom_key(&mut sys, b'B', &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(r.effects.hud_message.as_deref(), Some("Backpack Added"));
        assert_eq!(body.weapons.max_ammo[AM_CLIP], before * 2);
        assert!(body.weapons.backpack);

        // The duplicate `tntammo` entries also set the help message + arg.
        let r = boom_feed(&mut sys, b"tntammo", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(
            r.effects.hud_message.as_deref(),
            Some("Ammo 1-4, Backpack")
        );
        assert_eq!(sys.argsleft, 1);
    }

    #[test]
    fn boom_cheat_masks_match_boom_table() {
        let mut body = test_body();
        let mut level = boom_test_level();
        let mut rng = DoomRng::new();
        let deh = DehState::new();
        let base = boom_ctx(BoomGameMode::Commercial);

        // iddqd is blocked in deathmatch, co-op, and demo; allowed in menus.
        for ctx in [
            BoomCheatContext {
                deathmatch: true,
                netgame: true,
                ..base
            },
            BoomCheatContext {
                netgame: true,
                ..base
            },
            BoomCheatContext {
                demo: true,
                ..base
            },
        ] {
            let mut sys = BoomCheatSystem::new();
            let r = boom_feed(&mut sys, b"iddqd", &ctx, &mut body, &mut level, &mut rng, &deh);
            assert!(!r.eaten);
            assert_eq!(body.cheats & sim::CF_GODMODE, 0);
        }
        {
            let mut sys = BoomCheatSystem::new();
            let menu = BoomCheatContext {
                menu_active: true,
                ..base
            };
            assert!(boom_feed(&mut sys, b"iddqd", &menu, &mut body, &mut level, &mut rng, &deh).eaten);
            assert_eq!(body.cheats & sim::CF_GODMODE, sim::CF_GODMODE);
        }

        // iddt is not_dm + not_demo, but allowed in co-op.
        let mut sys = BoomCheatSystem::new();
        let amap = BoomCheatContext {
            automap_active: true,
            ..base
        };
        let r = boom_feed(&mut sys, b"iddt", &amap, &mut body, &mut level, &mut rng, &deh);
        assert!(r.effects.automap_ddt);
        let mut sys = BoomCheatSystem::new();
        let coop_amap = BoomCheatContext {
            netgame: true,
            automap_active: true,
            ..base
        };
        assert!(
            boom_feed(&mut sys, b"iddt", &coop_amap, &mut body, &mut level, &mut rng, &deh)
                .effects
                .automap_ddt
        );
        let mut sys = BoomCheatSystem::new();
        let dm_amap = BoomCheatContext {
            deathmatch: true,
            netgame: true,
            automap_active: true,
            ..base
        };
        assert!(!boom_feed(&mut sys, b"iddt", &dm_amap, &mut body, &mut level, &mut rng, &deh).eaten);
        let mut sys = BoomCheatSystem::new();
        let demo_amap = BoomCheatContext {
            demo: true,
            automap_active: true,
            ..base
        };
        assert!(!boom_feed(&mut sys, b"iddt", &demo_amap, &mut body, &mut level, &mut rng, &deh).eaten);

        // idclev has the extra not_menu bit; other cheats remain usable in menu.
        let mut sys = BoomCheatSystem::new();
        let menu = BoomCheatContext {
            menu_active: true,
            ..base
        };
        body.message = None;
        let r = boom_feed(&mut sys, b"idclev12", &menu, &mut body, &mut level, &mut rng, &deh);
        assert!(!r.eaten);
        assert!(r.effects.warp.is_none());
        assert!(body.message.is_none());

        // Always-masked cheats work even in the most restrictive context.
        let restricted = BoomCheatContext {
            deathmatch: true,
            netgame: true,
            menu_active: true,
            demo: true,
            deh_parm: true,
            ..base
        };
        let mut sys = BoomCheatSystem::new();
        let r = boom_feed(&mut sys, b"idmus03", &restricted, &mut body, &mut level, &mut rng, &deh);
        assert!(r.eaten);
        assert_eq!(r.effects.change_music, Some(MusicId::Countd));
        let mut sys = BoomCheatSystem::new();
        assert!(
            boom_feed(&mut sys, b"tnttran", &restricted, &mut body, &mut level, &mut rng, &deh)
                .effects
                .hud_message
                .is_some()
        );
        let mut sys = BoomCheatSystem::new();
        assert!(boom_feed(&mut sys, b"tntpitch", &restricted, &mut body, &mut level, &mut rng, &deh).eaten);

        // Boom's table has no `not_deh` entries; -deh does not disable them.
        let deh_ctx = BoomCheatContext {
            deh_parm: true,
            ..base
        };
        let mut sys = BoomCheatSystem::new();
        assert!(boom_feed(&mut sys, b"tnttran", &deh_ctx, &mut body, &mut level, &mut rng, &deh).eaten);
    }

    #[test]
    fn boom_cheat_basic_handlers_and_messages() {
        let mut body = test_body();
        let mut level = boom_test_level();
        let mut rng = DoomRng::new();
        let deh = DehState::new();
        let c = boom_ctx(BoomGameMode::Commercial);

        level.tables.misc.god_health = 150;
        let r = boom_feed(&mut BoomCheatSystem::new(), b"iddqd", &c, &mut body, &mut level, &mut rng, &deh);
        assert!(r.eaten);
        assert_eq!(body.cheats & sim::CF_GODMODE, sim::CF_GODMODE);
        assert_eq!(body.health, 150);
        assert_eq!(body.mobj_health, 150);
        assert_eq!(body.message, Some(MessageKey::CheatGodOn));
        let r = boom_feed(&mut BoomCheatSystem::new(), b"iddqd", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(r.eaten, true);
        assert_eq!(body.cheats & sim::CF_GODMODE, 0);
        assert_eq!(body.message, Some(MessageKey::CheatGodOff));

        boom_feed(&mut BoomCheatSystem::new(), b"idclip", &c, &mut body, &mut level, &mut rng, &deh);
        assert_ne!(body.cheats & sim::CF_NOCLIP, 0);
        assert_eq!(body.message, Some(MessageKey::CheatNoClipOn));
        boom_feed(&mut BoomCheatSystem::new(), b"idspispopd", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(body.cheats & sim::CF_NOCLIP, 0);
        assert_eq!(body.message, Some(MessageKey::CheatNoClipOff));

        body.invulnerability_tics = 0;
        boom_feed(&mut BoomCheatSystem::new(), b"idchoppers", &c, &mut body, &mut level, &mut rng, &deh);
        assert!(body.weapons.owned[WP_CHAINSAW]);
        assert_eq!(body.invulnerability_tics, 1);
        assert_eq!(body.message, Some(MessageKey::CheatChoppers));

        body.invulnerability_tics = 0;
        boom_feed(&mut BoomCheatSystem::new(), b"idbehold", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(body.message, Some(MessageKey::CheatBehold));
        boom_feed(&mut BoomCheatSystem::new(), b"idbeholdv", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(body.invulnerability_tics, -1);
        assert_eq!(body.message, Some(MessageKey::CheatBeholdX));
        boom_feed(&mut BoomCheatSystem::new(), b"idbeholdv", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(body.invulnerability_tics, 1);

        // Boom `cheat_pw` special cases strength and allmap. Strength calls
        // `P_GiveBody(100)`, which clamps at `maxhealth` (20 + 100 -> 100).
        body.health = 20;
        body.mobj_health = 20;
        body.strength_tics = 0;
        boom_feed(&mut BoomCheatSystem::new(), b"idbeholds", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(body.health, 100);
        assert_eq!(body.mobj_health, 100);
        assert_eq!(body.strength_tics, 1);
        assert_eq!(body.message, Some(MessageKey::CheatBeholdX));
        boom_feed(&mut BoomCheatSystem::new(), b"idbeholds", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(body.strength_tics, 0);

        body.allmap_tics = 0;
        boom_feed(&mut BoomCheatSystem::new(), b"idbeholda", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(body.allmap_tics, -1);
        boom_feed(&mut BoomCheatSystem::new(), b"idbeholda", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(body.allmap_tics, 0);

        boom_feed(&mut BoomCheatSystem::new(), b"idbeholdi", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(body.invisibility_tics, -1);
        boom_feed(&mut BoomCheatSystem::new(), b"idbeholdr", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(body.ironfeet_tics, -1);
        boom_feed(&mut BoomCheatSystem::new(), b"idbeholdl", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(body.infrared_tics, -1);
    }

    #[test]
    fn boom_cheat_fa_and_kfa_respect_gamemode_and_deh_values() {
        // Commercial idfa uses DeH idfa armor values and doubles max ammo.
        let mut body = test_body();
        let mut level = boom_test_level();
        level.tables.misc.idfa_armor = 150;
        level.tables.misc.idfa_armor_class = 1;
        let mut rng = DoomRng::new();
        let deh = DehState::new();
        let c = boom_ctx(BoomGameMode::Commercial);
        {
            let r = boom_feed(&mut BoomCheatSystem::new(), b"idfa", &c, &mut body, &mut level, &mut rng, &deh);
            assert!(r.eaten);
        }
        assert_eq!(body.armorpoints, 150);
        assert_eq!(body.armortype, 1);
        assert!(body.weapons.backpack);
        assert!(body.weapons.owned.iter().all(|&o| o));
        assert_eq!(body.weapons.max_ammo, [400, 100, 600, 100]);
        assert_eq!(body.weapons.ammo, body.weapons.max_ammo);
        assert_eq!(body.cards, [false; 6]);
        assert_eq!(body.message, Some(MessageKey::CheatAmmoNoKey));

        // Shareware omits plasma/BFG/SSG and leaves cell ammo untouched.
        let mut body = test_body();
        body.weapons.owned = [false; 9];
        body.weapons.ammo[AM_CELL] = 5;
        let mut level = boom_test_level();
        let c_share = boom_ctx(BoomGameMode::Shareware);
        {
            boom_feed(&mut BoomCheatSystem::new(), b"idfa", &c_share, &mut body, &mut level, &mut rng, &deh);
        }
        assert!(!body.weapons.owned[WP_PLASMA]);
        assert!(!body.weapons.owned[WP_BFG]);
        assert!(!body.weapons.owned[WP_SUPERSHOTGUN]);
        assert!(body.weapons.owned[WP_SHOTGUN]);
        assert_eq!(body.weapons.ammo[AM_CELL], 5);
        assert_eq!(body.weapons.ammo[AM_CLIP], body.weapons.max_ammo[AM_CLIP]);

        // Registered (non-shareware, non-commercial) gets plasma/BFG, not SSG.
        let mut body = test_body();
        let mut level = boom_test_level();
        let c_reg = boom_ctx(BoomGameMode::Registered);
        {
            boom_feed(&mut BoomCheatSystem::new(), b"idfa", &c_reg, &mut body, &mut level, &mut rng, &deh);
        }
        assert!(body.weapons.owned[WP_PLASMA]);
        assert!(body.weapons.owned[WP_BFG]);
        assert!(!body.weapons.owned[WP_SUPERSHOTGUN]);

        // idkfa also grants cards; message matches Boom STSTR_KFAADDED.
        let mut body = test_body();
        let mut level = boom_test_level();
        level.tables.misc.idfa_armor = 175;
        {
            boom_feed(&mut BoomCheatSystem::new(), b"idkfa", &c, &mut body, &mut level, &mut rng, &deh);
        }
        assert_eq!(body.cards, [true; 6]);
        assert_eq!(body.armorpoints, 175);
        assert_eq!(body.message, Some(MessageKey::CheatAmmoKeys));
    }

    #[test]
    fn boom_cheat_mypos_formats_position_and_angle() {
        let mut body = test_body();
        body.x = Fixed(0x1234_5678);
        body.y = Fixed(-1);
        body.z = Fixed(0);
        body.angle = 0x4000_0000;
        let mut level = boom_test_level();
        let mut rng = DoomRng::new();
        let deh = DehState::new();
        let c = boom_ctx(BoomGameMode::Commercial);
        let r = boom_feed(&mut BoomCheatSystem::new(), b"idmypos", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(
            r.effects.hud_message.as_deref(),
            Some("Position (4660,-1,0)\tAngle 90")
        );
        assert!(body.message.is_none());
    }

    #[test]
    fn boom_cheat_idmus_and_idclev_rules() {
        let mut body = test_body();
        let mut level = boom_test_level();
        let mut rng = DoomRng::new();
        let deh = DehState::new();
        let c = boom_ctx(BoomGameMode::Commercial);

        let r = boom_feed(&mut BoomCheatSystem::new(), b"idmus03", &c, &mut body, &mut level, &mut rng, &deh);
        assert!(r.eaten);
        assert_eq!(r.effects.change_music, Some(MusicId::Countd));
        assert_eq!(level.boom.idmusnum, 35);
        assert_eq!(body.message, Some(MessageKey::CheatMusic));

        level.boom.idmusnum = 35;
        body.message = None;
        let r = boom_feed(&mut BoomCheatSystem::new(), b"idmus00", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(r.effects.change_music, None);
        assert_eq!(level.boom.idmusnum, 35);
        assert_eq!(body.message, Some(MessageKey::CheatNoMusic));
        let r = boom_feed(&mut BoomCheatSystem::new(), b"idmus99", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(r.effects.change_music, None);
        assert_eq!(body.message, Some(MessageKey::CheatNoMusic));

        // Non-digit args return before touching message or idmusnum.
        body.message = None;
        boom_feed(&mut BoomCheatSystem::new(), b"idmusab", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(body.message, None);

        // Doom 1 music indexing + invalid selection.
        let mut body = test_body();
        let mut level = boom_test_level();
        let d1 = boom_ctx(BoomGameMode::Retail);
        {
            let r = boom_feed(&mut BoomCheatSystem::new(), b"idmus21", &d1, &mut body, &mut level, &mut rng, &deh);
            assert_eq!(r.effects.change_music, Some(MusicId::E2m1));
            assert_eq!(level.boom.idmusnum, 10);
            level.boom.idmusnum = 10;
            let r = boom_feed(&mut BoomCheatSystem::new(), b"idmus46", &d1, &mut body, &mut level, &mut rng, &deh);
            assert_eq!(r.effects.change_music, None);
            assert_eq!(level.boom.idmusnum, 10);
            assert_eq!(body.message, Some(MessageKey::CheatNoMusic));
        }

        // idclev resets idmusnum, validates mode ranges, preserves skill.
        let mut body = test_body();
        let mut level = boom_test_level();
        level.boom.idmusnum = 35;
        {
            let r = boom_feed(&mut BoomCheatSystem::new(), b"idclev12", &c, &mut body, &mut level, &mut rng, &deh);
            assert_eq!(
                r.effects.warp,
                Some(BoomCheatWarp {
                    skill: 2,
                    episode: 1,
                    map: 12
                })
            );
            assert_eq!(level.boom.idmusnum, -1);
            assert_eq!(body.message, Some(MessageKey::CheatClev));
            let r = boom_feed(&mut BoomCheatSystem::new(), b"idclev33", &c, &mut body, &mut level, &mut rng, &deh);
            assert!(r.effects.warp.is_none());
            let r = boom_feed(&mut BoomCheatSystem::new(), b"idclev00", &c, &mut body, &mut level, &mut rng, &deh);
            assert!(r.effects.warp.is_none());
        }

        let checks: [(BoomGameMode, &[u8], bool); 4] = [
            (BoomGameMode::Retail, b"idclev50", false),
            (BoomGameMode::Retail, b"idclev44", true),
            (BoomGameMode::Shareware, b"idclev12", true),
            (BoomGameMode::Shareware, b"idclev21", false),
        ];
        for (mode, seq, valid) in checks {
            let mut body = test_body();
            let mut level = boom_test_level();
            let ctx = boom_ctx(mode);
            let r = boom_feed(&mut BoomCheatSystem::new(), seq, &ctx, &mut body, &mut level, &mut rng, &deh);
            assert_eq!(r.effects.warp.is_some(), valid, "{:?}", seq);
        }
    }

    #[test]
    fn boom_cheat_toggles_and_deh_strings() {
        let mut body = test_body();
        let mut level = boom_test_level();
        let mut rng = DoomRng::new();
        let deh = DehState::new();
        let c = boom_ctx(BoomGameMode::Commercial);

        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntcomp", &c, &mut body, &mut level, &mut rng, &deh);
        assert!(level.boom.compatibility);
        assert_eq!(
            r.effects.hud_message.as_deref(),
            Some("Compatibility Mode On")
        );
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntcomp", &c, &mut body, &mut level, &mut rng, &deh);
        assert!(!level.boom.compatibility);
        assert_eq!(
            r.effects.hud_message.as_deref(),
            Some("Compatibility Mode Off")
        );

        let r = boom_feed(&mut BoomCheatSystem::new(), b"tnthom", &c, &mut body, &mut level, &mut rng, &deh);
        assert!(level.boom.autodetect_hom);
        assert_eq!(r.effects.hud_message.as_deref(), Some("HOM Detection On"));
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tnthom", &c, &mut body, &mut level, &mut rng, &deh);
        assert!(!level.boom.autodetect_hom);
        assert_eq!(r.effects.hud_message.as_deref(), Some("HOM Detection Off"));

        level.boom.general_translucency = false;
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tnttran", &c, &mut body, &mut level, &mut rng, &deh);
        assert!(level.boom.general_translucency);
        assert_eq!(
            r.effects.hud_message.as_deref(),
            Some("Translucency enabled")
        );
        // `tntran` is the Boom alias for the same toggle.
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntran", &c, &mut body, &mut level, &mut rng, &deh);
        assert!(!level.boom.general_translucency);
        assert_eq!(
            r.effects.hud_message.as_deref(),
            Some("Translucency disabled")
        );

        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntpitch", &c, &mut body, &mut level, &mut rng, &deh);
        assert!(level.boom.pitched_sounds);
        assert_eq!(
            r.effects.hud_message.as_deref(),
            Some("Pitch Effects Enabled")
        );
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntpitch", &c, &mut body, &mut level, &mut rng, &deh);
        assert!(!level.boom.pitched_sounds);
        assert_eq!(
            r.effects.hud_message.as_deref(),
            Some("Pitch Effects Disabled")
        );

        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntsmart", &c, &mut body, &mut level, &mut rng, &deh);
        assert!(!level.boom.options.monsters_remember);
        assert_eq!(
            r.effects.hud_message.as_deref(),
            Some("Smart Monsters Disabled")
        );
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntsmart", &c, &mut body, &mut level, &mut rng, &deh);
        assert!(level.boom.options.monsters_remember);
        assert_eq!(
            r.effects.hud_message.as_deref(),
            Some("Smart Monsters Enabled")
        );

        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntice", &c, &mut body, &mut level, &mut rng, &deh);
        assert!(!level.boom.options.variable_friction);
        assert_eq!(
            r.effects.hud_message.as_deref(),
            Some("Variable Friction disabled")
        );
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntice", &c, &mut body, &mut level, &mut rng, &deh);
        assert!(level.boom.options.variable_friction);
        assert_eq!(
            r.effects.hud_message.as_deref(),
            Some("Variable Friction enabled")
        );

        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntpush", &c, &mut body, &mut level, &mut rng, &deh);
        assert!(!level.boom.options.allow_pushers);
        assert_eq!(r.effects.hud_message.as_deref(), Some("Pushers disabled"));
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntpush", &c, &mut body, &mut level, &mut rng, &deh);
        assert!(level.boom.options.allow_pushers);
        assert_eq!(r.effects.hud_message.as_deref(), Some("Pushers enabled"));

        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntfast", &c, &mut body, &mut level, &mut rng, &deh);
        assert!(level.boom.options.fastparm);
        assert_eq!(r.effects.fast_parms, Some(true));
        assert_eq!(r.effects.hud_message.as_deref(), Some("Fast Monsters On"));
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntfast", &c, &mut body, &mut level, &mut rng, &deh);
        assert!(!level.boom.options.fastparm);
        assert_eq!(r.effects.fast_parms, Some(false));
        assert_eq!(r.effects.hud_message.as_deref(), Some("Fast Monsters Off"));
    }

    #[test]
    fn boom_cheat_tntkeys_weapons_and_ammo() {
        let mut body = test_body();
        let mut level = boom_test_level();
        let mut rng = DoomRng::new();
        let deh = DehState::new();
        let c = boom_ctx(BoomGameMode::Commercial);

        // Keys.
        body.cards = [false; 6];
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntkey", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(r.effects.hud_message.as_deref(), Some("Red, Yellow, Blue"));
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntkeyr", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(r.effects.hud_message.as_deref(), Some("Card, Skull"));
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntkeyrc", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(r.effects.hud_message.as_deref(), Some("Key Added"));
        assert!(body.cards[IT_REDCARD]);
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntkeyrc", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(r.effects.hud_message.as_deref(), Some("Key Removed"));
        assert!(!body.cards[IT_REDCARD]);
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntkeyys", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(r.effects.hud_message.as_deref(), Some("Key Added"));
        assert!(body.cards[IT_YELLOWSKULL]);
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntka", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(r.effects.hud_message.as_deref(), Some("Keys Added"));
        assert_eq!(body.cards, [true; 6]);
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntka", &c, &mut body, &mut level, &mut rng, &deh);
        assert!(r.eaten);
        assert_eq!(r.effects.hud_message, None);

        // Weapons: help text depends on commercial mode.
        body.weapons.owned = [false; 9];
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntweap", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(r.effects.hud_message.as_deref(), Some("Weapon number 1-9"));
        let c_reg = boom_ctx(BoomGameMode::Registered);
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntammo", &c_reg, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(
            r.effects.hud_message.as_deref(),
            Some("Ammo 1-4, Backpack")
        );
        // For non-commercial the help text differs.
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntweap", &c_reg, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(r.effects.hud_message.as_deref(), Some("Weapon number 1-8"));

        body.health = 20;
        body.mobj_health = 20;
        body.strength_tics = 0;
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntweap1", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(body.health, 100);
        assert_eq!(body.strength_tics, 1);
        assert_eq!(body.message, Some(MessageKey::CheatBeholdX));
        assert_eq!(r.effects.hud_message, None);
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntweap1", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(body.message, Some(MessageKey::CheatBeholdX));
        assert_eq!(body.strength_tics, 0);
        let _ = r;

        // Shareware / non-commercial weapon restrictions.
        body.weapons.owned = [false; 9];
        let c_share = boom_ctx(BoomGameMode::Shareware);
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntweap6", &c_share, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(r.effects.hud_message, None);
        assert!(!body.weapons.owned[WP_PLASMA]);
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntweap9", &c_reg, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(r.effects.hud_message, None);
        assert!(!body.weapons.owned[WP_SUPERSHOTGUN]);

        // Removing the ready weapon selects a replacement via P_SwitchWeapon.
        body.weapons.owned = [false; 9];
        body.weapons.owned[WP_FIST] = true;
        body.weapons.owned[WP_PISTOL] = true;
        body.weapons.owned[WP_SHOTGUN] = true;
        body.weapons.ready_weapon = WP_SHOTGUN;
        body.weapons.ammo[AM_CLIP] = 10;
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntweap3", &c, &mut body, &mut level, &mut rng, &deh);
        assert!(!body.weapons.owned[WP_SHOTGUN]);
        assert_eq!(body.weapons.pending_weapon, WP_PISTOL);
        assert_eq!(r.effects.hud_message.as_deref(), Some("Weapon Removed"));

        // Ammo: backpack doubling/removal clamps current ammo.
        let before_max = body.weapons.max_ammo;
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntammoB", &c, &mut body, &mut level, &mut rng, &deh);
        assert!(body.weapons.backpack);
        assert_eq!(
            r.effects.hud_message.as_deref(),
            Some("Backpack Added")
        );
        assert_eq!(
            body.weapons.max_ammo,
            [
                before_max[0] * 2,
                before_max[1] * 2,
                before_max[2] * 2,
                before_max[3] * 2
            ]
        );
        body.weapons.ammo[AM_CLIP] = body.weapons.max_ammo[AM_CLIP];
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntamoB", &c, &mut body, &mut level, &mut rng, &deh);
        assert!(!body.weapons.backpack);
        assert_eq!(
            r.effects.hud_message.as_deref(),
            Some("Backpack Removed")
        );
        assert_eq!(body.weapons.max_ammo, before_max);
        assert_eq!(body.weapons.ammo[AM_CLIP], before_max[AM_CLIP]);

        // Ammo 1 toggles; 3/4 swap cell and rocket (Boom kludge).
        body.weapons.ammo[AM_CLIP] = 0;
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntammo1", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(body.weapons.ammo[AM_CLIP], body.weapons.max_ammo[AM_CLIP]);
        assert_eq!(r.effects.hud_message.as_deref(), Some("Ammo Added"));
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntammo1", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(body.weapons.ammo[AM_CLIP], 0);
        assert_eq!(r.effects.hud_message.as_deref(), Some("Ammo Removed"));

        body.weapons.ammo[AM_CELL] = 0;
        body.weapons.ammo[AM_MISL] = 0;
        boom_feed(&mut BoomCheatSystem::new(), b"tntammo3", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(body.weapons.ammo[AM_MISL], body.weapons.max_ammo[AM_MISL]);
        assert_eq!(body.weapons.ammo[AM_CELL], 0);
        boom_feed(&mut BoomCheatSystem::new(), b"tntammo4", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(body.weapons.ammo[AM_CELL], body.weapons.max_ammo[AM_CELL]);
        assert_eq!(body.weapons.ammo[AM_MISL], body.weapons.max_ammo[AM_MISL]);
        let r = boom_feed(&mut BoomCheatSystem::new(), b"tntammo9", &c, &mut body, &mut level, &mut rng, &deh);
        assert_eq!(r.effects.hud_message, None);
    }

    #[test]
    fn boom_cheat_tntem_massacres_monsters_and_pluralizes() {
        let mut spawn_rng = DoomRng::new();
        for (count, expected) in [(0usize, "0 Monsters Killed"), (1, "1 Monster Killed"), (2, "2 Monsters Killed")] {
            let mut level = boom_test_level();
            for i in 0..count {
                spawn_mobj(
                    &mut level,
                    Fixed::from_int(i as i32 * 64),
                    Fixed::ZERO,
                    ONFLOORZ,
                    MobjType::MT_POSSESSED,
                    &mut spawn_rng,
                );
            }
            let mut body = test_body();
            let mut rng = DoomRng::new();
            let deh = DehState::new();
            let c = boom_ctx(BoomGameMode::Commercial);
            {
                let r = boom_feed(&mut BoomCheatSystem::new(), b"tntem", &c, &mut body, &mut level, &mut rng, &deh);
                assert_eq!(r.effects.hud_message.as_deref(), Some(expected));
            }
            assert_eq!(body.kill_count as usize, count);
            for mo in &level.things {
                // Possessed deaths drop MT_CLIP items, which are intentionally
                // left alive; only the spawned monsters should be dead.
                if mo.mobj_type == MobjType::MT_POSSESSED {
                    assert!(mo.health <= 0);
                }
            }
        }
    }

    #[test]
    fn boom_cheat_deh_replacements_and_nocheats() {
        let source = b"Patch File for DeHackEd v3.0\n\nCheat 0\nGOD MODE = mygod\nChange music = mymus\nAmmo & Keys =   mykfa\xffextra\nMap cheat = myddt\n";
        let mut state = DehState::new();
        let mut tables = GameTables::vanilla();
        let mut options = DehParserOptions::default();
        options.apply_cheats = true;
        state.apply_source(
            &mut tables,
            DehSource::lump("TEST", source),
            None,
            &options,
        );

        let mut body = test_body();
        let mut level = boom_test_level();
        let mut rng = DoomRng::new();
        let c = boom_ctx(BoomGameMode::Commercial);
        let amap = BoomCheatContext {
            automap_active: true,
            ..c
        };

        // Replacement (`mygod`) works; old `iddqd` no longer matches.
        let mut sys = BoomCheatSystem::from_deh(&state);
        {
            assert!(boom_feed(
                &mut sys,
                b"mygod",
                &c,
                &mut body,
                &mut level,
                &mut rng,
                &state
            )
            .eaten);
            let r = boom_feed(
                &mut BoomCheatSystem::from_deh(&state),
                b"iddqd",
                &c,
                &mut body,
                &mut level,
                &mut rng,
                &state,
            );
            assert!(!r.eaten);
            assert_eq!(body.cheats & sim::CF_GODMODE, sim::CF_GODMODE);

            // Leading spaces stripped + 0xFF truncation for `Ammo & Keys`.
            let r = boom_feed(
                &mut BoomCheatSystem::from_deh(&state),
                b"mykfa",
                &c,
                &mut body,
                &mut level,
                &mut rng,
                &state,
            );
            assert!(r.eaten);
            assert_eq!(body.message, Some(MessageKey::CheatAmmoKeys));
            assert_eq!(body.cards, [true; 6]);

            // `Change music` replacement takes two args.
            let r = boom_feed(
                &mut BoomCheatSystem::from_deh(&state),
                b"mymus12",
                &c,
                &mut body,
                &mut level,
                &mut rng,
                &state,
            );
            assert!(r.eaten);
            assert_eq!(level.boom.idmusnum, 44);
            assert!(r.effects.change_music.is_some());

            // `Map cheat` replaces iddt; old sequence no longer cycles automap.
            let r = boom_feed(
                &mut BoomCheatSystem::from_deh(&state),
                b"myddt",
                &amap,
                &mut body,
                &mut level,
                &mut rng,
                &state,
            );
            assert!(r.effects.automap_ddt);
            let r = boom_feed(
                &mut BoomCheatSystem::from_deh(&state),
                b"iddt",
                &amap,
                &mut body,
                &mut level,
                &mut rng,
                &state,
            );
            assert!(!r.eaten);
            assert!(!r.effects.automap_ddt);
        }

        // `-nocheats`: patches are stored unapplied, leaving Boom sequences.
        let mut state_off = DehState::new();
        let mut tables_off = GameTables::vanilla();
        options.apply_cheats = false;
        state_off.apply_source(
            &mut tables_off,
            DehSource::lump("TEST", source),
            None,
            &options,
        );
        assert!(state_off.cheat_patches.iter().all(|p| !p.applied));
        let mut body = test_body();
        let mut level = boom_test_level();
        let mut rng2 = DoomRng::new();
        assert!(boom_feed(
            &mut BoomCheatSystem::from_deh(&state_off),
            b"iddqd",
            &c,
            &mut body,
            &mut level,
            &mut rng2,
            &state_off
        )
        .eaten);
        assert_eq!(body.cheats & sim::CF_GODMODE, sim::CF_GODMODE);
        assert!(!boom_feed(
            &mut BoomCheatSystem::from_deh(&state_off),
            b"mygod",
            &c,
            &mut body,
            &mut level,
            &mut rng2,
            &state_off
        )
        .eaten);
    }
}
