//! Mutable simulation tables seeded from the Vanilla 1.10 defaults.
//!
//! With no DeHackEd/BEX patch loaded, every field here is byte-for-byte equal
//! to the original constants in `info.rs`, `weapons.rs`, and
//! `intermission.rs`. DeH patches mutate a `GameTables` instance before a
//! level is constructed; simulation reads go through that instance.

use crate::fixed::FRACUNIT;
use crate::info::{
    Action, MobjInfo, MobjType, SpriteNum, State, StateNum, MF_COUNTKILL, MF_TRANSLUCENT,
    MOBJINFO, NUMSTATES, NUMMOBJTYPES, NUMSPRITES, SPRNAMES, STATES,
};
use crate::intermission::{CPARS, PARS};
use crate::sound::SfxId;
use crate::weapons::{BASE_MAX_AMMO, CLIP_AMMO, WP_BFG, WP_CHAINSAW, WP_CHAINGUN, WP_FIST, WP_MISSILE, WP_NOCHANGE, WP_PISTOL, WP_PLASMA, WP_SHOTGUN, WP_SUPERSHOTGUN};

/// Vanilla `weaponinfo_t` (`doom_og/d_items.c`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WeaponInfo {
    pub ammo: usize,
    pub upstate: StateNum,
    pub downstate: StateNum,
    pub readystate: StateNum,
    pub atkstate: StateNum,
    pub flashstate: StateNum,
    /// MBF21 field; stored for compatibility but unused in Vanilla core.
    pub ammo_per_shot: i32,
}

/// DeH `Misc` section values (`p_inter.c` globals and `misc.c` compatibility).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MiscTables {
    pub initial_health: i32,
    pub initial_bullets: i32,
    pub max_health: i32,
    pub max_health_bonus: i32,
    pub max_armor: i32,
    pub green_armor_class: i32,
    pub blue_armor_class: i32,
    pub max_soul: i32,
    pub soul_health: i32,
    pub mega_health: i32,
    pub god_health: i32,
    pub idfa_armor: i32,
    pub idfa_armor_class: i32,
    pub idkfa_armor: i32,
    pub idkfa_armor_class: i32,
    pub bfg_cells: i32,
    pub monsters_infight: i32,
    /// DeH `Misc` raw values. `deh_applyCompatibility` derives the final
    /// `max_health`/`max_health_bonus`/`max_soul`/`mega_health` fields below
    /// from these values and the `*_modified` flags after each patch file.
    pub raw_max_health: i32,
    pub raw_max_soul: i32,
    pub raw_mega_health: i32,
    pub max_health_modified: bool,
    pub max_soul_modified: bool,
    pub mega_health_modified: bool,
}

impl Default for MiscTables {
    fn default() -> Self {
        Self {
            initial_health: 100,
            initial_bullets: 50,
            max_health: 100,
            max_health_bonus: 200,
            max_armor: 200,
            green_armor_class: 1,
            blue_armor_class: 2,
            max_soul: 200,
            soul_health: 100,
            mega_health: 200,
            god_health: 100,
            idfa_armor: 200,
            idfa_armor_class: 2,
            idkfa_armor: 200,
            idkfa_armor_class: 2,
            bfg_cells: 40,
            monsters_infight: 0,
            raw_max_health: 100,
            raw_max_soul: 200,
            raw_mega_health: 200,
            max_health_modified: false,
            max_soul_modified: false,
            mega_health_modified: false,
        }
    }
}

/// DSDA extended `Frame` metadata beyond the fixed `NUMSTATES` table.
/// Only populated when the host enables extended DeH tables (Boom/cl9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtendedState {
    /// DEH frame number (`0`-based in DSDA's state table).
    pub deh_index: u32,
    pub sprite: i32,
    pub frame: u32,
    pub tics: i32,
    pub nextstate: i32,
    pub misc1: i32,
    pub misc2: i32,
}

