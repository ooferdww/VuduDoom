use crate::boom::PrClass;
use crate::collision::{slide_move, try_move};
use crate::compat::CompatFlags;
use crate::demo::TicCmd;
use crate::doors::use_lines;
use crate::fixed::{Fixed, FRACUNIT};
use crate::game_tables::GameTables;
use crate::info::{MobjType, StateNum};
use crate::level::Level;
use crate::mobj::run_thinkers;
use crate::rng::DoomRng;
use crate::switches::tick_buttons;
use crate::tables::{fine_cosine, fine_sine, ANG90};
use crate::weapons::{
    handle_weapon_change, handle_weapon_change_boom, tick_missiles, tick_psprites, WeaponState,
};

pub const MAXPLAYERS: usize = 4;

/// Netgame / multiplayer configuration (`doomstat.h` / `g_game.c`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetGameConfig {
    pub netgame: bool,
    /// `0` = singleplayer/coop, `1` = deathmatch, `2` = altdeath.
    pub deathmatch: u8,
    pub playeringame: [bool; MAXPLAYERS],
    pub consoleplayer: usize,
}

impl Default for NetGameConfig {
    fn default() -> Self {
        Self {
            netgame: false,
            deathmatch: 0,
            playeringame: [true, false, false, false],
            consoleplayer: 0,
        }
    }
}

/// Stable sim-side HUD message identifiers. `PlayerBody::message` stores these
/// keys instead of rendered text so a DeH/BEX patch can change the visible
/// string without changing native-save wire IDs or simulation state.
///
/// The order is the native-save `NATIVE_MESSAGES` whitelist order. Do not
/// reorder or remove variants; append only if a new save message is ever
/// introduced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum MessageKey {
    BlueKeycard = 0,
    YellowKeycard,
    RedKeycard,
    BlueSkullKey,
    YellowSkullKey,
    RedSkullKey,
    Shotgun,
    SuperShotgun,
    Chaingun,
    RocketLauncher,
    PlasmaGun,
    Bfg9000,
    Chainsaw,
    Stimpack,
    MedikitNeed,
    Medikit,
    HealthBonus,
    ArmorBonus,
    Armor,
    MegaArmor,
    Supercharge,
    MegaSphere,
    Clip,
    BulletBox,
    Rocket,
    RocketBox,
    EnergyCell,
    EnergyCellPack,
    ShotgunShells,
    ShotgunShellBox,
    Backpack,
    Invulnerability,
    Berserk,
    Invisibility,
    RadiationSuit,
    LightAmpVisor,
    ComputerMap,
    BlueDoor,
    YellowDoor,
    RedDoor,
    BlueObject,
    RedObject,
    YellowObject,
    CheatMusic,
    CheatNoMusic,
    CheatGodOn,
    CheatGodOff,
    CheatAmmoNoKey,
    CheatAmmoKeys,
    CheatNoClipOn,
    CheatNoClipOff,
    CheatBehold,
    CheatBeholdX,
    CheatChoppers,
    CheatClev,
    // Boom generalized locked-door messages (`P_CanUnlockGenDoor`).
    GenDoorRedCard,
    GenDoorBlueCard,
    GenDoorYellowCard,
    GenDoorRedSkull,
    GenDoorBlueSkull,
    GenDoorYellowSkull,
    GenDoorAny,
    GenDoorAll3,
    GenDoorAll6,
}

impl MessageKey {
    /// Number of natively save-whitelisted message keys.
    pub const COUNT: u16 = 64;

    pub fn from_wire(id: u16) -> Option<Self> {
        if id >= Self::COUNT {
            return None;
        }
        // SAFETY: `MessageKey` is a fieldless `repr(u16)` enum with contiguous
        // discriminants 0..Self::COUNT, checked above.
        Some(unsafe { std::mem::transmute::<u16, Self>(id) })
    }

    pub fn wire_id(self) -> u16 {
        self as u16
    }

