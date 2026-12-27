//! Boom v2.02 (cl9) gameplay state, RNG, options, and demo format.
//!
//! Everything here is new for cl9 and must never be reached by cl2/cl3/cl4
//! vanilla paths. `BoomRng` is intentionally separate from `DoomRng` so vanilla
//! RNG state/serialization stays untouched.

use crate::demo::{
    encode_short_tic, parse_demo_footer_overrun, DemoOverrunConfig, TicCmd, DEMOMARKER,
};
use crate::doors::{CrushMode, DoorThinker, DoorType, VDOORSPEED, VDOORWAIT};
use crate::fixed::{Fixed, FRACBITS, FRACUNIT};
use crate::game_tables::GameTables;
use crate::info::{MobjType, StateNum};
use crate::level::{Level, ThinkerRef};
use crate::player::{MessageKey, PlayerBody};
use crate::rng::DoomRng;
use crate::sound::SfxId;
use doom_wad::map::NO_INDEX;
use crate::specials::{
    CeilingThinker, CeilingType, FloorThinker, FloorType, PlatStatus, PlatThinker, PlatType,
    CEILSPEED, FLOORSPEED, PLATSPEED, PLATWAIT,
};

/// Boom v2.02 demo version byte (`G_BEGINRECORDING` writes `VERSION`).
pub const BOOM_DEMO_VERSION: u8 = 202;
/// Boom v2.02 demo signature after the version byte.
pub const BOOM_DEMO_SIGNATURE: [u8; 6] = [0x1d, b'B', b'o', b'o', b'm', 0xe6];
/// `GAME_OPTION_SIZE` in `G_GAME.C` / `DOOMSTAT.H`.
pub const BOOM_OPTION_SIZE: usize = 64;
/// `MAXPLAYERS` in Boom (`DOOMSTAT.H`).
pub const BOOM_MAXPLAYERS: usize = 4;
/// `MIN_MAXPLAYERS` in Boom (`DOOMSTAT.H`): the remainder of the 32-byte
/// `playeringame` area is zero padding.
pub const BOOM_MIN_MAXPLAYERS: usize = 32;
/// Full Boom v2.02 demo header size: version/signature/compatibility/header
/// fields + 64-byte options + 32-byte playeringame/pad area.
pub const BOOM_DEMO_HEADER_SIZE: usize = 1
    + BOOM_DEMO_SIGNATURE.len()
    + 1
    + 5
    + BOOM_OPTION_SIZE
    + BOOM_MIN_MAXPLAYERS;
/// `G_RecordDemo` enforces a minimum `-maxdemo` buffer of `0x20000` bytes.
pub const BOOM_MIN_MAX_DEMO_SIZE: usize = 0x20000;
/// Boom grows the demo buffer by 128 KiB whenever it nears capacity.
pub const BOOM_DEMO_GROW_SIZE: usize = 128 * 1024;
/// Default game seed before Boom's local wall-clock shuffle.
pub const BOOM_DEFAULT_RNGSEED: u32 = 1993;

/// Boom friction constants (`DOOMDEF.H`).
/// `ORIG_FRICTION` is the fixed-point momentum scale (Vanilla `FRICTION`);
/// `ORIG_FRICTION_FACTOR` is the default per-tic thrust factor.
pub const ORIG_FRICTION: crate::fixed::Fixed = crate::fixed::Fixed(0xE800);
pub const ORIG_FRICTION_FACTOR: i32 = 2048;
pub const MORE_FRICTION_MOMENTUM: i32 = 15000;
/// Boom `FRICTION_MASK` (`P_SPEC.H`): sector special bit enabling `T_Friction`.
pub const FRICTION_MASK: i16 = 0x100;
/// Boom `SECRET_MASK` (`P_SPEC.H`): extended secret sector bit.
pub const SECRET_MASK: i16 = 0x80;
/// Boom generalized sector damage and push bitfields (`P_SPEC.H`).
pub const DAMAGE_MASK: i16 = 0x60;
pub const DAMAGE_SHIFT: i16 = 5;
pub const PUSH_MASK: i16 = 0x200;

/// Boom `pr_class_t` order (`M_RANDOM.H`). The numeric order is demo-sync
/// critical and must never change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum PrClass {
    PrSkullfly = 0,
    PrDamage = 1,
    PrCrush = 2,
    PrGenlift = 3,
    PrKilltics = 4,
    PrDamagemobj = 5,
    PrPainchance = 6,
    PrLights = 7,
    PrExplode = 8,
    PrRespawn = 9,
    PrLastlook = 10,
    PrSpawnthing = 11,
    PrSpawnpuff = 12,
    PrSpawnblood = 13,
    PrMissile = 14,
    PrShadow = 15,
    PrPlats = 16,
    PrPunch = 17,
    PrPunchangle = 18,
    PrSaw = 19,
    PrPlasma = 20,
    PrGunshot = 21,
    PrMisfire = 22,
    PrShotgun = 23,
    PrBfg = 24,
    PrSlimehurt = 25,
    PrDmspawn = 26,
    PrMissrange = 27,
    PrTrywalk = 28,
    PrNewchase = 29,
    PrNewchasedir = 30,
    PrSee = 31,
    PrFacetarget = 32,
    PrPosattack = 33,
    PrSposattack = 34,
    PrCposattack = 35,
    PrSpidrefire = 36,
    PrTroopattack = 37,
    PrSargattack = 38,
    PrHeadattack = 39,
    PrBruisattack = 40,
    PrTracer = 41,
    PrSkelfist = 42,
    PrScream = 43,
    PrBrainscream = 44,
    PrCposrefire = 45,
    PrBrainexp = 46,
    PrSpawnfly = 47,
    PrMisc = 48,
    PrAllInOne = 49,
}

impl PrClass {
    pub const NUM_CLASSES: usize = 50;

    /// Zero-based `pr_class_t` value, also the `rng.seed[]` index.
    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }
}

/// Boom RNG state (`rng_t` in `M_RANDOM.H`): 50 per-class seeds plus the two
/// legacy compatibility indices. In cl9 the indices are advanced for exact
/// save parity but never feed the returned value (`demo_compatibility` is
/// always false).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoomRng {
    pub seeds: [u32; PrClass::NUM_CLASSES],
    pub rndindex: i32,
    pub prndindex: i32,
}

impl Default for BoomRng {
    fn default() -> Self {
        Self::new()
    }
}

impl BoomRng {
    /// Zero-initialized state, matching Boom's BSS globals before
    /// `M_ClearRandom`.
    pub const fn new() -> Self {
        Self {
            seeds: [0; PrClass::NUM_CLASSES],
            rndindex: 0,
            prndindex: 0,
        }
    }

    /// `M_ClearRandom` (`M_RANDOM.C:126-134`): expand `rngseed` into all 50
    /// per-class seeds and clear the legacy indices.
    pub fn clear(&mut self, rngseed: u32) {
        let mut seed = rngseed.wrapping_mul(2).wrapping_add(1);
        for slot in &mut self.seeds {
            seed = seed.wrapping_mul(69069);
            *slot = seed;
        }
        self.rndindex = 0;
        self.prndindex = 0;
    }

    /// Construct a cleared RNG state for `rngseed`.
    pub fn new_with_seed(rngseed: u32) -> Self {
        let mut rng = Self::new();
        rng.clear(rngseed);
        rng
    }

    /// `P_Random(pr_class)` for cl9 (`M_RANDOM.C:73-119`), with
    /// `demo_compatibility` permanently false.
    ///
    /// `demo_insurance` folds every class except `pr_misc` into
    /// `pr_all_in_one` at lookup time when false. When true, each class keeps
    /// its own stream and the `(gametic - levelstarttic) * 7` term is added
    /// with wrapping 32-bit arithmetic, matching Boom's 32-bit build.
    #[inline]
    pub fn p_random(
        &mut self,
        class: PrClass,
        demo_insurance: bool,
        gametic: i32,
        levelstarttic: i32,
    ) -> u8 {
        // Boom advances the two legacy indices before the compatibility branch.
        if class == PrClass::PrMisc {
            self.prndindex = (self.prndindex + 1) & 0xff;
        } else {
            self.rndindex = (self.rndindex + 1) & 0xff;
        }

        let effective = if class != PrClass::PrMisc && !demo_insurance {
            PrClass::PrAllInOne
        } else {
            class
        };
        let idx = effective.index();

        let old_seed = self.seeds[idx];
        self.seeds[idx] = old_seed
            .wrapping_mul(1_664_525)
            .wrapping_add(221_297)
            .wrapping_add((idx as u32).wrapping_mul(2));

        let mut boom = old_seed >> 20;
        if demo_insurance {
            let delta = gametic.wrapping_sub(levelstarttic);
            boom = boom.wrapping_add((delta.wrapping_mul(7)) as u32);
        }
        (boom & 0xff) as u8
    }

    /// Boom `M_Random()` macro (`P_Random(pr_misc)`).
    #[inline]
    pub fn m_random(
        &mut self,
        demo_insurance: bool,
        gametic: i32,
        levelstarttic: i32,
    ) -> u8 {
        self.p_random(PrClass::PrMisc, demo_insurance, gametic, levelstarttic)
    }

    /// Simulation RNG index (DSDA telemetry column `rndindex`):
    /// `rng.rndindex & 0xFF` in `M_RANDOM.C`.
    #[inline]
    pub const fn rnd_index(&self) -> u8 {
        (self.rndindex & 0xff) as u8
    }

    /// `M_Random` index (DSDA telemetry column `prndindex`):
    /// `rng.prndindex & 0xFF` in `M_RANDOM.C`.
    #[inline]
    pub const fn prnd_index(&self) -> u8 {
        (self.prndindex & 0xff) as u8
    }
}

/// The 64-byte Boom options block written by `G_WriteOptions` and read by
/// `G_ReadOptions` (`G_GAME.C:1803-1882`), shared by demos and savegames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoomOptions {
    pub monsters_remember: bool,
    pub variable_friction: bool,
    pub weapon_recoil: bool,
    pub allow_pushers: bool,
    pub player_bobbing: bool,
    pub respawnparm: bool,
    pub fastparm: bool,
    pub nomonsters: bool,
    pub demo_insurance: bool,
    pub rngseed: u32,
}

impl Default for BoomOptions {
    fn default() -> Self {
        Self {
            monsters_remember: true,
            variable_friction: true,
            weapon_recoil: true,
            allow_pushers: true,
            player_bobbing: true,
            respawnparm: false,
            fastparm: false,
            nomonsters: false,
            demo_insurance: false,
            rngseed: BOOM_DEFAULT_RNGSEED,
        }
    }
}

impl BoomOptions {
    /// Encode the exact `G_WriteOptions` 64-byte layout:
    /// `[0] monsters_remember, [1] variable_friction, [2] weapon_recoil,
    /// [3] allow_pushers, [4] 0, [5] player_bobbing, [6] respawnparm,
    /// [7] fastparm, [8] nomonsters, [9] demo_insurance,
    /// [10..13] big-endian rngseed, [14..63] zero`.
    pub fn encode(&self) -> [u8; BOOM_OPTION_SIZE] {
        let mut out = [0u8; BOOM_OPTION_SIZE];
        out[0] = u8::from(self.monsters_remember);
        out[1] = u8::from(self.variable_friction);
        out[2] = u8::from(self.weapon_recoil);
        out[3] = u8::from(self.allow_pushers);
        out[4] = 0;
        out[5] = u8::from(self.player_bobbing);
        out[6] = u8::from(self.respawnparm);
        out[7] = u8::from(self.fastparm);
        out[8] = u8::from(self.nomonsters);
        out[9] = u8::from(self.demo_insurance);
        out[10..14].copy_from_slice(&self.rngseed.to_be_bytes());
        out
    }

    /// Decode `G_ReadOptions`: reads the first ten bytes as true when nonzero
    /// and the big-endian `rngseed`, ignoring bytes `[14..64]` (padding).
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < BOOM_OPTION_SIZE {
            return None;
        }
        Some(Self {
            monsters_remember: bytes[0] != 0,
            variable_friction: bytes[1] != 0,
            weapon_recoil: bytes[2] != 0,
            allow_pushers: bytes[3] != 0,
            player_bobbing: bytes[5] != 0,
            respawnparm: bytes[6] != 0,
            fastparm: bytes[7] != 0,
            nomonsters: bytes[8] != 0,
            demo_insurance: bytes[9] != 0,
            rngseed: u32::from_be_bytes([bytes[10], bytes[11], bytes[12], bytes[13]]),
        })
    }
}

/// Boom's local new-game seed shuffle (`G_GAME.C:1613-1618`). The host
/// supplies `host_millis` (`tv_sec * 1000 + tv_usec / 1000`); simulation code
/// never reads the OS clock itself.
#[inline]
pub const fn shuffled_rngseed(base: u32, host_millis: u64, gametic: i32) -> u32 {
    base.wrapping_add(host_millis as u32)
        .wrapping_add(gametic as u32)
}

/// Persistent `G_SetFastParms` state (`boom202/G_GAME.C:1636-1661`). Boom
/// mutates the global `states[]`/`mobjinfo[]` tables once when the fast state
/// changes, rather than applying a per-lookup dynamic multiplier. cl9 is
/// always `demo_compatibility == false`, so states with `tics == 1` are not
/// halved (the original comment: "don't change 1->0 since it causes cycles").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FastParmsState {
    /// Boom's function-local `static int fast` (whether tables are currently
    /// in the fast-mutated form).
    pub fast: bool,
}

impl FastParmsState {
    /// Apply `G_SetFastParms(fast_pending)` to one copy of the mutable tables.
    pub fn set(&mut self, tables: &mut GameTables, fast_pending: bool) {
        if self.fast == fast_pending {
            return;
        }
        self.fast = fast_pending;
        let first = StateNum::S_SARG_RUN1 as usize;
        let last = StateNum::S_SARG_PAIN2 as usize;
        if fast_pending {
            for i in first..=last {
                if tables.states[i].tics != 1 {
                    tables.states[i].tics >>= 1;
                }
            }
            tables.mobjinfo[MobjType::MT_BRUISERSHOT as usize].speed = 20 * FRACUNIT;
            tables.mobjinfo[MobjType::MT_HEADSHOT as usize].speed = 20 * FRACUNIT;
            tables.mobjinfo[MobjType::MT_TROOPSHOT as usize].speed = 20 * FRACUNIT;
        } else {
            for i in first..=last {
                tables.states[i].tics <<= 1;
            }
            tables.mobjinfo[MobjType::MT_BRUISERSHOT as usize].speed = 15 * FRACUNIT;
            tables.mobjinfo[MobjType::MT_HEADSHOT as usize].speed = 10 * FRACUNIT;
            tables.mobjinfo[MobjType::MT_TROOPSHOT as usize].speed = 10 * FRACUNIT;
        }
    }
}

/// Runtime Boom state attached to `Level`. No `demo_compatibility` field
/// exists: cl9 only supports Boom v2.02 demos where it is permanently false.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoomState {
    pub rng: BoomRng,
    /// Runtime `compatibility` byte / cheat toggle (default false).
    pub compatibility: bool,
    /// Per-demo/save option bytes (also local cl9 defaults/config).
    pub options: BoomOptions,
    /// `levelstarttic` captured by `G_DoLoadLevel` (`G_GAME.C:536`); used by
    /// Boom's `demo_insurance` RNG term.
    pub levelstarttic: i32,
    /// Runtime `general_translucency` global (`tnttran` cheat toggle; set
    /// from the `translucency` config default at startup).
    pub general_translucency: bool,
    /// Runtime `pitched_sounds` global (`tntpitch` cheat toggle).
    pub pitched_sounds: bool,
    /// Runtime `autodetect_hom` global (`tnthom` cheat toggle).
    pub autodetect_hom: bool,
    /// Boom `idmusnum` (`-1` = normal level music, otherwise `musicenum_t`).
    pub idmusnum: i32,
    /// Boom `bodyquesize` config global (`max_player_corpse`, default 32).
    /// Positive values limit the respawn corpse ring, 0 removes old player
    /// bodies immediately, negative means no limit (Boom `G_CheckSpot`).
    pub max_player_corpse: i32,
    /// Host-detected Boom `gamemode == shareware` (`P_SwitchWeapon` /
    /// `P_PlayerThink` plasma/BFG restrictions). Not part of demo/save data.
    pub is_shareware: bool,
}

impl Default for BoomState {
    fn default() -> Self {
        Self::new(BoomOptions::default())
    }
}

impl BoomState {
    /// True when Boom variable friction is active (`!compatibility &&
    /// variable_friction`, `P_GETMOVEFACTOR` / `T_FRICTION`).
    #[inline]
    pub const fn variable_friction_active(&self) -> bool {
        !self.compatibility && self.options.variable_friction
    }

    /// Build Boom state for `options` and run `M_ClearRandom` with its seed.
    pub fn new(options: BoomOptions) -> Self {
        Self {
            rng: BoomRng::new_with_seed(options.rngseed),
            compatibility: false,
            options,
            levelstarttic: 0,
            general_translucency: true,
            pitched_sounds: false,
            autodetect_hom: false,
            idmusnum: -1,
            max_player_corpse: 32,
            is_shareware: false,
        }
    }

    /// Re-run `M_ClearRandom` from the current options' `rngseed` (at
    /// `G_InitNew` / after applying demo or save options).
    pub fn reset_rng(&mut self) {
        self.rng.clear(self.options.rngseed);
    }

    /// Build state from a demo/save header and initialize the RNG once, as
    /// `G_DoPlayDemo` -> `G_InitNew` -> `M_ClearRandom` does.
    pub fn from_header(header: &BoomDemoHeader) -> Self {
        Self {
            rng: BoomRng::new_with_seed(header.options.rngseed),
            compatibility: header.compatibility,
            options: header.options,
            levelstarttic: 0,
            general_translucency: true,
            pitched_sounds: false,
            autodetect_hom: false,
            idmusnum: -1,
            max_player_corpse: 32,
            is_shareware: false,
        }
    }

    /// Apply demo/save header options and `compatibility`, then initialize the
    /// RNG as `G_DoPlayDemo` -> `G_InitNew` -> `M_ClearRandom` does. Callers
    /// record the current `gametic` with `begin_level` for the initial level.
    pub fn apply_header(&mut self, header: &BoomDemoHeader) {
        self.compatibility = header.compatibility;
        self.options = header.options;
        self.reset_rng();
    }

    /// `G_DoLoadLevel`: `levelstarttic = gametic`. Does not touch RNG state;
    /// level transitions and SP reborns keep the current per-class streams.
    pub fn begin_level(&mut self, gametic: i32) {
        self.levelstarttic = gametic;
    }
}

/// Boom `P_GetMoveFactor` (`P_MAP.C:120-170`).
///
/// `no_friction` is `mo->flags & (MF_NOGRAVITY | MF_NOCLIP)`; the caller
/// passes the current `friction` / `movefactor` fields and receives the
/// integer factor to multiply player thrust by. `movefactor` is reset to
/// `ORIG_FRICTION_FACTOR` exactly like the C original.
#[inline]
pub fn get_move_factor(
    state: &BoomState,
    no_friction: bool,
    friction: crate::fixed::Fixed,
    movefactor: &mut i32,
    momx: crate::fixed::Fixed,
    momy: crate::fixed::Fixed,
) -> i32 {
    let mut factor = ORIG_FRICTION_FACTOR;
    if state.variable_friction_active() && !no_friction {
        if friction == ORIG_FRICTION {
            // normal floor
        } else if friction > ORIG_FRICTION {
            // ice: use the stored factor once, then reset
            factor = *movefactor;
            *movefactor = ORIG_FRICTION_FACTOR;
        } else {
            // mud/sludge: the faster you are already moving, the better
            // your footing becomes
            let momentum = crate::level::approx_distance(momx, momy).0;
            factor = *movefactor;
            if momentum > MORE_FRICTION_MOMENTUM.wrapping_shl(2) {
                factor = factor.wrapping_shl(3);
            } else if momentum > MORE_FRICTION_MOMENTUM.wrapping_shl(1) {
                factor = factor.wrapping_shl(2);
            } else if momentum > MORE_FRICTION_MOMENTUM {
                factor = factor.wrapping_shl(1);
            }
            *movefactor = ORIG_FRICTION_FACTOR;
        }
    }
    factor
}

/// Boom `friction_t` thinker (`P_SPEC.H:710-715`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrictionThinker {
    pub sector: usize,
    pub friction: Fixed,
    pub movefactor: i32,
}

/// Actor represented in Boom's `sector_t.touching_thinglist` (`msecnode_t`).
///
/// `Mobj` covers map/round things, including non-console player mirror mobjs;
/// `Player` is the console player's `PlayerBody` (which has no mirror mobj in
/// `Level::things`). Vanilla paths never create or consult these nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BoomSecActor {
    Mobj(usize),
    Player(usize),
}

/// Index-based `msecnode_t` (`R_DEFS.H:200-218`). Kept in an arena on `Level`
/// so `Mobj` and `PlayerBody` remain `Copy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoomSecNode {
    pub sector: usize,
    pub actor: BoomSecActor,
    /// Boom's `m_thing != NULL`: node is retained by the current position.
    pub present: bool,
    pub visited: bool,
    pub tprev: Option<usize>,
    pub tnext: Option<usize>,
    pub sprev: Option<usize>,
    pub snext: Option<usize>,
}

/// Boom touching-sector lists (`sector_t.touching_thinglist` plus per-thing
/// lists). The linked-list structure is mirrored from Boom `P_MAP.C`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoomTouching {
    pub nodes: Vec<BoomSecNode>,
    pub(crate) free: Vec<usize>,
    pub(crate) thing_heads: Vec<Option<usize>>,
    pub(crate) player_heads: [Option<usize>; crate::player::MAXPLAYERS],
    pub(crate) sector_heads: Vec<Option<usize>>,
}

impl BoomTouching {
    pub fn new(num_sectors: usize) -> Self {
        Self {
            nodes: Vec::new(),
            free: Vec::new(),
            thing_heads: Vec::new(),
            player_heads: [None; crate::player::MAXPLAYERS],
            sector_heads: vec![None; num_sectors],
        }
    }

