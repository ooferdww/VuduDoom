//! Vanilla Doom `p_inter.c` (`P_DamageMobj`, `P_KillMobj`) and `p_map.c` (`P_RadiusAttack`).

use crate::boom::PrClass;
use crate::compat::CompatFlags;
use crate::fixed::{Fixed, FRACBITS, FRACUNIT};
use crate::info::{MobjType, StateNum};
use crate::level::{point_to_angle, Level, MAPBLOCKSHIFT};
use crate::mobj::{set_mobj_state, spawn_mobj, ONFLOORZ};
use crate::player::{PlayerBody, PlayerState};
use crate::rng::DoomRng;
use crate::sight::check_sight_refs;
use crate::sound::SfxId;
use crate::tables::{fine_cosine, fine_sine, ANG180};
use crate::things::{
    TargetRef, MF_CORPSE, MF_COUNTKILL, MF_DROPOFF, MF_DROPPED, MF_FLOAT, MF_JUSTHIT, MF_NOCLIP,
    MF_NOGRAVITY, MF_SHOOTABLE, MF_SKULLFLY, MF_SOLID,
};
use crate::weapons::WP_CHAINSAW;

/// Owning player of an earlier player-start `MT_PLAYER` mobj (Vanilla "voodoo doll").
/// Earlier starts keep `mobj->player` pointing at their player after `P_SpawnPlayer`
/// replaces `player->mo`, so damage/death on them also applies to that player.
#[inline]
fn voodoo_owner(level: &Level, idx: usize) -> Option<usize> {
    let mo = level.things.get(idx)?;
    if !mo.is_voodoo_doll {
        return None;
    }
    let kind = mo.spawnpoint.kind;
    let owner = if (1..=4).contains(&kind) {
        (kind - 1) as usize
    } else {
        level.consoleplayer
    };
    (owner < crate::player::MAXPLAYERS && level.playeringame[owner]).then_some(owner)
}

/// Vanilla `p_inter.c:808-812`: a player's chainsaw kick does not thrust the victim.
#[inline]
fn source_is_chainsaw_player(level: &Level, body: &PlayerBody, source: Option<TargetRef>) -> bool {
    match source {
        Some(TargetRef::Player(si)) => {
            crate::player::pbody(level, body, si).weapons.ready_weapon == WP_CHAINSAW
        }
        _ => false,
    }
}

/// Vanilla `BASETHRESHOLD` (`p_local.h`): 100 tics (~3 seconds) before switching targets.
pub const BASETHRESHOLD: i32 = 100;

/// Vanilla `MAXRADIUS` (`p_local.h`): 32 * FRACUNIT.
const MAXRADIUS: i32 = 32 * FRACUNIT;

/// Resolve `(x, y, z)` of a `TargetRef`.
#[inline]
fn target_pos(level: &Level, body: &PlayerBody, tref: TargetRef) -> (Fixed, Fixed, Fixed) {
    match tref {
        TargetRef::Player(pi) => (crate::player::pbody(level, body, pi).x, crate::player::pbody(level, body, pi).y, crate::player::pbody(level, body, pi).z),
        TargetRef::Mobj(idx) => {
            let mo = &level.things[idx];
            (mo.x, mo.y, mo.z)
        }
    }
}

/// Vanilla `P_KillMobj` (`doom_og/p_inter.c:668-758`).
/// Wrapper: when the target is a non-active player, swap that player in as `body` first.
pub fn kill_mobj(
    level: &mut Level,
    body: &mut PlayerBody,
    source: Option<TargetRef>,
    target: TargetRef,
    rng: &mut DoomRng,
) {
    let orig = body.player_index;
    let target = match target {
        TargetRef::Mobj(mi) => match level.player_mobj.iter().position(|m| *m == Some(mi)) {
            Some(slot) => TargetRef::Player(slot),
            None => target,
        },
        t => t,
    };
    if let TargetRef::Player(pi) = target {
        if pi != orig {
            crate::player::switch_active(level, body, pi);
            kill_mobj_inner(level, body, source, target, rng);
            crate::player::switch_active(level, body, orig);
            return;
        }
    }
    kill_mobj_inner(level, body, source, target, rng);
}