    /// BEX/DeH `[STRINGS]` lookup key (`d_englsh.h` / `d_deh.c`).
    pub fn deh_key(self) -> &'static str {
        match self {
            Self::BlueKeycard => "GOTBLUECARD",
            Self::YellowKeycard => "GOTYELWCARD",
            Self::RedKeycard => "GOTREDCARD",
            Self::BlueSkullKey => "GOTBLUESKUL",
            Self::YellowSkullKey => "GOTYELWSKUL",
            Self::RedSkullKey => "GOTREDSKULL",
            Self::Shotgun => "GOTSHOTGUN",
            Self::SuperShotgun => "GOTSHOTGUN2",
            Self::Chaingun => "GOTCHAINGUN",
            Self::RocketLauncher => "GOTLAUNCHER",
            Self::PlasmaGun => "GOTPLASMA",
            Self::Bfg9000 => "GOTBFG9000",
            Self::Chainsaw => "GOTCHAINSAW",
            Self::Stimpack => "GOTSTIM",
            Self::MedikitNeed => "GOTMEDINEED",
            Self::Medikit => "GOTMEDIKIT",
            Self::HealthBonus => "GOTHTHBONUS",
            Self::ArmorBonus => "GOTARMBONUS",
            Self::Armor => "GOTARMOR",
            Self::MegaArmor => "GOTMEGA",
            Self::Supercharge => "GOTSUPER",
            Self::MegaSphere => "GOTMSPHERE",
            Self::Clip => "GOTCLIP",
            Self::BulletBox => "GOTCLIPBOX",
            Self::Rocket => "GOTROCKET",
            Self::RocketBox => "GOTROCKBOX",
            Self::EnergyCell => "GOTCELL",
            Self::EnergyCellPack => "GOTCELLBOX",
            Self::ShotgunShells => "GOTSHELLS",
            Self::ShotgunShellBox => "GOTSHELLBOX",
            Self::Backpack => "GOTBACKPACK",
            Self::Invulnerability => "GOTINVUL",
            Self::Berserk => "GOTBERSERK",
            Self::Invisibility => "GOTINVIS",
            Self::RadiationSuit => "GOTSUIT",
            Self::LightAmpVisor => "GOTVISOR",
            Self::ComputerMap => "GOTMAP",
            Self::BlueDoor => "PD_BLUEK",
            Self::YellowDoor => "PD_YELLOWK",
            Self::RedDoor => "PD_REDK",
            Self::BlueObject => "PD_BLUEO",
            Self::RedObject => "PD_REDO",
            Self::YellowObject => "PD_YELLOWO",
            Self::CheatMusic => "STSTR_MUS",
            Self::CheatNoMusic => "STSTR_NOMUS",
            Self::CheatGodOn => "STSTR_DQDON",
            Self::CheatGodOff => "STSTR_DQDOFF",
            Self::CheatAmmoNoKey => "STSTR_FAADDED",
            Self::CheatAmmoKeys => "STSTR_KFAADDED",
            Self::CheatNoClipOn => "STSTR_NCON",
            Self::CheatNoClipOff => "STSTR_NCOFF",
            Self::CheatBehold => "STSTR_BEHOLD",
            Self::CheatBeholdX => "STSTR_BEHOLDX",
            Self::CheatChoppers => "STSTR_CHOPPERS",
            Self::CheatClev => "STSTR_CLEV",
            Self::GenDoorRedCard => "PD_REDC",
            Self::GenDoorBlueCard => "PD_BLUEC",
            Self::GenDoorYellowCard => "PD_YELLOWC",
            Self::GenDoorRedSkull => "PD_REDS",
            Self::GenDoorBlueSkull => "PD_BLUES",
            Self::GenDoorYellowSkull => "PD_YELLOWS",
            Self::GenDoorAny => "PD_ANY",
            Self::GenDoorAll3 => "PD_ALL3",
            Self::GenDoorAll6 => "PD_ALL6",
        }
    }

    /// Vanilla English text for this message key.
    pub fn default_text(self) -> &'static str {
        match self {
            Self::BlueKeycard => "Picked up a blue keycard.",
            Self::YellowKeycard => "Picked up a yellow keycard.",
            Self::RedKeycard => "Picked up a red keycard.",
            Self::BlueSkullKey => "Picked up a blue skull key.",
            Self::YellowSkullKey => "Picked up a yellow skull key.",
            Self::RedSkullKey => "Picked up a red skull key.",
            Self::Shotgun => "You got the shotgun!",
            Self::SuperShotgun => "You got the super shotgun!",
            Self::Chaingun => "You got the chaingun!",
            Self::RocketLauncher => "You got the rocket launcher!",
            Self::PlasmaGun => "You got the plasma gun!",
            Self::Bfg9000 => "You got the BFG9000!  Oh, yes.",
            Self::Chainsaw => "A chainsaw!  Find some meat!",
            Self::Stimpack => "Picked up a stimpack.",
            Self::MedikitNeed => "Picked up a medikit that you REALLY need!",
            Self::Medikit => "Picked up a medikit.",
            Self::HealthBonus => "Picked up a health bonus.",
            Self::ArmorBonus => "Picked up an armor bonus.",
            Self::Armor => "Picked up the armor.",
            Self::MegaArmor => "Picked up the MegaArmor!",
            Self::Supercharge => "Supercharge!",
            Self::MegaSphere => "MegaSphere!",
            Self::Clip => "Picked up a clip.",
            Self::BulletBox => "Picked up a box of bullets.",
            Self::Rocket => "Picked up a rocket.",
            Self::RocketBox => "Picked up a box of rockets.",
            Self::EnergyCell => "Picked up an energy cell.",
            Self::EnergyCellPack => "Picked up an energy cell pack.",
            Self::ShotgunShells => "Picked up 4 shotgun shells.",
            Self::ShotgunShellBox => "Picked up a box of shotgun shells.",
            Self::Backpack => "Picked up a backpack full of ammo!",
            Self::Invulnerability => "Invulnerability!",
            Self::Berserk => "Berserk!",
            Self::Invisibility => "Partial Invisibility",
            Self::RadiationSuit => "Radiation Shielding Suit",
            Self::LightAmpVisor => "Light Amplification Visor",
            Self::ComputerMap => "Computer Area Map",
            Self::BlueDoor => "You need a blue key to open this door",
            Self::YellowDoor => "You need a yellow key to open this door",
            Self::RedDoor => "You need a red key to open this door",
            Self::BlueObject => "You need a blue key to activate this object",
            Self::RedObject => "You need a red key to activate this object",
            Self::YellowObject => "You need a yellow key to activate this object",
            Self::CheatMusic => "Music Change",
            Self::CheatNoMusic => "IMPOSSIBLE SELECTION",
            Self::CheatGodOn => "Degreelessness Mode On",
            Self::CheatGodOff => "Degreelessness Mode Off",
            Self::CheatAmmoNoKey => "Ammo (no keys) Added",
            Self::CheatAmmoKeys => "Very Happy Ammo Added",
            Self::CheatNoClipOn => "No Clipping Mode ON",
            Self::CheatNoClipOff => "No Clipping Mode OFF",
            Self::CheatBehold => "inVuln, Str, Inviso, Rad, Allmap, or Lite-amp",
            Self::CheatBeholdX => "Power-up Toggled",
            Self::CheatChoppers => "... doesn't suck - GM",
            Self::CheatClev => "Changing Level...",
            Self::GenDoorRedCard => "You need a red card to open this door",
            Self::GenDoorBlueCard => "You need a blue card to open this door",
            Self::GenDoorYellowCard => "You need a yellow card to open this door",
            Self::GenDoorRedSkull => "You need a red skull to open this door",
            Self::GenDoorBlueSkull => "You need a blue skull to open this door",
            Self::GenDoorYellowSkull => "You need a yellow skull to open this door",
            Self::GenDoorAny => "Any key will open this door",
            Self::GenDoorAll3 => "You need all three keys to open this door",
            Self::GenDoorAll6 => "You need all six keys to open this door",
        }
    }
}

pub const BT_ATTACK: u8 = 1;
pub const BT_USE: u8 = 2;
pub const BT_CHANGE: u8 = 4;
pub const BT_SPECIAL: u8 = 128;

pub const MAXMOVE: Fixed = Fixed(30 * FRACUNIT);
pub const STOPSPEED: Fixed = Fixed(0x1000);
pub const FRICTION: Fixed = Fixed(0xE800);
pub const GRAVITY: Fixed = Fixed(FRACUNIT);
pub const VIEWHEIGHT: Fixed = Fixed(41 * FRACUNIT);
pub const PLAYER_HEIGHT: Fixed = Fixed(56 * FRACUNIT);
pub const PLAYER_RADIUS: Fixed = Fixed(16 * FRACUNIT);
pub const MAXBOB: Fixed = Fixed(0x10_0000); // 16 * FRACUNIT

/// Minimal deterministic player movement state (`p_user.c` / `p_mobj.c`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerState {
    Live,
    Dead,
    Reborn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerBody {
    pub x: Fixed,
    pub y: Fixed,
    pub z: Fixed,
    pub angle: u32,
    pub momx: Fixed,
    pub momy: Fixed,
    pub momz: Fixed,
    pub floorz: Fixed,
    pub ceilingz: Fixed,
    pub radius: Fixed,
    pub height: Fixed,
    pub reactiontime: i32,
    pub viewheight: Fixed,
    pub deltaviewheight: Fixed,
    pub bob: Fixed,
    pub usedown: bool,
    pub attackdown: bool,
    pub cards: [bool; 6],
    pub invulnerability_tics: i32,
    pub strength_tics: i32,
    pub invisibility_tics: i32,
    pub ironfeet_tics: i32,
    pub allmap_tics: i32,
    pub infrared_tics: i32,
    pub damagecount: i32,
    pub bonuscount: i32,
    /// Vanilla `player_t.health`: HUD/telemetry health, clamped at 0.
    /// Mirrors `mobj_health` on pickups, but voodoo-doll damage can lower it
    /// independently (`doom_og/p_inter.c:870-872`).
    pub health: i32,
    /// Vanilla `player->mo->health`: actual `MT_PLAYER` mobj health used for
    /// `P_DamageMobj` kill checks.
    pub mobj_health: i32,
    /// Vanilla `player->mo->flags & MF_SHOOTABLE` (also `MF_SOLID`; cleared
    /// together by `P_KillMobj` and restored only by `P_SpawnPlayer`). Tracked
    /// separately from health and `player_state`: voodoo-doll pickups can
    /// restore `player->mo->health` on a dead mobj, and a voodoo-doll death
    /// sets `player_state = Dead` without changing the main mobj's flags.
    pub mobj_shootable: bool,
    /// Boom `player->mo->friction` / `movefactor` mirrored on the player body.
    pub friction: Fixed,
    pub movefactor: i32,
    pub armorpoints: i32,
    pub armortype: i32,
    pub player_state: PlayerState,
    pub extralight: i32,
    /// Vanilla `player_t.cheats` bitflags (`CF_NOCLIP=1`, `CF_GODMODE=2`, `CF_NOMOMENTUM=4`).
    pub cheats: i32,
    pub fixedcolormap: i32,
    pub colormap: i32,
    /// Last effective `ticcmd_t` processed by `P_PlayerThink`.
    pub cmd: TicCmd,
    /// Vanilla `player_t.viewz` (`P_CalcHeight`).
    pub viewz: Fixed,
    pub attacker_pos: Option<(Fixed, Fixed)>,
    pub attacker: Option<crate::things::TargetRef>,
    pub just_attacked: bool,
    pub message: Option<MessageKey>,
    /// Countdown from `S_PLAY_PAIN` (4 tics) until `A_Pain` plays `sfx_plpain`
    /// (`chocolate-doom/info.c:284-285`). 0 means no pain sound pending.
    pub pain_sound_tics: i32,
    pub death_sound_tics: i32,
    pub pending_death_sfx: Option<crate::sound::SfxId>,
    /// Vanilla `player->mo->state` (`states[]` index).
    pub state: StateNum,
    /// Vanilla `player->mo->tics`: remaining tics in `state` (`-1` = static).
    pub tics: i32,
    pub item_count: u32,
    pub secret_count: u32,
    pub kill_count: u32,
    pub player_index: usize,
    pub frags: [i32; MAXPLAYERS],
    pub thing_idx: Option<usize>,
    pub weapons: WeaponState,
}