/// DSDA extended `Thing` metadata beyond the fixed `NUMMOBJTYPES` table.
/// State fields remain raw DEH state numbers so extended state references
/// resolve without widening the fixed `StateNum` enum.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtendedMobjInfo {
    /// DSDA DEH internal mobj index (`Thing N` uses `N - 1`).
    pub deh_index: u32,
    pub doomednum: i32,
    pub spawnstate: i32,
    pub spawnhealth: i32,
    pub seestate: i32,
    pub seesound: SfxId,
    pub reactiontime: i32,
    pub attacksound: SfxId,
    pub painstate: i32,
    pub painchance: i32,
    pub painsound: SfxId,
    pub meleestate: i32,
    pub missilestate: i32,
    pub deathstate: i32,
    pub xdeathstate: i32,
    pub deathsound: SfxId,
    pub speed: i32,
    pub radius: i32,
    pub height: i32,
    pub mass: i32,
    pub damage: i32,
    pub activesound: SfxId,
    pub flags: u32,
    pub raisestate: i32,
}

impl Default for ExtendedMobjInfo {
    fn default() -> Self {
        Self {
            deh_index: 0,
            doomednum: 0,
            spawnstate: 0,
            spawnhealth: 0,
            seestate: 0,
            seesound: SfxId::None,
            reactiontime: 0,
            attacksound: SfxId::None,
            painstate: 0,
            painchance: 0,
            painsound: SfxId::None,
            meleestate: 0,
            missilestate: 0,
            deathstate: 0,
            xdeathstate: 0,
            deathsound: SfxId::None,
            speed: 0,
            radius: 0,
            height: 0,
            mass: 0,
            damage: 0,
            activesound: SfxId::None,
            flags: 0,
            raisestate: 0,
        }
    }
}

/// All mutable game tables. Cloned cheaply enough only at level setup/staging.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameTables {
    pub states: [State; NUMSTATES],
    pub state_misc1: [i32; NUMSTATES],
    pub state_misc2: [i32; NUMSTATES],
    pub mobjinfo: [MobjInfo; NUMMOBJTYPES],
    /// Extended DeH definitions in first-reference order (DSDA dense index order).
    pub extended_states: Vec<ExtendedState>,
    pub extended_mobjinfo: Vec<ExtendedMobjInfo>,
    pub weaponinfo: [WeaponInfo; 9],
    pub clip_ammo: [i32; 4],
    pub max_ammo: [i32; 4],
    pub misc: MiscTables,
    pub pars: [[i32; 10]; 4],
    pub cpars: [i32; 32],
    pub sprnames: [[u8; 4]; NUMSPRITES],
    /// Original state action pointers captured before any patch, used by the
    /// DeH `Pointer` block (`Codep Frame` xref semantics).
    pub original_actions: [Action; NUMSTATES],
    /// DeH `[CODEPTR]`/`Pointer` modified flags for diagnostics/fingerprint.
    pub state_actions_modified: [bool; NUMSTATES],
    /// DeH `Thing Bits`/`Bits2` edits per mobj type. `deh_applyCompatibility`
    /// only adjusts predefined flags (e.g. `MT_SKULL`) when not edited.
    pub mobj_flags_edited: [bool; NUMMOBJTYPES],
    /// Sound and music name tables (BEX `[SOUNDS]`/`[MUSIC]`, legacy
    /// `Text`). Empty while unmodified; once any name is patched these hold
    /// the complete current name list (raw ASCII/bytes, no DSDA `ds` prefix).
    pub sfx_names: Vec<Vec<u8>>,
    pub music_names: Vec<Vec<u8>>,
    /// Whether any DeH/BEX patch modified these tables.
    pub deh_active: bool,
    /// Deterministic fingerprint of the applied patch stack (0 = no patches).
    pub deh_fingerprint: u64,
}

