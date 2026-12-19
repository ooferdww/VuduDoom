use crate::fixed::{Fixed, FRACUNIT};
pub use crate::info::{
    mobj_type_by_doomednum, MobjType, SpriteNum, StateNum, FF_FRAMEMASK, FF_FULLBRIGHT, MF_AMBUSH,
    MF_CORPSE, MF_COUNTITEM, MF_COUNTKILL, MF_DROPOFF, MF_DROPPED, MF_FLOAT, MF_INFLOAT,
    MF_JUSTATTACKED, MF_JUSTHIT, MF_MISSILE, MF_NOBLOCKMAP, MF_NOBLOOD, MF_NOCLIP, MF_NOGRAVITY,
    MF_NOSECTOR, MF_NOTDMATCH, MF_PICKUP, MF_SHADOW, MF_SHOOTABLE, MF_SKULLFLY, MF_SLIDE, MF_SOLID,
    MF_SPAWNCEILING, MF_SPECIAL, MF_TELEPORT, MOBJINFO, STATES,
};
use crate::player::PlayerBody;
use crate::weapons::{
    AM_CELL, AM_CLIP, AM_MISL, AM_SHELL, WP_BFG, WP_CHAINGUN, WP_CHAINSAW,
    WP_FIST, WP_MISSILE, WP_PLASMA, WP_SHOTGUN, WP_SUPERSHOTGUN,
};

pub const IT_BLUECARD: usize = 0;
pub const IT_YELLOWCARD: usize = 1;
pub const IT_REDCARD: usize = 2;
pub const IT_BLUESKULL: usize = 3;
pub const IT_YELLOWSKULL: usize = 4;
pub const IT_REDSKULL: usize = 5;

/// Vanilla `dirtype_t::DI_NODIR` (`doom_og/p_enemy.c`).
pub const DI_NODIR: u8 = 8;

/// Uniform reference to either the active `PlayerBody` or a `Mobj` in `Level::things`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetRef {
    Player(usize),
    Mobj(usize),
}

/// Vanilla `mapthing_t` (`doom_og/doomdata.h`) stored on `Mobj` for Nightmare respawning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MapThingSpawn {
    pub x: i16,
    pub y: i16,
    pub angle: i16,
    pub kind: i16,
    pub options: i16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThingSpec {
    pub radius: Fixed,
    pub height: Fixed,
    pub flags: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mobj {
    pub doomednum: i16,
    pub mobj_type: MobjType,
    pub state: StateNum,
    pub sprite: SpriteNum,
    pub frame: u32,
    pub tics: i32,
    pub x: Fixed,
    pub y: Fixed,
    pub z: Fixed,
    pub angle: u32,
    pub momx: Fixed,
    pub momy: Fixed,
    pub momz: Fixed,
    pub floorz: Fixed,
    pub ceilingz: Fixed,
    pub subsector: usize,
    pub radius: Fixed,
    pub height: Fixed,
    pub flags: u32,
    pub health: i32,
    pub movedir: u8,
    pub movecount: i32,
    pub reactiontime: i32,
    pub threshold: i32,
    pub lastlook: u8,
    pub target: Option<TargetRef>,
    pub tracer: Option<TargetRef>,
    // Intrusive LIFO doubly-linked list indices (`p_maputl.c:P_SetThingPosition`)
    pub bprev: Option<usize>,
    pub bnext: Option<usize>,
    pub sprev: Option<usize>,
    pub snext: Option<usize>,
    pub is_voodoo_doll: bool,
    pub spawnpoint: MapThingSpawn,
    // Legacy animation fields (kept until Phase 3/7 switches renderer/barrels to `state`/`tics`)
    pub anim_frame: u8,
    pub anim_tics: i16,
    pub exploding: bool,
    pub active: bool,
}

/// One frame in a Vanilla `states[]` (`info.c`) thing animation cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThingAnimFrame {
    /// Sprite frame index (`0 = 'A'`, `1 = 'B'`, `2 = 'C'`, `3 = 'D'`).
    pub frame: u8,
    /// Duration in tics (`-1` = static).
    pub tics: i16,
    /// Vanilla `FF_FULLBRIGHT` (`0x8000`).
    pub fullbright: bool,
}