/// Boom silent-teleport `P_CalcHeight` view adjustment: saves and clears
/// `deltaviewheight`, recalculates the view for the teleported player, then
/// restores the old delta. Voodoo dolls never call this (their `thing` is not
/// `player->mo`).
pub fn boom_silent_teleport_update_view(
    level: &mut crate::level::Level,
    body: &mut PlayerBody,
    player_index: usize,
) {
    if body.player_index == player_index {
        let delta = body.deltaviewheight;
        body.deltaviewheight = Fixed::ZERO;
        body.calc_height_boom(level);
        body.deltaviewheight = delta;
    } else if let Some(mut pb) = level.pbodies.get_mut(player_index).and_then(|p| p.take()) {
        let delta = pb.deltaviewheight;
        pb.deltaviewheight = Fixed::ZERO;
        pb.calc_height_boom(level);
        pb.deltaviewheight = delta;
        if let Some(slot) = level.pbodies.get_mut(player_index) {
            *slot = Some(pb);
        }
    }
}

/// Resolve player `i` as read-only: the active `body` or its stash in `level.pbodies`.
#[inline]
pub fn pbody<'a>(level: &'a crate::level::Level, body: &'a PlayerBody, i: usize) -> &'a PlayerBody {
    if body.player_index == i {
        body
    } else {
        level.pbodies.get(i).and_then(|p| p.as_ref()).unwrap_or(body)
    }
}

/// Make player `i` the active `body`, stashing the previous active player in `level.pbodies`.
/// No-op when `i` is already active or absent.
pub fn switch_active(level: &mut crate::level::Level, body: &mut PlayerBody, i: usize) {
    let a = body.player_index;
    if a == i || i >= MAXPLAYERS {
        return;
    }
    if let Some(new) = level.pbodies[i].take() {
        let old = std::mem::replace(body, new);
        level.pbodies[a] = Some(old);
    }
}

impl PlayerBody {
    pub fn spawn(x: Fixed, y: Fixed, floorz: Fixed, ceilingz: Fixed, angle: u32) -> Self {
        let tables = GameTables::vanilla();
        Self::spawn_with_tables(&tables, x, y, floorz, ceilingz, angle)
    }

    pub fn spawn_with_tables(
        tables: &GameTables,
        x: Fixed,
        y: Fixed,
        floorz: Fixed,
        ceilingz: Fixed,
        angle: u32,
    ) -> Self {
        // Vanilla `P_SpawnMobj` (`p_mobj.c:509-514`) initializes the player mobj
        // from `mobjinfo[MT_PLAYER].spawnstate` without running its action.
        let spawnstate = tables.mobjinfo[MobjType::MT_PLAYER as usize].spawnstate;
        let spawn_tics = tables.states[spawnstate as usize].tics;
        Self {
            x,
            y,
            z: floorz,
            angle,
            momx: Fixed::ZERO,
            momy: Fixed::ZERO,
            momz: Fixed::ZERO,
            floorz,
            ceilingz,
            radius: PLAYER_RADIUS,
            height: PLAYER_HEIGHT,
            reactiontime: 0,
            viewheight: VIEWHEIGHT,
            deltaviewheight: Fixed::ZERO,
            bob: Fixed::ZERO,
            usedown: false,
            attackdown: false,
            cards: [false; 6],
            invulnerability_tics: 0,
            strength_tics: 0,
            invisibility_tics: 0,
            ironfeet_tics: 0,
            allmap_tics: 0,
            infrared_tics: 0,
            damagecount: 0,
            bonuscount: 0,
            health: tables.misc.initial_health,
            mobj_health: tables.misc.initial_health,
            mobj_shootable: true,
            friction: crate::boom::ORIG_FRICTION,
            movefactor: crate::boom::ORIG_FRICTION_FACTOR,
            armorpoints: 0,
            armortype: 0,
            player_state: PlayerState::Live,
            extralight: 0,
            cheats: 0,
            fixedcolormap: 0,
            colormap: 0,
            cmd: TicCmd::default(),
            viewz: floorz + VIEWHEIGHT,
            attacker_pos: None,
            attacker: None,
            just_attacked: false,
            message: None,
            pain_sound_tics: 0,
            death_sound_tics: 0,
            pending_death_sfx: None,
            state: spawnstate,
            tics: spawn_tics,
            item_count: 0,
            secret_count: 0,
            kill_count: 0,
            player_index: 0,
            frags: [0; MAXPLAYERS],
            thing_idx: None,
            weapons: WeaponState::new_game_with_tables(tables),
        }
    }

    /// Vanilla `P_DamageMobj` player armor absorption + health deduction (`p_inter.c:840-857`).
    pub fn damage_player(&mut self, damage: i32) {
        self.damage_player_from(damage, None);
    }

    /// Vanilla player-mobj `MF_SHOOTABLE`/solid state. `player_state` and
    /// `mobj_health` are not used here because killing a voodoo-doll
    /// `target->player` leaves the main `player->mo` mobj alive in Vanilla, while
    /// health pickups on a voodoo doll can raise a dead main mobj's health
    /// without restoring its flags (`p_inter.c:699-717`).
    #[inline]
    pub fn mobj_alive(&self) -> bool {
        self.mobj_shootable
    }

