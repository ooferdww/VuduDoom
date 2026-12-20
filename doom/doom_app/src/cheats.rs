//! Vanilla Doom cheat sequences and dispatcher (`doom_og/m_cheat.c`,
//! `doom_og/st_stuff.c:400-725`).
//!
//! Input/parser state is app-side. Player-state mutations go through the
//! deterministic helpers in `doom_sim::cheats`; the app handles presentation
//! and deferred level/music actions.

use doom_sim::cheats as sim;
use doom_sim::intermission::GameMode;
use doom_sim::player::PlayerBody;
use vudu_platform::Key;

use crate::sound::MusicId;

pub const STSTR_MUS: &str = "Music Change";
pub const STSTR_NOMUS: &str = "IMPOSSIBLE SELECTION";
pub const STSTR_DQDON: &str = "Degreelessness Mode On";
pub const STSTR_DQDOFF: &str = "Degreelessness Mode Off";
pub const STSTR_FAADDED: &str = "Ammo (no keys) Added";
pub const STSTR_KFAADDED: &str = "Very Happy Ammo Added";
pub const STSTR_NCON: &str = "No Clipping Mode ON";
pub const STSTR_NCOFF: &str = "No Clipping Mode OFF";
pub const STSTR_BEHOLD: &str = "inVuln, Str, Inviso, Rad, Allmap, or Lite-amp";
pub const STSTR_BEHOLDX: &str = "Power-up Toggled";
pub const STSTR_CHOPPERS: &str = "... doesn't suck - GM";
pub const STSTR_CLEV: &str = "Changing Level...";

/// Explicit mode exclusion masks (bit set = cheat is disabled in that mode).
pub const NOT_DM: u32 = 1 << 0;
pub const NOT_COOP: u32 = 1 << 1;
pub const NOT_NET: u32 = 1 << 2;
pub const NOT_MENU: u32 = 1 << 3;
pub const NOT_DEMO: u32 = 1 << 4;
pub const NOT_DEH: u32 = 1 << 5;
pub const NOT_NIGHTMARE: u32 = 1 << 6;

/// Every cheat-sequence entry is disabled in all excluded modes. This
/// intentionally closes the Vanilla gaps (Vanilla 1.10 left `gameskill !=
/// sk_nightmare` commented out and checked `idclev` outside the `!netgame`
/// block): per review, no `ST_Responder` cheat may fire on Nightmare, in demo
/// playback, or in any network/co-op/deathmatch game, in addition to menus and
/// DeHackEd modes. Automap `iddt` is the per-bug-fix demo-playback exception
/// (`IDDT_MASK`).
pub const ALL_CHEAT_EXCLUSIONS: u32 =
    NOT_DM | NOT_COOP | NOT_NET | NOT_MENU | NOT_DEMO | NOT_DEH | NOT_NIGHTMARE;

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
    pub deh_active: bool,
    pub nightmare: bool,
}