    #[inline]
    pub fn sector_head(&self, sector: usize) -> Option<usize> {
        self.sector_heads.get(sector).copied().flatten()
    }

    #[inline]
    fn actor_head(&self, actor: BoomSecActor) -> Option<usize> {
        match actor {
            BoomSecActor::Mobj(idx) => self.thing_heads.get(idx).copied().flatten(),
            BoomSecActor::Player(pi) => self.player_heads.get(pi).copied().flatten(),
        }
    }

    #[inline]
    fn set_actor_head(&mut self, actor: BoomSecActor, head: Option<usize>) {
        match actor {
            BoomSecActor::Mobj(idx) => {
                if self.thing_heads.len() <= idx {
                    self.thing_heads.resize(idx + 1, None);
                }
                self.thing_heads[idx] = head;
            }
            BoomSecActor::Player(pi) => {
                if pi < self.player_heads.len() {
                    self.player_heads[pi] = head;
                }
            }
        }
    }

    /// Boom `P_AddSecnode` (`P_MAP.C:1716-1755`): reuse the existing node for
    /// `sector` on the actor thread if present, otherwise add a new node at
    /// the head of both the actor thread and the sector thread.
    fn add_secnode(&mut self, actor: BoomSecActor, sector: usize) {
        let mut cur = self.actor_head(actor);
        while let Some(ni) = cur {
            let node = &mut self.nodes[ni];
            if node.sector == sector {
                node.present = true;
                return;
            }
            cur = node.tnext;
        }

        let node = BoomSecNode {
            sector,
            actor,
            present: true,
            visited: false,
            tprev: None,
            tnext: self.actor_head(actor),
            sprev: None,
            snext: self.sector_head(sector),
        };
        let ni = if let Some(free_idx) = self.free.pop() {
            self.nodes[free_idx] = node;
            free_idx
        } else {
            let ni = self.nodes.len();
            self.nodes.push(node);
            ni
        };

        if let Some(next) = self.nodes[ni].tnext {
            self.nodes[next].tprev = Some(ni);
        }
        self.set_actor_head(actor, Some(ni));

        if let Some(next) = self.nodes[ni].snext {
            self.nodes[next].sprev = Some(ni);
        }
        if sector < self.sector_heads.len() {
            self.sector_heads[sector] = Some(ni);
        }
    }

    /// Boom `P_DelSecnode` (`P_MAP.C:1761-1800`), minus freelist bookkeeping.
    fn remove_node(&mut self, actor: BoomSecActor, ni: usize) {
        let Some(node) = self.nodes.get(ni).copied() else {
            return;
        };
        if let Some(prev) = node.tprev {
            self.nodes[prev].tnext = node.tnext;
        } else if self.actor_head(actor) == Some(ni) {
            self.set_actor_head(actor, node.tnext);
        }
        if let Some(next) = node.tnext {
            self.nodes[next].tprev = node.tprev;
        }
        if let Some(prev) = node.sprev {
            self.nodes[prev].snext = node.snext;
        } else if self.sector_head(node.sector) == Some(ni) {
            if node.sector < self.sector_heads.len() {
                self.sector_heads[node.sector] = node.snext;
            }
        }
        if let Some(next) = node.snext {
            self.nodes[next].sprev = node.sprev;
        }
        self.nodes[ni] = BoomSecNode {
            sector: 0,
            actor,
            present: false,
            visited: false,
            tprev: None,
            tnext: None,
            sprev: None,
            snext: None,
        };
        self.free.push(ni);
    }

    /// Remove every sector node belonging to `actor` (`P_DelSeclist`).
    pub fn clear_actor(&mut self, actor: BoomSecActor) {
        loop {
            let Some(head) = self.actor_head(actor) else {
                break;
            };
            self.remove_node(actor, head);
        }
    }
}

/// Boom `P_CreateSecNodeList` (`P_MAP.C:1858-1920`) for either a mobj or the
/// console player body. Existing nodes are retained so sector threads keep
/// their order; vacated sectors are deleted and new ones added at the head.
fn boom_touch_set_actor(
    level: &mut crate::level::Level,
    actor: BoomSecActor,
    x: Fixed,
    y: Fixed,
    radius: Fixed,
    subsector: usize,
) {
    let bbox = [
        y + radius, // BOXTOP
        y - radius, // BOXBOTTOM
        x - radius, // BOXLEFT
        x + radius, // BOXRIGHT
    ];
    let xl = (bbox[crate::level::BOXLEFT].0 - level.blockmap.orgx.0) >> crate::level::MAPBLOCKSHIFT;
    let xh = (bbox[crate::level::BOXRIGHT].0 - level.blockmap.orgx.0) >> crate::level::MAPBLOCKSHIFT;
    let yl = (bbox[crate::level::BOXBOTTOM].0 - level.blockmap.orgy.0) >> crate::level::MAPBLOCKSHIFT;
    let yh = (bbox[crate::level::BOXTOP].0 - level.blockmap.orgy.0) >> crate::level::MAPBLOCKSHIFT;

    let mut sectors_to_add: Vec<usize> = Vec::new();
    let valid = level.next_valid_count();
    for bx in xl..=xh {
        for by in yl..=yh {
            level.block_lines_iter(bx, by, valid, |_line_idx, ld, _sectors| {
                if bbox[crate::level::BOXRIGHT] <= ld.bbox[crate::level::BOXLEFT]
                    || bbox[crate::level::BOXLEFT] >= ld.bbox[crate::level::BOXRIGHT]
                    || bbox[crate::level::BOXTOP] <= ld.bbox[crate::level::BOXBOTTOM]
                    || bbox[crate::level::BOXBOTTOM] >= ld.bbox[crate::level::BOXTOP]
                {
                    return true;
                }
                if crate::level::box_on_line_side(&bbox, ld) != -1 {
                    return true;
                }
                if let Some(front) = ld.front_sector {
                    sectors_to_add.push(front);
                }
                if let Some(back) = ld.back_sector {
                    sectors_to_add.push(back);
                }
                true
            });
        }
    }
    if let Some(sec) = level.subsectors.get(subsector).map(|ss| ss.sector) {
        sectors_to_add.push(sec);
    }

    if matches!(actor, BoomSecActor::Mobj(_)) {
        // Ensure the per-thing head table exists for this index.
        let head = level.boom_touch.actor_head(actor);
        level.boom_touch.set_actor_head(actor, head);
    }

    // Clear all existing m_thing fields before re-validating sectors.
    let mut cur = level.boom_touch.actor_head(actor);
    while let Some(ni) = cur {
        level.boom_touch.nodes[ni].present = false;
        cur = level.boom_touch.nodes[ni].tnext;
    }

    for sector in sectors_to_add {
        level.boom_touch.add_secnode(actor, sector);
    }

    // Delete nodes for sectors the actor vacated.
    let mut cur = level.boom_touch.actor_head(actor);
    while let Some(ni) = cur {
        let next = level.boom_touch.nodes[ni].tnext;
        if !level.boom_touch.nodes[ni].present {
            level.boom_touch.remove_node(actor, ni);
        }
        cur = next;
    }
}

/// `P_SetThingPosition` hook for Boom mobjs.
pub fn boom_touch_set_mobj(level: &mut crate::level::Level, thing_idx: usize) {
    if thing_idx >= level.things.len() {
        return;
    }
    // Boom 2.02 `P_CreateSecNodeList` writes the global `tmthing` and never
    // restores it, so a spawn inside `PIT_CheckThing` (e.g. a dropped item)
    // leaves `tmthing` pointing at the new thing when the caller resumes.
    level.tmthing = Some(thing_idx);
    let (x, y, radius, subsector) = {
        let t = &level.things[thing_idx];
        (t.x, t.y, t.radius, t.subsector)
    };
    boom_touch_set_actor(
        level,
        BoomSecActor::Mobj(thing_idx),
        x,
        y,
        radius,
        subsector,
    );
}

/// `P_SetThingPosition` hook for the console player body.
pub fn boom_touch_set_player(
    level: &mut crate::level::Level,
    body: &crate::player::PlayerBody,
) {
    let subsector = level.point_in_subsector(body.x, body.y);
    boom_touch_set_actor(
        level,
        BoomSecActor::Player(body.player_index),
        body.x,
        body.y,
        body.radius,
        subsector,
    );
}

/// `P_RemoveMobj` / `P_DelSeclist` hook for Boom mobjs.
pub fn boom_touch_clear_mobj(level: &mut crate::level::Level, thing_idx: usize) {
    level
        .boom_touch
        .clear_actor(BoomSecActor::Mobj(thing_idx));
}

/// Boom `P_SpawnFriction` calculation (`P_SPEC.C:2885-2896`): a special-223
/// linedef's length determines the friction and movefactor for its tagged
/// sectors.
#[inline]
pub fn friction_from_line(dx: Fixed, dy: Fixed) -> (Fixed, i32) {
    let length = crate::level::approx_distance(dx, dy).0 >> FRACBITS;
    let friction_raw = 0x1EB8i32
        .wrapping_mul(length)
        .wrapping_div(0x80)
        .wrapping_add(0xD000);
    let movefactor = if friction_raw > ORIG_FRICTION.0 {
        // ice
        (0x10092i32.wrapping_sub(friction_raw))
            .wrapping_mul(0x70)
            .wrapping_div(0x158)
    } else {
        // mud / sludge
        friction_raw
            .wrapping_sub(0xDB34)
            .wrapping_mul(0xA)
            .wrapping_div(0x80)
    };
    (Fixed(friction_raw), movefactor)
}

/// Boom `P_SpawnSpecials` post-thinker line scan (`P_SPEC.C:2494-2522`):
/// property-transfer lines assign `heightsec` (242), `floorlightsec` (213),
/// `ceilinglightsec` (261), and sky-transfer line (271/272) to all tagged
/// sectors. No thinkers are created.
pub fn spawn_boom_property_lines(level: &mut crate::level::Level) {
    let num_lines = level.lines.len();
    for line_idx in 0..num_lines {
        let ld = level.lines[line_idx];
        if ld.special == 271 || ld.special == 272 {
            for s in level.find_sectors_by_tag(ld.tag) {
                level.sectors[s].sky_line = Some(line_idx);
            }
            continue;
        }
        let target = match ld.special {
            242 | 213 | 261 => ld.special,
            _ => continue,
        };
        if ld.sidenum[0] == NO_INDEX {
            continue;
        }
        let Some(sec) = level
            .sides
            .get(ld.sidenum[0] as usize)
            .map(|s| s.sector)
            .filter(|&s| s < level.sectors.len())
        else {
            continue;
        };
        for s in level.find_sectors_by_tag(ld.tag) {
            match target {
                242 => level.sectors[s].heightsec = Some(sec),
                213 => level.sectors[s].floorlightsec = Some(sec),
                261 => level.sectors[s].ceilinglightsec = Some(sec),
                _ => {}
            }
        }
    }
}

/// Boom `P_SpawnFriction` (`P_SPEC.C:2873-2899`): add one friction thinker
/// per sector matching each special-223 linedef's tag, in line order.
pub fn spawn_boom_friction(level: &mut crate::level::Level) {
    let num_lines = level.lines.len();
    for line_idx in 0..num_lines {
        let ld = level.lines[line_idx];
        if ld.special != 223 {
            continue;
        }
        let (friction, movefactor) = friction_from_line(ld.dx, ld.dy);
        for sector in level.find_sectors_by_tag(ld.tag) {
            let idx = level.friction_thinkers.len();
            level.friction_thinkers.push(FrictionThinker {
                sector,
                friction,
                movefactor,
            });
            level
                .thinker_order
                .push(crate::level::ThinkerRef::Friction(idx));
        }
    }
}

/// Boom `T_Friction` assignment rule: normal friction is always replaced;
/// otherwise the lower friction value wins so mud overrides ice when an
/// actor straddles sectors.
#[inline]
pub const fn friction_can_apply(current: Fixed, new_friction: Fixed) -> bool {
    current.0 == ORIG_FRICTION.0 || new_friction.0 < current.0
}

/// Boom `PIT_CheckThing` (`P_MAP.C:469`) solid-blocking rule for cl9
/// (`demo_compatibility == false`): the blocking thing is solid without
/// `MF_NOCLIP`, and the mover is solid.
#[inline]
pub const fn boom_thing_blocks(mover_flags: u32, thing_flags: u32) -> bool {
    (thing_flags & crate::info::MF_SOLID) != 0
        && (thing_flags & crate::info::MF_NOCLIP) == 0
        && (mover_flags & crate::info::MF_SOLID) != 0
}

/// Boom `P_LineAttack`/`PTR_ShootTraverse` sky-hack bullet-eater rule
/// (`P_MAP.C:1216-1231`). Returns `true` when the shot is swallowed without
/// spawning a puff. In cl9 (`!demo_compatibility`) a two-sided sky wall only
/// swallows the shot when the back ceiling is below the hit point.
#[inline]
pub const fn boom_sky_hack_blocks_shot(
    boom: bool,
    front_sky: bool,
    front_ceiling: Fixed,
    back_sky: bool,
    back_ceiling: Fixed,
    z: Fixed,
) -> bool {
    if !front_sky {
        return false;
    }
    if z.0 > front_ceiling.0 {
        return true;
    }
    back_sky && (!boom || back_ceiling.0 < z.0)
}

/// Boom `P_XYMovement` sky-hack missile rule (`P_MOBJ.C:210-221`). Returns
/// `true` when a blocked missile is silently removed instead of exploded. In
/// cl9 only missiles above the back ceiling are removed.
#[inline]
pub const fn boom_sky_missile_removed(
    boom: bool,
    back_sky: bool,
    back_ceiling: Fixed,
    mo_z: Fixed,
) -> bool {
    back_sky && (!boom || mo_z.0 > back_ceiling.0)
}

/// Apply friction to one player body (active or stashed).
fn apply_player_friction(
    level: &mut crate::level::Level,
    active_body: &mut crate::player::PlayerBody,
    pi: usize,
    friction: Fixed,
    movefactor: i32,
) {
    if active_body.player_index == pi {
        active_body.friction = friction;
        active_body.movefactor = movefactor;
    } else if let Some(pb) = level.pbodies.get_mut(pi).and_then(|p| p.as_mut()) {
        pb.friction = friction;
        pb.movefactor = movefactor;
    }
}

/// Boom `T_Friction` (`P_SPEC.C:2823-2867`).
pub fn tick_friction(
    level: &mut crate::level::Level,
    body: &mut crate::player::PlayerBody,
    idx: usize,
) {
    if !level.boom.variable_friction_active() {
        return;
    }
    let Some(f) = level.friction_thinkers.get(idx).copied() else {
        return;
    };
    let Some(sec) = level.sectors.get(f.sector) else {
        return;
    };
    if (sec.special & FRICTION_MASK) == 0 {
        return;
    }
    let floor_height = sec.floor_height;

    let mut node_idx = level.boom_touch.sector_head(f.sector);
    while let Some(ni) = node_idx {
        let (actor, next) = {
            let node = &level.boom_touch.nodes[ni];
            (node.actor, node.snext)
        };
        match actor {
            BoomSecActor::Player(pi) => {
                let Some((z, no_friction, cur_friction)) = ({
                    if body.player_index == pi {
                        Some((
                            body.z,
                            crate::cheats::player_noclip(body),
                            body.friction,
                        ))
                    } else {
                        level.pbodies.get(pi).and_then(|p| p.as_ref()).map(|pb| {
                            (pb.z, crate::cheats::player_noclip(pb), pb.friction)
                        })
                    }
                }) else {
                    node_idx = next;
                    continue;
                };
                if !no_friction
                    && z <= floor_height
                    && friction_can_apply(cur_friction, f.friction)
                {
                    apply_player_friction(level, body, pi, f.friction, f.movefactor);
                }
            }
            BoomSecActor::Mobj(mi) => {
                if mi >= level.things.len() {
                    node_idx = next;
                    continue;
                }
                let player_owner = level
                    .player_mobj
                    .iter()
                    .position(|m| *m == Some(mi));
                let is_voodoo = level.things[mi].is_voodoo_doll;
                if player_owner.is_none() && !is_voodoo {
                    node_idx = next;
                    continue;
                }
                let (flags, z, cur_friction) = {
                    let mo = &level.things[mi];
                    (mo.flags, mo.z, mo.friction)
                };
                if (flags & (crate::info::MF_NOGRAVITY | crate::info::MF_NOCLIP)) == 0
                    && z <= floor_height
                    && friction_can_apply(cur_friction, f.friction)
                {
                    {
                        let mo = &mut level.things[mi];
                        mo.friction = f.friction;
                        mo.movefactor = f.movefactor;
                    }
                    if let Some(pi) = player_owner {
                        apply_player_friction(level, body, pi, f.friction, f.movefactor);
                    }
                }
            }
        }
        node_idx = next;
    }
}

/// Boom `special_e` (`P_SPEC.H`): independent sector thinker classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectorClass {
    Floor,
    Ceiling,
    Lighting,
}

/// Boom `P_SectorActive` (`P_SPEC.C:933`) for cl9 (`demo_compatibility`
/// permanently false): only an active thinker of the same class blocks a new
/// one. Vanilla paths keep using `Sector::has_special_data`.
pub fn sector_active(level: &crate::level::Level, class: SectorClass, sec: usize) -> bool {
    use crate::lights::LightThinker;
    match class {
        SectorClass::Floor => {
            level
                .floors
                .iter()
                .any(|f| f.active && f.sector == sec)
                || level.plats.iter().any(|p| p.active && p.sector == sec)
                || level
                    .elevators
                    .iter()
                    .any(|e| e.active && e.sector == sec)
        }
        SectorClass::Ceiling => {
            level
                .ceilings
                .iter()
                .any(|c| c.active && c.sector == sec)
                || level.doors.iter().any(|d| d.active && d.sector == sec)
                || level
                    .elevators
                    .iter()
                    .any(|e| e.active && e.sector == sec)
        }
        SectorClass::Lighting => level.lights.iter().any(|l| match l {
            LightThinker::FireFlicker { sector, .. }
            | LightThinker::LightFlash { sector, .. }
            | LightThinker::StrobeFlash { sector, .. }
            | LightThinker::Glow { sector, .. } => *sector == sec,
        }),
    }
}

/// Boom `P_CheckTag` (`P_SPEC.C:964`): in cl9 zero tags are allowed only for
/// the manually activated, lighting, teleporter, exit, and wall-scroll types.
pub fn check_tag(compatibility: bool, special: i16, tag: i16) -> bool {
    if compatibility || tag != 0 {
        return true;
    }
    matches!(
        special,
        1 | 26 | 27 | 28 | 31 | 32 | 33 | 34 | 117 | 118
            | 139 | 170 | 79 | 35 | 138 | 171 | 81 | 13 | 192 | 169 | 80
            | 12 | 194 | 173 | 157 | 104 | 193 | 172 | 156 | 17
            | 195 | 174 | 97 | 39 | 126 | 125 | 210 | 209 | 208 | 207
            | 11 | 52 | 197 | 51 | 124 | 198
            | 48 | 85
    )
}

/// Boom `P_IsSecret` (`P_SPEC.C:1057`): active secret sector type.
#[inline]
pub fn is_secret(sec: &crate::level::Sector) -> bool {
    sec.special == 9 || (sec.special & SECRET_MASK) != 0
}

/// Boom `P_WasSecret` (`P_SPEC.C:1071`): original secret sector type.
#[inline]
pub fn was_secret(sec: &crate::level::Sector) -> bool {
    sec.oldspecial == 9 || (sec.oldspecial & SECRET_MASK) != 0
}

/// Boom `P_PlayerInSpecialSector` (`P_SPEC.C:2147`) for cl9: regular sector
/// types below 32 and generalized damage/secret types above 31.
pub fn player_in_special_sector(
    level: &mut crate::level::Level,
    body: &mut crate::player::PlayerBody,
    sec_idx: usize,
    rng: &mut crate::rng::DoomRng,
) {
    if sec_idx >= level.sectors.len() {
        return;
    }
    if body.z != level.sectors[sec_idx].floor_height {
        return;
    }

    let special = level.sectors[sec_idx].special;
    if special < 32 {
        match special {
            5 => {
                if body.ironfeet_tics == 0 && (level.level_time & 0x1f) == 0 {
                    crate::inter::damage_mobj(
                        level,
                        body,
                        crate::things::TargetRef::Player(body.player_index),
                        None,
                        None,
                        10,
                        rng,
                    );
                }
            }
            7 => {
                if body.ironfeet_tics == 0 && (level.level_time & 0x1f) == 0 {
                    crate::inter::damage_mobj(
                        level,
                        body,
                        crate::things::TargetRef::Player(body.player_index),
                        None,
                        None,
                        5,
                        rng,
                    );
                }
            }
            4 | 16 => {
                if body.ironfeet_tics == 0
                    || level.p_random(rng, PrClass::PrSlimehurt) < 5
                {
                    if (level.level_time & 0x1f) == 0 {
                        crate::inter::damage_mobj(
                            level,
                            body,
                            crate::things::TargetRef::Player(body.player_index),
                            None,
                            None,
                            20,
                            rng,
                        );
                    }
                }
            }
            9 => {
                body.secret_count += 1;
                level.sectors[sec_idx].special = 0;
            }
            11 => {
                if level.boom.compatibility {
                    body.cheats &= !crate::cheats::CF_GODMODE;
                }
                if (level.level_time & 0x1f) == 0 {
                    crate::inter::damage_mobj(
                        level,
                        body,
                        crate::things::TargetRef::Player(body.player_index),
                        None,
                        None,
                        20,
                        rng,
                    );
                }
                if body.health <= 10 {
                    level.exit_requested = Some(crate::intermission::ExitKind::Normal);
                }
            }
            _ => {}
        }
    } else {
        match (special & DAMAGE_MASK) >> DAMAGE_SHIFT {
            0 => {}
            1 => {
                if body.ironfeet_tics == 0 && (level.level_time & 0x1f) == 0 {
                    crate::inter::damage_mobj(
                        level,
                        body,
                        crate::things::TargetRef::Player(body.player_index),
                        None,
                        None,
                        5,
                        rng,
                    );
                }
            }
            2 => {
                if body.ironfeet_tics == 0 && (level.level_time & 0x1f) == 0 {
                    crate::inter::damage_mobj(
                        level,
                        body,
                        crate::things::TargetRef::Player(body.player_index),
                        None,
                        None,
                        10,
                        rng,
                    );
                }
            }
            3 => {
                if body.ironfeet_tics == 0
                    || level.p_random(rng, PrClass::PrSlimehurt) < 5
                {
                    if (level.level_time & 0x1f) == 0 {
                        crate::inter::damage_mobj(
                            level,
                            body,
                            crate::things::TargetRef::Player(body.player_index),
                            None,
                            None,
                            20,
                            rng,
                        );
                    }
                }
            }
            _ => {}
        }
        if (special & SECRET_MASK) != 0 {
            body.secret_count += 1;
            let mut next = special & !SECRET_MASK;
            if next < 32 {
                next = 0;
            }
            level.sectors[sec_idx].special = next;
        }
    }
}

