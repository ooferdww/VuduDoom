//! Enemy AI, sound propagation, and monster action functions (`doom_og/p_enemy.c`).

use doom_wad::map::{ML_SOUNDBLOCK, ML_TWOSIDED};

use crate::boom::PrClass;
use crate::collision::{
    aim_line_attack_from, check_position_mobj, line_attack_from, spawn_puff, try_move_mobj,
    MELEERANGE, MISSILERANGE,
};
use crate::compat::CompatFlags;
use crate::doors::{ev_do_door_by_tag, DoorType};
use crate::fixed::{Fixed, FRACUNIT};
use crate::info::{MobjType, StateNum};
use crate::inter::{damage_mobj, radius_attack};
use crate::level::{approx_distance, Level, MAPBLOCKSHIFT};
use crate::mobj::{remove_mobj, set_mobj_state, spawn_mobj};
use crate::player::PlayerBody;
use crate::rng::DoomRng;
use crate::sight::check_sight_refs;
use crate::sound::{SfxId, SoundOrigin};
use crate::intermission::ExitKind;
use crate::specials::{ev_do_floor_by_tag, FloorType};
use crate::tables::{fine_cosine, fine_sine, point_to_angle2, ANG180, ANG270, ANG90};
use crate::things::{
    TargetRef, MF_AMBUSH, MF_CORPSE, MF_FLOAT, MF_INFLOAT, MF_JUSTATTACKED, MF_JUSTHIT, MF_SHADOW,
    MF_SHOOTABLE, MF_SKULLFLY, MF_SOLID,
};
use crate::weapons::spawn_missile;

// Vanilla `dirtype_t` (`doom_og/p_enemy.c:48-61`)
pub const DI_EAST: u8 = 0;
pub const DI_NORTHEAST: u8 = 1;
pub const DI_NORTH: u8 = 2;
pub const DI_NORTHWEST: u8 = 3;
pub const DI_WEST: u8 = 4;
pub const DI_SOUTHWEST: u8 = 5;
pub const DI_SOUTH: u8 = 6;
pub const DI_SOUTHEAST: u8 = 7;
pub const DI_NODIR: u8 = 8;

const OPPOSITE: [u8; 9] = [
    DI_WEST,
    DI_SOUTHWEST,
    DI_SOUTH,
    DI_SOUTHEAST,
    DI_EAST,
    DI_NORTHEAST,
    DI_NORTH,
    DI_NORTHWEST,
    DI_NODIR,
];

const DIAGS: [u8; 4] = [DI_NORTHWEST, DI_NORTHEAST, DI_SOUTHWEST, DI_SOUTHEAST];

const XSPEED: [i32; 8] = [
    FRACUNIT, 47000, 0, -47000, -FRACUNIT, -47000, 0, 47000,
];
const YSPEED: [i32; 8] = [
    0, 47000, FRACUNIT, 47000, 0, -47000, -FRACUNIT, -47000,
];

const FLOATSPEED: i32 = FRACUNIT * 4;
const SKULLSPEED: i32 = 20 * FRACUNIT;
const FATSPREAD: u32 = ANG90 / 8;
const TRACEANGLE: u32 = 0x0c00_0000;
const MAXRADIUS: i32 = 32 * FRACUNIT;

// ---------------------------------------------------------------------------
// Helpers for reading target properties across Player / Mobj
// ---------------------------------------------------------------------------

#[inline]
fn target_pos(level: &Level, body: &PlayerBody, t: TargetRef) -> (Fixed, Fixed, Fixed) {
    match t {
        TargetRef::Player(pi) => (crate::player::pbody(level, body, pi).x, crate::player::pbody(level, body, pi).y, crate::player::pbody(level, body, pi).z),
        TargetRef::Mobj(i) => {
            let mo = &level.things[i];
            (mo.x, mo.y, mo.z)
        }
    }
}

#[inline]
fn target_radius(level: &Level, body: &PlayerBody, t: TargetRef) -> Fixed {
    match t {
        TargetRef::Player(pi) => crate::player::pbody(level, body, pi).radius,
        TargetRef::Mobj(i) => Fixed(level.tables.mobjinfo[level.things[i].mobj_type as usize].radius),
    }
}

#[inline]
fn target_height(level: &Level, body: &PlayerBody, t: TargetRef) -> Fixed {
    match t {
        TargetRef::Player(pi) => crate::player::pbody(level, body, pi).height,
        TargetRef::Mobj(i) => level.things[i].height,
    }
}

#[inline]
fn target_health(level: &Level, body: &PlayerBody, t: TargetRef) -> i32 {
    match t {
        // Vanilla checks `actor->target->health` (player->mo->health).
        TargetRef::Player(pi) => crate::player::pbody(level, body, pi).mobj_health,
        TargetRef::Mobj(i) => level.things[i].health,
    }
}

#[inline]
fn target_is_shootable(level: &Level, body: &PlayerBody, t: TargetRef) -> bool {
    match t {
        // Vanilla `A_Chase`/`A_Look` test `target->flags & MF_SHOOTABLE`.
        // Player mobj health can be restored by a voodoo-doll health pickup
        // after death without restoring the cleared flag.
        TargetRef::Player(pi) => crate::player::pbody(level, body, pi).mobj_shootable,
        TargetRef::Mobj(i) => {
            i < level.things.len()
                && level.things[i].active
                && (level.things[i].flags & MF_SHOOTABLE) != 0
        }
    }
}

#[inline]
fn target_has_shadow(level: &Level, body: &PlayerBody, t: TargetRef) -> bool {
    match t {
        TargetRef::Player(pi) => crate::player::pbody(level, body, pi).invisibility_tics != 0,
        TargetRef::Mobj(i) => (level.things[i].flags & MF_SHADOW) != 0,
    }
}

#[inline]
fn target_angle(level: &Level, body: &PlayerBody, t: TargetRef) -> u32 {
    match t {
        TargetRef::Player(pi) => crate::player::pbody(level, body, pi).angle,
        TargetRef::Mobj(i) => level.things[i].angle,
    }
}

#[inline]
fn emit_mobj_sound(level: &mut Level, idx: usize, sfx: SfxId) {
    level.emit_mobj_sound(idx, sfx);
}

// ---------------------------------------------------------------------------
// Sound Propagation (`P_RecursiveSound` / `P_NoiseAlert`)
// ---------------------------------------------------------------------------

/// Vanilla `P_RecursiveSound` (`doom_og/p_enemy.c:105-149`).
/// Recursively floods adjacent sectors across open two-sided lines; `ML_SOUNDBLOCK`
/// lines require two consecutive sound-blocking lines to stop propagation.
fn recursive_sound(
    level: &mut Level,
    sec_idx: usize,
    soundblocks: i32,
    soundtarget: TargetRef,
) {
    let Some(sec) = level.sectors.get_mut(sec_idx) else {
        return;
    };

    if sec.validcount == level.valid_count && sec.soundtraversed <= soundblocks + 1 {
        return;
    }

    sec.validcount = level.valid_count;
    sec.soundtraversed = soundblocks + 1;
    sec.soundtarget = Some(soundtarget);

    let line_count = sec.lines.len();
    for i in 0..line_count {
        let line_idx = level.sectors[sec_idx].lines[i];
        let Some(line) = level.lines.get(line_idx) else {
            continue;
        };
        if (line.flags & ML_TWOSIDED) == 0 {
            continue;
        }
        let (Some(front_idx), Some(back_idx)) = (line.front_sector, line.back_sector) else {
            continue;
        };
        let (Some(front), Some(back)) = (
            level.sectors.get(front_idx),
            level.sectors.get(back_idx),
        ) else {
            continue;
        };

        let opentop = front.ceiling_height.min(back.ceiling_height);
        let openbottom = front.floor_height.max(back.floor_height);
        if opentop <= openbottom {
            continue;
        }

        let other = if front_idx == sec_idx {
            back_idx
        } else {
            front_idx
        };

        if (line.flags & ML_SOUNDBLOCK) != 0 {
            if soundblocks == 0 {
                recursive_sound(level, other, 1, soundtarget);
            }
        } else {
            recursive_sound(level, other, soundblocks, soundtarget);
        }
    }
}

/// Vanilla `P_NoiseAlert` (`doom_og/p_enemy.c:159-166`).
pub fn noise_alert(level: &mut Level, target: TargetRef, emitter_sector: usize) {
    level.valid_count = level.valid_count.wrapping_add(1);
    recursive_sound(level, emitter_sector, 0, target);
}

// ---------------------------------------------------------------------------
// Core AI: Range Checks, Movement, Pathfinding, Player Search
// ---------------------------------------------------------------------------

/// Vanilla `P_CheckMeleeRange` (`doom_og/p_enemy.c:174-192`).
pub fn check_melee_range(level: &mut Level, body: &PlayerBody, actor_idx: usize) -> bool {
    let Some(target) = level.things[actor_idx].target else {
        return false;
    };
    let (ax, ay) = (level.things[actor_idx].x, level.things[actor_idx].y);
    let (tx, ty, _) = target_pos(level, body, target);
    let dist = approx_distance(tx - ax, ty - ay);
    let tr = target_radius(level, body, target);

    if dist.0 >= MELEERANGE - 20 * FRACUNIT + tr.0 {
        return false;
    }

    check_sight_refs(level, body, TargetRef::Mobj(actor_idx), target)
}