impl CheatContext {
    pub fn allows(&self, mask: u32) -> bool {
        !((mask & NOT_DM) != 0 && self.deathmatch)
            && !((mask & NOT_COOP) != 0 && self.coop)
            && !((mask & NOT_NET) != 0 && self.netgame)
            && !((mask & NOT_MENU) != 0 && self.menu_active)
            && !((mask & NOT_DEMO) != 0 && self.demo)
            && !((mask & NOT_DEH) != 0 && self.deh_active)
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

    /// Feed one Doom key byte through `ST_Responder`'s cheat dispatch order.
    pub fn handle_key(
        &mut self,
        key: u8,
        ctx: &CheatContext,
        body: &mut PlayerBody,
    ) -> Option<CheatOutcome> {
        let mut outcome = None;

        // Vanilla dispatch order matters because all sequences share the "id" prefix.
        if ctx.allows(cheat_mask(CheatKind::God)) && self.god.check_cheat(key) {
            let on = sim::toggle_god(body);
            body.message = Some(if on { STSTR_DQDON } else { STSTR_DQDOFF });
        } else if ctx.allows(cheat_mask(CheatKind::AmmoNoKey))
            && self.ammonokey.check_cheat(key)
        {
            sim::give_fa(body);
            body.message = Some(STSTR_FAADDED);
        } else if ctx.allows(cheat_mask(CheatKind::Ammo)) && self.ammo.check_cheat(key) {
            sim::give_kfa(body);
            body.message = Some(STSTR_KFAADDED);
        } else if ctx.allows(cheat_mask(CheatKind::Mus)) && self.mus.check_cheat(key) {
            let param = self.mus.get_param();
            if let Some(id) = music_for_cheat(ctx.mode, &param) {
                body.message = Some(STSTR_MUS);
                outcome = Some(CheatOutcome::ChangeMusic { id });
            } else {
                body.message = Some(STSTR_NOMUS);
            }
        } else if (ctx.allows(cheat_mask(CheatKind::NoClip))
            && self.noclip.check_cheat(key))
            || (ctx.allows(cheat_mask(CheatKind::CommercialNoClip))
                && self.commercial_noclip.check_cheat(key))
        {
            let on = sim::toggle_noclip(body);
            body.message = Some(if on { STSTR_NCON } else { STSTR_NCOFF });
        }

        // 'behold?' power-up cheats
        for i in 0..6 {
            if ctx.allows(cheat_mask(CheatKind::Powerup(i)))
                && self.powerup[i].check_cheat(key)
            {
                sim::toggle_power(body, i);
                body.message = Some(STSTR_BEHOLDX);
            }
        }

        // 'behold' menu, 'choppers', 'mypos' (Vanilla if/else-if chain).
        if ctx.allows(cheat_mask(CheatKind::Powerup(6))) && self.powerup[6].check_cheat(key) {
            body.message = Some(STSTR_BEHOLD);
        } else if ctx.allows(cheat_mask(CheatKind::Choppers)) && self.choppers.check_cheat(key) {
            sim::give_choppers(body);
            body.message = Some(STSTR_CHOPPERS);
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
                body.message = Some(STSTR_CLEV);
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
            deh_active: false,
            nightmare: false,
        }
    }

    fn feed(sys: &mut CheatSystem, text: &str, ctx: &CheatContext, body: &mut PlayerBody) {
        for b in text.bytes() {
            let _ = sys.handle_key(b, ctx, body);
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
        assert!(cheat_mask(CheatKind::God) & NOT_DEH != 0);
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
        let deh = CheatContext {
            deh_active: true,
            ..ctx(GameMode::Doom1)
        };
        feed(&mut sys, "idfa", &deh, &mut body);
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
        let mut sys = CheatSystem::new();
        for b in b"idclev12" {
            let outcome = sys.handle_key(*b, &dm, &mut body);
            assert_eq!(outcome, None);
        }
        let mut sys = CheatSystem::new();
        for b in b"idclev12" {
            let outcome = sys.handle_key(*b, &nightmare, &mut body);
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
        assert_eq!(body.message, Some(STSTR_DQDON));
        feed(&mut sys, "iddqd", &c, &mut body);
        assert_eq!(body.cheats & sim::CF_GODMODE, 0);
        assert_eq!(body.message, Some(STSTR_DQDOFF));

        feed(&mut sys, "idfa", &c, &mut body);
        assert_eq!(body.armorpoints, 200);
        assert_eq!(body.armortype, 2);
        assert!(body.weapons.owned.iter().all(|&o| o));
        assert_eq!(body.message, Some(STSTR_FAADDED));

        feed(&mut sys, "idkfa", &c, &mut body);
        assert_eq!(body.cards, [true; 6]);
        assert_eq!(body.message, Some(STSTR_KFAADDED));

        feed(&mut sys, "idclip", &c, &mut body);
        assert_eq!(body.cheats & sim::CF_NOCLIP, sim::CF_NOCLIP);
        assert_eq!(body.message, Some(STSTR_NCON));
        feed(&mut sys, "idspispopd", &c, &mut body);
        assert_eq!(body.cheats & sim::CF_NOCLIP, 0);
        assert_eq!(body.message, Some(STSTR_NCOFF));

        feed(&mut sys, "idbehold", &c, &mut body);
        assert_eq!(body.message, Some(STSTR_BEHOLD));
        // A stray key clears the per-letter suffixes left waiting after `idbehold`.
        feed(&mut sys, "x", &c, &mut body);
        feed(&mut sys, "idbeholdv", &c, &mut body);
        assert_eq!(body.invulnerability_tics, sim::INVULNTICS);
        assert_eq!(body.message, Some(STSTR_BEHOLDX));
        feed(&mut sys, "idbeholdv", &c, &mut body);
        assert_eq!(body.invulnerability_tics, 1);

        feed(&mut sys, "idbeholds", &c, &mut body);
        assert_eq!(body.message, Some(STSTR_BEHOLDX));
        assert_eq!(body.strength_tics, 1);
        feed(&mut sys, "idbeholds", &c, &mut body);
        assert_eq!(body.strength_tics, 0);

        feed(&mut sys, "idchoppers", &c, &mut body);
        assert!(body.weapons.owned[WP_CHAINSAW]);
        assert_eq!(body.invulnerability_tics, 1);
        assert_eq!(body.message, Some(STSTR_CHOPPERS));
    }

    #[test]
    fn mypos_returns_dynamic_message_without_static_message() {
        let mut body = test_body();
        body.angle = 0x4000_0000;
        body.x = Fixed(0x1234_5678);
        body.y = Fixed(-1);
        let mut sys = CheatSystem::new();
        let c = ctx(GameMode::Commercial);
        let mut outcome = None;
        for b in b"idmypos" {
            outcome = sys.handle_key(*b, &c, &mut body);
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
        let mut sys = CheatSystem::new();
        let mut outcome = None;
        for b in b"idmus03" {
            outcome = sys.handle_key(*b, &c, &mut body);
        }
        assert_eq!(outcome, Some(CheatOutcome::ChangeMusic { id: MusicId::Countd }));
        assert_eq!(body.message, Some(STSTR_MUS));

        let mut sys = CheatSystem::new();
        for b in b"idmus99" {
            outcome = sys.handle_key(*b, &c, &mut body);
        }
        assert_eq!(outcome, None);
        assert_eq!(body.message, Some(STSTR_NOMUS));

        let c1 = ctx(GameMode::Doom1);
        let mut sys = CheatSystem::new();
        for b in b"idmus21" {
            outcome = sys.handle_key(*b, &c1, &mut body);
        }
        assert_eq!(outcome, Some(CheatOutcome::ChangeMusic { id: MusicId::E2m1 }));
    }

    #[test]
    fn idclev_validates_parameters_and_reports_warp() {
        let mut body = test_body();
        let c1 = ctx(GameMode::Doom1);
        let mut sys = CheatSystem::new();
        let mut outcome = None;
        for b in b"idclev23" {
            outcome = sys.handle_key(*b, &c1, &mut body);
        }
        assert_eq!(
            outcome,
            Some(CheatOutcome::Warp {
                skill: 2,
                episode: 2,
                map: 3
            })
        );
        assert_eq!(body.message, Some(STSTR_CLEV));

        let mut sys = CheatSystem::new();
        let mut outcome = None;
        for b in b"idclev59" {
            outcome = sys.handle_key(*b, &c1, &mut body);
        }
        assert_eq!(outcome, None);

        let cc = ctx(GameMode::Commercial);
        let mut sys = CheatSystem::new();
        for b in b"idclev32" {
            outcome = sys.handle_key(*b, &cc, &mut body);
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
            outcome = sys.handle_key(*b, &cc, &mut body);
        }
        assert_eq!(outcome, None);
    }
}
