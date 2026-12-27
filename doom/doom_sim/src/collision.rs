use doom_wad::map::{ML_BLOCKING, ML_TWOSIDED};

use crate::boom::PrClass;
use crate::compat::CompatFlags;
use crate::fixed::{Fixed, FRACBITS, FRACUNIT};
use crate::level::{
    approx_distance, box_on_line_side, intercept_vector, point_on_divline_side,
    point_on_line_side, point_to_angle, DivLine, Level, LineDef, SlopeType, BOXBOTTOM,
    BOXLEFT, BOXRIGHT, BOXTOP, MAPBLOCKSHIFT, MAPBLOCKSIZE, MAPBTOFRAC,
};
use crate::player::{PlayerBody, FRICTION, MAXMOVE, STOPSPEED};
use crate::rng::DoomRng;
use crate::specials::{cross_special_line, shoot_special_line};
use crate::tables::{fine_cosine, fine_sine, ANG180, ANG45, ANG90};
use crate::things::{MobjType, TargetRef, MF_SHOOTABLE, MF_SOLID, MF_SPECIAL};

pub const MAX_STEP_HEIGHT: Fixed = Fixed(24 * FRACUNIT);
pub const MAXRADIUS: i32 = 32 * FRACUNIT;

#[derive(Debug, Clone)]
pub struct PositionCheck {
    pub floorz: Fixed,
    pub ceilingz: Fixed,
    pub dropoffz: Fixed,
    pub spechit: Vec<usize>,
}

/// Vanilla `P_CheckPosition` (`PIT_CheckThing` + `PIT_CheckLine`, `p_map.c`).
pub fn check_position(
    level: &mut Level,
    body: Option<&mut PlayerBody>,
    x: Fixed,
    y: Fixed,
    radius: Fixed,
) -> Option<PositionCheck> {
    check_position_inner(level, body, x, y, radius, None, false)
}

/// Boom `G_CheckSpot` temporarily sets `MF_SOLID` on the respawning player's
/// mobj around `P_CheckPosition` (`G_GAME.C:940-942`), so a dead corpse mover
/// still collides with solid things under modern `PIT_CheckThing`.
pub fn check_position_forced_solid(
    level: &mut Level,
    body: Option<&mut PlayerBody>,
    x: Fixed,
    y: Fixed,
    radius: Fixed,
) -> Option<PositionCheck> {
    check_position_inner(level, body, x, y, radius, None, true)
}

/// Vanilla `P_CheckPosition` for `MF_MISSILE`: checks Z-overlap against things (`p_map.c:250`).
pub fn check_missile_position(
    level: &mut Level,
    x: Fixed,
    y: Fixed,
    z: Fixed,
    radius: Fixed,
    height: Fixed,
) -> Option<PositionCheck> {
    check_position_inner(level, None, x, y, radius, Some((z, height)), false)
}

fn check_position_inner_raw(
    level: &mut Level,
    body: Option<&mut PlayerBody>,
    x: Fixed,
    y: Fixed,
    radius: Fixed,
    missile_z: Option<(Fixed, Fixed)>,
    force_mover_solid: bool,
) -> (bool, PositionCheck) {
    let mut tmbbox = [
        y + radius, // BOXTOP
        y - radius, // BOXBOTTOM
        x - radius, // BOXLEFT
        x + radius, // BOXRIGHT
    ];

    let ss_idx = level.point_in_subsector(x, y);
    let sec_idx = level.subsectors.get(ss_idx).map(|s| s.sector).unwrap_or(0);
    let base_sec = &level.sectors[sec_idx];

    let mut tmfloorz = base_sec.floor_height;
    let mut tmdropoffz = base_sec.floor_height;
    let mut tmceilingz = base_sec.ceiling_height;
    let mut ceilingline: Option<usize> = None;
    let mut mirrored_ceilingline: Option<usize> = None;
    let mut spechit = Vec::new();
    level.tmthing = None;
    level.tmceilingline = None;

    let valid = level.next_valid_count();
    let boom_move = level.compat.contains(CompatFlags::BOOM_MOVE);
    // `P_KillMobj` clears MF_SOLID on player death; under Boom's modern
    // `PIT_CheckThing` branch a non-solid mover (sliding corpse) passes solid
    // things and does not block the console body. Vanilla ignores mover flags.
    let player_mover_solid =
        force_mover_solid || body.as_deref().map_or(true, |b| b.mobj_shootable);

    // Vanilla `P_CheckPosition` (`doom_og/p_map.c:412-413`): a no-clip player
    // returns the containing subsector's floor/ceiling without touching things or lines.
    let player_noclip = body
        .as_deref()
        .is_some_and(crate::cheats::player_noclip);
    if player_noclip {
        return (
            true,
            PositionCheck {
                floorz: tmfloorz,
                ceilingz: tmceilingz,
                dropoffz: tmdropoffz,
                spechit: Vec::new(),
            },
        );
    }

    // Check things first (extended by MAXRADIUS, matching `P_CheckPosition`).
    let txl = (tmbbox[BOXLEFT].0 - level.blockmap.orgx.0 - MAXRADIUS) >> MAPBLOCKSHIFT;
    let txh = (tmbbox[BOXRIGHT].0 - level.blockmap.orgx.0 + MAXRADIUS) >> MAPBLOCKSHIFT;
    let tyl = (tmbbox[BOXBOTTOM].0 - level.blockmap.orgy.0 - MAXRADIUS) >> MAPBLOCKSHIFT;
    let tyh = (tmbbox[BOXTOP].0 - level.blockmap.orgy.0 + MAXRADIUS) >> MAPBLOCKSHIFT;

    let mut ok_pos = true;
    let mut body_opt = body;
    'things: for bx in txl..=txh {
        if bx < 0 || bx >= level.blockmap.width {
            continue;
        }
        for by in tyl..=tyh {
            if by < 0 || by >= level.blockmap.height {
                continue;
            }
            let bidx = (by as usize) * (level.blockmap.width as usize) + (bx as usize);
            let mut cur = level.blocklinks[bidx];
            while let Some(thing_idx) = cur {
                if thing_idx == crate::level::PLAYER_BLOCK_ID {
                    cur = level.player_bnext;
                    // A non-console player mover is blocked by the (stashed) console player.
                    // Dead players have `MF_SOLID` cleared in Vanilla, so a corpse never blocks.
                    if let Some(b) = body_opt.as_deref() {
                        if b.player_index != level.consoleplayer && missile_z.is_none() {
                            if let Some(cb) = level.pbodies[level.consoleplayer] {
                                if !cb.mobj_alive()
                                    || (boom_move
                                        && (crate::cheats::player_noclip(&cb)
                                            || !player_mover_solid))
                                {
                                    continue;
                                }
                                let bd = cb.radius.0 + radius.0;
                                if (cb.x.0 - x.0).wrapping_abs() < bd && (cb.y.0 - y.0).wrapping_abs() < bd {
                                    ok_pos = false;
                                    break 'things;
                                }
                            }
                        }
                    }
                    continue;
                }
                let thing = level.things[thing_idx];
                cur = thing.bnext;
                if !thing.active {
                    continue;
                }
                // A player's own mirror mobj never blocks itself (`tmthing == thing`).
                if let Some(b) = body_opt.as_deref() {
                    if level.player_mobj.get(b.player_index).copied().flatten() == Some(thing_idx) {
                        continue;
                    }
                }
                if (thing.flags & (MF_SOLID | MF_SPECIAL | MF_SHOOTABLE)) == 0 {
                    continue;
                }
                let blockdist = thing.radius.0 + radius.0;
                if (thing.x.0 - x.0).wrapping_abs() >= blockdist
                    || (thing.y.0 - y.0).wrapping_abs() >= blockdist
                {
                    continue;
                }
                if let Some((mz, mh)) = missile_z {
                    // Vanilla `PIT_CheckThing` (`p_map.c:250`): missile overhead / underneath
                    if mz > thing.z + thing.height || mz + mh < thing.z {
                        continue;
                    }
                    if (thing.flags & MF_SHOOTABLE) != 0 || (thing.flags & MF_SOLID) != 0 {
                        ok_pos = false;
                        break 'things;
                    }
                    continue;
                }
                if (thing.flags & MF_SPECIAL) != 0 {
                    let solid = (thing.flags & MF_SOLID) != 0;
                    if let Some(b) = body_opt.as_deref_mut() {
                        let (picked, sfx) = if level
                            .compat
                            .contains(CompatFlags::BOOM_ITEMS_WEAPONS)
                        {
                            crate::boom::touch_special_thing_boom(
                                &thing,
                                b,
                                &level.tables,
                                level.is_commercial,
                                level.skill,
                                level.netgame,
                                level.deathmatch,
                            )
                        } else {
                            crate::things::touch_special_thing_net(
                                &thing,
                                b,
                                &level.tables,
                                level.skill,
                                level.netgame,
                                level.deathmatch,
                            )
                        };
                        if let Some(sfx) = sfx {
                            level.emit_sound(sfx, crate::sound::SoundOrigin::Global);
                        }
                        if picked {
                            crate::mobj::remove_mobj(level, thing_idx);
                        }
                    }
                    if solid {
                        ok_pos = false;
                        break 'things;
                    }
                    continue;
                }
                if (thing.flags & MF_SOLID) != 0 {
                    let blocks = if boom_move {
                        let mover_flags = if player_mover_solid { MF_SOLID } else { 0 };
                        crate::boom::boom_thing_blocks(mover_flags, thing.flags)
                    } else {
                        true
                    };
                    if blocks {
                        ok_pos = false;
                        break 'things;
                    }
                }
            }
        }
    }

    if ok_pos {
        let spechit_emulate = level.overrun_spechit_emulate;
        let xl = (tmbbox[BOXLEFT].0 - level.blockmap.orgx.0) >> MAPBLOCKSHIFT;
        let xh = (tmbbox[BOXRIGHT].0 - level.blockmap.orgx.0) >> MAPBLOCKSHIFT;
        let yl = (tmbbox[BOXBOTTOM].0 - level.blockmap.orgy.0) >> MAPBLOCKSHIFT;
        let yh = (tmbbox[BOXTOP].0 - level.blockmap.orgy.0) >> MAPBLOCKSHIFT;

        'lines: for bx in xl..=xh {
            for by in yl..=yh {
                let ok = level.block_lines_iter(bx, by, valid, |line_idx, ld, sectors| {
                    if tmbbox[BOXRIGHT] <= ld.bbox[BOXLEFT]
                        || tmbbox[BOXLEFT] >= ld.bbox[BOXRIGHT]
                        || tmbbox[BOXTOP] <= ld.bbox[BOXBOTTOM]
                        || tmbbox[BOXBOTTOM] >= ld.bbox[BOXTOP]
                    {
                        return true;
                    }
                    if box_on_line_side(&tmbbox, ld) != -1 {
                        return true;
                    }
                    if ld.back_sector.is_none() || (ld.flags & ML_BLOCKING) != 0 {
                        return false;
                    }

                    let front = &sectors[ld.front_sector.unwrap()];
                    let back = &sectors[ld.back_sector.unwrap()];
                    let opentop = front.ceiling_height.min(back.ceiling_height);
                    let (openbottom, lowfloor) = if front.floor_height > back.floor_height {
                        (front.floor_height, back.floor_height)
                    } else {
                        (back.floor_height, front.floor_height)
                    };

                    if opentop < tmceilingz {
                        tmceilingz = opentop;
                        ceilingline = Some(line_idx);
                    }
                    if openbottom > tmfloorz {
                        tmfloorz = openbottom;
                    }
                    if lowfloor < tmdropoffz {
                        tmdropoffz = lowfloor;
                    }
                    if ld.special != 0 {
                        spechit.push(line_idx);
                        // Vanilla `spechit[8]` (`MAXSPECIALCROSS = 8`) overrun emulation
                        // (`prboom2/src/g_overflow.c:SpechitOverrun`):
                        // entries 9..=12 clobber `tmbbox[0..=3]`.
                        if spechit_emulate
                            && !boom_move
                            && spechit.len() >= 9
                            && spechit.len() <= 12
                        {
                            let addr = 0x01C0_9C98u32
                                .wrapping_add((line_idx as u32).wrapping_mul(0x3E))
                                as i32;
                            tmbbox[spechit.len() - 9] = Fixed(addr);
                        }
                    }
                    true
                });
                if ceilingline != mirrored_ceilingline {
                    if ceilingline.is_some() {
                        level.tmceilingline = ceilingline;
                    }
                    mirrored_ceilingline = ceilingline;
                }
                if !ok {
                    ok_pos = false;
                    break 'lines;
                }
            }
        }
    }

    (
        ok_pos,
        PositionCheck {
            floorz: tmfloorz,
            ceilingz: tmceilingz,
            dropoffz: tmdropoffz,
            spechit,
        },
    )
}

fn check_position_inner(
    level: &mut Level,
    body: Option<&mut PlayerBody>,
    x: Fixed,
    y: Fixed,
    radius: Fixed,
    missile_z: Option<(Fixed, Fixed)>,
    force_mover_solid: bool,
) -> Option<PositionCheck> {
    let (ok, pos) = check_position_inner_raw(
        level,
        body,
        x,
        y,
        radius,
        missile_z,
        force_mover_solid,
    );
    if ok { Some(pos) } else { None }
}

