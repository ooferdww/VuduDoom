//! Line-of-sight visibility checks using the REJECT table and BSP traversal.
//! Exact 1:1 port of `doom_og/p_sight.c` (0 `P_Random()` calls).

use doom_wad::map::{ML_TWOSIDED, NF_SUBSECTOR};

use crate::fixed::{Fixed, FRACBITS};
use crate::level::{DivLine, Level};
use crate::player::PlayerBody;
use crate::things::TargetRef;

/// Position, height, and sector of an endpoint for `check_sight`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SightTarget {
    pub x: Fixed,
    pub y: Fixed,
    pub z: Fixed,
    pub height: Fixed,
    pub sector: usize,
}

struct SightTrace {
    sightzstart: Fixed,
    topslope: Fixed,
    bottomslope: Fixed,
    strace: DivLine,
    t2x: Fixed,
    t2y: Fixed,
    trace: bool,
}

/// Vanilla `P_DivlineSide` (`doom_og/p_sight.c:54-99`).
/// Returns side 0 (front), 1 (back), or 2 (on).
///
/// Faithfully preserves the Vanilla Doom 1.10 bug at `p_sight.c:78`:
/// when `node.dy == 0`, it compares `x == node.y` instead of `y == node.y`.
pub fn divline_side(x: Fixed, y: Fixed, node: &DivLine) -> i32 {
    if node.dx.0 == 0 {
        if x.0 == node.x.0 {
            return 2;
        }
        if x.0 <= node.x.0 {
            return i32::from(node.dy.0 > 0);
        }
        return i32::from(node.dy.0 < 0);
    }

    if node.dy.0 == 0 {
        // Intentional Vanilla bug (`p_sight.c:78`): compares `x == node->y`.
        if x.0 == node.y.0 {
            return 2;
        }
        if y.0 <= node.y.0 {
            return i32::from(node.dx.0 < 0);
        }
        return i32::from(node.dx.0 > 0);
    }

    let dx = x.0.wrapping_sub(node.x.0);
    let dy = y.0.wrapping_sub(node.y.0);

    let left = (node.dy.0 >> FRACBITS).wrapping_mul(dx >> FRACBITS);
    let right = (dy >> FRACBITS).wrapping_mul(node.dx.0 >> FRACBITS);

    if right < left {
        return 0; // front side
    }
    if left == right {
        return 2;
    }
    1 // back side
}

/// Vanilla `P_InterceptVector2` (`doom_og/p_sight.c:108-128`).
/// Returns the fractional intercept point along `v2`.
pub fn intercept_vector2(v2: &DivLine, v1: &DivLine) -> Fixed {
    let den = Fixed(v1.dy.0 >> 8).mul(v2.dx) - Fixed(v1.dx.0 >> 8).mul(v2.dy);
    if den.0 == 0 {
        return Fixed::ZERO;
    }
    let num = Fixed(v1.x.0.wrapping_sub(v2.x.0) >> 8).mul(v1.dy)
        + Fixed(v2.y.0.wrapping_sub(v1.y.0) >> 8).mul(v1.dx);
    num.div(den)
}