fn kill_mobj_inner(
    level: &mut Level,
    body: &mut PlayerBody,
    source: Option<TargetRef>,
    target: TargetRef,
    rng: &mut DoomRng,
) {
    match target {
        TargetRef::Player(pi) => {
            // `P_KillMobj` clears the target mobj's `MF_SHOOTABLE`/`MF_SOLID`
            // flags unconditionally before the `target->player` block.
            body.mobj_shootable = false;
            // Vanilla `P_KillMobj` (`p_inter.c:683-706`): player kills credit
            // `source->player->frags[target->player]`; environment kills
            // (`source == NULL`) credit the dying player's own frag row.
            if let Some(TargetRef::Player(si)) = source {
                if si == body.player_index {
                    body.frags[pi] += 1;
                } else if let Some(sb) = level.pbodies[si].as_mut() {
                    sb.frags[pi] += 1;
                }
            } else if source.is_none() {
                body.frags[pi] += 1;
            }
            if body.player_state == PlayerState::Live {
                body.player_state = PlayerState::Dead;
                body.height = Fixed(body.height.0 >> 2);
                body.bob = Fixed::ZERO;
                body.weapons.ps_state =
                    body.weapons.downstate[body.weapons.ready_weapon.min(8)];
                body.weapons.ps_tics = 1;
                let (death_sfx, delay_tics) = if body.mobj_health < -100 {
                    (SfxId::Slop, 5)
                } else if body.mobj_health < -50 {
                    (SfxId::Pdiehi, 10)
                } else {
                    (SfxId::Pldeth, 10)
                };
                body.pending_death_sfx = Some(death_sfx);
                body.death_sound_tics = delay_tics;
                body.pain_sound_tics = 0;
                // `P_KillMobj` (`p_inter.c:719-725`): choose deathstate or
                // xdeathstate from the active DeH mobjinfo, and run
                // `P_SetMobjState` (including its immediate action/0-tic chain).
                let info = level.tables.mobjinfo[MobjType::MT_PLAYER as usize];
                let death_state = if body.mobj_health < -info.spawnhealth
                    && info.xdeathstate != StateNum::S_NULL
                {
                    info.xdeathstate
                } else {
                    info.deathstate
                };
                let _ = crate::mobj::set_player_state(level, body, death_state, rng);
            }
            // `P_KillMobj` (`p_inter.c:726`): `target->tics -= P_Random() & 3;`
            let r = level.p_random(rng, PrClass::PrKilltics);
            if body.player_state == PlayerState::Dead {
                body.tics -= (r & 3) as i32;
                if body.tics < 1 {
                    body.tics = 1;
                }
            }
        }
        TargetRef::Mobj(idx) => {
            if idx >= level.things.len() || !level.things[idx].active {
                return;
            }
            let voodoo = voodoo_owner(level, idx) == Some(body.player_index);
            let (mobj_type, flags, health, x, y) = {
                let mo = &mut level.things[idx];
                mo.flags &= !(MF_SHOOTABLE | MF_FLOAT | MF_SKULLFLY);
                if mo.mobj_type != MobjType::MT_SKULL {
                    mo.flags &= !MF_NOGRAVITY;
                }
                mo.flags |= MF_CORPSE | MF_DROPOFF;
                if voodoo {
                    // Vanilla `P_KillMobj`: `target->player` branch clears MF_SOLID.
                    mo.flags &= !MF_SOLID;
                }
                mo.height = Fixed(mo.height.0 >> 2);
                (mo.mobj_type, mo.flags, mo.health, mo.x, mo.y)
            };

            // Vanilla `p_inter.c:683-704`: in single-player (`!netgame`), all monster deaths
            // count toward player 0's killcount; in netgame, only player-sourced kills count.
            if (flags & MF_COUNTKILL) != 0 {
                if let Some(TargetRef::Player(si)) = source {
                    if si == body.player_index {
                        body.kill_count += 1;
                    } else if let Some(sb) = level.pbodies[si].as_mut() {
                        sb.kill_count += 1;
                    }
                    level.killcount += 1;
                } else if !level.netgame {
                    body.kill_count += 1;
                    level.killcount += 1;
                }
            }

            if voodoo {
                // Vanilla `P_KillMobj` source/target player frags and `target->player` death.
                if let Some(TargetRef::Player(si)) = source {
                    if si == body.player_index {
                        body.frags[body.player_index] += 1;
                    } else if let Some(sb) = level.pbodies[si].as_mut() {
                        sb.frags[body.player_index] += 1;
                    }
                } else if source.is_none() {
                    body.frags[body.player_index] += 1;
                }
                body.player_state = PlayerState::Dead;
                body.weapons.ps_state =
                    body.weapons.downstate[body.weapons.ready_weapon.min(8)];
                body.weapons.ps_tics = 1;
            }

            let info = level.tables.mobjinfo[mobj_type as usize];
            if health < -info.spawnhealth && info.xdeathstate != StateNum::S_NULL {
                set_mobj_state(level, body, idx, info.xdeathstate, rng);
            } else {
                set_mobj_state(level, body, idx, info.deathstate, rng);
            }

            if level.things[idx].active {
                let base_tics = level.things[idx].tics;
                let tics = base_tics - (level.p_random(rng, PrClass::PrKilltics) & 3) as i32;
                level.things[idx].tics = tics.max(1);
            } else {
                let _ = level.p_random(rng, PrClass::PrKilltics);
            }

            // Drop stuff (`p_inter.c:737-758`)
            let item = match mobj_type {
                MobjType::MT_WOLFSS | MobjType::MT_POSSESSED => MobjType::MT_CLIP,
                MobjType::MT_SHOTGUY => MobjType::MT_SHOTGUN,
                MobjType::MT_CHAINGUY => MobjType::MT_CHAINGUN,
                _ => return,
            };

            let dropped_idx = spawn_mobj(level, x, y, ONFLOORZ, item, rng);
            level.things[dropped_idx].flags |= MF_DROPPED;
        }
    }
}