const VANILLA_WEAPONINFO: [WeaponInfo; 9] = [
    WeaponInfo { ammo: crate::weapons::AM_NOAMMO, upstate: StateNum::S_PUNCHUP, downstate: StateNum::S_PUNCHDOWN, readystate: StateNum::S_PUNCH, atkstate: StateNum::S_PUNCH1, flashstate: StateNum::S_NULL, ammo_per_shot: 0 },
    WeaponInfo { ammo: crate::weapons::AM_CLIP, upstate: StateNum::S_PISTOLUP, downstate: StateNum::S_PISTOLDOWN, readystate: StateNum::S_PISTOL, atkstate: StateNum::S_PISTOL1, flashstate: StateNum::S_PISTOLFLASH, ammo_per_shot: 0 },
    WeaponInfo { ammo: crate::weapons::AM_SHELL, upstate: StateNum::S_SGUNUP, downstate: StateNum::S_SGUNDOWN, readystate: StateNum::S_SGUN, atkstate: StateNum::S_SGUN1, flashstate: StateNum::S_SGUNFLASH1, ammo_per_shot: 0 },
    WeaponInfo { ammo: crate::weapons::AM_CLIP, upstate: StateNum::S_CHAINUP, downstate: StateNum::S_CHAINDOWN, readystate: StateNum::S_CHAIN, atkstate: StateNum::S_CHAIN1, flashstate: StateNum::S_CHAINFLASH1, ammo_per_shot: 0 },
    WeaponInfo { ammo: crate::weapons::AM_MISL, upstate: StateNum::S_MISSILEUP, downstate: StateNum::S_MISSILEDOWN, readystate: StateNum::S_MISSILE, atkstate: StateNum::S_MISSILE1, flashstate: StateNum::S_MISSILEFLASH1, ammo_per_shot: 0 },
    WeaponInfo { ammo: crate::weapons::AM_CELL, upstate: StateNum::S_PLASMAUP, downstate: StateNum::S_PLASMADOWN, readystate: StateNum::S_PLASMA, atkstate: StateNum::S_PLASMA1, flashstate: StateNum::S_PLASMAFLASH1, ammo_per_shot: 0 },
    WeaponInfo { ammo: crate::weapons::AM_CELL, upstate: StateNum::S_BFGUP, downstate: StateNum::S_BFGDOWN, readystate: StateNum::S_BFG, atkstate: StateNum::S_BFG1, flashstate: StateNum::S_BFGFLASH1, ammo_per_shot: 40 },
    WeaponInfo { ammo: crate::weapons::AM_NOAMMO, upstate: StateNum::S_SAWUP, downstate: StateNum::S_SAWDOWN, readystate: StateNum::S_SAW, atkstate: StateNum::S_SAW1, flashstate: StateNum::S_NULL, ammo_per_shot: 0 },
    WeaponInfo { ammo: crate::weapons::AM_SHELL, upstate: StateNum::S_DSGUNUP, downstate: StateNum::S_DSGUNDOWN, readystate: StateNum::S_DSGUN, atkstate: StateNum::S_DSGUN1, flashstate: StateNum::S_DSGUNFLASH1, ammo_per_shot: 0 },
];

impl Default for GameTables {
    fn default() -> Self {
        Self::vanilla()
    }
}

impl GameTables {
    pub fn vanilla() -> Self {
        let mut original_actions = [Action::None; NUMSTATES];
        for (i, st) in STATES.iter().enumerate() {
            original_actions[i] = st.action;
        }
        Self {
            states: STATES,
            state_misc1: [0; NUMSTATES],
            state_misc2: [0; NUMSTATES],
            mobjinfo: MOBJINFO,
            extended_states: Vec::new(),
            extended_mobjinfo: Vec::new(),
            weaponinfo: VANILLA_WEAPONINFO,
            clip_ammo: CLIP_AMMO,
            max_ammo: BASE_MAX_AMMO,
            misc: MiscTables::default(),
            pars: PARS,
            cpars: CPARS,
            sprnames: SPRNAMES,
            original_actions,
            state_actions_modified: [false; NUMSTATES],
            mobj_flags_edited: [false; NUMMOBJTYPES],
            sfx_names: Vec::new(),
            music_names: Vec::new(),
            deh_active: false,
            deh_fingerprint: 0,
        }
    }

