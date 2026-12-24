//! Vanilla Doom `p_mobj.c` mobj lifecycle, movement, state machine, and Nightmare respawn.

use crate::boom::PrClass;
use crate::collision::{check_position_mobj, slide_move_mobj, try_move_mobj};
use crate::compat::CompatFlags;
use crate::fixed::{Fixed, FRACUNIT};
use crate::info::{Action, MobjType, StateNum};
use crate::level::{approx_distance, Level, ThinkerRef};
use crate::player::{PlayerBody, FRICTION, MAXMOVE, STOPSPEED};
use crate::rng::DoomRng;
use crate::sound::SfxId;
use crate::tables::ANG45;
use crate::things::{
    MapThingSpawn, Mobj, TargetRef, MF_AMBUSH, MF_CORPSE, MF_COUNTKILL, MF_FLOAT,
    MF_INFLOAT, MF_MISSILE, MF_NOCLIP, MF_NOGRAVITY, MF_SKULLFLY, MF_SPAWNCEILING,
};

pub const ONFLOORZ: Fixed = Fixed(i32::MIN);
pub const ONCEILINGZ: Fixed = Fixed(i32::MAX);
pub const FLOATSPEED: Fixed = Fixed(4 * FRACUNIT);
pub const GRAVITY: Fixed = Fixed(FRACUNIT);

/// Vanilla `MTF_AMBUSH` mapthing option flag (`doomdata.h`).
const MTF_AMBUSH: i16 = 8;

/// Vanilla `P_SpawnMobj` (`doom_og/p_mobj.c:480-534`).
///
/// Unconditionally consumes 1 `P_Random()` call for `lastlook = P_Random() % 4`,
/// links the new mobj into `blocklinks` and `sector.thinglist`, and appends
/// `ThinkerRef::Mobj(idx)` to `level.thinker_order`.
pub fn spawn_mobj(
    level: &mut Level,
    x: Fixed,
    y: Fixed,
    z: Fixed,
    mobj_type: MobjType,
    rng: &mut DoomRng,
) -> usize {
    let info = level.tables.mobjinfo[mobj_type as usize];
    let st = level.tables.states[info.spawnstate as usize];
    // cl9: Boom's `G_SetFastParms` already mutated `states[].tics` globally;
    // applying the vanilla dynamic fast multiplier here would double-apply it.
    let fast_monsters = !level.compat.contains(CompatFlags::BOOM_BASE)
        && (level.fastparm || level.skill == 4);
    let tics = level.tables.state_tics(info.spawnstate, fast_monsters);
    let reactiontime = if level.skill == 4 {
        0
    } else {
        info.reactiontime
    };
    let lastlook = (level.p_random(rng, PrClass::PrLastlook) % 4) as u8;

    let idx = level.things.len();
    level.things.push(Mobj {
        doomednum: info.doomednum as i16,
        mobj_type,
        state: info.spawnstate,
        sprite: st.sprite,
        frame: st.frame,
        tics,
        x,
        y,
        z: Fixed::ZERO,
        angle: 0,
        momx: Fixed::ZERO,
        momy: Fixed::ZERO,
        momz: Fixed::ZERO,
        radius: Fixed(info.radius),
        height: Fixed(info.height),
        floorz: Fixed::ZERO,
        ceilingz: Fixed::ZERO,
        subsector: 0,
        flags: info.flags,
        health: info.spawnhealth,
        friction: crate::boom::ORIG_FRICTION,
        movefactor: crate::boom::ORIG_FRICTION_FACTOR,
        movedir: 0,
        movecount: 0,
        reactiontime,
        threshold: 0,
        lastlook,
        target: None,
        lastenemy: None,
        tracer: None,
        bprev: None,
        bnext: None,
        sprev: None,
        snext: None,
        is_voodoo_doll: false,
        spawnpoint: MapThingSpawn::default(),
        active: true,
        exploding: false,
        anim_frame: 0,
        anim_tics: 0,
    });

    // Link into subsector / sector.thinglist and blocklinks.
    level.set_thing_position(idx);

    let sec_idx = level
        .subsectors
        .get(level.things[idx].subsector)
        .map(|ss| ss.sector)
        .unwrap_or(0);
    let floorz = level.sectors[sec_idx].floor_height;
    let ceilingz = level.sectors[sec_idx].ceiling_height;

    let actual_z = if z == ONFLOORZ {
        floorz
    } else if z == ONCEILINGZ {
        Fixed(ceilingz.0.wrapping_sub(info.height))
    } else {
        z
    };

    level.things[idx].floorz = floorz;
    level.things[idx].ceilingz = ceilingz;
    level.things[idx].z = actual_z;

    level.thinker_order.push(ThinkerRef::Mobj(idx));
    idx
}