/// Vanilla `P_TryMove` for a player body (`p_map.c`).
pub fn try_move(
    body: &mut PlayerBody,
    level: &mut Level,
    x: Fixed,
    y: Fixed,
    rng: &mut DoomRng,
) -> bool {
    let radius = body.radius;
    let Some(pos) = check_position(level, Some(body), x, y, radius) else {
        return false;
    };
    let noclip = crate::cheats::player_noclip(body);

    if !noclip {
        if pos.ceilingz - pos.floorz < body.height {
            return false; // doesn't fit
        }
        if pos.ceilingz - body.z < body.height {
            return false; // ceiling too low for current z
        }
        if pos.floorz - body.z > MAX_STEP_HEIGHT {
            return false; // too big a step up
        }
    }

    let oldx = body.x;
    let oldy = body.y;
    body.floorz = pos.floorz;
    body.ceilingz = pos.ceilingz;
    level.player_unlink(body.player_index);
    body.x = x;
    body.y = y;
    level.player_link(body);

    if !noclip {
        // Vanilla `P_TryMove` (`doom_og/p_map.c:502`) walks `while (numspechit--)`
        // and `P_TeleportMove` (`doom_og/p_map.c:152`) resets `numspechit = 0`, so
        // a teleport special in the loop truncates the remaining special lines.
        level.spechit_reset = false;
        for &line_idx in pos.spechit.iter().rev() {
            let ld = level.lines[line_idx];
            let side = point_on_line_side(body.x, body.y, &ld);
            let oldside = point_on_line_side(oldx, oldy, &ld);
            if side != oldside && ld.special != 0 {
                if cross_special_line(level, body, line_idx, oldside, rng)
                    || level.spechit_reset
                {
                    break;
                }
            }
        }
    }

    true
}