// ---------------------------------------------------------------------------
// Boom generalized linedefs (`P_SPEC.H`, `P_GENLIN.C`)
// ---------------------------------------------------------------------------

pub const GEN_CRUSHER_BASE: u16 = 0x2F80;
pub const GEN_STAIRS_BASE: u16 = 0x3000;
pub const GEN_LIFT_BASE: u16 = 0x3400;
pub const GEN_LOCKED_BASE: u16 = 0x3800;
pub const GEN_DOOR_BASE: u16 = 0x3C00;
pub const GEN_CEILING_BASE: u16 = 0x4000;
pub const GEN_FLOOR_BASE: u16 = 0x6000;

const TRIGGER_TYPE: u16 = 0x0007;
const TRIG_WALK_ONCE: u16 = 0;
const TRIG_WALK_MANY: u16 = 1;
const TRIG_SWITCH_ONCE: u16 = 2;
const TRIG_SWITCH_MANY: u16 = 3;
const TRIG_GUN_ONCE: u16 = 4;
const TRIG_GUN_MANY: u16 = 5;
const TRIG_PUSH_ONCE: u16 = 6;
const TRIG_PUSH_MANY: u16 = 7;

const FLOOR_CRUSH: u16 = 0x1000;
const FLOOR_CHANGE: u16 = 0x0C00;
const FLOOR_TARGET: u16 = 0x0380;
const FLOOR_DIRECTION: u16 = 0x0040;
const FLOOR_MODEL: u16 = 0x0020;
const FLOOR_SPEED: u16 = 0x0018;

const CEILING_CRUSH: u16 = 0x1000;
const CEILING_CHANGE: u16 = 0x0C00;
const CEILING_TARGET: u16 = 0x0380;
const CEILING_DIRECTION: u16 = 0x0040;
const CEILING_MODEL: u16 = 0x0020;
const CEILING_SPEED: u16 = 0x0018;

const LIFT_TARGET: u16 = 0x0300;
const LIFT_DELAY: u16 = 0x00C0;
const LIFT_MONSTER: u16 = 0x0020;
const LIFT_SPEED: u16 = 0x0018;

const STAIR_IGNORE: u16 = 0x0200;
const STAIR_DIRECTION: u16 = 0x0100;
const STAIR_STEP: u16 = 0x00C0;
const STAIR_MONSTER: u16 = 0x0020;
const STAIR_SPEED: u16 = 0x0018;

const CRUSHER_SILENT: u16 = 0x0040;
const CRUSHER_MONSTER: u16 = 0x0020;
const CRUSHER_SPEED: u16 = 0x0018;

const DOOR_DELAY: u16 = 0x0300;
const DOOR_MONSTER: u16 = 0x0080;
const DOOR_KIND: u16 = 0x0060;
const DOOR_SPEED: u16 = 0x0018;

const LOCKED_NKEYS: u16 = 0x0200;
const LOCKED_KEY: u16 = 0x01C0;
const LOCKED_KIND: u16 = 0x0020;
const LOCKED_SPEED: u16 = 0x0018;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GenLineFunc {
    Floor,
    Ceiling,
    Door,
    LockedDoor,
    Lift,
    Stairs,
    Crusher,
}

fn run_gen_line(
    level: &mut Level,
    line_idx: usize,
    func: GenLineFunc,
    rng: &mut DoomRng,
) -> bool {
    match func {
        GenLineFunc::Floor => ev_do_gen_floor(level, line_idx),
        GenLineFunc::Ceiling => ev_do_gen_ceiling(level, line_idx),
        GenLineFunc::Door => ev_do_gen_door(level, line_idx),
        GenLineFunc::LockedDoor => ev_do_gen_locked_door(level, line_idx),
        GenLineFunc::Lift => ev_do_gen_lift(level, line_idx, rng),
        GenLineFunc::Stairs => ev_do_gen_stairs(level, line_idx),
        GenLineFunc::Crusher => ev_do_gen_crusher(level, line_idx),
    }
}

fn gen_lock_fail(
    level: &mut Level,
    message: &mut Option<MessageKey>,
    key: MessageKey,
) -> bool {
    *message = Some(key);
    level.emit_sound(SfxId::Oof, crate::sound::SoundOrigin::Player);
    false
}

/// Boom `P_CanUnlockGenDoor` (`P_SPEC.C:784-920`): checks key cards/skulls
/// against a generalized locked door and emits the exact `PD_*` message.
pub fn can_unlock_gen_door(
    level: &mut Level,
    special: i16,
    cards: &[bool; 6],
    message: &mut Option<MessageKey>,
) -> bool {
    use crate::things::{
        IT_BLUECARD, IT_BLUESKULL, IT_REDCARD, IT_REDSKULL, IT_YELLOWCARD, IT_YELLOWSKULL,
    };
    let su = special as u16;
    let skulliscard = (su & LOCKED_NKEYS) != 0;
    let kind = (su & LOCKED_KEY) >> 6;
    let red = cards[IT_REDCARD];
    let blue = cards[IT_BLUECARD];
    let yellow = cards[IT_YELLOWCARD];
    let red_skull = cards[IT_REDSKULL];
    let blue_skull = cards[IT_BLUESKULL];
    let yellow_skull = cards[IT_YELLOWSKULL];

    match kind {
        0 => {
            if !red && !red_skull && !blue && !blue_skull && !yellow && !yellow_skull {
                return gen_lock_fail(level, message, MessageKey::GenDoorAny);
            }
        }
        1 => {
            if !red && (!skulliscard || !red_skull) {
                let key = if skulliscard {
                    MessageKey::RedDoor
                } else {
                    MessageKey::GenDoorRedCard
                };
                return gen_lock_fail(level, message, key);
            }
        }
        2 => {
            if !blue && (!skulliscard || !blue_skull) {
                let key = if skulliscard {
                    MessageKey::BlueDoor
                } else {
                    MessageKey::GenDoorBlueCard
                };
                return gen_lock_fail(level, message, key);
            }
        }
        3 => {
            if !yellow && (!skulliscard || !yellow_skull) {
                let key = if skulliscard {
                    MessageKey::YellowDoor
                } else {
                    MessageKey::GenDoorYellowCard
                };
                return gen_lock_fail(level, message, key);
            }
        }
        4 => {
            if !red_skull && (!skulliscard || !red) {
                let key = if skulliscard {
                    MessageKey::RedDoor
                } else {
                    MessageKey::GenDoorRedSkull
                };
                return gen_lock_fail(level, message, key);
            }
        }
        5 => {
            if !blue_skull && (!skulliscard || !blue) {
                let key = if skulliscard {
                    MessageKey::BlueDoor
                } else {
                    MessageKey::GenDoorBlueSkull
                };
                return gen_lock_fail(level, message, key);
            }
        }
        6 => {
            if !yellow_skull && (!skulliscard || !yellow) {
                let key = if skulliscard {
                    MessageKey::YellowDoor
                } else {
                    MessageKey::GenDoorYellowSkull
                };
                return gen_lock_fail(level, message, key);
            }
        }
        7 => {
            if !skulliscard
                && (!red || !red_skull || !blue || !blue_skull || !yellow || !yellow_skull)
            {
                return gen_lock_fail(level, message, MessageKey::GenDoorAll6);
            }
            if skulliscard
                && ((!red && !red_skull)
                    || (!blue && !blue_skull)
                    || (!yellow && !yellow_skull))
            {
                return gen_lock_fail(level, message, MessageKey::GenDoorAll3);
            }
        }
        _ => {}
    }
    true
}

fn gen_floor_speed(sped: u16) -> Fixed {
    match sped {
        0 => FLOORSPEED,
        1 => Fixed(FLOORSPEED.0 * 2),
        2 => Fixed(FLOORSPEED.0 * 4),
        3 => Fixed(FLOORSPEED.0 * 8),
        _ => FLOORSPEED,
    }
}

fn gen_ceiling_speed(sped: u16) -> Fixed {
    match sped {
        0 => CEILSPEED,
        1 => Fixed(CEILSPEED.0 * 2),
        2 => Fixed(CEILSPEED.0 * 4),
        3 => Fixed(CEILSPEED.0 * 8),
        _ => CEILSPEED,
    }
}

fn gen_plat_speed(sped: u16) -> Fixed {
    match sped {
        0 => Fixed(PLATSPEED.0 * 2),
        1 => Fixed(PLATSPEED.0 * 4),
        2 => Fixed(PLATSPEED.0 * 8),
        3 => Fixed(PLATSPEED.0 * 16),
        _ => PLATSPEED,
    }
}

fn gen_door_speed(sped: u16) -> Fixed {
    match sped {
        0 => VDOORSPEED,
        1 => Fixed(VDOORSPEED.0 * 2),
        2 => Fixed(VDOORSPEED.0 * 4),
        3 => Fixed(VDOORSPEED.0 * 8),
        _ => VDOORSPEED,
    }
}

fn spawn_gen_floor(level: &mut Level, line_idx: usize, sec_idx: usize) {
    let line = level.lines[line_idx];
    let value = (line.special as u16).wrapping_sub(GEN_FLOOR_BASE);
    let crush = CrushMode::from_bool((value & FLOOR_CRUSH) != 0);
    let change = (value & FLOOR_CHANGE) >> 10;
    let target = (value & FLOOR_TARGET) >> 7;
    let direction = if (value & FLOOR_DIRECTION) != 0 { 1 } else { -1 };
    let numeric_model = (value & FLOOR_MODEL) != 0;
    let speed = gen_floor_speed((value & FLOOR_SPEED) >> 3);

    let (sec_floor, sec_ceil, sec_special, sec_oldspecial, sec_floor_pic) = {
        let s = &level.sectors[sec_idx];
        (
            s.floor_height,
            s.ceiling_height,
            s.special,
            s.oldspecial,
            s.floor_pic,
        )
    };

    let mut new_special = sec_special;
    let mut new_oldspecial = sec_oldspecial;
    let mut texture = sec_floor_pic;
    let mut floor_type = FloorType::GenFloor;

    let dest_height = match target {
        0 => level.find_highest_floor_surrounding(sec_idx),
        1 => level.find_lowest_floor_surrounding(sec_idx),
        2 => {
            if direction == 1 {
                level.find_next_highest_floor(sec_idx, sec_floor)
            } else {
                level.find_next_lowest_floor(sec_idx, sec_floor)
            }
        }
        3 => level.find_lowest_ceiling_surrounding(sec_idx),
        4 => sec_ceil,
        5 => {
            let shortest_units =
                level.find_shortest_texture_around(sec_idx).0 >> FRACBITS;
            let mut dest_units = (sec_floor.0 >> FRACBITS) + direction * shortest_units;
            if dest_units > 32000 {
                dest_units = 32000;
            }
            if dest_units < -32000 {
                dest_units = -32000;
            }
            Fixed(dest_units << FRACBITS)
        }
        6 => Fixed(sec_floor.0.wrapping_add(direction * 24 * FRACUNIT)),
        7 => Fixed(sec_floor.0.wrapping_add(direction * 32 * FRACUNIT)),
        _ => sec_floor,
    };

    if change != 0 {
        if numeric_model {
            let model = if target == 3 || target == 4 {
                level.find_model_ceiling_sector(dest_height, sec_idx)
            } else {
                level.find_model_floor_sector(dest_height, sec_idx)
            };
            if let Some(m) = model {
                texture = level.sectors[m].floor_pic;
                match change {
                    1 => {
                        new_special = 0;
                        new_oldspecial = 0;
                        floor_type = FloorType::GenFloorChg0;
                    }
                    2 => floor_type = FloorType::GenFloorChg,
                    3 => {
                        new_special = level.sectors[m].special;
                        new_oldspecial = level.sectors[m].oldspecial;
                        floor_type = FloorType::GenFloorChgT;
                    }
                    _ => {}
                }
            }
        } else if let Some(front) = line.front_sector {
            texture = level.sectors[front].floor_pic;
            match change {
                1 => {
                    new_special = 0;
                    new_oldspecial = 0;
                    floor_type = FloorType::GenFloorChg0;
                }
                2 => floor_type = FloorType::GenFloorChg,
                3 => {
                    new_special = level.sectors[front].special;
                    new_oldspecial = level.sectors[front].oldspecial;
                    floor_type = FloorType::GenFloorChgT;
                }
                _ => {}
            }
        }
    }

    level.sectors[sec_idx].has_special_data = true;
    let idx = level.floors.len();
    level.floors.push(FloorThinker {
        sector: sec_idx,
        floor_type,
        crush,
        direction,
        speed,
        dest_height,
        new_special,
        new_oldspecial,
        texture,
        active: true,
    });
    level.thinker_order.push(ThinkerRef::Floor(idx));
}

/// Boom `EV_DoGenFloor` (`P_GENLIN.C:62-236`).
pub fn ev_do_gen_floor(level: &mut Level, line_idx: usize) -> bool {
    let line = level.lines[line_idx];
    let value = (line.special as u16).wrapping_sub(GEN_FLOOR_BASE);
    let trig = (value & TRIGGER_TYPE) >> 0;
    let manual = trig == TRIG_PUSH_ONCE || trig == TRIG_PUSH_MANY;
    let mut rtn = false;

    if manual {
        let Some(sec) = line.back_sector else {
            return false;
        };
        if sector_active(level, SectorClass::Floor, sec) {
            return false;
        }
        spawn_gen_floor(level, line_idx, sec);
        return true;
    }

    let matching = level.find_sectors_by_tag(line.tag);
    for sec in matching {
        if sector_active(level, SectorClass::Floor, sec) {
            continue;
        }
        rtn = true;
        spawn_gen_floor(level, line_idx, sec);
    }
    rtn
}

fn spawn_gen_ceiling(level: &mut Level, line_idx: usize, sec_idx: usize) {
    let line = level.lines[line_idx];
    let value = (line.special as u16).wrapping_sub(GEN_CEILING_BASE);
    let crush = (value & CEILING_CRUSH) != 0;
    let change = (value & CEILING_CHANGE) >> 10;
    let target = (value & CEILING_TARGET) >> 7;
    let direction = if (value & CEILING_DIRECTION) != 0 { 1 } else { -1 };
    let numeric_model = (value & CEILING_MODEL) != 0;
    let speed = gen_ceiling_speed((value & CEILING_SPEED) >> 3);

    let (sec_floor, sec_ceil, sec_tag, sec_special, sec_oldspecial, sec_ceiling_pic) = {
        let s = &level.sectors[sec_idx];
        (
            s.floor_height,
            s.ceiling_height,
            s.tag,
            s.special,
            s.oldspecial,
            s.ceiling_pic,
        )
    };

    let mut new_special = sec_special;
    let mut new_oldspecial = sec_oldspecial;
    let mut texture = sec_ceiling_pic;
    let mut ceiling_type = CeilingType::GenCeiling;

    let targ_height = match target {
        0 => level.find_highest_ceiling_surrounding(sec_idx),
        1 => level.find_lowest_ceiling_surrounding(sec_idx),
        2 => {
            if direction == 1 {
                level.find_next_highest_ceiling(sec_idx, sec_ceil)
            } else {
                level.find_next_lowest_ceiling(sec_idx, sec_ceil)
            }
        }
        3 => level.find_highest_floor_surrounding(sec_idx),
        4 => sec_floor,
        5 => {
            let shortest_units = level.find_shortest_upper_around(sec_idx).0 >> FRACBITS;
            let mut dest_units = (sec_ceil.0 >> FRACBITS) + direction * shortest_units;
            if dest_units > 32000 {
                dest_units = 32000;
            }
            if dest_units < -32000 {
                dest_units = -32000;
            }
            Fixed(dest_units << FRACBITS)
        }
        6 => Fixed(sec_ceil.0.wrapping_add(direction * 24 * FRACUNIT)),
        7 => Fixed(sec_ceil.0.wrapping_add(direction * 32 * FRACUNIT)),
        _ => sec_ceil,
    };

    if change != 0 {
        if numeric_model {
            let model = if target == 3 || target == 4 {
                level.find_model_floor_sector(targ_height, sec_idx)
            } else {
                level.find_model_ceiling_sector(targ_height, sec_idx)
            };
            if let Some(m) = model {
                texture = level.sectors[m].ceiling_pic;
                match change {
                    1 => {
                        new_special = 0;
                        new_oldspecial = 0;
                        ceiling_type = CeilingType::GenCeilingChg0;
                    }
                    2 => ceiling_type = CeilingType::GenCeilingChg,
                    3 => {
                        new_special = level.sectors[m].special;
                        new_oldspecial = level.sectors[m].oldspecial;
                        ceiling_type = CeilingType::GenCeilingChgT;
                    }
                    _ => {}
                }
            }
        } else if let Some(front) = line.front_sector {
            texture = level.sectors[front].ceiling_pic;
            match change {
                1 => {
                    new_special = 0;
                    new_oldspecial = 0;
                    ceiling_type = CeilingType::GenCeilingChg0;
                }
                2 => ceiling_type = CeilingType::GenCeilingChg,
                3 => {
                    new_special = level.sectors[front].special;
                    new_oldspecial = level.sectors[front].oldspecial;
                    ceiling_type = CeilingType::GenCeilingChgT;
                }
                _ => {}
            }
        }
    }

    let (top_height, bottom_height) = if direction == 1 {
        (targ_height, sec_ceil)
    } else {
        (sec_ceil, targ_height)
    };

    level.sectors[sec_idx].has_special_data = true;
    let idx = level.ceilings.len();
    level.ceilings.push(CeilingThinker {
        sector: sec_idx,
        ceiling_type,
        bottom_height,
        top_height,
        speed,
        old_speed: speed,
        crush,
        direction,
        old_direction: direction,
        new_special,
        new_oldspecial,
        texture,
        tag: sec_tag,
        active: true,
    });
    level.thinker_order.push(ThinkerRef::Ceiling(idx));
}

/// Boom `EV_DoGenCeiling` (`P_GENLIN.C:247-474`).
pub fn ev_do_gen_ceiling(level: &mut Level, line_idx: usize) -> bool {
    let line = level.lines[line_idx];
    let value = (line.special as u16).wrapping_sub(GEN_CEILING_BASE);
    let trig = value & TRIGGER_TYPE;
    let manual = trig == TRIG_PUSH_ONCE || trig == TRIG_PUSH_MANY;
    let mut rtn = false;

    if manual {
        let Some(sec) = line.back_sector else {
            return false;
        };
        if sector_active(level, SectorClass::Ceiling, sec) {
            return false;
        }
        spawn_gen_ceiling(level, line_idx, sec);
        return true;
    }

    let matching = level.find_sectors_by_tag(line.tag);
    for sec in matching {
        if sector_active(level, SectorClass::Ceiling, sec) {
            continue;
        }
        rtn = true;
        spawn_gen_ceiling(level, line_idx, sec);
    }
    rtn
}

fn spawn_gen_lift(
    level: &mut Level,
    line_idx: usize,
    sec_idx: usize,
    rng: &mut DoomRng,
) {
    let line = level.lines[line_idx];
    let value = (line.special as u16).wrapping_sub(GEN_LIFT_BASE);
    let target = (value & LIFT_TARGET) >> 8;
    let delay = (value & LIFT_DELAY) >> 6;
    let speed = gen_plat_speed((value & LIFT_SPEED) >> 3);
    let sec_floor = level.sectors[sec_idx].floor_height;

    let mut plat_type = PlatType::GenLift;
    let mut low = sec_floor;
    let mut high = sec_floor;
    let mut status = PlatStatus::Down;
    match target {
        0 => {
            low = level.find_lowest_floor_surrounding(sec_idx);
            if low > sec_floor {
                low = sec_floor;
            }
        }
        1 => {
            low = level.find_next_lowest_floor(sec_idx, sec_floor);
        }
        2 => {
            low = level.find_lowest_ceiling_surrounding(sec_idx);
            if low > sec_floor {
                low = sec_floor;
            }
        }
        3 => {
            plat_type = PlatType::GenPerpetual;
            low = level.find_lowest_floor_surrounding(sec_idx);
            if low > sec_floor {
                low = sec_floor;
            }
            high = level.find_highest_floor_surrounding(sec_idx);
            if high < sec_floor {
                high = sec_floor;
            }
            let r = (level.p_random(rng, PrClass::PrGenlift) & 1) != 0;
            status = if r {
                PlatStatus::Down
            } else {
                PlatStatus::Up
            };
        }
        _ => {}
    }

    let wait = match delay {
        0 => 35,
        1 => PLATWAIT * 35,
        2 => 5 * 35,
        3 => 10 * 35,
        _ => PLATWAIT * 35,
    };

    level.sectors[sec_idx].has_special_data = true;
    let idx = level.plats.len();
    level.plats.push(PlatThinker {
        sector: sec_idx,
        plat_type,
        status,
        old_status: status,
        speed,
        low,
        high,
        wait,
        count: 0,
        crush: false,
        tag: line.tag,
        active: true,
    });
    level.thinker_order.push(ThinkerRef::Plat(idx));
    let origin = level.sector_sound_origin(sec_idx);
    level.emit_sound(SfxId::Pstart, origin);
}