/// Vanilla `P_RemoveMobj` (`doom_og/p_mobj.c:546-573`).
///
/// Queues eligible special items into `itemrespawnque` for `-altdeath` (`deathmatch == 2`),
/// unlinks from blockmap and sector thinglist, and marks inactive so
/// `thinker_order` lazily drops it on the next pass.
pub fn remove_mobj(level: &mut Level, idx: usize) {
    if idx >= level.things.len() || !level.things[idx].active {
        return;
    }
    let mobj = level.things[idx];
    if (mobj.flags & crate::info::MF_SPECIAL) != 0
        && (mobj.flags & crate::info::MF_DROPPED) == 0
        && mobj.mobj_type != MobjType::MT_INV
        && mobj.mobj_type != MobjType::MT_INS
    {
        level.itemrespawnque[level.iquehead] = Some(crate::level::ItemRespawnEntry {
            spawnpoint: mobj.spawnpoint,
            time: level.level_time,
        });
        level.iquehead = (level.iquehead + 1) & (crate::level::ITEMQUESIZE - 1);
        if level.iquehead == level.iquetail {
            level.iquetail = (level.iquetail + 1) & (crate::level::ITEMQUESIZE - 1);
        }
    }
    level.unset_thing_position(idx);
    if level.compat.contains(CompatFlags::BOOM_MOVE) {
        crate::boom::boom_touch_clear_mobj(level, idx);
    }
    level.things[idx].active = false;
    // Vanilla `P_RemoveMobj` (`chocolate-doom/p_mobj.c:604`): `S_StopSound(mobj)`.
    level.stop_sound(crate::sound::mobj_origin_id(idx));
}

/// Vanilla `P_RespawnSpecials` (`doom_og/p_mobj.c:578-631`).
///
/// In `-altdeath` (`deathmatch == 2`), respawns picked-up items 30 seconds (`30 * 35` tics)
/// after removal with an `MT_IFOG` flash and `sfx_itmbk`.
pub fn respawn_specials(level: &mut Level, rng: &mut DoomRng) {
    if level.deathmatch != 2 {
        return;
    }
    if level.iquehead == level.iquetail {
        return;
    }
    let Some(entry) = level.itemrespawnque[level.iquetail] else {
        level.iquetail = (level.iquetail + 1) & (crate::level::ITEMQUESIZE - 1);
        return;
    };
    if level.level_time - entry.time < 30 * 35 {
        return;
    }
    level.iquetail = (level.iquetail + 1) & (crate::level::ITEMQUESIZE - 1);

    let x = Fixed::from_int(entry.spawnpoint.x as i32);
    let y = Fixed::from_int(entry.spawnpoint.y as i32);
    let ss_idx = level.point_in_subsector(x, y);
    let sec_idx = level.subsectors.get(ss_idx).map(|s| s.sector).unwrap_or(0);
    let floorz = level.sectors[sec_idx].floor_height;

    // Spawn item fog (`MT_IFOG`) and play `sfx_itmbk` on that fog mobj
    // (`chocolate-doom/p_mobj.c:647-648`: `S_StartSound(mo, sfx_itmbk)`).
    let fog_idx = spawn_mobj(level, x, y, floorz, MobjType::MT_IFOG, rng);
    level.emit_mobj_sound(fog_idx, crate::sound::SfxId::Itmbk);

    if let Some(mobj_type) = level.tables.mobj_type_by_doomednum(entry.spawnpoint.kind) {
        let info = level.tables.mobjinfo[mobj_type as usize];
        let z = if (info.flags & crate::info::MF_SPAWNCEILING) != 0 {
            ONCEILINGZ
        } else {
            ONFLOORZ
        };
        let new_idx = spawn_mobj(level, x, y, z, mobj_type, rng);
        level.things[new_idx].spawnpoint = entry.spawnpoint;
        level.things[new_idx].angle =
            crate::tables::ANG45.wrapping_mul((entry.spawnpoint.angle / 45) as u32);
    }
}

/// Vanilla `P_SetMobjState` (`doom_og/p_mobj.c:54-84`).
///
/// Cycles through 0-tic states in a loop, invoking each state's action function.
/// Returns `false` if the mobj removed itself (`S_NULL`).
pub fn set_mobj_state(
    level: &mut Level,
    body: &mut PlayerBody,
    idx: usize,
    mut state: StateNum,
    rng: &mut DoomRng,
) -> bool {
    loop {
        if state == StateNum::S_NULL {
            level.things[idx].state = StateNum::S_NULL;
            remove_mobj(level, idx);
            return false;
        }

        let st = level.tables.states[state as usize];
        let fast_monsters = !level.compat.contains(CompatFlags::BOOM_BASE)
            && (level.fastparm || level.skill == 4);
        let tics = level.tables.state_tics(state, fast_monsters);
        {
            let mo = &mut level.things[idx];
            mo.state = state;
            mo.tics = tics;
            mo.sprite = st.sprite;
            mo.frame = st.frame;
        }

        if st.action != Action::None {
            dispatch_action(level, body, idx, st.action, rng);
        }

        if !level.things[idx].active {
            return false;
        }

        state = st.nextstate;
        if level.things[idx].tics != 0 {
            break;
        }
    }

    true
}