    /// Vanilla `P_DamageMobj` with optional external attacker coordinates for status bar face turning.
    pub fn damage_player_from(&mut self, mut damage: i32, attacker_pos: Option<(Fixed, Fixed)>) {
        if damage <= 0 || !self.mobj_shootable || self.mobj_health <= 0 {
            return;
        }
        if crate::cheats::player_immune_to_damage(self, damage) {
            return;
        }
        if self.armortype != 0 {
            let mut saved = if self.armortype == 1 {
                damage / 3
            } else {
                damage / 2
            };
            if self.armorpoints <= saved {
                saved = self.armorpoints;
                self.armortype = 0;
            }
            self.armorpoints -= saved;
            damage -= saved;
        }
        // `p_inter.c:870-872`: player->health clamps at 0, while
        // `target->health` (`mobj_health`) retains the raw value for death
        // state/sound selection.
        self.health = (self.health - damage).max(0);
        let raw_health = self.mobj_health - damage;
        self.mobj_health = raw_health;
        self.damagecount = (self.damagecount + damage).min(100);
        self.attacker_pos = attacker_pos;
        self.reactiontime = 0;
        if raw_health <= 0 {
            self.mobj_shootable = false;
        }
        if raw_health <= 0 && self.player_state == PlayerState::Live {
            self.player_state = PlayerState::Dead;
            self.height = Fixed(self.height.0 >> 2);
            self.bob = Fixed::ZERO;
            self.weapons.ps_state =
                self.weapons.downstate[self.weapons.ready_weapon.min(8)];
            self.weapons.ps_tics = 1;
            // Vanilla `P_KillMobj` (`p_inter.c:719-725`) enters deathstate or
            // xdeathstate. This direct-damage helper has no level/rng; the
            // regular simulation path uses `inter::kill_mobj` so DeH tables
            // and the death-tic random roll are applied there.
            let tables = GameTables::vanilla();
            let info = tables.mobjinfo[MobjType::MT_PLAYER as usize];
            let death_state = if raw_health < -info.spawnhealth
                && info.xdeathstate != StateNum::S_NULL
            {
                info.xdeathstate
            } else {
                info.deathstate
            };
            self.state = death_state;
            self.tics = tables.states[death_state as usize].tics;
            let (death_sfx, delay_tics) = if raw_health < -100 {
                (crate::sound::SfxId::Slop, 5) // `S_PLAY_XDIE1` (5 tics) -> `A_XScream`
            } else if raw_health < -50 {
                (crate::sound::SfxId::Pdiehi, 10) // `S_PLAY_DIE1` (10 tics) -> `A_PlayerScream`
            } else {
                (crate::sound::SfxId::Pldeth, 10) // `S_PLAY_DIE1` (10 tics) -> `A_PlayerScream`
            };
            self.pending_death_sfx = Some(death_sfx);
            self.death_sound_tics = delay_tics;
            self.pain_sound_tics = 0;
        } else if self.mobj_health > 0 {
            // Vanilla `P_DamageMobj` (`p_inter.c:894-900`) enters painstate.
            let tables = GameTables::vanilla();
            let painstate = tables.mobjinfo[MobjType::MT_PLAYER as usize].painstate;
            self.state = painstate;
            self.tics = tables.states[painstate as usize].tics;
            self.pain_sound_tics = 4;
        }
    }

    /// Vanilla `G_PlayerFinishLevel` (`g_game.c:779-792`): clear powerups, cards & screen flash counters on map exit.
    pub fn clear_level_powers(&mut self) {
        self.invulnerability_tics = 0;
        self.strength_tics = 0;
        self.invisibility_tics = 0;
        self.ironfeet_tics = 0;
        self.allmap_tics = 0;
        self.infrared_tics = 0;
        self.cards = [false; 6];
        self.extralight = 0;
        self.fixedcolormap = 0;
        self.damagecount = 0;
        self.bonuscount = 0;
        self.attacker_pos = None;
        self.attacker = None;
        self.weapons.refire = 0;
    }

    /// Vanilla `G_PlayerReborn` (`g_game.c:800-833`): reset player inventory/health/weapons
    /// while preserving `frags`, `kill_count`, `item_count`, `secret_count`, and `player_index`.
    pub fn reborn(&mut self) {
        let tables = GameTables::vanilla();
        self.reborn_with_tables(&tables);
    }

    pub fn reborn_with_tables(&mut self, tables: &GameTables) {
        let frags = self.frags;
        let kill_count = self.kill_count;
        let item_count = self.item_count;
        let secret_count = self.secret_count;
        let player_index = self.player_index;
        *self = Self::spawn_with_tables(tables, Fixed::ZERO, Fixed::ZERO, Fixed::ZERO, Fixed::ZERO, 0);
        self.frags = frags;
        self.kill_count = kill_count;
        self.item_count = item_count;
        self.secret_count = secret_count;
        self.player_index = player_index;
        self.usedown = true;
        self.attackdown = true;
        self.player_state = PlayerState::Live;
    }

    /// Vanilla `ST_doPaletteStuff` (`st_stuff.c:1000-1055`): returns `PLAYPAL` index `0..=13`.
    pub fn active_palette(&self) -> usize {
        let mut cnt = self.damagecount;
        if self.strength_tics != 0 {
            let bzc = 12 - (self.strength_tics >> 6);
            if bzc > cnt {
                cnt = bzc;
            }
        }
        if cnt > 0 {
            let pal = ((cnt + 7) >> 3).min(7); // NUMREDPALS - 1
            (pal + 1) as usize // STARTREDPALS = 1
        } else if self.bonuscount > 0 {
            let pal = ((self.bonuscount + 7) >> 3).min(3); // NUMBONUSPALS - 1
            (pal + 9) as usize // STARTBONUSPALS = 9
        } else if self.ironfeet_tics > 4 * 32 || (self.ironfeet_tics & 8) != 0 {
            13 // RADIATIONPAL
        } else {
            0
        }
    }

    /// Vanilla `P_Thrust`: adds momentum along `angle`.
    #[inline]
    pub fn thrust(&mut self, angle: u32, move_amt: Fixed) {
        self.momx += move_amt.mul(fine_cosine(angle));
        self.momy += move_amt.mul(fine_sine(angle));
    }

    /// Vanilla `P_MovePlayer`: applies turn and ground thrust from `TicCmd`.
    pub fn move_player(&mut self, cmd: &TicCmd) {
        if self.reactiontime > 0 {
            self.reactiontime -= 1;
            return;
        }

        self.angle = self.angle.wrapping_add((cmd.angle_turn as u32).wrapping_shl(16));

        let onground = self.z <= self.floorz;
        if cmd.forward_move != 0 && onground {
            self.thrust(self.angle, Fixed((cmd.forward_move as i32) * 2048));
        }
        if cmd.side_move != 0 && onground {
            self.thrust(
                self.angle.wrapping_sub(ANG90),
                Fixed((cmd.side_move as i32) * 2048),
            );
        }
    }

    /// Boom `P_MovePlayer` (`P_USER.C:163-189`) for cl9. The caller handles
    /// `reactiontime` exactly like `P_PlayerThink`, so skipped movement leaves
    /// the shared `onground` global stale.
    fn move_player_in_level(&mut self, cmd: &TicCmd, level: &mut Level, rng: &mut DoomRng) {
        self.angle = self.angle.wrapping_add((cmd.angle_turn as u32).wrapping_shl(16));

        let onground = self.z <= self.floorz;
        level.boom_onground = onground;
        if onground {
            let no_friction = crate::cheats::player_noclip(self);
            let friction = self.friction;
            let momx = self.momx;
            let momy = self.momy;
            let movefactor = crate::boom::get_move_factor(
                &level.boom,
                no_friction,
                friction,
                &mut self.movefactor,
                momx,
                momy,
            );
            if cmd.forward_move != 0 {
                self.thrust(
                    self.angle,
                    Fixed((cmd.forward_move as i32).wrapping_mul(movefactor)),
                );
            }
            if cmd.side_move != 0 {
                self.thrust(
                    self.angle.wrapping_sub(ANG90),
                    Fixed((cmd.side_move as i32).wrapping_mul(movefactor)),
                );
            }
        }

        if (cmd.forward_move != 0 || cmd.side_move != 0) && self.state == StateNum::S_PLAY {
            let _ = crate::mobj::set_player_state(level, self, StateNum::S_PLAY_RUN1, rng);
        }
    }