/// Vanilla `P_CheckMissileRange` (`doom_og/p_enemy.c:197-256`).
pub fn check_missile_range(
    level: &mut Level,
    body: &PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) -> bool {
    let Some(target) = level.things[actor_idx].target else {
        return false;
    };

    if !check_sight_refs(level, body, TargetRef::Mobj(actor_idx), target) {
        return false;
    }

    if (level.things[actor_idx].flags & MF_JUSTHIT) != 0 {
        // The target just hit the enemy, so fight back immediately (skips P_Random!)
        level.things[actor_idx].flags &= !MF_JUSTHIT;
        return true;
    }

    if level.things[actor_idx].reactiontime != 0 {
        return false;
    }

    let (ax, ay, mobj_type) = {
        let mo = &level.things[actor_idx];
        (mo.x, mo.y, mo.mobj_type)
    };
    let (tx, ty, _) = target_pos(level, body, target);
    let mut dist = approx_distance(ax - tx, ay - ty).0 - 64 * FRACUNIT;

    if level.tables.mobjinfo[mobj_type as usize].meleestate == StateNum::S_NULL {
        dist -= 128 * FRACUNIT;
    }

    dist >>= 16;

    if mobj_type == MobjType::MT_VILE && dist > 14 * 64 {
        return false;
    }

    if mobj_type == MobjType::MT_UNDEAD {
        if dist < 196 {
            return false;
        }
        dist >>= 1;
    }

    if matches!(
        mobj_type,
        MobjType::MT_CYBORG | MobjType::MT_SPIDER | MobjType::MT_SKULL
    ) {
        dist >>= 1;
    }

    if dist > 200 {
        dist = 200;
    }

    if mobj_type == MobjType::MT_CYBORG && dist > 160 {
        dist = 160;
    }

    if (level.p_random(rng, PrClass::PrMissrange) as i32) < dist {
        return false;
    }

    true
}

/// Vanilla `P_Move` (`doom_og/p_enemy.c:272-335`).
pub fn p_move(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) -> bool {
    let (movedir, x, y, speed) = {
        let mo = &level.things[actor_idx];
        (
            mo.movedir,
            mo.x,
            mo.y,
            level.tables.mobjinfo[mo.mobj_type as usize].speed,
        )
    };

    if movedir == DI_NODIR || movedir >= 8 {
        return false;
    }

    let tryx = Fixed(x.0.wrapping_add(speed.wrapping_mul(XSPEED[movedir as usize])));
    let tryy = Fixed(y.0.wrapping_add(speed.wrapping_mul(YSPEED[movedir as usize])));

    let res = try_move_mobj(level, body, actor_idx, tryx, tryy, false, rng);
    if !res.moved {
        let flags = level.things[actor_idx].flags;
        // Vanilla global `floatok` (`doom_og/p_map.c:55`; `P_Move` tests it at
        // `doom_og/p_enemy.c:298`) can be clobbered by a nested `P_TryMove`.
        let floatok = level.floatok;
        if (flags & MF_FLOAT) != 0 && floatok {
            // Vanilla `P_Move` (`doom_og/p_enemy.c:298-304`) tests the global
            // `tmfloorz` left by `P_TryMove`/`P_CheckPosition`, not the actor's
            // old `floorz` (and a nested `P_TryMove` during `PIT_CheckThing`,
            // e.g. lost-soul impact -> `A_Look` -> `A_Chase`, can leave both
            // `floatok` and `tmfloorz` from the nested check).
            if level.things[actor_idx].z < level.tmfloorz {
                level.things[actor_idx].z = Fixed(level.things[actor_idx].z.0 + FLOATSPEED);
            } else {
                level.things[actor_idx].z = Fixed(level.things[actor_idx].z.0 - FLOATSPEED);
            }
            level.things[actor_idx].flags |= MF_INFLOAT;
            return true;
        }

        if res.spechit.is_empty() {
            return false;
        }

        level.things[actor_idx].movedir = DI_NODIR;
        let mut good = false;
        // Boom `P_Move` (`P_ENEMY.C:268-271`) loops `while (numspechit--)`.
        // `P_TeleportMove` (`P_MAP.C`) resets global `numspechit = 0` at entry,
        // so a teleport special truncates the remaining blocked lines even when
        // the destination is blocked. Mirror that with `level.spechit_reset`.
        level.spechit_reset = false;
        // Phase 6 expands monster `P_UseSpecialLine`; for now handle standard monster-usable door (special 1).
        for &line_idx in res.spechit.iter().rev() {
            let special = level.lines[line_idx].special;
            let flags = level.lines[line_idx].flags;
            let _ = (special, flags);
            if crate::doors::use_special_line_mobj(level, body, actor_idx, line_idx, rng) {
                good = true;
            }
            if level.spechit_reset {
                break;
            }
        }
        if level.compat.contains(CompatFlags::BOOM_AI) {
            // Boom `P_Move` (`P_ENEMY.C:271`): after opening a special line,
            // 3/4 of the time retry a different direction unless compatibility.
            return good
                && (level.boom.compatibility
                    || (level.p_random(rng, PrClass::PrTrywalk) & 3) != 0);
        }
        return good;
    } else {
        level.things[actor_idx].flags &= !MF_INFLOAT;
    }

    if (level.things[actor_idx].flags & MF_FLOAT) == 0 {
        level.things[actor_idx].z = level.things[actor_idx].floorz;
    }
    true
}

/// Vanilla `P_TryWalk` (`doom_og/p_enemy.c:349-358`).
pub fn try_walk(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) -> bool {
    if !p_move(level, body, actor_idx, rng) {
        return false;
    }
    level.things[actor_idx].movecount =
        (level.p_random(rng, PrClass::PrTrywalk) & 15) as i32;
    true
}

/// Vanilla `P_NewChaseDir` (`doom_og/p_enemy.c:363-489`).
pub fn new_chase_dir(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    let Some(target) = level.things[actor_idx].target else {
        return;
    };

    let olddir = level.things[actor_idx].movedir.min(DI_NODIR);
    let turnaround = OPPOSITE[olddir as usize];

    let (ax, ay) = (level.things[actor_idx].x, level.things[actor_idx].y);
    let (tx, ty, _) = target_pos(level, body, target);
    let deltax = tx.0 - ax.0;
    let deltay = ty.0 - ay.0;

    let mut d = [DI_NODIR; 3];
    if deltax > 10 * FRACUNIT {
        d[1] = DI_EAST;
    } else if deltax < -10 * FRACUNIT {
        d[1] = DI_WEST;
    } else {
        d[1] = DI_NODIR;
    }

    if deltay < -10 * FRACUNIT {
        d[2] = DI_SOUTH;
    } else if deltay > 10 * FRACUNIT {
        d[2] = DI_NORTH;
    } else {
        d[2] = DI_NODIR;
    }

    // Try direct diagonal route
    if d[1] != DI_NODIR && d[2] != DI_NODIR {
        let diag_idx = ((if deltay < 0 { 1 } else { 0 }) << 1) + (if deltax > 0 { 1 } else { 0 });
        level.things[actor_idx].movedir = DIAGS[diag_idx];
        if level.things[actor_idx].movedir != turnaround && try_walk(level, body, actor_idx, rng) {
            return;
        }
    }

    // Try other directions (P_Random() > 200 is ALWAYS evaluated first!)
    if level.p_random(rng, PrClass::PrNewchase) > 200
        || deltay.wrapping_abs() > deltax.wrapping_abs()
    {
        d.swap(1, 2);
    }

    if d[1] == turnaround {
        d[1] = DI_NODIR;
    }
    if d[2] == turnaround {
        d[2] = DI_NODIR;
    }

    if d[1] != DI_NODIR {
        level.things[actor_idx].movedir = d[1];
        if try_walk(level, body, actor_idx, rng) {
            return;
        }
    }

    if d[2] != DI_NODIR {
        level.things[actor_idx].movedir = d[2];
        if try_walk(level, body, actor_idx, rng) {
            return;
        }
    }

    if olddir != DI_NODIR {
        level.things[actor_idx].movedir = olddir;
        if try_walk(level, body, actor_idx, rng) {
            return;
        }
    }

    // Randomly determine direction of search
    if (level.p_random(rng, PrClass::PrNewchasedir) & 1) != 0 {
        for tdir in DI_EAST..=DI_SOUTHEAST {
            if tdir != turnaround {
                level.things[actor_idx].movedir = tdir;
                if try_walk(level, body, actor_idx, rng) {
                    return;
                }
            }
        }
    } else {
        for tdir in (DI_EAST..=DI_SOUTHEAST).rev() {
            if tdir != turnaround {
                level.things[actor_idx].movedir = tdir;
                if try_walk(level, body, actor_idx, rng) {
                    return;
                }
            }
        }
    }

    if turnaround != DI_NODIR {
        level.things[actor_idx].movedir = turnaround;
        if try_walk(level, body, actor_idx, rng) {
            return;
        }
    }

    level.things[actor_idx].movedir = DI_NODIR;
}

/// Vanilla `P_LookForPlayers` (`doom_og/p_enemy.c:499-558`).
/// Single-player (`playeringame[0] = true`, `1..3 = false`): preserves exact `lastlook` rotation.
pub fn look_for_players(
    level: &mut Level,
    body: &PlayerBody,
    actor_idx: usize,
    allaround: bool,
) -> bool {
    let smartypants = level.compat.contains(CompatFlags::BOOM_AI)
        && level.boom.options.monsters_remember;
    let stop = level.things[actor_idx].lastlook.wrapping_sub(1) & 3;
    let look_limit = if smartypants {
        crate::player::MAXPLAYERS
    } else {
        2
    };
    let mut c = 0;

    loop {
        let ll = level.things[actor_idx].lastlook;
        if (ll as usize) < crate::player::MAXPLAYERS && level.playeringame[ll as usize] {
            let pi = ll as usize;
            let prev_c = c;
            c += 1;
            if prev_c == look_limit || ll == stop {
                break;
            }
            let pb = *crate::player::pbody(level, body, pi);

            let sighted =
                check_sight_refs(level, body, TargetRef::Mobj(actor_idx), TargetRef::Player(pi));

            if pb.health > 0 && sighted {
                let mut can_see = true;
                if !allaround {
                    let mo = &level.things[actor_idx];
                    let an = point_to_angle2(mo.x, mo.y, pb.x, pb.y).wrapping_sub(mo.angle);
                    if an > ANG90 && an < ANG270 {
                        let dist = approx_distance(pb.x - mo.x, pb.y - mo.y);
                        if dist > Fixed(MELEERANGE) {
                            can_see = false;
                        }
                    }
                }
                if can_see {
                    level.things[actor_idx].target = Some(TargetRef::Player(pi));
                    return true;
                }
            }
        }
        level.things[actor_idx].lastlook = (ll + 1) & 3;
    }

    // Boom `P_LookForPlayers` (`P_ENEMY.C:469-475`): if no player is visible
    // and `monsters_remember` is enabled, fall back to the last known enemy.
    if smartypants {
        if let Some(le) = level.things[actor_idx].lastenemy {
            let health = match le {
                TargetRef::Player(pi) => crate::player::pbody(level, body, pi).mobj_health,
                TargetRef::Mobj(li) => {
                    level.things.get(li).map(|mo| mo.health).unwrap_or(0)
                }
            };
            if health > 0 {
                level.things[actor_idx].target = Some(le);
                level.things[actor_idx].lastenemy = None;
                return true;
            }
        }
    }
    false
}