/// Vanilla `P_ThingHeightClip` (`p_map.c`): updates `floorz`/`ceilingz` and pulls `z` with the floor.
/// Returns `false` if the body no longer fits (`ceilingz - floorz < height`).
pub fn thing_height_clip(body: &mut PlayerBody, level: &mut Level) -> bool {
    let onfloor = body.z == body.floorz;

    // Vanilla `P_ThingHeightClip` (`p_map.c:536-540`): ignores `P_CheckPosition`
    // return value and unconditionally applies `tmfloorz`/`tmceilingz`.
    let (bx, by, br) = (body.x, body.y, body.radius);
    let (_, pos) = check_position_inner_raw(level, Some(body), bx, by, br, None, false);
    body.floorz = pos.floorz;
    body.ceilingz = pos.ceilingz;

    if onfloor {
        body.z = body.floorz;
    } else if body.z + body.height > body.ceilingz {
        body.z = body.ceilingz - body.height;
    }

    body.ceilingz - body.floorz >= body.height
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct LineIntercept {
    pub(crate) frac: Fixed,
    pub(crate) line_idx: usize,
}

/// Vanilla `P_PathTraverse` (`PT_ADDLINES`) (`p_maputl.c`).
pub(crate) fn collect_line_intercepts(
    level: &mut Level,
    mut x1: Fixed,
    mut y1: Fixed,
    x2: Fixed,
    y2: Fixed,
) -> Vec<LineIntercept> {
    let valid = level.next_valid_count();
    let orgx = level.blockmap.orgx.0;
    let orgy = level.blockmap.orgy.0;

    if ((x1.0 - orgx) & (MAPBLOCKSIZE - 1)) == 0 {
        x1 = Fixed(x1.0 + FRACUNIT);
    }
    if ((y1.0 - orgy) & (MAPBLOCKSIZE - 1)) == 0 {
        y1 = Fixed(y1.0 + FRACUNIT);
    }

    let trace = DivLine {
        x: x1,
        y: y1,
        dx: x2 - x1,
        dy: y2 - y1,
    };

    let rx1 = x1.0 - orgx;
    let ry1 = y1.0 - orgy;
    let xt1 = rx1 >> MAPBLOCKSHIFT;
    let yt1 = ry1 >> MAPBLOCKSHIFT;

    let rx2 = x2.0 - orgx;
    let ry2 = y2.0 - orgy;
    let xt2 = rx2 >> MAPBLOCKSHIFT;
    let yt2 = ry2 >> MAPBLOCKSHIFT;

    let (mapxstep, partial_y, ystep) = if xt2 > xt1 {
        (
            1,
            Fixed(FRACUNIT - ((rx1 >> MAPBTOFRAC) & (FRACUNIT - 1))),
            Fixed(ry2 - ry1).div(Fixed((rx2 - rx1).wrapping_abs())),
        )
    } else if xt2 < xt1 {
        (
            -1,
            Fixed((rx1 >> MAPBTOFRAC) & (FRACUNIT - 1)),
            Fixed(ry2 - ry1).div(Fixed((rx2 - rx1).wrapping_abs())),
        )
    } else {
        (0, Fixed(FRACUNIT), Fixed(256 * FRACUNIT))
    };
    let mut yintercept = Fixed(ry1 >> MAPBTOFRAC) + partial_y.mul(ystep);

    let (mapystep, partial_x, xstep) = if yt2 > yt1 {
        (
            1,
            Fixed(FRACUNIT - ((ry1 >> MAPBTOFRAC) & (FRACUNIT - 1))),
            Fixed(rx2 - rx1).div(Fixed((ry2 - ry1).wrapping_abs())),
        )
    } else if yt2 < yt1 {
        (
            -1,
            Fixed((ry1 >> MAPBTOFRAC) & (FRACUNIT - 1)),
            Fixed(rx2 - rx1).div(Fixed((ry2 - ry1).wrapping_abs())),
        )
    } else {
        (0, Fixed(FRACUNIT), Fixed(256 * FRACUNIT))
    };
    let mut xintercept = Fixed(rx1 >> MAPBTOFRAC) + partial_x.mul(xstep);

    let mut mapx = xt1;
    let mut mapy = yt1;
    let mut intercepts = Vec::new();

    for _ in 0..64 {
        level.block_lines_iter(mapx, mapy, valid, |line_idx, ld, _sectors| {
            let (s1, s2) = if trace.dx.0 > FRACUNIT * 16
                || trace.dy.0 > FRACUNIT * 16
                || trace.dx.0 < -FRACUNIT * 16
                || trace.dy.0 < -FRACUNIT * 16
            {
                (
                    point_on_divline_side(ld.v1.x, ld.v1.y, &trace),
                    point_on_divline_side(ld.v2.x, ld.v2.y, &trace),
                )
            } else {
                (
                    point_on_line_side(trace.x, trace.y, ld),
                    point_on_line_side(trace.x + trace.dx, trace.y + trace.dy, ld),
                )
            };

            if s1 == s2 {
                return true;
            }

            let dl = DivLine {
                x: ld.v1.x,
                y: ld.v1.y,
                dx: ld.dx,
                dy: ld.dy,
            };
            let frac = intercept_vector(&trace, &dl);
            if frac.0 < 0 {
                return true;
            }

            intercepts.push(LineIntercept { frac, line_idx });
            true
        });

        if mapx == xt2 && mapy == yt2 {
            break;
        }
        if (yintercept.0 >> FRACBITS) == mapy {
            yintercept += ystep;
            mapx += mapxstep;
        } else if (xintercept.0 >> FRACBITS) == mapx {
            xintercept += xstep;
            mapy += mapystep;
        }
    }

    intercepts
}

/// `P_HitSlideLine` (`p_map.c`): projects `(tmxmove, tmymove)` along `ld`.
/// Returns `true` when Boom's icy-wall bounce emitted `sfx_oof`.
fn hit_slide_line(
    x: Fixed,
    y: Fixed,
    ld: &LineDef,
    tmxmove: &mut Fixed,
    tmymove: &mut Fixed,
    boom: bool,
    icyfloor: bool,
) -> bool {
    if !boom {
        // Exact Vanilla path.
        if ld.slopetype == SlopeType::Horizontal {
            *tmymove = Fixed::ZERO;
            return false;
        }
        if ld.slopetype == SlopeType::Vertical {
            *tmxmove = Fixed::ZERO;
            return false;
        }

        let side = point_on_line_side(x, y, ld);
        let mut lineangle = point_to_angle(Fixed::ZERO, Fixed::ZERO, ld.dx, ld.dy);
        if side == 1 {
            lineangle = lineangle.wrapping_add(ANG180);
        }

        let moveangle = point_to_angle(Fixed::ZERO, Fixed::ZERO, *tmxmove, *tmymove);
        let mut deltaangle = moveangle.wrapping_sub(lineangle);
        if deltaangle > ANG180 {
            deltaangle = deltaangle.wrapping_add(ANG180);
        }

        let movelen = approx_distance(*tmxmove, *tmymove);
        let newlen = movelen.mul(fine_cosine(deltaangle));

        *tmxmove = newlen.mul(fine_cosine(lineangle));
        *tmymove = newlen.mul(fine_sine(lineangle));
        return false;
    }

    // Boom `P_HitSlideLine` with icy-wall bounce and `moveangle += 10`.
    if ld.slopetype == SlopeType::Horizontal {
        if icyfloor && tmymove.0.wrapping_abs() > tmxmove.0.wrapping_abs() {
            *tmxmove = Fixed(tmxmove.0 / 2);
            *tmymove = Fixed(tmymove.0.wrapping_neg() / 2);
            return true;
        }
        *tmymove = Fixed::ZERO;
        return false;
    }
    if ld.slopetype == SlopeType::Vertical {
        if icyfloor && tmxmove.0.wrapping_abs() > tmymove.0.wrapping_abs() {
            *tmxmove = Fixed(tmxmove.0.wrapping_neg() / 2);
            *tmymove = Fixed(tmymove.0 / 2);
            return true;
        }
        *tmxmove = Fixed::ZERO;
        return false;
    }

    let side = point_on_line_side(x, y, ld);
    let mut lineangle = point_to_angle(Fixed::ZERO, Fixed::ZERO, ld.dx, ld.dy);
    if side == 1 {
        lineangle = lineangle.wrapping_add(ANG180);
    }

    // cl9 has `demo_compatibility == false`, so Boom's +10 correction applies.
    let moveangle = point_to_angle(Fixed::ZERO, Fixed::ZERO, *tmxmove, *tmymove).wrapping_add(10);
    let mut deltaangle = moveangle.wrapping_sub(lineangle);
    let movelen = approx_distance(*tmxmove, *tmymove);
    if icyfloor && deltaangle > ANG45 && deltaangle < ANG90 + ANG45 {
        let moveangle = lineangle.wrapping_sub(deltaangle);
        let movelen = Fixed(movelen.0 / 2);
        *tmxmove = movelen.mul(fine_cosine(moveangle));
        *tmymove = movelen.mul(fine_sine(moveangle));
        return true;
    }

    if deltaangle > ANG180 {
        deltaangle = deltaangle.wrapping_add(ANG180);
    }
    let newlen = movelen.mul(fine_cosine(deltaangle));
    *tmxmove = newlen.mul(fine_cosine(lineangle));
    *tmymove = newlen.mul(fine_sine(lineangle));
    false
}

/// Vanilla `P_SlideMove` (`p_map.c`): slides the player smoothly along angled walls.
pub fn slide_move(body: &mut PlayerBody, level: &mut Level, rng: &mut DoomRng) {
    let mut hitcount = 0;

    loop {
        hitcount += 1;
        if hitcount == 3 {
            stairstep(body, level, rng);
            return;
        }

        let (leadx, trailx) = if body.momx.0 > 0 {
            (body.x + body.radius, body.x - body.radius)
        } else {
            (body.x - body.radius, body.x + body.radius)
        };
        let (leady, traily) = if body.momy.0 > 0 {
            (body.y + body.radius, body.y - body.radius)
        } else {
            (body.y - body.radius, body.y + body.radius)
        };

        let mut best_frac = Fixed(FRACUNIT + 1);
        let mut best_line: Option<usize> = None;

        let corners = [(leadx, leady), (trailx, leady), (leadx, traily)];
        for (cx, cy) in corners {
            let mut intercepts =
                collect_line_intercepts(level, cx, cy, cx + body.momx, cy + body.momy);
            // Traverse in ascending frac order (`P_TraverseIntercepts`).
            while let Some((min_pos, &inc)) = intercepts
                .iter()
                .enumerate()
                .min_by_key(|(_, inc)| inc.frac.0)
            {
                if inc.frac.0 > FRACUNIT {
                    break;
                }
                intercepts[min_pos].frac = Fixed(i32::MAX);

                let ld = level.lines[inc.line_idx];
                let blocking = if (ld.flags & ML_TWOSIDED) == 0 {
                    point_on_line_side(body.x, body.y, &ld) == 0
                } else {
                    let opening = level.line_opening(&ld);
                    opening.openrange < body.height
                        || (opening.opentop - body.z) < body.height
                        || (opening.openbottom - body.z) > MAX_STEP_HEIGHT
                };

                if blocking {
                    if inc.frac < best_frac {
                        best_frac = inc.frac;
                        best_line = Some(inc.line_idx);
                    }
                    break;
                }
            }
        }

        let Some(slide_line_idx) = best_line else {
            stairstep(body, level, rng);
            return;
        };
        if best_frac.0 == FRACUNIT + 1 {
            stairstep(body, level, rng);
            return;
        }

        best_frac = Fixed(best_frac.0 - 0x800);
        if best_frac.0 > 0 {
            let newx = body.momx.mul(best_frac);
            let newy = body.momy.mul(best_frac);
            if !try_move(body, level, body.x + newx, body.y + newy, rng) {
                stairstep(body, level, rng);
                return;
            }
        }

        best_frac = Fixed(FRACUNIT - (best_frac.0 + 0x800));
        if best_frac.0 > FRACUNIT {
            best_frac = Fixed(FRACUNIT);
        }
        if best_frac.0 <= 0 {
            return;
        }

        let mut tmxmove = body.momx.mul(best_frac);
        let mut tmymove = body.momy.mul(best_frac);
        let ld = level.lines[slide_line_idx];
        let boom = level.compat.contains(CompatFlags::BOOM_MOVE);
        let icyfloor = boom
            && level.boom.variable_friction_active()
            && level.boom_onground
            && body.friction > crate::boom::ORIG_FRICTION;
        let oof = hit_slide_line(
            body.x,
            body.y,
            &ld,
            &mut tmxmove,
            &mut tmymove,
            boom,
            icyfloor,
        );
        if oof {
            level.emit_sound(
                crate::sound::SfxId::Oof,
                crate::sound::SoundOrigin::Player,
            );
        }

        body.momx = tmxmove;
        body.momy = tmymove;

        if try_move(body, level, body.x + tmxmove, body.y + tmymove, rng) {
            return;
        }
    }
}

fn stairstep(body: &mut PlayerBody, level: &mut Level, rng: &mut DoomRng) {
    if !try_move(body, level, body.x, body.y + body.momy, rng) {
        try_move(body, level, body.x + body.momx, body.y, rng);
    }
}

/// Vanilla `P_SlideMove` (`doom_og/p_map.c:835-933`) for a player-owned mobj
/// (e.g. an earlier Player 1 start voodoo doll whose `mobj->player` is set).
pub fn slide_move_mobj(
    level: &mut Level,
    body: &mut PlayerBody,
    idx: usize,
    rng: &mut DoomRng,
) {
    let mut hitcount = 0;

    loop {
        hitcount += 1;
        if hitcount == 3 {
            stairstep_mobj(level, body, idx, rng);
            return;
        }

        let (momx, momy, x, y, radius, height, z) = {
            let mo = &level.things[idx];
            (mo.momx, mo.momy, mo.x, mo.y, mo.radius, mo.height, mo.z)
        };
        let (leadx, trailx) = if momx.0 > 0 {
            (x + radius, x - radius)
        } else {
            (x - radius, x + radius)
        };
        let (leady, traily) = if momy.0 > 0 {
            (y + radius, y - radius)
        } else {
            (y - radius, y + radius)
        };

        let mut best_frac = Fixed(FRACUNIT + 1);
        let mut best_line: Option<usize> = None;

        let corners = [(leadx, leady), (trailx, leady), (leadx, traily)];
        for (cx, cy) in corners {
            let mut intercepts = collect_line_intercepts(level, cx, cy, cx + momx, cy + momy);
            while let Some((min_pos, &inc)) = intercepts
                .iter()
                .enumerate()
                .min_by_key(|(_, inc)| inc.frac.0)
            {
                if inc.frac.0 > FRACUNIT {
                    break;
                }
                intercepts[min_pos].frac = Fixed(i32::MAX);

                let ld = level.lines[inc.line_idx];
                let blocking = if (ld.flags & ML_TWOSIDED) == 0 {
                    point_on_line_side(x, y, &ld) == 0
                } else {
                    let opening = level.line_opening(&ld);
                    opening.openrange < height
                        || (opening.opentop - z) < height
                        || (opening.openbottom - z) > MAX_STEP_HEIGHT
                };

                if blocking {
                    if inc.frac < best_frac {
                        best_frac = inc.frac;
                        best_line = Some(inc.line_idx);
                    }
                    break;
                }
            }
        }

        let Some(slide_line_idx) = best_line else {
            stairstep_mobj(level, body, idx, rng);
            return;
        };
        if best_frac.0 == FRACUNIT + 1 {
            stairstep_mobj(level, body, idx, rng);
            return;
        }

        best_frac = Fixed(best_frac.0 - 0x800);
        if best_frac.0 > 0 {
            let newx = momx.mul(best_frac);
            let newy = momy.mul(best_frac);
            let (nx, ny) = {
                let mo = &level.things[idx];
                (mo.x + newx, mo.y + newy)
            };
            if !try_move_mobj(level, body, idx, nx, ny, true, rng).moved {
                stairstep_mobj(level, body, idx, rng);
                return;
            }
        }

        best_frac = Fixed(FRACUNIT - (best_frac.0 + 0x800));
        if best_frac.0 > FRACUNIT {
            best_frac = Fixed(FRACUNIT);
        }
        if best_frac.0 <= 0 {
            return;
        }

        let mut tmxmove = momx.mul(best_frac);
        let mut tmymove = momy.mul(best_frac);
        let ld = level.lines[slide_line_idx];
        let (cur_x, cur_y, mo_friction) = {
            let mo = &level.things[idx];
            (mo.x, mo.y, mo.friction)
        };
        let boom = level.compat.contains(CompatFlags::BOOM_MOVE);
        let icyfloor = boom
            && level.boom.variable_friction_active()
            && level.boom_onground
            && mo_friction > crate::boom::ORIG_FRICTION;
        let oof = hit_slide_line(
            cur_x,
            cur_y,
            &ld,
            &mut tmxmove,
            &mut tmymove,
            boom,
            icyfloor,
        );
        if oof {
            level.emit_mobj_sound(idx, crate::sound::SfxId::Oof);
        }

        let (next_x, next_y) = {
            let mo = &mut level.things[idx];
            mo.momx = tmxmove;
            mo.momy = tmymove;
            (mo.x + tmxmove, mo.y + tmymove)
        };

        if try_move_mobj(level, body, idx, next_x, next_y, true, rng).moved {
            return;
        }
    }
}

fn stairstep_mobj(level: &mut Level, body: &mut PlayerBody, idx: usize, rng: &mut DoomRng) {
    let (x, y, momx, momy) = {
        let mo = &level.things[idx];
        (mo.x, mo.y, mo.momx, mo.momy)
    };
    if !try_move_mobj(level, body, idx, x, y + momy, true, rng).moved {
        let _ = try_move_mobj(level, body, idx, x + momx, y, true, rng);
    }
}

pub const MELEERANGE: i32 = 64 * FRACUNIT;
pub const MISSILERANGE: i32 = 32 * 64 * FRACUNIT;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathInterceptKind {
    Line(usize),
    Thing(usize),
    Player,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PathIntercept {
    frac: Fixed,
    kind: PathInterceptKind,
}

/// Vanilla `P_PathTraverse` (`p_maputl.c`) with `PT_ADDLINES | PT_ADDTHINGS`.
/// Vanilla `InterceptsOverrun` (`prboom2/src/g_overflow.c:170`, `p_maputl.c:1215`):
/// When `P_PathTraverse` pushes past `MAXINTERCEPTS` (128), Vanilla overwrites
/// adjacent BSS globals (`bmapwidth`, `bmaporgx`, `bmaporgy`, `bmapheight`).
fn emulate_intercepts_overrun(level: &mut Level, num_intercepts: usize, frac: i32, is_line: bool) {
    const MAXINTERCEPTS_ORIGINAL: usize = 128;
    // DSDA gates vanilla overrun emulation on `demo_compatibility`, which is
    // permanently false in cl9; Boom v2.02's intercept list is dynamic.
    if level.compat.contains(CompatFlags::BOOM_MOVE)
        || !level.overrun_intercept_emulate
        || num_intercepts <= MAXINTERCEPTS_ORIGINAL
    {
        return;
    }
    let location = (num_intercepts - MAXINTERCEPTS_ORIGINAL - 1) * 12;
    let isaline = if is_line { 1 } else { 0 };
    // location + 0 = intercept->frac
    match location {
        228 => level.blockmap.orgx = Fixed(frac),
        240 => level.blockmap.height = frac,
        _ => {}
    }
    // location + 4 = intercept->isaline
    match location + 4 {
        220 => level.blockmap.width = isaline,
        232 => level.blockmap.orgy = Fixed(isaline),
        _ => {}
    }
}

fn collect_path_intercepts(
    level: &mut Level,
    player: Option<&PlayerBody>,
    mut x1: Fixed,
    mut y1: Fixed,
    x2: Fixed,
    y2: Fixed,
    add_things: bool,
) -> Vec<PathIntercept> {
    let valid = level.next_valid_count();
    let orgx = level.blockmap.orgx.0;
    let orgy = level.blockmap.orgy.0;

    if ((x1.0 - orgx) & (MAPBLOCKSIZE - 1)) == 0 {
        x1 = Fixed(x1.0 + FRACUNIT);
    }
    if ((y1.0 - orgy) & (MAPBLOCKSIZE - 1)) == 0 {
        y1 = Fixed(y1.0 + FRACUNIT);
    }

    let trace = DivLine {
        x: x1,
        y: y1,
        dx: x2 - x1,
        dy: y2 - y1,
    };

    let rx1 = x1.0 - orgx;
    let ry1 = y1.0 - orgy;
    let xt1 = rx1 >> MAPBLOCKSHIFT;
    let yt1 = ry1 >> MAPBLOCKSHIFT;

    let rx2 = x2.0 - orgx;
    let ry2 = y2.0 - orgy;
    let xt2 = rx2 >> MAPBLOCKSHIFT;
    let yt2 = ry2 >> MAPBLOCKSHIFT;

    let (mapxstep, partial_y, ystep) = if xt2 > xt1 {
        (
            1,
            Fixed(FRACUNIT - ((rx1 >> MAPBTOFRAC) & (FRACUNIT - 1))),
            Fixed(ry2 - ry1).div(Fixed((rx2 - rx1).wrapping_abs())),
        )
    } else if xt2 < xt1 {
        (
            -1,
            Fixed((rx1 >> MAPBTOFRAC) & (FRACUNIT - 1)),
            Fixed(ry2 - ry1).div(Fixed((rx2 - rx1).wrapping_abs())),
        )
    } else {
        (0, Fixed(FRACUNIT), Fixed(256 * FRACUNIT))
    };
    let mut yintercept = Fixed(ry1 >> MAPBTOFRAC) + partial_y.mul(ystep);

    let (mapystep, partial_x, xstep) = if yt2 > yt1 {
        (
            1,
            Fixed(FRACUNIT - ((ry1 >> MAPBTOFRAC) & (FRACUNIT - 1))),
            Fixed(rx2 - rx1).div(Fixed((ry2 - ry1).wrapping_abs())),
        )
    } else if yt2 < yt1 {
        (
            -1,
            Fixed((ry1 >> MAPBTOFRAC) & (FRACUNIT - 1)),
            Fixed(rx2 - rx1).div(Fixed((ry2 - ry1).wrapping_abs())),
        )
    } else {
        (0, Fixed(FRACUNIT), Fixed(256 * FRACUNIT))
    };
    let mut xintercept = Fixed(rx1 >> MAPBTOFRAC) + partial_x.mul(xstep);

    let mut mapx = xt1;
    let mut mapy = yt1;
    let mut intercepts = Vec::new();
    let trace_positive = (trace.dx.0 ^ trace.dy.0) > 0;

    for _ in 0..64 {
        let lines_start = intercepts.len();
        level.block_lines_iter(mapx, mapy, valid, |line_idx, ld, _sectors| {
            let (s1, s2) = if trace.dx.0 > FRACUNIT * 16
                || trace.dy.0 > FRACUNIT * 16
                || trace.dx.0 < -FRACUNIT * 16
                || trace.dy.0 < -FRACUNIT * 16
            {
                (
                    point_on_divline_side(ld.v1.x, ld.v1.y, &trace),
                    point_on_divline_side(ld.v2.x, ld.v2.y, &trace),
                )
            } else {
                (
                    point_on_line_side(trace.x, trace.y, ld),
                    point_on_line_side(trace.x + trace.dx, trace.y + trace.dy, ld),
                )
            };

            if s1 == s2 {
                return true;
            }

            let dl = DivLine {
                x: ld.v1.x,
                y: ld.v1.y,
                dx: ld.dx,
                dy: ld.dy,
            };
            let frac = intercept_vector(&trace, &dl);
            if frac.0 < 0 {
                return true;
            }

            intercepts.push(PathIntercept {
                frac,
                kind: PathInterceptKind::Line(line_idx),
            });
            true
        });
        for idx in lines_start..intercepts.len() {
            emulate_intercepts_overrun(level, idx, intercepts[idx].frac.0, true);
        }

        if add_things
            && mapx >= 0
            && mapx < level.blockmap.width
            && mapy >= 0
            && mapy < level.blockmap.height
        {
            let bidx = (mapy * level.blockmap.width + mapx) as usize;
            if let Some(&head) = level.blocklinks.get(bidx) {
                let mut cur = head;
                while let Some(ti) = cur {
                    if ti == crate::level::PLAYER_BLOCK_ID {
                        cur = level.player_bnext;
                        continue;
                    }
                    let th = level.things[ti];
                    cur = th.bnext;
                    if !th.active {
                        continue;
                    }
                    let (tx1, ty1, tx2, ty2) = if trace_positive {
                        (th.x - th.radius, th.y + th.radius, th.x + th.radius, th.y - th.radius)
                    } else {
                        (th.x - th.radius, th.y - th.radius, th.x + th.radius, th.y + th.radius)
                    };
                    let s1 = point_on_divline_side(tx1, ty1, &trace);
                    let s2 = point_on_divline_side(tx2, ty2, &trace);
                    if s1 == s2 {
                        continue;
                    }
                    let dl = DivLine {
                        x: tx1,
                        y: ty1,
                        dx: tx2 - tx1,
                        dy: ty2 - ty1,
                    };
                    let frac = intercept_vector(&trace, &dl);
                    if frac.0 < 0 {
                        continue;
                    }
                    let idx = intercepts.len();
                    emulate_intercepts_overrun(level, idx, frac.0, false);
                    intercepts.push(PathIntercept {
                        frac,
                        kind: PathInterceptKind::Thing(ti),
                    });
                }
            }
            if let Some(p) = player {
                let pbx = (p.x.0 - orgx) >> MAPBLOCKSHIFT;
                let pby = (p.y.0 - orgy) >> MAPBLOCKSHIFT;
                if mapx == pbx && mapy == pby {
                    let pr = crate::player::PLAYER_RADIUS;
                    let (tx1, ty1, tx2, ty2) = if trace_positive {
                        (p.x - pr, p.y + pr, p.x + pr, p.y - pr)
                    } else {
                        (p.x - pr, p.y - pr, p.x + pr, p.y + pr)
                    };
                    let s1 = point_on_divline_side(tx1, ty1, &trace);
                    let s2 = point_on_divline_side(tx2, ty2, &trace);
                    if s1 != s2 {
                        let dl = DivLine {
                            x: tx1,
                            y: ty1,
                            dx: tx2 - tx1,
                            dy: ty2 - ty1,
                        };
                        let frac = intercept_vector(&trace, &dl);
                        if frac.0 >= 0 {
                            let idx = intercepts.len();
                            emulate_intercepts_overrun(level, idx, frac.0, false);
                            intercepts.push(PathIntercept {
                                frac,
                                kind: PathInterceptKind::Player,
                            });
                        }
                    }
                }
            }
        }

        if mapx == xt2 && mapy == yt2 {
            break;
        }
        if (yintercept.0 >> FRACBITS) == mapy {
            yintercept += ystep;
            mapx += mapxstep;
        } else if (xintercept.0 >> FRACBITS) == mapx {
            xintercept += xstep;
            mapy += mapystep;
        }
    }

    intercepts
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AimResult {
    pub slope: Fixed,
    pub target: Option<TargetRef>,
}

/// Vanilla `P_AimLineAttack` + `PTR_AimTraverse` (`p_map.c`) for any `TargetRef` shooter.
pub fn aim_line_attack_from(
    shooter: TargetRef,
    body: &PlayerBody,
    level: &mut Level,
    angle: u32,
    distance: i32,
) -> AimResult {
    let (x1, y1, z1, h1) = match shooter {
        TargetRef::Player(pi) => (crate::player::pbody(level, body, pi).x, crate::player::pbody(level, body, pi).y, crate::player::pbody(level, body, pi).z, crate::player::pbody(level, body, pi).height),
        TargetRef::Mobj(idx) => {
            let mo = &level.things[idx];
            (mo.x, mo.y, mo.z, mo.height)
        }
    };
    let x2 = Fixed(x1.0.wrapping_add((distance >> FRACBITS) * fine_cosine(angle).0));
    let y2 = Fixed(y1.0.wrapping_add((distance >> FRACBITS) * fine_sine(angle).0));
    let shootz = Fixed(z1.0 + (h1.0 >> 1) + 8 * FRACUNIT);
    let attackrange = Fixed(distance);

    let mut topslope = Fixed(100 * FRACUNIT / 160);
    let mut bottomslope = Fixed(-100 * FRACUNIT / 160);

    let cbody = *crate::player::pbody(level, body, level.consoleplayer);
    let mut intercepts = collect_path_intercepts(level, Some(&cbody), x1, y1, x2, y2, true);

    while let Some((min_pos, &inc)) = intercepts
        .iter()
        .enumerate()
        .min_by_key(|(_, inc)| inc.frac.0)
    {
        if inc.frac.0 > FRACUNIT {
            break;
        }
        intercepts[min_pos].frac = Fixed(i32::MAX);

        match inc.kind {
            PathInterceptKind::Line(line_idx) => {
                let ld = level.lines[line_idx];
                if (ld.flags & ML_TWOSIDED) == 0 {
                    break;
                }
                let opening = level.line_opening(&ld);
                if opening.openbottom >= opening.opentop {
                    break;
                }
                let dist = attackrange.mul(inc.frac);
                if let (Some(f), Some(b)) = (ld.front_sector, ld.back_sector) {
                    if level.sectors[f].floor_height != level.sectors[b].floor_height {
                        let slope = (opening.openbottom - shootz).div(dist);
                        if slope > bottomslope {
                            bottomslope = slope;
                        }
                    }
                    if level.sectors[f].ceiling_height != level.sectors[b].ceiling_height {
                        let slope = (opening.opentop - shootz).div(dist);
                        if slope < topslope {
                            topslope = slope;
                        }
                    }
                }
                if topslope <= bottomslope {
                    break;
                }
            }
            PathInterceptKind::Thing(ti) => {
                if let TargetRef::Player(k) = shooter {
                    if level.player_mobj.get(k).copied().flatten() == Some(ti) {
                        continue;
                    }
                }
                if shooter == TargetRef::Mobj(ti) {
                    continue;
                }
                let th = level.things[ti];
                if (th.flags & MF_SHOOTABLE) == 0 {
                    continue;
                }
                let dist = attackrange.mul(inc.frac);
                let mut thingtopslope = (th.z + th.height - shootz).div(dist);
                if thingtopslope < bottomslope {
                    continue;
                }
                let mut thingbottomslope = (th.z - shootz).div(dist);
                if thingbottomslope > topslope {
                    continue;
                }
                if thingtopslope > topslope {
                    thingtopslope = topslope;
                }
                if thingbottomslope < bottomslope {
                    thingbottomslope = bottomslope;
                }
                let aimslope = Fixed((thingtopslope.0 + thingbottomslope.0) / 2);
                return AimResult {
                    slope: aimslope,
                    target: Some(TargetRef::Mobj(ti)),
                };
            }
            PathInterceptKind::Player => {
                if shooter == TargetRef::Player(cbody.player_index) || !cbody.mobj_alive() {
                    continue;
                }
                let dist = attackrange.mul(inc.frac);
                let mut thingtopslope = (cbody.z + crate::player::PLAYER_HEIGHT - shootz).div(dist);
                if thingtopslope < bottomslope {
                    continue;
                }
                let mut thingbottomslope = (cbody.z - shootz).div(dist);
                if thingbottomslope > topslope {
                    continue;
                }
                if thingtopslope > topslope {
                    thingtopslope = topslope;
                }
                if thingbottomslope < bottomslope {
                    thingbottomslope = bottomslope;
                }
                let aimslope = Fixed((thingtopslope.0 + thingbottomslope.0) / 2);
                return AimResult {
                    slope: aimslope,
                    target: Some(TargetRef::Player(cbody.player_index)),
                };
            }
        }
    }

    AimResult {
        slope: Fixed::ZERO,
        target: None,
    }
}

/// Vanilla `P_AimLineAttack` + `PTR_AimTraverse` (`p_map.c`) for the player.
pub fn aim_line_attack(
    body: &PlayerBody,
    level: &mut Level,
    angle: u32,
    distance: i32,
) -> AimResult {
    aim_line_attack_from(TargetRef::Player(body.player_index), body, level, angle, distance)
}

/// Vanilla `P_SpawnPuff` (`p_mobj.c:812-831`): consumes the exact 4 `P_Random()` calls
/// (`z += (P_Random() - P_Random()) << 10`, `lastlook`, `tics -= P_Random() & 3`) and spawns `MT_PUFF`.
pub fn spawn_puff(
    level: &mut Level,
    x: Fixed,
    y: Fixed,
    mut z: Fixed,
    melee: bool,
    rng: &mut DoomRng,
) {
    let r1 = level.p_random(rng, PrClass::PrSpawnpuff) as i32;
    let r2 = level.p_random(rng, PrClass::PrSpawnpuff) as i32;
    z = Fixed(z.0.wrapping_add((r1 - r2) << 10));
    let _lastlook = level.p_random(rng, PrClass::PrLastlook);
    let r4 = level.p_random(rng, PrClass::PrSpawnpuff) as i16;
    let tics = (4 - (r4 & 3)).max(1);
    level.puffs.push(crate::weapons::Puff {
        x,
        y,
        z,
        momz: Fixed(FRACUNIT),
        frame: if melee { 2 } else { 0 },
        tics,
        active: true,
    });
}

/// Vanilla `P_LineAttack` + `PTR_ShootTraverse` (`p_map.c`) for any `TargetRef` shooter.
pub fn line_attack_from(
    shooter: TargetRef,
    body: &mut PlayerBody,
    level: &mut Level,
    rng: &mut DoomRng,
    angle: u32,
    distance: i32,
    aimslope: Fixed,
    damage: i32,
) {
    let (x1, y1, z1, h1) = match shooter {
        TargetRef::Player(pi) => (crate::player::pbody(level, body, pi).x, crate::player::pbody(level, body, pi).y, crate::player::pbody(level, body, pi).z, crate::player::pbody(level, body, pi).height),
        TargetRef::Mobj(idx) => {
            let mo = &level.things[idx];
            (mo.x, mo.y, mo.z, mo.height)
        }
    };
    let x2 = Fixed(x1.0.wrapping_add((distance >> FRACBITS) * fine_cosine(angle).0));
    let y2 = Fixed(y1.0.wrapping_add((distance >> FRACBITS) * fine_sine(angle).0));
    let shootz = Fixed(z1.0 + (h1.0 >> 1) + 8 * FRACUNIT);
    let attackrange = Fixed(distance);

    let cbody = *crate::player::pbody(level, body, level.consoleplayer);
    let mut intercepts = collect_path_intercepts(level, Some(&cbody), x1, y1, x2, y2, true);

    while let Some((min_pos, &inc)) = intercepts
        .iter()
        .enumerate()
        .min_by_key(|(_, inc)| inc.frac.0)
    {
        if inc.frac.0 > FRACUNIT {
            break;
        }
        intercepts[min_pos].frac = Fixed(i32::MAX);

        match inc.kind {
            PathInterceptKind::Line(line_idx) => {
                let ld = level.lines[line_idx];
                if ld.special != 0 {
                    shoot_special_line(
                        level,
                        body,
                        rng,
                        line_idx,
                        matches!(shooter, TargetRef::Player(_)),
                    );
                }

                let mut hit_line = (ld.flags & ML_TWOSIDED) == 0;
                if !hit_line {
                    let opening = level.line_opening(&ld);
                    let dist = attackrange.mul(inc.frac);
                    if let (Some(f), Some(b)) = (ld.front_sector, ld.back_sector) {
                        if level.sectors[f].floor_height != level.sectors[b].floor_height {
                            let slope = (opening.openbottom - shootz).div(dist);
                            if slope > aimslope {
                                hit_line = true;
                            }
                        }
                        if !hit_line
                            && level.sectors[f].ceiling_height != level.sectors[b].ceiling_height
                        {
                            let slope = (opening.opentop - shootz).div(dist);
                            if slope < aimslope {
                                hit_line = true;
                            }
                        }
                    }
                }

                if hit_line {
                    let frac = inc.frac - Fixed(4 * FRACUNIT).div(attackrange);
                    let z = shootz + aimslope.mul(frac.mul(attackrange));
                    if let Some(f) = ld.front_sector {
                        let front_sky = level.sectors[f].ceiling_is_sky;
                        let front_ceiling = level.sectors[f].ceiling_height;
                        let (back_sky, back_ceiling) = ld
                            .back_sector
                            .map(|b| {
                                (
                                    level.sectors[b].ceiling_is_sky,
                                    level.sectors[b].ceiling_height,
                                )
                            })
                            .unwrap_or((false, Fixed::ZERO));
                        let boom = level.compat.contains(CompatFlags::BOOM_MOVE);
                        // Don't shoot the sky (`p_map.c:956-965`, Boom `P_MAP.C:1216-1231`).
                        if crate::boom::boom_sky_hack_blocks_shot(
                            boom,
                            front_sky,
                            front_ceiling,
                            back_sky,
                            back_ceiling,
                            z,
                        ) {
                            return;
                        }
                    }
                    let px = x1 + (x2 - x1).mul(frac);
                    let py = y1 + (y2 - y1).mul(frac);
                    spawn_puff(level, px, py, z, distance == MELEERANGE, rng);
                    return;
                }
            }
            PathInterceptKind::Thing(ti) => {
                if let TargetRef::Player(k) = shooter {
                    if level.player_mobj.get(k).copied().flatten() == Some(ti) {
                        continue;
                    }
                }
                if shooter == TargetRef::Mobj(ti) {
                    continue;
                }
                let th = level.things[ti];
                if (th.flags & MF_SHOOTABLE) == 0 {
                    continue;
                }
                let dist = attackrange.mul(inc.frac);
                let thingtopslope = (th.z + th.height - shootz).div(dist);
                let thingbottomslope = (th.z - shootz).div(dist);
                if thingtopslope < aimslope {
                    continue;
                }
                if thingbottomslope > aimslope {
                    continue;
                }

                let frac = inc.frac - Fixed(10 * FRACUNIT).div(attackrange);
                let px = x1 + (x2 - x1).mul(frac);
                let py = y1 + (y2 - y1).mul(frac);
                let pz = shootz + aimslope.mul(frac.mul(attackrange));
                if (th.flags & crate::things::MF_NOBLOOD) != 0 {
                    spawn_puff(level, px, py, pz, distance == MELEERANGE, rng);
                } else {
                    crate::weapons::spawn_blood(level, px, py, pz, damage, rng);
                }
                if damage > 0 {
                    crate::inter::damage_mobj(
                        level,
                        body,
                        TargetRef::Mobj(ti),
                        Some(shooter),
                        Some(shooter),
                        damage,
                        rng,
                    );
                }
                return;
            }
            PathInterceptKind::Player => {
                if shooter == TargetRef::Player(cbody.player_index) || !cbody.mobj_alive() {
                    continue;
                }
                let dist = attackrange.mul(inc.frac);
                let thingtopslope = (cbody.z + crate::player::PLAYER_HEIGHT - shootz).div(dist);
                let thingbottomslope = (cbody.z - shootz).div(dist);
                if thingtopslope < aimslope {
                    continue;
                }
                if thingbottomslope > aimslope {
                    continue;
                }

                let frac = inc.frac - Fixed(10 * FRACUNIT).div(attackrange);
                let px = x1 + (x2 - x1).mul(frac);
                let py = y1 + (y2 - y1).mul(frac);
                let pz = shootz + aimslope.mul(frac.mul(attackrange));
                crate::weapons::spawn_blood(level, px, py, pz, damage, rng);
                if damage > 0 {
                    crate::inter::damage_mobj(
                        level,
                        body,
                        TargetRef::Player(cbody.player_index),
                        Some(shooter),
                        Some(shooter),
                        damage,
                        rng,
                    );
                }
                return;
            }
        }
    }
}

/// Vanilla `P_LineAttack` + `PTR_ShootTraverse` (`p_map.c`) for player hitscan/melee shots.
pub fn line_attack(
    body: &mut PlayerBody,
    level: &mut Level,
    rng: &mut DoomRng,
    angle: u32,
    distance: i32,
    aimslope: Fixed,
    damage: i32,
) {
    line_attack_from(
        TargetRef::Player(body.player_index),
        body,
        level,
        rng,
        angle,
        distance,
        aimslope,
        damage,
    );
}

/// Vanilla `A_Explode` -> `P_RadiusAttack` (`p_map.c`) for an exploding barrel (`bombdamage = 128`).
fn explode_barrel(level: &mut Level, src_idx: usize, body: &mut PlayerBody, rng: &mut DoomRng) {
    let bx = level.things[src_idx].x;
    let by = level.things[src_idx].y;
    // Vanilla `A_Scream` on the barrel mobj (`S_StartSound(actor, sfx_barexp)`).
    level.emit_mobj_sound(src_idx, crate::sound::SfxId::Barexp);

    // 1. Splash damage + thrust to player
    let dx = (body.x.0 - bx.0).wrapping_abs();
    let dy = (body.y.0 - by.0).wrapping_abs();
    let mut dist = (dx.max(dy) - body.radius.0) >> FRACBITS;
    if dist < 0 {
        dist = 0;
    }
    if dist < 128 && body.mobj_alive() {
        let damage = 128 - dist;
        let immune = if level.compat.contains(CompatFlags::BOOM_AI) {
            crate::cheats::player_immune_to_damage_boom(
                body,
                damage,
                level.boom.compatibility,
            )
        } else {
            crate::cheats::player_immune_to_damage(body, damage)
        };
        if !immune {
            let _ = level.p_random(rng, PrClass::PrPainchance); // `P_DamageMobj` `painchance`
            body.damage_player(damage);
        }
        if !crate::cheats::player_noclip(body) {
            let ang = point_to_angle(bx, by, body.x, body.y);
            let thrust = Fixed(damage * (FRACUNIT >> 3));
            body.momx += thrust.mul(fine_cosine(ang));
            body.momy += thrust.mul(fine_sine(ang));
        }
    }

    // 2. Splash damage to nearby shootable barrels (chain reactions)
    for ti in 0..level.things.len() {
        if ti == src_idx || !level.things[ti].active || (level.things[ti].flags & MF_SHOOTABLE) == 0
        {
            continue;
        }
        let th = level.things[ti];
        let dx = (th.x.0 - bx.0).wrapping_abs();
        let dy = (th.y.0 - by.0).wrapping_abs();
        let mut dist = (dx.max(dy) - th.radius.0) >> FRACBITS;
        if dist < 0 {
            dist = 0;
        }
        if dist >= 128 {
            continue;
        }
        let damage = 128 - dist;
        let ang = point_to_angle(bx, by, th.x, th.y);
        let thrust = Fixed(damage * (FRACUNIT >> 3));
        level.things[ti].momx += thrust.mul(fine_cosine(ang));
        level.things[ti].momy += thrust.mul(fine_sine(ang));
        level.things[ti].health -= damage;
        if level.things[ti].health <= 0 {
            level.things[ti].flags &= !(MF_SHOOTABLE | MF_SOLID);
            let r = level.p_random(rng, PrClass::PrKilltics) as i16;
            if level.things[ti].mobj_type == MobjType::MT_BARREL {
                level.things[ti].exploding = true;
                level.things[ti].anim_frame = 0;
                level.things[ti].anim_tics = (5 - (r & 3)).max(1);
            }
        }
    }
}

/// Vanilla `P_XYMovement` + `P_MobjThinker` state stepping (`p_mobj.c`) for non-player map things.
pub fn tick_things(level: &mut Level, body: &mut PlayerBody, rng: &mut DoomRng) {
    let num_things = level.things.len();
    for ti in 0..num_things {
        if !level.things[ti].active {
            continue;
        }
        if crate::things::step_thing_anim(&mut level.things[ti], &level.tables) {
            explode_barrel(level, ti, body, rng);
        }
        let th = level.things[ti];
        if !th.active || (th.momx == Fixed::ZERO && th.momy == Fixed::ZERO) {
            continue;
        }

        let mut momx = th.momx;
        let mut momy = th.momy;
        if momx > MAXMOVE {
            momx = MAXMOVE;
        } else if momx < -MAXMOVE {
            momx = -MAXMOVE;
        }
        if momy > MAXMOVE {
            momy = MAXMOVE;
        } else if momy < -MAXMOVE {
            momy = -MAXMOVE;
        }

        let mut x = th.x;
        let mut y = th.y;

        let mut xmove = momx.0;
        let mut ymove = momy.0;
        let mut blocked = false;

        while xmove != 0 || ymove != 0 {
            let (ptryx, ptryy) = if xmove > MAXMOVE.0 / 2 || ymove > MAXMOVE.0 / 2 {
                let tx = Fixed(x.0 + xmove / 2);
                let ty = Fixed(y.0 + ymove / 2);
                xmove >>= 1;
                ymove >>= 1;
                (tx, ty)
            } else {
                let tx = Fixed(x.0 + xmove);
                let ty = Fixed(y.0 + ymove);
                xmove = 0;
                ymove = 0;
                (tx, ty)
            };

            level.things[ti].active = false;
            let pos = check_position(level, None, ptryx, ptryy, th.radius);
            level.things[ti].active = true;

            let can_move = match pos {
                Some(p) => {
                    p.ceilingz - p.floorz >= th.height
                        && p.ceilingz - th.z >= th.height
                        && p.floorz - th.z <= MAX_STEP_HEIGHT
                        && p.floorz - p.dropoffz <= MAX_STEP_HEIGHT
                }
                None => false,
            };

            if can_move {
                x = ptryx;
                y = ptryy;
            } else {
                blocked = true;
                break;
            }
        }

        if blocked {
            momx = Fixed::ZERO;
            momy = Fixed::ZERO;
        } else if momx > -STOPSPEED && momx < STOPSPEED && momy > -STOPSPEED && momy < STOPSPEED {
            momx = Fixed::ZERO;
            momy = Fixed::ZERO;
        } else {
            momx = momx.mul(FRICTION);
            momy = momy.mul(FRICTION);
        }

        // Vanilla `P_TryMove`: unlink before updating position and re-insert at LIFO head.
        level.unset_thing_position(ti);
        level.things[ti].x = x;
        level.things[ti].y = y;
        level.things[ti].momx = momx;
        level.things[ti].momy = momy;
        level.set_thing_position(ti);
    }
}

/// Vanilla `ML_BLOCKMONSTERS` linedef flag (`doomdata.h`).
const ML_BLOCKMONSTERS: u16 = 0x0002;

/// Output of `check_position_mobj` (`P_CheckPosition` for non-player mobjs).
#[derive(Debug, Clone)]
pub struct MobjPositionCheck {
    pub floorz: Fixed,
    pub ceilingz: Fixed,
    pub dropoffz: Fixed,
    pub ceilingline: Option<usize>,
    pub spechit: Vec<usize>,
}

/// Output of `try_move_mobj` (`P_TryMove` for non-player mobjs).
#[derive(Debug, Clone)]
pub struct MobjMoveResult {
    pub moved: bool,
    pub floatok: bool,
    pub floorz: Fixed,
    pub ceilingline: Option<usize>,
    pub spechit: Vec<usize>,
}

/// Vanilla `P_CheckPosition` (`doom_og/p_map.c:375-442`) generalized for a `Mobj`.
pub fn check_position_mobj(
    level: &mut Level,
    body: &mut PlayerBody,
    mover_idx: usize,
    x: Fixed,
    y: Fixed,
    rng: &mut DoomRng,
) -> Option<MobjPositionCheck> {
    let (ok, pos) = check_position_mobj_raw(level, body, mover_idx, x, y, rng);
    if ok { Some(pos) } else { None }
}

/// Returns `(ok, pos)` where `pos` always carries the accumulated `tmfloorz`,
/// `tmceilingz`, `tmdropoffz`, `ceilingline`, and `spechit` even when `ok` is `false`
/// (matching Vanilla's global `tmfloorz`/`tmceilingz`/`spechit` state).
fn check_position_mobj_raw(
    level: &mut Level,
    body: &mut PlayerBody,
    mover_idx: usize,
    x: Fixed,
    y: Fixed,
    rng: &mut DoomRng,
) -> (bool, MobjPositionCheck) {
    use crate::info::MobjType;
    use crate::things::{TargetRef, MF_MISSILE, MF_NOCLIP, MF_SKULLFLY};

    let (radius, height, mz, tmflags, mover_type, mover_target) = {
        let mo = &level.things[mover_idx];
        (mo.radius, mo.height, mo.z, mo.flags, mo.mobj_type, mo.target)
    };
    // Earlier Player 1 starts remain live `MT_PLAYER` voodoo-doll mobjs that keep
    // `mobj->player` pointing at their player (`doom_og/p_mobj.c:660-676`), so
    // their `P_CheckPosition` calls (`PIT_CheckThing`) can pick up special items
    // for that player (e.g. `P_ThingHeightClip` on a moving sector).
    let voodoo_owner = {
        let mo = &level.things[mover_idx];
        if mo.is_voodoo_doll {
            let kind = mo.spawnpoint.kind;
            if (1..=4).contains(&kind) {
                Some((kind - 1) as usize)
            } else {
                Some(level.consoleplayer)
            }
        } else {
            None
        }
    };
    let boom_move = level.compat.contains(CompatFlags::BOOM_MOVE);
    // Boom `PIT_CheckLine` tests `!tmthing->player` for `ML_BLOCKMONSTERS`;
    // voodoo dolls and non-console player mirror mobjs are player-owned.
    let mover_is_player = voodoo_owner.is_some()
        || level.player_mobj.iter().any(|m| *m == Some(mover_idx));

    let mut tmbbox = [
        y + radius, // BOXTOP
        y - radius, // BOXBOTTOM
        x - radius, // BOXLEFT
        x + radius, // BOXRIGHT
    ];

    let ss_idx = level.point_in_subsector(x, y);
    let sec_idx = level.subsectors.get(ss_idx).map(|s| s.sector).unwrap_or(0);
    let base_sec = &level.sectors[sec_idx];

    let mut tmfloorz = base_sec.floor_height;
    let mut tmdropoffz = base_sec.floor_height;
    let mut tmceilingz = base_sec.ceiling_height;
    let mut ceilingline: Option<usize> = None;
    let mut mirrored_ceilingline: Option<usize> = None;
    let mut spechit = Vec::new();
    level.tmthing = Some(mover_idx);
    level.tmfloorz = tmfloorz;
    level.tmceilingz = tmceilingz;
    level.tmceilingline = None;

    let valid = level.next_valid_count();

    if (tmflags & MF_NOCLIP) != 0 {
        return (
            true,
            MobjPositionCheck {
                floorz: tmfloorz,
                ceilingz: tmceilingz,
                dropoffz: tmdropoffz,
                ceilingline: None,
                spechit,
            },
        );
    }

    let make_pos = |floorz, ceilingz, dropoffz, ceilingline, spechit| MobjPositionCheck {
        floorz,
        ceilingz,
        dropoffz,
        ceilingline,
        spechit,
    };

    // Blockmap bounds for thing checks (`PIT_CheckThing`, extended by MAXRADIUS).
    let txl = (tmbbox[BOXLEFT].0 - level.blockmap.orgx.0 - MAXRADIUS) >> MAPBLOCKSHIFT;
    let txh = (tmbbox[BOXRIGHT].0 - level.blockmap.orgx.0 + MAXRADIUS) >> MAPBLOCKSHIFT;
    let tyl = (tmbbox[BOXBOTTOM].0 - level.blockmap.orgy.0 - MAXRADIUS) >> MAPBLOCKSHIFT;
    let tyh = (tmbbox[BOXTOP].0 - level.blockmap.orgy.0 + MAXRADIUS) >> MAPBLOCKSHIFT;

    // Check against player body if alive (player is not in level.things),
    // gated on the player's blockmap cell being visited by `P_BlockThingsIterator`
    // (essential during Vanilla intercepts overflow / All-Ghosts when `bmapwidth == 0`).
    for bx in txl..=txh {
        if bx < 0 || bx >= level.blockmap.width {
            continue;
        }
        for by in tyl..=tyh {
            if by < 0 || by >= level.blockmap.height {
                continue;
            }
            let bidx = (by as usize) * (level.blockmap.width as usize) + (bx as usize);
            let mut cur = level.blocklinks.get(bidx).copied().flatten();
            while let Some(thing_idx) = cur {
                if thing_idx == crate::level::PLAYER_BLOCK_ID {
                    cur = level.player_bnext;
                    let ci = level.consoleplayer;
                    let cb = *crate::player::pbody(level, body, ci);
                    if cb.mobj_alive() {
                        let blockdist = cb.radius.0 + radius.0;
                        if (cb.x.0 - x.0).wrapping_abs() < blockdist
                            && (cb.y.0 - y.0).wrapping_abs() < blockdist
                        {
                            if (tmflags & MF_SKULLFLY) != 0 {
                                let info = level.tables.mobjinfo[mover_type as usize];
                                let damage = ((level.p_random(rng, PrClass::PrSkullfly) as i32 % 8) + 1) * info.damage;
                                crate::inter::damage_mobj(
                                    level,
                                    body,
                                    TargetRef::Player(ci),
                                    Some(TargetRef::Mobj(mover_idx)),
                                    Some(TargetRef::Mobj(mover_idx)),
                                    damage,
                                    rng,
                                );
                                level.things[mover_idx].flags &= !MF_SKULLFLY;
                                level.things[mover_idx].momx = Fixed::ZERO;
                                level.things[mover_idx].momy = Fixed::ZERO;
                                level.things[mover_idx].momz = Fixed::ZERO;
                                crate::mobj::set_mobj_state(level, body, mover_idx, info.spawnstate, rng);
                                return (false, make_pos(tmfloorz, tmceilingz, tmdropoffz, ceilingline, spechit));
                            }
                            if (tmflags & MF_MISSILE) != 0 {
                                if mz <= cb.z + cb.height && mz + height >= cb.z {
                                    if mover_target != Some(TargetRef::Player(ci)) {
                                        let info = level.tables.mobjinfo[mover_type as usize];
                                        let damage = ((level.p_random(rng, PrClass::PrDamage) as i32 % 8) + 1) * info.damage;
                                        crate::inter::damage_mobj(
                                            level,
                                            body,
                                            TargetRef::Player(ci),
                                            Some(TargetRef::Mobj(mover_idx)),
                                            mover_target,
                                            damage,
                                            rng,
                                        );
                                        return (false, make_pos(tmfloorz, tmceilingz, tmdropoffz, ceilingline, spechit));
                                    }
                                }
                            } else if !boom_move
                                || ((tmflags & MF_SOLID) != 0
                                    && !crate::cheats::player_noclip(&cb))
                            {
                                // Boom `PIT_CheckThing` (`P_MAP.C:469`): solid
                                // blocking requires a solid mover and a blocking
                                // thing without `MF_NOCLIP`.
                                return (false, make_pos(tmfloorz, tmceilingz, tmdropoffz, ceilingline, spechit));
                            }
                        }
                    }
                    continue;
                }
                let thing = level.things[thing_idx];
                cur = thing.bnext;
                if !thing.active || thing_idx == mover_idx {
                    continue;
                }
                if (thing.flags & (MF_SOLID | MF_SPECIAL | MF_SHOOTABLE)) == 0 {
                    continue;
                }
                let blockdist = thing.radius.0 + radius.0;
                if (thing.x.0 - x.0).wrapping_abs() >= blockdist
                    || (thing.y.0 - y.0).wrapping_abs() >= blockdist
                {
                    continue;
                }

                // Skulls slamming into things
                if (tmflags & MF_SKULLFLY) != 0 {
                    let info = level.tables.mobjinfo[mover_type as usize];
                    let damage = ((level.p_random(rng, PrClass::PrSkullfly) as i32 % 8) + 1) * info.damage;
                    crate::inter::damage_mobj(
                        level,
                        body,
                        TargetRef::Mobj(thing_idx),
                        Some(TargetRef::Mobj(mover_idx)),
                        Some(TargetRef::Mobj(mover_idx)),
                        damage,
                        rng,
                    );
                    let tm = level.tmthing.unwrap_or(mover_idx);
                    if tm < level.things.len() && level.things[tm].active {
                        let tm_spawn = level.tables.mobjinfo[level.things[tm].mobj_type as usize].spawnstate;
                        level.things[tm].flags &= !MF_SKULLFLY;
                        level.things[tm].momx = Fixed::ZERO;
                        level.things[tm].momy = Fixed::ZERO;
                        level.things[tm].momz = Fixed::ZERO;
                        crate::mobj::set_mobj_state(level, body, tm, tm_spawn, rng);
                    }
                    return (false, make_pos(tmfloorz, tmceilingz, tmdropoffz, ceilingline, spechit));
                }

                // Missiles hitting things
                if (tmflags & MF_MISSILE) != 0 {
                    if mz > thing.z + thing.height || mz + height < thing.z {
                        continue; // overhead or underneath
                    }
                    if let Some(tref) = mover_target {
                        let orig_type = match tref {
                            TargetRef::Player(_pi) => MobjType::MT_PLAYER,
                            TargetRef::Mobj(oi) => level.things[oi].mobj_type,
                        };
                        let same_species = orig_type == thing.mobj_type
                            || (orig_type == MobjType::MT_KNIGHT
                                && thing.mobj_type == MobjType::MT_BRUISER)
                            || (orig_type == MobjType::MT_BRUISER
                                && thing.mobj_type == MobjType::MT_KNIGHT);
                        if same_species {
                            if tref == TargetRef::Mobj(thing_idx) {
                                continue; // don't hit originator
                            }
                            if let TargetRef::Player(pi) = tref {
                                if level.player_mobj.get(pi).copied().flatten() == Some(thing_idx) {
                                    continue; // don't hit non-console player originator
                                }
                            }
                            if thing.mobj_type != MobjType::MT_PLAYER {
                                return (false, make_pos(tmfloorz, tmceilingz, tmdropoffz, ceilingline, spechit)); // explode, no damage
                            }
                        }
                    }
                    if (thing.flags & MF_SHOOTABLE) == 0 {
                        if (thing.flags & MF_SOLID) != 0 {
                            return (false, make_pos(tmfloorz, tmceilingz, tmdropoffz, ceilingline, spechit));
                        }
                        continue;
                    }
                    let info = level.tables.mobjinfo[mover_type as usize];
                    let damage = ((level.p_random(rng, PrClass::PrDamage) as i32 % 8) + 1) * info.damage;
                    crate::inter::damage_mobj(
                        level,
                        body,
                        TargetRef::Mobj(thing_idx),
                        Some(TargetRef::Mobj(mover_idx)),
                        mover_target,
                        damage,
                        rng,
                    );
                    return (false, make_pos(tmfloorz, tmceilingz, tmdropoffz, ceilingline, spechit));
                }

                if (thing.flags & MF_SPECIAL) != 0 {
                    let solid = (thing.flags & MF_SOLID) != 0;
                    if let Some(owner) = voodoo_owner {
                        if (tmflags & crate::things::MF_PICKUP) != 0
                            && owner < crate::player::MAXPLAYERS
                        {
                            let skill = level.skill;
                            let netgame = level.netgame;
                            let deathmatch = level.deathmatch;
                            let is_commercial = level.is_commercial;
                            let boom_items = level
                                .compat
                                .contains(CompatFlags::BOOM_ITEMS_WEAPONS);
                            // Vanilla uses `toucher->z`/`toucher->height`/
                            // `toucher->health` for reach and dead checks and
                            // `toucher->player` for the inventory update; the
                            // voodoo doll's mobj is separate from the active body.
                            let toucher_health = level.things[mover_idx].health;
                            let (picked, sfx) = if owner == body.player_index {
                                if boom_items {
                                    crate::boom::touch_special_thing_boom_with_toucher(
                                        &thing,
                                        body,
                                        &level.tables,
                                        mz,
                                        height,
                                        toucher_health,
                                        is_commercial,
                                        skill,
                                        netgame,
                                        deathmatch,
                                    )
                                } else {
                                    crate::things::touch_special_thing_net_with_toucher(
                                        &thing,
                                        body,
                                        &level.tables,
                                        mz,
                                        height,
                                        toucher_health,
                                        skill,
                                        netgame,
                                        deathmatch,
                                    )
                                }
                            } else if let Some(pb) = level.pbodies[owner].as_mut() {
                                if boom_items {
                                    crate::boom::touch_special_thing_boom_with_toucher(
                                        &thing,
                                        pb,
                                        &level.tables,
                                        mz,
                                        height,
                                        toucher_health,
                                        is_commercial,
                                        skill,
                                        netgame,
                                        deathmatch,
                                    )
                                } else {
                                    crate::things::touch_special_thing_net_with_toucher(
                                        &thing,
                                        pb,
                                        &level.tables,
                                        mz,
                                        height,
                                        toucher_health,
                                        skill,
                                        netgame,
                                        deathmatch,
                                    )
                                }
                            } else {
                                (false, None)
                            };
                            if let Some(sfx) = sfx {
                                level.emit_sound(sfx, crate::sound::SoundOrigin::Global);
                            }
                            if picked {
                                crate::mobj::remove_mobj(level, thing_idx);
                            }
                        }
                    }
                    if solid {
                        return (false, make_pos(tmfloorz, tmceilingz, tmdropoffz, ceilingline, spechit));
                    }
                    continue;
                }

                if (thing.flags & MF_SOLID) != 0 {
                    let blocks = if boom_move {
                        crate::boom::boom_thing_blocks(tmflags, thing.flags)
                    } else {
                        true
                    };
                    if blocks {
                        return (false, make_pos(tmfloorz, tmceilingz, tmdropoffz, ceilingline, spechit));
                    }
                }
            }
        }
    }

    // Check lines (`PIT_CheckLine`)
    let xl = (tmbbox[BOXLEFT].0 - level.blockmap.orgx.0) >> MAPBLOCKSHIFT;
    let xh = (tmbbox[BOXRIGHT].0 - level.blockmap.orgx.0) >> MAPBLOCKSHIFT;
    let yl = (tmbbox[BOXBOTTOM].0 - level.blockmap.orgy.0) >> MAPBLOCKSHIFT;
    let yh = (tmbbox[BOXTOP].0 - level.blockmap.orgy.0) >> MAPBLOCKSHIFT;

    let is_missile = (tmflags & MF_MISSILE) != 0;

    for bx in xl..=xh {
        for by in yl..=yh {
            let ok = level.block_lines_iter(bx, by, valid, |line_idx, ld, sectors| {
                if tmbbox[BOXRIGHT] <= ld.bbox[BOXLEFT]
                    || tmbbox[BOXLEFT] >= ld.bbox[BOXRIGHT]
                    || tmbbox[BOXTOP] <= ld.bbox[BOXBOTTOM]
                    || tmbbox[BOXBOTTOM] >= ld.bbox[BOXTOP]
                {
                    return true;
                }
                if box_on_line_side(&tmbbox, ld) != -1 {
                    return true;
                }
                if ld.back_sector.is_none() {
                    return false; // one-sided line
                }
                if !is_missile {
                    if (ld.flags & ML_BLOCKING) != 0 {
                        return false;
                    }
                    if (ld.flags & ML_BLOCKMONSTERS) != 0
                        && !(boom_move && mover_is_player)
                    {
                        return false;
                    }
                }

                let front = &sectors[ld.front_sector.unwrap()];
                let back = &sectors[ld.back_sector.unwrap()];
                let opentop = front.ceiling_height.min(back.ceiling_height);
                let (openbottom, lowfloor) = if front.floor_height > back.floor_height {
                    (front.floor_height, back.floor_height)
                } else {
                    (back.floor_height, front.floor_height)
                };

                if opentop < tmceilingz {
                    tmceilingz = opentop;
                    ceilingline = Some(line_idx);
                }
                if openbottom > tmfloorz {
                    tmfloorz = openbottom;
                }
                if lowfloor < tmdropoffz {
                    tmdropoffz = lowfloor;
                }
                if ld.special != 0 {
                    spechit.push(line_idx);
                    // Vanilla `spechit[8]` (`MAXSPECIALCROSS = 8`) overrun emulation
                    // (`prboom2/src/g_overflow.c:SpechitOverrun`):
                    // entries 9..=12 clobber `tmbbox[0..=3]`.
                    if !boom_move && spechit.len() >= 9 && spechit.len() <= 12 {
                        let addr = 0x01C0_9C98u32
                            .wrapping_add((line_idx as u32).wrapping_mul(0x3E))
                            as i32;
                        tmbbox[spechit.len() - 9] = Fixed(addr);
                    }
                }
                true
            });
            if ceilingline != mirrored_ceilingline {
                if ceilingline.is_some() {
                    level.tmceilingline = ceilingline;
                }
                mirrored_ceilingline = ceilingline;
            }
            if !ok {
                level.tmfloorz = tmfloorz;
                level.tmceilingz = tmceilingz;
                return (false, make_pos(tmfloorz, tmceilingz, tmdropoffz, ceilingline, spechit));
            }
        }
    }

    level.tmfloorz = tmfloorz;
    level.tmceilingz = tmceilingz;
    (true, make_pos(tmfloorz, tmceilingz, tmdropoffz, ceilingline, spechit))
}

/// `P_TryMove` (`p_map.c:451-525` / Boom `P_MAP.C:625-697`) generalized for a
/// `Mobj`. `dropoff` mirrors Boom's `killough 3/15/98` argument: in cl9
/// (`!compatibility`) passing `true` skips the `MF_DROPOFF|MF_FLOAT` ledge
/// check; Vanilla and `dropoff == false` always enforce it.
pub fn try_move_mobj(
    level: &mut Level,
    body: &mut PlayerBody,
    mover_idx: usize,
    x: Fixed,
    y: Fixed,
    dropoff: bool,
    rng: &mut DoomRng,
) -> MobjMoveResult {
    use crate::things::{MF_DROPOFF, MF_FLOAT, MF_NOCLIP, MF_TELEPORT};

    // Vanilla `P_TryMove` (`doom_og/p_map.c:462-471`, global `floatok`
    // declared at `p_map.c:55`; `P_Move` tests it at `p_enemy.c:298`):
    // `floatok` is a global cleared at entry; a re-entrant `P_TryMove` during
    // `P_CheckPosition` (e.g. a skull impact triggering a nested action) can
    // leave it set when the outer check fails.
    level.floatok = false;

    let (ok, pos) = check_position_mobj_raw(level, body, mover_idx, x, y, rng);
    if !ok {
        return MobjMoveResult {
            moved: false,
            floatok: false,
            floorz: level.things[mover_idx].floorz,
            ceilingline: pos.ceilingline,
            spechit: pos.spechit,
        };
    }

    let (flags, height, z) = {
        let mo = &level.things[mover_idx];
        (mo.flags, mo.height, mo.z)
    };

    let mut floatok = false;
    if (flags & MF_NOCLIP) == 0 {
        if pos.ceilingz - pos.floorz < height {
            return MobjMoveResult {
                moved: false,
                floatok: false,
                floorz: pos.floorz,
                ceilingline: pos.ceilingline,
                spechit: pos.spechit,
            };
        }

        floatok = true;
        level.floatok = true;

        if (flags & MF_TELEPORT) == 0 && pos.ceilingz - z < height {
            return MobjMoveResult {
                moved: false,
                floatok,
                floorz: pos.floorz,
                ceilingline: pos.ceilingline,
                spechit: pos.spechit,
            };
        }

        if (flags & MF_TELEPORT) == 0 && pos.floorz - z > MAX_STEP_HEIGHT {
            return MobjMoveResult {
                moved: false,
                floatok,
                floorz: pos.floorz,
                ceilingline: pos.ceilingline,
                spechit: pos.spechit,
            };
        }

        // Boom `P_TryMove`: `if (compatibility || !dropoff)` gates the check.
        // Non-Boom levels keep the original Vanilla unconditional check.
        let check_dropoff = !level.compat.contains(CompatFlags::BOOM_MOVE)
            || level.boom.compatibility
            || !dropoff;
        if check_dropoff
            && (flags & (MF_DROPOFF | MF_FLOAT)) == 0
            && pos.floorz - pos.dropoffz > MAX_STEP_HEIGHT
        {
            return MobjMoveResult {
                moved: false,
                floatok,
                floorz: pos.floorz,
                ceilingline: pos.ceilingline,
                spechit: pos.spechit,
            };
        }
    }

    // Move is ok: unlink, update position, relink at LIFO head.
    let (old_x, old_y) = (level.things[mover_idx].x, level.things[mover_idx].y);
    level.unset_thing_position(mover_idx);
    level.things[mover_idx].x = x;
    level.things[mover_idx].y = y;
    level.things[mover_idx].floorz = pos.floorz;
    level.things[mover_idx].ceilingz = pos.ceilingz;
    level.set_thing_position(mover_idx);

    if (flags & (MF_TELEPORT | MF_NOCLIP)) == 0 {
        // Vanilla `P_TryMove` (`doom_og/p_map.c:502`) while (numspechit--) loop.
        level.spechit_reset = false;
        for &line_idx in pos.spechit.iter().rev() {
            if level.lines[line_idx].special == 0 {
                continue;
            }
            let cur_x = level.things[mover_idx].x;
            let cur_y = level.things[mover_idx].y;
            let side = point_on_line_side(cur_x, cur_y, &level.lines[line_idx]);
            let oldside = point_on_line_side(old_x, old_y, &level.lines[line_idx]);
            if side != oldside {
                if crate::specials::cross_special_line_mobj(
                    level,
                    body,
                    mover_idx,
                    line_idx,
                    oldside as usize,
                    rng,
                ) || level.spechit_reset
                {
                    break;
                }
            }
        }
    }

    MobjMoveResult {
        moved: true,
        floatok,
        floorz: pos.floorz,
        ceilingline: pos.ceilingline,
        spechit: pos.spechit,
    }
}

/// Vanilla `P_ThingHeightClip` (`doom_og/p_map.c:530-558`) for a `Mobj`.
pub fn thing_height_clip_mobj(
    level: &mut Level,
    body: &mut PlayerBody,
    idx: usize,
    rng: &mut DoomRng,
) -> bool {
    let (onfloor, x, y) = {
        let mo = &level.things[idx];
        (mo.z == mo.floorz, mo.x, mo.y)
    };

    // Vanilla `P_ThingHeightClip` ignores `P_CheckPosition`'s boolean return
    // and unconditionally applies global `tmfloorz`/`tmceilingz` (which may have
    // been overwritten by a re-entrant `P_CheckPosition` during `PIT_CheckThing`).
    let _ = check_position_mobj_raw(level, body, idx, x, y, rng);
    level.things[idx].floorz = level.tmfloorz;
    level.things[idx].ceilingz = level.tmceilingz;

    let mo = &mut level.things[idx];
    if onfloor {
        mo.z = mo.floorz;
    } else if mo.z + mo.height > mo.ceilingz {
        mo.z = mo.ceilingz - mo.height;
    }

    mo.ceilingz - mo.floorz >= mo.height
}

/// One `PIT_ChangeSector` actor visit (shared by Vanilla `P_ChangeSector`
/// blockbox scan and Boom `P_CheckSector` touching-list scan).
/// Returns `true` if the actor contributes to the global `nofit` flag.
fn pit_change_sector_actor(
    level: &mut Level,
    body: &mut PlayerBody,
    actor: crate::boom::BoomSecActor,
    crunch: bool,
    leveltime: u32,
    rng: &mut DoomRng,
) -> bool {
    use crate::info::{MobjType, StateNum};
    use crate::things::MF_DROPPED;

    match actor {
        crate::boom::BoomSecActor::Player(pi) => {
            let orig = body.player_index;
            if orig != pi {
                if pi >= crate::player::MAXPLAYERS || level.pbodies[pi].is_none() {
                    return false;
                }
                crate::player::switch_active(level, body, pi);
            }
            let fits = thing_height_clip(body, level);
            if pi != level.consoleplayer {
                if let Some(mi) = level.player_mobj[pi] {
                    let mo = &mut level.things[mi];
                    mo.z = body.z;
                    mo.floorz = body.floorz;
                    mo.ceilingz = body.ceilingz;
                    mo.height = body.height;
                    mo.radius = body.radius;
                }
            }
            let mut nofit = false;
            if !fits {
                if body.mobj_health <= 0 {
                    // Vanilla `PIT_ChangeSector` (`doom_og/p_map.c:1268-1279`):
                    // crunch dead bodies to `S_GIBS` (zero height/radius, drop
                    // solidity). The next height clip then uses the zero-radius
                    // bounding box, matching corpse behavior under crushed floors.
                    body.height = Fixed::ZERO;
                    body.radius = Fixed::ZERO;
                    if level.compat.contains(CompatFlags::BOOM_MOVE)
                        && pi != level.consoleplayer
                    {
                        // Boom has one mobj for the player; keep our separate
                        // non-console mirror mobj in sync with the crushed body.
                        if let Some(mi) = level.player_mobj[pi] {
                            level.things[mi].height = Fixed::ZERO;
                            level.things[mi].radius = Fixed::ZERO;
                        }
                    }
                } else if body.mobj_shootable {
                    nofit = true;
                    if crunch && (leveltime & 3) == 0 {
                        crate::inter::damage_mobj(
                            level,
                            body,
                            TargetRef::Player(pi),
                            None,
                            None,
                            10,
                            rng,
                        );
                        // Boom `PIT_ChangeSector` spawns blood using `thing`'s
                        // post-damage `height` (`P_KillMobj` reduces it by 4).
                        let blood_idx = crate::mobj::spawn_mobj(
                            level,
                            body.x,
                            body.y,
                            Fixed(body.z.0.wrapping_add(body.height.0 / 2)),
                            MobjType::MT_BLOOD,
                            rng,
                        );
                        let r1 = level.p_random(rng, PrClass::PrCrush) as i32;
                        let r2 = level.p_random(rng, PrClass::PrCrush) as i32;
                        let r3 = level.p_random(rng, PrClass::PrCrush) as i32;
                        let r4 = level.p_random(rng, PrClass::PrCrush) as i32;
                        level.things[blood_idx].momx = Fixed((r1 - r2) << 12);
                        level.things[blood_idx].momy = Fixed((r3 - r4) << 12);
                    }
                }
            }
            crate::player::switch_active(level, body, orig);
            nofit
        }
        crate::boom::BoomSecActor::Mobj(thing_idx) => {
            if thing_idx >= level.things.len() || !level.things[thing_idx].active {
                return false;
            }
            if thing_height_clip_mobj(level, body, thing_idx, rng) {
                return false;
            }

            // Crunch bodies to giblets
            if level.things[thing_idx].health <= 0 {
                crate::mobj::set_mobj_state(level, body, thing_idx, StateNum::S_GIBS, rng);
                if level.things[thing_idx].active {
                    level.things[thing_idx].flags &= !MF_SOLID;
                    level.things[thing_idx].height = Fixed::ZERO;
                    level.things[thing_idx].radius = Fixed::ZERO;
                }
                return false;
            }

            // Crunch dropped items
            if (level.things[thing_idx].flags & MF_DROPPED) != 0 {
                crate::mobj::remove_mobj(level, thing_idx);
                return false;
            }

            if (level.things[thing_idx].flags & MF_SHOOTABLE) == 0 {
                return false;
            }

            if crunch && (leveltime & 3) == 0 {
                crate::inter::damage_mobj(
                    level,
                    body,
                    TargetRef::Mobj(thing_idx),
                    None,
                    None,
                    10,
                    rng,
                );
                // Read the actor's fields after `P_DamageMobj` (as Boom does);
                // a lethal hit reduces `height` in `P_KillMobj`, and removed
                // actors remain readable in the append-only arena.
                let (tx, ty, tz, th) = {
                    let mo = &level.things[thing_idx];
                    (mo.x, mo.y, mo.z, mo.height)
                };
                let blood_idx = crate::mobj::spawn_mobj(
                    level,
                    tx,
                    ty,
                    Fixed(tz.0.wrapping_add(th.0 / 2)),
                    MobjType::MT_BLOOD,
                    rng,
                );
                let r1 = level.p_random(rng, PrClass::PrCrush) as i32;
                let r2 = level.p_random(rng, PrClass::PrCrush) as i32;
                let r3 = level.p_random(rng, PrClass::PrCrush) as i32;
                let r4 = level.p_random(rng, PrClass::PrCrush) as i32;
                level.things[blood_idx].momx = Fixed((r1 - r2) << 12);
                level.things[blood_idx].momy = Fixed((r3 - r4) << 12);
            }
            true
        }
    }
}

/// Boom `P_CheckSector` (`P_MAP.C:1630-1668`): visit actors through the moving
/// sector's touching-thing list, restarting after each processed actor so
/// removals/spawns (crushed dropped items, blood) stay consistent.
fn change_sector_boom(
    level: &mut Level,
    body: &mut PlayerBody,
    sec_idx: usize,
    crunch: bool,
    leveltime: u32,
    rng: &mut DoomRng,
) -> bool {
    let mut nofit = false;

    // Mark all things invalid.
    let mut cur = level.boom_touch.sector_head(sec_idx);
    while let Some(ni) = cur {
        let node = level.boom_touch.nodes[ni];
        level.boom_touch.nodes[ni].visited = false;
        cur = node.snext;
    }

    loop {
        let mut found = None;
        let mut cur = level.boom_touch.sector_head(sec_idx);
        while let Some(ni) = cur {
            let node = level.boom_touch.nodes[ni];
            if !node.visited {
                found = Some((ni, node.actor));
                break;
            }
            cur = node.snext;
        }
        let Some((ni, mut actor)) = found else {
            break;
        };
        level.boom_touch.nodes[ni].visited = true;

        if let crate::boom::BoomSecActor::Mobj(mi) = actor {
            if mi >= level.things.len() || !level.things[mi].active {
                continue;
            }
            if (level.things[mi].flags & crate::things::MF_NOBLOCKMAP) != 0 {
                continue;
            }
            // A non-console player's touching node belongs to its mirror mobj,
            // but the live body lives in `pbodies`; route it through the player
            // branch so height/damage updates stay synchronized (voodoo dolls
            // are not in `player_mobj` and stay on the mobj path).
            if let Some(pi) = level
                .player_mobj
                .iter()
                .position(|m| *m == Some(mi))
            {
                actor = crate::boom::BoomSecActor::Player(pi);
            }
        }
        if pit_change_sector_actor(level, body, actor, crunch, leveltime, rng) {
            nofit = true;
        }
    }

    nofit
}

/// Vanilla `P_ChangeSector` + `PIT_ChangeSector` (`doom_og/p_map.c:1257-1338`),
/// routed through Boom `P_CheckSector` (`P_MAP.C:1630-1668`) under `BOOM_MOVE`.
///
/// Re-checks heights for all things in `sector.blockbox`, crushes dead bodies to
/// `S_GIBS` (zeroing `height` and `radius` — enabling Arch-Vile ghosts), removes
/// `MF_DROPPED` items, and spawns `MT_BLOOD` on crush ticks.
pub fn change_sector(
    level: &mut Level,
    body: &mut PlayerBody,
    sec_idx: usize,
    crunch: bool,
    leveltime: u32,
    rng: &mut DoomRng,
) -> bool {
    if level.compat.contains(CompatFlags::BOOM_MOVE) {
        return change_sector_boom(level, body, sec_idx, crunch, leveltime, rng);
    }

    let mut nofit = false;
    let blockbox = level.sectors[sec_idx].blockbox;

    for bx in blockbox[BOXLEFT]..=blockbox[BOXRIGHT] {
        if bx < 0 || bx >= level.blockmap.width {
            continue;
        }
        for by in blockbox[BOXBOTTOM]..=blockbox[BOXTOP] {
            if by < 0 || by >= level.blockmap.height {
                continue;
            }
            let bidx = (by as usize) * (level.blockmap.width as usize) + (bx as usize);
            let mut cur = level.blocklinks[bidx];
            while let Some(thing_idx) = cur {
                cur = level.block_next(thing_idx);
                let player_slot = if thing_idx == crate::level::PLAYER_BLOCK_ID {
                    Some(level.consoleplayer)
                } else {
                    level.player_mobj.iter().position(|m| *m == Some(thing_idx))
                };
                let actor = if let Some(pi) = player_slot {
                    crate::boom::BoomSecActor::Player(pi)
                } else {
                    crate::boom::BoomSecActor::Mobj(thing_idx)
                };
                if pit_change_sector_actor(level, body, actor, crunch, leveltime, rng) {
                    nofit = true;
                }
            }
        }
    }

    nofit
}

fn sync_boom_stomp_clobber(
    level: &Level,
    boom_move: bool,
    gt_tmthing: &mut TargetRef,
    gt_tmx: &mut Fixed,
    gt_tmy: &mut Fixed,
) {
    if !boom_move {
        return;
    }
    if let Some(idx) = level.tmthing {
        if *gt_tmthing != TargetRef::Mobj(idx) && idx < level.things.len() {
            *gt_tmthing = TargetRef::Mobj(idx);
            *gt_tmx = level.things[idx].x;
            *gt_tmy = level.things[idx].y;
        }
    }
}

/// Vanilla `P_TeleportMove` + `PIT_StompThing` (`doom_og/p_map.c:81-177`).
///
/// Teleports `mover` (player or mobj) to `(x, y)`, telefragging any shootable
/// thing occupying the destination if `mover` is the player or `level.map == 30`.
/// Non-players on maps other than MAP30 fail the move if any shootable thing blocks.
pub fn teleport_move(
    level: &mut Level,
    body: &mut PlayerBody,
    mover: TargetRef,
    x: Fixed,
    y: Fixed,
    rng: &mut DoomRng,
) -> bool {
    // Vanilla `P_TeleportMove` (`doom_og/p_map.c:152`) resets the global
    // `numspechit = 0` at entry, even if the destination is blocked and the
    // move later returns false. If called from `P_CrossSpecialLine` inside
    // `P_TryMove`'s `while (numspechit--)` loop, the remaining special lines
    // are skipped.
    level.spechit_reset = true;

    let radius = match mover {
        TargetRef::Player(pi) => crate::player::pbody(level, body, pi).radius,
        TargetRef::Mobj(idx) => level.things[idx].radius,
    };
    // Vanilla `PIT_StompThing` (`doom_og/p_map.c:102`) allows telefrag when
    // `tmthing->player` is set, even on non-boss maps. A voodoo doll is a
    // player-owned `MT_PLAYER` mobj, so it takes the player path too.
    let is_player = matches!(mover, TargetRef::Player(_))
        || matches!(mover, TargetRef::Mobj(idx) if level.things[idx].is_voodoo_doll);
    let telefrag = is_player || level.map == 30;

    // Boom `P_TeleportMove` keeps the mover and destination in the globals
    // `tmthing`/`tmx`/`tmy`. A dropped item spawned by `P_DamageMobj` ->
    // `P_KillMobj` -> `P_SpawnMobj` -> `P_SetThingPosition` runs
    // `P_CreateSecNodeList`, which overwrites those globals and leaves them
    // pointing at the dropped item; Boom/cl9 does not restore them, so the
    // remaining stomp checks in the same loop use the item's coordinates and
    // radius. `boom_touch_set_mobj` mirrors the `tmthing` write.
    let boom_move = level.compat.contains(CompatFlags::BOOM_MOVE);
    let mut gt_tmthing = mover;
    let mut gt_tmx = x;
    let mut gt_tmy = y;
    if boom_move {
        level.tmthing = match mover {
            TargetRef::Mobj(idx) => Some(idx),
            TargetRef::Player(_) => None,
        };
    }

    let left = x - radius;
    let right = x + radius;
    let bottom = y - radius;
    let top = y + radius;

    let ss = level.point_in_subsector(x, y);
    let Some(sec_idx) = level.subsectors.get(ss).map(|s| s.sector) else {
        return false;
    };
    let tmfloorz = level.sectors[sec_idx].floor_height;
    let tmceilingz = level.sectors[sec_idx].ceiling_height;

    // Stomp on any things contacted in blockmap (outer bx, inner by — p_map.c:160-163).
    const MAXRADIUS: i32 = 32 * FRACUNIT;
    const MAPBLOCKSHIFT: i32 = 23; // FRACBITS (16) + 7
    let bm = &level.blockmap;
    let xl = ((left.0 - bm.orgx.0 - MAXRADIUS) >> MAPBLOCKSHIFT).max(0);
    let xh = ((right.0 - bm.orgx.0 + MAXRADIUS) >> MAPBLOCKSHIFT).min(bm.width - 1);
    let yl = ((bottom.0 - bm.orgy.0 - MAXRADIUS) >> MAPBLOCKSHIFT).max(0);
    let yh = ((top.0 - bm.orgy.0 + MAXRADIUS) >> MAPBLOCKSHIFT).min(bm.height - 1);
    let bm_width = bm.width as usize;

    // If a monster is teleporting, also check against the PlayerBody (which is not in blocklinks).
    if !is_player && body.mobj_alive() {
        let blockdist = body.radius + radius;
        if Fixed((body.x.0 - x.0).abs()) < blockdist && Fixed((body.y.0 - y.0).abs()) < blockdist {
            if !telefrag {
                return false;
            }
            crate::inter::damage_mobj(
                level,
                body,
                TargetRef::Player(body.player_index),
                Some(gt_tmthing),
                Some(gt_tmthing),
                10000,
                rng,
            );
            sync_boom_stomp_clobber(level, boom_move, &mut gt_tmthing, &mut gt_tmx, &mut gt_tmy);
        }
    }

    for bx in xl..=xh {
        for by in yl..=yh {
            let block_idx = (by as usize) * bm_width + (bx as usize);
            let mut cur = level.blocklinks[block_idx];
            while let Some(other_idx) = cur {
                let next = level.block_next(other_idx);
                let gt_radius = match gt_tmthing {
                    TargetRef::Player(pi) => crate::player::pbody(level, body, pi).radius,
                    TargetRef::Mobj(idx) => level.things[idx].radius,
                };
                if other_idx == crate::level::PLAYER_BLOCK_ID {
                    let ci = level.consoleplayer;
                    if gt_tmthing != TargetRef::Player(ci) {
                        let cb = *crate::player::pbody(level, body, ci);
                        if cb.mobj_alive() {
                            let blockdist = cb.radius + gt_radius;
                            if Fixed((cb.x.0 - gt_tmx.0).abs()) < blockdist
                                && Fixed((cb.y.0 - gt_tmy.0).abs()) < blockdist
                            {
                                if !telefrag {
                                    return false;
                                }
                                crate::inter::damage_mobj(
                                    level,
                                    body,
                                    TargetRef::Player(ci),
                                    Some(gt_tmthing),
                                    Some(gt_tmthing),
                                    10000,
                                    rng,
                                );
                                sync_boom_stomp_clobber(
                                    level,
                                    boom_move,
                                    &mut gt_tmthing,
                                    &mut gt_tmx,
                                    &mut gt_tmy,
                                );
                            }
                        }
                    }
                    cur = next;
                    continue;
                }
                let self_thing = match gt_tmthing {
                    TargetRef::Mobj(mi) => mi == other_idx,
                    TargetRef::Player(pi) => {
                        level.player_mobj.get(pi).copied().flatten() == Some(other_idx)
                    }
                };
                if self_thing {
                    cur = next;
                    continue;
                }
                let (other_flags, other_radius, other_x, other_y) = {
                    let mo = &level.things[other_idx];
                    (mo.flags, mo.radius, mo.x, mo.y)
                };
                if (other_flags & MF_SHOOTABLE) != 0 {
                    let blockdist = other_radius + gt_radius;
                    if Fixed((other_x.0 - gt_tmx.0).abs()) < blockdist
                        && Fixed((other_y.0 - gt_tmy.0).abs()) < blockdist
                    {
                        if !telefrag {
                            return false;
                        }
                        crate::inter::damage_mobj(
                            level,
                            body,
                            TargetRef::Mobj(other_idx),
                            Some(gt_tmthing),
                            Some(gt_tmthing),
                            10000,
                            rng,
                        );
                        sync_boom_stomp_clobber(
                            level,
                            boom_move,
                            &mut gt_tmthing,
                            &mut gt_tmx,
                            &mut gt_tmy,
                        );
                    }
                }
                cur = next;
            }
        }
    }

    // Move is ok: link the thing into its new position.
    match mover {
        TargetRef::Player(_pi) => {
            level.player_unlink(body.player_index);
            body.floorz = tmfloorz;
            body.ceilingz = tmceilingz;
            body.x = x;
            body.y = y;
            level.player_link(body);
        }
        TargetRef::Mobj(idx) => {
            level.unset_thing_position(idx);
            level.things[idx].floorz = tmfloorz;
            level.things[idx].ceilingz = tmceilingz;
            level.things[idx].x = x;
            level.things[idx].y = y;
            level.set_thing_position(idx);
        }
    }

    true
}