    /// Boom `P_CalcHeight` (`P_USER.C:74-156`) for cl9.
    fn calc_height_boom(&mut self, level: &Level) {
        use crate::boom::ORIG_FRICTION;

        if !level.boom.options.player_bobbing {
            self.bob = Fixed::ZERO;
        } else {
            let bob = Fixed(
                (self.momx.mul(self.momx).0.wrapping_add(self.momy.mul(self.momy).0)) >> 2,
            );
            let cap = if self.friction > ORIG_FRICTION {
                Fixed(MAXBOB.0 >> 2)
            } else {
                MAXBOB
            };
            self.bob = if bob > cap { cap } else { bob };
        }

        let max_viewz = self.ceilingz - Fixed(4 * FRACUNIT);
        if (self.cheats & crate::cheats::CF_NOMOMENTUM) != 0 || !level.boom_onground {
            self.viewz = self.z + VIEWHEIGHT;
            if self.viewz > max_viewz {
                self.viewz = max_viewz;
            }
            return;
        }

        if self.player_state == PlayerState::Live {
            self.viewheight += self.deltaviewheight;
            if self.viewheight > VIEWHEIGHT {
                self.viewheight = VIEWHEIGHT;
                self.deltaviewheight = Fixed::ZERO;
            }
            if self.viewheight < Fixed(VIEWHEIGHT.0 / 2) {
                self.viewheight = Fixed(VIEWHEIGHT.0 / 2);
                if self.deltaviewheight <= Fixed::ZERO {
                    self.deltaviewheight = Fixed(1);
                }
            }
            if self.deltaviewheight != Fixed::ZERO {
                self.deltaviewheight = Fixed(self.deltaviewheight.0 + FRACUNIT / 4);
                if self.deltaviewheight == Fixed::ZERO {
                    self.deltaviewheight = Fixed(1);
                }
            }
        }

        let view_angle = ((8192 / 20) * level.level_time) & 8191;
        let view_bob = Fixed(self.bob.0 / 2).mul(fine_sine((view_angle as u32) << 19));
        self.viewz = self.z + self.viewheight + view_bob;
        if self.viewz > max_viewz {
            self.viewz = max_viewz;
        }
    }

    /// Vanilla `P_XYMovement` (free-space step; `try_move` callback will plug into `P_TryMove` next).
    pub fn xy_movement(&mut self, cmd: &TicCmd) {
        if self.momx == Fixed::ZERO && self.momy == Fixed::ZERO {
            return;
        }

        if self.momx > MAXMOVE {
            self.momx = MAXMOVE;
        } else if self.momx < -MAXMOVE {
            self.momx = -MAXMOVE;
        }

        if self.momy > MAXMOVE {
            self.momy = MAXMOVE;
        } else if self.momy < -MAXMOVE {
            self.momy = -MAXMOVE;
        }

        let mut xmove = self.momx.0;
        let mut ymove = self.momy.0;
        let half_max = MAXMOVE.0 / 2;

        loop {
            if xmove > half_max || ymove > half_max {
                self.x += Fixed(xmove / 2);
                self.y += Fixed(ymove / 2);
                xmove >>= 1;
                ymove >>= 1;
            } else {
                self.x += Fixed(xmove);
                self.y += Fixed(ymove);
                xmove = 0;
                ymove = 0;
            }

            if xmove == 0 && ymove == 0 {
                break;
            }
        }

        // No friction when airborne.
        if self.z > self.floorz {
            return;
        }

        if self.momx > -STOPSPEED
            && self.momx < STOPSPEED
            && self.momy > -STOPSPEED
            && self.momy < STOPSPEED
            && cmd.forward_move == 0
            && cmd.side_move == 0
        {
            self.momx = Fixed::ZERO;
            self.momy = Fixed::ZERO;
        } else {
            self.momx = self.momx.mul(FRICTION);
            self.momy = self.momy.mul(FRICTION);
        }
    }

    /// Vanilla `P_ZMovement`: step-up smoothing, gravity, and floor/ceiling clamping.
    /// Returns the hard-landing `sfx_oof` to emit on `player->mo`, if any.
    pub fn z_movement(&mut self) -> Option<crate::sound::SfxId> {
        let mut oof = None;
        if self.z < self.floorz {
            self.viewheight -= self.floorz - self.z;
            self.deltaviewheight = Fixed((VIEWHEIGHT.0 - self.viewheight.0) >> 3);
        }

        self.z += self.momz;

        if self.z <= self.floorz {
            if self.momz < Fixed::ZERO {
                if self.momz < Fixed(-GRAVITY.0 * 8) {
                    self.deltaviewheight = Fixed(self.momz.0 >> 3);
                    // Vanilla `P_ZMovement` (`p_mobj.c:335`): `S_StartSound(mo, sfx_oof)`
                    // on the player mobj.
                    oof = Some(crate::sound::SfxId::Oof);
                }
                self.momz = Fixed::ZERO;
            }
            self.z = self.floorz;
        } else if self.momz == Fixed::ZERO {
            self.momz = Fixed(-GRAVITY.0 * 2);
        } else {
            self.momz -= GRAVITY;
        }

        if self.z + self.height > self.ceilingz {
            if self.momz > Fixed::ZERO {
                self.momz = Fixed::ZERO;
            }
            self.z = self.ceilingz - self.height;
        }
        oof
    }

    /// Run one full player movement tic in empty space.
    pub fn tick_movement(&mut self, cmd: &TicCmd) {
        self.move_player(cmd);
        self.xy_movement(cmd);
        if self.z != self.floorz || self.momz != Fixed::ZERO {
            let _ = self.z_movement();
        }
    }