/// Boom `EV_DoGenLift` (`P_GENLIN.C:488-624`).
pub fn ev_do_gen_lift(level: &mut Level, line_idx: usize, rng: &mut DoomRng) -> bool {
    let line = level.lines[line_idx];
    let value = (line.special as u16).wrapping_sub(GEN_LIFT_BASE);
    let target = (value & LIFT_TARGET) >> 8;
    let trig = value & TRIGGER_TYPE;
    let manual = trig == TRIG_PUSH_ONCE || trig == TRIG_PUSH_MANY;

    if target == 3 {
        for p in &mut level.plats {
            if p.active && p.tag == line.tag && p.status == PlatStatus::InStasis {
                p.status = p.old_status;
            }
        }
    }

    let mut rtn = false;
    if manual {
        let Some(sec) = line.back_sector else {
            return false;
        };
        if sector_active(level, SectorClass::Floor, sec) {
            return false;
        }
        spawn_gen_lift(level, line_idx, sec, rng);
        return true;
    }

    let matching = level.find_sectors_by_tag(line.tag);
    for sec in matching {
        if sector_active(level, SectorClass::Floor, sec) {
            continue;
        }
        rtn = true;
        spawn_gen_lift(level, line_idx, sec, rng);
    }
    rtn
}

fn spawn_gen_stair_step(
    level: &mut Level,
    sec_idx: usize,
    direction: i32,
    speed: Fixed,
    dest_height: Fixed,
) {
    level.sectors[sec_idx].has_special_data = true;
    let idx = level.floors.len();
    level.floors.push(FloorThinker {
        sector: sec_idx,
        floor_type: FloorType::GenBuildStair,
        crush: CrushMode::None,
        direction,
        speed,
        dest_height,
        new_special: 0,
        new_oldspecial: 0,
        texture: [0; 8],
        active: true,
    });
    level.thinker_order.push(ThinkerRef::Floor(idx));
}

/// Boom `EV_DoGenStairs` (`P_GENLIN.C:639-858`). cl9 has
/// `demo_compatibility == false`, so the step height is advanced only after
/// the active/lock check and manual triggers skip the direction-bit toggle.
pub fn ev_do_gen_stairs(level: &mut Level, line_idx: usize) -> bool {
    let line = level.lines[line_idx];
    let value = (line.special as u16).wrapping_sub(GEN_STAIRS_BASE);
    let ignore = (value & STAIR_IGNORE) != 0;
    let direction = if (value & STAIR_DIRECTION) != 0 { 1 } else { -1 };
    let step = (value & STAIR_STEP) >> 6;
    let speed = match (value & STAIR_SPEED) >> 3 {
        0 => Fixed(FLOORSPEED.0 / 4),
        1 => Fixed(FLOORSPEED.0 / 2),
        2 => Fixed(FLOORSPEED.0 * 2),
        3 => Fixed(FLOORSPEED.0 * 4),
        _ => Fixed(FLOORSPEED.0 / 4),
    };
    let stairsize = match step {
        0 => Fixed(4 * FRACUNIT),
        1 => Fixed(8 * FRACUNIT),
        2 => Fixed(16 * FRACUNIT),
        3 => Fixed(24 * FRACUNIT),
        _ => Fixed(4 * FRACUNIT),
    };
    let trig = value & TRIGGER_TYPE;
    let manual = trig == TRIG_PUSH_ONCE || trig == TRIG_PUSH_MANY;
    let mut rtn = false;

    let mut tagged_starts = if manual {
        let Some(sec) = line.back_sector else {
            return false;
        };
        vec![sec]
    } else {
        level.find_sectors_by_tag(line.tag)
    };

    for start_sec in tagged_starts.drain(..) {
        if sector_active(level, SectorClass::Floor, start_sec)
            || level.sectors[start_sec].stairlock != 0
        {
            if manual {
                return rtn;
            }
            continue;
        }
        rtn = true;
        let texture = level.sectors[start_sec].floor_pic;
        let mut sec = start_sec;
        let mut height = Fixed(
            level.sectors[sec]
                .floor_height
                .0
                .wrapping_add(direction * stairsize.0),
        );
        spawn_gen_stair_step(level, sec, direction, speed, height);
        level.sectors[sec].stairlock = -2;
        level.sectors[sec].next_sec = -1;
        level.sectors[sec].prev_sec = -1;

        loop {
            let mut ok = false;
            let num_lines = level.sectors[sec].lines.len();
            for i in 0..num_lines {
                let li = level.sectors[sec].lines[i];
                let ld = level.lines[li];
                let Some(back) = ld.back_sector else {
                    continue;
                };
                if ld.front_sector != Some(sec) {
                    continue;
                }
                let newsec = back;
                if !ignore && level.sectors[newsec].floor_pic != texture {
                    continue;
                }
                if sector_active(level, SectorClass::Floor, newsec)
                    || level.sectors[newsec].stairlock != 0
                {
                    continue;
                }
                // cl9 (`!demo_compatibility`): height increases after the
                // active/lock check (`P_GENLIN.C:756-763`).
                height = Fixed(height.0.wrapping_add(direction * stairsize.0));

                level.sectors[sec].next_sec = newsec as i32;
                level.sectors[newsec].prev_sec = sec as i32;
                level.sectors[newsec].next_sec = -1;
                level.sectors[newsec].stairlock = -2;
                spawn_gen_stair_step(level, newsec, direction, speed, height);
                sec = newsec;
                ok = true;
                break;
            }
            if !ok {
                break;
            }
        }

        if manual {
            return rtn;
        }
    }

    if rtn {
        level.lines[line_idx].special ^= STAIR_DIRECTION as i16;
    }
    rtn
}

fn spawn_gen_crusher(level: &mut Level, line_idx: usize, sec_idx: usize) {
    let line = level.lines[line_idx];
    let value = (line.special as u16).wrapping_sub(GEN_CRUSHER_BASE);
    let silent = (value & CRUSHER_SILENT) != 0;
    let speed = gen_ceiling_speed((value & CRUSHER_SPEED) >> 3);
    let (sec_floor, sec_ceil, sec_tag, sec_special, sec_ceiling_pic) = {
        let s = &level.sectors[sec_idx];
        (
            s.floor_height,
            s.ceiling_height,
            s.tag,
            s.special,
            s.ceiling_pic,
        )
    };

    level.sectors[sec_idx].has_special_data = true;
    let idx = level.ceilings.len();
    level.ceilings.push(CeilingThinker {
        sector: sec_idx,
        ceiling_type: if silent {
            CeilingType::GenSilentCrusher
        } else {
            CeilingType::GenCrusher
        },
        bottom_height: Fixed(sec_floor.0.wrapping_add(8 * FRACUNIT)),
        top_height: sec_ceil,
        speed,
        old_speed: speed,
        crush: true,
        direction: -1,
        old_direction: -1,
        new_special: sec_special,
        new_oldspecial: 0,
        texture: sec_ceiling_pic,
        tag: sec_tag,
        active: true,
    });
    level.thinker_order.push(ThinkerRef::Ceiling(idx));
}

/// Boom `EV_DoGenCrusher` (`P_GENLIN.C:875-994`).
pub fn ev_do_gen_crusher(level: &mut Level, line_idx: usize) -> bool {
    let line = level.lines[line_idx];
    let value = (line.special as u16).wrapping_sub(GEN_CRUSHER_BASE);
    let trig = value & TRIGGER_TYPE;
    let manual = trig == TRIG_PUSH_ONCE || trig == TRIG_PUSH_MANY;

    // P_ActivateInStasisCeiling: return true if any ceiling was reactivated.
    let mut rtn = false;
    for c in &mut level.ceilings {
        if c.active && c.tag == line.tag && c.direction == 0 {
            c.direction = c.old_direction;
            rtn = true;
        }
    }

    if manual {
        let Some(sec) = line.back_sector else {
            return rtn;
        };
        if sector_active(level, SectorClass::Ceiling, sec) {
            return rtn;
        }
        rtn = true;
        spawn_gen_crusher(level, line_idx, sec);
        return rtn;
    }

    let matching = level.find_sectors_by_tag(line.tag);
    for sec in matching {
        if sector_active(level, SectorClass::Ceiling, sec) {
            continue;
        }
        rtn = true;
        spawn_gen_crusher(level, line_idx, sec);
    }
    rtn
}

fn spawn_gen_door(
    level: &mut Level,
    special: i16,
    sec_idx: usize,
    line_idx: Option<usize>,
) {
    let value = (special as u16).wrapping_sub(GEN_DOOR_BASE);
    let delay = (value & DOOR_DELAY) >> 8;
    let kind = (value & DOOR_KIND) >> 5;
    let sped = (value & DOOR_SPEED) >> 3;
    let speed = gen_door_speed(sped);
    let top_wait = match delay {
        0 => 35,
        1 => VDOORWAIT,
        2 => 2 * VDOORWAIT,
        3 => 7 * VDOORWAIT,
        _ => 35,
    };
    let sec_ceil = level.sectors[sec_idx].ceiling_height;
    let low_ceil = Fixed(level.find_lowest_ceiling_surrounding(sec_idx).0 - 4 * FRACUNIT);
    let (direction, top_height, door_type, sfx) = match kind {
        0 => {
            let sfx = if low_ceil != sec_ceil {
                SfxId::Bdopn
            } else {
                SfxId::None
            };
            (
                1,
                low_ceil,
                if sped >= 2 {
                    DoorType::GenBlazeRaise
                } else {
                    DoorType::GenRaise
                },
                sfx,
            )
        }
        1 => {
            let sfx = if low_ceil != sec_ceil {
                SfxId::Bdopn
            } else {
                SfxId::None
            };
            (
                1,
                low_ceil,
                if sped >= 2 {
                    DoorType::GenBlazeOpen
                } else {
                    DoorType::GenOpen
                },
                sfx,
            )
        }
        2 => (
            -1,
            sec_ceil,
            if sped >= 2 {
                DoorType::GenBlazeCdO
            } else {
                DoorType::GenCdO
            },
            SfxId::Dorcls,
        ),
        3 => (
            -1,
            low_ceil,
            if sped >= 2 {
                DoorType::GenBlazeClose
            } else {
                DoorType::GenClose
            },
            SfxId::Dorcls,
        ),
        _ => return,
    };

    level.sectors[sec_idx].has_special_data = true;
    let idx = level.doors.len();
    level.doors.push(DoorThinker {
        sector: sec_idx,
        door_type,
        top_height,
        speed,
        direction,
        top_wait,
        top_countdown: 0,
        active: true,
        line: line_idx,
    });
    level.thinker_order.push(ThinkerRef::Door(idx));
    if sfx != SfxId::None {
        let origin = level.sector_sound_origin(sec_idx);
        level.emit_sound(sfx, origin);
    }
}

/// Boom `EV_DoGenDoor` with an explicit special/tag (also used by
/// UMAPINFO `bossaction`). `line_idx` is only the source line for door
/// lighting metadata.
pub fn ev_do_gen_door_special(
    level: &mut Level,
    special: i16,
    tag: i16,
    line_idx: Option<usize>,
) -> bool {
    let value = (special as u16).wrapping_sub(GEN_DOOR_BASE);
    let trig = value & TRIGGER_TYPE;
    let manual = trig == TRIG_PUSH_ONCE || trig == TRIG_PUSH_MANY;
    let mut rtn = false;

    if manual {
        let Some(sec) = line_idx.and_then(|i| level.lines.get(i)).and_then(|l| l.back_sector)
        else {
            return false;
        };
        if sector_active(level, SectorClass::Ceiling, sec) {
            return false;
        }
        spawn_gen_door(level, special, sec, line_idx);
        return true;
    }

    let matching = level.find_sectors_by_tag(tag);
    for sec in matching {
        if sector_active(level, SectorClass::Ceiling, sec) {
            continue;
        }
        rtn = true;
        spawn_gen_door(level, special, sec, line_idx);
    }
    rtn
}

/// Boom `EV_DoGenDoor` (`P_GENLIN.C:1067-1185`).
pub fn ev_do_gen_door(level: &mut Level, line_idx: usize) -> bool {
    let line = level.lines[line_idx];
    ev_do_gen_door_special(level, line.special, line.tag, Some(line_idx))
}

fn spawn_gen_locked_door(level: &mut Level, line_idx: usize, sec_idx: usize) {
    let line = level.lines[line_idx];
    let value = (line.special as u16).wrapping_sub(GEN_LOCKED_BASE);
    let kind = (value & LOCKED_KIND) >> 5;
    let sped = (value & LOCKED_SPEED) >> 3;
    let speed = gen_door_speed(sped);
    let door_type = if sped >= 2 {
        if kind != 0 {
            DoorType::GenBlazeOpen
        } else {
            DoorType::GenBlazeRaise
        }
    } else if kind != 0 {
        DoorType::GenOpen
    } else {
        DoorType::GenRaise
    };
    let top_height = Fixed(level.find_lowest_ceiling_surrounding(sec_idx).0 - 4 * FRACUNIT);
    let sfx = if speed.0 >= VDOORSPEED.0 * 4 {
        SfxId::Bdopn
    } else {
        SfxId::Doropn
    };

    level.sectors[sec_idx].has_special_data = true;
    let idx = level.doors.len();
    level.doors.push(DoorThinker {
        sector: sec_idx,
        door_type,
        top_height,
        speed,
        direction: 1,
        top_wait: VDOORWAIT,
        top_countdown: 0,
        active: true,
        line: Some(line_idx),
    });
    level.thinker_order.push(ThinkerRef::Door(idx));
    let origin = level.sector_sound_origin(sec_idx);
    level.emit_sound(sfx, origin);
}

/// Boom `EV_DoGenLockedDoor` (`P_GENLIN.C:1005-1062`).
pub fn ev_do_gen_locked_door(level: &mut Level, line_idx: usize) -> bool {
    let line = level.lines[line_idx];
    let value = (line.special as u16).wrapping_sub(GEN_LOCKED_BASE);
    let trig = value & TRIGGER_TYPE;
    let manual = trig == TRIG_PUSH_ONCE || trig == TRIG_PUSH_MANY;
    let mut rtn = false;

    if manual {
        let Some(sec) = line.back_sector else {
            return false;
        };
        if sector_active(level, SectorClass::Ceiling, sec) {
            return false;
        }
        spawn_gen_locked_door(level, line_idx, sec);
        return true;
    }

    let matching = level.find_sectors_by_tag(line.tag);
    for sec in matching {
        if sector_active(level, SectorClass::Ceiling, sec) {
            continue;
        }
        rtn = true;
        spawn_gen_locked_door(level, line_idx, sec);
    }
    rtn
}

/// Boom generalized walkover dispatch (`P_SPEC.C:1115-1198`). The caller
/// invokes this only for cl9 and specials `>= GenCrusherBase`; returns true
/// when the linedef is a generalized range (so vanilla dispatch must not run).
pub fn cross_generalized(
    level: &mut Level,
    line_idx: usize,
    is_player: bool,
    body: &mut PlayerBody,
    rng: &mut DoomRng,
) -> bool {
    let special = level.lines[line_idx].special;
    let su = special as u16;
    if su < GEN_CRUSHER_BASE {
        return false;
    }
    let line = level.lines[line_idx];
    let linefunc: Option<GenLineFunc>;

    if su >= GEN_FLOOR_BASE {
        if !is_player && ((su & FLOOR_CHANGE) != 0 || (su & FLOOR_MODEL) == 0) {
            return true;
        }
        if line.tag == 0 {
            return true;
        }
        linefunc = Some(GenLineFunc::Floor);
    } else if su >= GEN_CEILING_BASE {
        if !is_player && ((su & CEILING_CHANGE) != 0 || (su & CEILING_MODEL) == 0) {
            return true;
        }
        if line.tag == 0 {
            return true;
        }
        linefunc = Some(GenLineFunc::Ceiling);
    } else if su >= GEN_DOOR_BASE {
        if !is_player {
            if (su & DOOR_MONSTER) == 0 {
                return true;
            }
            if (line.flags & doom_wad::map::ML_SECRET) != 0 {
                return true;
            }
        }
        if line.tag == 0 {
            return true;
        }
        linefunc = Some(GenLineFunc::Door);
    } else if su >= GEN_LOCKED_BASE {
        if !is_player {
            return true;
        }
        let trig = su & TRIGGER_TYPE;
        if trig == TRIG_WALK_ONCE || trig == TRIG_WALK_MANY {
            if !can_unlock_gen_door(level, special, &body.cards, &mut body.message) {
                return true;
            }
        } else {
            return true;
        }
        linefunc = Some(GenLineFunc::LockedDoor);
    } else if su >= GEN_LIFT_BASE {
        if !is_player && (su & LIFT_MONSTER) == 0 {
            return true;
        }
        if line.tag == 0 {
            return true;
        }
        linefunc = Some(GenLineFunc::Lift);
    } else if su >= GEN_STAIRS_BASE {
        if !is_player && (su & STAIR_MONSTER) == 0 {
            return true;
        }
        if line.tag == 0 {
            return true;
        }
        linefunc = Some(GenLineFunc::Stairs);
    } else {
        return true;
    }

    let Some(func) = linefunc else {
        return true;
    };
    match su & TRIGGER_TYPE {
        TRIG_WALK_ONCE => {
            if run_gen_line(level, line_idx, func, rng) {
                level.lines[line_idx].special = 0;
            }
        }
        TRIG_WALK_MANY => {
            run_gen_line(level, line_idx, func, rng);
        }
        _ => {}
    }
    true
}

/// Boom generalized use/switch dispatch (`P_SWITCH.C:231-331`). Caller
/// invokes only for cl9 and specials `>= GenCrusherBase`.
pub fn use_generalized(
    level: &mut Level,
    line_idx: usize,
    is_player: bool,
    cards: &[bool; 6],
    message: &mut Option<MessageKey>,
    rng: &mut DoomRng,
) -> bool {
    let special = level.lines[line_idx].special;
    let su = special as u16;
    if su < GEN_CRUSHER_BASE {
        return false;
    }
    let line = level.lines[line_idx];
    let linefunc: Option<GenLineFunc>;

    if su >= GEN_FLOOR_BASE {
        if !is_player && ((su & FLOOR_CHANGE) != 0 || (su & FLOOR_MODEL) == 0) {
            return false;
        }
        if line.tag == 0 && (su & 6) != 6 {
            return false;
        }
        linefunc = Some(GenLineFunc::Floor);
    } else if su >= GEN_CEILING_BASE {
        if !is_player && ((su & CEILING_CHANGE) != 0 || (su & CEILING_MODEL) == 0) {
            return false;
        }
        if line.tag == 0 && (su & 6) != 6 {
            return false;
        }
        linefunc = Some(GenLineFunc::Ceiling);
    } else if su >= GEN_DOOR_BASE {
        if !is_player {
            if (su & DOOR_MONSTER) == 0 {
                return false;
            }
            if (line.flags & doom_wad::map::ML_SECRET) != 0 {
                return false;
            }
        }
        if line.tag == 0 && (su & 6) != 6 {
            return false;
        }
        linefunc = Some(GenLineFunc::Door);
    } else if su >= GEN_LOCKED_BASE {
        if !is_player {
            return false;
        }
        if !can_unlock_gen_door(level, special, cards, message) {
            return false;
        }
        if line.tag == 0 && (su & 6) != 6 {
            return false;
        }
        linefunc = Some(GenLineFunc::LockedDoor);
    } else if su >= GEN_LIFT_BASE {
        if !is_player && (su & LIFT_MONSTER) == 0 {
            return false;
        }
        if line.tag == 0 && (su & 6) != 6 {
            return false;
        }
        linefunc = Some(GenLineFunc::Lift);
    } else if su >= GEN_STAIRS_BASE {
        if !is_player && (su & STAIR_MONSTER) == 0 {
            return false;
        }
        if line.tag == 0 && (su & 6) != 6 {
            return false;
        }
        linefunc = Some(GenLineFunc::Stairs);
    } else {
        if !is_player && (su & CRUSHER_MONSTER) == 0 {
            return false;
        }
        if line.tag == 0 && (su & 6) != 6 {
            return false;
        }
        linefunc = Some(GenLineFunc::Crusher);
    }

    let Some(func) = linefunc else {
        return false;
    };
    match su & TRIGGER_TYPE {
        TRIG_PUSH_ONCE => {
            if run_gen_line(level, line_idx, func, rng) {
                level.lines[line_idx].special = 0;
            }
            true
        }
        TRIG_PUSH_MANY => {
            run_gen_line(level, line_idx, func, rng);
            true
        }
        TRIG_SWITCH_ONCE => {
            if run_gen_line(level, line_idx, func, rng) {
                crate::switches::change_switch_texture(level, line_idx, false);
            }
            true
        }
        TRIG_SWITCH_MANY => {
            if run_gen_line(level, line_idx, func, rng) {
                crate::switches::change_switch_texture(level, line_idx, true);
            }
            true
        }
        _ => false,
    }
}

/// Read/write helpers for silent teleport actor fields.
fn silent_actor_fields(
    level: &Level,
    body: &PlayerBody,
    actor: crate::things::TargetRef,
) -> Option<(Fixed, Fixed, Fixed, Fixed, Fixed, Fixed)> {
    match actor {
        crate::things::TargetRef::Player(pi) => {
            let pb = crate::player::pbody(level, body, pi);
            Some((pb.x, pb.y, pb.z, pb.floorz, pb.momx, pb.momy))
        }
        crate::things::TargetRef::Mobj(idx) => {
            let mo = level.things.get(idx)?;
            Some((mo.x, mo.y, mo.z, mo.floorz, mo.momx, mo.momy))
        }
    }
}