const F_STATIC: &[ThingAnimFrame] = &[ThingAnimFrame { frame: 0, tics: -1, fullbright: false }];
const F_STATIC_BRIGHT: &[ThingAnimFrame] = &[ThingAnimFrame { frame: 0, tics: -1, fullbright: true }];
const F_KEY: &[ThingAnimFrame] = &[
    ThingAnimFrame { frame: 0, tics: 10, fullbright: false },
    ThingAnimFrame { frame: 1, tics: 10, fullbright: true },
];
const F_ARM1: &[ThingAnimFrame] = &[
    ThingAnimFrame { frame: 0, tics: 6, fullbright: false },
    ThingAnimFrame { frame: 1, tics: 7, fullbright: true },
];
const F_ARM2: &[ThingAnimFrame] = &[
    ThingAnimFrame { frame: 0, tics: 6, fullbright: false },
    ThingAnimFrame { frame: 1, tics: 6, fullbright: true },
];
const F_BARREL: &[ThingAnimFrame] = &[
    ThingAnimFrame { frame: 0, tics: 6, fullbright: false },
    ThingAnimFrame { frame: 1, tics: 6, fullbright: false },
];
const F_BONUS: &[ThingAnimFrame] = &[
    ThingAnimFrame { frame: 0, tics: 6, fullbright: false },
    ThingAnimFrame { frame: 1, tics: 6, fullbright: false },
    ThingAnimFrame { frame: 2, tics: 6, fullbright: false },
    ThingAnimFrame { frame: 3, tics: 6, fullbright: false },
    ThingAnimFrame { frame: 2, tics: 6, fullbright: false },
    ThingAnimFrame { frame: 1, tics: 6, fullbright: false },
];
const F_PINGPONG4_BRIGHT: &[ThingAnimFrame] = &[
    ThingAnimFrame { frame: 0, tics: 6, fullbright: true },
    ThingAnimFrame { frame: 1, tics: 6, fullbright: true },
    ThingAnimFrame { frame: 2, tics: 6, fullbright: true },
    ThingAnimFrame { frame: 3, tics: 6, fullbright: true },
    ThingAnimFrame { frame: 2, tics: 6, fullbright: true },
    ThingAnimFrame { frame: 1, tics: 6, fullbright: true },
];
const F_CYCLE4_6_BRIGHT: &[ThingAnimFrame] = &[
    ThingAnimFrame { frame: 0, tics: 6, fullbright: true },
    ThingAnimFrame { frame: 1, tics: 6, fullbright: true },
    ThingAnimFrame { frame: 2, tics: 6, fullbright: true },
    ThingAnimFrame { frame: 3, tics: 6, fullbright: true },
];
const F_CYCLE4_4_BRIGHT: &[ThingAnimFrame] = &[
    ThingAnimFrame { frame: 0, tics: 4, fullbright: true },
    ThingAnimFrame { frame: 1, tics: 4, fullbright: true },
    ThingAnimFrame { frame: 2, tics: 4, fullbright: true },
    ThingAnimFrame { frame: 3, tics: 4, fullbright: true },
];
const F_PVIS: &[ThingAnimFrame] = &[
    ThingAnimFrame { frame: 0, tics: 6, fullbright: true },
    ThingAnimFrame { frame: 1, tics: 6, fullbright: false },
];
const F_FCAN: &[ThingAnimFrame] = &[
    ThingAnimFrame { frame: 0, tics: 4, fullbright: true },
    ThingAnimFrame { frame: 1, tics: 4, fullbright: true },
    ThingAnimFrame { frame: 2, tics: 4, fullbright: true },
];
const F_CEYE: &[ThingAnimFrame] = &[
    ThingAnimFrame { frame: 0, tics: 6, fullbright: true },
    ThingAnimFrame { frame: 1, tics: 6, fullbright: true },
    ThingAnimFrame { frame: 2, tics: 6, fullbright: true },
    ThingAnimFrame { frame: 1, tics: 6, fullbright: true },
];
const F_FSKU: &[ThingAnimFrame] = &[
    ThingAnimFrame { frame: 0, tics: 6, fullbright: true },
    ThingAnimFrame { frame: 1, tics: 6, fullbright: true },
    ThingAnimFrame { frame: 2, tics: 6, fullbright: true },
];
const F_POL3: &[ThingAnimFrame] = &[
    ThingAnimFrame { frame: 0, tics: 6, fullbright: true },
    ThingAnimFrame { frame: 1, tics: 6, fullbright: true },
];
const F_POL6: &[ThingAnimFrame] = &[
    ThingAnimFrame { frame: 0, tics: 6, fullbright: false },
    ThingAnimFrame { frame: 1, tics: 8, fullbright: false },
];
const F_COL5: &[ThingAnimFrame] = &[
    ThingAnimFrame { frame: 0, tics: 14, fullbright: false },
    ThingAnimFrame { frame: 1, tics: 14, fullbright: false },
];
const F_GOR1: &[ThingAnimFrame] = &[
    ThingAnimFrame { frame: 0, tics: 10, fullbright: false },
    ThingAnimFrame { frame: 1, tics: 15, fullbright: false },
    ThingAnimFrame { frame: 2, tics: 8, fullbright: false },
    ThingAnimFrame { frame: 1, tics: 6, fullbright: false },
];