    /// Vanilla `P_XYMovement` with `P_TryMove` + `P_SlideMove` collision against `level`.
    pub fn xy_movement_in_level(&mut self, cmd: &TicCmd, level: &mut Level, rng: &mut DoomRng) {
        if self.momx == Fixed::ZERO && self.momy == Fixed::ZERO {
            return;
        }

        if self.momx > MAXMOVE {
            self.momx = MAXMOVE;
        } else if self.momx < -MAXMOVE {
            self.momx = -MAXMOVE;
        }

        if self.momy > MAXMOVE {
            self.momy = MAXMOVE;
        } else if self.momy < -MAXMOVE {
            self.momy = -MAXMOVE;
        }

        let boom_move = level.compat.contains(CompatFlags::BOOM_MOVE);
        let oldx = self.x;
        let oldy = self.y;
        let mut xmove = self.momx.0;
        let mut ymove = self.momy.0;
        let half_max = MAXMOVE.0 / 2;

        loop {
            let (ptryx, ptryy) = if xmove > half_max || ymove > half_max {
                let nx = self.x + Fixed(xmove / 2);
                let ny = self.y + Fixed(ymove / 2);
                xmove >>= 1;
                ymove >>= 1;
                (nx, ny)
            } else {
                let nx = self.x + Fixed(xmove);
                let ny = self.y + Fixed(ymove);
                xmove = 0;
                ymove = 0;
                (nx, ny)
            };

            if !try_move(self, level, ptryx, ptryy, rng) {
                slide_move(self, level, rng);
            }

            if xmove == 0 && ymove == 0 {
                break;
            }
        }

        if boom_move && (self.cheats & crate::cheats::CF_NOMOMENTUM) != 0 {
            // Boom debug option: no sliding at all.
            self.momx = Fixed::ZERO;
            self.momy = Fixed::ZERO;
            return;
        }

        if self.z > self.floorz {
            return;
        }

        // Vanilla `P_XYMovement` (`doom_og/p_mobj.c:207-219`,
        // `boom202/P_MOBJ.C:244-253`): do not stop sliding if the player
        // mobj is a corpse (`MF_CORPSE`) halfway off a step with momentum.
        // A voodoo-doll death marks the player dead without turning the
        // main player mobj into a corpse; `mobj_shootable` tracks whether
        // that mobj was killed and thus carries `MF_CORPSE`.
        if !self.mobj_shootable {
            let quarter = Fixed(FRACUNIT / 4);
            if self.momx > quarter
                || self.momx < -quarter
                || self.momy > quarter
                || self.momy < -quarter
            {
                let ss = level.point_in_subsector(self.x, self.y);
                let sec_floor = level
                    .subsectors
                    .get(ss)
                    .map(|s| level.sectors[s.sector].floor_height)
                    .unwrap_or(self.floorz);
                if self.floorz != sec_floor {
                    return;
                }
            }
        }

        let stopped = self.momx > -STOPSPEED
            && self.momx < STOPSPEED
            && self.momy > -STOPSPEED
            && self.momy < STOPSPEED
            && cmd.forward_move == 0
            && cmd.side_move == 0;
        if stopped {
            if boom_move
                && matches!(
                    self.state,
                    StateNum::S_PLAY_RUN1
                        | StateNum::S_PLAY_RUN2
                        | StateNum::S_PLAY_RUN3
                        | StateNum::S_PLAY_RUN4
                )
            {
                // Boom `P_XYMovement`: if in a walking frame, stop moving.
                let _ = crate::mobj::set_player_state(level, self, StateNum::S_PLAY, rng);
            }
            self.momx = Fixed::ZERO;
            self.momy = Fixed::ZERO;
        } else if boom_move {
            // Boom `P_XYMovement`: if stuck against a wall use normal
            // friction, otherwise apply the floor's stored friction and reset.
            let friction = if oldx == self.x && oldy == self.y {
                crate::boom::ORIG_FRICTION
            } else {
                self.friction
            };
            self.momx = self.momx.mul(friction);
            self.momy = self.momy.mul(friction);
            self.friction = crate::boom::ORIG_FRICTION;
        } else {
            self.momx = self.momx.mul(FRICTION);
            self.momy = self.momy.mul(FRICTION);
        }
    }