/// Vanilla `P_SetMobjState` (`doom_og/p_mobj.c:54-84`) for the player's own
/// `mobj_t` (`player->mo`), which Vudu stores in `PlayerBody` rather than in
/// `Level::things`. Cycles 0-tic states and runs state actions using the active
/// DeH tables.
pub fn set_player_state(
    level: &mut Level,
    body: &mut PlayerBody,
    mut state: StateNum,
    rng: &mut DoomRng,
) -> bool {
    loop {
        if state == StateNum::S_NULL {
            body.state = StateNum::S_NULL;
            body.tics = -1;
            return false;
        }
        let Some(st) = level.tables.states.get(state as usize).copied() else {
            body.state = StateNum::S_NULL;
            body.tics = -1;
            return false;
        };
        body.state = state;
        body.tics = st.tics;
        if st.action != Action::None {
            dispatch_player_action(level, body, st.action, rng);
        }
        state = st.nextstate;
        if body.tics != 0 {
            break;
        }
    }
    true
}

/// Player-mobj action dispatch (subset of `p_enemy.c` / `p_pspr.c` actions
/// that can be assigned to player states; state actions on `player->mo` take
/// the mobj pointer, not `player_t`).
fn dispatch_player_action(
    level: &mut Level,
    body: &mut PlayerBody,
    action: Action,
    _rng: &mut DoomRng,
) {
    use crate::intermission::ExitKind;
    match action {
        Action::A_BrainDie => level.exit_requested = Some(ExitKind::Normal),
        Action::A_Pain => {
            let sfx = level.tables.mobjinfo[MobjType::MT_PLAYER as usize].painsound;
            level.emit_sound(sfx, crate::sound::SoundOrigin::Player);
            body.pain_sound_tics = 0;
        }
        Action::A_XScream => {
            let sfx = body
                .pending_death_sfx
                .take()
                .unwrap_or(crate::sound::SfxId::Slop);
            level.emit_sound(sfx, crate::sound::SoundOrigin::Player);
            body.death_sound_tics = 0;
        }
        Action::A_PlayerScream => {
            let sfx = body.pending_death_sfx.take().unwrap_or_else(|| {
                if level.is_commercial && body.mobj_health < -50 {
                    crate::sound::SfxId::Pdiehi
                } else {
                    crate::sound::SfxId::Pldeth
                }
            });
            level.emit_sound(sfx, crate::sound::SoundOrigin::Player);
            body.death_sound_tics = 0;
        }
        Action::A_Fall => {
            // Vanilla clears `MF_SOLID`; Vudu's player collision/death path
            // already treats `PlayerState::Dead` as non-solid.
        }
        _ => {}
    }
}

/// Action dispatcher called from `set_mobj_state` (`doom_og/p_mobj.c:72`).
fn dispatch_action(
    level: &mut Level,
    body: &mut PlayerBody,
    idx: usize,
    action: Action,
    rng: &mut DoomRng,
) {
    use crate::enemy;
    match action {
        Action::A_Look => enemy::a_look(level, body, idx, rng),
        Action::A_Chase => enemy::a_chase(level, body, idx, rng),
        Action::A_FaceTarget => enemy::a_face_target(level, body, idx, rng),
        Action::A_PosAttack => enemy::a_pos_attack(level, body, idx, rng),
        Action::A_SPosAttack => enemy::a_spos_attack(level, body, idx, rng),
        Action::A_CPosAttack => enemy::a_cpos_attack(level, body, idx, rng),
        Action::A_CPosRefire => enemy::a_cpos_refire(level, body, idx, rng),
        Action::A_SpidRefire => enemy::a_spid_refire(level, body, idx, rng),
        Action::A_BspiAttack => enemy::a_bspi_attack(level, body, idx, rng),
        Action::A_TroopAttack => enemy::a_troop_attack(level, body, idx, rng),
        Action::A_SargAttack => enemy::a_sarg_attack(level, body, idx, rng),
        Action::A_HeadAttack => enemy::a_head_attack(level, body, idx, rng),
        Action::A_CyberAttack => enemy::a_cyber_attack(level, body, idx, rng),
        Action::A_BruisAttack => enemy::a_bruis_attack(level, body, idx, rng),
        Action::A_SkelMissile => enemy::a_skel_missile(level, body, idx, rng),
        Action::A_Tracer => enemy::a_tracer(level, body, idx, rng),
        Action::A_SkelWhoosh => enemy::a_skel_whoosh(level, body, idx, rng),
        Action::A_SkelFist => enemy::a_skel_fist(level, body, idx, rng),
        Action::A_FatRaise => enemy::a_fat_raise(level, body, idx, rng),
        Action::A_FatAttack1 => enemy::a_fat_attack1(level, body, idx, rng),
        Action::A_FatAttack2 => enemy::a_fat_attack2(level, body, idx, rng),
        Action::A_FatAttack3 => enemy::a_fat_attack3(level, body, idx, rng),
        Action::A_SkullAttack => enemy::a_skull_attack(level, body, idx, rng),
        Action::A_PainAttack => enemy::a_pain_attack(level, body, idx, rng),
        Action::A_PainDie => enemy::a_pain_die(level, body, idx, rng),
        Action::A_VileChase => enemy::a_vile_chase(level, body, idx, rng),
        Action::A_VileStart => enemy::a_vile_start(level, idx),
        Action::A_StartFire => enemy::a_start_fire(level, body, idx),
        Action::A_FireCrackle => enemy::a_fire_crackle(level, body, idx),
        Action::A_Fire => enemy::a_fire(level, body, idx),
        Action::A_VileTarget => enemy::a_vile_target(level, body, idx, rng),
        Action::A_VileAttack => enemy::a_vile_attack(level, body, idx, rng),
        Action::A_Scream => enemy::a_scream(level, idx, rng),
        Action::A_XScream => enemy::a_xscream(level, idx),
        Action::A_Pain => enemy::a_pain(level, idx),
        Action::A_Fall => enemy::a_fall(level, idx),
        Action::A_Hoof => enemy::a_hoof(level, body, idx, rng),
        Action::A_Metal => enemy::a_metal(level, body, idx, rng),
        Action::A_BabyMetal => enemy::a_baby_metal(level, body, idx, rng),
        Action::A_PlayerScream => enemy::a_player_scream(level, idx),
        Action::A_KeenDie => enemy::a_keen_die(level, idx),
        Action::A_BossDeath => enemy::a_boss_death(level, body, idx),
        Action::A_BrainAwake => enemy::a_brain_awake(level),
        Action::A_BrainPain => enemy::a_brain_pain(level),
        Action::A_BrainScream => enemy::a_brain_scream(level, body, idx, rng),
        Action::A_BrainExplode => enemy::a_brain_explode(level, body, idx, rng),
        Action::A_BrainDie => enemy::a_brain_die(level),
        Action::A_BrainSpit => enemy::a_brain_spit(level, body, idx, rng),
        Action::A_SpawnSound => enemy::a_spawn_sound(level, body, idx, rng),
        Action::A_SpawnFly => enemy::a_spawn_fly(level, body, idx, rng),
        Action::A_Explode => {
            let source = level.things[idx].target;
            crate::inter::radius_attack(level, body, TargetRef::Mobj(idx), source, 128, rng);
        }
        Action::A_BFGSpray => {
            crate::weapons::a_bfgspray(level, body, idx, rng);
        }
        _ => {}
    }
}