// ---------------------------------------------------------------------------
// Core Action Routines: A_Look, A_Chase, A_FaceTarget
// ---------------------------------------------------------------------------

/// Vanilla `A_Look` (`doom_og/p_enemy.c:604-664`).
pub fn a_look(level: &mut Level, body: &mut PlayerBody, actor_idx: usize, rng: &mut DoomRng) {
    level.things[actor_idx].threshold = 0;

    let sec_idx = level
        .subsectors
        .get(level.things[actor_idx].subsector)
        .map(|ss| ss.sector)
        .unwrap_or(0);
    let soundtarget = level.sectors.get(sec_idx).and_then(|s| s.soundtarget);

    let mut see_you = false;
    if let Some(targ) = soundtarget {
        if target_is_shootable(level, body, targ) {
            level.things[actor_idx].target = Some(targ);
            if (level.things[actor_idx].flags & MF_AMBUSH) != 0 {
                if check_sight_refs(level, body, TargetRef::Mobj(actor_idx), targ) {
                    see_you = true;
                }
            } else {
                see_you = true;
            }
        }
    }

    if !see_you && !look_for_players(level, body, actor_idx, false) {
        return;
    }

    let mobj_type = level.things[actor_idx].mobj_type;
    let info = level.tables.mobjinfo[mobj_type as usize];
    if info.seesound != SfxId::None {
        let sound = match info.seesound {
            SfxId::Posit1 | SfxId::Posit2 | SfxId::Posit3 => {
                match level.p_random(rng, PrClass::PrSee) % 3 {
                    0 => SfxId::Posit1,
                    1 => SfxId::Posit2,
                    _ => SfxId::Posit3,
                }
            }
            SfxId::Bgsit1 | SfxId::Bgsit2 => match level.p_random(rng, PrClass::PrSee) % 2 {
                0 => SfxId::Bgsit1,
                _ => SfxId::Bgsit2,
            },
            s => s,
        };

        if matches!(mobj_type, MobjType::MT_SPIDER | MobjType::MT_CYBORG) {
            level.emit_sound(sound, SoundOrigin::Global);
        } else {
            emit_mobj_sound(level, actor_idx, sound);
        }
    }

    set_mobj_state(level, body, actor_idx, info.seestate, rng);
}

/// Vanilla `A_Chase` (`doom_og/p_enemy.c:672-776`).
pub fn a_chase(level: &mut Level, body: &mut PlayerBody, actor_idx: usize, rng: &mut DoomRng) {
    if level.things[actor_idx].reactiontime != 0 {
        level.things[actor_idx].reactiontime -= 1;
    }

    if level.things[actor_idx].threshold != 0 {
        let dead_or_none = match level.things[actor_idx].target {
            None => true,
            Some(t) => target_health(level, body, t) <= 0,
        };
        if dead_or_none {
            level.things[actor_idx].threshold = 0;
        } else {
            level.things[actor_idx].threshold -= 1;
        }
    }

    // Turn towards movement direction if not there yet
    let movedir = level.things[actor_idx].movedir;
    if movedir < 8 {
        level.things[actor_idx].angle &= 7u32 << 29;
        let delta = level.things[actor_idx]
            .angle
            .wrapping_sub((movedir as u32) << 29) as i32;
        if delta > 0 {
            level.things[actor_idx].angle =
                level.things[actor_idx].angle.wrapping_sub(ANG90 / 2);
        } else if delta < 0 {
            level.things[actor_idx].angle =
                level.things[actor_idx].angle.wrapping_add(ANG90 / 2);
        }
    }

    let valid_target = level.things[actor_idx]
        .target
        .is_some_and(|t| target_is_shootable(level, body, t));
    let info = level.tables.mobjinfo[level.things[actor_idx].mobj_type as usize];

    if !valid_target {
        if look_for_players(level, body, actor_idx, true) {
            return;
        }
        set_mobj_state(level, body, actor_idx, info.spawnstate, rng);
        return;
    }

    // Do not attack twice in a row
    if (level.things[actor_idx].flags & MF_JUSTATTACKED) != 0 {
        level.things[actor_idx].flags &= !MF_JUSTATTACKED;
        if level.skill != 4 && !level.fastparm {
            new_chase_dir(level, body, actor_idx, rng);
        }
        return;
    }

    // Check for melee attack
    if info.meleestate != StateNum::S_NULL && check_melee_range(level, body, actor_idx) {
        if info.attacksound != SfxId::None {
            emit_mobj_sound(level, actor_idx, info.attacksound);
        }
        set_mobj_state(level, body, actor_idx, info.meleestate, rng);
        return;
    }

    // Check for missile attack
    if info.missilestate != StateNum::S_NULL {
        let can_missile = if level.skill < 4 && !level.fastparm && level.things[actor_idx].movecount != 0 {
            false
        } else {
            check_missile_range(level, body, actor_idx, rng)
        };
        if can_missile {
            set_mobj_state(level, body, actor_idx, info.missilestate, rng);
            level.things[actor_idx].flags |= MF_JUSTATTACKED;
            return;
        }
    }

    // Vanilla `A_Chase` (`p_enemy.c:755-761`): in netgame, if we lost sight of target
    // and threshold == 0, try to acquire another player before moving.
    if level.netgame && level.things[actor_idx].threshold == 0 {
        let can_see = level.things[actor_idx]
            .target
            .is_some_and(|t| check_sight_refs(level, body, TargetRef::Mobj(actor_idx), t));
        if !can_see && look_for_players(level, body, actor_idx, true) {
            return;
        }
    }

    // Chase towards target
    level.things[actor_idx].movecount -= 1;
    let moved = if level.things[actor_idx].movecount < 0 {
        false
    } else {
        p_move(level, body, actor_idx, rng)
    };
    if level.things[actor_idx].movecount < 0 || !moved {
        new_chase_dir(level, body, actor_idx, rng);
    }

    // Make active sound
    if info.activesound != SfxId::None && level.p_random(rng, PrClass::PrSee) < 3 {
        emit_mobj_sound(level, actor_idx, info.activesound);
    }
}

/// Vanilla `A_FaceTarget` (`doom_og/p_enemy.c:782-796`).
pub fn a_face_target(level: &mut Level, body: &PlayerBody, actor_idx: usize, rng: &mut DoomRng) {
    let Some(target) = level.things[actor_idx].target else {
        return;
    };

    level.things[actor_idx].flags &= !MF_AMBUSH;

    let (ax, ay) = (level.things[actor_idx].x, level.things[actor_idx].y);
    let (tx, ty, _) = target_pos(level, body, target);
    let mut an = point_to_angle2(ax, ay, tx, ty);

    if target_has_shadow(level, body, target) {
        let r1 = level.p_random(rng, PrClass::PrFacetarget) as i32;
        let r2 = level.p_random(rng, PrClass::PrFacetarget) as i32;
        an = an.wrapping_add(((r1 - r2) << 21) as u32);
    }

    level.things[actor_idx].angle = an;
}

// ---------------------------------------------------------------------------
// Hitscan & Refire Attacks
// ---------------------------------------------------------------------------

/// Vanilla `A_PosAttack` (`doom_og/p_enemy.c:802-819`).
pub fn a_pos_attack(level: &mut Level, body: &mut PlayerBody, actor_idx: usize, rng: &mut DoomRng) {
    if level.things[actor_idx].target.is_none() {
        return;
    }

    a_face_target(level, body, actor_idx, rng);
    let mut angle = level.things[actor_idx].angle;
    let aim = aim_line_attack_from(
        TargetRef::Mobj(actor_idx),
        body,
        level,
        angle,
        MISSILERANGE,
    );

    emit_mobj_sound(level, actor_idx, SfxId::Pistol);
    let r1 = level.p_random(rng, PrClass::PrPosattack) as i32;
    let r2 = level.p_random(rng, PrClass::PrPosattack) as i32;
    angle = angle.wrapping_add(((r1 - r2) << 20) as u32);
    let damage = ((level.p_random(rng, PrClass::PrPosattack) as i32 % 5) + 1) * 3;
    line_attack_from(
        TargetRef::Mobj(actor_idx),
        body,
        level,
        rng,
        angle,
        MISSILERANGE,
        aim.slope,
        damage,
    );
}

/// Vanilla `A_SPosAttack` (`doom_og/p_enemy.c:821-843`).
pub fn a_spos_attack(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    if level.things[actor_idx].target.is_none() {
        return;
    }

    emit_mobj_sound(level, actor_idx, SfxId::Shotgn);
    a_face_target(level, body, actor_idx, rng);
    let bangle = level.things[actor_idx].angle;
    let aim = aim_line_attack_from(
        TargetRef::Mobj(actor_idx),
        body,
        level,
        bangle,
        MISSILERANGE,
    );

    for _ in 0..3 {
        let r1 = level.p_random(rng, PrClass::PrSposattack) as i32;
        let r2 = level.p_random(rng, PrClass::PrSposattack) as i32;
        let angle = bangle.wrapping_add(((r1 - r2) << 20) as u32);
        let damage = ((level.p_random(rng, PrClass::PrSposattack) as i32 % 5) + 1) * 3;
        line_attack_from(
            TargetRef::Mobj(actor_idx),
            body,
            level,
            rng,
            angle,
            MISSILERANGE,
            aim.slope,
            damage,
        );
    }
}