    /// Boom v2.02 baseline tables: the vanilla prefix plus Boom's predefined
    /// `MF_TRANSLUCENT` flags on the 17 mobj types from `boom202/INFO.C`.
    /// Kept separate from `vanilla()` so cl2/cl3/cl4 table bits stay untouched.
    pub fn boom() -> Self {
        let mut tables = Self::vanilla();
        const PREDEFINED_TRANSLUCENT: [MobjType; 17] = [
            MobjType::MT_FIRE,
            MobjType::MT_SMOKE,
            MobjType::MT_FATSHOT,
            MobjType::MT_BRUISERSHOT,
            MobjType::MT_SPAWNFIRE,
            MobjType::MT_TROOPSHOT,
            MobjType::MT_HEADSHOT,
            MobjType::MT_PLASMA,
            MobjType::MT_BFG,
            MobjType::MT_ARACHPLAZ,
            MobjType::MT_PUFF,
            MobjType::MT_TFOG,
            MobjType::MT_IFOG,
            MobjType::MT_MISC12,
            MobjType::MT_INV,
            MobjType::MT_INS,
            MobjType::MT_MEGA,
        ];
        for ty in PREDEFINED_TRANSLUCENT {
            tables.mobjinfo[ty as usize].flags |= MF_TRANSLUCENT;
        }
        tables
    }

    #[inline]
    pub fn state(&self, state: StateNum) -> &State {
        &self.states[state as usize]
    }

    #[inline]
    pub fn state_index(&self, idx: usize) -> &State {
        &self.states[idx.min(NUMSTATES - 1)]
    }

    #[inline]
    pub fn mobj(&self, ty: MobjType) -> &MobjInfo {
        &self.mobjinfo[ty as usize]
    }

    #[inline]
    pub fn state_tics(&self, state: StateNum, fast_monsters: bool) -> i32 {
        let base = self.states[state as usize].tics;
        if fast_monsters
            && (state as u16) >= (StateNum::S_SARG_RUN1 as u16)
            && (state as u16) <= (StateNum::S_SARG_PAIN2 as u16)
        {
            base >> 1
        } else {
            base
        }
    }

    #[inline]
    pub fn mobj_speed(&self, mobj_type: MobjType, fast_monsters: bool) -> i32 {
        if fast_monsters {
            match mobj_type {
                MobjType::MT_BRUISERSHOT | MobjType::MT_HEADSHOT | MobjType::MT_TROOPSHOT => {
                    20 * FRACUNIT
                }
                _ => self.mobjinfo[mobj_type as usize].speed,
            }
        } else {
            self.mobjinfo[mobj_type as usize].speed
        }
    }

    pub fn mobj_type_by_doomednum(&self, doomednum: i16) -> Option<MobjType> {
        let target = doomednum as i32;
        for (i, info) in self.mobjinfo.iter().enumerate() {
            if info.doomednum == target {
                return crate::savegame_tables::mobj_type_from_index(i as u32);
            }
        }
        None
    }

    pub(crate) fn ensure_extended_state(&mut self, deh_index: u32) -> usize {
        if let Some(slot) = self
            .extended_states
            .iter()
            .position(|state| state.deh_index == deh_index)
        {
            return slot;
        }
        let slot = self.extended_states.len();
        self.extended_states.push(ExtendedState {
            deh_index,
            sprite: SpriteNum::SPR_TNT1 as i32,
            frame: 0,
            tics: -1,
            nextstate: deh_index as i32,
            misc1: 0,
            misc2: 0,
        });
        slot
    }

    pub(crate) fn ensure_extended_mobj(&mut self, deh_index: u32) -> usize {
        if let Some(slot) = self
            .extended_mobjinfo
            .iter()
            .position(|info| info.deh_index == deh_index)
        {
            return slot;
        }
        let slot = self.extended_mobjinfo.len();
        self.extended_mobjinfo.push(ExtendedMobjInfo {
            deh_index,
            ..ExtendedMobjInfo::default()
        });
        slot
    }

    pub fn extended_mobj_by_doomednum(&self, doomednum: i16) -> Option<usize> {
        let target = doomednum as i32;
        if target == 0 {
            return None;
        }
        self.extended_mobjinfo
            .iter()
            .position(|info| info.doomednum == target)
    }

