use crate::boom::PrClass;
use crate::collision::{
    aim_line_attack, check_missile_position, line_attack, MAX_STEP_HEIGHT, MELEERANGE,
    MISSILERANGE,
};
use crate::compat::CompatFlags;
use crate::demo::TicCmd;
use crate::fixed::{Fixed, FRACBITS, FRACUNIT};
use crate::game_tables::GameTables;
use crate::info::{Action, StateNum, FF_FRAMEMASK, FF_FULLBRIGHT};
use crate::level::{point_to_angle, Level};
use crate::player::{PlayerBody, BT_ATTACK, BT_CHANGE, BT_SPECIAL, MAXMOVE};
use crate::rng::DoomRng;
use crate::sound::{SfxId, SoundOrigin};
use crate::tables::{fine_cosine, fine_sine};

pub const BT_WEAPONMASK: u8 = 8 + 16 + 32;
/// Boom extends the weapon field to include `wp_supershotgun` (8)
/// (`boom202/D_EVENT.H:98`). The vanilla mask remains 3 bits for cl2-4.
pub const BOOM_BT_WEAPONMASK: u8 = 8 + 16 + 32 + 64;
pub const BT_WEAPONSHIFT: u8 = 3;

pub const LOWERSPEED: Fixed = Fixed(6 * FRACUNIT);
pub const RAISESPEED: Fixed = Fixed(6 * FRACUNIT);
pub const WEAPONBOTTOM: Fixed = Fixed(128 * FRACUNIT);
pub const WEAPONTOP: Fixed = Fixed(32 * FRACUNIT);

pub const AM_CLIP: usize = 0;
pub const AM_SHELL: usize = 1;
pub const AM_CELL: usize = 2;
pub const AM_MISL: usize = 3;
pub const AM_NOAMMO: usize = 4;

pub const CLIP_AMMO: [i32; 4] = [10, 4, 20, 1];
pub const BASE_MAX_AMMO: [i32; 4] = [200, 50, 300, 50];