/// Vanilla `P_ExplodeMissile` (`doom_og/p_mobj.c:90-105`).
///
/// Preserves exact Vanilla RNG order: `set_mobj_state(deathstate)` (which runs
/// `A_Explode` for rockets) executes BEFORE `mo.tics -= P_Random() & 3`.
pub fn explode_missile_mobj(
    level: &mut Level,
    body: &mut PlayerBody,
    idx: usize,
    rng: &mut DoomRng,
) {
    if idx >= level.things.len() || !level.things[idx].active {
        return;
    }
    level.things[idx].momx = Fixed::ZERO;
    level.things[idx].momy = Fixed::ZERO;
    level.things[idx].momz = Fixed::ZERO;

    let mobj_type = level.things[idx].mobj_type;
    let info = level.tables.mobjinfo[mobj_type as usize];
    let deathstate = info.deathstate;
    let deathsound = info.deathsound;

    set_mobj_state(level, body, idx, deathstate, rng);

    if !level.things[idx].active {
        return;
    }

    let base_tics = level.things[idx].tics;
    let tics = base_tics - (level.p_random(rng, PrClass::PrExplode) & 3) as i32;
    level.things[idx].tics = tics.max(1);
    level.things[idx].flags &= !MF_MISSILE;

    if deathsound != SfxId::None {
        // Vanilla `P_ExplodeMissile` (`chocolate-doom/p_mobj.c:109-110`):
        // `S_StartSound(mo, mo->info->deathsound)` on the projectile mobj.
        // This replaces the projectile's launch sound (`S_StopSound(mo)`).
        level.emit_mobj_sound(idx, deathsound);
    }
}