fn apply_silent_teleport_post(
    level: &mut Level,
    body: &mut PlayerBody,
    actor: crate::things::TargetRef,
    angle_delta: u32,
    z: Fixed,
    momx: Fixed,
    momy: Fixed,
    s: Fixed,
    c: Fixed,
) -> bool {
    let new_momx = Fixed(momx.mul(c).0.wrapping_sub(momy.mul(s).0));
    let new_momy = Fixed(momy.mul(c).0.wrapping_add(momx.mul(s).0));
    match actor {
        crate::things::TargetRef::Player(pi) => {
            if body.player_index == pi {
                body.angle = body.angle.wrapping_add(angle_delta);
                body.z = z;
                body.momx = new_momx;
                body.momy = new_momy;
            } else if let Some(pb) = level
                .pbodies
                .get_mut(pi)
                .and_then(|p| p.as_mut())
            {
                pb.angle = pb.angle.wrapping_add(angle_delta);
                pb.z = z;
                pb.momx = new_momx;
                pb.momy = new_momy;
            } else {
                return false;
            }
            crate::player::boom_silent_teleport_update_view(level, body, pi);
        }
        crate::things::TargetRef::Mobj(idx) => {
            let Some(mo) = level.things.get_mut(idx) else {
                return false;
            };
            mo.angle = mo.angle.wrapping_add(angle_delta);
            mo.z = z;
            mo.momx = new_momx;
            mo.momy = new_momy;
        }
    }
    true
}

/// Boom `EV_SilentTeleport` (`P_TELEPT.C:112`): teleport to the first
/// `MT_TELEPORTMAN` in the tagged sector, preserving height above floor and
/// rotating orientation/momentum relative to the teleporter linedef.
pub fn ev_silent_teleport(
    level: &mut Level,
    body: &mut PlayerBody,
    actor: crate::things::TargetRef,
    line_idx: usize,
    side: usize,
    rng: &mut DoomRng,
) -> bool {
    use crate::things::{TargetRef, MF_MISSILE};
    use crate::tables::{fine_cosine, fine_sine, point_to_angle2, ANG90};

    if side != 0 {
        return false;
    }
    if let TargetRef::Mobj(idx) = actor {
        if level
            .things
            .get(idx)
            .map_or(true, |mo| (mo.flags & MF_MISSILE) != 0)
        {
            return false;
        }
    }
    let line = level.lines[line_idx];
    let Some(dest) = level.find_sectors_by_tag(line.tag).into_iter().find_map(|sec| {
        level
            .teleport_dests
            .iter()
            .copied()
            .find(|d| d.sector == sec)
    }) else {
        return false;
    };

    let Some((_x, _y, thing_z, floorz, momx, momy)) =
        silent_actor_fields(level, body, actor)
    else {
        return false;
    };
    let z_above = Fixed(thing_z.0.wrapping_sub(floorz.0));
    let angle = point_to_angle2(Fixed::ZERO, Fixed::ZERO, line.dx, line.dy)
        .wrapping_sub(dest.angle)
        .wrapping_add(ANG90);
    let s = fine_sine(angle);
    let c = fine_cosine(angle);

    if !crate::collision::teleport_move(level, body, actor, dest.x, dest.y, rng) {
        return false;
    }

    let new_floorz = match actor {
        TargetRef::Player(pi) => crate::player::pbody(level, body, pi).floorz,
        TargetRef::Mobj(idx) => level.things[idx].floorz,
    };
    let new_z = Fixed(z_above.0.wrapping_add(new_floorz.0));
    apply_silent_teleport_post(level, body, actor, angle, new_z, momx, momy, s, c)
}

/// Boom `EV_SilentLineTeleport` (`P_TELEPT.C:195`): interpolate position and
/// rotate orientation/momentum between tagged exit lines.
pub fn ev_silent_line_teleport(
    level: &mut Level,
    body: &mut PlayerBody,
    actor: crate::things::TargetRef,
    line_idx: usize,
    side: usize,
    reverse: bool,
    rng: &mut DoomRng,
) -> bool {
    use crate::things::{TargetRef, MF_MISSILE};
    use crate::tables::{fine_cosine, fine_sine, point_to_angle2, ANG180};

    if side != 0 {
        return false;
    }
    if let TargetRef::Mobj(idx) = actor {
        if level
            .things
            .get(idx)
            .map_or(true, |mo| (mo.flags & MF_MISSILE) != 0)
        {
            return false;
        }
    }
    let line = level.lines[line_idx];
    let Some((x, y, thing_z, floorz, _momx, _momy)) =
        silent_actor_fields(level, body, actor)
    else {
        return false;
    };
    let z_above = Fixed(thing_z.0.wrapping_sub(floorz.0));
    let player_index = match actor {
        TargetRef::Player(pi) => Some(pi),
        TargetRef::Mobj(_) => None,
    };

    for exit_idx in level.find_lines_by_tag(line.tag) {
        if exit_idx == line_idx {
            continue;
        }
        let l = level.lines[exit_idx];
        let Some(back) = l.back_sector else {
            continue;
        };
        let Some(front) = l.front_sector else {
            continue;
        };

        let mut pos = if line.dx.0.abs() > line.dy.0.abs() {
            Fixed(x.0.wrapping_sub(line.v1.x.0)).div(line.dx)
        } else {
            Fixed(y.0.wrapping_sub(line.v1.y.0)).div(line.dy)
        };
        let base = if reverse {
            pos = Fixed(FRACUNIT.wrapping_sub(pos.0));
            0
        } else {
            ANG180
        };
        let angle = base
            .wrapping_add(point_to_angle2(Fixed::ZERO, Fixed::ZERO, l.dx, l.dy))
            .wrapping_sub(point_to_angle2(Fixed::ZERO, Fixed::ZERO, line.dx, line.dy));
        let exit_x = Fixed(l.v2.x.0.wrapping_sub(pos.mul(l.dx).0));
        let exit_y = Fixed(l.v2.y.0.wrapping_sub(pos.mul(l.dy).0));
        let s = fine_sine(angle);
        let c = fine_cosine(angle);

        let stepdown = level.sectors[front].floor_height < level.sectors[back].floor_height;
        let exit_side = reverse || (player_index.is_some() && stepdown);
        let mut fudge = 10i32;
        let (mut tx, mut ty) = (exit_x, exit_y);
        while crate::level::point_on_line_side(tx, ty, &l) != usize::from(exit_side)
            && fudge > 0
        {
            fudge -= 1;
            if l.dx.0.abs() > l.dy.0.abs() {
                if (l.dx.0 < 0) != exit_side {
                    ty = Fixed(ty.0.wrapping_add(1));
                } else {
                    ty = Fixed(ty.0.wrapping_sub(1));
                }
            } else if (l.dy.0 < 0) != exit_side {
                tx = Fixed(tx.0.wrapping_sub(1));
            } else {
                tx = Fixed(tx.0.wrapping_add(1));
            }
        }

        if !crate::collision::teleport_move(level, body, actor, tx, ty, rng) {
            return false;
        }
        let Some((_x2, _y2, _z2, _f2, momx, momy)) =
            silent_actor_fields(level, body, actor)
        else {
            return false;
        };

        let exit_floor = if stepdown {
            level.sectors[back].floor_height
        } else {
            level.sectors[front].floor_height
        };
        let new_z = Fixed(z_above.0.wrapping_add(exit_floor.0));
        return apply_silent_teleport_post(level, body, actor, angle, new_z, momx, momy, s, c);
    }
    false
}

/// Boom generalized gun dispatch (`P_SPEC.C:1974-2070`). Caller invokes only
/// for cl9 and specials `>= GenCrusherBase`.
pub fn shoot_generalized(
    level: &mut Level,
    line_idx: usize,
    is_player: bool,
    body: &mut PlayerBody,
    rng: &mut DoomRng,
) -> bool {
    let special = level.lines[line_idx].special;
    let su = special as u16;
    if su < GEN_CRUSHER_BASE {
        return false;
    }
    let line = level.lines[line_idx];
    let linefunc: Option<GenLineFunc>;

    if su >= GEN_FLOOR_BASE {
        if !is_player && ((su & FLOOR_CHANGE) != 0 || (su & FLOOR_MODEL) == 0) {
            return true;
        }
        if line.tag == 0 {
            return true;
        }
        linefunc = Some(GenLineFunc::Floor);
    } else if su >= GEN_CEILING_BASE {
        if !is_player && ((su & CEILING_CHANGE) != 0 || (su & CEILING_MODEL) == 0) {
            return true;
        }
        if line.tag == 0 {
            return true;
        }
        linefunc = Some(GenLineFunc::Ceiling);
    } else if su >= GEN_DOOR_BASE {
        if !is_player {
            if (su & DOOR_MONSTER) == 0 {
                return true;
            }
            if (line.flags & doom_wad::map::ML_SECRET) != 0 {
                return true;
            }
        }
        if line.tag == 0 {
            return true;
        }
        linefunc = Some(GenLineFunc::Door);
    } else if su >= GEN_LOCKED_BASE {
        if !is_player {
            return true;
        }
        let trig = su & TRIGGER_TYPE;
        if trig == TRIG_GUN_ONCE || trig == TRIG_GUN_MANY {
            if !can_unlock_gen_door(level, special, &body.cards, &mut body.message) {
                return true;
            }
        } else {
            return true;
        }
        if line.tag == 0 {
            return true;
        }
        linefunc = Some(GenLineFunc::LockedDoor);
    } else if su >= GEN_LIFT_BASE {
        if !is_player && (su & LIFT_MONSTER) == 0 {
            return true;
        }
        // Boom's P_ShootSpecialLine lift branch has no tag check.
        linefunc = Some(GenLineFunc::Lift);
    } else if su >= GEN_STAIRS_BASE {
        if !is_player && (su & STAIR_MONSTER) == 0 {
            return true;
        }
        if line.tag == 0 {
            return true;
        }
        linefunc = Some(GenLineFunc::Stairs);
    } else {
        if !is_player && (su & CRUSHER_MONSTER) == 0 {
            return true;
        }
        if line.tag == 0 {
            return true;
        }
        linefunc = Some(GenLineFunc::Crusher);
    }

    let Some(func) = linefunc else {
        return true;
    };
    match su & TRIGGER_TYPE {
        TRIG_GUN_ONCE => {
            if run_gen_line(level, line_idx, func, rng) {
                crate::switches::change_switch_texture(level, line_idx, false);
            }
        }
        TRIG_GUN_MANY => {
            if run_gen_line(level, line_idx, func, rng) {
                crate::switches::change_switch_texture(level, line_idx, true);
            }
        }
        _ => {}
    }
    true
}

/// Boom generalized scroller/scroller type (`scroll_e`, `P_SPEC.H`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollType {
    Side,
    Floor,
    Ceiling,
    Carry,
    CarryCeiling,
}

/// Boom `scroll_t` (`P_SPEC.H:690-706`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScrollThinker {
    pub scroll_type: ScrollType,
    pub dx: Fixed,
    pub dy: Fixed,
    pub affectee: usize,
    pub control: Option<usize>,
    pub last_height: Fixed,
    pub vdx: Fixed,
    pub vdy: Fixed,
    pub accel: bool,
}

pub const SCROLL_SHIFT: u32 = 5;
pub const CARRYFACTOR: Fixed = Fixed(6144); // FRACUNIT * 3/32

fn add_scroller(
    level: &mut crate::level::Level,
    scroll_type: ScrollType,
    dx: Fixed,
    dy: Fixed,
    control: Option<usize>,
    affectee: usize,
    accel: bool,
) {
    let last_height = control
        .and_then(|c| level.sectors.get(c))
        .map(|s| s.floor_height + s.ceiling_height)
        .unwrap_or(Fixed::ZERO);
    let idx = level.scrollers.len();
    level.scrollers.push(ScrollThinker {
        scroll_type,
        dx,
        dy,
        affectee,
        control,
        last_height,
        vdx: Fixed::ZERO,
        vdy: Fixed::ZERO,
        accel,
    });
    level
        .thinker_order
        .push(crate::level::ThinkerRef::Scroll(idx));
}

fn add_wall_scroller(
    level: &mut crate::level::Level,
    dx: Fixed,
    dy: Fixed,
    line_idx: usize,
    control: Option<usize>,
    accel: bool,
) {
    let Some(ld) = level.lines.get(line_idx).copied() else {
        return;
    };
    if ld.sidenum[0] == NO_INDEX {
        return;
    }
    let mut x = ld.dx.0.wrapping_abs();
    let mut y = ld.dy.0.wrapping_abs();
    if y > x {
        std::mem::swap(&mut x, &mut y);
    }
    // Boom `TABLES.H`: DBITS = FRACBITS - SLOPEBITS = 16 - 11 = 5.
    let idx = (Fixed(y).div(Fixed(x)).0 >> 5).max(0) as usize;
    let ang = crate::tables::tan_to_angle(idx).wrapping_add(crate::tables::ANG90);
    let fs = crate::tables::fine_sine(ang);
    let d = Fixed(x).div(fs);
    let side_x = -(dy.mul(ld.dy) + dx.mul(ld.dx)).div(d);
    let side_y = -(dx.mul(ld.dy) - dy.mul(ld.dx)).div(d);
    add_scroller(
        level,
        ScrollType::Side,
        side_x,
        side_y,
        control,
        ld.sidenum[0] as usize,
        accel,
    );
}

/// Boom `P_SpawnScrollers` (`P_SPEC.C:2691-2766`).
pub fn spawn_boom_scrollers(level: &mut crate::level::Level) {
    let num_lines = level.lines.len();
    for i in 0..num_lines {
        let ld = level.lines[i];
        let dx = Fixed(ld.dx.0 >> SCROLL_SHIFT);
        let dy = Fixed(ld.dy.0 >> SCROLL_SHIFT);
        let mut special = ld.special as i32;
        let mut control = None;
        let mut accel = false;
        let front_sector = if ld.sidenum[0] != NO_INDEX {
            level
                .sides
                .get(ld.sidenum[0] as usize)
                .map(|side| side.sector)
        } else {
            None
        };
        if (245..=249).contains(&special) {
            special += 250 - 245;
            control = front_sector;
        } else if (214..=218).contains(&special) {
            accel = true;
            special += 250 - 214;
            control = front_sector;
        }
        match special {
            250 => {
                let sectors = level.find_sectors_by_tag(ld.tag);
                for s in sectors {
                    add_scroller(
                        level,
                        ScrollType::Ceiling,
                        -dx,
                        dy,
                        control,
                        s,
                        accel,
                    );
                }
            }
            251 | 253 => {
                let sectors = level.find_sectors_by_tag(ld.tag);
                for s in &sectors {
                    add_scroller(
                        level,
                        ScrollType::Floor,
                        -dx,
                        dy,
                        control,
                        *s,
                        accel,
                    );
                }
                if special == 253 {
                    let cdx = dx.mul(CARRYFACTOR);
                    let cdy = dy.mul(CARRYFACTOR);
                    for s in sectors {
                        add_scroller(
                            level,
                            ScrollType::Carry,
                            cdx,
                            cdy,
                            control,
                            s,
                            accel,
                        );
                    }
                }
            }
            252 => {
                let cdx = dx.mul(CARRYFACTOR);
                let cdy = dy.mul(CARRYFACTOR);
                let sectors = level.find_sectors_by_tag(ld.tag);
                for s in sectors {
                    add_scroller(level, ScrollType::Carry, cdx, cdy, control, s, accel);
                }
            }
            254 => {
                let lines = level.find_lines_by_tag(ld.tag);
                for s in lines {
                    if s != i {
                        add_wall_scroller(level, dx, dy, s, control, accel);
                    }
                }
            }
            255 => {
                if ld.sidenum[0] != NO_INDEX {
                    let si = ld.sidenum[0] as usize;
                    if let Some(side) = level.sides.get(si).copied() {
                        add_scroller(
                            level,
                            ScrollType::Side,
                            -side.texture_offset,
                            side.row_offset,
                            None,
                            si,
                            accel,
                        );
                    }
                }
            }
            48 => {
                if ld.sidenum[0] != NO_INDEX {
                    add_scroller(
                        level,
                        ScrollType::Side,
                        Fixed(crate::fixed::FRACUNIT),
                        Fixed::ZERO,
                        None,
                        ld.sidenum[0] as usize,
                        accel,
                    );
                }
            }
            85 => {
                if ld.sidenum[0] != NO_INDEX {
                    add_scroller(
                        level,
                        ScrollType::Side,
                        Fixed(-crate::fixed::FRACUNIT),
                        Fixed::ZERO,
                        None,
                        ld.sidenum[0] as usize,
                        accel,
                    );
                }
            }
            // Tag-controlled side scrollers: speed comes from the control
            // line's front sidedef offsets divided by 8; 1025/1026 track the
            // front sector's height and 1026 accelerates.
            1024 | 1025 | 1026 => {
                if ld.tag == 0 {
                    continue;
                }
                let Some(front_si) = (ld.sidenum[0] != NO_INDEX)
                    .then_some(ld.sidenum[0] as usize)
                else {
                    continue;
                };
                let Some(front_side) = level.sides.get(front_si).copied() else {
                    continue;
                };
                let control = if special > 1024 {
                    Some(front_side.sector)
                } else {
                    None
                };
                let accel = special == 1026;
                let dx = Fixed(front_side.texture_offset.0.wrapping_neg() / 8);
                let dy = Fixed(front_side.row_offset.0 / 8);
                let targets = level.find_lines_by_tag(ld.tag);
                for target in targets {
                    if target == i {
                        continue;
                    }
                    let Some(target_side) = level
                        .lines
                        .get(target)
                        .map(|l| l.sidenum[0])
                        .filter(|&side| side != NO_INDEX)
                    else {
                        continue;
                    };
                    add_scroller(
                        level,
                        ScrollType::Side,
                        dx,
                        dy,
                        control,
                        target_side as usize,
                        accel,
                    );
                }
            }
            _ => {}
        }
    }
}

#[inline]
fn mobj_mirror_owner(level: &crate::level::Level, mi: usize) -> Option<usize> {
    level.player_mobj.iter().position(|m| *m == Some(mi))
}

#[inline]
fn mobj_player_owner(level: &crate::level::Level, mi: usize) -> Option<usize> {
    if let Some(pi) = mobj_mirror_owner(level, mi) {
        return Some(pi);
    }
    if let Some(mo) = level.things.get(mi) {
        if mo.is_voodoo_doll {
            let kind = mo.spawnpoint.kind;
            return Some(if (1..=4).contains(&kind) {
                (kind - 1) as usize
            } else {
                level.consoleplayer
            });
        }
    }
    None
}

fn add_player_momentum(
    level: &mut crate::level::Level,
    active: &mut crate::player::PlayerBody,
    pi: usize,
    dx: Fixed,
    dy: Fixed,
) {
    if active.player_index == pi {
        active.momx += dx;
        active.momy += dy;
    } else if let Some(pb) = level.pbodies.get_mut(pi).and_then(|p| p.as_mut()) {
        pb.momx += dx;
        pb.momy += dy;
    }
}