    /// Spawn-state duration for an extended DeH mobj, resolving both fixed
    /// state numbers and extended state numbers.
    pub fn extended_spawn_tics(&self, state: i32, fast_monsters: bool) -> i32 {
        if state >= 0 && (state as usize) < NUMSTATES {
            let base = self.states[state as usize].tics;
            if fast_monsters
                && state >= StateNum::S_SARG_RUN1 as i32
                && state <= StateNum::S_SARG_PAIN2 as i32
            {
                base >> 1
            } else {
                base
            }
        } else if state >= 0 {
            self.extended_states
                .iter()
                .find(|extended| extended.deh_index == state as u32)
                .map(|extended| extended.tics)
                .unwrap_or(-1)
        } else {
            -1
        }
    }

    /// DSDA `deh_applyCompatibility` (`d_deh.c:1646-1675`) for finalizing
    /// parsed DeH `Misc`/`Thing` edits. No-op when no DeH patch is active, so
    /// the zero-DeH default path stays untouched.
    ///
    /// Vudu's cl2/cl3/cl4 paths follow DSDA's non-`comp_maxhealth` branch;
    /// `comp_max` is DSDA's post-1.2 value 200. cl9's predefined
    /// `MF_TRANSLUCENT` baseline comes from `GameTables::boom()`.
    pub fn finalize_deh_compat(&mut self) {
        if !self.deh_active {
            return;
        }
        const COMP_MAX: i32 = 200;
        self.misc.max_soul = if self.misc.max_soul_modified {
            self.misc.raw_max_soul
        } else {
            COMP_MAX
        };
        self.misc.mega_health = if self.misc.mega_health_modified {
            self.misc.raw_mega_health
        } else {
            COMP_MAX
        };
        self.misc.max_health = if self.misc.max_health_modified {
            self.misc.raw_max_health
        } else {
            100
        };
        self.misc.max_health_bonus = self.misc.max_health.wrapping_mul(2);

        // Doom 1.2 compatibility (which sets MF_COUNTKILL on the Lost Soul) is
        // not a supported Vudu complevel; DSDA clears the flag on all later
        // levels unless the patch explicitly edited the mobj's Bits.
        if !self.mobj_flags_edited[MobjType::MT_SKULL as usize] {
            self.mobjinfo[MobjType::MT_SKULL as usize].flags &= !MF_COUNTKILL;
        }
    }

    pub fn weapon_ammo_type(&self, weapon: usize) -> usize {
        self.weaponinfo
            .get(weapon)
            .map(|w| w.ammo)
            .unwrap_or(crate::weapons::AM_NOAMMO)
    }

    #[inline]
    pub fn weapon_readystate(&self, weapon: usize) -> StateNum {
        self.weaponinfo.get(weapon).map(|w| w.readystate).unwrap_or(StateNum::S_NULL)
    }

    #[inline]
    pub fn weapon_upstate(&self, weapon: usize) -> StateNum {
        self.weaponinfo.get(weapon).map(|w| w.upstate).unwrap_or(StateNum::S_NULL)
    }

    #[inline]
    pub fn weapon_downstate(&self, weapon: usize) -> StateNum {
        self.weaponinfo.get(weapon).map(|w| w.downstate).unwrap_or(StateNum::S_NULL)
    }

    #[inline]
    pub fn weapon_atkstate(&self, weapon: usize) -> StateNum {
        self.weaponinfo.get(weapon).map(|w| w.atkstate).unwrap_or(StateNum::S_NULL)
    }

    #[inline]
    pub fn weapon_flashstate(&self, weapon: usize) -> StateNum {
        self.weaponinfo.get(weapon).map(|w| w.flashstate).unwrap_or(StateNum::S_NULL)
    }
}

