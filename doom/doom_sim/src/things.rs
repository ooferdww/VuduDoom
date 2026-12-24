use crate::fixed::{Fixed, FRACUNIT};
use crate::game_tables::GameTables;
pub use crate::info::{
    mobj_type_by_doomednum, MobjType, SpriteNum, StateNum, FF_FRAMEMASK, FF_FULLBRIGHT, MF_AMBUSH,
    MF_CORPSE, MF_COUNTITEM, MF_COUNTKILL, MF_DROPOFF, MF_DROPPED, MF_FLOAT, MF_INFLOAT,
    MF_JUSTATTACKED, MF_JUSTHIT, MF_MISSILE, MF_NOBLOCKMAP, MF_NOBLOOD, MF_NOCLIP, MF_NOGRAVITY,
    MF_NOSECTOR, MF_NOTDMATCH, MF_PICKUP, MF_SHADOW, MF_SHOOTABLE, MF_SKULLFLY, MF_SLIDE, MF_SOLID,
    MF_SPAWNCEILING, MF_SPECIAL, MF_TELEPORT,
};
use crate::player::{MessageKey, PlayerBody};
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
    /// Boom `mobj_t.friction` (fixed raw value; Vanilla `ORIG_FRICTION`).
    pub friction: Fixed,
    /// Boom `mobj_t.movefactor` (integer scale applied to player thrust).
    pub movefactor: i32,
    pub movedir: u8,
    pub movecount: i32,
    pub reactiontime: i32,
    pub threshold: i32,
    pub lastlook: u8,
    pub target: Option<TargetRef>,
    /// Boom `mobj_t.lastenemy` (`monsters_remember`): remembered previous
    /// target, restored by `P_LookForPlayers` when no player is visible.
    pub lastenemy: Option<TargetRef>,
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

/// Derive an animation cycle from the active state table, starting at `start`.
/// Used by the legacy animation path so DeH `Frame` edits are observed there too.
fn thing_anim_frames_from_state(
    tables: &GameTables,
    start: StateNum,
) -> Vec<(ThingAnimFrame, crate::info::Action)> {
    let mut frames = Vec::new();
    let mut state = start;
    for _ in 0..crate::info::NUMSTATES {
        if state == StateNum::S_NULL {
            break;
        }
        let Some(st) = tables.states.get(state as usize).copied() else {
            break;
        };
        frames.push((
            ThingAnimFrame {
                frame: (st.frame & FF_FRAMEMASK) as u8,
                tics: st.tics as i16,
                fullbright: (st.frame & FF_FULLBRIGHT) != 0,
            },
            st.action,
        ));
        if st.tics < 0 || st.nextstate == start || st.nextstate == StateNum::S_NULL {
            break;
        }
        state = st.nextstate;
    }
    frames
}

/// Advance a thing's sprite animation state by one tic (`P_MobjThinker` state stepping).
/// Returns `true` on the exact tic an exploding barrel enters its `A_Explode` state.
pub fn step_thing_anim(m: &mut Mobj, tables: &GameTables) -> bool {
    if m.anim_tics <= 0 {
        return false;
    }
    m.anim_tics -= 1;
    if m.anim_tics == 0 {
        if m.exploding {
            let start = tables.mobjinfo[m.mobj_type as usize].deathstate;
            let frames = thing_anim_frames_from_state(tables, start);
            let next = (m.anim_frame as usize) + 1;
            if next >= frames.len() {
                m.active = false;
                return false;
            }
            m.anim_frame = next as u8;
            m.anim_tics = frames[next].0.tics;
            return frames[next].1 == crate::info::Action::A_Explode;
        }
        let start = tables.mobjinfo[m.mobj_type as usize].spawnstate;
        let frames = thing_anim_frames_from_state(tables, start);
        if frames.len() > 1 {
            let next = ((m.anim_frame as usize) + 1) % frames.len();
            m.anim_frame = next as u8;
            m.anim_tics = frames[next].0.tics;
        }
    }
    false
}