/// Vanilla `A_CPosAttack` (`doom_og/p_enemy.c:845-863`).
pub fn a_cpos_attack(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    if level.things[actor_idx].target.is_none() {
        return;
    }

    emit_mobj_sound(level, actor_idx, SfxId::Shotgn);
    a_face_target(level, body, actor_idx, rng);
    let bangle = level.things[actor_idx].angle;
    let aim = aim_line_attack_from(
        TargetRef::Mobj(actor_idx),
        body,
        level,
        bangle,
        MISSILERANGE,
    );

    let r1 = level.p_random(rng, PrClass::PrCposattack) as i32;
    let r2 = level.p_random(rng, PrClass::PrCposattack) as i32;
    let angle = bangle.wrapping_add(((r1 - r2) << 20) as u32);
    let damage = ((level.p_random(rng, PrClass::PrCposattack) as i32 % 5) + 1) * 3;
    line_attack_from(
        TargetRef::Mobj(actor_idx),
        body,
        level,
        rng,
        angle,
        MISSILERANGE,
        aim.slope,
        damage,
    );
}

/// Vanilla `A_CPosRefire` (`doom_og/p_enemy.c:865-879`).
pub fn a_cpos_refire(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    a_face_target(level, body, actor_idx, rng);

    if level.p_random(rng, PrClass::PrCposrefire) < 40 {
        return;
    }

    let stop = match level.things[actor_idx].target {
        None => true,
        Some(t) => {
            target_health(level, body, t) <= 0
                || !check_sight_refs(level, body, TargetRef::Mobj(actor_idx), t)
        }
    };
    if stop {
        let seestate = level.tables.mobjinfo[level.things[actor_idx].mobj_type as usize].seestate;
        set_mobj_state(level, body, actor_idx, seestate, rng);
    }
}

/// Vanilla `A_SpidRefire` (`doom_og/p_enemy.c:882-896`).
pub fn a_spid_refire(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    a_face_target(level, body, actor_idx, rng);

    if level.p_random(rng, PrClass::PrSpidrefire) < 10 {
        return;
    }

    let stop = match level.things[actor_idx].target {
        None => true,
        Some(t) => {
            target_health(level, body, t) <= 0
                || !check_sight_refs(level, body, TargetRef::Mobj(actor_idx), t)
        }
    };
    if stop {
        let seestate = level.tables.mobjinfo[level.things[actor_idx].mobj_type as usize].seestate;
        set_mobj_state(level, body, actor_idx, seestate, rng);
    }
}

// ---------------------------------------------------------------------------
// Melee & Projectile Attacks
// ---------------------------------------------------------------------------

/// Vanilla `A_BspiAttack` (`doom_og/p_enemy.c:898-907`).
pub fn a_bspi_attack(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    let Some(target) = level.things[actor_idx].target else {
        return;
    };
    a_face_target(level, body, actor_idx, rng);
    spawn_missile(
        level,
        body,
        TargetRef::Mobj(actor_idx),
        target,
        MobjType::MT_ARACHPLAZ,
        rng,
    );
}

/// Vanilla `A_TroopAttack` (`doom_og/p_enemy.c:913-932`).
pub fn a_troop_attack(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    let Some(target) = level.things[actor_idx].target else {
        return;
    };
    a_face_target(level, body, actor_idx, rng);
    if check_melee_range(level, body, actor_idx) {
        emit_mobj_sound(level, actor_idx, SfxId::Claw);
        let damage = ((level.p_random(rng, PrClass::PrTroopattack) as i32 % 8) + 1) * 3;
        damage_mobj(
            level,
            body,
            target,
            Some(TargetRef::Mobj(actor_idx)),
            Some(TargetRef::Mobj(actor_idx)),
            damage,
            rng,
        );
        return;
    }
    spawn_missile(
        level,
        body,
        TargetRef::Mobj(actor_idx),
        target,
        MobjType::MT_TROOPSHOT,
        rng,
    );
}

/// Vanilla `A_SargAttack` (`doom_og/p_enemy.c:935-948`).
pub fn a_sarg_attack(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    let Some(target) = level.things[actor_idx].target else {
        return;
    };
    a_face_target(level, body, actor_idx, rng);
    if check_melee_range(level, body, actor_idx) {
        let damage = ((level.p_random(rng, PrClass::PrSargattack) as i32 % 10) + 1) * 4;
        damage_mobj(
            level,
            body,
            target,
            Some(TargetRef::Mobj(actor_idx)),
            Some(TargetRef::Mobj(actor_idx)),
            damage,
            rng,
        );
    }
}

/// Vanilla `A_HeadAttack` (`doom_og/p_enemy.c:950-967`).
pub fn a_head_attack(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    let Some(target) = level.things[actor_idx].target else {
        return;
    };
    a_face_target(level, body, actor_idx, rng);
    if check_melee_range(level, body, actor_idx) {
        let damage = ((level.p_random(rng, PrClass::PrHeadattack) as i32 % 6) + 1) * 10;
        damage_mobj(
            level,
            body,
            target,
            Some(TargetRef::Mobj(actor_idx)),
            Some(TargetRef::Mobj(actor_idx)),
            damage,
            rng,
        );
        return;
    }
    spawn_missile(
        level,
        body,
        TargetRef::Mobj(actor_idx),
        target,
        MobjType::MT_HEADSHOT,
        rng,
    );
}

/// Vanilla `A_CyberAttack` (`doom_og/p_enemy.c:969-976`).
pub fn a_cyber_attack(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    let Some(target) = level.things[actor_idx].target else {
        return;
    };
    a_face_target(level, body, actor_idx, rng);
    spawn_missile(
        level,
        body,
        TargetRef::Mobj(actor_idx),
        target,
        MobjType::MT_ROCKET,
        rng,
    );
}

/// Vanilla `A_BruisAttack` (`doom_og/p_enemy.c:979-996`).
pub fn a_bruis_attack(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    let Some(target) = level.things[actor_idx].target else {
        return;
    };
    if check_melee_range(level, body, actor_idx) {
        emit_mobj_sound(level, actor_idx, SfxId::Claw);
        let damage = ((level.p_random(rng, PrClass::PrBruisattack) as i32 % 8) + 1) * 10;
        damage_mobj(
            level,
            body,
            target,
            Some(TargetRef::Mobj(actor_idx)),
            Some(TargetRef::Mobj(actor_idx)),
            damage,
            rng,
        );
        return;
    }
    spawn_missile(
        level,
        body,
        TargetRef::Mobj(actor_idx),
        target,
        MobjType::MT_BRUISERSHOT,
        rng,
    );
}

/// Vanilla `A_SkelMissile` (`doom_og/p_enemy.c:1002-1017`).
pub fn a_skel_missile(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    let Some(target) = level.things[actor_idx].target else {
        return;
    };
    a_face_target(level, body, actor_idx, rng);
    level.things[actor_idx].z = Fixed(level.things[actor_idx].z.0 + 16 * FRACUNIT);
    let mo_idx = spawn_missile(
        level,
        body,
        TargetRef::Mobj(actor_idx),
        target,
        MobjType::MT_TRACER,
        rng,
    );
    level.things[actor_idx].z = Fixed(level.things[actor_idx].z.0 - 16 * FRACUNIT);

    let (mx, my) = (level.things[mo_idx].momx, level.things[mo_idx].momy);
    level.things[mo_idx].x = Fixed(level.things[mo_idx].x.0.wrapping_add(mx.0));
    level.things[mo_idx].y = Fixed(level.things[mo_idx].y.0.wrapping_add(my.0));
    level.things[mo_idx].tracer = Some(target);
}

/// Vanilla `A_Tracer` (`doom_og/p_enemy.c:1021-1090`).
pub fn a_tracer(level: &mut Level, body: &PlayerBody, actor_idx: usize, rng: &mut DoomRng) {
    // Vanilla checks the global gametic. Boom instead subtracts the logic
    // time base captured when the level starts, keeping the cadence aligned
    // with global gametic across pauses while resetting at level transitions.
    let logictic = if level.compat.contains(CompatFlags::BOOM_BASE) {
        level.game_time.wrapping_sub(level.boom.levelstarttic)
    } else {
        level.game_time
    };
    if (logictic & 3) != 0 {
        return;
    }

    let (ax, ay, az, momx, momy) = {
        let mo = &level.things[actor_idx];
        (mo.x, mo.y, mo.z, mo.momx, mo.momy)
    };

    // Spawn a puff of smoke behind the rocket
    spawn_puff(level, ax, ay, az, false, rng);

    let th_idx = spawn_mobj(
        level,
        Fixed(ax.0.wrapping_sub(momx.0)),
        Fixed(ay.0.wrapping_sub(momy.0)),
        az,
        MobjType::MT_SMOKE,
        rng,
    );
    level.things[th_idx].momz = Fixed(FRACUNIT);
    let base_tics = level.things[th_idx].tics;
    let tics = base_tics - (level.p_random(rng, PrClass::PrTracer) & 3) as i32;
    level.things[th_idx].tics = tics.max(1);

    // Adjust direction
    let Some(dest) = level.things[actor_idx].tracer else {
        return;
    };
    if target_health(level, body, dest) <= 0 {
        return;
    }

    let (dx, dy, dz) = target_pos(level, body, dest);
    let exact = point_to_angle2(ax, ay, dx, dy);
    let mut an = level.things[actor_idx].angle;

    if exact != an {
        if exact.wrapping_sub(an) > 0x8000_0000 {
            an = an.wrapping_sub(TRACEANGLE);
            if exact.wrapping_sub(an) < 0x8000_0000 {
                an = exact;
            }
        } else {
            an = an.wrapping_add(TRACEANGLE);
            if exact.wrapping_sub(an) > 0x8000_0000 {
                an = exact;
            }
        }
    }

    let speed = Fixed(level.tables.mobjinfo[level.things[actor_idx].mobj_type as usize].speed);
    level.things[actor_idx].angle = an;
    level.things[actor_idx].momx = speed.mul(fine_cosine(an));
    level.things[actor_idx].momy = speed.mul(fine_sine(an));

    let mut dist = approx_distance(dx - ax, dy - ay).0 / speed.0.max(1);
    if dist < 1 {
        dist = 1;
    }
    let slope = (dz.0 + 40 * FRACUNIT - az.0) / dist;
    if slope < level.things[actor_idx].momz.0 {
        level.things[actor_idx].momz = Fixed(level.things[actor_idx].momz.0 - FRACUNIT / 8);
    } else {
        level.things[actor_idx].momz = Fixed(level.things[actor_idx].momz.0 + FRACUNIT / 8);
    }
}