/// Vanilla `info.c` animation cycle for a map thing by `doomednum`.
pub fn thing_anim_frames(doomednum: i16) -> &'static [ThingAnimFrame] {
    match doomednum {
        5 | 6 | 13 | 38 | 39 | 40 => F_KEY,
        2018 => F_ARM1,
        2019 => F_ARM2,
        2035 => F_BARREL,
        2014 | 2015 => F_BONUS,
        2013 | 2026 => F_PINGPONG4_BRIGHT,
        2022 | 2024 | 83 => F_CYCLE4_6_BRIGHT,
        2045 => F_PVIS,
        2023 | 2025 | 2028 | 34 | 35 => F_STATIC_BRIGHT,
        44 | 45 | 46 | 55 | 56 | 57 | 85 | 86 => F_CYCLE4_4_BRIGHT,
        70 => F_FCAN,
        41 => F_CEYE,
        42 => F_FSKU,
        29 => F_POL3,
        26 => F_POL6,
        36 => F_COL5,
        49 | 63 => F_GOR1,
        _ => F_STATIC,
    }
}

/// Vanilla `S_BEXP`..`S_BEXP5` (`info.c:944-948`): 5-frame fullbright barrel explosion.
pub const F_BEXP: &[ThingAnimFrame] = &[
    ThingAnimFrame { frame: 0, tics: 5, fullbright: true },
    ThingAnimFrame { frame: 1, tics: 5, fullbright: true },
    ThingAnimFrame { frame: 2, tics: 5, fullbright: true },
    ThingAnimFrame { frame: 3, tics: 10, fullbright: true },
    ThingAnimFrame { frame: 4, tics: 10, fullbright: true },
];

/// Advance a thing's sprite animation state by one tic (`P_MobjThinker` state stepping).
/// Returns `true` on the exact tic an exploding barrel enters `S_BEXP4` (`A_Explode`).
pub fn step_thing_anim(m: &mut Mobj) -> bool {
    if m.anim_tics <= 0 {
        return false;
    }
    m.anim_tics -= 1;
    if m.anim_tics == 0 {
        if m.exploding {
            let next = (m.anim_frame as usize) + 1;
            if next >= F_BEXP.len() {
                m.active = false;
                return false;
            }
            m.anim_frame = next as u8;
            m.anim_tics = F_BEXP[next].tics;
            return next == 3; // `S_BEXP4`: `A_Explode`
        }
        let frames = thing_anim_frames(m.doomednum);
        if frames.len() > 1 {
            let next = ((m.anim_frame as usize) + 1) % frames.len();
            m.anim_frame = next as u8;
            m.anim_tics = frames[next].tics;
        }
    }
    false
}

/// Vanilla `mobjinfo[]` (`info.c`) lookup by `doomednum`.
pub fn lookup_doomednum(doomednum: i16) -> Option<ThingSpec> {
    let mt = mobj_type_by_doomednum(doomednum)?;
    let info = &MOBJINFO[mt as usize];
    Some(ThingSpec {
        radius: Fixed(info.radius),
        height: Fixed(info.height),
        flags: info.flags,
    })
}

/// Returns `true` if the Vanilla `mobjinfo[i].spawnstate` has `tics > 0` (`info.c`),
/// which causes `P_SpawnMapThing` (`p_mobj.c:788`) to call `P_Random()` to randomize initial tics.
pub fn has_animated_spawn_state(doomednum: i16) -> bool {
    let Some(mt) = mobj_type_by_doomednum(doomednum) else {
        return false;
    };
    let st = MOBJINFO[mt as usize].spawnstate;
    STATES[st as usize].tics > 0
}