/// Vanilla `P_XYMovement` (`doom_og/p_mobj.c:114-241`) for non-player mobjs.
pub fn xy_movement(
    level: &mut Level,
    body: &mut PlayerBody,
    idx: usize,
    rng: &mut DoomRng,
    cmds: &[crate::demo::TicCmd; crate::player::MAXPLAYERS],
) {
    let (momx, momy, flags) = {
        let mo = &level.things[idx];
        (mo.momx, mo.momy, mo.flags)
    };
    // Earlier Player 1/2/3/4 starts remain live `MT_PLAYER` mobjs with
    // `mobj->player` set in Vanilla. They use player movement semantics
    // (`P_XYMovement` slide-on-block and `player->cmd` friction check).
    let voodoo_owner = if level.things[idx].is_voodoo_doll {
        let kind = level.things[idx].spawnpoint.kind;
        Some(if (1..=4).contains(&kind) {
            (kind - 1) as usize
        } else {
            level.consoleplayer
        })
    } else {
        None
    };

    if momx.0 == 0 && momy.0 == 0 {
        if (flags & MF_SKULLFLY) != 0 {
            // The skull slammed into something (1-tic delayed clear on wall hit).
            let spawnstate = level.tables.mobjinfo[level.things[idx].mobj_type as usize].spawnstate;
            {
                let mo = &mut level.things[idx];
                mo.flags &= !MF_SKULLFLY;
                mo.momx = Fixed::ZERO;
                mo.momy = Fixed::ZERO;
                mo.momz = Fixed::ZERO;
            }
            set_mobj_state(level, body, idx, spawnstate, rng);
        }
        return;
    }

    let momx = Fixed(momx.0.clamp(-MAXMOVE.0, MAXMOVE.0));
    let momy = Fixed(momy.0.clamp(-MAXMOVE.0, MAXMOVE.0));
    level.things[idx].momx = momx;
    level.things[idx].momy = momy;

    let boom_move = level.compat.contains(CompatFlags::BOOM_MOVE);
    let oldx = level.things[idx].x;
    let oldy = level.things[idx].y;
    let mut xmove = momx.0;
    let mut ymove = momy.0;

    loop {
        let (ptryx, ptryy) = if xmove > MAXMOVE.0 / 2 || ymove > MAXMOVE.0 / 2 {
            let tx = Fixed(level.things[idx].x.0.wrapping_add(xmove / 2));
            let ty = Fixed(level.things[idx].y.0.wrapping_add(ymove / 2));
            xmove >>= 1;
            ymove >>= 1;
            (tx, ty)
        } else {
            let tx = Fixed(level.things[idx].x.0.wrapping_add(xmove));
            let ty = Fixed(level.things[idx].y.0.wrapping_add(ymove));
            xmove = 0;
            ymove = 0;
            (tx, ty)
        };

        let move_res = try_move_mobj(level, body, idx, ptryx, ptryy, true, rng);
        if !move_res.moved {
            if !level.things[idx].active {
                return;
            }
            if voodoo_owner.is_some() {
                // Vanilla `P_XYMovement`: `if (mo->player) P_SlideMove(mo)`.
                slide_move_mobj(level, body, idx, rng);
            } else if (level.things[idx].flags & MF_MISSILE) != 0 {
                // Hack to prevent missiles exploding against the sky.
                // Vanilla reads the global `ceilingline` here (`doom_og/p_map.c:63,230,400`,
                // `doom_og/p_mobj.c:176`), which a re-entrant `P_CheckPosition`
                // (e.g. infighting wake -> `A_Chase` -> `P_Move`) may have overwritten
                // after this move's own check returned early.
                if let Some(line_idx) = level.tmceilingline {
                    if let Some(back_sec) = level.lines[line_idx].back_sector {
                        let boom = level.compat.contains(CompatFlags::BOOM_MOVE);
                        let back_sky = level.sectors[back_sec].ceiling_is_sky;
                        let back_ceiling = level.sectors[back_sec].ceiling_height;
                        let mo_z = level.things[idx].z;
                        // Boom `P_MOBJ.C:210-221`: without
                        // `demo_compatibility` the sky hack only removes a
                        // missile when its z is above the back ceiling.
                        if crate::boom::boom_sky_missile_removed(
                            boom, back_sky, back_ceiling, mo_z,
                        ) {
                            remove_mobj(level, idx);
                            return;
                        }
                    }
                }
                explode_missile_mobj(level, body, idx, rng);
            } else {
                level.things[idx].momx = Fixed::ZERO;
                level.things[idx].momy = Fixed::ZERO;
            }
        }

        if !level.things[idx].active {
            return;
        }
        if xmove == 0 && ymove == 0 {
            break;
        }
    }

    // Slow down (friction)
    let no_momentum = boom_move
        && voodoo_owner.is_some_and(|pi| {
            (crate::player::pbody(level, body, pi).cheats & crate::cheats::CF_NOMOMENTUM) != 0
        });
    if no_momentum {
        // Boom debug option: no sliding at all.
        level.things[idx].momx = Fixed::ZERO;
        level.things[idx].momy = Fixed::ZERO;
        return;
    }
    let mo = &level.things[idx];
    if (mo.flags & (MF_MISSILE | MF_SKULLFLY)) != 0 {
        return; // no friction for missiles or charging skulls
    }
    if mo.z > mo.floorz {
        return; // no friction when airborne
    }
    if (mo.flags & MF_CORPSE) != 0 {
        // Do not stop sliding if halfway off a step with some momentum.
        if mo.momx.0 > FRACUNIT / 4
            || mo.momx.0 < -FRACUNIT / 4
            || mo.momy.0 > FRACUNIT / 4
            || mo.momy.0 < -FRACUNIT / 4
        {
            let sec_idx = level
                .subsectors
                .get(mo.subsector)
                .map(|ss| ss.sector)
                .unwrap_or(0);
            if mo.floorz != level.sectors[sec_idx].floor_height {
                return;
            }
        }
    }

    let (cur_momx, cur_momy) = (mo.momx, mo.momy);
    let cmd_stopped = match voodoo_owner {
        None => true,
        Some(pi) => {
            let c = &cmds[pi.min(crate::player::MAXPLAYERS - 1)];
            c.forward_move == 0 && c.side_move == 0
        }
    };
    if cur_momx > -STOPSPEED
        && cur_momx < STOPSPEED
        && cur_momy > -STOPSPEED
        && cur_momy < STOPSPEED
        && cmd_stopped
    {
        if boom_move {
            if let Some(pi) = voodoo_owner {
                // Boom `P_XYMovement` checks/sets `player->mo->state`, i.e. the
                // owning player's live mobj, not the voodoo doll mobj itself.
                let orig = body.player_index;
                if orig != pi {
                    crate::player::switch_active(level, body, pi);
                }
                if matches!(
                    body.state,
                    StateNum::S_PLAY_RUN1
                        | StateNum::S_PLAY_RUN2
                        | StateNum::S_PLAY_RUN3
                        | StateNum::S_PLAY_RUN4
                ) {
                    // Boom `P_XYMovement`: if in a walking frame, stop moving.
                    let _ = set_player_state(level, body, StateNum::S_PLAY, rng);
                }
                if orig != pi {
                    crate::player::switch_active(level, body, orig);
                }
            }
        }
        level.things[idx].momx = Fixed::ZERO;
        level.things[idx].momy = Fixed::ZERO;
    } else if boom_move {
        // Boom `P_XYMovement`: if stuck against a wall use normal friction,
        // otherwise apply the floor's stored friction and reset it.
        let friction = {
            let mo = &level.things[idx];
            if oldx == mo.x && oldy == mo.y {
                crate::boom::ORIG_FRICTION
            } else {
                mo.friction
            }
        };
        level.things[idx].momx = cur_momx.mul(friction);
        level.things[idx].momy = cur_momy.mul(friction);
        level.things[idx].friction = crate::boom::ORIG_FRICTION;
    } else {
        level.things[idx].momx = cur_momx.mul(FRICTION);
        level.things[idx].momy = cur_momy.mul(FRICTION);
    }
}