/// Vanilla `P_CrossSubsector` (`doom_og/p_sight.c:135-248`).
fn cross_subsector(level: &mut Level, num: usize, trace: &mut SightTrace) -> bool {
    let Some(sub) = level.subsectors.get(num).copied() else {
        return true;
    };

    let seg_end = sub.first_seg.saturating_add(sub.num_segs).min(level.segs.len());
    for seg_idx in sub.first_seg..seg_end {
        let seg = level.segs[seg_idx];
        let line_idx = seg.linedef;
        let Some(line) = level.lines.get_mut(line_idx) else {
            continue;
        };

        // Already checked other side?
        if line.valid_count == level.valid_count {
            continue;
        }
        line.valid_count = level.valid_count;

        let v1 = line.v1;
        let v2 = line.v2;
        let line_flags = line.flags;

        let s1 = divline_side(v1.x, v1.y, &trace.strace);
        let s2 = divline_side(v2.x, v2.y, &trace.strace);
        if s1 == s2 {
            continue;
        }

        let divl = DivLine {
            x: v1.x,
            y: v1.y,
            dx: v2.x - v1.x,
            dy: v2.y - v1.y,
        };
        let s1 = divline_side(trace.strace.x, trace.strace.y, &divl);
        let s2 = divline_side(trace.t2x, trace.t2y, &divl);
        if s1 == s2 {
            continue;
        }

        // Stop because it is not two-sided anyway.
        if (line_flags & ML_TWOSIDED) == 0 {
            if trace.trace {
                eprintln!("[SIGHT] line={} flags={} 1-SIDED -> false", line_idx, line_flags);
            }
            return false;
        }

        let Some(back_idx) = seg.back_sector else {
            return false;
        };
        let (Some(front), Some(back)) = (
            level.sectors.get(seg.front_sector),
            level.sectors.get(back_idx),
        ) else {
            return false;
        };

        // No wall to block sight with?
        if front.floor_height == back.floor_height && front.ceiling_height == back.ceiling_height {
            continue;
        }

        let opentop = if front.ceiling_height < back.ceiling_height {
            front.ceiling_height
        } else {
            back.ceiling_height
        };
        let openbottom = if front.floor_height > back.floor_height {
            front.floor_height
        } else {
            back.floor_height
        };

        // Quick test for totally closed doors.
        if openbottom >= opentop {
            if trace.trace {
                eprintln!(
                    "[SIGHT] line={} flags={} front=({},{}) back=({},{}) CLOSED -> false",
                    line_idx,
                    line_flags,
                    front.floor_height.0 >> FRACBITS,
                    front.ceiling_height.0 >> FRACBITS,
                    back.floor_height.0 >> FRACBITS,
                    back.ceiling_height.0 >> FRACBITS,
                );
            }
            return false;
        }

        let frac = intercept_vector2(&trace.strace, &divl);

        if front.floor_height != back.floor_height {
            let slope = (openbottom - trace.sightzstart).div(frac);
            if slope > trace.bottomslope {
                trace.bottomslope = slope;
            }
        }

        if front.ceiling_height != back.ceiling_height {
            let slope = (opentop - trace.sightzstart).div(frac);
            if slope < trace.topslope {
                trace.topslope = slope;
            }
        }

        if trace.trace {
            eprintln!(
                "[SIGHT] line={} flags={} front=({},{}) back=({},{}) frac={} top={} bot={}",
                line_idx,
                line_flags,
                front.floor_height.0 >> FRACBITS,
                front.ceiling_height.0 >> FRACBITS,
                back.floor_height.0 >> FRACBITS,
                back.ceiling_height.0 >> FRACBITS,
                frac.0,
                trace.topslope.0,
                trace.bottomslope.0,
            );
        }

        if trace.topslope <= trace.bottomslope {
            return false;
        }
    }

    true
}

/// Vanilla `P_CrossBSPNode` (`doom_og/p_sight.c:257-290`).
fn cross_bsp_node(level: &mut Level, bspnum: i32, trace: &mut SightTrace) -> bool {
    if (bspnum & (NF_SUBSECTOR as i32)) != 0 {
        if bspnum == -1 {
            return cross_subsector(level, 0, trace);
        }
        return cross_subsector(level, (bspnum & !(NF_SUBSECTOR as i32)) as usize, trace);
    }

    let Some(bsp) = level.nodes.get(bspnum as usize).copied() else {
        return true;
    };

    let node_div = DivLine {
        x: bsp.x,
        y: bsp.y,
        dx: bsp.dx,
        dy: bsp.dy,
    };

    // Decide which side the start point is on.
    let mut side = divline_side(trace.strace.x, trace.strace.y, &node_div);
    if side == 2 {
        side = 0; // an "on" should cross both sides
    }

    // Cross the starting side.
    if !cross_bsp_node(level, bsp.children[side as usize] as i32, trace) {
        return false;
    }

    // The partition plane is crossed here.
    if side == divline_side(trace.t2x, trace.t2y, &node_div) {
        // The line doesn't touch the other side.
        return true;
    }

    // Cross the ending side.
    cross_bsp_node(level, bsp.children[(side ^ 1) as usize] as i32, trace)
}