/// Vanilla `P_DamageMobj` (`doom_og/p_inter.c:774-917`).
/// Wrapper: when the target is a non-active player, swap that player in as `body` first.
pub fn damage_mobj(
    level: &mut Level,
    body: &mut PlayerBody,
    target: TargetRef,
    inflictor: Option<TargetRef>,
    source: Option<TargetRef>,
    damage: i32,
    rng: &mut DoomRng,
) {
    let orig = body.player_index;
    let target = match target {
        TargetRef::Mobj(mi) => match level.player_mobj.iter().position(|m| *m == Some(mi)) {
            Some(slot) => TargetRef::Player(slot),
            None => target,
        },
        t => t,
    };
    // Vanilla voodoo-doll damage routes player-specific effects to the owning player.
    if let TargetRef::Mobj(mi) = target {
        if let Some(pi) = voodoo_owner(level, mi) {
            if pi != orig {
                crate::player::switch_active(level, body, pi);
                damage_mobj_inner(level, body, target, inflictor, source, damage, rng);
                level.sync_player_mirror_fields(body);
                crate::player::switch_active(level, body, orig);
            } else {
                damage_mobj_inner(level, body, target, inflictor, source, damage, rng);
                level.sync_player_mirror_fields(body);
            }
            return;
        }
    }
    if let TargetRef::Player(pi) = target {
        if pi != orig {
            crate::player::switch_active(level, body, pi);
            damage_mobj_inner(level, body, target, inflictor, source, damage, rng);
            level.sync_player_mirror_fields(body);
            crate::player::switch_active(level, body, orig);
            return;
        }
        damage_mobj_inner(level, body, target, inflictor, source, damage, rng);
        level.sync_player_mirror_fields(body);
        return;
    }
    damage_mobj_inner(level, body, target, inflictor, source, damage, rng);
}