/// Vanilla `P_ZMovement` (`doom_og/p_mobj.c:246-349`) for non-player mobjs.
pub fn z_movement(level: &mut Level, body: &mut PlayerBody, idx: usize, rng: &mut DoomRng) {
    // Adjust height
    let momz = level.things[idx].momz;
    level.things[idx].z = Fixed(level.things[idx].z.0.wrapping_add(momz.0));

    let (flags, target) = {
        let mo = &level.things[idx];
        (mo.flags, mo.target)
    };

    // Float down/up towards target if too close
    if (flags & MF_FLOAT) != 0 && (flags & MF_SKULLFLY) == 0 && (flags & MF_INFLOAT) == 0 {
        if let Some(tref) = target {
            if let Some((tx, ty, tz)) = target_xyz(level, body, tref) {
                let mo = &mut level.things[idx];
                let dist = approx_distance(
                    Fixed(mo.x.0.wrapping_sub(tx.0)),
                    Fixed(mo.y.0.wrapping_sub(ty.0)),
                );
                let delta = (tz.0.wrapping_add(mo.height.0 >> 1)).wrapping_sub(mo.z.0);
                if delta < 0 && dist.0 < -(delta.wrapping_mul(3)) {
                    mo.z = Fixed(mo.z.0.wrapping_sub(FLOATSPEED.0));
                } else if delta > 0 && dist.0 < delta.wrapping_mul(3) {
                    mo.z = Fixed(mo.z.0.wrapping_add(FLOATSPEED.0));
                }
            }
        }
    }

    // Clip movement against floor
    if level.things[idx].z <= level.things[idx].floorz {
        // Hit the floor.
        // Ultimate Doom / Linux Doom 1.10 (cl3) negates momz for MF_SKULLFLY
        // before clamping negative momz to 0, so downward-charging skulls
        // bounce off the floor. Doom 2 v1.9 (cl2) has the buggy order from
        // `chocolate-doom/p_mobj.c:317-349`: the negation happens AFTER the
        // floor clamp, so a downward-charging skull's momz is already 0 and
        // stays 0 (no bounce). Gate on DOOM2_SPECIFIC.
        let doom2_soul = level.compat.contains(CompatFlags::DOOM2_SPECIFIC);
        if !doom2_soul && (level.things[idx].flags & MF_SKULLFLY) != 0 {
            level.things[idx].momz = Fixed(-level.things[idx].momz.0);
        }

        if level.things[idx].momz.0 < 0 {
            level.things[idx].momz = Fixed::ZERO;
        }
        level.things[idx].z = level.things[idx].floorz;

        // Doom 2 v1.9 bug-compat placement (`chocolate-doom/p_mobj.c:348-349`):
        // reverse momz after floor clipping (a no-op for a negative momz that
        // was just clamped to 0; still reverses positive momentum when a
        // rising floor catches a charging skull).
        if doom2_soul && (level.things[idx].flags & MF_SKULLFLY) != 0 {
            level.things[idx].momz = Fixed(-level.things[idx].momz.0);
        }

        if (level.things[idx].flags & MF_MISSILE) != 0 && (level.things[idx].flags & MF_NOCLIP) == 0
        {
            explode_missile_mobj(level, body, idx, rng);
            return;
        }
    } else if (level.things[idx].flags & MF_NOGRAVITY) == 0 {
        if level.things[idx].momz.0 == 0 {
            level.things[idx].momz = Fixed(-GRAVITY.0 * 2);
        } else {
            level.things[idx].momz = Fixed(level.things[idx].momz.0 - GRAVITY.0);
        }
    }

    // Clip movement against ceiling
    if level.things[idx].z.0.wrapping_add(level.things[idx].height.0) > level.things[idx].ceilingz.0
    {
        // Hit the ceiling
        if level.things[idx].momz.0 > 0 {
            level.things[idx].momz = Fixed::ZERO;
        }
        level.things[idx].z = Fixed(
            level.things[idx]
                .ceilingz
                .0
                .wrapping_sub(level.things[idx].height.0),
        );

        // Vanilla bug preserved: momz was already zeroed above, so ceiling does not bounce skulls.
        if (level.things[idx].flags & MF_SKULLFLY) != 0 {
            level.things[idx].momz = Fixed(-level.things[idx].momz.0);
        }

        if (level.things[idx].flags & MF_MISSILE) != 0 && (level.things[idx].flags & MF_NOCLIP) == 0
        {
            explode_missile_mobj(level, body, idx, rng);
        }
    }
}