/// Vanilla `P_TouchSpecialThing` (`p_inter.c`) — handles keys, health, armor, ammo, powerups, weapons.
/// Returns `true` if the item was picked up and should be removed from the map.
pub fn touch_special_thing(mobj: &Mobj, body: &mut PlayerBody) -> bool {
    touch_special_thing_with_skill(mobj, body, 3)
}

/// Vanilla `P_TouchSpecialThing` (`p_inter.c:350-505`) with explicit `skill`, `netgame`, and `deathmatch`.
/// Returns `(picked_up, optional NUL-origin sound)` so the caller can emit the
/// sound at the exact point in the tic where the pickup happened.
pub fn touch_special_thing_net(
    mobj: &Mobj,
    body: &mut PlayerBody,
    skill: u8,
    netgame: bool,
    deathmatch: u8,
) -> (bool, Option<crate::sound::SfxId>) {
    touch_special_thing_net_with_toucher(
        mobj,
        body,
        body.z,
        body.height,
        skill,
        netgame,
        deathmatch,
    )
}

/// `P_TouchSpecialThing` for a separate toucher mobj (e.g. a voodoo-doll
/// `MT_PLAYER`) whose height/reach checks use the toucher's position while
/// inventory/health updates apply to `body`, matching `toucher->player`.
pub fn touch_special_thing_net_with_toucher(
    mobj: &Mobj,
    body: &mut PlayerBody,
    toucher_z: Fixed,
    toucher_height: Fixed,
    skill: u8,
    netgame: bool,
    deathmatch: u8,
) -> (bool, Option<crate::sound::SfxId>) {
    let delta = mobj.z - toucher_z;
    if delta > toucher_height || delta < Fixed(-8 * FRACUNIT) {
        return (false, None);
    }
    if body.health <= 0 || body.player_state == crate::player::PlayerState::Dead {
        return (false, None);
    }

    let dropped = (mobj.flags & MF_DROPPED) != 0;
    let double_ammo = skill == 0 || skill == 4;

    // Keys in netgame stay on the map (`p_inter.c:421-467`).
    if netgame {
        let key_card = match mobj.doomednum {
            5 => Some((IT_BLUECARD, "Picked up a blue keycard.")),
            6 => Some((IT_YELLOWCARD, "Picked up a yellow keycard.")),
            13 => Some((IT_REDCARD, "Picked up a red keycard.")),
            40 => Some((IT_BLUESKULL, "Picked up a blue skull key.")),
            39 => Some((IT_YELLOWSKULL, "Picked up a yellow skull key.")),
            38 => Some((IT_REDSKULL, "Picked up a red skull key.")),
            _ => None,
        };
        if let Some((card, msg)) = key_card {
            if !body.cards[card] {
                body.bonuscount += 6;
                body.cards[card] = true;
                body.message = Some(msg);
            }
            return (false, None);
        }
    }

    // Weapons in `netgame && deathmatch != 2 && !dropped` stay on the map (`p_inter.c:176-196`).
    if netgame && deathmatch != 2 && !dropped {
        let weapon_pickup = match mobj.doomednum {
            2001 => Some((WP_SHOTGUN, "You got the shotgun!")),
            82 => Some((WP_SUPERSHOTGUN, "You got the super shotgun!")),
            2002 => Some((WP_CHAINGUN, "You got the chaingun!")),
            2003 => Some((WP_MISSILE, "You got the rocket launcher!")),
            2004 => Some((WP_PLASMA, "You got the plasma gun!")),
            2006 => Some((WP_BFG, "You got the BFG9000!  Oh, yes.")),
            2005 => Some((WP_CHAINSAW, "A chainsaw!  Find some meat!")),
            _ => None,
        };
        if let Some((wp, msg)) = weapon_pickup {
            if body.weapons.owned[wp] {
                return (false, None);
            }
            body.bonuscount += 6;
            body.weapons.owned[wp] = true;
            let clips = if deathmatch != 0 { 5 } else { 2 };
            let ammo_type = crate::weapons::WeaponState::weapon_ammo_type(wp);
            if ammo_type < 4 {
                let _ = body.weapons.give_ammo_scaled(ammo_type, clips, double_ammo);
            }
            body.weapons.pending_weapon = wp;
            body.message = Some(msg);
            return (false, Some(crate::sound::SfxId::Wpnup));
        }
    }

    touch_special_thing_with_skill_toucher(
        mobj,
        body,
        toucher_z,
        toucher_height,
        skill,
    )
}