pub const WP_FIST: usize = 0;
pub const WP_PISTOL: usize = 1;
pub const WP_SHOTGUN: usize = 2;
pub const WP_CHAINGUN: usize = 3;
pub const WP_MISSILE: usize = 4;
pub const WP_PLASMA: usize = 5;
pub const WP_BFG: usize = 6;
pub const WP_CHAINSAW: usize = 7;
pub const WP_SUPERSHOTGUN: usize = 8;
pub const WP_NOCHANGE: usize = 9;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PspriteState {
    None,
    Ready,
    Down,
    Up,
    /// Chainsaw alternate idle state (`S_SAWB`, 4 tics, `A_WeaponReady`, no sound).
    SawReadyB,
    // Fist (`S_PUNCH1..5`)
    Punch1,
    Punch2,
    Punch3,
    Punch4,
    Punch5,
    // Pistol (`S_PISTOL1..4`)
    Pistol1,
    Pistol2,
    Pistol3,
    Pistol4,
    // Shotgun (`S_SGUN1..9`)
    Sgun1,
    Sgun2,
    Sgun3,
    Sgun4,
    Sgun5,
    Sgun6,
    Sgun7,
    Sgun8,
    Sgun9,
    // Super Shotgun (`S_DSGUN1..10`)
    DSgun1,
    DSgun2,
    DSgun3,
    DSgun4,
    DSgun5,
    DSgun6,
    DSgun7,
    DSgun8,
    DSgun9,
    DSgun10,
    // Chaingun (`S_CHAIN1..3`)
    Chain1,
    Chain2,
    Chain3,
    // Chainsaw (`S_SAW1..3`)
    Saw1,
    Saw2,
    Saw3,
    // Rocket launcher (`S_MISSILE1..3`)
    Missile1,
    Missile2,
    Missile3,
    // Plasma rifle (`S_PLASMA1..2`)
    Plasma1,
    Plasma2,
    // BFG9000 (`S_BFG1..4`)
    Bfg1,
    Bfg2,
    Bfg3,
    Bfg4,
    // Fallback
    GenericAtk(i32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PspriteFrame {
    pub sprite: [u8; 4],
    pub frame: u8,
    pub fullbright: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlashState {
    None,
    LightDone,
    PistolFlash,
    SgunFlash1,
    SgunFlash2,
    DSgunFlash1,
    DSgunFlash2,
    ChainFlash1,
    ChainFlash2,
    MissileFlash1,
    MissileFlash2,
    MissileFlash3,
    MissileFlash4,
    PlasmaFlash1,
    PlasmaFlash2,
    BfgFlash1,
    BfgFlash2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WeaponState {
    pub ready_weapon: usize,
    pub pending_weapon: usize,
    pub owned: [bool; 9],
    pub ammo: [i32; 4],
    pub max_ammo: [i32; 4],
    pub clip_ammo: [i32; 4],
    pub weapon_ammo: [usize; 9],
    pub upstate: [StateNum; 9],
    pub downstate: [StateNum; 9],
    pub readystate: [StateNum; 9],
    pub atkstate: [StateNum; 9],
    pub flashstate: [StateNum; 9],
    pub bfg_cells: i32,
    pub backpack: bool,
    pub refire: i32,
    /// `psprites[ps_weapon]` (`p_pspr.h:pspdef_t`), stored as a state index.
    pub ps_state: StateNum,
    pub ps_tics: i32,
    pub ps_sx: Fixed,
    pub ps_sy: Fixed,
    /// `psprites[ps_flash]` (`pspdef_t`), stored as a state index.
    pub flash_state: StateNum,
    pub flash_tics: i32,
    pub flash_sx: Fixed,
    pub flash_sy: Fixed,
}

impl WeaponState {
    pub fn new_game() -> Self {
        let tables = GameTables::vanilla();
        Self::new_game_with_tables(&tables)
    }

    pub fn new_game_with_tables(tables: &GameTables) -> Self {
        let mut owned = [false; 9];
        owned[WP_FIST] = true;
        owned[WP_PISTOL] = true;
        let mut ammo = [0; 4];
        ammo[AM_CLIP] = tables.misc.initial_bullets;
        let mut weapon_ammo = [AM_NOAMMO; 9];
        let mut upstate = [StateNum::S_NULL; 9];
        let mut downstate = [StateNum::S_NULL; 9];
        let mut readystate = [StateNum::S_NULL; 9];
        let mut atkstate = [StateNum::S_NULL; 9];
        let mut flashstate = [StateNum::S_NULL; 9];
        for w in 0..9 {
            weapon_ammo[w] = tables.weapon_ammo_type(w);
            upstate[w] = tables.weapon_upstate(w);
            downstate[w] = tables.weapon_downstate(w);
            readystate[w] = tables.weapon_readystate(w);
            atkstate[w] = tables.weapon_atkstate(w);
            flashstate[w] = tables.weapon_flashstate(w);
        }
        let up = upstate[WP_PISTOL];
        let up_tics = tables.states[up as usize].tics;
        Self {
            ready_weapon: WP_PISTOL,
            pending_weapon: WP_NOCHANGE,
            owned,
            ammo,
            max_ammo: tables.max_ammo,
            clip_ammo: tables.clip_ammo,
            weapon_ammo,
            upstate,
            downstate,
            readystate,
            atkstate,
            flashstate,
            bfg_cells: tables.misc.bfg_cells,
            backpack: false,
            refire: 0,
            ps_state: up,
            ps_tics: up_tics,
            ps_sx: Fixed(FRACUNIT),
            // Vanilla `P_SpawnPlayer` calls `P_SetupPsprites` -> `P_BringUpWeapon` ->
            // `P_SetPsprite(upstate)`, which runs `A_Raise` immediately before tic 0.
            ps_sy: WEAPONBOTTOM - RAISESPEED,
            flash_state: StateNum::S_NULL,
            flash_tics: 0,
            flash_sx: Fixed::ZERO,
            flash_sy: Fixed::ZERO,
        }
    }

    /// Vanilla `P_SetupPsprites` (`p_pspr.c`): called at the start of every level.
    pub fn setup_psprites(&mut self, tables: &GameTables) {
        self.flash_state = StateNum::S_NULL;
        self.flash_tics = 0;
        self.refire = 0;
        self.pending_weapon = self.ready_weapon;
        self.bring_up_weapon_tables(tables);
    }

    /// `P_BringUpWeapon` without the level-dependent action dispatch; the normal
    /// upstate action (`A_Raise`) only needs local psp fields and the tables.
    fn bring_up_weapon_tables(&mut self, tables: &GameTables) {
        if self.pending_weapon == WP_NOCHANGE {
            self.pending_weapon = self.ready_weapon;
        }
        let newstate = self.upstate[self.pending_weapon.min(8)];
        self.pending_weapon = WP_NOCHANGE;
        self.ps_sy = WEAPONBOTTOM;
        self.apply_state_tables(tables, newstate, true);
    }

    fn apply_state_tables(&mut self, tables: &GameTables, mut stnum: StateNum, weapon_slot: bool) {
        loop {
            if stnum == StateNum::S_NULL {
                if weapon_slot {
                    self.ps_state = StateNum::S_NULL;
                } else {
                    self.flash_state = StateNum::S_NULL;
                }
                return;
            }
            let idx = stnum as usize;
            if idx >= tables.states.len() {
                return;
            }
            let st = tables.states[idx];
            let misc1 = tables.state_misc1[idx];
            if weapon_slot {
                self.ps_state = stnum;
                self.ps_tics = st.tics;
                if misc1 != 0 {
                    self.ps_sx = Fixed(misc1.wrapping_mul(FRACUNIT));
                    self.ps_sy = Fixed(tables.state_misc2[idx].wrapping_mul(FRACUNIT));
                }
            } else {
                self.flash_state = stnum;
                self.flash_tics = st.tics;
                if misc1 != 0 {
                    self.flash_sx = Fixed(misc1.wrapping_mul(FRACUNIT));
                    self.flash_sy = Fixed(tables.state_misc2[idx].wrapping_mul(FRACUNIT));
                }
            }
            if weapon_slot {
                match st.action {
                    Action::A_Raise => {
                        self.ps_sy -= RAISESPEED;
                        if self.ps_sy > WEAPONTOP {
                            return;
                        }
                        self.ps_sy = WEAPONTOP;
                        stnum = self.readystate[self.ready_weapon.min(8)];
                    }
                    Action::A_Lower => {
                        self.ps_sy += LOWERSPEED;
                        if self.ps_sy < WEAPONBOTTOM {
                            return;
                        }
                    }
                    _ => {}
                }
            } else if st.action == Action::A_Light0 {
                // handled by caller's body in the full path; setup clears light
            }
            if self.ps_tics != 0 && weapon_slot {
                return;
            }
            if self.flash_tics != 0 && !weapon_slot {
                return;
            }
            stnum = tables.states[stnum as usize].nextstate;
        }
    }

    /// Active `ps_weapon` sprite & frame from `states[]`.
    pub fn weapon_frame(&self, tables: &GameTables, _level_time: i32) -> Option<PspriteFrame> {
        if self.ps_state == StateNum::S_NULL {
            return None;
        }
        let st = tables.states.get(self.ps_state as usize)?;
        let sprite = *tables.sprnames.get(st.sprite as usize)?;
        Some(PspriteFrame {
            sprite,
            frame: (st.frame & FF_FRAMEMASK) as u8,
            fullbright: (st.frame & FF_FULLBRIGHT) != 0,
        })
    }

    /// Active `ps_flash` muzzle flash sprite & frame from `states[]`.
    pub fn flash_frame(&self, tables: &GameTables) -> Option<PspriteFrame> {
        if self.flash_state == StateNum::S_NULL {
            return None;
        }
        let st = tables.states.get(self.flash_state as usize)?;
        let sprite = *tables.sprnames.get(st.sprite as usize)?;
        Some(PspriteFrame {
            sprite,
            frame: (st.frame & FF_FRAMEMASK) as u8,
            fullbright: (st.frame & FF_FULLBRIGHT) != 0,
        })
    }

    /// Refresh table-derived weapon metadata after loading a save under a
    /// different (possibly DeH-patched) `GameTables` instance.
    pub fn refresh_tables(&mut self, tables: &GameTables) {
        self.clip_ammo = tables.clip_ammo;
        self.bfg_cells = tables.misc.bfg_cells;
        for w in 0..9 {
            self.weapon_ammo[w] = tables.weapon_ammo_type(w);
            self.upstate[w] = tables.weapon_upstate(w);
            self.downstate[w] = tables.weapon_downstate(w);
            self.readystate[w] = tables.weapon_readystate(w);
            self.atkstate[w] = tables.weapon_atkstate(w);
            self.flashstate[w] = tables.weapon_flashstate(w);
        }
    }

    /// Vanilla `weaponinfo[weapon].ammo` for the stored tables.
    pub fn ammo_type_for(&self, weapon: usize) -> usize {
        self.weapon_ammo.get(weapon).copied().unwrap_or(AM_NOAMMO)
    }

    /// Static Vanilla mapping kept for callers/tests without a `WeaponState`.
    pub fn weapon_ammo_type(weapon: usize) -> usize {
        match weapon {
            WP_PISTOL | WP_CHAINGUN => AM_CLIP,
            WP_SHOTGUN | WP_SUPERSHOTGUN => AM_SHELL,
            WP_MISSILE => AM_MISL,
            WP_PLASMA | WP_BFG => AM_CELL,
            _ => AM_NOAMMO,
        }
    }

    pub fn give_ammo(&mut self, ammo_type: usize, clips: i32) -> bool {
        self.give_ammo_scaled(ammo_type, clips, false)
    }

    /// Vanilla `P_GiveAmmo` (`p_inter.c:82-149`):
    /// - `clips == 0` gives half a clip (`CLIP_AMMO / 2`, used for `MF_DROPPED` clips).
    /// - `double_ammo` is true on `sk_baby` (skill 0) and `sk_nightmare` (skill 4), doubling `add`.
    pub fn give_ammo_scaled(&mut self, ammo_type: usize, clips: i32, double_ammo: bool) -> bool {
        if ammo_type >= 4 {
            return false;
        }
        if self.ammo[ammo_type] == self.max_ammo[ammo_type] {
            return false;
        }
        let mut add = if clips > 0 {
            clips * self.clip_ammo[ammo_type]
        } else {
            self.clip_ammo[ammo_type] / 2
        };
        if double_ammo {
            add <<= 1;
        }
        let old_ammo = self.ammo[ammo_type];
        self.ammo[ammo_type] = (self.ammo[ammo_type] + add).min(self.max_ammo[ammo_type]);

        // Vanilla `P_GiveAmmo` (`p_inter.c`): if we were at 0 ammo, auto-switch weapon.
        if old_ammo == 0 {
            match ammo_type {
                AM_CLIP => {
                    if self.ready_weapon == WP_FIST {
                        self.pending_weapon = if self.owned[WP_CHAINGUN] {
                            WP_CHAINGUN
                        } else {
                            WP_PISTOL
                        };
                    }
                }
                AM_SHELL => {
                    if self.ready_weapon == WP_FIST || self.ready_weapon == WP_PISTOL {
                        if self.owned[WP_SHOTGUN] {
                            self.pending_weapon = WP_SHOTGUN;
                        }
                    }
                }
                AM_CELL => {
                    if self.ready_weapon == WP_FIST || self.ready_weapon == WP_PISTOL {
                        if self.owned[WP_PLASMA] {
                            self.pending_weapon = WP_PLASMA;
                        }
                    }
                }
                AM_MISL => {
                    if self.ready_weapon == WP_FIST && self.owned[WP_MISSILE] {
                        self.pending_weapon = WP_MISSILE;
                    }
                }
                _ => {}
            }
        }
        true
    }

    pub fn give_weapon(&mut self, weapon: usize) -> bool {
        self.give_weapon_dropped(weapon, false, false)
    }

    /// Vanilla `P_GiveWeapon` (`p_inter.c:164-205`):
    /// Dropped weapons (`MF_DROPPED`) give 1 clip of ammo instead of 2.
    pub fn give_weapon_dropped(&mut self, weapon: usize, dropped: bool, double_ammo: bool) -> bool {
        let ammo_type = self.ammo_type_for(weapon);
        let gave_ammo = if ammo_type < 4 {
            self.give_ammo_scaled(ammo_type, if dropped { 1 } else { 2 }, double_ammo)
        } else {
            false
        };
        let gave_weapon = if self.owned[weapon] {
            false
        } else {
            self.owned[weapon] = true;
            self.pending_weapon = weapon;
            true
        };
        gave_weapon || gave_ammo
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissileKind {
    Rocket,
    Plasma,
    Bfg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Missile {
    pub kind: MissileKind,
    pub x: Fixed,
    pub y: Fixed,
    pub z: Fixed,
    pub angle: u32,
    pub momx: Fixed,
    pub momy: Fixed,
    pub momz: Fixed,
    pub radius: Fixed,
    pub height: Fixed,
    pub floorz: Fixed,
    pub ceilingz: Fixed,
    pub splash: bool,
    pub exploding: bool,
    pub anim_frame: u8,
    pub anim_tics: i16,
    pub active: bool,
    /// Allocated synthetic sound origin ID while this missile is exploding.
    pub origin_id: u32,
}

impl Missile {
    /// Active sprite, frame index, and fullbright flag (`doom_og/info.c:243-265`).
    pub fn sprite_frame(&self) -> ([u8; 4], u8, bool) {
        if self.exploding {
            match self.kind {
                MissileKind::Rocket => (*b"MISL", 1 + self.anim_frame.min(2), true),
                MissileKind::Plasma => (*b"PLSE", self.anim_frame.min(4), true),
                MissileKind::Bfg => (*b"BFE1", self.anim_frame.min(5), true),
            }
        } else {
            match self.kind {
                MissileKind::Rocket => (*b"MISL", 0, true),
                MissileKind::Plasma => (*b"PLSS", self.anim_frame & 1, true),
                MissileKind::Bfg => (*b"BFS1", self.anim_frame & 1, true),
            }
        }
    }
}

/// Vanilla `MT_PUFF` (`doom_og/p_mobj.c:812-831`, `doom_og/info.c:229-232`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Puff {
    pub x: Fixed,
    pub y: Fixed,
    pub z: Fixed,
    pub momz: Fixed,
    pub frame: u8,
    pub tics: i16,
    pub active: bool,
}

/// Vanilla `S_TFOG..S_TFOG10` frame sequence (`doom_og/info.c:266-277`, 6 tics each, fullbright).
pub const TFOG_FRAMES: [u8; 12] = [0, 1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9];

/// Vanilla `MT_TFOG` (`doom_og/p_telept.c:111-116`, `doom_og/info.c:266-277`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TeleportFog {
    pub x: Fixed,
    pub y: Fixed,
    pub z: Fixed,
    pub step: u8,
    pub tics: i16,
    pub active: bool,
    /// Stable sound origin ID for this fog emitter (`S_StartSound(fog, sfx_telept)`).
    pub origin_id: u32,
}

/// Vanilla `BT_CHANGE` weapon selection (`P_PlayerThink` in `p_user.c`).
pub fn handle_weapon_change(body: &mut PlayerBody, cmd: &TicCmd) {
    let buttons = if (cmd.buttons & BT_SPECIAL) != 0 {
        0
    } else {
        cmd.buttons
    };
    if (buttons & BT_CHANGE) == 0 {
        return;
    }
    let mut new_weapon = ((buttons & BT_WEAPONMASK) >> BT_WEAPONSHIFT) as usize;
    if new_weapon == WP_FIST
        && body.weapons.owned[WP_CHAINSAW]
        && !(body.weapons.ready_weapon == WP_CHAINSAW && body.strength_tics != 0)
    {
        new_weapon = WP_CHAINSAW;
    }
    if new_weapon == WP_SHOTGUN
        && body.weapons.owned[WP_SUPERSHOTGUN]
        && body.weapons.ready_weapon != WP_SUPERSHOTGUN
    {
        new_weapon = WP_SUPERSHOTGUN;
    }
    if new_weapon < 9
        && body.weapons.owned[new_weapon]
        && new_weapon != body.weapons.ready_weapon
    {
        body.weapons.pending_weapon = new_weapon;
    }
}

/// Boom `P_PlayerThink` `BT_CHANGE` handling when `demo_compatibility` is
/// false: the chainsaw/SSG preference substitutions happen in `G_BuildTiccmd`
/// instead, so P_User only validates ownership, current weapon, and the
/// shareware plasma/BFG restriction.
pub fn handle_weapon_change_boom(body: &mut PlayerBody, cmd: &TicCmd, shareware: bool) {
    let buttons = if (cmd.buttons & BT_SPECIAL) != 0 {
        0
    } else {
        cmd.buttons
    };
    if (buttons & BT_CHANGE) == 0 {
        return;
    }
    let new_weapon = ((buttons & BOOM_BT_WEAPONMASK) >> BT_WEAPONSHIFT) as usize;
    if new_weapon < body.weapons.owned.len()
        && body.weapons.owned[new_weapon]
        && new_weapon != body.weapons.ready_weapon
        && (new_weapon != WP_PLASMA && new_weapon != WP_BFG || !shareware)
    {
        body.weapons.pending_weapon = new_weapon;
    }
}

/// Boom `P_SwitchWeapon` (`P_PSPR.C:153-209`). `demo_compatibility` is always
/// false in cl9, but it is kept as an explicit parameter for parity checks and
/// tests of the BFG/SSG ammo thresholds.
pub fn switch_weapon(
    body: &PlayerBody,
    commercial: bool,
    shareware: bool,
    demo_compatibility: bool,
) -> usize {
    const PREFER: [usize; 10] = [6, 9, 4, 3, 2, 8, 5, 7, 1, 0];
    let current = body.weapons.ready_weapon;
    let mut new_weapon = current;
    for &pref in &PREFER {
        match pref {
            1 => {
                if body.strength_tics == 0 {
                    continue;
                }
                new_weapon = WP_FIST;
            }
            0 => {
                new_weapon = WP_FIST;
            }
            2 => {
                if body.weapons.ammo[AM_CLIP] != 0 {
                    new_weapon = WP_PISTOL;
                }
            }
            3 => {
                if body.weapons.owned[WP_SHOTGUN] && body.weapons.ammo[AM_SHELL] != 0 {
                    new_weapon = WP_SHOTGUN;
                }
            }
            4 => {
                if body.weapons.owned[WP_CHAINGUN] && body.weapons.ammo[AM_CLIP] != 0 {
                    new_weapon = WP_CHAINGUN;
                }
            }
            5 => {
                if body.weapons.owned[WP_MISSILE] && body.weapons.ammo[AM_MISL] != 0 {
                    new_weapon = WP_MISSILE;
                }
            }
            6 => {
                if body.weapons.owned[WP_PLASMA]
                    && body.weapons.ammo[AM_CELL] != 0
                    && !shareware
                {
                    new_weapon = WP_PLASMA;
                }
            }
            7 => {
                let need = if demo_compatibility { 41 } else { 40 };
                if body.weapons.owned[WP_BFG]
                    && !shareware
                    && body.weapons.ammo[AM_CELL] >= need
                {
                    new_weapon = WP_BFG;
                }
            }
            8 => {
                if body.weapons.owned[WP_CHAINSAW] {
                    new_weapon = WP_CHAINSAW;
                }
            }
            9 => {
                let need = if demo_compatibility { 3 } else { 2 };
                if body.weapons.owned[WP_SUPERSHOTGUN]
                    && commercial
                    && body.weapons.ammo[AM_SHELL] >= need
                {
                    new_weapon = WP_SUPERSHOTGUN;
                }
            }
            _ => {}
        }
        if new_weapon != current {
            break;
        }
    }
    new_weapon
}

/// Boom `P_WeaponPreferred` (`P_PSPR.C:212-224`), used by `G_BuildTiccmd`.
pub fn weapon_preferred(w1: usize, w2: usize) -> bool {
    const PREFER: [usize; 8] = [6, 9, 4, 3, 2, 8, 5, 7];
    // `wp_*` values are zero-based while the preference table stores weapon
    // key numbers (`wp + 1`), matching the C `++w1` / `++w2` once each.
    let w1 = w1 + 1;
    let w2 = w2 + 1;
    for &p in &PREFER {
        if p == w2 {
            return false;
        }
        if p == w1 {
            return true;
        }
    }
    false
}

#[cfg(test)]
fn weapon_atk_state(weapon: usize) -> StateNum {
    // Vanilla `weaponinfo[].atkstate` mapping (kept for the default-tables unit test).
    match weapon {
        WP_FIST => StateNum::S_PUNCH1,
        WP_PISTOL => StateNum::S_PISTOL1,
        WP_SHOTGUN => StateNum::S_SGUN1,
        WP_SUPERSHOTGUN => StateNum::S_DSGUN1,
        WP_CHAINGUN => StateNum::S_CHAIN1,
        WP_CHAINSAW => StateNum::S_SAW1,
        WP_MISSILE => StateNum::S_MISSILE1,
        WP_PLASMA => StateNum::S_PLASMA1,
        WP_BFG => StateNum::S_BFG1,
        _ => StateNum::S_PUNCH1,
    }
}

/// Vanilla `P_BulletSlope` (`p_pspr.c`): finds vertical auto-aim slope for hitscan weapons.
fn bullet_slope(body: &PlayerBody, level: &mut Level) -> Fixed {
    const AIM_RANGE: i32 = 16 * 64 * FRACUNIT;
    let mut an = body.angle;
    let mut aim = aim_line_attack(body, level, an, AIM_RANGE);
    if aim.target.is_none() {
        an = an.wrapping_add(1 << 26);
        aim = aim_line_attack(body, level, an, AIM_RANGE);
        if aim.target.is_none() {
            an = an.wrapping_sub(2 << 26);
            aim = aim_line_attack(body, level, an, AIM_RANGE);
        }
    }
    aim.slope
}

/// Vanilla `P_GunShot` (`p_pspr.c`): fires a single hitscan bullet with optional RNG spread.
pub fn gun_shot(
    body: &mut PlayerBody,
    level: &mut Level,
    rng: &mut DoomRng,
    accurate: bool,
    bulletslope: Fixed,
) {
    let damage = 5 * ((level.p_random(rng, PrClass::PrGunshot) as i32 % 3) + 1);
    let mut angle = body.angle;
    if !accurate {
        let r1 = level.p_random(rng, PrClass::PrMisfire) as i32;
        let r2 = level.p_random(rng, PrClass::PrMisfire) as i32;
        angle = angle.wrapping_add(((r1 - r2) << 18) as u32);
    }
    line_attack(body, level, rng, angle, MISSILERANGE, bulletslope, damage);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PspriteSlot {
    Weapon,
    Flash,
}

fn psp_state(body: &PlayerBody, slot: PspriteSlot) -> StateNum {
    match slot {
        PspriteSlot::Weapon => body.weapons.ps_state,
        PspriteSlot::Flash => body.weapons.flash_state,
    }
}

fn psp_tics(body: &PlayerBody, slot: PspriteSlot) -> i32 {
    match slot {
        PspriteSlot::Weapon => body.weapons.ps_tics,
        PspriteSlot::Flash => body.weapons.flash_tics,
    }
}

fn psp_sy(body: &PlayerBody, slot: PspriteSlot) -> Fixed {
    match slot {
        PspriteSlot::Weapon => body.weapons.ps_sy,
        PspriteSlot::Flash => body.weapons.flash_sy,
    }
}

fn set_psp_state(body: &mut PlayerBody, slot: PspriteSlot, state: StateNum) {
    match slot {
        PspriteSlot::Weapon => body.weapons.ps_state = state,
        PspriteSlot::Flash => body.weapons.flash_state = state,
    }
}

fn set_psp_tics(body: &mut PlayerBody, slot: PspriteSlot, tics: i32) {
    match slot {
        PspriteSlot::Weapon => body.weapons.ps_tics = tics,
        PspriteSlot::Flash => body.weapons.flash_tics = tics,
    }
}

fn set_psp_sx(body: &mut PlayerBody, slot: PspriteSlot, sx: Fixed) {
    match slot {
        PspriteSlot::Weapon => body.weapons.ps_sx = sx,
        PspriteSlot::Flash => body.weapons.flash_sx = sx,
    }
}

fn set_psp_sy(body: &mut PlayerBody, slot: PspriteSlot, sy: Fixed) {
    match slot {
        PspriteSlot::Weapon => body.weapons.ps_sy = sy,
        PspriteSlot::Flash => body.weapons.flash_sy = sy,
    }
}

/// Vanilla `P_CheckAmmo` (`p_pspr.c`): returns true when the ready weapon has
/// enough ammo; otherwise selects the next owned weapon and enters its
/// `downstate` via `P_SetPsprite`.
/// Read-only Boom `P_CheckAmmo` result for `G_BuildTiccmd`'s automatic
/// weapon-switch condition. Boom's `P_CheckAmmo` never mutates the player
/// when `demo_compatibility` is false (cl9 always).
pub fn boom_check_ammo(body: &PlayerBody) -> bool {
    let ready = body.weapons.ready_weapon;
    let ammo_type = body.weapons.ammo_type_for(ready);
    let count = if ready == WP_BFG {
        body.weapons.bfg_cells
    } else if ready == WP_SUPERSHOTGUN {
        2
    } else {
        1
    };
    ammo_type == AM_NOAMMO || body.weapons.ammo.get(ammo_type).copied().unwrap_or(0) >= count
}

fn check_ammo(
    body: &mut PlayerBody,
    buttons: u8,
    level: &mut Level,
    rng: &mut DoomRng,
) -> bool {
    let ready = body.weapons.ready_weapon;
    let ammo_type = body.weapons.ammo_type_for(ready);
    let count = if ready == WP_BFG {
        body.weapons.bfg_cells
    } else if ready == WP_SUPERSHOTGUN {
        2
    } else {
        1
    };
    if ammo_type == AM_NOAMMO || body.weapons.ammo[ammo_type] >= count {
        return true;
    }
    // Boom `P_CheckAmmo` (`P_PSPR.C:257-262`): non-compatibility games defer
    // the switch to G_BuildTiccmd; do not touch pendingweapon/psprites here.
    if level.compat.contains(CompatFlags::BOOM_ITEMS_WEAPONS) {
        return false;
    }

    body.weapons.pending_weapon = if body.weapons.owned[WP_PLASMA] && body.weapons.ammo[AM_CELL] != 0 {
        WP_PLASMA
    } else if body.weapons.owned[WP_SUPERSHOTGUN] && body.weapons.ammo[AM_SHELL] > 2 {
        WP_SUPERSHOTGUN
    } else if body.weapons.owned[WP_CHAINGUN] && body.weapons.ammo[AM_CLIP] != 0 {
        WP_CHAINGUN
    } else if body.weapons.owned[WP_SHOTGUN] && body.weapons.ammo[AM_SHELL] != 0 {
        WP_SHOTGUN
    } else if body.weapons.ammo[AM_CLIP] != 0 {
        WP_PISTOL
    } else if body.weapons.owned[WP_CHAINSAW] {
        WP_CHAINSAW
    } else if body.weapons.owned[WP_MISSILE] && body.weapons.ammo[AM_MISL] != 0 {
        WP_MISSILE
    } else if body.weapons.owned[WP_BFG]
        && body.weapons.ammo[AM_CELL] > body.weapons.bfg_cells
    {
        WP_BFG
    } else {
        WP_FIST
    };
    let down = body.weapons.downstate[ready.min(8)];
    set_psprite(body, buttons, level, rng, PspriteSlot::Weapon, down);
    false
}

/// Vanilla `P_FireWeapon` (`p_pspr.c`).
fn fire_weapon(body: &mut PlayerBody, buttons: u8, level: &mut Level, rng: &mut DoomRng) {
    if !check_ammo(body, buttons, level, rng) {
        return;
    }
    let atk = body.weapons.atkstate[body.weapons.ready_weapon.min(8)];
    set_psprite(body, buttons, level, rng, PspriteSlot::Weapon, atk);
    let ss = level.point_in_subsector(body.x, body.y);
    let emitter_sector = level.subsectors.get(ss).map(|s| s.sector).unwrap_or(0);
    crate::enemy::noise_alert(level, crate::things::TargetRef::Player(body.player_index), emitter_sector);
}

fn do_a_refire(body: &mut PlayerBody, buttons: u8, level: &mut Level, rng: &mut DoomRng) {
    if (buttons & BT_ATTACK) != 0
        && body.weapons.pending_weapon == WP_NOCHANGE
        && body.health > 0
    {
        body.weapons.refire += 1;
        fire_weapon(body, buttons, level, rng);
    } else {
        body.weapons.refire = 0;
        let _ = check_ammo(body, buttons, level, rng);
    }
}

/// Vanilla `P_SetPsprite` (`p_pspr.c`): enters `stnum`, runs its action
/// immediately, and chains through 0-tic states.
fn set_psprite(
    body: &mut PlayerBody,
    buttons: u8,
    level: &mut Level,
    rng: &mut DoomRng,
    slot: PspriteSlot,
    mut stnum: StateNum,
) {
    let mut guard = 0usize;
    loop {
        guard += 1;
        if guard > 100_000 {
            return;
        }
        if stnum == StateNum::S_NULL {
            set_psp_state(body, slot, StateNum::S_NULL);
            return;
        }
        let idx = stnum as usize;
        let Some(st) = level.tables.states.get(idx).copied() else {
            set_psp_state(body, slot, StateNum::S_NULL);
            return;
        };
        let misc1 = level.tables.state_misc1[idx];
        let misc2 = level.tables.state_misc2[idx];
        set_psp_state(body, slot, stnum);
        set_psp_tics(body, slot, st.tics);
        if misc1 != 0 {
            set_psp_sx(body, slot, Fixed(misc1.wrapping_mul(FRACUNIT)));
            set_psp_sy(body, slot, Fixed(misc2.wrapping_mul(FRACUNIT)));
        }
        if st.action != Action::None {
            dispatch_psprite_action(body, buttons, level, rng, slot, st.action);
            if psp_state(body, slot) == StateNum::S_NULL {
                return;
            }
        }
        let cur = psp_state(body, slot);
        stnum = level
            .tables
            .states
            .get(cur as usize)
            .map(|s| s.nextstate)
            .unwrap_or(StateNum::S_NULL);
        if psp_tics(body, slot) != 0 {
            return;
        }
    }
}

fn dispatch_psprite_action(
    body: &mut PlayerBody,
    buttons: u8,
    level: &mut Level,
    rng: &mut DoomRng,
    slot: PspriteSlot,
    action: Action,
) {
    match action {
        Action::A_WeaponReady => {
            // `A_WeaponReady` (`p_pspr.c:296-300`)
            if body.weapons.ready_weapon == WP_CHAINSAW
                && psp_state(body, slot) == StateNum::S_SAW
            {
                level.emit_sound(SfxId::Sawidl, SoundOrigin::Player);
            }
            if body.weapons.pending_weapon != WP_NOCHANGE || body.health <= 0 {
                let down = body.weapons.downstate[body.weapons.ready_weapon.min(8)];
                set_psprite(body, buttons, level, rng, PspriteSlot::Weapon, down);
                return;
            }
            if (buttons & BT_ATTACK) != 0 {
                if !body.attackdown
                    || (body.weapons.ready_weapon != WP_MISSILE
                        && body.weapons.ready_weapon != WP_BFG)
                {
                    body.attackdown = true;
                    fire_weapon(body, buttons, level, rng);
                    return;
                }
            } else {
                body.attackdown = false;
            }
            let full_angle = ((128i32.wrapping_mul(level.level_time)) as u32) & 8191;
            let sx = Fixed(FRACUNIT) + body.bob.mul(fine_cosine(full_angle << 19));
            let fine_angle = full_angle & 4095;
            let sy = WEAPONTOP + body.bob.mul(fine_sine(fine_angle << 19));
            set_psp_sx(body, slot, sx);
            set_psp_sy(body, slot, sy);
        }
        Action::A_Lower => {
            let sy = psp_sy(body, slot) + LOWERSPEED;
            set_psp_sy(body, slot, sy);
            if sy < WEAPONBOTTOM {
                return;
            }
            if body.player_state == crate::player::PlayerState::Dead {
                set_psp_sy(body, slot, WEAPONBOTTOM);
                return;
            }
            if body.health <= 0 {
                set_psprite(body, buttons, level, rng, PspriteSlot::Weapon, StateNum::S_NULL);
                return;
            }
            body.weapons.ready_weapon = body.weapons.pending_weapon;
            // `P_BringUpWeapon` (`p_pspr.c:127-146`)
            if body.weapons.pending_weapon == WP_NOCHANGE {
                body.weapons.pending_weapon = body.weapons.ready_weapon;
            }
            if body.weapons.pending_weapon == WP_CHAINSAW {
                level.emit_sound(SfxId::Sawup, SoundOrigin::Player);
            }
            let upstate = body.weapons.upstate[body.weapons.pending_weapon.min(8)];
            body.weapons.pending_weapon = WP_NOCHANGE;
            set_psp_sy(body, PspriteSlot::Weapon, WEAPONBOTTOM);
            set_psprite(body, buttons, level, rng, PspriteSlot::Weapon, upstate);
        }
        Action::A_Raise => {
            let mut sy = psp_sy(body, slot) - RAISESPEED;
            set_psp_sy(body, slot, sy);
            if sy > WEAPONTOP {
                return;
            }
            sy = WEAPONTOP;
            set_psp_sy(body, slot, sy);
            let ready = body.weapons.readystate[body.weapons.ready_weapon.min(8)];
            set_psprite(body, buttons, level, rng, PspriteSlot::Weapon, ready);
        }
        Action::A_Punch => {
            // `A_Punch` (`p_pspr.c:470-495`)
            let mut damage = ((level.p_random(rng, PrClass::PrPunch) as i32 % 10) + 1) << 1;
            if body.strength_tics != 0 {
                damage *= 10;
            }
            let r1 = level.p_random(rng, PrClass::PrPunchangle) as i32;
            let r2 = level.p_random(rng, PrClass::PrPunchangle) as i32;
            let angle = body.angle.wrapping_add(((r1 - r2) << 18) as u32);
            let aim = aim_line_attack(body, level, angle, MELEERANGE);
            line_attack(body, level, rng, angle, MELEERANGE, aim.slope, damage);
            if let Some(tref) = aim.target {
                level.emit_sound(SfxId::Punch, SoundOrigin::Player);
                let (tx, ty) = match tref {
                    crate::things::TargetRef::Mobj(ti) => (level.things[ti].x, level.things[ti].y),
                    crate::things::TargetRef::Player(pi) => {
                        let pb = crate::player::pbody(level, body, pi);
                        (pb.x, pb.y)
                    }
                };
                body.angle = point_to_angle(body.x, body.y, tx, ty);
            }
        }
        Action::A_Saw => {
            // `A_Saw` (`p_pspr.c:502-543`)
            let damage = 2 * ((level.p_random(rng, PrClass::PrSaw) as i32 % 10) + 1);
            let r1 = level.p_random(rng, PrClass::PrSaw) as i32;
            let r2 = level.p_random(rng, PrClass::PrSaw) as i32;
            let angle = body.angle.wrapping_add(((r1 - r2) << 18) as u32);
            let aim = aim_line_attack(body, level, angle, MELEERANGE + 1);
            line_attack(body, level, rng, angle, MELEERANGE + 1, aim.slope, damage);
            if let Some(tref) = aim.target {
                level.emit_sound(SfxId::Sawhit, SoundOrigin::Player);
                let (tx, ty) = match tref {
                    crate::things::TargetRef::Mobj(ti) => (level.things[ti].x, level.things[ti].y),
                    crate::things::TargetRef::Player(pi) => {
                        let pb = crate::player::pbody(level, body, pi);
                        (pb.x, pb.y)
                    }
                };
                let target_ang = point_to_angle(body.x, body.y, tx, ty);
                let diff = target_ang.wrapping_sub(body.angle);
                let ang90 = crate::tables::ANG90;
                if diff > crate::tables::ANG180 {
                    if diff < (ang90 / 20).wrapping_neg() {
                        body.angle = target_ang.wrapping_add(ang90 / 21);
                    } else {
                        body.angle = body.angle.wrapping_sub(ang90 / 20);
                    }
                } else if diff > ang90 / 20 {
                    body.angle = target_ang.wrapping_sub(ang90 / 21);
                } else {
                    body.angle = body.angle.wrapping_add(ang90 / 20);
                }
                body.just_attacked = true;
            } else {
                level.emit_sound(SfxId::Sawful, SoundOrigin::Player);
            }
        }
        Action::A_ReFire => {
            do_a_refire(body, buttons, level, rng);
        }
        Action::A_CheckReload => {
            let _ = check_ammo(body, buttons, level, rng);
        }
        Action::A_FirePistol => {
            // `A_FirePistol` (`p_pspr.c:660`)
            level.emit_sound(SfxId::Pistol, SoundOrigin::Player);
            let ready = body.weapons.ready_weapon;
            let ammo = body.weapons.ammo_type_for(ready);
            if ammo < 4 && body.weapons.ammo[ammo] > 0 {
                body.weapons.ammo[ammo] -= 1;
            }
            fire_something(body, buttons, level, rng, 0);
            let slope = bullet_slope(body, level);
            gun_shot(body, level, rng, body.weapons.refire == 0, slope);
        }
        Action::A_FireShotgun => {
            // `A_FireShotgun` (`p_pspr.c:684`)
            level.emit_sound(SfxId::Shotgn, SoundOrigin::Player);
            let ready = body.weapons.ready_weapon;
            let ammo = body.weapons.ammo_type_for(ready);
            if ammo < 4 && body.weapons.ammo[ammo] > 0 {
                body.weapons.ammo[ammo] -= 1;
            }
            fire_something(body, buttons, level, rng, 0);
            let slope = bullet_slope(body, level);
            for _ in 0..7 {
                gun_shot(body, level, rng, false, slope);
            }
        }
        Action::A_FireShotgun2 => {
            // `A_FireShotgun2` (`p_pspr.c:714`)
            level.emit_sound(SfxId::Dshtgn, SoundOrigin::Player);
            let ready = body.weapons.ready_weapon;
            let ammo = body.weapons.ammo_type_for(ready);
            if ammo < 4 && body.weapons.ammo[ammo] >= 2 {
                body.weapons.ammo[ammo] -= 2;
            }
            fire_something(body, buttons, level, rng, 0);
            let slope = bullet_slope(body, level);
            for _ in 0..20 {
                let damage = 5 * ((level.p_random(rng, PrClass::PrShotgun) as i32 % 3) + 1);
                let r1 = level.p_random(rng, PrClass::PrShotgun) as i32;
                let r2 = level.p_random(rng, PrClass::PrShotgun) as i32;
                let angle = body.angle.wrapping_add(((r1 - r2) << 19) as u32);
                let s1 = level.p_random(rng, PrClass::PrShotgun) as i32;
                let s2 = level.p_random(rng, PrClass::PrShotgun) as i32;
                let pellet_slope = Fixed(slope.0.wrapping_add((s1 - s2) << 5));
                line_attack(body, level, rng, angle, MISSILERANGE, pellet_slope, damage);
            }
        }
        Action::A_OpenShotgun2 => {
            level.emit_sound(SfxId::Dbopn, SoundOrigin::Player);
        }
        Action::A_LoadShotgun2 => {
            level.emit_sound(SfxId::Dbload, SoundOrigin::Player);
        }
        Action::A_CloseShotgun2 => {
            // `A_CloseShotgun2`: play close sound then call `A_ReFire`.
            level.emit_sound(SfxId::Dbcls, SoundOrigin::Player);
            do_a_refire(body, buttons, level, rng);
        }
        Action::A_FireCGun => {
            // `A_FireCGun` (`p_pspr.c`)
            level.emit_sound(SfxId::Chgun, SoundOrigin::Player);
            let ready = body.weapons.ready_weapon;
            let ammo = body.weapons.ammo_type_for(ready);
            if ammo >= 4 || body.weapons.ammo[ammo] == 0 {
                return;
            }
            body.weapons.ammo[ammo] -= 1;
            let cur = psp_state(body, PspriteSlot::Weapon) as i32;
            let offset = cur - (StateNum::S_CHAIN1 as i32);
            fire_something(body, buttons, level, rng, offset);
            let slope = bullet_slope(body, level);
            gun_shot(body, level, rng, body.weapons.refire == 0, slope);
        }
        Action::A_GunFlash => {
            fire_something(body, buttons, level, rng, 0);
        }
        Action::A_FireMissile => {
            let ready = body.weapons.ready_weapon;
            let ammo = body.weapons.ammo_type_for(ready);
            if ammo < 4 && body.weapons.ammo[ammo] > 0 {
                body.weapons.ammo[ammo] -= 1;
            }
            spawn_player_missile(body, level, rng, MissileKind::Rocket);
        }
        Action::A_FirePlasma => {
            // `A_FirePlasma` (`p_pspr.c`)
            let ready = body.weapons.ready_weapon;
            let ammo = body.weapons.ammo_type_for(ready);
            if ammo < 4 && body.weapons.ammo[ammo] > 0 {
                body.weapons.ammo[ammo] -= 1;
            }
            let adder = (level.p_random(rng, PrClass::PrPlasma) & 1) as i32;
            fire_something(body, buttons, level, rng, adder);
            spawn_player_missile(body, level, rng, MissileKind::Plasma);
        }
        Action::A_BFGsound => {
            level.emit_sound(SfxId::Bfg, SoundOrigin::Player);
        }
        Action::A_FireBFG => {
            let ready = body.weapons.ready_weapon;
            let ammo = body.weapons.ammo_type_for(ready);
            if ammo < 4 && body.weapons.ammo[ammo] >= body.weapons.bfg_cells {
                body.weapons.ammo[ammo] -= body.weapons.bfg_cells;
            }
            spawn_player_missile(body, level, rng, MissileKind::Bfg);
        }
        Action::A_Light0 => body.extralight = 0,
        Action::A_Light1 => body.extralight = 1,
        Action::A_Light2 => body.extralight = 2,
        _ => {}
    }
}

/// Vanilla `P_MovePsprites` (`p_pspr.c`): steps `ps_weapon` and `ps_flash` by one tic.
pub fn tick_psprites(body: &mut PlayerBody, cmd: &TicCmd, level: &mut Level, rng: &mut DoomRng) {
    let buttons = if (cmd.buttons & BT_SPECIAL) != 0 {
        0
    } else {
        cmd.buttons
    };
    if body.weapons.ps_state != StateNum::S_NULL && body.weapons.ps_tics != -1 {
        body.weapons.ps_tics -= 1;
        if body.weapons.ps_tics == 0 {
            let next = level
                .tables
                .states
                .get(body.weapons.ps_state as usize)
                .map(|s| s.nextstate)
                .unwrap_or(StateNum::S_NULL);
            set_psprite(body, buttons, level, rng, PspriteSlot::Weapon, next);
        }
    }

    if body.weapons.flash_state != StateNum::S_NULL && body.weapons.flash_tics != -1 {
        body.weapons.flash_tics -= 1;
        if body.weapons.flash_tics == 0 {
            let next = level
                .tables
                .states
                .get(body.weapons.flash_state as usize)
                .map(|s| s.nextstate)
                .unwrap_or(StateNum::S_NULL);
            set_psprite(body, buttons, level, rng, PspriteSlot::Flash, next);
        }
    }

    // Vanilla `P_MovePsprites` (`doom_og/p_pspr.c:875-876`): flash follows weapon final coords.
    body.weapons.flash_sx = body.weapons.ps_sx;
    body.weapons.flash_sy = body.weapons.ps_sy;
}

/// Canonical Vanilla wire index for a raw `states[]` psprite state, if the
/// state is one of the canonical weapon psprite states for `ready_weapon`.
pub fn psprite_canonical_wire(state: StateNum, ready_weapon: usize) -> Option<u32> {
    let ps = psprite_state_from_wire(state as u32, ready_weapon)?;
    psprite_wire_index(ps, ready_weapon)
}

/// Canonical Vanilla wire index for a raw `states[]` flash psprite state.
pub fn flash_canonical_wire(state: StateNum) -> Option<u32> {
    let fs = flash_state_from_wire(state as u32)?;
    Some(flash_wire_index(fs))
}

/// Canonical Vanilla `states[]` index for a weapon psprite state (`psprites[ps_weapon]`).
/// Context-dependent `Ready`/`Down`/`Up` indices depend on `ready_weapon`.
pub fn psprite_wire_index(state: PspriteState, ready_weapon: usize) -> Option<u32> {
    Some(match state {
        PspriteState::None => 0,
        PspriteState::Ready => match ready_weapon {
            WP_FIST => 2,
            WP_PISTOL => 10,
            WP_SHOTGUN => 18,
            WP_SUPERSHOTGUN => 32,
            WP_CHAINGUN => 49,
            WP_MISSILE => 57,
            WP_PLASMA => 74,
            WP_BFG => 81,
            WP_CHAINSAW => 67,
            _ => return None,
        },
        PspriteState::Down => match ready_weapon {
            WP_FIST => 3,
            WP_PISTOL => 11,
            WP_SHOTGUN => 19,
            WP_SUPERSHOTGUN => 33,
            WP_CHAINGUN => 50,
            WP_MISSILE => 58,
            WP_PLASMA => 75,
            WP_BFG => 82,
            WP_CHAINSAW => 69,
            _ => return None,
        },
        PspriteState::Up => match ready_weapon {
            WP_FIST => 4,
            WP_PISTOL => 12,
            WP_SHOTGUN => 20,
            WP_SUPERSHOTGUN => 34,
            WP_CHAINGUN => 51,
            WP_MISSILE => 59,
            WP_PLASMA => 76,
            WP_BFG => 83,
            WP_CHAINSAW => 70,
            _ => return None,
        },
        PspriteState::SawReadyB => 68,
        PspriteState::Punch1 => 5,
        PspriteState::Punch2 => 6,
        PspriteState::Punch3 => 7,
        PspriteState::Punch4 => 8,
        PspriteState::Punch5 => 9,
        PspriteState::Pistol1 => 13,
        PspriteState::Pistol2 => 14,
        PspriteState::Pistol3 => 15,
        PspriteState::Pistol4 => 16,
        PspriteState::Sgun1 => 21,
        PspriteState::Sgun2 => 22,
        PspriteState::Sgun3 => 23,
        PspriteState::Sgun4 => 24,
        PspriteState::Sgun5 => 25,
        PspriteState::Sgun6 => 26,
        PspriteState::Sgun7 => 27,
        PspriteState::Sgun8 => 28,
        PspriteState::Sgun9 => 29,
        PspriteState::DSgun1 => 35,
        PspriteState::DSgun2 => 36,
        PspriteState::DSgun3 => 37,
        PspriteState::DSgun4 => 38,
        PspriteState::DSgun5 => 39,
        PspriteState::DSgun6 => 40,
        PspriteState::DSgun7 => 41,
        PspriteState::DSgun8 => 42,
        PspriteState::DSgun9 => 43,
        PspriteState::DSgun10 => 44,
        PspriteState::Chain1 => 52,
        PspriteState::Chain2 => 53,
        PspriteState::Chain3 => 54,
        PspriteState::Saw1 => 71,
        PspriteState::Saw2 => 72,
        PspriteState::Saw3 => 73,
        PspriteState::Missile1 => 60,
        PspriteState::Missile2 => 61,
        PspriteState::Missile3 => 62,
        PspriteState::Plasma1 => 77,
        PspriteState::Plasma2 => 78,
        PspriteState::Bfg1 => 84,
        PspriteState::Bfg2 => 85,
        PspriteState::Bfg3 => 86,
        PspriteState::Bfg4 => 87,
        PspriteState::GenericAtk(_) => return None,
    })
}

/// Inverse of [`psprite_wire_index`]; rejects indices not canonical for `ready_weapon`.
pub fn psprite_state_from_wire(index: u32, ready_weapon: usize) -> Option<PspriteState> {
    if index == 0 {
        return Some(PspriteState::None);
    }
    if index == 68 {
        return Some(PspriteState::SawReadyB);
    }
    // Context-dependent Ready/Down/Up states.
    for (w, (ready, down, up)) in [
        (WP_FIST, (2u32, 3u32, 4u32)),
        (WP_PISTOL, (10, 11, 12)),
        (WP_SHOTGUN, (18, 19, 20)),
        (WP_SUPERSHOTGUN, (32, 33, 34)),
        (WP_CHAINGUN, (49, 50, 51)),
        (WP_MISSILE, (57, 58, 59)),
        (WP_PLASMA, (74, 75, 76)),
        (WP_BFG, (81, 82, 83)),
        (WP_CHAINSAW, (67, 69, 70)),
    ] {
        if index == ready || index == down || index == up {
            if w != ready_weapon {
                return None;
            }
            return Some(if index == ready {
                PspriteState::Ready
            } else if index == down {
                PspriteState::Down
            } else {
                PspriteState::Up
            });
        }
    }
    Some(match index {
        5 => PspriteState::Punch1,
        6 => PspriteState::Punch2,
        7 => PspriteState::Punch3,
        8 => PspriteState::Punch4,
        9 => PspriteState::Punch5,
        13 => PspriteState::Pistol1,
        14 => PspriteState::Pistol2,
        15 => PspriteState::Pistol3,
        16 => PspriteState::Pistol4,
        21 => PspriteState::Sgun1,
        22 => PspriteState::Sgun2,
        23 => PspriteState::Sgun3,
        24 => PspriteState::Sgun4,
        25 => PspriteState::Sgun5,
        26 => PspriteState::Sgun6,
        27 => PspriteState::Sgun7,
        28 => PspriteState::Sgun8,
        29 => PspriteState::Sgun9,
        35 => PspriteState::DSgun1,
        36 => PspriteState::DSgun2,
        37 => PspriteState::DSgun3,
        38 => PspriteState::DSgun4,
        39 => PspriteState::DSgun5,
        40 => PspriteState::DSgun6,
        41 => PspriteState::DSgun7,
        42 => PspriteState::DSgun8,
        43 => PspriteState::DSgun9,
        44 => PspriteState::DSgun10,
        52 => PspriteState::Chain1,
        53 => PspriteState::Chain2,
        54 => PspriteState::Chain3,
        71 => PspriteState::Saw1,
        72 => PspriteState::Saw2,
        73 => PspriteState::Saw3,
        60 => PspriteState::Missile1,
        61 => PspriteState::Missile2,
        62 => PspriteState::Missile3,
        77 => PspriteState::Plasma1,
        78 => PspriteState::Plasma2,
        84 => PspriteState::Bfg1,
        85 => PspriteState::Bfg2,
        86 => PspriteState::Bfg3,
        87 => PspriteState::Bfg4,
        _ => return None,
    })
}

/// Canonical Vanilla `states[]` index for the flash psprite (`psprites[ps_flash]`).
/// `None` maps to 0 (NULL / S_NULL).
pub fn flash_wire_index(state: FlashState) -> u32 {
    match state {
        FlashState::None => 0,
        FlashState::LightDone => 1,
        FlashState::PistolFlash => 17,
        FlashState::SgunFlash1 => 30,
        FlashState::SgunFlash2 => 31,
        FlashState::DSgunFlash1 => 47,
        FlashState::DSgunFlash2 => 48,
        FlashState::ChainFlash1 => 55,
        FlashState::ChainFlash2 => 56,
        FlashState::MissileFlash1 => 63,
        FlashState::MissileFlash2 => 64,
        FlashState::MissileFlash3 => 65,
        FlashState::MissileFlash4 => 66,
        FlashState::PlasmaFlash1 => 79,
        FlashState::PlasmaFlash2 => 80,
        FlashState::BfgFlash1 => 88,
        FlashState::BfgFlash2 => 89,
    }
}

/// Inverse of [`flash_wire_index`]; rejects non-canonical indices.
pub fn flash_state_from_wire(index: u32) -> Option<FlashState> {
    Some(match index {
        0 => FlashState::None,
        1 => FlashState::LightDone,
        17 => FlashState::PistolFlash,
        30 => FlashState::SgunFlash1,
        31 => FlashState::SgunFlash2,
        47 => FlashState::DSgunFlash1,
        48 => FlashState::DSgunFlash2,
        55 => FlashState::ChainFlash1,
        56 => FlashState::ChainFlash2,
        63 => FlashState::MissileFlash1,
        64 => FlashState::MissileFlash2,
        65 => FlashState::MissileFlash3,
        66 => FlashState::MissileFlash4,
        79 => FlashState::PlasmaFlash1,
        80 => FlashState::PlasmaFlash2,
        88 => FlashState::BfgFlash1,
        89 => FlashState::BfgFlash2,
        _ => return None,
    })
}

/// Vanilla `P_SpawnPlayerMissile` (`doom_og/p_mobj.c:935-987`).
///
/// Tries to auto-aim at a nearby monster (center, +1<<26, -1<<26), spawns an
/// `Mobj` projectile (`MT_ROCKET`, `MT_PLASMA`, or `MT_BFG`) in `level.things`,
/// and runs `P_CheckMissileSpawn`.
fn spawn_player_missile(
    body: &mut PlayerBody,
    level: &mut Level,
    rng: &mut DoomRng,
    kind: MissileKind,
) {
    const AIM_RANGE: i32 = 16 * 64 * FRACUNIT;

    // See which target is to be aimed at
    let mut an = body.angle;
    let mut aim = aim_line_attack(body, level, an, AIM_RANGE);
    let mut slope = aim.slope;

    if aim.target.is_none() {
        an = an.wrapping_add(1 << 26);
        aim = aim_line_attack(body, level, an, AIM_RANGE);
        slope = aim.slope;

        if aim.target.is_none() {
            an = an.wrapping_sub(2 << 26);
            aim = aim_line_attack(body, level, an, AIM_RANGE);
            slope = aim.slope;
        }

        if aim.target.is_none() {
            an = body.angle;
            slope = Fixed::ZERO;
        }
    }

    let mobj_type = match kind {
        MissileKind::Rocket => crate::info::MobjType::MT_ROCKET,
        MissileKind::Plasma => crate::info::MobjType::MT_PLASMA,
        MissileKind::Bfg => crate::info::MobjType::MT_BFG,
    };

    let x = body.x;
    let y = body.y;
    let z = Fixed(body.z.0.wrapping_add(4 * 8 * FRACUNIT));

    let idx = crate::mobj::spawn_mobj(level, x, y, z, mobj_type, rng);

    // Vanilla `P_SpawnPlayerMissile` (`chocolate-doom/p_mobj.c:1059-1060`):
    // `if (th->info->seesound) S_StartSound(th, th->info->seesound);`
    let seesound = level.tables.mobjinfo[mobj_type as usize].seesound;
    level.emit_mobj_sound(idx, seesound);

    let speed = Fixed(level.tables.mobjinfo[mobj_type as usize].speed);
    {
        let mo = &mut level.things[idx];
        mo.target = Some(crate::things::TargetRef::Player(body.player_index));
        mo.angle = an;
        mo.momx = speed.mul(fine_cosine(an));
        mo.momy = speed.mul(fine_sine(an));
        mo.momz = speed.mul(slope);
    }

    check_missile_spawn(level, body, idx, rng);
}

/// Vanilla `P_TryMove` for missiles (`MF_MISSILE`: checks Z-overlap with things, ceiling/floor fit).
fn try_move_missile(m: &mut Missile, x: Fixed, y: Fixed, level: &mut Level) -> bool {
    let Some(pos) = check_missile_position(level, x, y, m.z, m.radius, m.height) else {
        return false;
    };
    if pos.ceilingz - pos.floorz < m.height {
        return false;
    }
    if pos.ceilingz - m.z < m.height {
        return false;
    }
    if pos.floorz - m.z > MAX_STEP_HEIGHT {
        return false;
    }
    m.floorz = pos.floorz;
    m.ceilingz = pos.ceilingz;
    m.x = x;
    m.y = y;
    true
}

/// Boom `A_FireSomething` (`P_PSPR.C:446-457`): select the muzzle flash
/// psprite and, when non-compatibility weapon recoil is enabled, thrust the
/// player opposite the facing direction.
fn fire_something(
    body: &mut PlayerBody,
    buttons: u8,
    level: &mut Level,
    rng: &mut DoomRng,
    adder: i32,
) {
    let ready = body.weapons.ready_weapon.min(8);
    let flash_base = body.weapons.flashstate[ready] as i32;
    let flash_idx =
        (flash_base + adder).clamp(0, crate::info::NUMSTATES as i32 - 1) as u32;
    let flash =
        crate::savegame_tables::state_from_index(flash_idx).unwrap_or(StateNum::S_NULL);
    set_psprite(body, buttons, level, rng, PspriteSlot::Flash, flash);

    if level.compat.contains(CompatFlags::BOOM_ITEMS_WEAPONS)
        && !level.boom.compatibility
        && level.boom.options.weapon_recoil
    {
        const RECOIL_VALUES: [i32; 9] = [10, 10, 30, 10, 100, 20, 100, 0, 80];
        let noclip = level
            .player_mobj
            .get(body.player_index)
            .copied()
            .flatten()
            .and_then(|mi| level.things.get(mi))
            .map(|mo| (mo.flags & crate::things::MF_NOCLIP) != 0)
            .unwrap_or_else(|| crate::cheats::player_noclip(body));
        if !noclip {
            let recoil = RECOIL_VALUES[ready];
            if recoil != 0 {
                let angle = crate::tables::ANG180.wrapping_add(body.angle);
                body.thrust(angle, Fixed(2048 * recoil));
            }
        }
    }
}

/// Vanilla `P_ExplodeMissile` → `A_Explode` → `P_RadiusAttack` → `P_DamageMobj` thrust.
///
/// Preserves exact Vanilla RNG order: `A_Explode` (splash damage) runs BEFORE `tics -= P_Random() & 3`.
fn explode_missile(
    m: &mut Missile,
    level: &mut Level,
    body: &mut PlayerBody,
    rng: &mut DoomRng,
) {
    m.momx = Fixed::ZERO;
    m.momy = Fixed::ZERO;
    m.momz = Fixed::ZERO;
    m.exploding = true;
    m.anim_frame = 0;

    if m.splash {
        // `PIT_RadiusAttack` (`p_map.c`) for player with `bombdamage = 128`
        let dx = (body.x.0 - m.x.0).wrapping_abs();
        let dy = (body.y.0 - m.y.0).wrapping_abs();
        let mut dist = dx.max(dy);
        dist = (dist - body.radius.0) >> FRACBITS;
        if dist < 0 {
            dist = 0;
        }
        if dist < 128 && body.mobj_alive() {
            let damage = 128 - dist;
            if !crate::cheats::player_immune_to_damage(body, damage) {
                let _ = level.p_random(rng, PrClass::PrPainchance); // `P_DamageMobj` (`p_inter.c:894`): `P_Random() < target->info->painchance`
                body.damage_player(damage);
            }
            // `P_DamageMobj` (`p_inter.c`): player mass = 100, so
            // `thrust = damage * (FRACUNIT >> 3)`; skipped while `MF_NOCLIP` is set.
            if !crate::cheats::player_noclip(body) {
                let ang = point_to_angle(m.x, m.y, body.x, body.y);
                let thrust = Fixed(damage * (FRACUNIT >> 3));
                body.momx += thrust.mul(fine_cosine(ang));
                body.momy += thrust.mul(fine_sine(ang));
            }
        }
    }

    let r_tics = level.p_random(rng, PrClass::PrExplode) as i16; // `P_ExplodeMissile` `tics -= P_Random() & 3`
    let first_tics = match m.kind {
        MissileKind::Rocket | MissileKind::Bfg => 8i16,
        MissileKind::Plasma => 4i16,
    };
    m.anim_tics = (first_tics - (r_tics & 3)).max(1);

    let sfx = match m.kind {
        MissileKind::Rocket => SfxId::Barexp,
        MissileKind::Plasma => SfxId::Firxpl,
        MissileKind::Bfg => SfxId::Rxplod,
    };
    if m.origin_id == 0 {
        m.origin_id = level.alloc_synthetic_origin_id();
    }
    level.emit_sound(
        sfx,
        SoundOrigin::World {
            x: m.x.0,
            y: m.y.0,
            id: m.origin_id,
        },
    );
}

/// Vanilla `P_SpawnBlood` (`doom_og/p_mobj.c:839-859`).
pub fn spawn_blood(
    level: &mut Level,
    x: Fixed,
    y: Fixed,
    mut z: Fixed,
    damage: i32,
    rng: &mut DoomRng,
) {
    let r1 = level.p_random(rng, PrClass::PrSpawnblood) as i32;
    let r2 = level.p_random(rng, PrClass::PrSpawnblood) as i32;
    z = Fixed(z.0.wrapping_add((r1 - r2) << 10));
    let idx = crate::mobj::spawn_mobj(level, x, y, z, crate::info::MobjType::MT_BLOOD, rng);
    level.things[idx].momz = Fixed(2 * FRACUNIT);
    let base_tics = level.things[idx].tics;
    let tics = base_tics - (level.p_random(rng, PrClass::PrSpawnblood) & 3) as i32;
    level.things[idx].tics = tics.max(1);

    let override_state = if (9..=12).contains(&damage) {
        Some(crate::info::StateNum::S_BLOOD2)
    } else if damage < 9 {
        Some(crate::info::StateNum::S_BLOOD3)
    } else {
        None
    };
    if let Some(st_num) = override_state {
        let st = level.tables.states[st_num as usize];
        let mo = &mut level.things[idx];
        mo.state = st_num;
        mo.tics = st.tics;
        mo.sprite = st.sprite;
        mo.frame = st.frame;
    }
}

/// Vanilla `P_CheckMissileSpawn` (`doom_og/p_mobj.c:868-882`).
pub fn check_missile_spawn(
    level: &mut Level,
    body: &mut PlayerBody,
    idx: usize,
    rng: &mut DoomRng,
) {
    let base_tics = level.things[idx].tics;
    let tics = base_tics - (level.p_random(rng, PrClass::PrMissile) & 3) as i32;
    level.things[idx].tics = tics.max(1);

    // Move a little forward so an angle can be computed if it immediately explodes.
    let (nx, ny) = {
        let mo = &mut level.things[idx];
        mo.x = Fixed(mo.x.0.wrapping_add(mo.momx.0 >> 1));
        mo.y = Fixed(mo.y.0.wrapping_add(mo.momy.0 >> 1));
        mo.z = Fixed(mo.z.0.wrapping_add(mo.momz.0 >> 1));
        (mo.x, mo.y)
    };

    if !crate::collision::try_move_mobj(level, body, idx, nx, ny, false, rng).moved {
        crate::mobj::explode_missile_mobj(level, body, idx, rng);
    }
}

/// Vanilla `P_SpawnMissile` (`doom_og/p_mobj.c:888-927`).
pub fn spawn_missile(
    level: &mut Level,
    body: &mut PlayerBody,
    source: crate::things::TargetRef,
    dest: crate::things::TargetRef,
    mobj_type: crate::info::MobjType,
    rng: &mut DoomRng,
) -> usize {
    let (sx, sy, sz) = match source {
        crate::things::TargetRef::Player(pi) => (crate::player::pbody(level, body, pi).x, crate::player::pbody(level, body, pi).y, crate::player::pbody(level, body, pi).z),
        crate::things::TargetRef::Mobj(i) => {
            let mo = &level.things[i];
            (mo.x, mo.y, mo.z)
        }
    };
    let (dx, dy, dz, dest_flags) = match dest {
        crate::things::TargetRef::Player(pi) => {
            let pb = crate::player::pbody(level, body, pi);
            let flags = if pb.invisibility_tics != 0 {
                crate::things::MF_SHADOW
            } else {
                0
            };
            (pb.x, pb.y, pb.z, flags)
        }
        crate::things::TargetRef::Mobj(i) => {
            let mo = &level.things[i];
            (mo.x, mo.y, mo.z, mo.flags)
        }
    };

    let idx = crate::mobj::spawn_mobj(
        level,
        sx,
        sy,
        Fixed(sz.0.wrapping_add(4 * 8 * FRACUNIT)),
        mobj_type,
        rng,
    );

    // Vanilla `P_SpawnMissile` (`chocolate-doom/p_mobj.c:986-987`):
    // `S_StartSound(th, th->info->seesound)` on the spawned projectile mobj.
    let seesound = level.tables.mobjinfo[mobj_type as usize].seesound;
    level.emit_mobj_sound(idx, seesound);

    level.things[idx].target = Some(source);
    let mut an = point_to_angle(sx, sy, dx, dy);

    // Fuzzy target (`MF_SHADOW`)
    if (dest_flags & crate::things::MF_SHADOW) != 0 {
        let r1 = level.p_random(rng, PrClass::PrShadow) as i32;
        let r2 = level.p_random(rng, PrClass::PrShadow) as i32;
        an = an.wrapping_add(((r1 - r2) << 20) as u32);
    }

    let fast_monsters = !level.compat.contains(CompatFlags::BOOM_BASE)
        && (level.fastparm || level.skill == 4);
    let speed_raw = level.tables.mobj_speed(mobj_type, fast_monsters);
    let speed = Fixed(speed_raw);
    level.things[idx].angle = an;
    level.things[idx].momx = speed.mul(fine_cosine(an));
    level.things[idx].momy = speed.mul(fine_sine(an));

    let mut dist = crate::level::approx_distance(dx - sx, dy - sy).0 / speed_raw.max(1);
    if dist < 1 {
        dist = 1;
    }
    level.things[idx].momz = Fixed((dz.0 - sz.0) / dist);

    check_missile_spawn(level, body, idx, rng);
    idx
}

/// Vanilla `A_BFGSpray` (`doom_og/p_pspr.c:781-811`): 40 rays from `mo->target`.
pub fn a_bfgspray(level: &mut Level, body: &mut PlayerBody, idx: usize, rng: &mut DoomRng) {
    let (base_angle, originator) = {
        let mo = &level.things[idx];
        (
            mo.angle,
            mo.target.unwrap_or(crate::things::TargetRef::Player(body.player_index)),
        )
    };
    let ang90 = crate::tables::ANG90;

    for i in 0u32..40 {
        let an = base_angle
            .wrapping_sub(ang90 / 2)
            .wrapping_add((ang90 / 40).wrapping_mul(i));
        let aim =
            crate::collision::aim_line_attack_from(originator, body, level, an, 16 * 64 * FRACUNIT);
        let Some(tref) = aim.target else {
            continue;
        };

        let (tx, ty, tz, th) = match tref {
            crate::things::TargetRef::Mobj(ti) => {
                let mo = &level.things[ti];
                (mo.x, mo.y, mo.z, mo.height)
            }
            crate::things::TargetRef::Player(pi) => {
                let pb = crate::player::pbody(level, body, pi);
                (pb.x, pb.y, pb.z, pb.height)
            }
        };
        crate::mobj::spawn_mobj(
            level,
            tx,
            ty,
            Fixed(tz.0.wrapping_add(th.0 >> 2)),
            crate::info::MobjType::MT_EXTRABFG,
            rng,
        );

        let mut damage = 0i32;
        for _ in 0..15 {
            damage += (level.p_random(rng, PrClass::PrBfg) as i32 & 7) + 1;
        }
        crate::inter::damage_mobj(
            level,
            body,
            tref,
            Some(originator),
            Some(originator),
            damage,
            rng,
        );
    }
}

/// Advance all active missiles and bullet puffs by one tic (`P_MobjThinker` in `p_mobj.c`).
pub fn tick_missiles(level: &mut Level, body: &mut PlayerBody, rng: &mut DoomRng) {
    for i in 0..level.missiles.len() {
        if !level.missiles[i].active {
            continue;
        }
        let mut m = level.missiles[i];

        if m.exploding {
            m.anim_tics -= 1;
            if m.anim_tics <= 0 {
                m.anim_frame += 1;
                let next_tics = match m.kind {
                    MissileKind::Rocket => match m.anim_frame {
                        1 => Some(6),
                        2 => Some(4),
                        _ => None,
                    },
                    MissileKind::Plasma => {
                        if m.anim_frame < 5 {
                            Some(4)
                        } else {
                            None
                        }
                    }
                    MissileKind::Bfg => {
                        if m.anim_frame < 6 {
                            Some(8)
                        } else {
                            None
                        }
                    }
                };
                if let Some(t) = next_tics {
                    m.anim_tics = t;
                } else {
                    m.active = false;
                    if m.origin_id != 0 {
                        level.stop_sound(m.origin_id);
                    }
                }
            }
            level.missiles[i] = m;
            continue;
        }

        // `P_XYMovement` for missile (splits steps > MAXMOVE/2)
        let mut xmove = m.momx.0;
        let mut ymove = m.momy.0;
        while (xmove != 0 || ymove != 0) && !m.exploding {
            let (ptryx, ptryy) = if xmove > MAXMOVE.0 / 2 || ymove > MAXMOVE.0 / 2 {
                let tx = Fixed(m.x.0 + xmove / 2);
                let ty = Fixed(m.y.0 + ymove / 2);
                xmove >>= 1;
                ymove >>= 1;
                (tx, ty)
            } else {
                let tx = Fixed(m.x.0 + xmove);
                let ty = Fixed(m.y.0 + ymove);
                xmove = 0;
                ymove = 0;
                (tx, ty)
            };

            if !try_move_missile(&mut m, ptryx, ptryy, level) {
                explode_missile(&mut m, level, body, rng);
                break;
            }
        }

        // `P_ZMovement` for missile (`p_mobj.c:707`: only runs if `z != floorz || momz != 0`)
        if !m.exploding && (m.z != m.floorz || m.momz != Fixed::ZERO) {
            m.z = Fixed(m.z.0 + m.momz.0);
            if m.z <= m.floorz {
                m.z = m.floorz;
                explode_missile(&mut m, level, body, rng);
            } else if m.z + m.height > m.ceilingz {
                m.z = m.ceilingz - m.height;
                explode_missile(&mut m, level, body, rng);
            }
        }

        // Flying animation (`S_PLASBALL`/`2`, `S_BFGSHOT`/`2`, `S_ROCKET`)
        if !m.exploding {
            m.anim_tics -= 1;
            if m.anim_tics <= 0 {
                match m.kind {
                    MissileKind::Rocket => m.anim_tics = 1,
                    MissileKind::Plasma => {
                        m.anim_frame ^= 1;
                        m.anim_tics = 6;
                    }
                    MissileKind::Bfg => {
                        m.anim_frame ^= 1;
                        m.anim_tics = 4;
                    }
                }
            }
        }

        level.missiles[i] = m;
    }

    level.missiles.retain(|m| m.active);

    // Tick bullet puffs (`MT_PUFF`: `S_PUFF1..4`, `momz = FRACUNIT`, 4 tics per frame)
    for p in &mut level.puffs {
        if !p.active {
            continue;
        }
        p.z = Fixed(p.z.0 + p.momz.0);
        p.tics -= 1;
        if p.tics <= 0 {
            p.frame += 1;
            if p.frame >= 4 {
                p.active = false;
            } else {
                p.tics = 4;
            }
        }
    }
    level.puffs.retain(|p| p.active);

    // Tick teleport fogs (`MT_TFOG`: `S_TFOG..S_TFOG10`, 12 states × 6 tics)
    for i in 0..level.teleport_fogs.len() {
        if !level.teleport_fogs[i].active {
            continue;
        }
        let mut expired_origin = None;
        {
            let f = &mut level.teleport_fogs[i];
            f.tics -= 1;
            if f.tics <= 0 {
                f.step += 1;
                if (f.step as usize) >= TFOG_FRAMES.len() {
                    f.active = false;
                    // Vanilla `S_NULL` state -> `P_RemoveMobj` -> `S_StopSound(mobj)`.
                    expired_origin = Some(f.origin_id);
                } else {
                    f.tics = 6;
                }
            }
        }
        if let Some(origin_id) = expired_origin {
            level.stop_sound(origin_id);
        }
    }
    level.teleport_fogs.retain(|f| f.active);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weapon_state_starts_with_zero_refire_and_pistol_ready_ammo() {
        let ws = WeaponState::new_game();
        assert_eq!(ws.ready_weapon, WP_PISTOL);
        assert_eq!(ws.refire, 0);
        assert_eq!(ws.ammo[AM_CLIP], 50);
        assert_eq!(weapon_atk_state(WP_PISTOL), StateNum::S_PISTOL1);
        assert_eq!(weapon_atk_state(WP_SHOTGUN), StateNum::S_SGUN1);
        assert_eq!(weapon_atk_state(WP_SUPERSHOTGUN), StateNum::S_DSGUN1);
        assert_eq!(weapon_atk_state(WP_CHAINGUN), StateNum::S_CHAIN1);
    }

    #[test]
    fn weapon_preferred_matches_boom202_preference_table() {
        // Boom default `weapon_preferences[0]`: keys 6,9,4,3,2,8,5,7.
        assert!(weapon_preferred(WP_PLASMA, WP_BFG));
        assert!(weapon_preferred(WP_SUPERSHOTGUN, WP_SHOTGUN));
        assert!(weapon_preferred(WP_CHAINGUN, WP_SHOTGUN));
        assert!(weapon_preferred(WP_SHOTGUN, WP_PISTOL));
        assert!(weapon_preferred(WP_CHAINSAW, WP_FIST));
        assert!(!weapon_preferred(WP_SHOTGUN, WP_SUPERSHOTGUN));
        assert!(!weapon_preferred(WP_FIST, WP_CHAINSAW));
    }
}