    /// Vanilla `P_PlayerThink` (`p_user.c`): per-player pre-world step. Returns the effective
    /// command (chainsaw override) and whether the player is dead (`P_DeathThink` path).
    pub fn player_think(&mut self, cmd: &TicCmd, level: &mut Level, rng: &mut DoomRng) -> (TicCmd, bool) {
        // Vanilla `P_PlayerThink` (`p_user.c:241-245`): mirror `CF_NOCLIP` into `mo->flags`.
        if let Some(mi) = level.player_mobj.get(self.player_index).copied().flatten() {
            if crate::cheats::player_noclip(self) {
                level.things[mi].flags |= crate::things::MF_NOCLIP;
            } else {
                level.things[mi].flags &= !crate::things::MF_NOCLIP;
            }
        }
        // Vanilla `P_PlayerThink` (`p_user.c:248-255`): chainsaw run forward (`MF_JUSTATTACKED`).
        let mut local_cmd = *cmd;
        if self.just_attacked {
            local_cmd.angle_turn = 0;
            local_cmd.forward_move = (0xc800 / 512) as i8; // 100
            local_cmd.side_move = 0;
            self.just_attacked = false;
        }
        self.cmd = local_cmd;
        let cmd = &local_cmd;

        if self.player_state == PlayerState::Dead {
            // Vanilla `P_DeathThink` (`p_user.c:182-229`)
            let zero_cmd = TicCmd {
                forward_move: 0,
                side_move: 0,
                angle_turn: 0,
                buttons: 0,
            };
            tick_psprites(self, &zero_cmd, level, rng);
            let min_vh = Fixed(6 * FRACUNIT);
            if self.viewheight > min_vh {
                self.viewheight = Fixed((self.viewheight.0 - FRACUNIT).max(min_vh.0));
            }
            self.deltaviewheight = Fixed::ZERO;
            if level.compat.contains(CompatFlags::BOOM_MOVE) {
                // Boom `P_DeathThink` sets the shared `onground` global and
                // then calls `P_CalcHeight` with `playerstate == PST_DEAD`.
                level.boom_onground = self.z <= self.floorz;
                self.calc_height_boom(level);
            } else {
                self.bob = Fixed::ZERO;
                self.viewz = self.z + self.viewheight;
                let max_viewz = self.ceilingz - Fixed(4 * FRACUNIT);
                if self.viewz > max_viewz {
                    self.viewz = max_viewz;
                }
            }

            // Vanilla `S_PLAY_DIE1`/`S_PLAY_XDIE1` -> `A_PlayerScream` /
            // `A_XScream` sounds are dispatched by the player mobj state
            // machine in `mobj::run_thinkers` (using active DeH state tables).

            // Vanilla `P_DeathThink` (`p_user.c:200-224`): turn toward killer and fade damage flash.
            const ANG5: u32 = crate::tables::ANG90 / 18;
            let attacker_xy = match self.attacker {
                Some(crate::things::TargetRef::Mobj(idx)) if idx < level.things.len() => {
                    Some((level.things[idx].x, level.things[idx].y))
                }
                // Vanilla `P_DeathThink` (`doom_og/p_user.c:200-221`): the
                // attacker is an `mobj_t*`, including another coop player's mobj;
                // `player->attacker != player->mo` rejects self-attacker. Vudu
                // stores player attackers as `TargetRef::Player`, so resolve that
                // player's current position for the death turn.
                Some(crate::things::TargetRef::Player(pi)) if pi != self.player_index => {
                    let pb = crate::player::pbody(level, self, pi);
                    Some((pb.x, pb.y))
                }
                _ => self.attacker_pos,
            };
            if let Some((ax, ay)) = attacker_xy {
                let angle = crate::level::point_to_angle(self.x, self.y, ax, ay);
                let delta = angle.wrapping_sub(self.angle);
                if delta < ANG5 || delta > ANG5.wrapping_neg() {
                    self.angle = angle;
                    if self.damagecount > 0 {
                        self.damagecount -= 1;
                    }
                } else if delta < crate::tables::ANG180 {
                    self.angle = self.angle.wrapping_add(ANG5);
                } else {
                    self.angle = self.angle.wrapping_sub(ANG5);
                }
            } else if self.damagecount > 0 {
                self.damagecount -= 1;
            }

            return (*cmd, true);
        }

        if level.compat.contains(CompatFlags::BOOM_MOVE) {
            // Boom `P_PlayerThink`: reactiontime gates `P_MovePlayer`; when
            // nonzero the shared `onground` is left untouched. `P_CalcHeight`
            // always runs afterward.
            if self.reactiontime > 0 {
                self.reactiontime -= 1;
            } else {
                self.move_player_in_level(cmd, level, rng);
            }
            self.calc_height_boom(level);
        } else {
            self.move_player(cmd);

            // Vanilla `P_CalcHeight` (`p_user.c:125-155`): viewheight landing dip & spring-back,
            // plus weapon/view bobbing from horizontal momentum.
            self.viewheight += self.deltaviewheight;
            if self.viewheight > VIEWHEIGHT {
                self.viewheight = VIEWHEIGHT;
                self.deltaviewheight = Fixed::ZERO;
            }
            if self.viewheight < Fixed(VIEWHEIGHT.0 / 2) {
                self.viewheight = Fixed(VIEWHEIGHT.0 / 2);
                if self.deltaviewheight <= Fixed::ZERO {
                    self.deltaviewheight = Fixed(1);
                }
            }
            if self.deltaviewheight != Fixed::ZERO {
                self.deltaviewheight = Fixed(self.deltaviewheight.0 + FRACUNIT / 4);
                if self.deltaviewheight == Fixed::ZERO {
                    self.deltaviewheight = Fixed(1);
                }
            }
            let bob = Fixed(
                (self.momx.mul(self.momx).0.wrapping_add(self.momy.mul(self.momy).0)) >> 2,
            );
            self.bob = if bob > MAXBOB { MAXBOB } else { bob };

            // Vanilla `P_CalcHeight` (`p_user.c`): view bobbing + viewz clamp.
            let view_angle = ((8192 / 20) * level.level_time) & 8191;
            let view_bob = Fixed(self.bob.0 / 2).mul(fine_sine((view_angle as u32) << 19));
            self.viewz = self.z + self.viewheight + view_bob;
            let max_viewz = self.ceilingz - Fixed(4 * FRACUNIT);
            if self.viewz > max_viewz {
                self.viewz = max_viewz;
            }
        }

        // `P_PlayerInSpecialSector` runs after `P_CalcHeight` and before weapon
        // change/use/counters (`p_user.c`), so a USE-triggered teleport applies
        // the destination sector's damage starting on the following tic.
        let ss_idx = level.point_in_subsector(self.x, self.y);
        let sec_idx = level.subsectors.get(ss_idx).map(|s| s.sector).unwrap_or(0);
        if level.compat.contains(CompatFlags::BOOM_SPECIALS) {
            crate::boom::player_in_special_sector(level, self, sec_idx, rng);
        } else if self.z == level.sectors[sec_idx].floor_height {
            match level.sectors[sec_idx].special {
                4 | 16 => {
                    if self.ironfeet_tics == 0 || level.p_random(rng, PrClass::PrSlimehurt) < 5 {
                        if (level.level_time & 31) == 0 {
                            crate::inter::damage_mobj(
                                level,
                                self,
                                crate::things::TargetRef::Player(self.player_index),
                                None,
                                None,
                                20,
                                rng,
                            );
                        }
                    }
                }
                5 => {
                    if self.ironfeet_tics == 0 && (level.level_time & 31) == 0 {
                        crate::inter::damage_mobj(
                            level,
                            self,
                            crate::things::TargetRef::Player(self.player_index),
                            None,
                            None,
                            10,
                            rng,
                        );
                    }
                }
                7 => {
                    if self.ironfeet_tics == 0 && (level.level_time & 31) == 0 {
                        crate::inter::damage_mobj(
                            level,
                            self,
                            crate::things::TargetRef::Player(self.player_index),
                            None,
                            None,
                            5,
                            rng,
                        );
                    }
                }
                9 => {
                    // Secret sector (`p_spec.c:1048-1052`)
                    self.secret_count += 1;
                    level.sectors[sec_idx].special = 0;
                }
                11 => {
                    // E1M8 Exit Super Damage (`p_spec.c:1054-1063`, `p_inter.c:838-842`):
                    // ignores `ironfeet`; `damage_mobj` handles `sk_baby` half-damage and the
                    // end-of-game hell hack clamping `damage` to `health - 1`.
                    if (level.level_time & 31) == 0 {
                        crate::inter::damage_mobj(
                            level,
                            self,
                            crate::things::TargetRef::Player(self.player_index),
                            None,
                            None,
                            20,
                            rng,
                        );
                    }
                    if self.health <= 10 {
                        level.exit_requested = Some(crate::intermission::ExitKind::Normal);
                    }
                }
                _ => {}
            }
        }

        let buttons = if (cmd.buttons & BT_SPECIAL) != 0 {
            0
        } else {
            cmd.buttons
        };
        self.cmd.buttons = buttons;
        if level.compat.contains(CompatFlags::BOOM_ITEMS_WEAPONS) {
            // Boom `P_User` modern BT_CHANGE path (fist/SSG remap already done
            // in G_BuildTiccmd; shareware plasma/BFG still forbidden).
            handle_weapon_change_boom(self, cmd, level.boom.is_shareware);
        } else {
            handle_weapon_change(self, cmd);
        }

        if (buttons & BT_USE) != 0 {
            if !self.usedown {
                use_lines(self, level, rng);
                self.usedown = true;
            }
        } else {
            self.usedown = false;
        }

        // Vanilla `P_PlayerThink` powerup & palette counters (`p_user.c:339-360`)
        if self.strength_tics != 0 {
            self.strength_tics += 1;
        }
        if self.invulnerability_tics > 0 {
            self.invulnerability_tics -= 1;
        }
        if self.invisibility_tics > 0 {
            self.invisibility_tics -= 1;
        }
        if self.infrared_tics > 0 {
            self.infrared_tics -= 1;
        }
        if self.ironfeet_tics > 0 {
            self.ironfeet_tics -= 1;
        }
        if self.damagecount > 0 {
            self.damagecount -= 1;
        }
        if self.bonuscount > 0 {
            self.bonuscount -= 1;
        }

        // Vanilla `P_PlayerThink` colormap handling (`p_user.c:357-376`).
        if self.invulnerability_tics != 0 {
            if self.invulnerability_tics > 4 * 32 || (self.invulnerability_tics & 8) != 0 {
                self.fixedcolormap = 32; // INVERSECOLORMAP
            } else {
                self.fixedcolormap = 0;
            }
        } else if self.infrared_tics != 0 {
            if self.infrared_tics > 4 * 32 || (self.infrared_tics & 8) != 0 {
                self.fixedcolormap = 1;
            } else {
                self.fixedcolormap = 0;
            }
        } else {
            self.fixedcolormap = 0;
        }

        tick_psprites(self, cmd, level, rng);
        (*cmd, false)
    }

    /// Run one full single-player tic (`P_PlayerThink` + `P_RunThinkers` + tail).
    pub fn tick_movement_in_level(&mut self, cmd: &TicCmd, level: &mut Level, rng: &mut DoomRng) {
        let (eff, dead) = self.player_think(cmd, level, rng);
        let mut cmds = [eff; MAXPLAYERS];
        cmds[self.player_index.min(MAXPLAYERS - 1)] = eff;
        run_thinkers(level, self, &cmds, rng);
        tick_buttons(level);
        tick_missiles(level, self, rng);
        if dead {
            if level.compat.contains(CompatFlags::BOOM_SPECIALS) {
                // Boom `P_Ticker` still runs `P_UpdateSpecials` and
                // `P_RespawnSpecials` after a dead player's think.
                crate::boom::boom_update_specials(level, self);
                crate::mobj::respawn_specials(level, rng);
            }
            level.level_time = level.level_time.wrapping_add(1);
            if (cmd.buttons & BT_USE) != 0 {
                self.player_state = PlayerState::Reborn;
            }
            return;
        }
        if level.compat.contains(CompatFlags::BOOM_SPECIALS) {
            crate::boom::boom_update_specials(level, self);
            crate::mobj::respawn_specials(level, rng);
        } else {
            crate::mobj::respawn_specials(level, rng);
            if level.deathmatch != 0 {
                if let Some(ref mut t) = level.level_timer_tics {
                    *t -= 1;
                    if *t <= 0 && level.exit_requested.is_none() {
                        level.exit_requested = Some(crate::intermission::ExitKind::Normal);
                    }
                }
            }
        }
        level.level_time = level.level_time.wrapping_add(1);
    }
}