/// Vanilla `mobjinfo[]` (`info.c`) lookup by `doomednum`.
pub fn lookup_doomednum_tables(doomednum: i16, tables: &GameTables) -> Option<ThingSpec> {
    let mt = tables.mobj_type_by_doomednum(doomednum)?;
    let info = tables.mobjinfo[mt as usize];
    Some(ThingSpec {
        radius: Fixed(info.radius),
        height: Fixed(info.height),
        flags: info.flags,
    })
}

/// Returns `true` if the Vanilla `mobjinfo[i].spawnstate` has `tics > 0` (`info.c`),
/// which causes `P_SpawnMapThing` (`p_mobj.c:788`) to call `P_Random()` to randomize initial tics.
pub fn has_animated_spawn_state_tables(doomednum: i16, tables: &GameTables) -> bool {
    let Some(mt) = tables.mobj_type_by_doomednum(doomednum) else {
        return false;
    };
    let st = tables.mobjinfo[mt as usize].spawnstate;
    tables.states[st as usize].tics > 0
}

pub fn lookup_doomednum(doomednum: i16) -> Option<ThingSpec> {
    let tables = GameTables::vanilla();
    lookup_doomednum_tables(doomednum, &tables)
}

pub fn has_animated_spawn_state(doomednum: i16) -> bool {
    let tables = GameTables::vanilla();
    has_animated_spawn_state_tables(doomednum, &tables)
}

/// Vanilla `P_TouchSpecialThing` (`p_inter.c`) — handles keys, health, armor, ammo, powerups, weapons.
/// Returns `true` if the item was picked up and should be removed from the map.
pub fn touch_special_thing(mobj: &Mobj, body: &mut PlayerBody) -> bool {
    let tables = GameTables::vanilla();
    touch_special_thing_with_skill_tables(mobj, body, &tables, 3)
}

