//! Line-of-sight visibility checks using the REJECT table and BSP traversal.
//! Exact 1:1 port of `doom_og/p_sight.c` (0 `P_Random()` calls).

use doom_wad::map::{ML_TWOSIDED, NF_SUBSECTOR};

use crate::compat::CompatFlags;
use crate::fixed::{Fixed, FRACBITS};
use crate::level::{DivLine, Level, BOXBOTTOM, BOXLEFT, BOXRIGHT, BOXTOP};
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
    bbox: [Fixed; 4],
}

/// Synthetic "null sector" heights used by the Vanilla missed-backside
/// overrun emulation. Values are the little-endian 32-bit words read from the
/// emulated DOS memory dump (`dos622`): offset 0 = floorheight, offset 4 =
/// ceilingheight, interpreted as `fixed_t`.
const NULL_SECTOR_FLOOR_HEIGHT: Fixed = Fixed(0x0019_9257);
const NULL_SECTOR_CEILING_HEIGHT: Fixed = Fixed(0x0070_06F4);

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

/// Resolve the back-sector heights used by a two-sided sight trace. A missing
/// back side uses the synthetic null sector only when Vanilla missed-backside
/// overrun emulation is active and Boom compatibility is not.
fn sight_back_sector_heights(
    back_sector: Option<usize>,
    compat: CompatFlags,
    missedbackside_emulate: bool,
    sector_heights: impl Fn(usize) -> Option<(Fixed, Fixed)>,
) -> Option<(Fixed, Fixed)> {
    match back_sector {
        Some(idx) => sector_heights(idx),
        None if !compat.contains(CompatFlags::BOOM_BASE) && missedbackside_emulate => {
            Some((NULL_SECTOR_FLOOR_HEIGHT, NULL_SECTOR_CEILING_HEIGHT))
        }
        None => None,
    }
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

        // Boom `P_CrossSubsector` (`P_SIGHT.C:93-100`): quick line bbox
        // rejection against the sight trajectory bbox.
        if level.compat.contains(CompatFlags::BOOM_AI)
            && (line.bbox[BOXLEFT] > trace.bbox[BOXRIGHT]
                || line.bbox[BOXRIGHT] < trace.bbox[BOXLEFT]
                || line.bbox[BOXBOTTOM] > trace.bbox[BOXTOP]
                || line.bbox[BOXTOP] < trace.bbox[BOXBOTTOM])
        {
            continue;
        }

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
            return false;
        }

        // Missed back side on two-sided lines: with the Vanilla overrun
        // emulation active, sight checks use the synthetic null sector.
        let Some((back_floor, back_ceiling)) = sight_back_sector_heights(
            seg.back_sector,
            level.compat,
            level.overrun_missedbackside_emulate,
            |idx| {
                level
                    .sectors
                    .get(idx)
                    .map(|back| (back.floor_height, back.ceiling_height))
            },
        ) else {
            return false;
        };
        let Some(front) = level.sectors.get(seg.front_sector) else {
            return false;
        };

        // No wall to block sight with?
        if front.floor_height == back_floor && front.ceiling_height == back_ceiling {
            continue;
        }

        let opentop = if front.ceiling_height < back_ceiling {
            front.ceiling_height
        } else {
            back_ceiling
        };
        let openbottom = if front.floor_height > back_floor {
            front.floor_height
        } else {
            back_floor
        };

        // Quick test for totally closed doors.
        if openbottom >= opentop {
            return false;
        }

        let frac = intercept_vector2(&trace.strace, &divl);

        if front.floor_height != back_floor {
            let slope = (openbottom - trace.sightzstart).div(frac);
            if slope > trace.bottomslope {
                trace.bottomslope = slope;
            }
        }

        if front.ceiling_height != back_ceiling {
            let slope = (opentop - trace.sightzstart).div(frac);
            if slope < trace.topslope {
                trace.topslope = slope;
            }
        }

        if trace.topslope <= trace.bottomslope {
            return false;
        }
    }

    true
}