fn damage_mobj_inner(
    level: &mut Level,
    body: &mut PlayerBody,
    target: TargetRef,
    inflictor: Option<TargetRef>,
    source: Option<TargetRef>,
    mut damage: i32,
    rng: &mut DoomRng,
) {
    match target {
        TargetRef::Player(_) => {
            // Vanilla `P_DamageMobj` (`p_inter.c:787-791`): check
            // `MF_SHOOTABLE` and `target->health` (player->mo), not
            // `player_t.health` (which can be clamped to 0 by voodoo damage).
            if !body.mobj_shootable || body.mobj_health <= 0 {
                return;
            }
            if level.skill == 0 {
                // `sk_baby`: take half damage in trainer mode
                damage >>= 1;
            }
            // Thrust calculation (`p_inter.c:806-832`)
            if let Some(inf) = inflictor {
                let is_player_chainsaw = source_is_chainsaw_player(level, body, source);
                if !crate::cheats::player_noclip(body) && !is_player_chainsaw {
                    let (inf_x, inf_y, inf_z) = target_pos(level, body, inf);
                    let mut ang = point_to_angle(inf_x, inf_y, body.x, body.y);
                    // Player mass = 100 -> `damage * (FRACUNIT >> 3) * 100 / 100`
                    // Must preserve 32-bit signed overflow (e.g. 10000-damage telefrag).
                    let mut thrust = Fixed(damage.wrapping_mul(FRACUNIT >> 3).wrapping_mul(100) / 100);

                    if damage < 40
                        && damage > body.mobj_health
                        && body.z.0 - inf_z.0 > 64 * FRACUNIT
                        && (level.p_random(rng, PrClass::PrDamagemobj) & 1) != 0
                    {
                        ang = ang.wrapping_add(ANG180);
                        thrust = Fixed(thrust.0.wrapping_mul(4));
                    }

                    body.momx += thrust.mul(fine_cosine(ang));
                    body.momy += thrust.mul(fine_sine(ang));
                }
            }

            // End of game hell hack (`sector->special == 11`)
            if level.compat.contains(CompatFlags::E1M8_HELL_HACK) {
                let ss = level.point_in_subsector(body.x, body.y);
                if let Some(sub) = level.subsectors.get(ss) {
                    if level.sectors[sub.sector].special == 11 && damage >= body.mobj_health {
                        damage = body.mobj_health - 1;
                    }
                }
            }

            // Ignore damage < 1000 with god mode or invulnerability; Boom
            // non-compatibility god mode blocks all damage (`P_INTER.C:758`).
            let immune = if level.compat.contains(CompatFlags::BOOM_AI) {
                crate::cheats::player_immune_to_damage_boom(
                    body,
                    damage,
                    level.boom.compatibility,
                )
            } else {
                crate::cheats::player_immune_to_damage(body, damage)
            };
            if immune {
                return;
            }

            if body.armortype != 0 {
                let mut saved = if body.armortype == 1 {
                    damage / 3
                } else {
                    damage / 2
                };
                if body.armorpoints <= saved {
                    saved = body.armorpoints;
                    body.armortype = 0;
                }
                body.armorpoints -= saved;
                damage -= saved;
            }

            // `p_inter.c:870-872`: player->health is clamped at 0.
            body.health = (body.health - damage).max(0);
            body.attacker = source;
            body.damagecount = (body.damagecount + damage).min(100);

            // `p_inter.c:887-892`: target->health (player->mo->health) drives
            // the kill check and death state/sound selection.
            let raw_health = body.mobj_health - damage;
            body.mobj_health = raw_health;
            if raw_health <= 0 {
                body.pain_sound_tics = 0;
                kill_mobj(level, body, source, TargetRef::Player(body.player_index), rng);
                return;
            }

            // `P_Random() < target->info->painchance` (player painchance = 255)
            let player_info = level.tables.mobjinfo[MobjType::MT_PLAYER as usize];
            if (level.p_random(rng, PrClass::PrPainchance) as i32) < player_info.painchance {
                // Vanilla `P_DamageMobj` (`p_inter.c:894-900`): enter painstate
                // via `P_SetMobjState`; `S_PLAY_PAIN` -> `S_PLAY_PAIN2` runs
                // `A_Pain` -> `sfx_plpain` on `player->mo`.
                body.pain_sound_tics = 4;
                let _ = crate::mobj::set_player_state(level, body, player_info.painstate, rng);
            }
            body.reactiontime = 0;
        }
        TargetRef::Mobj(idx) => {
            if idx >= level.things.len() || !level.things[idx].active {
                return;
            }
            if (level.things[idx].flags & MF_SHOOTABLE) == 0 || level.things[idx].health <= 0 {
                return;
            }
            let voodoo = voodoo_owner(level, idx) == Some(body.player_index);
            if voodoo && level.skill == 0 {
                // `sk_baby`: target->player non-null halves damage.
                damage >>= 1;
            }
            if (level.things[idx].flags & MF_SKULLFLY) != 0 {
                level.things[idx].momx = Fixed::ZERO;
                level.things[idx].momy = Fixed::ZERO;
                level.things[idx].momz = Fixed::ZERO;
            }

            let mobj_type = level.things[idx].mobj_type;
            let info = level.tables.mobjinfo[mobj_type as usize];

            // Thrust calculation (`p_inter.c:806-832`)
            if let Some(inf) = inflictor {
                let is_noclip = (level.things[idx].flags & MF_NOCLIP) != 0;
                let is_player_chainsaw = source_is_chainsaw_player(level, body, source);
                if !is_noclip && !is_player_chainsaw {
                    let (inf_x, inf_y, inf_z) = target_pos(level, body, inf);
                    let (tx, ty, tz, thp) = {
                        let mo = &level.things[idx];
                        (mo.x, mo.y, mo.z, mo.health)
                    };
                    let mut ang = point_to_angle(inf_x, inf_y, tx, ty);
                    let mass = info.mass.max(1);
                    let mut thrust = Fixed(damage.wrapping_mul(FRACUNIT >> 3).wrapping_mul(100) / mass);

                    if damage < 40
                        && damage > thp
                        && tz.0 - inf_z.0 > 64 * FRACUNIT
                        && (level.p_random(rng, PrClass::PrDamagemobj) & 1) != 0
                    {
                        ang = ang.wrapping_add(ANG180);
                        thrust = Fixed(thrust.0.wrapping_mul(4));
                    }

                    level.things[idx].momx += thrust.mul(fine_cosine(ang));
                    level.things[idx].momy += thrust.mul(fine_sine(ang));
                }
            }

            if voodoo {
                // Vanilla `P_DamageMobj` player-specific block for `target->player`.
                if level.compat.contains(CompatFlags::E1M8_HELL_HACK) {
                    let ss = level.point_in_subsector(level.things[idx].x, level.things[idx].y);
                    if let Some(sub) = level.subsectors.get(ss) {
                        if level.sectors[sub.sector].special == 11
                            && damage >= level.things[idx].health
                        {
                            damage = level.things[idx].health - 1;
                        }
                    }
                }
                let immune = if level.compat.contains(CompatFlags::BOOM_AI) {
                    crate::cheats::player_immune_to_damage_boom(
                        body,
                        damage,
                        level.boom.compatibility,
                    )
                } else {
                    crate::cheats::player_immune_to_damage(body, damage)
                };
                if immune {
                    return;
                }
                if body.armortype != 0 {
                    let mut saved = if body.armortype == 1 {
                        damage / 3
                    } else {
                        damage / 2
                    };
                    if body.armorpoints <= saved {
                        saved = body.armorpoints;
                        body.armortype = 0;
                    }
                    body.armorpoints -= saved;
                    damage -= saved;
                }
                let raw_health = body.health - damage;
                body.health = raw_health.max(0);
                body.attacker = source;
                body.damagecount = (body.damagecount + damage).min(100);
            }

            // Do the damage
            level.things[idx].health -= damage;
            if level.things[idx].health <= 0 {
                kill_mobj(level, body, source, TargetRef::Mobj(idx), rng);
                return;
            }

            // Pain RNG: LHS `P_Random() < painchance` ALWAYS executes even when `painchance == 0`
            // or `MF_SKULLFLY` is set (`p_inter.c:894-900`).
            let r = level.p_random(rng, PrClass::PrPainchance) as i32;
            if r < info.painchance && (level.things[idx].flags & MF_SKULLFLY) == 0 {
                level.things[idx].flags |= MF_JUSTHIT;
                set_mobj_state(level, body, idx, info.painstate, rng);
            }

            if !level.things[idx].active {
                return;
            }

            level.things[idx].reactiontime = 0;

            // Infighting target switch (`p_inter.c:904-915`)
            let source_is_vile = matches!(
                source,
                Some(TargetRef::Mobj(si)) if level.things[si].mobj_type == MobjType::MT_VILE
            );
            if (level.things[idx].threshold == 0 || mobj_type == MobjType::MT_VILE)
                && source.is_some()
                && source != Some(TargetRef::Mobj(idx))
                && !source_is_vile
            {
                if level.compat.contains(CompatFlags::BOOM_AI) {
                    let lastenemy = level.things[idx].lastenemy;
                    let remember_old_target = match lastenemy {
                        None => true,
                        Some(le) => {
                            let last_is_player = match le {
                                TargetRef::Player(_) => true,
                                TargetRef::Mobj(li) => level
                                    .player_mobj
                                    .iter()
                                    .any(|m| *m == Some(li))
                                    || level
                                        .things
                                        .get(li)
                                        .is_some_and(|mo| mo.is_voodoo_doll),
                            };
                            let last_health = match le {
                                TargetRef::Player(pi) => {
                                    crate::player::pbody(level, body, pi).mobj_health
                                }
                                TargetRef::Mobj(li) => {
                                    level.things.get(li).map(|mo| mo.health).unwrap_or(0)
                                }
                            };
                            !last_is_player || last_health <= 0
                        }
                    };
                    if remember_old_target {
                        let old_target = level.things[idx].target;
                        level.things[idx].lastenemy = old_target;
                    }
                }
                level.things[idx].target = source;
                level.things[idx].threshold = BASETHRESHOLD;
                if level.things[idx].state == info.spawnstate
                    && info.seestate != StateNum::S_NULL
                {
                    set_mobj_state(level, body, idx, info.seestate, rng);
                }
            }
        }
    }
}