fn add_actor_momentum(
    level: &mut crate::level::Level,
    active: &mut crate::player::PlayerBody,
    actor: BoomSecActor,
    dx: Fixed,
    dy: Fixed,
) {
    match actor {
        BoomSecActor::Player(pi) => add_player_momentum(level, active, pi, dx, dy),
        BoomSecActor::Mobj(mi) => {
            let Some(mo) = level.things.get(mi) else {
                return;
            };
            if !mo.active {
                return;
            }
            let mirror_owner = mobj_mirror_owner(level, mi);
            {
                let mo = &mut level.things[mi];
                mo.momx += dx;
                mo.momy += dy;
            }
            if let Some(pi) = mirror_owner {
                add_player_momentum(level, active, pi, dx, dy);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct ActorKin {
    x: Fixed,
    y: Fixed,
    z: Fixed,
    floorz: Fixed,
    height: Fixed,
    flags: u32,
    player_owner: Option<usize>,
    viewz: Fixed,
}

fn active_body_ref<'a>(
    level: &'a crate::level::Level,
    active: &'a crate::player::PlayerBody,
    pi: usize,
) -> Option<&'a crate::player::PlayerBody> {
    if active.player_index == pi {
        Some(active)
    } else {
        level.pbodies.get(pi).and_then(|p| p.as_ref())
    }
}

fn actor_kin(
    level: &crate::level::Level,
    active: &crate::player::PlayerBody,
    actor: BoomSecActor,
) -> Option<ActorKin> {
    match actor {
        BoomSecActor::Player(pi) => {
            let b = active_body_ref(level, active, pi)?;
            let noclip = crate::cheats::player_noclip(b);
            Some(ActorKin {
                x: b.x,
                y: b.y,
                z: b.z,
                floorz: b.floorz,
                height: b.height,
                flags: if noclip {
                    crate::info::MF_NOCLIP
                } else {
                    0
                },
                player_owner: Some(pi),
                viewz: b.viewz,
            })
        }
        BoomSecActor::Mobj(mi) => {
            let mo = level.things.get(mi)?;
            if !mo.active {
                return None;
            }
            let owner = mobj_player_owner(level, mi);
            let viewz = owner
                .and_then(|pi| active_body_ref(level, active, pi))
                .map(|b| b.viewz)
                .unwrap_or(mo.z);
            Some(ActorKin {
                x: mo.x,
                y: mo.y,
                z: mo.z,
                floorz: mo.floorz,
                height: mo.height,
                flags: mo.flags,
                player_owner: owner,
                viewz,
            })
        }
    }
}

fn actor_sector(level: &crate::level::Level, actor: BoomSecActor, x: Fixed, y: Fixed) -> usize {
    match actor {
        BoomSecActor::Player(_) => {
            let ss = level.point_in_subsector(x, y);
            level.subsectors.get(ss).map(|s| s.sector).unwrap_or(0)
        }
        BoomSecActor::Mobj(mi) => level
            .things
            .get(mi)
            .and_then(|mo| level.subsectors.get(mo.subsector))
            .map(|s| s.sector)
            .unwrap_or(0),
    }
}

fn actor_sight_target(
    level: &crate::level::Level,
    active: &crate::player::PlayerBody,
    actor: BoomSecActor,
) -> Option<crate::sight::SightTarget> {
    let kin = actor_kin(level, active, actor)?;
    Some(crate::sight::SightTarget {
        x: kin.x,
        y: kin.y,
        z: kin.z,
        height: kin.height,
        sector: actor_sector(level, actor, kin.x, kin.y),
    })
}

/// Boom `T_Scroll` (`P_SPEC.C:2544-2636`).
pub fn tick_scroll(
    level: &mut crate::level::Level,
    active: &mut crate::player::PlayerBody,
    idx: usize,
) {
    let Some(mut s) = level.scrollers.get(idx).copied() else {
        return;
    };
    let mut dx = s.dx;
    let mut dy = s.dy;
    if let Some(c) = s.control {
        if let Some(ctrl) = level.sectors.get(c) {
            let height = ctrl.floor_height + ctrl.ceiling_height;
            let delta = height - s.last_height;
            s.last_height = height;
            dx = dx.mul(delta);
            dy = dy.mul(delta);
        }
    }
    if s.accel {
        s.vdx += dx;
        dx = s.vdx;
        s.vdy += dy;
        dy = s.vdy;
    }
    level.scrollers[idx] = s;
    if (dx.0 | dy.0) == 0 {
        return;
    }
    match s.scroll_type {
        ScrollType::Side => {
            if let Some(side) = level.sides.get_mut(s.affectee) {
                side.texture_offset += dx;
                side.row_offset += dy;
            }
        }
        ScrollType::Floor => {
            if let Some(sec) = level.sectors.get_mut(s.affectee) {
                sec.floor_xoffs += dx;
                sec.floor_yoffs += dy;
            }
        }
        ScrollType::Ceiling => {
            if let Some(sec) = level.sectors.get_mut(s.affectee) {
                sec.ceiling_xoffs += dx;
                sec.ceiling_yoffs += dy;
            }
        }
        ScrollType::Carry => {
            let Some(sec) = level.sectors.get(s.affectee) else {
                return;
            };
            let height = sec.floor_height;
            let waterheight = sec
                .heightsec
                .and_then(|hs| level.sectors.get(hs))
                .filter(|hs| hs.floor_height > height)
                .map(|hs| hs.floor_height)
                .unwrap_or(Fixed(i32::MIN));
            let mut node = level.boom_touch.sector_head(s.affectee);
            while let Some(ni) = node {
                let (actor, next) = {
                    let n = &level.boom_touch.nodes[ni];
                    (n.actor, n.snext)
                };
                node = next;
                let Some(kin) = actor_kin(level, active, actor) else {
                    continue;
                };
                if (kin.flags & crate::info::MF_NOCLIP) != 0 {
                    continue;
                }
                if !((kin.flags & crate::info::MF_NOGRAVITY) != 0 || kin.z > height)
                    || kin.z < waterheight
                {
                    add_actor_momentum(level, active, actor, dx, dy);
                }
            }
        }
        ScrollType::CarryCeiling => {}
    }
}

/// Boom `pusher_t` (`P_SPEC.H:719-736`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PusherType {
    Push,
    Pull,
    Wind,
    Current,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PusherThinker {
    pub pusher_type: PusherType,
    pub source: Option<usize>,
    pub x_mag: i32,
    pub y_mag: i32,
    pub magnitude: i32,
    pub radius: i32,
    pub x: Fixed,
    pub y: Fixed,
    pub sector: usize,
}

pub const PUSH_FACTOR: i32 = 7;

fn add_pusher(
    level: &mut crate::level::Level,
    pusher_type: PusherType,
    x_mag: Fixed,
    y_mag: Fixed,
    source: Option<usize>,
    sector: usize,
) {
    let xm = x_mag.0 >> FRACBITS;
    let ym = y_mag.0 >> FRACBITS;
    let magnitude = crate::level::approx_distance(Fixed(xm), Fixed(ym)).0;
    let (radius, x, y) = if source.is_some() {
        let (sx, sy) = source
            .and_then(|si| level.things.get(si))
            .map(|mo| (mo.x, mo.y))
            .unwrap_or((Fixed::ZERO, Fixed::ZERO));
        (magnitude.wrapping_shl((FRACBITS + 1) as u32), sx, sy)
    } else {
        (0, Fixed::ZERO, Fixed::ZERO)
    };
    let idx = level.pushers.len();
    level.pushers.push(PusherThinker {
        pusher_type,
        source,
        x_mag: xm,
        y_mag: ym,
        magnitude,
        radius,
        x,
        y,
        sector,
    });
    level
        .thinker_order
        .push(crate::level::ThinkerRef::Pusher(idx));
}

/// Boom `P_SpawnPushers` (`P_SPEC.C:3182-3209`).
pub fn spawn_boom_pushers(level: &mut crate::level::Level) {
    use crate::info::MobjType;
    let num_lines = level.lines.len();
    for i in 0..num_lines {
        let ld = level.lines[i];
        match ld.special {
            224 | 225 => {
                let ptype = if ld.special == 224 {
                    PusherType::Wind
                } else {
                    PusherType::Current
                };
                let sectors = level.find_sectors_by_tag(ld.tag);
                for s in sectors {
                    add_pusher(level, ptype, ld.dx, ld.dy, None, s);
                }
            }
            226 => {
                let sectors = level.find_sectors_by_tag(ld.tag);
                for s in sectors {
                    let mut source = None;
                    let mut cur = level.sectors[s].thinglist;
                    while let Some(mi) = cur {
                        let Some(mo) = level.things.get(mi) else {
                            break;
                        };
                        if matches!(mo.mobj_type, MobjType::MT_PUSH | MobjType::MT_PULL) {
                            source = Some(mi);
                            break;
                        }
                        cur = mo.snext;
                    }
                    if let Some(si) = source {
                        add_pusher(level, PusherType::Push, ld.dx, ld.dy, Some(si), s);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Boom `PIT_PushThing` (`P_SPEC.C:2987-3017`).
fn pit_push_thing(
    level: &mut crate::level::Level,
    active: &mut crate::player::PlayerBody,
    p: &PusherThinker,
    source_idx: usize,
    actor: BoomSecActor,
    source_target: crate::sight::SightTarget,
) {
    let Some(kin) = actor_kin(level, active, actor) else {
        return;
    };
    if kin.player_owner.is_none()
        || (kin.flags & (crate::info::MF_NOGRAVITY | crate::info::MF_NOCLIP)) != 0
    {
        return;
    }
    let dist = crate::level::approx_distance(kin.x - p.x, kin.y - p.y);
    let speed = p
        .magnitude
        .wrapping_sub((dist.0 >> FRACBITS) >> 1)
        .wrapping_shl((FRACBITS - PUSH_FACTOR - 1) as u32);
    if speed <= 0 {
        return;
    }
    let t1 = crate::sight::SightTarget {
        x: kin.x,
        y: kin.y,
        z: kin.z,
        height: kin.height,
        sector: actor_sector(level, actor, kin.x, kin.y),
    };
    if !crate::sight::check_sight(level, t1, source_target) {
        return;
    }
    let mut pushangle = crate::level::point_to_angle(kin.x, kin.y, p.x, p.y);
    if matches!(
        level.things.get(source_idx).map(|mo| mo.mobj_type),
        Some(crate::info::MobjType::MT_PUSH)
    ) {
        pushangle = pushangle.wrapping_add(crate::tables::ANG180);
    }
    let cos = crate::tables::fine_cosine(pushangle);
    let sin = crate::tables::fine_sine(pushangle);
    let speed_f = Fixed(speed);
    add_actor_momentum(
        level,
        active,
        actor,
        speed_f.mul(cos),
        speed_f.mul(sin),
    );
}

/// Boom `T_Pusher` (`P_SPEC.C:3025-3148`).
pub fn tick_pusher(
    level: &mut crate::level::Level,
    active: &mut crate::player::PlayerBody,
    idx: usize,
) {
    let Some(p) = level.pushers.get(idx).copied() else {
        return;
    };
    if !level.boom.options.allow_pushers {
        return;
    }
    let Some(sec) = level.sectors.get(p.sector) else {
        return;
    };
    if (sec.special & PUSH_MASK) == 0 {
        return;
    }

    if p.pusher_type == PusherType::Push {
        let Some(source_idx) = p.source else {
            return;
        };
        let Some(source_target) =
            actor_sight_target(level, active, BoomSecActor::Mobj(source_idx))
        else {
            return;
        };
        let radius = p.radius;
        let left = p.x.0.wrapping_sub(radius);
        let right = p.x.0.wrapping_add(radius);
        let bottom = p.y.0.wrapping_sub(radius);
        let top = p.y.0.wrapping_add(radius);
        let maxrad = crate::collision::MAXRADIUS;
        let xl = (left - level.blockmap.orgx.0 - maxrad) >> crate::level::MAPBLOCKSHIFT;
        let xh = (right - level.blockmap.orgx.0 + maxrad) >> crate::level::MAPBLOCKSHIFT;
        let yl = (bottom - level.blockmap.orgy.0 - maxrad) >> crate::level::MAPBLOCKSHIFT;
        let yh = (top - level.blockmap.orgy.0 + maxrad) >> crate::level::MAPBLOCKSHIFT;
        let mut actors = Vec::new();
        let xl = xl.max(0);
        let xh = xh.min(level.blockmap.width - 1);
        let yl = yl.max(0);
        let yh = yh.min(level.blockmap.height - 1);
        if xl <= xh && yl <= yh {
            for bx in xl..=xh {
                for by in yl..=yh {
                    let bidx = (by as usize) * (level.blockmap.width as usize) + (bx as usize);
                    let mut cur = level.blocklinks[bidx];
                    while let Some(entry) = cur {
                        cur = level.block_next(entry);
                        if entry == crate::level::PLAYER_BLOCK_ID {
                            actors.push(BoomSecActor::Player(level.consoleplayer));
                        } else {
                            actors.push(BoomSecActor::Mobj(entry));
                        }
                    }
                }
            }
        }
        for actor in actors {
            pit_push_thing(level, active, &p, source_idx, actor, source_target);
        }
        return;
    }

    let floor_height = sec.floor_height;
    let heightsec_floor = sec
        .heightsec
        .and_then(|hs| level.sectors.get(hs))
        .map(|hs| hs.floor_height);
    let mut node = level.boom_touch.sector_head(p.sector);
    while let Some(ni) = node {
        let (actor, next) = {
            let n = &level.boom_touch.nodes[ni];
            (n.actor, n.snext)
        };
        node = next;
        let Some(kin) = actor_kin(level, active, actor) else {
            continue;
        };
        if kin.player_owner.is_none()
            || (kin.flags & (crate::info::MF_NOGRAVITY | crate::info::MF_NOCLIP)) != 0
        {
            continue;
        }
        let (xspeed, yspeed) = if p.pusher_type == PusherType::Wind {
            if let Some(ht) = heightsec_floor {
                if kin.z > ht {
                    (p.x_mag, p.y_mag)
                } else if kin.viewz < ht {
                    (0, 0)
                } else {
                    (p.x_mag >> 1, p.y_mag >> 1)
                }
            } else if kin.z > kin.floorz {
                (p.x_mag, p.y_mag)
            } else {
                (p.x_mag >> 1, p.y_mag >> 1)
            }
        } else if let Some(ht) = heightsec_floor {
            if kin.z > ht {
                (0, 0)
            } else {
                (p.x_mag, p.y_mag)
            }
        } else if kin.z > floor_height {
            (0, 0)
        } else {
            (p.x_mag, p.y_mag)
        };
        let dx = Fixed(xspeed.wrapping_shl((FRACBITS - PUSH_FACTOR) as u32));
        let dy = Fixed(yspeed.wrapping_shl((FRACBITS - PUSH_FACTOR) as u32));
        add_actor_momentum(level, active, actor, dx, dy);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoomDemoHeader {
    /// Runtime `compatibility` byte (no `demo_compatibility` in cl9).
    pub compatibility: bool,
    pub skill: u8,
    pub episode: u8,
    pub map: u8,
    pub deathmatch: u8,
    pub console_player: u8,
    pub options: BoomOptions,
    pub player_in_game: [bool; BOOM_MAXPLAYERS],
}

impl Default for BoomDemoHeader {
    fn default() -> Self {
        Self {
            compatibility: false,
            skill: 2,
            episode: 1,
            map: 1,
            deathmatch: 0,
            console_player: 0,
            options: BoomOptions::default(),
            player_in_game: [true, false, false, false],
        }
    }
}

impl BoomDemoHeader {
    /// `G_DoPlayDemo` sets `netgame` true when `playeringame[1]` is set.
    pub fn is_netgame(&self) -> bool {
        self.player_in_game[1]
    }

    pub fn active_player_count(&self) -> usize {
        self.player_in_game.iter().filter(|&&p| p).count().max(1)
    }

    pub fn net_config(&self) -> crate::player::NetGameConfig {
        crate::player::NetGameConfig {
            netgame: self.is_netgame(),
            deathmatch: self.deathmatch,
            playeringame: self.player_in_game,
            consoleplayer: (self.console_player as usize).min(crate::player::MAXPLAYERS - 1),
        }
    }

    /// Encode the 109-byte Boom v2.02 header (`G_BeginRecording`,
    /// `G_GAME.C:1885-1920`).
    pub fn encode(&self) -> [u8; BOOM_DEMO_HEADER_SIZE] {
        let mut out = [0u8; BOOM_DEMO_HEADER_SIZE];
        out[0] = BOOM_DEMO_VERSION;
        out[1..7].copy_from_slice(&BOOM_DEMO_SIGNATURE);
        out[7] = u8::from(self.compatibility);
        out[8] = self.skill;
        out[9] = self.episode;
        out[10] = self.map;
        out[11] = self.deathmatch;
        out[12] = self.console_player;
        out[13..13 + BOOM_OPTION_SIZE].copy_from_slice(&self.options.encode());
        for (i, &in_game) in self.player_in_game.iter().enumerate() {
            out[13 + BOOM_OPTION_SIZE + i] = u8::from(in_game);
        }
        // Remaining playeringame/pad bytes [81..109] are already zero.
        out
    }

    /// Decode the header portion of a Boom v2.02 demo buffer. Validates only
    /// version 202 and the exact six-byte signature.
    pub fn decode(data: &[u8]) -> Result<Self, BoomDemoParseError> {
        if data.is_empty() {
            return Err(BoomDemoParseError::TooShort);
        }
        if data[0] != BOOM_DEMO_VERSION {
            return Err(BoomDemoParseError::UnsupportedVersion(data[0]));
        }
        if data.len() < BOOM_DEMO_HEADER_SIZE {
            return Err(BoomDemoParseError::TooShort);
        }
        if data[1..7] != BOOM_DEMO_SIGNATURE[..] {
            return Err(BoomDemoParseError::BadSignature);
        }
        let options = BoomOptions::decode(&data[13..13 + BOOM_OPTION_SIZE])
            .ok_or(BoomDemoParseError::TooShort)?;
        let player_in_game = [
            data[77] != 0,
            data[78] != 0,
            data[79] != 0,
            data[80] != 0,
        ];
        Ok(Self {
            compatibility: data[7] != 0,
            skill: data[8],
            episode: data[9],
            map: data[10],
            deathmatch: data[11],
            console_player: data[12],
            options,
            player_in_game,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoomDemoParseError {
    TooShort,
    UnsupportedVersion(u8),
    BadSignature,
}

impl core::fmt::Display for BoomDemoParseError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::TooShort => write!(f, "truncated Boom demo header"),
            Self::UnsupportedVersion(v) => write!(
                f,
                "cl9 requires Boom v2.02 version-202 demo (got version {})",
                v
            ),
            Self::BadSignature => write!(f, "invalid Boom demo signature"),
        }
    }
}

/// Parsed Boom v2.02 `.lmp` demo: 109-byte header, 4-byte short tics, `0x80`
/// end marker, and optional DSDA/PrBoom+ extended-demo footer after the marker.
#[derive(Debug, Clone)]
pub struct BoomDemo {
    pub header: BoomDemoHeader,
    pub tics: Vec<TicCmd>,
    pub overrun: DemoOverrunConfig,
}

impl BoomDemo {
    /// Number of game tics in this demo (raw tic stream divided by active player count).
    pub fn num_game_tics(&self) -> usize {
        self.tics.len() / self.header.active_player_count()
    }

    /// Per-player `TicCmd` array for game tic `tic_idx` (`G_ReadDemoTiccmd`
    /// order across active players).
    pub fn cmds_for_tic(
        &self,
        tic_idx: usize,
    ) -> Option<[Option<TicCmd>; crate::player::MAXPLAYERS]> {
        let stride = self.header.active_player_count();
        let base = tic_idx.checked_mul(stride)?;
        if base + stride > self.tics.len() {
            return None;
        }
        let mut out = [None; crate::player::MAXPLAYERS];
        let mut off = 0;
        for i in 0..crate::player::MAXPLAYERS {
            if self.header.player_in_game[i] {
                out[i] = Some(self.tics[base + off]);
                off += 1;
            }
        }
        Some(out)
    }

    /// Strict cl9 parser: version must be `202` and the Boom signature must
    /// match. Pre-200/v2.00/v2.01/vanilla layouts are rejected.
    pub fn parse(data: &[u8]) -> Result<Self, BoomDemoParseError> {
        let header = BoomDemoHeader::decode(data)?;
        let mut pos = BOOM_DEMO_HEADER_SIZE;
        let mut tics = Vec::new();
        while pos < data.len() && data[pos] != DEMOMARKER {
            if pos + 4 > data.len() {
                break;
            }
            let forward_move = data[pos] as i8;
            let side_move = data[pos + 1] as i8;
            let angle_turn = ((data[pos + 2] as u16) << 8) as i16;
            let buttons = data[pos + 3];
            tics.push(TicCmd {
                forward_move,
                side_move,
                angle_turn,
                buttons,
            });
            pos += 4;
        }
        let overrun = if pos < data.len() && data[pos] == DEMOMARKER {
            parse_demo_footer_overrun(&data[pos + 1..])
        } else {
            DemoOverrunConfig::default()
        };
        Ok(Self {
            header,
            tics,
            overrun,
        })
    }
}

/// Bounded in-memory Boom v2.02 demo recorder. Same short-tic quantization
/// and buffer-full policy as the vanilla `DemoRecorder`.
#[derive(Debug, Clone)]
pub struct BoomDemoRecorder {
    buffer: Vec<u8>,
    max_size: usize,
    tics_written: usize,
    finished: bool,
}

impl BoomDemoRecorder {
    pub fn new(header: BoomDemoHeader, max_size: usize) -> Option<Self> {
        if max_size < BOOM_DEMO_HEADER_SIZE + 1 {
            return None;
        }
        let buffer = header.encode().to_vec();
        Some(Self {
            buffer,
            max_size,
            tics_written: 0,
            finished: false,
        })
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    pub fn bytes(&self) -> &[u8] {
        &self.buffer
    }

    pub fn len(&self) -> usize {
        self.buffer.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buffer.is_empty()
    }

    pub fn tics_written(&self) -> usize {
        self.tics_written
    }

    /// Record one 4-byte short tic and apply read-back quantization to `cmd`.
    pub fn write_tic(&mut self, cmd: &mut TicCmd) -> bool {
        if self.finished {
            return false;
        }
        if self.buffer.len() > self.max_size.saturating_sub(16) {
            self.max_size = self.max_size.saturating_add(BOOM_DEMO_GROW_SIZE);
        }
        let bytes = encode_short_tic(cmd);
        self.buffer.extend_from_slice(&bytes);
        self.tics_written += 1;
        true
    }

    /// Append the `0x80` end marker if not already finalized and return bytes.
    pub fn finish(&mut self) -> &[u8] {
        if !self.finished {
            if self.buffer.len() < self.max_size {
                self.buffer.push(DEMOMARKER);
            }
            self.finished = true;
        }
        &self.buffer
    }
}

/// Normalized 8-byte WAD name used by Boom's namespace-aware lump lookup.
fn boom_name8(name: &str) -> [u8; 8] {
    let mut out = [0u8; 8];
    for (i, b) in name.bytes().take(8).enumerate() {
        out[i] = b.to_ascii_uppercase();
    }
    out
}

/// C `strncasecmp` semantics over fixed 8-byte NUL-padded names: stop when
/// both bytes are NUL or after `n` bytes.
fn boom_name_eq_n(a: &[u8; 8], b: &[u8; 8], n: usize) -> bool {
    for i in 0..n {
        let ca = a[i].to_ascii_uppercase();
        let cb = b[i].to_ascii_uppercase();
        if ca != cb {
            return false;
        }
        if ca == 0 {
            return true;
        }
    }
    true
}

fn boom_name_eq(a: &[u8; 8], b: &[u8]) -> bool {
    if b.len() != 8 {
        return false;
    }
    for i in 0..8 {
        if a[i].to_ascii_uppercase() != b[i].to_ascii_uppercase() {
            return false;
        }
    }
    true
}

/// Boom `IsMarker` (`W_WAD.C:195`) includes its `name+1` quirk.
fn boom_is_marker(name: &[u8; 8], marker: &[u8; 8]) -> bool {
    if boom_name_eq_n(name, marker, 8) {
        return true;
    }
    if !name[0].eq_ignore_ascii_case(&marker[0]) {
        return false;
    }
    for i in 0..7 {
        if name[i + 1].to_ascii_uppercase() != marker[i].to_ascii_uppercase() {
            return false;
        }
        if name[i + 1] == 0 && marker[i] == 0 {
            return true;
        }
    }
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BoomLumpNs {
    Global,
    Sprites,
    Flats,
    Colormaps,
}

#[derive(Debug, Clone)]
struct BoomLumpEntry {
    name: [u8; 8],
    size: usize,
    ns: BoomLumpNs,
    /// Original `WadStack` directory index; `None` for synthetic markers.
    stack_index: Option<usize>,
}

/// A global-namespace lump found by Boom's `W_CheckNumForName(name)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoomGlobalLump {
    pub stack_index: Option<usize>,
    pub size: usize,
}

const BOOM_S_START: [u8; 8] = *b"S_START\0";
const BOOM_S_END: [u8; 8] = *b"S_END\0\0\0";
const BOOM_F_START: [u8; 8] = *b"F_START\0";
const BOOM_F_END: [u8; 8] = *b"F_END\0\0\0";
const BOOM_C_START: [u8; 8] = *b"C_START\0";
const BOOM_C_END: [u8; 8] = *b"C_END\0\0\0";
/// Boom special 260 compares the first sidedef's middle texture to this name.
pub const BOOM_TRANMAP_NAME: [u8; 8] = *b"TRANMAP\0";

/// Snapshot of Boom's namespace-coalesced lump table (`W_InitMultipleFiles`
/// + `W_CoalesceMarkedResource` calls). Built once per level load for cl9
/// sidedef overloading; cl2-4 never consult it.
#[derive(Debug, Clone)]
pub struct BoomLumpIndex {
    entries: Vec<BoomLumpEntry>,
}

impl BoomLumpIndex {
    pub fn new(stack: &doom_wad::stack::WadStack) -> Self {
        let mut entries = Vec::with_capacity(stack.num_lumps());
        for i in 0..stack.num_lumps() {
            if let Some(info) = stack.lump_info(i) {
                entries.push(BoomLumpEntry {
                    name: boom_name8(&info.name),
                    size: info.size,
                    ns: BoomLumpNs::Global,
                    stack_index: Some(i),
                });
            }
        }
        // Exact order from `W_InitMultipleFiles`: sprites, flats, colormaps.
        boom_coalesce_marked(&mut entries, BOOM_S_START, BOOM_S_END, BoomLumpNs::Sprites);
        boom_coalesce_marked(&mut entries, BOOM_F_START, BOOM_F_END, BoomLumpNs::Flats);
        boom_coalesce_marked(&mut entries, BOOM_C_START, BOOM_C_END, BoomLumpNs::Colormaps);
        Self { entries }
    }

    /// `R_ColormapNumForName` (`R_DATA.C:665-674`): `"COLORMAP"` is 0,
    /// absent/global-only names are -1, custom colormaps are 1-based indices
    /// within the `C_START`/`C_END` namespace.
    pub fn colormap_num_for_name(&self, name: &[u8; 8]) -> i32 {
        if boom_name_eq(name, b"COLORMAP") {
            return 0;
        }
        let Some(first) = self.entries.iter().rposition(|e| {
            e.ns == BoomLumpNs::Global && boom_name_eq_n(&e.name, &BOOM_C_START, 8)
        }) else {
            return -1;
        };
        let Some(index) = self
            .entries
            .iter()
            .rposition(|e| e.ns == BoomLumpNs::Colormaps && boom_name_eq_n(&e.name, name, 8))
        else {
            return -1;
        };
        index as i32 - first as i32
    }

    /// Stack indices of the coalesced `C_START`..`C_END` custom colormaps in
    /// Boom colormap index order (colormaps `1..numcolormaps`). Matches
    /// `R_InitColormaps` reading `firstcolormaplump + i` for `i = 1..`.
    pub fn colormap_stack_indices(&self) -> Vec<usize> {
        let Some(first) = self.entries.iter().rposition(|e| {
            e.ns == BoomLumpNs::Global && boom_name_eq_n(&e.name, &BOOM_C_START, 8)
        }) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in &self.entries[first + 1..] {
            if entry.ns == BoomLumpNs::Global && boom_name_eq_n(&entry.name, &BOOM_C_END, 8) {
                break;
            }
            if entry.ns == BoomLumpNs::Colormaps {
                if let Some(idx) = entry.stack_index {
                    out.push(idx);
                }
            }
        }
        out
    }

    /// `W_CheckNumForName(name)` in the global namespace.
    pub fn global_lump(&self, name: &[u8; 8]) -> Option<BoomGlobalLump> {
        let index = self
            .entries
            .iter()
            .rposition(|e| e.ns == BoomLumpNs::Global && boom_name_eq_n(&e.name, name, 8))?;
        let entry = &self.entries[index];
        Some(BoomGlobalLump {
            stack_index: entry.stack_index,
            size: entry.size,
        })
    }
}

fn boom_coalesce_marked(
    entries: &mut Vec<BoomLumpEntry>,
    start: [u8; 8],
    end: [u8; 8],
    ns: BoomLumpNs,
) {
    let mut marked = Vec::new();
    let mut unmarked = Vec::with_capacity(entries.len());
    let mut is_marked = false;
    let mut mark_end = false;
    for mut lump in entries.drain(..) {
        if boom_is_marker(&lump.name, &start) {
            if marked.is_empty() {
                marked.push(BoomLumpEntry {
                    name: start,
                    size: 0,
                    ns: BoomLumpNs::Global,
                    stack_index: None,
                });
            }
            is_marked = true;
        } else if boom_is_marker(&lump.name, &end) {
            mark_end = true;
            is_marked = false;
        } else if is_marked {
            lump.ns = ns;
            marked.push(lump);
        } else {
            unmarked.push(lump);
        }
    }
    unmarked.extend(marked);
    if mark_end {
        unmarked.push(BoomLumpEntry {
            name: end,
            size: 0,
            ns: BoomLumpNs::Global,
            stack_index: None,
        });
    }
    *entries = unmarked;
}

/// Boom `Check_Sides` + `PIT_CrossLine` (`P_MAP.C:264-275`, `488-519`):
/// returns true when the Pain Elemental -> Lost Soul trajectory crosses a
/// one-sided, blocking, or monster-blocking linedef. cl9 has
/// `demo_compatibility == false`; `P_BlockLinesIterator` skipped list
/// delimiters are handled by `Level::block_lines_iter`.
pub fn check_sides(
    level: &mut crate::level::Level,
    pe_x: Fixed,
    pe_y: Fixed,
    ls_x: Fixed,
    ls_y: Fixed,
) -> bool {
    let boxleft = if pe_x.0 < ls_x.0 { pe_x } else { ls_x };
    let boxright = if pe_x.0 > ls_x.0 { pe_x } else { ls_x };
    let boxbottom = if pe_y.0 < ls_y.0 { pe_y } else { ls_y };
    let boxtop = if pe_y.0 > ls_y.0 { pe_y } else { ls_y };

    let xl = (boxleft.0 - level.blockmap.orgx.0) >> crate::level::MAPBLOCKSHIFT;
    let xh = (boxright.0 - level.blockmap.orgx.0) >> crate::level::MAPBLOCKSHIFT;
    let yl = (boxbottom.0 - level.blockmap.orgy.0) >> crate::level::MAPBLOCKSHIFT;
    let yh = (boxtop.0 - level.blockmap.orgy.0) >> crate::level::MAPBLOCKSHIFT;

    let valid = level.next_valid_count();
    let mut blocked = false;
    'outer: for bx in xl..=xh {
        for by in yl..=yh {
            let keep_going = level.block_lines_iter(bx, by, valid, |_idx, ld, _sectors| {
                use doom_wad::map::{ML_BLOCKING, ML_BLOCKMONSTERS, ML_TWOSIDED};
                let flags = ld.flags;
                if (flags & ML_TWOSIDED) == 0
                    || (flags & (ML_BLOCKING | ML_BLOCKMONSTERS)) != 0
                {
                    let disjoint = boxleft.0 > ld.bbox[crate::level::BOXRIGHT].0
                        || boxright.0 < ld.bbox[crate::level::BOXLEFT].0
                        || boxtop.0 < ld.bbox[crate::level::BOXBOTTOM].0
                        || boxbottom.0 > ld.bbox[crate::level::BOXTOP].0;
                    if !disjoint
                        && crate::level::point_on_line_side(pe_x, pe_y, ld)
                            != crate::level::point_on_line_side(ls_x, ls_y, ld)
                    {
                        blocked = true;
                        return false;
                    }
                }
                true
            });
            if !keep_going {
                break 'outer;
            }
        }
    }
    blocked
}

/// Boom `P_SpawnBrainTargets` (`P_ENEMY.C:1635-1661`): called by
/// `P_SetupLevel` for commercial levels after `P_LoadThings` and before
/// `P_SpawnSpecials`, and again by `P_UnArchiveWorld` on save load. The
/// `brain.easy` / `targeton` state is always reset.
pub fn spawn_brain_targets(level: &mut crate::level::Level) {
    level.brain_targets.clear();
    level.brain_target_on = 0;
    level.brain_easy = false;
    if !level.is_commercial {
        return;
    }
    for (i, mo) in level.things.iter().enumerate() {
        if mo.active && mo.mobj_type == MobjType::MT_BOSSTARGET {
            level.brain_targets.push(i);
        }
    }
}

/// Boom `P_TouchSpecialThing` (`P_INTER.C:289-525`) for cl9. Wraps the
/// shared pickup helper with Boom's item/gamemode/netgame rules without
/// touching cl2-4.
pub fn touch_special_thing_boom(
    mobj: &crate::things::Mobj,
    body: &mut PlayerBody,
    tables: &GameTables,
    is_commercial: bool,
    skill: u8,
    netgame: bool,
    deathmatch: u8,
) -> (bool, Option<SfxId>) {
    touch_special_thing_boom_with_toucher(
        mobj,
        body,
        tables,
        body.z,
        body.height,
        body.mobj_health,
        is_commercial,
        skill,
        netgame,
        deathmatch,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn touch_special_thing_boom_with_toucher(
    mobj: &crate::things::Mobj,
    body: &mut PlayerBody,
    tables: &GameTables,
    toucher_z: Fixed,
    toucher_height: Fixed,
    toucher_health: i32,
    is_commercial: bool,
    skill: u8,
    netgame: bool,
    deathmatch: u8,
) -> (bool, Option<SfxId>) {
    use crate::things::{
        IT_BLUECARD, IT_BLUESKULL, IT_REDCARD, IT_REDSKULL, IT_YELLOWCARD, IT_YELLOWSKULL,
        MF_COUNTITEM, MF_DROPPED,
    };

    let delta = mobj.z - toucher_z;
    if delta > toucher_height || delta < Fixed(-8 * FRACUNIT) {
        return (false, None);
    }
    if toucher_health <= 0 {
        return (false, None);
    }

    let card = match mobj.mobj_type {
        MobjType::MT_MISC4 => Some((IT_BLUECARD, MessageKey::BlueKeycard)),
        MobjType::MT_MISC6 => Some((IT_YELLOWCARD, MessageKey::YellowKeycard)),
        MobjType::MT_MISC5 => Some((IT_REDCARD, MessageKey::RedKeycard)),
        MobjType::MT_MISC9 => Some((IT_BLUESKULL, MessageKey::BlueSkullKey)),
        MobjType::MT_MISC7 => Some((IT_YELLOWSKULL, MessageKey::YellowSkullKey)),
        MobjType::MT_MISC8 => Some((IT_REDSKULL, MessageKey::RedSkullKey)),
        _ => None,
    };
    if let Some((card, msg)) = card {
        if !body.cards[card] {
            body.message = Some(msg);
            // Boom `P_GiveCard`: `bonuscount = BONUSADD; cards[card] = 1;`
            // only when the card is new.
            body.bonuscount = 6;
            body.cards[card] = true;
        }
        if netgame {
            // Cards stay on the map and return before itemcount/remove/sound.
            return (false, None);
        }
        if (mobj.flags & MF_COUNTITEM) != 0 {
            body.item_count += 1;
        }
        body.bonuscount += 6;
        return (true, Some(SfxId::Itemup));
    }

    let dropped = (mobj.flags & MF_DROPPED) != 0;
    if netgame && deathmatch != 2 && !dropped {
        let weapon_pickup = match mobj.mobj_type {
            MobjType::MT_SHOTGUN => Some(crate::weapons::WP_SHOTGUN),
            MobjType::MT_SUPERSHOTGUN => Some(crate::weapons::WP_SUPERSHOTGUN),
            MobjType::MT_CHAINGUN => Some(crate::weapons::WP_CHAINGUN),
            MobjType::MT_MISC27 => Some(crate::weapons::WP_MISSILE),
            MobjType::MT_MISC28 => Some(crate::weapons::WP_PLASMA),
            MobjType::MT_MISC25 => Some(crate::weapons::WP_BFG),
            MobjType::MT_MISC26 => Some(crate::weapons::WP_CHAINSAW),
            _ => None,
        };
        if let Some(wp) = weapon_pickup {
            if body.weapons.owned[wp] {
                return (false, None);
            }
            body.bonuscount += 6;
            body.weapons.owned[wp] = true;
            let clips = if deathmatch != 0 { 5 } else { 2 };
            let ammo_type = body.weapons.ammo_type_for(wp);
            if ammo_type < 4 {
                let double_ammo = skill == 0 || skill == 4;
                let _ = body.weapons.give_ammo_scaled(ammo_type, clips, double_ammo);
            }
            body.weapons.pending_weapon = wp;
            // Boom P_GiveWeapon returns false after playing the pickup sound,
            // so P_TouchSpecialThing skips the message/itemcount/remove/tail.
            return (false, Some(SfxId::Wpnup));
        }
    }

    if mobj.mobj_type == MobjType::MT_MEGA && !is_commercial {
        // Boom: `case SPR_MEGA: if (gamemode != commercial) return;`
        return (false, None);
    }

    if mobj.mobj_type == MobjType::MT_MISC15 && body.allmap_tics != 0 {
        // Boom `P_GivePower(pw_allmap)` refuses when the power is active.
        return (false, None);
    }

    crate::things::touch_special_thing_with_skill_toucher(
        mobj,
        body,
        tables,
        toucher_z,
        toucher_height,
        toucher_health,
        skill,
    )
}

/// Boom `P_SpawnSpecials` timer/frag-limit initialization (`P_SPEC.C:2375-2403`).
/// `avg` is `-avg` present, `timer_secs` is `atoi(myargv[i+1])` for `-timer`,
/// and `frags` is `atoi(myargv[i+1])` for `-frags` (<= 0 defaults to 10).
/// All three only take effect when `deathmatch` is active.
pub fn boom_spawn_level_limits(
    level: &mut Level,
    avg: bool,
    timer_secs: Option<i32>,
    frags: Option<i32>,
) {
    level.level_timer_tics = None;
    level.boom_level_frag_limit = None;
    if level.deathmatch == 0 {
        return;
    }
    if avg {
        level.level_timer_tics = Some(20 * 60 * 35);
    }
    if let Some(secs) = timer_secs {
        level.level_timer_tics = Some(secs.wrapping_mul(60).wrapping_mul(35));
    }
    if let Some(frags) = frags {
        level.boom_level_frag_limit = Some(if frags <= 0 { 10 } else { frags });
    }
}

/// Boom `P_UpdateSpecials` timer/frag-limit checks (`P_SPEC.C:2272-2307`).
/// Animation/buttons are handled elsewhere; callers invoke this at the
/// `P_UpdateSpecials` point in the tic.
pub fn boom_update_specials(level: &mut Level, active_body: &PlayerBody) {
    // `levelTimer` decrements before the debug frag check, and exits only when
    // the count becomes exactly zero (`if (!levelTimeCount)`).
    if let Some(ref mut count) = level.level_timer_tics {
        *count = count.wrapping_sub(1);
        if *count == 0 {
            level.exit_requested = Some(crate::intermission::ExitKind::Normal);
        }
    }
    if let Some(limit) = level.boom_level_frag_limit {
        let active_idx = active_body.player_index.min(BOOM_MAXPLAYERS - 1);
        let mut exit_flag = false;
        for k in 0..BOOM_MAXPLAYERS {
            if !level.playeringame[k] {
                continue;
            }
            let mut fragcount: i32 = 0;
            for m in 0..BOOM_MAXPLAYERS {
                if !level.playeringame[m] {
                    continue;
                }
                let frags = if k == active_idx {
                    active_body.frags.get(m).copied().unwrap_or(0)
                } else {
                    level
                        .pbodies
                        .get(k)
                        .and_then(|b| b.as_ref())
                        .and_then(|b| b.frags.get(m).copied())
                        .unwrap_or(0)
                };
                let term = if m != k {
                    frags
                } else {
                    frags.wrapping_neg()
                };
                fragcount = fragcount.wrapping_add(term);
            }
            if fragcount >= limit {
                exit_flag = true;
                break;
            }
        }
        if exit_flag {
            level.exit_requested = Some(crate::intermission::ExitKind::Normal);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_default_matches_boom_v202_layout() {
        let opts = BoomOptions::default();
        let bytes = opts.encode();
        let mut expected = [0u8; BOOM_OPTION_SIZE];
        expected[0] = 1; // monsters_remember
        expected[1] = 1; // variable_friction
        expected[2] = 1; // weapon_recoil
        expected[3] = 1; // allow_pushers
        expected[5] = 1; // player_bobbing
        expected[10..14].copy_from_slice(&1993u32.to_be_bytes());
        assert_eq!(bytes, expected);
        assert_eq!(BoomOptions::decode(&bytes), Some(opts));
    }

    #[test]
    fn options_decode_all_fields_and_ignore_padding() {
        let opts = BoomOptions {
            monsters_remember: false,
            variable_friction: true,
            weapon_recoil: false,
            allow_pushers: true,
            player_bobbing: false,
            respawnparm: true,
            fastparm: true,
            nomonsters: true,
            demo_insurance: true,
            rngseed: 0x1234_5678,
        };
        let encoded = opts.encode();
        assert_eq!(&encoded[10..14], &[0x12, 0x34, 0x56, 0x78]);
        let mut padded = encoded;
        padded[14] = 0xaa;
        padded[63] = 0x55;
        assert_eq!(BoomOptions::decode(&padded), Some(opts));

        let mut raw = [0u8; BOOM_OPTION_SIZE];
        raw[0] = 2; // nonzero byte is true
        raw[2] = 0xff;
        raw[5] = 1;
        raw[9] = 1;
        raw[10..14].copy_from_slice(&[0xde, 0xad, 0xbe, 0xef]);
        let decoded = BoomOptions::decode(&raw).unwrap();
        assert!(decoded.monsters_remember);
        assert!(!decoded.variable_friction);
        assert!(decoded.weapon_recoil);
        assert!(!decoded.allow_pushers);
        assert!(decoded.player_bobbing);
        assert!(!decoded.respawnparm);
        assert!(!decoded.fastparm);
        assert!(!decoded.nomonsters);
        assert!(decoded.demo_insurance);
        assert_eq!(decoded.rngseed, 0xdead_beef);
        assert_eq!(BoomOptions::decode(&raw[..63]), None);
    }

    #[test]
    fn boom_rng_matches_reference_vectors() {
        let mut rng = BoomRng::new_with_seed(1993);
        assert_eq!(rng.seeds[0], 0x1069_efb7);
        assert_eq!(rng.seeds[1], 0x75b8_408b);
        assert_eq!(rng.seeds[2], 0xe05d_be4f);
        assert_eq!(rng.seeds[49], 0xc246_a8cb);
        assert_eq!(rng.rndindex, 0);
        assert_eq!(rng.prndindex, 0);

        let misc: Vec<u8> = (0..6)
            .map(|_| rng.p_random(PrClass::PrMisc, false, 0, 0))
            .collect();
        assert_eq!(misc, vec![219, 223, 101, 18, 59, 213]);
        assert_eq!(rng.prndindex, 6);
        assert_eq!(rng.rndindex, 0);
        assert_eq!(rng.prnd_index(), 6);
        assert_eq!(rng.rnd_index(), 0);

        let mut rng = BoomRng::new_with_seed(1993);
        let mixed: Vec<u8> = [PrClass::PrSkullfly, PrClass::PrDamage, PrClass::PrMisc,
            PrClass::PrLights, PrClass::PrAllInOne, PrClass::PrDamage]
            .into_iter()
            .map(|c| rng.p_random(c, false, 0, 0))
            .collect();
        assert_eq!(mixed, vec![36, 10, 219, 193, 98, 219]);
        assert_eq!(rng.prndindex, 1);
        assert_eq!(rng.rndindex, 5);
        assert_eq!(rng.prnd_index(), 1);
        assert_eq!(rng.rnd_index(), 5);
        assert_eq!(rng.seeds[49], 0xd351_1be6);

        let mut rng = BoomRng::new_with_seed(1993);
        let insured: Vec<u8> = [PrClass::PrSkullfly, PrClass::PrDamage, PrClass::PrMisc,
            PrClass::PrLights, PrClass::PrAllInOne, PrClass::PrDamage,
            PrClass::PrSkullfly, PrClass::PrMisc]
            .into_iter()
            .map(|c| rng.p_random(c, true, 10, 3))
            .collect();
        assert_eq!(insured, vec![55, 140, 12, 78, 85, 75, 109, 16]);
        assert_eq!(rng.prndindex, 2);
        assert_eq!(rng.rndindex, 6);
        assert_eq!(rng.seeds[0], 0x8cc2_4ffd);
        assert_eq!(rng.seeds[1], 0x4d14_a80d);
        assert_eq!(rng.seeds[7], 0x763c_65d6);
        assert_eq!(rng.seeds[48], 0x4651_707d);
        assert_eq!(rng.seeds[49], 0x80ad_d522);

        let mut rng = BoomRng::new_with_seed(1993);
        assert_eq!(rng.p_random(PrClass::PrSkullfly, true, 0, 5), 227);

        let mut zero = BoomRng::new_with_seed(0);
        assert_eq!(zero.p_random(PrClass::PrAllInOne, false, 0, 0), 25);
        assert_eq!(zero.seeds[49], 704_202_408);

        let mut max = BoomRng::new_with_seed(u32::MAX);
        assert_eq!(max.p_random(PrClass::PrAllInOne, false, 0, 0), 230);
        assert_eq!(max.seeds[49], 0xd60d_7afe);
        assert_eq!(max.seeds[0], 0xfffe_f233);
    }

    #[test]
    fn boom_rng_insurance_changes_seed_selection_and_gametic_term() {
        let mut no_ins = BoomRng::new_with_seed(1993);
        let mut yes_ins = BoomRng::new_with_seed(1993);
        let a = no_ins.p_random(PrClass::PrLights, false, 50, 10);
        let b = yes_ins.p_random(PrClass::PrLights, true, 50, 10);
        // no_ins folded into pr_all_in_one; yes_ins used pr_lights and added 280.
        let mut expected = BoomRng::new_with_seed(1993);
        assert_eq!(a, expected.p_random(PrClass::PrAllInOne, false, 0, 0));
        let mut expected = BoomRng::new_with_seed(1993);
        assert_eq!(b, expected.p_random(PrClass::PrLights, true, 50, 10));
    }

    #[test]
    fn demo_header_layout_and_roundtrip() {
        let header = BoomDemoHeader {
            compatibility: true,
            skill: 4,
            episode: 3,
            map: 7,
            deathmatch: 2,
            console_player: 2,
            options: BoomOptions {
                monsters_remember: false,
                variable_friction: true,
                weapon_recoil: false,
                allow_pushers: true,
                player_bobbing: false,
                respawnparm: true,
                fastparm: false,
                nomonsters: true,
                demo_insurance: true,
                rngseed: 0x1122_3344,
            },
            player_in_game: [true, false, true, false],
        };
        let bytes = header.encode();
        assert_eq!(bytes.len(), BOOM_DEMO_HEADER_SIZE);
        assert_eq!(bytes[0], 202);
        assert_eq!(&bytes[1..7], &BOOM_DEMO_SIGNATURE);
        assert_eq!(bytes[7], 1);
        assert_eq!(&bytes[8..13], &[4, 3, 7, 2, 2]);
        assert_eq!(&bytes[13..14], &[0]); // monsters_remember false
        assert_eq!(&bytes[23..27], &[0x11, 0x22, 0x33, 0x44]);
        assert_eq!(&bytes[77..81], &[1, 0, 1, 0]);
        assert!(bytes[81..109].iter().all(|&b| b == 0));

        assert_eq!(BoomDemoHeader::decode(&bytes), Ok(header));
    }

    #[test]
    fn demo_parser_strict_version_signature_tics_and_footer() {
        let header = BoomDemoHeader::default();
        let mut data = header.encode().to_vec();
        data.extend_from_slice(&[50, (-24i8) as u8, 0xfe, 0x05]);
        data.push(DEMOMARKER);
        // Minimal DSDA-style footer with a PWAD directory containing CMDLINE.
        let cmdline = b"-set overrun_spechit_emulate=0 -set overrun_missedbackside_emulate=1";
        let mut footer = Vec::new();
        let pwad_ofs = 0usize;
        footer.extend_from_slice(b"PWAD");
        footer.extend_from_slice(&1i32.to_le_bytes()); // numlumps
        let dir_ofs = 12usize;
        footer.extend_from_slice(&(dir_ofs as i32).to_le_bytes());
        // PWAD directory entry (16 bytes) after 12-byte header, lump data after it.
        let lump_ofs = 12 + 16;
        footer.extend_from_slice(&(lump_ofs as i32).to_le_bytes());
        footer.extend_from_slice(&(cmdline.len() as i32).to_le_bytes());
        footer.extend_from_slice(b"CMDLINE\0");
        footer.extend_from_slice(cmdline);
        assert_eq!(pwad_ofs, 0);
        data.extend_from_slice(&footer);

        let demo = BoomDemo::parse(&data).unwrap();
        assert_eq!(demo.header, header);
        assert_eq!(demo.tics.len(), 1);
        assert_eq!(demo.tics[0].forward_move, 50);
        assert_eq!(demo.tics[0].side_move, -24);
        assert_eq!(demo.tics[0].angle_turn, -512);
        assert_eq!(demo.tics[0].buttons, 0x05);
        assert!(!demo.overrun.spechit_emulate);
        assert!(demo.overrun.reject_emulate);
        assert!(demo.overrun.intercept_emulate);
        assert!(demo.overrun.missedbackside_emulate);
        assert!(!DemoOverrunConfig::default().missedbackside_emulate);
    }

    #[test]
    fn demo_parser_rejects_non_202_and_bad_signature() {
        for version in [0u8, 109, 200, 201, 203, 255] {
            let mut data = BoomDemoHeader::default().encode();
            data[0] = version;
            assert_eq!(
                BoomDemo::parse(&data).unwrap_err(),
                BoomDemoParseError::UnsupportedVersion(version)
            );
        }
        let mut bad_sig = BoomDemoHeader::default().encode();
        bad_sig[1] ^= 0xff;
        assert_eq!(
            BoomDemo::parse(&bad_sig).unwrap_err(),
            BoomDemoParseError::BadSignature
        );
        assert_eq!(
            BoomDemo::parse(&[]).unwrap_err(),
            BoomDemoParseError::TooShort
        );
        let mut short = BoomDemoHeader::default().encode().to_vec();
        short.truncate(BOOM_DEMO_HEADER_SIZE - 1);
        assert_eq!(BoomDemo::parse(&short).unwrap_err(), BoomDemoParseError::TooShort);
    }

    #[test]
    fn recorder_roundtrips_header_tics_and_end_marker() {
        let header = BoomDemoHeader::default();
        let mut recorder = BoomDemoRecorder::new(header, BOOM_MIN_MAX_DEMO_SIZE).unwrap();
        let mut cmd = TicCmd {
            forward_move: 50,
            side_move: -24,
            angle_turn: 128,
            buttons: 0x05,
        };
        assert!(recorder.write_tic(&mut cmd));
        assert_eq!(cmd.angle_turn, 256);
        let bytes = recorder.finish().to_vec();
        assert_eq!(bytes.len(), BOOM_DEMO_HEADER_SIZE + 4 + 1);
        assert_eq!(*bytes.last().unwrap(), DEMOMARKER);
        let parsed = BoomDemo::parse(&bytes).unwrap();
        assert_eq!(parsed.header, header);
        assert_eq!(parsed.tics, vec![cmd]);
    }

    #[test]
    fn recorder_grows_buffer_instead_of_stopping_at_capacity() {
        let header = BoomDemoHeader::default();
        let mut recorder = BoomDemoRecorder::new(header, BOOM_MIN_MAX_DEMO_SIZE).unwrap();
        let mut cmd = TicCmd::default();
        for _ in 0..33_000 {
            assert!(recorder.write_tic(&mut cmd));
        }
        assert!(!recorder.is_finished());
        assert_eq!(recorder.tics_written(), 33_000);
        assert_eq!(
            recorder.len(),
            BOOM_DEMO_HEADER_SIZE + 33_000 * 4
        );
        assert!(recorder.max_size > BOOM_MIN_MAX_DEMO_SIZE);
        let bytes = recorder.finish().to_vec();
        assert_eq!(*bytes.last().unwrap(), DEMOMARKER);
        let parsed = BoomDemo::parse(&bytes).unwrap();
        assert_eq!(parsed.tics.len(), 33_000);
    }

    #[test]
    fn boom_state_header_and_level_lifecycle() {
        let mut state = BoomState::default();
        assert_eq!(state.options, BoomOptions::default());
        assert!(!state.compatibility);
        assert_eq!(state.levelstarttic, 0);
        assert_eq!(state.rng, BoomRng::new_with_seed(BOOM_DEFAULT_RNGSEED));

        state.begin_level(123);
        let options = BoomOptions {
            monsters_remember: false,
            variable_friction: false,
            weapon_recoil: false,
            allow_pushers: false,
            player_bobbing: false,
            respawnparm: true,
            fastparm: true,
            nomonsters: true,
            demo_insurance: true,
            rngseed: 0x1122_3344,
        };
        let header = BoomDemoHeader {
            compatibility: true,
            options,
            ..BoomDemoHeader::default()
        };
        state.apply_header(&header);
        assert!(state.compatibility);
        assert_eq!(state.options, options);
        assert_eq!(state.rng, BoomRng::new_with_seed(options.rngseed));
        // `apply_header` only replaces options/compatibility/RNG; the caller
        // records the level load's gametic with `begin_level`.
        assert_eq!(state.levelstarttic, 123);

        state.begin_level(456);
        assert_eq!(state.levelstarttic, 456);
        state.rng.clear(7);
        state.reset_rng();
        assert_eq!(state.rng, BoomRng::new_with_seed(options.rngseed));
    }

    #[test]
    fn shuffled_rngseed_wraps_like_boom_ulong_addition() {
        assert_eq!(shuffled_rngseed(1993, 1000, 35), 3028);
        assert_eq!(shuffled_rngseed(u32::MAX, 2, 3), 4);
    }

    #[test]
    fn friction_from_line_matches_boom_p_spawnfriction_math() {
        // Length 128: friction = 0x1EB8 * 128 / 0x80 + 0xD000 = 0xEEB8 (ice).
        let (ice, ice_move) = friction_from_line(Fixed(128 << FRACBITS), Fixed::ZERO);
        assert_eq!(ice, Fixed(0xEEB8));
        assert_eq!(ice_move, ((0x10092 - 0xEEB8) * 0x70) / 0x158);

        // Length 32: friction = 0x1EB8 * 32 / 0x80 + 0xD000 = 0xD7AE (mud).
        let (mud, mud_move) = friction_from_line(Fixed::ZERO, Fixed(32 << FRACBITS));
        assert_eq!(mud, Fixed(0xD7AE));
        assert_eq!(mud_move, ((0xD7AE - 0xDB34) * 0xA) / 0x80);

        // P_AproxDistance uses max + min/2 (with integer truncation).
        let (diag, _) = friction_from_line(Fixed(48 << FRACBITS), Fixed(32 << FRACBITS));
        let expected_len = 48 + 32 - (32 >> 1); // 64
        assert_eq!(expected_len, 64);
        assert_eq!(
            diag,
            Fixed((0x1EB8 * expected_len) / 0x80 + 0xD000)
        );
        assert_eq!(diag, Fixed(0xDF5C));

        // Length 100 is still below ORIG_FRICTION (0xE7FF); the next integer
        // length crosses it into ice.
        let (just_mud, _) = friction_from_line(Fixed(100 << FRACBITS), Fixed::ZERO);
        let (just_ice, _) = friction_from_line(Fixed(101 << FRACBITS), Fixed::ZERO);
        assert_eq!(just_mud, Fixed(0xE7FF));
        assert_eq!(just_ice, Fixed(0xE83D));
        assert!(just_mud < ORIG_FRICTION);
        assert!(just_ice > ORIG_FRICTION);
    }

    #[test]
    fn friction_can_apply_prefers_normal_then_lower_value() {
        assert!(friction_can_apply(ORIG_FRICTION, Fixed(0xF000)));
        assert!(friction_can_apply(ORIG_FRICTION, Fixed(0xD000)));
        assert!(friction_can_apply(Fixed(0xF000), Fixed(0xE900)));
        assert!(!friction_can_apply(Fixed(0xD000), Fixed(0xD800)));
        assert!(!friction_can_apply(Fixed(0xD800), Fixed(0xD800)));
        assert!(!friction_can_apply(Fixed(0xF000), Fixed(0xF800)));
    }

    #[test]
    fn move_factor_ice_sludge_and_compatibility() {
        let mut state = BoomState::default();
        // Normal friction: no change, factor 2048, movefactor untouched.
        let mut mf = 1234;
        assert_eq!(
            get_move_factor(
                &state,
                false,
                ORIG_FRICTION,
                &mut mf,
                Fixed::ZERO,
                Fixed::ZERO,
            ),
            ORIG_FRICTION_FACTOR
        );
        assert_eq!(mf, 1234);

        // Ice uses the stored movefactor once and resets it.
        let ice = Fixed(0xF000);
        let mut mf = 777;
        assert_eq!(
            get_move_factor(&state, false, ice, &mut mf, Fixed::ZERO, Fixed::ZERO),
            777
        );
        assert_eq!(mf, ORIG_FRICTION_FACTOR);

        // Sludge scales with momentum thresholds and resets movefactor.
        let mud = Fixed(0xD000);
        let mut mf = 512;
        assert_eq!(
            get_move_factor(
                &state,
                false,
                mud,
                &mut mf,
                Fixed(MORE_FRICTION_MOMENTUM),
                Fixed::ZERO,
            ),
            512
        );
        assert_eq!(mf, ORIG_FRICTION_FACTOR);
        let mut mf = 512;
        assert_eq!(
            get_move_factor(
                &state,
                false,
                mud,
                &mut mf,
                Fixed(MORE_FRICTION_MOMENTUM + 1),
                Fixed::ZERO,
            ),
            1024
        );
        assert_eq!(mf, ORIG_FRICTION_FACTOR);
        let mut mf = 512;
        assert_eq!(
            get_move_factor(
                &state,
                false,
                mud,
                &mut mf,
                Fixed(MORE_FRICTION_MOMENTUM * 2 + 1),
                Fixed::ZERO,
            ),
            2048
        );
        let mut mf = 512;
        assert_eq!(
            get_move_factor(
                &state,
                false,
                mud,
                &mut mf,
                Fixed(MORE_FRICTION_MOMENTUM * 4 + 1),
                Fixed::ZERO,
            ),
            4096
        );

        // Noclip / CF_NOMOMENTUM-style no_friction skips all friction logic.
        let mut mf = 999;
        assert_eq!(
            get_move_factor(&state, true, ice, &mut mf, Fixed::ZERO, Fixed::ZERO),
            ORIG_FRICTION_FACTOR
        );
        assert_eq!(mf, 999);

        // Compatibility disables variable friction entirely.
        state.compatibility = true;
        let mut mf = 999;
        assert_eq!(
            get_move_factor(&state, false, ice, &mut mf, Fixed::ZERO, Fixed::ZERO),
            ORIG_FRICTION_FACTOR
        );
        assert_eq!(mf, 999);
    }

    #[test]
    fn touching_arena_preserves_boom_secnode_ordering_and_reuses_nodes() {
        let mut touch = BoomTouching::new(3);
        let actor = BoomSecActor::Mobj(0);
        touch.add_secnode(actor, 0);
        touch.add_secnode(actor, 1);
        assert_eq!(touch.actor_head(actor), Some(1));
        assert_eq!(touch.nodes[1].tnext, Some(0));
        assert_eq!(touch.sector_head(0), Some(0));
        assert_eq!(touch.sector_head(1), Some(1));

        // Re-seeing sector 0 reuses its existing node without moving it.
        // Mark all absent first, as P_CreateSecNodeList does.
        let mut cur = touch.actor_head(actor);
        while let Some(ni) = cur {
            touch.nodes[ni].present = false;
            cur = touch.nodes[ni].tnext;
        }
        touch.add_secnode(actor, 0);
        assert_eq!(touch.actor_head(actor), Some(1));
        assert_eq!(touch.nodes[1].tnext, Some(0));
        assert!(touch.nodes[0].present);
        assert!(!touch.nodes[1].present);

        // Adding a new sector prepends a node on both threads.
        touch.add_secnode(actor, 2);
        let new_head = touch.actor_head(actor).unwrap();
        assert_eq!(new_head, 2);
        assert_eq!(touch.nodes[new_head].tnext, Some(1));
        assert_eq!(touch.sector_head(2), Some(new_head));

        // Delete vacated sector 1; node returns to free list.
        touch.remove_node(actor, 1);
        assert_eq!(touch.actor_head(actor), Some(2));
        assert_eq!(touch.nodes[2].tnext, Some(0));
        assert_eq!(touch.nodes[0].tprev, Some(2));
        assert_eq!(touch.sector_head(1), None);
        assert_eq!(touch.free, vec![1]);

        // Clearing the actor unlinks every remaining node from its sector.
        touch.clear_actor(actor);
        assert_eq!(touch.actor_head(actor), None);
        assert_eq!(touch.sector_head(0), None);
        assert_eq!(touch.sector_head(2), None);
        assert_eq!(touch.free.len(), 3);
    }

    #[test]
    fn boom_thing_blocks_requires_solid_mover_and_non_noclip_solid_thing() {
        use crate::info::{MF_NOCLIP, MF_SOLID};
        assert!(boom_thing_blocks(MF_SOLID, MF_SOLID));
        assert!(!boom_thing_blocks(0, MF_SOLID)); // non-solid mover
        assert!(!boom_thing_blocks(MF_SOLID, 0)); // non-solid thing
        assert!(!boom_thing_blocks(MF_SOLID, MF_SOLID | MF_NOCLIP));
        assert!(!boom_thing_blocks(MF_SOLID | MF_NOCLIP, MF_SOLID));
    }

    #[test]
    fn sky_transfer_property_lines_gate_to_cl9_and_leave_rng_untouched() {
        use crate::compat::{
            CompatFlags, BOOM_LEVEL_BASE, DOOM2_BASE, FINAL_DOOM_BASE, ULTIMATE_DOOM_BASE,
        };
        use crate::player::NetGameConfig;
        use doom_wad::map::{
            MapLinedef, MapLumps, MapSector, MapSidedef, MapSubsector, MapVertex, NO_INDEX,
        };

        let mut raw = Vec::new();
        for value in [2i16, -3, 2, 1, 6, -1, 0, 5, -1] {
            raw.extend_from_slice(&value.to_le_bytes());
        }
        let sector = |tag| MapSector {
            floor_height: 0,
            ceiling_height: 128,
            floor_pic: *b"FLOOR4_8",
            ceiling_pic: *b"F_SKY1\0\0",
            light_level: 160,
            special: 0,
            tag,
        };
        let side = |sector, top_tex| MapSidedef {
            texture_offset: 4,
            row_offset: 5,
            top_texture: top_tex,
            bottom_texture: [0; 8],
            mid_texture: [0; 8],
            sector,
        };
        let line = |special, tag, side_idx| MapLinedef {
            v1: 0,
            v2: 1,
            flags: 0,
            special,
            tag,
            sidenum: [side_idx, NO_INDEX],
        };
        let lumps = MapLumps {
            things: vec![],
            linedefs: vec![
                line(272, 7, 0),
                line(272, 0, 1),
                line(242, 9, 1),
                line(271, 7, 1),
            ],
            sidedefs: vec![
                side(0, *b"SKYTRN1\0"),
                side(1, *b"SKYTRN2\0"),
            ],
            vertexes: vec![MapVertex::from_map_units(0, 0), MapVertex::from_map_units(64, 0)],
            blockmap_vertexes: vec![],
            segs: vec![],
            subsectors: vec![MapSubsector { num_segs: 0, first_seg: 0 }],
            nodes: vec![],
            sectors: vec![sector(0), sector(7), sector(7), sector(9)],
            reject: vec![],
            blockmap: raw,
        };
        let build = |compat| {
            let mut rng = DoomRng::new();
            Level::from_map_lumps_with_netgame_tables_boom(
                &lumps,
                1,
                false,
                NetGameConfig::default(),
                compat,
                GameTables::vanilla(),
                BoomState::new(BoomOptions::default()),
                &mut rng,
            )
            .expect("minimal boom level")
        };

        for compat in [
            DOOM2_BASE,
            ULTIMATE_DOOM_BASE,
            FINAL_DOOM_BASE,
            BOOM_LEVEL_BASE.difference(CompatFlags::BOOM_LOADING),
        ] {
            let level = build(compat);
            assert!(level.sectors.iter().all(|s| s.sky_line.is_none()));
            assert!(level.sectors.iter().all(|s| s.heightsec.is_none()));
        }

        let mut level = build(BOOM_LEVEL_BASE);
        assert_eq!(level.sectors[0].sky_line, Some(1));
        assert_eq!(level.sectors[1].sky_line, Some(3));
        assert_eq!(level.sectors[2].sky_line, Some(3));
        assert_eq!(level.sectors[3].sky_line, None);
        assert_eq!(level.sectors[3].heightsec, Some(1));

        for sec in &mut level.sectors {
            sec.sky_line = None;
        }
        let rng_before = level.boom.rng.clone();
        let thinkers_before = level.thinker_order.clone();
        spawn_boom_property_lines(&mut level);
        assert_eq!(level.boom.rng, rng_before);
        assert_eq!(level.thinker_order, thinkers_before);
        assert_eq!(level.sectors[0].sky_line, Some(1));
        assert_eq!(level.sectors[1].sky_line, Some(3));
        assert_eq!(level.sectors[2].sky_line, Some(3));
        assert_eq!(level.sectors[3].sky_line, None);
        assert_eq!(level.sectors[3].heightsec, Some(1));
    }

    #[test]
    fn boom_sky_hack_rules_match_cl9_and_vanilla() {
        let front_ceil = Fixed::from_int(128);
        let back_ceil = Fixed::from_int(160);
        let z = Fixed::from_int(140);

        // Vanilla: any two-sided sky wall under the front ceiling eats the shot.
        assert!(boom_sky_hack_blocks_shot(
            false, true, front_ceil, true, back_ceil, Fixed::from_int(100)
        ));
        // cl9: back ceiling >= z falls through to spawn a puff.
        assert!(!boom_sky_hack_blocks_shot(
            true, true, front_ceil, true, back_ceil, Fixed::from_int(100)
        ));
        // cl9: back ceiling < z still eats the shot.
        assert!(boom_sky_hack_blocks_shot(
            true, true, front_ceil, true, Fixed::from_int(64), z
        ));
        // Above the front ceiling is always swallowed; non-sky front never is.
        assert!(boom_sky_hack_blocks_shot(
            true, true, front_ceil, false, back_ceil, Fixed::from_int(200)
        ));
        assert!(!boom_sky_hack_blocks_shot(
            true, false, front_ceil, true, back_ceil, z
        ));

        // Missile removal: vanilla removes on any sky wall; cl9 only above
        // the back ceiling.
        assert!(boom_sky_missile_removed(false, true, back_ceil, Fixed::from_int(100)));
        assert!(!boom_sky_missile_removed(true, true, back_ceil, Fixed::from_int(100)));
        assert!(boom_sky_missile_removed(true, true, back_ceil, Fixed::from_int(200)));
        assert!(!boom_sky_missile_removed(true, false, back_ceil, Fixed::from_int(200)));
    }
}