// Keep the constants referenced so future parser code has one import site.
const _: [usize; 9] = [
    WP_FIST, WP_PISTOL, WP_SHOTGUN, WP_CHAINGUN, WP_MISSILE, WP_PLASMA, WP_BFG,
    WP_CHAINSAW, WP_SUPERSHOTGUN,
];
const _: usize = WP_NOCHANGE;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intermission::{CPARS, PARS};
    use crate::weapons::{BASE_MAX_AMMO, CLIP_AMMO};

    #[test]
    fn vanilla_tables_equal_const_defaults() {
        let tables = GameTables::vanilla();
        assert_eq!(tables.states, STATES);
        assert_eq!(tables.mobjinfo, MOBJINFO);
        assert!(tables.extended_states.is_empty());
        assert!(tables.extended_mobjinfo.is_empty());
        assert_eq!(tables.sprnames, SPRNAMES);
        assert_eq!(tables.pars, PARS);
        assert_eq!(tables.cpars, CPARS);
        assert_eq!(tables.clip_ammo, CLIP_AMMO);
        assert_eq!(tables.max_ammo, BASE_MAX_AMMO);
        assert_eq!(tables.misc, MiscTables::default());
        assert!(tables.state_misc1.iter().all(|&v| v == 0));
        assert!(tables.state_misc2.iter().all(|&v| v == 0));
        assert!(tables.original_actions.iter().any(|a| *a != Action::None));
        for (i, state) in STATES.iter().enumerate() {
            assert_eq!(tables.original_actions[i], state.action);
            assert_eq!(tables.state_actions_modified[i], false);
        }
        assert!(tables.mobj_flags_edited.iter().all(|&edited| !edited));
        assert!(tables.sfx_names.is_empty());
        assert!(tables.music_names.is_empty());
        assert!(!tables.deh_active);
        assert_eq!(tables.deh_fingerprint, 0);

        assert_eq!(tables.weaponinfo[WP_FIST].ammo, crate::weapons::AM_NOAMMO);
        assert_eq!(tables.weaponinfo[WP_PISTOL].ammo, crate::weapons::AM_CLIP);
        assert_eq!(tables.weaponinfo[WP_SHOTGUN].ammo, crate::weapons::AM_SHELL);
        assert_eq!(tables.weaponinfo[WP_CHAINGUN].ammo, crate::weapons::AM_CLIP);
        assert_eq!(tables.weaponinfo[WP_MISSILE].ammo, crate::weapons::AM_MISL);
        assert_eq!(tables.weaponinfo[WP_PLASMA].ammo, crate::weapons::AM_CELL);
        assert_eq!(tables.weaponinfo[WP_BFG].ammo, crate::weapons::AM_CELL);
        assert_eq!(tables.weaponinfo[WP_CHAINSAW].ammo, crate::weapons::AM_NOAMMO);
        assert_eq!(tables.weaponinfo[WP_SUPERSHOTGUN].ammo, crate::weapons::AM_SHELL);
        assert_eq!(tables.weaponinfo[WP_BFG].ammo_per_shot, 40);
    }

    #[test]
    fn finalize_deh_compat_is_noop_without_deh_and_applies_raw_values() {
        let mut tables = GameTables::vanilla();
        let vanilla_skull = tables.mobjinfo[MobjType::MT_SKULL as usize].flags;
        tables.finalize_deh_compat();
        assert_eq!(tables.misc, MiscTables::default());
        assert_eq!(tables.mobjinfo[MobjType::MT_SKULL as usize].flags, vanilla_skull);

        tables.deh_active = true;
        tables.misc.raw_max_health = 150;
        tables.misc.max_health_modified = true;
        tables.misc.raw_max_soul = 250;
        tables.misc.max_soul_modified = true;
        tables.misc.raw_mega_health = 300;
        tables.misc.mega_health_modified = true;
        tables.finalize_deh_compat();
        assert_eq!(tables.misc.max_health, 150);
        assert_eq!(tables.misc.max_health_bonus, 300);
        assert_eq!(tables.misc.max_soul, 250);
        assert_eq!(tables.misc.mega_health, 300);
        assert_eq!(
            tables.mobjinfo[MobjType::MT_SKULL as usize].flags & MF_COUNTKILL,
            0
        );

        // An explicitly edited Lost Soul flag set is preserved.
        tables.mobjinfo[MobjType::MT_SKULL as usize].flags |= MF_COUNTKILL;
        tables.mobj_flags_edited[MobjType::MT_SKULL as usize] = true;
        tables.finalize_deh_compat();
        assert_ne!(
            tables.mobjinfo[MobjType::MT_SKULL as usize].flags & MF_COUNTKILL,
            0
        );
    }
}