/// Vanilla `A_SkelWhoosh` (`doom_og/p_enemy.c:1093-1099`).
pub fn a_skel_whoosh(level: &mut Level, body: &PlayerBody, actor_idx: usize, rng: &mut DoomRng) {
    if level.things[actor_idx].target.is_none() {
        return;
    }
    a_face_target(level, body, actor_idx, rng);
    emit_mobj_sound(level, actor_idx, SfxId::Skeswg);
}

/// Vanilla `A_SkelFist` (`doom_og/p_enemy.c:1101-1116`).
pub fn a_skel_fist(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    let Some(target) = level.things[actor_idx].target else {
        return;
    };
    a_face_target(level, body, actor_idx, rng);
    if check_melee_range(level, body, actor_idx) {
        let damage = ((level.p_random(rng, PrClass::PrSkelfist) as i32 % 10) + 1) * 6;
        emit_mobj_sound(level, actor_idx, SfxId::Skepch);
        damage_mobj(
            level,
            body,
            target,
            Some(TargetRef::Mobj(actor_idx)),
            Some(TargetRef::Mobj(actor_idx)),
            damage,
            rng,
        );
    }
}

/// Vanilla `A_FatRaise` (`doom_og/p_enemy.c:1351-1355`).
pub fn a_fat_raise(level: &mut Level, body: &PlayerBody, actor_idx: usize, rng: &mut DoomRng) {
    a_face_target(level, body, actor_idx, rng);
    emit_mobj_sound(level, actor_idx, SfxId::Manatk);
}

/// Vanilla `A_FatAttack1` (`doom_og/p_enemy.c:1358-1373`).
pub fn a_fat_attack1(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    a_face_target(level, body, actor_idx, rng);
    let Some(target) = level.things[actor_idx].target else {
        return;
    };
    level.things[actor_idx].angle = level.things[actor_idx].angle.wrapping_add(FATSPREAD);
    spawn_missile(
        level,
        body,
        TargetRef::Mobj(actor_idx),
        target,
        MobjType::MT_FATSHOT,
        rng,
    );

    let mo_idx = spawn_missile(
        level,
        body,
        TargetRef::Mobj(actor_idx),
        target,
        MobjType::MT_FATSHOT,
        rng,
    );
    let an = level.things[mo_idx].angle.wrapping_add(FATSPREAD);
    let speed = Fixed(level.tables.mobjinfo[MobjType::MT_FATSHOT as usize].speed);
    level.things[mo_idx].angle = an;
    level.things[mo_idx].momx = speed.mul(fine_cosine(an));
    level.things[mo_idx].momy = speed.mul(fine_sine(an));
}

/// Vanilla `A_FatAttack2` (`doom_og/p_enemy.c:1375-1390`).
pub fn a_fat_attack2(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    a_face_target(level, body, actor_idx, rng);
    let Some(target) = level.things[actor_idx].target else {
        return;
    };
    level.things[actor_idx].angle = level.things[actor_idx].angle.wrapping_sub(FATSPREAD);
    spawn_missile(
        level,
        body,
        TargetRef::Mobj(actor_idx),
        target,
        MobjType::MT_FATSHOT,
        rng,
    );

    let mo_idx = spawn_missile(
        level,
        body,
        TargetRef::Mobj(actor_idx),
        target,
        MobjType::MT_FATSHOT,
        rng,
    );
    let an = level.things[mo_idx]
        .angle
        .wrapping_sub(FATSPREAD.wrapping_mul(2));
    let speed = Fixed(level.tables.mobjinfo[MobjType::MT_FATSHOT as usize].speed);
    level.things[mo_idx].angle = an;
    level.things[mo_idx].momx = speed.mul(fine_cosine(an));
    level.things[mo_idx].momy = speed.mul(fine_sine(an));
}

/// Vanilla `A_FatAttack3` (`doom_og/p_enemy.c:1392-1410`).
pub fn a_fat_attack3(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    a_face_target(level, body, actor_idx, rng);
    let Some(target) = level.things[actor_idx].target else {
        return;
    };
    let speed = Fixed(level.tables.mobjinfo[MobjType::MT_FATSHOT as usize].speed);

    let mo1 = spawn_missile(
        level,
        body,
        TargetRef::Mobj(actor_idx),
        target,
        MobjType::MT_FATSHOT,
        rng,
    );
    let an1 = level.things[mo1].angle.wrapping_sub(FATSPREAD / 2);
    level.things[mo1].angle = an1;
    level.things[mo1].momx = speed.mul(fine_cosine(an1));
    level.things[mo1].momy = speed.mul(fine_sine(an1));

    let mo2 = spawn_missile(
        level,
        body,
        TargetRef::Mobj(actor_idx),
        target,
        MobjType::MT_FATSHOT,
        rng,
    );
    let an2 = level.things[mo2].angle.wrapping_add(FATSPREAD / 2);
    level.things[mo2].angle = an2;
    level.things[mo2].momx = speed.mul(fine_cosine(an2));
    level.things[mo2].momy = speed.mul(fine_sine(an2));
}

/// Vanilla `A_SkullAttack` (`doom_og/p_enemy.c:1419-1442`).
pub fn a_skull_attack(
    level: &mut Level,
    body: &PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    let Some(dest) = level.things[actor_idx].target else {
        return;
    };
    level.things[actor_idx].flags |= MF_SKULLFLY;

    let atk_sfx = level.tables.mobjinfo[level.things[actor_idx].mobj_type as usize].attacksound;
    emit_mobj_sound(level, actor_idx, atk_sfx);
    a_face_target(level, body, actor_idx, rng);

    let an = level.things[actor_idx].angle;
    let speed = Fixed(SKULLSPEED);
    level.things[actor_idx].momx = speed.mul(fine_cosine(an));
    level.things[actor_idx].momy = speed.mul(fine_sine(an));

    let (ax, ay, az) = (
        level.things[actor_idx].x,
        level.things[actor_idx].y,
        level.things[actor_idx].z,
    );
    let (dx, dy, dz) = target_pos(level, body, dest);
    let dh = target_height(level, body, dest);
    let mut dist = approx_distance(dx - ax, dy - ay).0 / SKULLSPEED;
    if dist < 1 {
        dist = 1;
    }
    level.things[actor_idx].momz = Fixed((dz.0 + (dh.0 >> 1) - az.0) / dist);
}

// ---------------------------------------------------------------------------
// Pain Elemental (`A_PainShootSkull`, `A_PainAttack`, `A_PainDie`)
// ---------------------------------------------------------------------------

/// Vanilla `A_PainShootSkull` (`doom_og/p_enemy.c:1450-1505`).
pub fn a_pain_shoot_skull(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    angle: u32,
    rng: &mut DoomRng,
) {
    let boom_ai = level.compat.contains(CompatFlags::BOOM_AI);
    let boom_compat = boom_ai && level.boom.compatibility;
    // Count total active MT_SKULL on the level (Vanilla/Boom compatibility
    // limit: `count > 20` -> abort; non-compatibility Boom removes the cap).
    if !boom_ai || boom_compat {
        let count = level
            .things
            .iter()
            .filter(|m| m.active && m.mobj_type == MobjType::MT_SKULL)
            .count();
        if count > 20 {
            return;
        }
    }

    let actor_radius = level.tables.mobjinfo[level.things[actor_idx].mobj_type as usize].radius;
    let skull_radius = level.tables.mobjinfo[MobjType::MT_SKULL as usize].radius;
    let prestep = Fixed(4 * FRACUNIT + 3 * (actor_radius + skull_radius) / 2);

    let (ax, ay, az, target) = {
        let mo = &level.things[actor_idx];
        (mo.x, mo.y, mo.z, mo.target)
    };
    let x = ax + prestep.mul(fine_cosine(angle));
    let y = ay + prestep.mul(fine_sine(angle));
    let z = Fixed(az.0 + 8 * FRACUNIT);

    if boom_ai && !boom_compat && crate::boom::check_sides(level, ax, ay, x, y) {
        return;
    }

    let new_idx = spawn_mobj(level, x, y, z, MobjType::MT_SKULL, rng);

    if boom_ai && !boom_compat {
        let (nz, nh, ss_idx) = {
            let skull = &level.things[new_idx];
            (skull.z, skull.height, skull.subsector)
        };
        let sec_idx = level
            .subsectors
            .get(ss_idx)
            .map(|ss| ss.sector)
            .unwrap_or(0);
        let ceiling = level.sectors[sec_idx].ceiling_height;
        let floor = level.sectors[sec_idx].floor_height;
        if nz.0 > ceiling.0.wrapping_sub(nh.0) || nz.0 < floor.0 {
            // Boom `A_PainShootSkull`: kill a skull spawned outside its sector.
            damage_mobj(
                level,
                body,
                TargetRef::Mobj(new_idx),
                Some(TargetRef::Mobj(actor_idx)),
                Some(TargetRef::Mobj(actor_idx)),
                10000,
                rng,
            );
            return;
        }
    }

    if !try_move_mobj(level, body, new_idx, x, y, false, rng).moved {
        damage_mobj(
            level,
            body,
            TargetRef::Mobj(new_idx),
            Some(TargetRef::Mobj(actor_idx)),
            Some(TargetRef::Mobj(actor_idx)),
            10000,
            rng,
        );
        return;
    }

    level.things[new_idx].target = target;
    a_skull_attack(level, body, new_idx, rng);
}