/// Vanilla `P_CheckSight` (`doom_og/p_sight.c:300-347`).
/// Returns `true` if a straight line from `t1`'s eyes to any part of `t2` is unobstructed.
pub fn check_sight(level: &mut Level, t1: SightTarget, t2: SightTarget) -> bool {
    check_sight_traced(level, t1, t2, false)
}

pub fn check_sight_traced(
    level: &mut Level,
    t1: SightTarget,
    t2: SightTarget,
    trace_sight: bool,
) -> bool {
    // First check for trivial rejection via REJECT table.
    let numsectors = level.sectors.len();
    let pnum = t1.sector * numsectors + t2.sector;
    let bytenum = pnum >> 3;
    let bitnum = 1u8 << (pnum & 7);
    let rejected = level
        .reject
        .get(bytenum)
        .map(|&byte| (byte & bitnum) != 0)
        .unwrap_or(false);
    if trace_sight {
        eprintln!(
            "[SIGHT] start=({},{},{},sec={}) target=({},{},{},sec={}) reject={}",
            t1.x.0 >> FRACBITS,
            t1.y.0 >> FRACBITS,
            t1.z.0 >> FRACBITS,
            t1.sector,
            t2.x.0 >> FRACBITS,
            t2.y.0 >> FRACBITS,
            t2.z.0 >> FRACBITS,
            t2.sector,
            rejected,
        );
    }
    if rejected {
        return false;
    }

    // An unobstructed LOS is possible. Look from eyes of t1 to any part of t2.
    level.valid_count = level.valid_count.wrapping_add(1);

    let sightzstart = Fixed(
        t1.z.0
            .wrapping_add(t1.height.0)
            .wrapping_sub(t1.height.0 >> 2),
    );
    let topslope = Fixed(t2.z.0.wrapping_add(t2.height.0).wrapping_sub(sightzstart.0));
    let bottomslope = Fixed(t2.z.0.wrapping_sub(sightzstart.0));

    let mut trace = SightTrace {
        sightzstart,
        topslope,
        bottomslope,
        strace: DivLine {
            x: t1.x,
            y: t1.y,
            dx: t2.x - t1.x,
            dy: t2.y - t1.y,
        },
        t2x: t2.x,
        t2y: t2.y,
        trace: trace_sight,
    };

    // The head node is the last node output.
    let res = cross_bsp_node(level, (level.nodes.len() as i32) - 1, &mut trace);
    if trace_sight {
        eprintln!("[SIGHT] result={}", res);
    }
    res
}

/// Resolve a `TargetRef` into a `SightTarget` for `check_sight`.
pub fn sight_target_for(level: &Level, body: &PlayerBody, target: TargetRef) -> Option<SightTarget> {
    match target {
        TargetRef::Player(pi) => {
            let body = crate::player::pbody(level, body, pi);
            let ss = level.point_in_subsector(body.x, body.y);
            let sector = level.subsectors.get(ss).map(|s| s.sector).unwrap_or(0);
            // Vanilla `P_KillMobj` (`doom_og/p_inter.c:681`) shrinks a dead
            // player's height (`>>= 2`), and `P_CheckSight`
            // (`doom_og/p_sight.c:334-336`) uses the live mobj height.
            Some(SightTarget {
                x: body.x,
                y: body.y,
                z: body.z,
                height: body.height,
                sector,
            })
        }
        TargetRef::Mobj(idx) => {
            let mo = level.things.get(idx)?;
            let sector = level
                .subsectors
                .get(mo.subsector)
                .map(|s| s.sector)
                .unwrap_or(0);
            Some(SightTarget {
                x: mo.x,
                y: mo.y,
                z: mo.z,
                height: mo.height,
                sector,
            })
        }
    }
}

/// Convenience wrapper: `P_CheckSight` between two `TargetRef`s.
pub fn check_sight_refs(
    level: &mut Level,
    body: &PlayerBody,
    t1: TargetRef,
    t2: TargetRef,
) -> bool {
    let (Some(s1), Some(s2)) = (
        sight_target_for(level, body, t1),
        sight_target_for(level, body, t2),
    ) else {
        return false;
    };
    check_sight(level, s1, s2)
}