/// Vanilla `P_RadiusAttack` + `PIT_RadiusAttack` (`doom_og/p_map.c:1164-1233`).
///
/// Iterates blockmap cells `y = yl..=yh` (outer), `x = xl..=xh` (inner).
/// `MT_CYBORG` and `MT_SPIDER` are immune to splash damage.
pub fn radius_attack(
    level: &mut Level,
    body: &mut PlayerBody,
    spot: TargetRef,
    source: Option<TargetRef>,
    damage: i32,
    rng: &mut DoomRng,
) {
    let (spot_x, spot_y, _) = target_pos(level, body, spot);
    // Vanilla `P_RadiusAttack` (`p_map.c:1221`): `dist = (damage + MAXRADIUS) << FRACBITS;`
    // `MAXRADIUS` is already `32 * FRACUNIT`, so shifting left by `FRACBITS` overflows
    // `MAXRADIUS` out of 32 bits, leaving `damage << FRACBITS`.
    let dist = damage.wrapping_add(MAXRADIUS).wrapping_shl(FRACBITS as u32);

    let yh = (spot_y.0 + dist - level.blockmap.orgy.0) >> MAPBLOCKSHIFT;
    let yl = (spot_y.0 - dist - level.blockmap.orgy.0) >> MAPBLOCKSHIFT;
    let xh = (spot_x.0 + dist - level.blockmap.orgx.0) >> MAPBLOCKSHIFT;
    let xl = (spot_x.0 - dist - level.blockmap.orgx.0) >> MAPBLOCKSHIFT;

    for by in yl..=yh {
        if by < 0 || by >= level.blockmap.height {
            continue;
        }
        for bx in xl..=xh {
            if bx < 0 || bx >= level.blockmap.width {
                continue;
            }

            let bidx = (by as usize) * (level.blockmap.width as usize) + (bx as usize);
            let mut cur = level.blocklinks[bidx];
            while let Some(thing_idx) = cur {
                if thing_idx == crate::level::PLAYER_BLOCK_ID {
                    // Sentinel = console player (may be stashed in `level.pbodies`).
                    let ci = level.consoleplayer;
                    let cb = *crate::player::pbody(level, body, ci);
                    if cb.mobj_alive() {
                        let dx = (cb.x.0 - spot_x.0).wrapping_abs();
                        let dy = (cb.y.0 - spot_y.0).wrapping_abs();
                        let d = ((dx.max(dy) - cb.radius.0) >> FRACBITS).max(0);
                        if d < damage && check_sight_refs(level, body, TargetRef::Player(ci), spot) {
                            damage_mobj(
                                level,
                                body,
                                TargetRef::Player(ci),
                                Some(spot),
                                source,
                                damage - d,
                                rng,
                            );
                        }
                    }
                    cur = level.player_bnext;
                    continue;
                }
                let (active, flags, mobj_type, tx, ty, radius) = {
                    let mo = &level.things[thing_idx];
                    (mo.active, mo.flags, mo.mobj_type, mo.x, mo.y, mo.radius)
                };

                if active
                    && (flags & MF_SHOOTABLE) != 0
                    && mobj_type != MobjType::MT_CYBORG
                    && mobj_type != MobjType::MT_SPIDER
                {
                    let dx = (tx.0 - spot_x.0).wrapping_abs();
                    let dy = (ty.0 - spot_y.0).wrapping_abs();
                    let d = ((dx.max(dy) - radius.0) >> FRACBITS).max(0);
                    if d < damage {
                        let tref = TargetRef::Mobj(thing_idx);
                        if check_sight_refs(level, body, tref, spot) {
                            damage_mobj(level, body, tref, Some(spot), source, damage - d, rng);
                        }
                    }
                }
                // Vanilla `P_BlockThingsIterator` (`p_maputl.c:309`) reads `mobj->bnext` AFTER
                // `PIT_RadiusAttack` returns; if `damage_mobj` woke a monster and `A_Chase`
                // relinked it to the head of `blocklinks[bidx]`, iteration continues from its
                // new `bnext`.
                cur = level.block_next(thing_idx);
            }
        }
    }
}