/// Vanilla `A_PainAttack` (`doom_og/p_enemy.c:1512-1519`).
pub fn a_pain_attack(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    if level.things[actor_idx].target.is_none() {
        return;
    }
    a_face_target(level, body, actor_idx, rng);
    let angle = level.things[actor_idx].angle;
    a_pain_shoot_skull(level, body, actor_idx, angle, rng);
}

/// Vanilla `A_PainDie` (`doom_og/p_enemy.c:1522-1528`).
pub fn a_pain_die(level: &mut Level, body: &mut PlayerBody, actor_idx: usize, rng: &mut DoomRng) {
    a_fall(level, actor_idx);
    let angle = level.things[actor_idx].angle;
    a_pain_shoot_skull(level, body, actor_idx, angle.wrapping_add(ANG90), rng);
    a_pain_shoot_skull(level, body, actor_idx, angle.wrapping_add(ANG180), rng);
    a_pain_shoot_skull(level, body, actor_idx, angle.wrapping_add(ANG270), rng);
}

// ---------------------------------------------------------------------------
// Arch-Vile (`A_VileChase`, `A_VileStart`, `A_VileTarget`, `A_VileAttack`, `A_Fire*`)
// ---------------------------------------------------------------------------

/// Vanilla `A_VileChase` + `PIT_VileCheck` (`doom_og/p_enemy.c:1129-1227`).
/// Preserves X-outer / Y-inner `MAXRADIUS*2` blockmap scan, zeroing `momx`/`momy`
/// before `P_CheckPosition`, and unconditionally restoring `height >>= 2`.
pub fn a_vile_chase(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    let boom_ai = level.compat.contains(CompatFlags::BOOM_AI);
    let boom_compat = boom_ai && level.boom.compatibility;
    let movedir = level.things[actor_idx].movedir;
    if movedir != DI_NODIR && movedir < 8 {
        let (ax, ay, speed) = {
            let mo = &level.things[actor_idx];
            (mo.x, mo.y, level.tables.mobjinfo[mo.mobj_type as usize].speed)
        };
        let viletryx = Fixed(ax.0.wrapping_add(speed.wrapping_mul(XSPEED[movedir as usize])));
        let viletryy = Fixed(ay.0.wrapping_add(speed.wrapping_mul(YSPEED[movedir as usize])));

        let xl = (viletryx.0 - level.blockmap.orgx.0 - MAXRADIUS * 2) >> MAPBLOCKSHIFT;
        let xh = (viletryx.0 - level.blockmap.orgx.0 + MAXRADIUS * 2) >> MAPBLOCKSHIFT;
        let yl = (viletryy.0 - level.blockmap.orgy.0 - MAXRADIUS * 2) >> MAPBLOCKSHIFT;
        let yh = (viletryy.0 - level.blockmap.orgy.0 + MAXRADIUS * 2) >> MAPBLOCKSHIFT;

        let vile_radius = level.tables.mobjinfo[MobjType::MT_VILE as usize].radius;

        for bx in xl..=xh {
            for by in yl..=yh {
                if bx < 0 || by < 0 || bx >= level.blockmap.width || by >= level.blockmap.height {
                    continue;
                }
                let cell = (by as usize) * (level.blockmap.width as usize) + (bx as usize);
                let mut cur = level.blocklinks[cell];
                while let Some(ti) = cur {
                    cur = level.block_next(ti);
                    if ti == crate::level::PLAYER_BLOCK_ID || !level.things[ti].active {
                        continue;
                    }
                    let (tflags, ttics, ttype, tx, ty) = {
                        let t = &level.things[ti];
                        (t.flags, t.tics, t.mobj_type, t.x, t.y)
                    };
                    if (tflags & MF_CORPSE) == 0 || ttics != -1 {
                        continue;
                    }
                    let tinfo = level.tables.mobjinfo[ttype as usize];
                    if tinfo.raisestate == StateNum::S_NULL {
                        continue;
                    }
                    let maxdist = tinfo.radius + vile_radius;
                    if (tx.0 - viletryx.0).wrapping_abs() > maxdist
                        || (ty.0 - viletryy.0).wrapping_abs() > maxdist
                    {
                        continue;
                    }

                    // `PIT_VileCheck`: zero momentum before P_CheckPosition.
                    // Boom `!compatibility` tests the raised monster's real
                    // size with MF_SOLID set; compatibility/vanilla restore
                    // the crushed height only temporarily.
                    level.things[ti].momx = Fixed::ZERO;
                    level.things[ti].momy = Fixed::ZERO;
                    let fits = if boom_ai && !boom_compat {
                        let saved_height = level.things[ti].height;
                        let saved_radius = level.things[ti].radius;
                        level.things[ti].height = Fixed(tinfo.height);
                        level.things[ti].radius = Fixed(tinfo.radius);
                        level.things[ti].flags |= MF_SOLID;
                        let fits =
                            check_position_mobj(level, body, ti, tx, ty, rng).is_some();
                        level.things[ti].height = saved_height;
                        level.things[ti].radius = saved_radius;
                        level.things[ti].flags &= !MF_SOLID;
                        fits
                    } else {
                        level.things[ti].height = Fixed(level.things[ti].height.0 << 2);
                        let fits =
                            check_position_mobj(level, body, ti, tx, ty, rng).is_some();
                        level.things[ti].height = Fixed(level.things[ti].height.0 >> 2);
                        fits
                    };

                    if !fits {
                        continue;
                    }

                    // Got one! Resurrect corpse.
                    let saved_target = level.things[actor_idx].target;
                    level.things[actor_idx].target = Some(TargetRef::Mobj(ti));
                    a_face_target(level, body, actor_idx, rng);
                    level.things[actor_idx].target = saved_target;

                    set_mobj_state(level, body, actor_idx, StateNum::S_VILE_HEAL1, rng);
                    emit_mobj_sound(level, ti, SfxId::Slop);

                    let info = level.tables.mobjinfo[level.things[ti].mobj_type as usize];
                    set_mobj_state(level, body, ti, info.raisestate, rng);
                    if boom_ai && !boom_compat {
                        // Boom ghost bug fix: restore full info dimensions.
                        level.things[ti].height = Fixed(info.height);
                        level.things[ti].radius = Fixed(info.radius);
                    } else {
                        level.things[ti].height = Fixed(level.things[ti].height.0 << 2);
                    }
                    level.things[ti].flags = info.flags;
                    level.things[ti].health = info.spawnhealth;
                    level.things[ti].target = None;
                    return;
                }
            }
        }
    }

    a_chase(level, body, actor_idx, rng);
}

/// Vanilla `A_VileStart` (`doom_og/p_enemy.c:1233-1236`).
pub fn a_vile_start(level: &mut Level, actor_idx: usize) {
    emit_mobj_sound(level, actor_idx, SfxId::Vilatk);
}

/// Vanilla `A_StartFire` (`doom_og/p_enemy.c:1245-1249`).
pub fn a_start_fire(level: &mut Level, body: &PlayerBody, actor_idx: usize) {
    emit_mobj_sound(level, actor_idx, SfxId::Flamst);
    a_fire(level, body, actor_idx);
}

/// Vanilla `A_FireCrackle` (`doom_og/p_enemy.c:1251-1255`).
pub fn a_fire_crackle(level: &mut Level, body: &PlayerBody, actor_idx: usize) {
    emit_mobj_sound(level, actor_idx, SfxId::Flame);
    a_fire(level, body, actor_idx);
}

/// Vanilla `A_Fire` (`doom_og/p_enemy.c:1257-1277`).
pub fn a_fire(level: &mut Level, body: &PlayerBody, actor_idx: usize) {
    let Some(dest) = level.things[actor_idx].tracer else {
        return;
    };
    let Some(vile) = level.things[actor_idx].target else {
        return;
    };

    if !check_sight_refs(level, body, vile, dest) {
        return;
    }

    let an = target_angle(level, body, dest);
    let (dx, dy, dz) = target_pos(level, body, dest);
    let dist = Fixed(24 * FRACUNIT);

    level.unset_thing_position(actor_idx);
    level.things[actor_idx].x = dx + dist.mul(fine_cosine(an));
    level.things[actor_idx].y = dy + dist.mul(fine_sine(an));
    level.things[actor_idx].z = dz;
    level.set_thing_position(actor_idx);
}

/// Vanilla `A_VileTarget` (`doom_og/p_enemy.c:1285-1302`).
pub fn a_vile_target(
    level: &mut Level,
    body: &PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    let Some(target) = level.things[actor_idx].target else {
        return;
    };

    a_face_target(level, body, actor_idx, rng);

    // Preserves Vanilla's `(target->x, target->x, target->z)` spawn quirk
    let (tx, _ty, tz) = target_pos(level, body, target);
    let fog_idx = spawn_mobj(level, tx, tx, tz, MobjType::MT_FIRE, rng);

    level.things[actor_idx].tracer = Some(TargetRef::Mobj(fog_idx));
    level.things[fog_idx].target = Some(TargetRef::Mobj(actor_idx));
    level.things[fog_idx].tracer = Some(target);
    a_fire(level, body, fog_idx);
}