/// Vanilla `P_NightmareRespawn` (`doom_og/p_mobj.c:357-409`).
///
/// Preserves all Vanilla quirks:
/// - Aborts (no telefrag) if `check_position_mobj` fails at the spawnpoint.
/// - Spawns `MT_TFOG` at old position and new position (each consumes 1 `P_Random()` for `lastlook`).
/// - Spawns replacement monster with NO tics randomization and NO `totalkills` increment.
/// - Sets `reactiontime = 18` and removes the old corpse.
pub fn nightmare_respawn(level: &mut Level, body: &mut PlayerBody, idx: usize, rng: &mut DoomRng) {
    let (spawnpoint, mobj_type, old_x, old_y, old_ss) = {
        let mo = &level.things[idx];
        (mo.spawnpoint, mo.mobj_type, mo.x, mo.y, mo.subsector)
    };

    let x = Fixed::from_int(spawnpoint.x as i32);
    let y = Fixed::from_int(spawnpoint.y as i32);

    // Something is occupying its position?
    if check_position_mobj(level, body, idx, x, y, rng).is_none() {
        return; // no respawn
    }

    // Spawn a teleport fog at old spot
    let old_sec = level.subsectors.get(old_ss).map(|ss| ss.sector).unwrap_or(0);
    let old_floor = level.sectors[old_sec].floor_height;
    let fog1_idx = spawn_mobj(level, old_x, old_y, old_floor, MobjType::MT_TFOG, rng);
    level.emit_mobj_sound(fog1_idx, SfxId::Telept);

    // Spawn a teleport fog at the new spot
    let new_ss = level.point_in_subsector(x, y);
    let new_sec = level.subsectors.get(new_ss).map(|ss| ss.sector).unwrap_or(0);
    let new_floor = level.sectors[new_sec].floor_height;
    let fog2_idx = spawn_mobj(level, x, y, new_floor, MobjType::MT_TFOG, rng);
    level.emit_mobj_sound(fog2_idx, SfxId::Telept);

    // Spawn the new monster
    let info = level.tables.mobjinfo[mobj_type as usize];
    let z = if (info.flags & MF_SPAWNCEILING) != 0 {
        ONCEILINGZ
    } else {
        ONFLOORZ
    };

    let new_idx = spawn_mobj(level, x, y, z, mobj_type, rng);
    {
        let mo = &mut level.things[new_idx];
        mo.spawnpoint = spawnpoint;
        mo.angle = ANG45.wrapping_mul((spawnpoint.angle / 45) as u32);
        if (spawnpoint.options & MTF_AMBUSH) != 0 {
            mo.flags |= MF_AMBUSH;
        }
        mo.reactiontime = 18;
    }

    // Remove the old monster
    remove_mobj(level, idx);
}