/// Vanilla `P_CrossBSPNode` (`doom_og/p_sight.c:257-290`).
fn cross_bsp_node(level: &mut Level, bspnum: i32, trace: &mut SightTrace) -> bool {
    if (bspnum & NF_SUBSECTOR) != 0 {
        if bspnum == -1 {
            return cross_subsector(level, 0, trace);
        }
        return cross_subsector(level, (bspnum & !NF_SUBSECTOR) as usize, trace);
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
    if !cross_bsp_node(level, bsp.children[side as usize], trace) {
        return false;
    }

    // The partition plane is crossed here.
    if side == divline_side(trace.t2x, trace.t2y, &node_div) {
        // The line doesn't touch the other side.
        return true;
    }

    // Cross the ending side.
    cross_bsp_node(level, bsp.children[(side ^ 1) as usize], trace)
}

/// Boom `P_CheckSight` (`P_SIGHT.C:233-246`) heightsec blocking check.
/// `hs1`/`hs2` are the fake floor/ceiling heights for `t1`'s and `t2`'s
/// sectors when `heightsec != -1`. Keeps Boom's exact asymmetric height terms
/// (`t2.z + t1.height` in the `hs1` ceiling test, `t1.z + t2.height` in `hs2`).
fn boom_heightsec_blocked(
    t1: SightTarget,
    t2: SightTarget,
    hs1: Option<(Fixed, Fixed)>,
    hs2: Option<(Fixed, Fixed)>,
) -> bool {
    let t1_top = t1.z.0.wrapping_add(t1.height.0);
    let t2_top = t2.z.0.wrapping_add(t2.height.0);
    let t2_z_plus_t1_h = t2.z.0.wrapping_add(t1.height.0);
    let t1_z_plus_t2_h = t1.z.0.wrapping_add(t2.height.0);

    if let Some((floor, ceiling)) = hs1 {
        if (t1_top <= floor.0 && t2.z.0 >= floor.0)
            || (t1.z.0 >= ceiling.0 && t2_z_plus_t1_h <= ceiling.0)
        {
            return true;
        }
    }
    if let Some((floor, ceiling)) = hs2 {
        if (t2_top <= floor.0 && t1.z.0 >= floor.0)
            || (t2.z.0 >= ceiling.0 && t1_z_plus_t2_h <= ceiling.0)
        {
            return true;
        }
    }
    false
}

/// Vanilla `P_CheckSight` (`doom_og/p_sight.c:300-347`), plus Boom's
/// heightsec/bbox path under `BOOM_AI`.
/// Returns `true` if a straight line from `t1`'s eyes to any part of `t2` is unobstructed.
pub fn check_sight(level: &mut Level, t1: SightTarget, t2: SightTarget) -> bool {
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
    if rejected {
        return false;
    }

    // Boom `P_CheckSight` (`P_SIGHT.C:233-246`): fake floors/ceilings
    // (`heightsec`) block monster view. Preserve Boom's exact endpoint height
    // expressions, including the source's asymmetric height terms.
    if level.compat.contains(CompatFlags::BOOM_AI) {
        let hs1 = level
            .sectors
            .get(t1.sector)
            .and_then(|s| s.heightsec)
            .and_then(|hs| {
                level
                    .sectors
                    .get(hs)
                    .map(|h| (h.floor_height, h.ceiling_height))
            });
        let hs2 = level
            .sectors
            .get(t2.sector)
            .and_then(|s| s.heightsec)
            .and_then(|hs| {
                level
                    .sectors
                    .get(hs)
                    .map(|h| (h.floor_height, h.ceiling_height))
            });
        if boom_heightsec_blocked(t1, t2, hs1, hs2) {
            return false;
        }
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

    let mut bbox = [Fixed::ZERO; 4];
    if t1.x > t2.x {
        bbox[BOXRIGHT] = t1.x;
        bbox[BOXLEFT] = t2.x;
    } else {
        bbox[BOXRIGHT] = t2.x;
        bbox[BOXLEFT] = t1.x;
    }
    if t1.y > t2.y {
        bbox[BOXTOP] = t1.y;
        bbox[BOXBOTTOM] = t2.y;
    } else {
        bbox[BOXTOP] = t2.y;
        bbox[BOXBOTTOM] = t1.y;
    }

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
        bbox,
    };

    // The head node is the last node output.
    cross_bsp_node(level, (level.nodes.len() as i32) - 1, &mut trace)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn target(z: i32, height: i32) -> SightTarget {
        SightTarget {
            x: Fixed::from_int(0),
            y: Fixed::from_int(0),
            z: Fixed::from_int(z),
            height: Fixed::from_int(height),
            sector: 0,
        }
    }

    #[test]
    fn boom_heightsec_blocks_floor_and_ceiling_cases() {
        // s1 fake floor: t1 bottom <= floor and t2 z >= floor.
        let hs1 = Some((Fixed::from_int(32), Fixed::from_int(200)));
        assert!(boom_heightsec_blocked(
            target(0, 32),
            target(32, 56),
            hs1,
            None
        ));
        assert!(!boom_heightsec_blocked(
            target(0, 32),
            target(31, 56),
            hs1,
            None
        ));

        // s1 fake ceiling: t1.z >= ceil and t2.z + t1.height <= ceil
        // (Boom uses t1->height in this term).
        let hs1 = Some((Fixed::from_int(0), Fixed::from_int(100)));
        assert!(boom_heightsec_blocked(
            target(100, 40),
            target(60, 10),
            hs1,
            None
        ));
        // t2.z(61) + t1.height(40) = 101 > 100: not blocked.
        assert!(!boom_heightsec_blocked(
            target(100, 40),
            target(61, 10),
            hs1,
            None
        ));

        // s2 fake floor: t2 bottom <= floor and t1 z >= floor.
        let hs2 = Some((Fixed::from_int(50), Fixed::from_int(200)));
        assert!(boom_heightsec_blocked(
            target(50, 56),
            target(10, 40),
            None,
            hs2
        ));
        assert!(!boom_heightsec_blocked(
            target(49, 56),
            target(10, 40),
            None,
            hs2
        ));

        // s2 fake ceiling: t2.z >= ceil and t1.z + t2.height <= ceil
        // (Boom uses t2->height in this term).
        let hs2 = Some((Fixed::from_int(0), Fixed::from_int(90)));
        assert!(boom_heightsec_blocked(
            target(60, 10),
            target(90, 30),
            None,
            hs2
        ));
        assert!(!boom_heightsec_blocked(
            target(61, 10),
            target(90, 30),
            None,
            hs2
        ));

        // No heightsec: never blocks.
        assert!(!boom_heightsec_blocked(
            target(0, 56),
            target(0, 56),
            None,
            None
        ));
    }

    #[test]
    fn missed_backside_sight_uses_null_sector_only_for_vanilla_overrun() {
        let real = |_idx: usize| Some((Fixed::from_int(1), Fixed::from_int(2)));
        assert_eq!(
            sight_back_sector_heights(
                None,
                CompatFlags::EMPTY,
                true,
                real
            ),
            Some((NULL_SECTOR_FLOOR_HEIGHT, NULL_SECTOR_CEILING_HEIGHT))
        );
        assert_eq!(
            sight_back_sector_heights(None, CompatFlags::EMPTY, false, real),
            None
        );
        assert_eq!(
            sight_back_sector_heights(None, CompatFlags::BOOM_BASE, true, real),
            None
        );
        assert_eq!(
            sight_back_sector_heights(Some(3), CompatFlags::EMPTY, true, real),
            Some((Fixed::from_int(1), Fixed::from_int(2)))
        );
        assert_eq!(
            sight_back_sector_heights(
                Some(3),
                CompatFlags::EMPTY,
                true,
                |_| None
            ),
            None
        );
    }
}