/// Vanilla `A_VileAttack` (`doom_og/p_enemy.c:1310-1338`).
pub fn a_vile_attack(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    let Some(target) = level.things[actor_idx].target else {
        return;
    };

    a_face_target(level, body, actor_idx, rng);

    let sight = check_sight_refs(level, body, TargetRef::Mobj(actor_idx), target);
    if !sight {
        return;
    }

    emit_mobj_sound(level, actor_idx, SfxId::Barexp);
    damage_mobj(
        level,
        body,
        target,
        Some(TargetRef::Mobj(actor_idx)),
        Some(TargetRef::Mobj(actor_idx)),
        20,
        rng,
    );

    // Overwrite target.momz = 1000 * FRACUNIT / mass
    match target {
        TargetRef::Player(pi) => {
            if pi == body.player_index {
                body.momz = Fixed((1000 * FRACUNIT) / 100);
            } else if let Some(pb) = level.pbodies[pi].as_mut() {
                pb.momz = Fixed((1000 * FRACUNIT) / 100);
            }
        }
        TargetRef::Mobj(ti) => {
            let mass = level.tables.mobjinfo[level.things[ti].mobj_type as usize].mass.max(1);
            level.things[ti].momz = Fixed((1000 * FRACUNIT) / mass);
        }
    }

    let an = level.things[actor_idx].angle;
    let Some(TargetRef::Mobj(fire_idx)) = level.things[actor_idx].tracer else {
        return;
    };

    // Move fire between vile and target directly without relinking (exact Vanilla behavior)
    let (tx, ty, _) = target_pos(level, body, target);
    let dist = Fixed(24 * FRACUNIT);
    level.things[fire_idx].x = tx - dist.mul(fine_cosine(an));
    level.things[fire_idx].y = ty - dist.mul(fine_sine(an));
    radius_attack(
        level,
        body,
        TargetRef::Mobj(fire_idx),
        Some(TargetRef::Mobj(actor_idx)),
        70,
        rng,
    );
}

// ---------------------------------------------------------------------------
// Death, Sound & Boss Actions
// ---------------------------------------------------------------------------

/// Vanilla `A_Scream` (`doom_og/p_enemy.c:1535-1569`).
pub fn a_scream(level: &mut Level, actor_idx: usize, rng: &mut DoomRng) {
    let mobj_type = level.things[actor_idx].mobj_type;
    let info = level.tables.mobjinfo[mobj_type as usize];
    let sound = match info.deathsound {
        SfxId::None => return,
        SfxId::Podth1 | SfxId::Podth2 | SfxId::Podth3 => {
            match level.p_random(rng, PrClass::PrScream) % 3 {
                0 => SfxId::Podth1,
                1 => SfxId::Podth2,
                _ => SfxId::Podth3,
            }
        }
        SfxId::Bgdth1 | SfxId::Bgdth2 => match level.p_random(rng, PrClass::PrScream) % 2 {
            0 => SfxId::Bgdth1,
            _ => SfxId::Bgdth2,
        },
        s => s,
    };

    if matches!(mobj_type, MobjType::MT_SPIDER | MobjType::MT_CYBORG) {
        level.emit_sound(sound, SoundOrigin::Global);
    } else {
        emit_mobj_sound(level, actor_idx, sound);
    }
}

/// Vanilla `A_XScream` (`doom_og/p_enemy.c:1572-1575`).
pub fn a_xscream(level: &mut Level, actor_idx: usize) {
    emit_mobj_sound(level, actor_idx, SfxId::Slop);
}

/// Vanilla `A_Pain` (`doom_og/p_enemy.c:1577-1581`).
pub fn a_pain(level: &mut Level, actor_idx: usize) {
    let sfx = level.tables.mobjinfo[level.things[actor_idx].mobj_type as usize].painsound;
    emit_mobj_sound(level, actor_idx, sfx);
}

/// Vanilla `A_Fall` (`doom_og/p_enemy.c:1585-1592`).
pub fn a_fall(level: &mut Level, actor_idx: usize) {
    level.things[actor_idx].flags &= !MF_SOLID;
}

/// Vanilla `A_Hoof` (`doom_og/p_enemy.c:1759-1763`).
pub fn a_hoof(level: &mut Level, body: &mut PlayerBody, actor_idx: usize, rng: &mut DoomRng) {
    emit_mobj_sound(level, actor_idx, SfxId::Hoof);
    a_chase(level, body, actor_idx, rng);
}

/// Vanilla `A_Metal` (`doom_og/p_enemy.c:1765-1769`).
pub fn a_metal(level: &mut Level, body: &mut PlayerBody, actor_idx: usize, rng: &mut DoomRng) {
    emit_mobj_sound(level, actor_idx, SfxId::Metal);
    a_chase(level, body, actor_idx, rng);
}

/// Vanilla `A_BabyMetal` (`doom_og/p_enemy.c:1771-1775`).
pub fn a_baby_metal(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    emit_mobj_sound(level, actor_idx, SfxId::Bspwlk);
    a_chase(level, body, actor_idx, rng);
}

/// Vanilla `A_PlayerScream` (`doom_og/p_enemy.c:1994-2008`).
pub fn a_player_scream(level: &mut Level, actor_idx: usize) {
    let sound = if level.is_commercial && level.things[actor_idx].health < -50 {
        SfxId::Pdiehi
    } else {
        SfxId::Pldeth
    };
    emit_mobj_sound(level, actor_idx, sound);
}

/// Vanilla `A_KeenDie` (`doom_og/p_enemy.c:566-593`).
pub fn a_keen_die(level: &mut Level, actor_idx: usize) {
    a_fall(level, actor_idx);

    let mtype = level.things[actor_idx].mobj_type;
    for (i, mo) in level.things.iter().enumerate() {
        if i != actor_idx && mo.active && mo.mobj_type == mtype && mo.health > 0 {
            return;
        }
    }

    ev_do_door_by_tag(level, 666, DoorType::Open);
}

fn boss_death_ready(
    level: &Level,
    body: &PlayerBody,
    actor_idx: usize,
    mtype: MobjType,
) -> bool {
    // Make sure at least one in-game player is alive for victory (`p_enemy.c: A_BossDeath`)
    let any_alive = (0..crate::player::MAXPLAYERS)
        .any(|i| level.playeringame[i] && crate::player::pbody(level, body, i).health > 0);
    if !any_alive {
        return false;
    }

    // Check if any other boss of the same type is still alive
    for (i, mo) in level.things.iter().enumerate() {
        if i != actor_idx && mo.active && mo.mobj_type == mtype && mo.health > 0 {
            return false;
        }
    }
    true
}

/// Vanilla `A_BossDeath` (`doom_og/p_enemy.c:1609-1756`,
/// `chocolate-doom/p_enemy.c:1620-1778`).
pub fn a_boss_death(level: &mut Level, body: &PlayerBody, actor_idx: usize) {
    let mtype = level.things[actor_idx].mobj_type;

    if level.compat.contains(CompatFlags::BOOM_BASE) {
        if level.umap_info.boss_actions_clear {
            return;
        }
        if !level.umap_info.boss_actions.is_empty() {
            let matching: Vec<_> = level
                .umap_info
                .boss_actions
                .iter()
                .copied()
                .filter(|action| action.mobj_type == mtype)
                .collect();
            if matching.is_empty() || !boss_death_ready(level, body, actor_idx, mtype) {
                return;
            }
            for action in matching {
                crate::umapinfo::execute_boss_action(level, action);
            }
            return;
        }
    }

    // `CheckBossEnd` (`chocolate-doom/p_enemy.c:1620-1664`):
    // - Commercial (Doom II / Final Doom): only MAP07 mancubus/arachnotron.
    // - Pre-Ultimate gameversion (`cl2`, `gameversion < exe_ultimate`): only
    //   map 8, and a Baron death is ignored outside episode 1.
    // - Ultimate and later (`cl3`/`cl4`, `TAG666_ULTIMATE_DOOM`): bosses only
    //   trigger on their specific episode/map.
    let boss_end_allowed = if level.is_commercial {
        level.map == 7
            && (mtype == MobjType::MT_FATSO || mtype == MobjType::MT_BABY)
    } else if !level.compat.contains(CompatFlags::TAG666_ULTIMATE_DOOM) {
        level.map == 8 && (mtype != MobjType::MT_BRUISER || level.episode == 1)
    } else {
        match level.episode {
            1 => level.map == 8 && mtype == MobjType::MT_BRUISER,
            2 => level.map == 8 && mtype == MobjType::MT_CYBORG,
            3 => level.map == 8 && mtype == MobjType::MT_SPIDER,
            4 => {
                (level.map == 6 && mtype == MobjType::MT_CYBORG)
                    || (level.map == 8 && mtype == MobjType::MT_SPIDER)
            }
            _ => level.map == 8,
        }
    };
    if !boss_end_allowed {
        return;
    }

    if !boss_death_ready(level, body, actor_idx, mtype) {
        return;
    }

    // Victory actions (`chocolate-doom/p_enemy.c:1720-1773`).
    if level.is_commercial {
        if level.map == 7 {
            if mtype == MobjType::MT_FATSO {
                ev_do_floor_by_tag(level, 666, FloorType::LowerFloorToLowest);
                return;
            }
            if mtype == MobjType::MT_BABY {
                ev_do_floor_by_tag(level, 667, FloorType::RaiseToTexture);
                return;
            }
        }
    } else {
        match level.episode {
            1 => {
                ev_do_floor_by_tag(level, 666, FloorType::LowerFloorToLowest);
                return;
            }
            4 => match level.map {
                6 => {
                    ev_do_door_by_tag(level, 666, DoorType::BlazeOpen);
                    return;
                }
                8 => {
                    ev_do_floor_by_tag(level, 666, FloorType::LowerFloorToLowest);
                    return;
                }
                _ => {}
            },
            _ => {}
        }
    }

    level.exit_requested = Some(ExitKind::Normal);
}

// ---------------------------------------------------------------------------
// Icon of Sin (`A_Brain*`, `A_SpawnSound`, `A_SpawnFly`)
// ---------------------------------------------------------------------------

/// Vanilla `A_BrainAwake` (`doom_og/p_enemy.c:1813-1840`).
pub fn a_brain_awake(level: &mut Level) {
    if level.compat.contains(CompatFlags::BOOM_AI) {
        // Boom v2.02 (`P_ENEMY.C:1626-1669`): targets are initialized at
        // level setup/save load; `A_BrainAwake` only plays the wakeup sound.
        level.emit_sound(SfxId::Bossit, SoundOrigin::Global);
        return;
    }
    level.brain_targets.clear();
    level.brain_target_on = 0;

    for (i, mo) in level.things.iter().enumerate() {
        if mo.active && mo.mobj_type == MobjType::MT_BOSSTARGET {
            level.brain_targets.push(i);
        }
    }

    level.emit_sound(SfxId::Bossit, SoundOrigin::Global);
}