/// Vanilla `P_RunThinkers` (`doom_og/p_tick.c:101-122`).
///
/// Walks `level.thinker_order` in FIFO order using a `while i < len` loop so
/// thinkers appended mid-pass (e.g. monster projectiles, dropped items, puffs)
/// execute on the same tic, matching Vanilla `thinkercap` traversal.
pub fn run_thinkers(
    level: &mut Level,
    body: &mut PlayerBody,
    cmds: &[crate::demo::TicCmd; crate::player::MAXPLAYERS],
    rng: &mut DoomRng,
) {
    let leveltime = level.level_time as u32;
    let mut i = 0;
    while i < level.thinker_order.len() {
        match level.thinker_order[i] {
            ThinkerRef::Player(pi) => {
                let orig = body.player_index;
                crate::player::switch_active(level, body, pi);
                if body.player_index == pi {
                    body.xy_movement_in_level(&cmds[pi], level, rng);
                    if body.z != body.floorz || body.momz != Fixed::ZERO {
                        if let Some(sfx) = body.z_movement() {
                            level.emit_sound(sfx, crate::sound::SoundOrigin::Player);
                        }
                    }
                    // Vanilla `P_MobjThinker` (`p_mobj.c:441-449`): state
                    // cycling and action dispatch run after XY/Z movement.
                    if body.tics != -1 {
                        body.tics -= 1;
                        if body.tics == 0 {
                            let next = level
                                .tables
                                .states
                                .get(body.state as usize)
                                .map(|s| s.nextstate)
                                .unwrap_or(StateNum::S_NULL);
                            let _ = set_player_state(level, body, next, rng);
                        }
                    }
                }
                if body.player_index == pi && pi != level.consoleplayer {
                    level.sync_player_mirror(body);
                }
                crate::player::switch_active(level, body, orig);
            }
            ThinkerRef::Mobj(idx) => {
                if idx < level.things.len() && level.things[idx].active {
                    mobj_thinker(level, body, idx, leveltime, rng, cmds);
                }
            }
            ThinkerRef::Door(idx) => {
                crate::doors::tick_single_door(level, body, idx, rng);
            }
            ThinkerRef::Floor(idx) => {
                crate::specials::tick_single_floor(level, body, idx, rng);
            }
            ThinkerRef::Plat(idx) => {
                crate::specials::tick_single_plat(level, body, idx, rng);
            }
            ThinkerRef::Ceiling(idx) => {
                crate::specials::tick_single_ceiling(level, body, idx, rng);
            }
            ThinkerRef::Elevator(idx) => {
                crate::specials::tick_single_elevator(level, body, idx, rng);
            }
            ThinkerRef::Light(idx) => {
                crate::lights::tick_single_light_thinker(level, idx, rng);
            }
            ThinkerRef::Friction(idx) => {
                crate::boom::tick_friction(level, body, idx);
            }
            ThinkerRef::Scroll(idx) => {
                crate::boom::tick_scroll(level, body, idx);
            }
            ThinkerRef::Pusher(idx) => {
                crate::boom::tick_pusher(level, body, idx);
            }
            _ => {}
        }
        i += 1;
    }

    // Lazy removal of inactive thinkers while preserving exact FIFO order.
    level.thinker_order.retain(|t| match *t {
        ThinkerRef::Player(_pi) => true,
        ThinkerRef::Mobj(idx) => idx < level.things.len() && level.things[idx].active,
        ThinkerRef::Door(idx) => idx < level.doors.len() && level.doors[idx].active,
        ThinkerRef::Floor(idx) => idx < level.floors.len() && level.floors[idx].active,
        ThinkerRef::Plat(idx) => idx < level.plats.len() && level.plats[idx].active,
        ThinkerRef::Ceiling(idx) => idx < level.ceilings.len() && level.ceilings[idx].active,
        ThinkerRef::Elevator(idx) => idx < level.elevators.len() && level.elevators[idx].active,
        ThinkerRef::Friction(idx) => idx < level.friction_thinkers.len(),
        ThinkerRef::Scroll(idx) => idx < level.scrollers.len(),
        ThinkerRef::Pusher(idx) => idx < level.pushers.len(),
        _ => true,
    });
}

/// Vanilla `P_MobjThinker` (`doom_og/p_mobj.c:415-473`).
pub fn mobj_thinker(
    level: &mut Level,
    body: &mut PlayerBody,
    idx: usize,
    leveltime: u32,
    rng: &mut DoomRng,
    cmds: &[crate::demo::TicCmd; crate::player::MAXPLAYERS],
) {
    if idx >= level.things.len() || !level.things[idx].active {
        return;
    }
    // Momentum movement
    if level.things[idx].momx.0 != 0
        || level.things[idx].momy.0 != 0
        || (level.things[idx].flags & MF_SKULLFLY) != 0
    {
        xy_movement(level, body, idx, rng, cmds);
        if !level.things[idx].active {
            return;
        }
    }

    if level.things[idx].z != level.things[idx].floorz || level.things[idx].momz.0 != 0 {
        z_movement(level, body, idx, rng);
        if !level.things[idx].active {
            return;
        }
    }

    // Cycle through states, calling action functions at transitions
    if level.things[idx].tics != -1 {
        level.things[idx].tics -= 1;
        if level.things[idx].tics == 0 {
            let next = level.tables.states[level.things[idx].state as usize].nextstate;
            if !set_mobj_state(level, body, idx, next, rng) {
                return;
            }
        }
    } else {
        // Check for Nightmare respawn
        if (level.things[idx].flags & MF_COUNTKILL) == 0 {
            return;
        }
        if !level.respawnmonsters {
            return;
        }
        level.things[idx].movecount += 1;
        if level.things[idx].movecount < 12 * 35 {
            return;
        }
        if (leveltime & 31) != 0 {
            return;
        }
        if level.p_random(rng, PrClass::PrRespawn) > 4 {
            return;
        }
        nightmare_respawn(level, body, idx, rng);
    }
}

/// Resolve `(x, y, z)` of a `TargetRef`.
fn target_xyz(level: &Level, body: &PlayerBody, target: TargetRef) -> Option<(Fixed, Fixed, Fixed)> {
    match target {
        TargetRef::Player(pi) => Some((crate::player::pbody(level, body, pi).x, crate::player::pbody(level, body, pi).y, crate::player::pbody(level, body, pi).z)),
        TargetRef::Mobj(i) => {
            let mo = level.things.get(i)?;
            Some((mo.x, mo.y, mo.z))
        }
    }
}