/// Vanilla `P_TouchSpecialThing` (`p_inter.c:350-505`) with explicit `skill`, `netgame`, and `deathmatch`.
/// Returns `(picked_up, optional NUL-origin sound)` so the caller can emit the
/// sound at the exact point in the tic where the pickup happened.
pub fn touch_special_thing_net(
    mobj: &Mobj,
    body: &mut PlayerBody,
    tables: &GameTables,
    skill: u8,
    netgame: bool,
    deathmatch: u8,
) -> (bool, Option<crate::sound::SfxId>) {
    touch_special_thing_net_with_toucher(
        mobj,
        body,
        tables,
        body.z,
        body.height,
        body.mobj_health,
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
    tables: &GameTables,
    toucher_z: Fixed,
    toucher_height: Fixed,
    toucher_health: i32,
    skill: u8,
    netgame: bool,
    deathmatch: u8,
) -> (bool, Option<crate::sound::SfxId>) {
    let delta = mobj.z - toucher_z;
    if delta > toucher_height || delta < Fixed(-8 * FRACUNIT) {
        return (false, None);
    }
    // Vanilla `P_TouchSpecialThing` (`p_inter.c:363`): `toucher->health <= 0`.
    if toucher_health <= 0 {
        return (false, None);
    }

    let dropped = (mobj.flags & MF_DROPPED) != 0;
    let double_ammo = skill == 0 || skill == 4;

    // Keys in netgame stay on the map (`p_inter.c:421-467`). Dispatch by
    // `mobj_type` (Vanilla `P_TouchSpecialThing` switches on `mobj->type`), so
    // DeH `Thing ID #` changes to `doomednum` do not alter pickup behavior.
    if netgame {
        let key_card = match mobj.mobj_type {
            MobjType::MT_MISC4 => Some((IT_BLUECARD, MessageKey::BlueKeycard)),
            MobjType::MT_MISC6 => Some((IT_YELLOWCARD, MessageKey::YellowKeycard)),
            MobjType::MT_MISC5 => Some((IT_REDCARD, MessageKey::RedKeycard)),
            MobjType::MT_MISC9 => Some((IT_BLUESKULL, MessageKey::BlueSkullKey)),
            MobjType::MT_MISC7 => Some((IT_YELLOWSKULL, MessageKey::YellowSkullKey)),
            MobjType::MT_MISC8 => Some((IT_REDSKULL, MessageKey::RedSkullKey)),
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
        let weapon_pickup = match mobj.mobj_type {
            MobjType::MT_SHOTGUN => Some((WP_SHOTGUN, MessageKey::Shotgun)),
            MobjType::MT_SUPERSHOTGUN => Some((WP_SUPERSHOTGUN, MessageKey::SuperShotgun)),
            MobjType::MT_CHAINGUN => Some((WP_CHAINGUN, MessageKey::Chaingun)),
            MobjType::MT_MISC27 => Some((WP_MISSILE, MessageKey::RocketLauncher)),
            MobjType::MT_MISC28 => Some((WP_PLASMA, MessageKey::PlasmaGun)),
            MobjType::MT_MISC25 => Some((WP_BFG, MessageKey::Bfg9000)),
            MobjType::MT_MISC26 => Some((WP_CHAINSAW, MessageKey::Chainsaw)),
            _ => None,
        };
        if let Some((wp, msg)) = weapon_pickup {
            if body.weapons.owned[wp] {
                return (false, None);
            }
            body.bonuscount += 6;
            body.weapons.owned[wp] = true;
            let clips = if deathmatch != 0 { 5 } else { 2 };
            let ammo_type = body.weapons.ammo_type_for(wp);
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
        tables,
        toucher_z,
        toucher_height,
        toucher_health,
        skill,
    )
}

/// Vanilla `P_TouchSpecialThing` (`p_inter.c:350-505`) with explicit `skill` (`0=baby..4=nightmare`)
/// for `sk_baby`/`sk_nightmare` double ammo and `MF_DROPPED` half-ammo rules.
pub fn touch_special_thing_with_skill(mobj: &Mobj, body: &mut PlayerBody, skill: u8) -> bool {
    let tables = GameTables::vanilla();
    touch_special_thing_with_skill_tables(mobj, body, &tables, skill)
}

pub fn touch_special_thing_with_skill_tables(
    mobj: &Mobj,
    body: &mut PlayerBody,
    tables: &GameTables,
    skill: u8,
) -> bool {
    touch_special_thing_with_skill_toucher(
        mobj,
        body,
        tables,
        body.z,
        body.height,
        body.mobj_health,
        skill,
    )
    .0
}

pub(crate) fn touch_special_thing_with_skill_toucher(
    mobj: &Mobj,
    body: &mut PlayerBody,
    tables: &GameTables,
    toucher_z: Fixed,
    toucher_height: Fixed,
    toucher_health: i32,
    skill: u8,
) -> (bool, Option<crate::sound::SfxId>) {
    let delta = mobj.z - toucher_z;
    if delta > toucher_height || delta < Fixed(-8 * FRACUNIT) {
        return (false, None);
    }

    // Vanilla `P_TouchSpecialThing` (`p_inter.c:361-364`):
    // Dead thing touching (can happen with a sliding player corpse).
    if toucher_health <= 0 {
        return (false, None);
    }

    let dropped = (mobj.flags & MF_DROPPED) != 0;
    let double_ammo = skill == 0 || skill == 4;

    let max_health = tables.misc.max_health;
    let give_body = |h: &mut i32, num: i32| -> bool {
        if *h >= max_health {
            return false;
        }
        *h = (*h + num).min(max_health);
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

    let (picked, msg): (bool, Option<MessageKey>) = match mobj.mobj_type {
        // Keys
        MobjType::MT_MISC4 => {
            body.cards[IT_BLUECARD] = true;
            (true, Some(MessageKey::BlueKeycard))
        }
        MobjType::MT_MISC6 => {
            body.cards[IT_YELLOWCARD] = true;
            (true, Some(MessageKey::YellowKeycard))
        }
        MobjType::MT_MISC5 => {
            body.cards[IT_REDCARD] = true;
            (true, Some(MessageKey::RedKeycard))
        }
        MobjType::MT_MISC9 => {
            body.cards[IT_BLUESKULL] = true;
            (true, Some(MessageKey::BlueSkullKey))
        }
        MobjType::MT_MISC7 => {
            body.cards[IT_YELLOWSKULL] = true;
            (true, Some(MessageKey::YellowSkullKey))
        }
        MobjType::MT_MISC8 => {
            body.cards[IT_REDSKULL] = true;
            (true, Some(MessageKey::RedSkullKey))
        }
        // Health & Armor (`p_inter.c`)
        MobjType::MT_MISC10 => {
            let ok = give_body(&mut body.health, 10);
            if ok {
                body.mobj_health = body.health;
            }
            (ok, Some(MessageKey::Stimpack))
        }
        MobjType::MT_MISC11 => {
            let ok = give_body(&mut body.health, 25);
            if ok {
                body.mobj_health = body.health;
            }
            // Vanilla `p_inter.c:482`: checks `player->health < 25` AFTER `P_GiveBody(25)`
            let m = if body.health < 25 {
                MessageKey::MedikitNeed
            } else {
                MessageKey::Medikit
            };
            (ok, Some(m))
        }
        MobjType::MT_MISC2 => {
            body.health = (body.health + 1).min(tables.misc.max_health_bonus);
            body.mobj_health = body.health;
            (true, Some(MessageKey::HealthBonus))
        }
        MobjType::MT_MISC3 => {
            body.armorpoints = (body.armorpoints + 1).min(tables.misc.max_armor);
            if body.armortype == 0 {
                body.armortype = tables.misc.green_armor_class;
            }
            (true, Some(MessageKey::ArmorBonus))
        }
        MobjType::MT_MISC0 => (
            give_armor(
                &mut body.armorpoints,
                &mut body.armortype,
                tables.misc.green_armor_class,
            ),
            Some(MessageKey::Armor),
        ),
        MobjType::MT_MISC1 => (
            give_armor(
                &mut body.armorpoints,
                &mut body.armortype,
                tables.misc.blue_armor_class,
            ),
            Some(MessageKey::MegaArmor),
        ),
        MobjType::MT_MISC12 => {
            body.health = (body.health + tables.misc.soul_health).min(tables.misc.max_soul);
            body.mobj_health = body.health;
            (true, Some(MessageKey::Supercharge))
        }
        MobjType::MT_MEGA => {
            body.health = tables.misc.mega_health;
            body.mobj_health = body.health;
            let _ = give_armor(
                &mut body.armorpoints,
                &mut body.armortype,
                tables.misc.blue_armor_class,
            );
            (true, Some(MessageKey::MegaSphere))
        }
        // Ammo
        MobjType::MT_CLIP => (
            body.weapons
                .give_ammo_scaled(AM_CLIP, if dropped { 0 } else { 1 }, double_ammo),
            Some(MessageKey::Clip),
        ),
        MobjType::MT_MISC17 => (
            body.weapons.give_ammo_scaled(AM_CLIP, 5, double_ammo),
            Some(MessageKey::BulletBox),
        ),
        MobjType::MT_MISC18 => (
            body.weapons.give_ammo_scaled(AM_MISL, 1, double_ammo),
            Some(MessageKey::Rocket),
        ),
        MobjType::MT_MISC19 => (
            body.weapons.give_ammo_scaled(AM_MISL, 5, double_ammo),
            Some(MessageKey::RocketBox),
        ),
        MobjType::MT_MISC20 => (
            body.weapons.give_ammo_scaled(AM_CELL, 1, double_ammo),
            Some(MessageKey::EnergyCell),
        ),
        MobjType::MT_MISC21 => (
            body.weapons.give_ammo_scaled(AM_CELL, 5, double_ammo),
            Some(MessageKey::EnergyCellPack),
        ),
        MobjType::MT_MISC22 => (
            body.weapons.give_ammo_scaled(AM_SHELL, 1, double_ammo),
            Some(MessageKey::ShotgunShells),
        ),
        MobjType::MT_MISC23 => (
            body.weapons.give_ammo_scaled(AM_SHELL, 5, double_ammo),
            Some(MessageKey::ShotgunShellBox),
        ),
        MobjType::MT_MISC24 => {
            if !body.weapons.backpack {
                for m in &mut body.weapons.max_ammo {
                    *m *= 2;
                }
                body.weapons.backpack = true;
            }
            for a in 0..4 {
                body.weapons.give_ammo_scaled(a, 1, double_ammo);
            }
            (true, Some(MessageKey::Backpack))
        }
        // Powerups (`p_inter.c:302-322`, `doomdef.h`: INVULNTICS/INVISTICS/IRONTICS/INFRATICS)
        MobjType::MT_INV => {
            if body.invulnerability_tics >= 0 {
                body.invulnerability_tics = 30 * 35;
            }
            (true, Some(MessageKey::Invulnerability))
        }
        MobjType::MT_MISC13 => {
            let ok = give_body(&mut body.health, 100);
            if ok {
                body.mobj_health = body.health;
            }
            if body.strength_tics >= 0 {
                body.strength_tics = 1;
            }
            if body.weapons.ready_weapon != WP_FIST {
                body.weapons.pending_weapon = WP_FIST;
            }
            (true, Some(MessageKey::Berserk))
        }
        MobjType::MT_INS => {
            if body.invisibility_tics >= 0 {
                body.invisibility_tics = 60 * 35;
            }
            (true, Some(MessageKey::Invisibility))
        }
        MobjType::MT_MISC14 => {
            if body.ironfeet_tics >= 0 {
                body.ironfeet_tics = 60 * 35;
            }
            (true, Some(MessageKey::RadiationSuit))
        }
        MobjType::MT_MISC16 => {
            if body.infrared_tics >= 0 {
                body.infrared_tics = 120 * 35;
            }
            (true, Some(MessageKey::LightAmpVisor))
        }
        // Weapons
        MobjType::MT_SHOTGUN => (
            body.weapons.give_weapon_dropped(WP_SHOTGUN, dropped, double_ammo),
            Some(MessageKey::Shotgun),
        ),
        MobjType::MT_SUPERSHOTGUN => (
            body.weapons.give_weapon_dropped(WP_SUPERSHOTGUN, dropped, double_ammo),
            Some(MessageKey::SuperShotgun),
        ),
        MobjType::MT_CHAINGUN => (
            body.weapons.give_weapon_dropped(WP_CHAINGUN, dropped, double_ammo),
            Some(MessageKey::Chaingun),
        ),
        MobjType::MT_MISC27 => (
            body.weapons.give_weapon_dropped(WP_MISSILE, dropped, double_ammo),
            Some(MessageKey::RocketLauncher),
        ),
        MobjType::MT_MISC28 => (
            body.weapons.give_weapon_dropped(WP_PLASMA, dropped, double_ammo),
            Some(MessageKey::PlasmaGun),
        ),
        MobjType::MT_MISC25 => (
            body.weapons.give_weapon_dropped(WP_BFG, dropped, double_ammo),
            Some(MessageKey::Bfg9000),
        ),
        MobjType::MT_MISC26 => (
            body.weapons.give_weapon_dropped(WP_CHAINSAW, dropped, double_ammo),
            Some(MessageKey::Chainsaw),
        ),
        // Computer area map (`2026`) and any other special pickup
        MobjType::MT_MISC15 => {
            if body.allmap_tics == 0 {
                body.allmap_tics = 1;
            }
            (true, Some(MessageKey::ComputerMap))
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
        let sfx = match mobj.mobj_type {
            MobjType::MT_SHOTGUN
            | MobjType::MT_SUPERSHOTGUN
            | MobjType::MT_CHAINGUN
            | MobjType::MT_MISC27
            | MobjType::MT_MISC28
            | MobjType::MT_MISC25
            | MobjType::MT_MISC26 => crate::sound::SfxId::Wpnup,
            MobjType::MT_MISC12
            | MobjType::MT_MEGA
            | MobjType::MT_INV
            | MobjType::MT_MISC13
            | MobjType::MT_INS
            | MobjType::MT_MISC14
            | MobjType::MT_MISC15
            | MobjType::MT_MISC16 => crate::sound::SfxId::Getpow,
            _ => crate::sound::SfxId::Itemup,
        };
        body.bonuscount += 6; // Vanilla `BONUSADD` (`p_inter.c:498`)
        return (true, Some(sfx));
    }
    (picked, None)
}