/// Vanilla `A_BrainPain` (`doom_og/p_enemy.c:1843-1846`).
pub fn a_brain_pain(level: &mut Level) {
    level.emit_sound(SfxId::Bospn, SoundOrigin::Global);
}

/// Vanilla `A_BrainScream` (`doom_og/p_enemy.c:1849-1871`).
pub fn a_brain_scream(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    let (mx, my) = (level.things[actor_idx].x.0, level.things[actor_idx].y.0);
    let mut x = mx - 196 * FRACUNIT;
    let end_x = mx + 320 * FRACUNIT;
    while x < end_x {
        let y = my - 320 * FRACUNIT;
        let z = 128 + (level.p_random(rng, PrClass::PrBrainscream) as i32) * 2 * FRACUNIT;
        let th_idx = spawn_mobj(level, Fixed(x), Fixed(y), Fixed(z), MobjType::MT_ROCKET, rng);
        let momz = (level.p_random(rng, PrClass::PrBrainscream) as i32) * 512;
        level.things[th_idx].momz = Fixed(momz);
        set_mobj_state(level, body, th_idx, StateNum::S_BRAINEXPLODE1, rng);
        let base_tics = level.things[th_idx].tics;
        let tics =
            base_tics - (level.p_random(rng, PrClass::PrBrainscream) & 7) as i32;
        level.things[th_idx].tics = tics.max(1);
        x += FRACUNIT * 8;
    }

    level.emit_sound(SfxId::Bosdth, SoundOrigin::Global);
}

/// Vanilla `A_BrainExplode` (`doom_og/p_enemy.c:1875-1893`).
pub fn a_brain_explode(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    let (mx, my) = (level.things[actor_idx].x.0, level.things[actor_idx].y.0);
    let r1 = level.p_random(rng, PrClass::PrBrainexp) as i32;
    let r2 = level.p_random(rng, PrClass::PrBrainexp) as i32;
    let x = mx + (r1 - r2) * 2048;
    let y = my;
    let z = 128 + (level.p_random(rng, PrClass::PrBrainexp) as i32) * 2 * FRACUNIT;
    let th_idx = spawn_mobj(level, Fixed(x), Fixed(y), Fixed(z), MobjType::MT_ROCKET, rng);
    let momz = (level.p_random(rng, PrClass::PrBrainexp) as i32) * 512;
    level.things[th_idx].momz = Fixed(momz);
    set_mobj_state(level, body, th_idx, StateNum::S_BRAINEXPLODE1, rng);
    let base_tics = level.things[th_idx].tics;
    let tics = base_tics - (level.p_random(rng, PrClass::PrBrainexp) & 7) as i32;
    level.things[th_idx].tics = tics.max(1);
}

/// Vanilla `A_BrainDie` (`doom_og/p_enemy.c:1896-1899`).
pub fn a_brain_die(level: &mut Level) {
    level.exit_requested = Some(ExitKind::Normal);
}

/// Vanilla `A_BrainSpit` (`doom_og/p_enemy.c:1901-1923`).
pub fn a_brain_spit(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    if level.compat.contains(CompatFlags::BOOM_AI) && level.brain_targets.is_empty() {
        // Boom `A_BrainSpit` (`P_ENEMY.C:1712-1715`) checks for targets
        // before toggling the easy-skill spit parity.
        return;
    }
    level.brain_easy = !level.brain_easy;
    if level.skill <= 1 && !level.brain_easy {
        return;
    }

    if level.brain_targets.is_empty() {
        return;
    }

    let targ_idx = level.brain_targets[level.brain_target_on];
    level.brain_target_on = (level.brain_target_on + 1) % level.brain_targets.len();

    let new_idx = spawn_missile(
        level,
        body,
        TargetRef::Mobj(actor_idx),
        TargetRef::Mobj(targ_idx),
        MobjType::MT_SPAWNSHOT,
        rng,
    );
    level.things[new_idx].target = Some(TargetRef::Mobj(targ_idx));

    let momy = level.things[new_idx].momy.0;
    let state_tics = level.tables.states[level.things[new_idx].state as usize].tics.max(1);
    let dy = level.things[targ_idx].y.0 - level.things[actor_idx].y.0;
    level.things[new_idx].reactiontime = if momy != 0 {
        (dy / momy) / state_tics
    } else {
        1
    };

    level.emit_sound(SfxId::Bospit, SoundOrigin::Global);
}

/// Vanilla `A_SpawnSound` (`doom_og/p_enemy.c:1930-1934`).
pub fn a_spawn_sound(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    emit_mobj_sound(level, actor_idx, SfxId::Boscub);
    a_spawn_fly(level, body, actor_idx, rng);
}

/// Vanilla `A_SpawnFly` (`doom_og/p_enemy.c:1936-1990`).
pub fn a_spawn_fly(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    rng: &mut DoomRng,
) {
    level.things[actor_idx].reactiontime -= 1;
    if level.things[actor_idx].reactiontime != 0 {
        return;
    }

    let Some(targ) = level.things[actor_idx].target else {
        remove_mobj(level, actor_idx);
        return;
    };
    let (tx, ty, tz) = target_pos(level, body, targ);

    // First spawn teleport fog
    let fog_idx = spawn_mobj(level, tx, ty, tz, MobjType::MT_SPAWNFIRE, rng);
    emit_mobj_sound(level, fog_idx, SfxId::Telept);

    // Randomly select monster to spawn
    let r = level.p_random(rng, PrClass::PrSpawnfly);
    let mtype = if r < 50 {
        MobjType::MT_TROOP
    } else if r < 90 {
        MobjType::MT_SERGEANT
    } else if r < 120 {
        MobjType::MT_SHADOWS
    } else if r < 130 {
        MobjType::MT_PAIN
    } else if r < 160 {
        MobjType::MT_HEAD
    } else if r < 162 {
        MobjType::MT_VILE
    } else if r < 172 {
        MobjType::MT_UNDEAD
    } else if r < 192 {
        MobjType::MT_BABY
    } else if r < 222 {
        MobjType::MT_FATSO
    } else if r < 246 {
        MobjType::MT_KNIGHT
    } else {
        MobjType::MT_BRUISER
    };

    let new_idx = spawn_mobj(level, tx, ty, tz, mtype, rng);
    if look_for_players(level, body, new_idx, true) {
        let seestate = level.tables.mobjinfo[mtype as usize].seestate;
        set_mobj_state(level, body, new_idx, seestate, rng);
    }

    // Telefrag anything at this spot (MAP30 boss level stomps everything).
    // Vanilla `doom_og/p_enemy.c:1986` passes `(newmobj->x, newmobj->y)`, NOT `(tx, ty)`,
    // preserving any first-step movement performed by `seestate`'s `A_Chase`.
    let (nx, ny) = (level.things[new_idx].x, level.things[new_idx].y);
    crate::collision::teleport_move(level, body, TargetRef::Mobj(new_idx), nx, ny, rng);
    remove_mobj(level, actor_idx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boom::{BoomOptions, BoomState};
    use crate::compat::{BOOM_LEVEL_BASE, ULTIMATE_DOOM_BASE};
    use crate::game_tables::GameTables;
    use crate::mobj::ONFLOORZ;
    use crate::player::{NetGameConfig, PlayerBody};
    use doom_wad::map::{MapLumps, MapSector, MapSubsector};

    fn minimal_level(compat: CompatFlags, rng: &mut DoomRng) -> Level {
        let mut raw = Vec::new();
        for value in [2i16, -3, 2, 1, 6, -1, 0, 5, -1] {
            raw.extend_from_slice(&value.to_le_bytes());
        }
        let lumps = MapLumps {
            things: vec![],
            linedefs: vec![],
            sidedefs: vec![],
            vertexes: vec![],
            blockmap_vertexes: vec![],
            segs: vec![],
            subsectors: vec![MapSubsector { num_segs: 0, first_seg: 0 }],
            nodes: vec![],
            sectors: vec![MapSector {
                floor_height: 0,
                ceiling_height: 128,
                floor_pic: [0; 8],
                ceiling_pic: [0; 8],
                light_level: 160,
                special: 0,
                tag: 0,
            }],
            reject: vec![],
            blockmap: raw,
        };
        Level::from_map_lumps_with_netgame_tables_boom(
            &lumps,
            1,
            false,
            NetGameConfig::default(),
            compat,
            GameTables::vanilla(),
            BoomState::new(BoomOptions::default()),
            rng,
        )
        .expect("minimal level")
    }

    #[test]
    fn a_tracer_uses_boom_logic_base_and_vanilla_game_ticks() {
        let body = PlayerBody::spawn(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(128),
            0,
        );

        // Boom uses global game time relative to its logic base, not level_time.
        let mut rng = DoomRng::new();
        let mut level = minimal_level(BOOM_LEVEL_BASE, &mut rng);
        let actor = spawn_mobj(
            &mut level,
            Fixed::from_int(3),
            Fixed::from_int(-3),
            ONFLOORZ,
            MobjType::MT_POSSESSED,
            &mut rng,
        );
        level.boom.levelstarttic = 2;
        level.level_time = 4;
        level.game_time = 3;
        a_tracer(&mut level, &body, actor, &mut rng);
        assert!(level.puffs.is_empty());
        level.level_time = 1;
        level.game_time = 6;
        a_tracer(&mut level, &body, actor, &mut rng);
        assert_eq!(level.puffs.len(), 1);

        // Vanilla keeps the global game tic base.
        let mut rng = DoomRng::new();
        let mut level = minimal_level(ULTIMATE_DOOM_BASE, &mut rng);
        let actor = spawn_mobj(
            &mut level,
            Fixed::from_int(3),
            Fixed::from_int(-3),
            ONFLOORZ,
            MobjType::MT_POSSESSED,
            &mut rng,
        );
        level.level_time = 4;
        level.game_time = 1;
        a_tracer(&mut level, &body, actor, &mut rng);
        assert!(level.puffs.is_empty());
        level.level_time = 1;
        level.game_time = 4;
        a_tracer(&mut level, &body, actor, &mut rng);
        assert_eq!(level.puffs.len(), 1);
    }
}