/// Multi-player tic (`P_Ticker`): every in-game player thinks, then thinkers run once.
/// `body` is the active (console) player; others live in `level.pbodies`.
pub fn tick_players(
    body: &mut PlayerBody,
    cmds: &[TicCmd; MAXPLAYERS],
    level: &mut Level,
    rng: &mut DoomRng,
) {
    let console = body.player_index;
    let mut eff = *cmds;
    let mut dead = [false; MAXPLAYERS];
    for i in 0..MAXPLAYERS {
        if !level.playeringame[i] || (i != console && level.pbodies[i].is_none()) {
            continue;
        }
        switch_active(level, body, i);
        let (c, d) = body.player_think(&cmds[i], level, rng);
        eff[i] = c;
        dead[i] = d;
    }
    switch_active(level, body, console);
    run_thinkers(level, body, &eff, rng);
    tick_buttons(level);
    tick_missiles(level, body, rng);
    if level.compat.contains(CompatFlags::BOOM_SPECIALS) {
        crate::boom::boom_update_specials(level, body);
        crate::mobj::respawn_specials(level, rng);
    } else {
        crate::mobj::respawn_specials(level, rng);
        if level.deathmatch != 0 {
            if let Some(ref mut t) = level.level_timer_tics {
                *t -= 1;
                if *t <= 0 && level.exit_requested.is_none() {
                    level.exit_requested = Some(crate::intermission::ExitKind::Normal);
                }
            }
        }
    }
    level.level_time = level.level_time.wrapping_add(1);
    for i in 0..MAXPLAYERS {
        if dead[i] && (cmds[i].buttons & BT_USE) != 0 {
            if i == body.player_index {
                body.player_state = PlayerState::Reborn;
            } else if let Some(pb) = level.pbodies[i].as_mut() {
                pb.player_state = PlayerState::Reborn;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tables::ANG90;

    #[test]
    fn forward_thrust_and_friction_match_vanilla() {
        // Spawn at Doom 2 MAP01 (-96, 784), facing North (ANG90), floor=56, ceil=184
        let mut p = PlayerBody::spawn(
            Fixed::from_int(-96),
            Fixed::from_int(784),
            Fixed::from_int(56),
            Fixed::from_int(184),
            ANG90,
        );
        let cmd = TicCmd {
            forward_move: 50,
            side_move: 0,
            angle_turn: 0,
            buttons: 0,
        };
        p.tick_movement(&cmd);

        // Forward 50 * 2048 = 102400 -> moved ~1.5625 units north, then scaled by 0xE800 friction
        assert_eq!(p.z, Fixed::from_int(56));
        assert!(p.y > Fixed::from_int(784));
        assert!(p.momy > Fixed::ZERO);
    }

    #[test]
    fn gravity_doubles_on_first_airborne_tic() {
        let mut p = PlayerBody::spawn(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(128),
            0,
        );
        p.z = Fixed::from_int(64);
        let _ = p.z_movement();
        assert_eq!(p.momz, Fixed(-2 * FRACUNIT));
        let _ = p.z_movement();
        assert_eq!(p.momz, Fixed(-3 * FRACUNIT));
    }

    #[test]
    fn death_reduces_height_and_ignores_further_damage() {
        let mut p = PlayerBody::spawn(Fixed::ZERO, Fixed::ZERO, Fixed::ZERO, Fixed::from_int(128), 0);
        assert_eq!(p.height, Fixed(56 * FRACUNIT));
        p.damage_player(100);
        assert_eq!(p.player_state, PlayerState::Dead);
        assert_eq!(p.health, 0);
        assert_eq!(p.height, Fixed(14 * FRACUNIT));
        assert_eq!(p.damagecount, 100);
        assert_eq!(p.pending_death_sfx, Some(crate::sound::SfxId::Pldeth));
        assert_eq!(p.death_sound_tics, 10);
        assert_eq!(p.pain_sound_tics, 0);

        // Further damage while dead must not re-spike damagecount or queue sounds.
        p.damagecount = 10;
        p.damage_player(50);
        assert_eq!(p.damagecount, 10);
        assert_eq!(p.pain_sound_tics, 0);
    }

    #[test]
    fn dead_player_cannot_pick_up_health() {
        let mut p = PlayerBody::spawn(Fixed::ZERO, Fixed::ZERO, Fixed::ZERO, Fixed::from_int(128), 0);
        p.damage_player(100);
        assert_eq!(p.player_state, PlayerState::Dead);
        let medikit = crate::things::Mobj {
            doomednum: 2012,
            mobj_type: crate::info::MobjType::MT_MISC11,
            state: crate::info::StateNum::S_MEDI,
            sprite: crate::info::SpriteNum::SPR_MEDI,
            frame: 0,
            tics: -1,
            x: Fixed::ZERO,
            y: Fixed::ZERO,
            z: Fixed::ZERO,
            angle: 0,
            momx: Fixed::ZERO,
            momy: Fixed::ZERO,
            momz: Fixed::ZERO,
            floorz: Fixed::ZERO,
            ceilingz: Fixed::from_int(128),
            subsector: 0,
            radius: Fixed(20 * FRACUNIT),
            height: Fixed(16 * FRACUNIT),
            flags: crate::things::MF_SPECIAL,
            health: 1000,
            friction: crate::boom::ORIG_FRICTION,
            movefactor: crate::boom::ORIG_FRICTION_FACTOR,
            movedir: 0,
            movecount: 0,
            reactiontime: 8,
            threshold: 0,
            lastlook: 0,
            target: None,
            lastenemy: None,
            tracer: None,
            bprev: None,
            bnext: None,
            sprev: None,
            snext: None,
            is_voodoo_doll: false,
            spawnpoint: crate::things::MapThingSpawn::default(),
            anim_frame: 0,
            anim_tics: -1,
            exploding: false,
            active: true,
        };
        assert!(!crate::things::touch_special_thing(&medikit, &mut p));
        assert_eq!(p.health, 0);
    }

    #[test]
    fn dead_player_mobj_stays_non_shootable_when_health_restored() {
        let mut p = PlayerBody::spawn(Fixed::ZERO, Fixed::ZERO, Fixed::ZERO, Fixed::from_int(128), 0);
        assert!(p.mobj_alive());
        p.damage_player(100);
        assert!(!p.mobj_alive());
        assert_eq!(p.player_state, PlayerState::Dead);

        // `P_GiveBody` writes `player->mo->health` from a voodoo-doll pickup,
        // but does not restore the dead mobj's cleared MF_SHOOTABLE flag.
        p.health = 50;
        p.mobj_health = 50;
        assert!(!p.mobj_alive());
        p.damage_player(10);
        assert_eq!(p.health, 50);
        assert_eq!(p.mobj_health, 50);
    }
}