/// Vanilla `P_TouchSpecialThing` (`p_inter.c:350-505`) with explicit `skill` (`0=baby..4=nightmare`)
/// for `sk_baby`/`sk_nightmare` double ammo and `MF_DROPPED` half-ammo rules.
pub fn touch_special_thing_with_skill(mobj: &Mobj, body: &mut PlayerBody, skill: u8) -> bool {
    touch_special_thing_with_skill_toucher(mobj, body, body.z, body.height, skill).0
}

fn touch_special_thing_with_skill_toucher(
    mobj: &Mobj,
    body: &mut PlayerBody,
    toucher_z: Fixed,
    toucher_height: Fixed,
    skill: u8,
) -> (bool, Option<crate::sound::SfxId>) {
    let delta = mobj.z - toucher_z;
    if delta > toucher_height || delta < Fixed(-8 * FRACUNIT) {
        return (false, None);
    }

    // Vanilla `P_TouchSpecialThing` (`p_inter.c:361-364`):
    // Dead thing touching (can happen with a sliding player corpse).
    if body.health <= 0 || body.player_state == crate::player::PlayerState::Dead {
        return (false, None);
    }

    let dropped = (mobj.flags & MF_DROPPED) != 0;
    let double_ammo = skill == 0 || skill == 4;

    let give_body = |h: &mut i32, num: i32| -> bool {
        if *h >= 100 {
            return false;
        }
        *h = (*h + num).min(100);
        true
    };
    let give_armor = |ap: &mut i32, at: &mut i32, new_type: i32| -> bool {
        let hits = new_type * 100;
        if *ap >= hits {
            return false;
        }
        *at = new_type;
        *ap = hits;
        true
    };

    let (picked, msg): (bool, Option<&'static str>) = match mobj.doomednum {
        // Keys
        5 => {
            body.cards[IT_BLUECARD] = true;
            (true, Some("Picked up a blue keycard."))
        }
        6 => {
            body.cards[IT_YELLOWCARD] = true;
            (true, Some("Picked up a yellow keycard."))
        }
        13 => {
            body.cards[IT_REDCARD] = true;
            (true, Some("Picked up a red keycard."))
        }
        40 => {
            body.cards[IT_BLUESKULL] = true;
            (true, Some("Picked up a blue skull key."))
        }
        39 => {
            body.cards[IT_YELLOWSKULL] = true;
            (true, Some("Picked up a yellow skull key."))
        }
        38 => {
            body.cards[IT_REDSKULL] = true;
            (true, Some("Picked up a red skull key."))
        }
        // Health & Armor (`p_inter.c`)
        2011 => (give_body(&mut body.health, 10), Some("Picked up a stimpack.")),
        2012 => {
            let ok = give_body(&mut body.health, 25);
            // Vanilla `p_inter.c:482`: checks `player->health < 25` AFTER `P_GiveBody(25)`
            let m = if body.health < 25 {
                "Picked up a medikit that you REALLY need!"
            } else {
                "Picked up a medikit."
            };
            (ok, Some(m))
        }
        2014 => {
            body.health = (body.health + 1).min(200);
            (true, Some("Picked up a health bonus."))
        }
        2015 => {
            body.armorpoints = (body.armorpoints + 1).min(200);
            if body.armortype == 0 {
                body.armortype = 1;
            }
            (true, Some("Picked up an armor bonus."))
        }
        2018 => (
            give_armor(&mut body.armorpoints, &mut body.armortype, 1),
            Some("Picked up the armor."),
        ),
        2019 => (
            give_armor(&mut body.armorpoints, &mut body.armortype, 2),
            Some("Picked up the MegaArmor!"),
        ),
        2013 => {
            body.health = (body.health + 100).min(200);
            (true, Some("Supercharge!"))
        }
        83 => {
            body.health = 200;
            body.armorpoints = 200;
            body.armortype = 2;
            (true, Some("MegaSphere!"))
        }
        // Ammo
        2007 => (
            body.weapons
                .give_ammo_scaled(AM_CLIP, if dropped { 0 } else { 1 }, double_ammo),
            Some("Picked up a clip."),
        ),
        2048 => (
            body.weapons.give_ammo_scaled(AM_CLIP, 5, double_ammo),
            Some("Picked up a box of bullets."),
        ),
        2010 => (
            body.weapons.give_ammo_scaled(AM_MISL, 1, double_ammo),
            Some("Picked up a rocket."),
        ),
        2046 => (
            body.weapons.give_ammo_scaled(AM_MISL, 5, double_ammo),
            Some("Picked up a box of rockets."),
        ),
        2047 => (
            body.weapons.give_ammo_scaled(AM_CELL, 1, double_ammo),
            Some("Picked up an energy cell."),
        ),
        17 => (
            body.weapons.give_ammo_scaled(AM_CELL, 5, double_ammo),
            Some("Picked up an energy cell pack."),
        ),
        2008 => (
            body.weapons.give_ammo_scaled(AM_SHELL, 1, double_ammo),
            Some("Picked up 4 shotgun shells."),
        ),
        2049 => (
            body.weapons.give_ammo_scaled(AM_SHELL, 5, double_ammo),
            Some("Picked up a box of shotgun shells."),
        ),
        8 => {
            if !body.weapons.backpack {
                for m in &mut body.weapons.max_ammo {
                    *m *= 2;
                }
                body.weapons.backpack = true;
            }
            for a in 0..4 {
                body.weapons.give_ammo_scaled(a, 1, double_ammo);
            }
            (true, Some("Picked up a backpack full of ammo!"))
        }
        // Powerups (`p_inter.c:302-322`, `doomdef.h`: INVULNTICS/INVISTICS/IRONTICS/INFRATICS)
        2022 => {
            body.invulnerability_tics = 30 * 35;
            (true, Some("Invulnerability!"))
        }
        2023 => {
            let _ = give_body(&mut body.health, 100);
            body.strength_tics = 1;
            if body.weapons.ready_weapon != WP_FIST {
                body.weapons.pending_weapon = WP_FIST;
            }
            (true, Some("Berserk!"))
        }
        2024 => {
            body.invisibility_tics = 60 * 35;
            (true, Some("Partial Invisibility"))
        }
        2025 => {
            body.ironfeet_tics = 60 * 35;
            (true, Some("Radiation Shielding Suit"))
        }
        2045 => {
            body.infrared_tics = 120 * 35;
            (true, Some("Light Amplification Visor"))
        }
        // Weapons
        2001 => (
            body.weapons.give_weapon_dropped(WP_SHOTGUN, dropped, double_ammo),
            Some("You got the shotgun!"),
        ),
        82 => (
            body.weapons.give_weapon_dropped(WP_SUPERSHOTGUN, dropped, double_ammo),
            Some("You got the super shotgun!"),
        ),
        2002 => (
            body.weapons.give_weapon_dropped(WP_CHAINGUN, dropped, double_ammo),
            Some("You got the chaingun!"),
        ),
        2003 => (
            body.weapons.give_weapon_dropped(WP_MISSILE, dropped, double_ammo),
            Some("You got the rocket launcher!"),
        ),
        2004 => (
            body.weapons.give_weapon_dropped(WP_PLASMA, dropped, double_ammo),
            Some("You got the plasma gun!"),
        ),
        2006 => (
            body.weapons.give_weapon_dropped(WP_BFG, dropped, double_ammo),
            Some("You got the BFG9000!  Oh, yes."),
        ),
        2005 => (
            body.weapons.give_weapon_dropped(WP_CHAINSAW, dropped, double_ammo),
            Some("A chainsaw!  Find some meat!"),
        ),
        // Computer area map (`2026`) and any other special pickup
        2026 => {
            if body.allmap_tics == 0 {
                body.allmap_tics = 1;
            }
            (true, Some("Computer Area Map"))
        }
        _ => (true, None),
    };

    if picked {
        if (mobj.flags & MF_COUNTITEM) != 0 {
            body.item_count += 1;
        }
        if let Some(m) = msg {
            body.message = Some(m);
        }
        let sfx = match mobj.doomednum {
            2001 | 82 | 2002 | 2003 | 2004 | 2005 | 2006 => crate::sound::SfxId::Wpnup,
            2013 | 83 | 2022 | 2023 | 2024 | 2025 | 2026 | 2045 => crate::sound::SfxId::Getpow,
            _ => crate::sound::SfxId::Itemup,
        };
        body.bonuscount += 6; // Vanilla `BONUSADD` (`p_inter.c:498`)
        return (true, Some(sfx));
    }
    (picked, None)
}