use doom_wad::map::ML_TWOSIDED;

use crate::compat::CompatFlags;
use crate::doors::{ev_do_door, move_plane, tick_doors, CrushMode, DoorType, PlaneResult};
use crate::fixed::{Fixed, FRACUNIT};
use crate::intermission::ExitKind;
use crate::level::Level;
use crate::lights::{ev_light_turn_on, ev_start_light_strobing, ev_turn_tag_lights_off};
use crate::switches::{change_switch_texture, tick_buttons};
use crate::player::PlayerBody;
use crate::rng::DoomRng;

pub const FLOORSPEED: Fixed = Fixed(FRACUNIT);
pub const PLATSPEED: Fixed = Fixed(FRACUNIT);
pub const PLATWAIT: i32 = 3;
pub const CEILSPEED: Fixed = Fixed(FRACUNIT);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloorType {
    LowerFloor,
    LowerFloorToLowest,
    TurboLower,
    RaiseFloor,
    RaiseFloorToNearest,
    RaiseFloor24,
    RaiseFloor512,
    RaiseFloorCrush,
    RaiseFloorTurbo,
    RaiseFloor24AndChange,
    RaiseToTexture,
    LowerAndChange,
    DonutRaise,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FloorThinker {
    pub sector: usize,
    pub floor_type: FloorType,
    pub crush: CrushMode,
    pub direction: i32,
    pub speed: Fixed,
    pub dest_height: Fixed,
    pub new_special: i16,
    pub texture: [u8; 8],
    pub active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlatType {
    PerpetualRaise,
    DownWaitUpStay,
    RaiseAndChange,
    RaiseToNearestAndChange,
    BlazeDWUS,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlatStatus {
    Up,
    Down,
    Waiting,
    InStasis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlatThinker {
    pub sector: usize,
    pub plat_type: PlatType,
    pub status: PlatStatus,
    pub old_status: PlatStatus,
    pub speed: Fixed,
    pub low: Fixed,
    pub high: Fixed,
    pub wait: i32,
    pub count: i32,
    pub crush: bool,
    pub tag: i16,
    pub active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CeilingType {
    LowerToFloor,
    RaiseToHighest,
    LowerAndCrush,
    CrushAndRaise,
    FastCrushAndRaise,
    SilentCrushAndRaise,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CeilingThinker {
    pub sector: usize,
    pub ceiling_type: CeilingType,
    pub bottom_height: Fixed,
    pub top_height: Fixed,
    pub speed: Fixed,
    pub crush: bool,
    pub direction: i32,
    pub old_direction: i32,
    pub tag: i16,
    pub active: bool,
}

/// Vanilla `EV_DoFloor` (`p_floor.c`).
pub fn ev_do_floor(level: &mut Level, line_idx: usize, floor_type: FloorType) -> bool {
    let tag = level.lines[line_idx].tag;
    ev_do_floor_internal(level, tag, Some(line_idx), floor_type)
}

/// Vanilla `EV_DoFloor` keyed directly by sector tag (used by `A_BossDeath`).
pub fn ev_do_floor_by_tag(level: &mut Level, tag: i16, floor_type: FloorType) -> bool {
    ev_do_floor_internal(level, tag, None, floor_type)
}

fn ev_do_floor_internal(
    level: &mut Level,
    tag: i16,
    line_idx: Option<usize>,
    floor_type: FloorType,
) -> bool {
    let matching = level.find_sectors_by_tag(tag);
    let mut triggered = false;

    for sec_idx in matching {
        if level.sectors[sec_idx].has_special_data {
            continue;
        }
        triggered = true;
        level.sectors[sec_idx].has_special_data = true;

        let sec_floor = level.sectors[sec_idx].floor_height;
        let sec_ceil = level.sectors[sec_idx].ceiling_height;
        let mut crush = CrushMode::None;
        let mut new_special = 0i16;
        let mut texture = [0u8; 8];

        let (direction, speed, dest_height) = match floor_type {
            FloorType::LowerFloor => (
                -1,
                FLOORSPEED,
                level.find_highest_floor_surrounding(sec_idx),
            ),
            FloorType::LowerFloorToLowest => (
                -1,
                FLOORSPEED,
                level.find_lowest_floor_surrounding(sec_idx),
            ),
            FloorType::LowerAndChange => {
                let dest = level.find_lowest_floor_surrounding(sec_idx);
                texture = level.sectors[sec_idx].floor_pic;
                for &li in &level.sectors[sec_idx].lines {
                    let ld = level.lines[li];
                    if (ld.flags & ML_TWOSIDED) != 0 {
                        let other_sec = if ld.front_sector == Some(sec_idx) {
                            ld.back_sector
                        } else {
                            ld.front_sector
                        };
                        if let Some(os) = other_sec {
                            if level.sectors[os].floor_height == dest {
                                texture = level.sectors[os].floor_pic;
                                new_special = level.sectors[os].special;
                                break;
                            }
                        }
                    }
                }
                (-1, FLOORSPEED, dest)
            }
            FloorType::TurboLower => {
                let mut h = level.find_highest_floor_surrounding(sec_idx);
                if h != sec_floor {
                    h = Fixed(h.0 + 8 * FRACUNIT);
                }
                (-1, Fixed(FLOORSPEED.0 * 4), h)
            }
            FloorType::RaiseFloor | FloorType::RaiseFloorCrush => {
                if floor_type == FloorType::RaiseFloorCrush {
                    crush = CrushMode::True;
                }
                let mut h = level.find_lowest_ceiling_surrounding(sec_idx);
                if h > sec_ceil {
                    h = sec_ceil;
                }
                if floor_type == FloorType::RaiseFloorCrush {
                    h = Fixed(h.0 - 8 * FRACUNIT);
                }
                (1, FLOORSPEED, h)
            }
            FloorType::RaiseFloorTurbo => (
                1,
                Fixed(FLOORSPEED.0 * 4),
                level.find_next_highest_floor(sec_idx, sec_floor),
            ),
            FloorType::RaiseFloorToNearest => (
                1,
                FLOORSPEED,
                level.find_next_highest_floor(sec_idx, sec_floor),
            ),
            FloorType::RaiseFloor24 => (1, FLOORSPEED, Fixed(sec_floor.0 + 24 * FRACUNIT)),
            FloorType::RaiseFloor24AndChange => {
                if let Some(front_sec) = line_idx.and_then(|li| level.lines[li].front_sector) {
                    level.sectors[sec_idx].floor_pic = level.sectors[front_sec].floor_pic;
                    level.sectors[sec_idx].special = level.sectors[front_sec].special;
                }
                (1, FLOORSPEED, Fixed(sec_floor.0 + 24 * FRACUNIT))
            }
            FloorType::RaiseFloor512 => (1, FLOORSPEED, Fixed(sec_floor.0 + 512 * FRACUNIT)),
            FloorType::RaiseToTexture => {
                // Vanilla `raiseToTexture` (`p_floor.c:372-401`): includes untextured (`-`)
                // lower sides as texture `0` (`AASHITTY`/`AASTINKY`) due to `bottomtexture >= 0`.
                let mut minsize = i32::MAX;
                let num_lines = level.sectors[sec_idx].lines.len();
                for i in 0..num_lines {
                    let li = level.sectors[sec_idx].lines[i];
                    let ld = level.lines[li];
                    if (ld.flags & ML_TWOSIDED) != 0 {
                        let h0 = level.texture_height(&ld.front_bot_tex).0;
                        if h0 < minsize {
                            minsize = h0;
                        }
                        let h1 = level.texture_height(&ld.back_bot_tex).0;
                        if h1 < minsize {
                            minsize = h1;
                        }
                    }
                }
                (1, FLOORSPEED, Fixed(sec_floor.0.wrapping_add(minsize)))
            }
            FloorType::DonutRaise => (1, Fixed(FLOORSPEED.0 / 2), sec_floor),
        };

        let idx = level.floors.len();
        level.floors.push(FloorThinker {
            sector: sec_idx,
            floor_type,
            crush,
            direction,
            speed,
            dest_height,
            new_special,
            texture,
            active: true,
        });
        level.thinker_order.push(crate::level::ThinkerRef::Floor(idx));
    }

    triggered
}

/// Vanilla `T_MoveFloor` (`p_floor.c`): advance a single floor thinker by one tic.
pub fn tick_single_floor(level: &mut Level, body: &mut PlayerBody, i: usize, rng: &mut DoomRng) {
    if i >= level.floors.len() || !level.floors[i].active {
        return;
    }
    let mut f = level.floors[i];
    let res = move_plane(level, body, f.sector, f.speed, f.dest_height, f.crush, 0, f.direction, rng);
    if (level.level_time & 7) == 0 {
        let origin = level.sector_sound_origin(f.sector);
        level.emit_sound(crate::sound::SfxId::Stnmov, origin);
    }
    if res == PlaneResult::PastDest {
        let origin = level.sector_sound_origin(f.sector);
        level.emit_sound(crate::sound::SfxId::Pstop, origin);
        level.sectors[f.sector].has_special_data = false;
        if (f.direction == 1 && f.floor_type == FloorType::DonutRaise)
            || (f.direction == -1 && f.floor_type == FloorType::LowerAndChange)
        {
            level.sectors[f.sector].special = f.new_special;
            level.sectors[f.sector].floor_pic = f.texture;
        }
        f.active = false;
    }
    level.floors[i] = f;
}

/// Vanilla `T_MoveFloor` (`p_floor.c`).
pub fn tick_floors(level: &mut Level, body: &mut PlayerBody, rng: &mut DoomRng) {
    for i in 0..level.floors.len() {
        tick_single_floor(level, body, i, rng);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StairType {
    Build8,
    Turbo16,
}

/// Vanilla `EV_BuildStairs` (`p_floor.c`): raises a chain of adjacent sectors sharing `floor_pic`.
pub fn ev_build_stairs(level: &mut Level, line_idx: usize, stair_type: StairType) -> bool {
    let tag = level.lines[line_idx].tag;
    let matching = level.find_sectors_by_tag(tag);
    let mut triggered = false;

    let (speed, stairsize) = match stair_type {
        StairType::Build8 => (Fixed(FLOORSPEED.0 / 4), Fixed(8 * FRACUNIT)),
        StairType::Turbo16 => (Fixed(FLOORSPEED.0 * 4), Fixed(16 * FRACUNIT)),
    };

    for start_sec in matching {
        if level.sectors[start_sec].has_special_data {
            continue;
        }
        triggered = true;
        let mut sec_idx = start_sec;
        level.sectors[sec_idx].has_special_data = true;
        let mut height = level.sectors[sec_idx].floor_height + stairsize;
        let texture = level.sectors[sec_idx].floor_pic;

        // Vanilla `EV_BuildStairs` never initializes `floor->crush`
        // (`doom_og/p_floor.c:485-505,538-547`); Chocolate Doom `final` emulates
        // the truthy value with `STAIRS_UNINITIALIZED_CRUSH_FIELD_VALUE = 10`
        // (`chocolate-doom/p_floor.c:511,560`), which is non-zero for
        // `P_ChangeSector` crush damage but not equal to `true` (1) for
        // `T_MovePlane`'s blocked-plane test. PrBoom+/DSDA equivalent:
        // `prboom2/src/p_floor.c:827-843` + `p_map.c:3113-3114`.
        let idx = level.floors.len();
        level.floors.push(FloorThinker {
            sector: sec_idx,
            floor_type: FloorType::RaiseFloor,
            direction: 1,
            speed,
            dest_height: height,
            crush: CrushMode::Uninitialized,
            new_special: 0,
            texture: [0; 8],
            active: true,
        });
        level.thinker_order.push(crate::level::ThinkerRef::Floor(idx));

        loop {
            let mut ok = false;
            let num_lines = level.sectors[sec_idx].lines.len();
            for i in 0..num_lines {
                let li = level.sectors[sec_idx].lines[i];
                let ld = level.lines[li];
                if (ld.flags & ML_TWOSIDED) == 0 {
                    continue;
                }
                if ld.front_sector != Some(sec_idx) {
                    continue;
                }
                let Some(next_sec) = ld.back_sector else {
                    continue;
                };
                if level.sectors[next_sec].floor_pic != texture {
                    continue;
                }
                // Vanilla quirk (`p_floor.c:531`): increment `height` before checking `specialdata`.
                height += stairsize;
                if level.sectors[next_sec].has_special_data {
                    continue;
                }
                sec_idx = next_sec;
                level.sectors[sec_idx].has_special_data = true;
                let idx = level.floors.len();
                level.floors.push(FloorThinker {
                    sector: sec_idx,
                    floor_type: FloorType::RaiseFloor,
                    direction: 1,
                    speed,
                    dest_height: height,
                    crush: CrushMode::Uninitialized,
                    new_special: 0,
                    texture: [0; 8],
                    active: true,
                });
                level.thinker_order.push(crate::level::ThinkerRef::Floor(idx));
                ok = true;
                break;
            }
            if !ok {
                break;
            }
        }
    }

    triggered
}

/// Vanilla `EV_DoDonut` (`p_spec.c:1163-1221`): linedef special 9 (S1 Donut).
pub fn ev_do_donut(level: &mut Level, line_idx: usize) -> bool {
    let tag = level.lines[line_idx].tag;
    let matching = level.find_sectors_by_tag(tag);
    let mut triggered = false;

    for s1 in matching {
        if level.sectors[s1].has_special_data {
            continue;
        }
        triggered = true;

        let Some(&first_li) = level.sectors[s1].lines.first() else {
            continue;
        };
        let first_ld = level.lines[first_li];
        if (first_ld.flags & ML_TWOSIDED) == 0 {
            continue;
        }
        let s2_opt = if first_ld.front_sector == Some(s1) {
            first_ld.back_sector
        } else if first_ld.back_sector == Some(s1) {
            first_ld.front_sector
        } else {
            None
        };
        let Some(s2) = s2_opt else {
            continue;
        };

        let s2_lines_len = level.sectors[s2].lines.len();
        for i in 0..s2_lines_len {
            let li = level.sectors[s2].lines[i];
            let ld = level.lines[li];
            if (ld.flags & ML_TWOSIDED) == 0 || ld.back_sector == Some(s1) {
                continue;
            }
            let Some(s3) = ld.back_sector else {
                continue;
            };

            let s3_height = level.sectors[s3].floor_height;
            let s3_pic = level.sectors[s3].floor_pic;

            // Spawn rising slime (`s2`)
            level.sectors[s2].has_special_data = true;
            let idx_s2 = level.floors.len();
            level.floors.push(FloorThinker {
                sector: s2,
                floor_type: FloorType::DonutRaise,
                crush: CrushMode::None,
                direction: 1,
                speed: Fixed(FLOORSPEED.0 / 2),
                dest_height: s3_height,
                new_special: 0,
                texture: s3_pic,
                active: true,
            });
            level.thinker_order.push(crate::level::ThinkerRef::Floor(idx_s2));

            // Spawn lowering donut-hole (`s1`)
            level.sectors[s1].has_special_data = true;
            let idx_s1 = level.floors.len();
            level.floors.push(FloorThinker {
                sector: s1,
                floor_type: FloorType::LowerFloor,
                crush: CrushMode::None,
                direction: -1,
                speed: Fixed(FLOORSPEED.0 / 2),
                dest_height: s3_height,
                new_special: 0,
                texture: [0; 8],
                active: true,
            });
            level.thinker_order.push(crate::level::ThinkerRef::Floor(idx_s1));
            break;
        }
    }

    triggered
}

/// Vanilla `EV_DoPlat` (`p_plats.c`).
pub fn ev_do_plat(level: &mut Level, line_idx: usize, plat_type: PlatType, amount: i32) -> bool {
    ev_do_plat_with_rng(level, line_idx, plat_type, amount, None)
}

/// Vanilla `EV_DoPlat` (`p_plats.c`) with deterministic RNG for `PlatType::PerpetualRaise`.
pub fn ev_do_plat_with_rng(
    level: &mut Level,
    line_idx: usize,
    plat_type: PlatType,
    amount: i32,
    mut rng: Option<&mut DoomRng>,
) -> bool {
    let tag = level.lines[line_idx].tag;

    if plat_type == PlatType::PerpetualRaise {
        for p in &mut level.plats {
            if p.active && p.tag == tag && p.status == PlatStatus::InStasis {
                p.status = p.old_status;
            }
        }
    }

    let matching = level.find_sectors_by_tag(tag);
    let mut triggered = false;

    for sec_idx in matching {
        if level.sectors[sec_idx].has_special_data {
            continue;
        }
        triggered = true;
        level.sectors[sec_idx].has_special_data = true;

        let sec_floor = level.sectors[sec_idx].floor_height;
        let (speed, low, high, wait, status) = match plat_type {
            PlatType::RaiseToNearestAndChange => {
                if let Some(front_sec) = level.lines[line_idx].front_sector {
                    level.sectors[sec_idx].floor_pic = level.sectors[front_sec].floor_pic;
                }
                level.sectors[sec_idx].special = 0;
                (
                    Fixed(PLATSPEED.0 / 2),
                    sec_floor,
                    level.find_next_highest_floor(sec_idx, sec_floor),
                    0,
                    PlatStatus::Up,
                )
            }
            PlatType::RaiseAndChange => {
                if let Some(front_sec) = level.lines[line_idx].front_sector {
                    level.sectors[sec_idx].floor_pic = level.sectors[front_sec].floor_pic;
                }
                (
                    Fixed(PLATSPEED.0 / 2),
                    sec_floor,
                    Fixed(sec_floor.0 + amount * FRACUNIT),
                    0,
                    PlatStatus::Up,
                )
            }
            PlatType::DownWaitUpStay => {
                let mut l = level.find_lowest_floor_surrounding(sec_idx);
                if l > sec_floor {
                    l = sec_floor;
                }
                (Fixed(PLATSPEED.0 * 4), l, sec_floor, 35 * PLATWAIT, PlatStatus::Down)
            }
            PlatType::BlazeDWUS => {
                let mut l = level.find_lowest_floor_surrounding(sec_idx);
                if l > sec_floor {
                    l = sec_floor;
                }
                (Fixed(PLATSPEED.0 * 8), l, sec_floor, 35 * PLATWAIT, PlatStatus::Down)
            }
            PlatType::PerpetualRaise => {
                let mut l = level.find_lowest_floor_surrounding(sec_idx);
                if l > sec_floor {
                    l = sec_floor;
                }
                let mut h = level.find_highest_floor_surrounding(sec_idx);
                if h < sec_floor {
                    h = sec_floor;
                }
                // Vanilla `p_plats.c`: `plat->status = P_Random() & 1;` (0 = up, 1 = down)
                let status = if let Some(r) = rng.as_deref_mut() {
                    if (r.p_random() & 1) == 0 {
                        PlatStatus::Up
                    } else {
                        PlatStatus::Down
                    }
                } else {
                    PlatStatus::Up
                };
                (PLATSPEED, l, h, 35 * PLATWAIT, status)
            }
        };

        let idx = level.plats.len();
        level.plats.push(PlatThinker {
            sector: sec_idx,
            plat_type,
            status,
            old_status: status,
            speed,
            low,
            high,
            wait,
            count: 0,
            crush: false,
            tag,
            active: true,
        });
        level.thinker_order.push(crate::level::ThinkerRef::Plat(idx));
        let sfx = match plat_type {
            PlatType::RaiseAndChange | PlatType::RaiseToNearestAndChange => {
                crate::sound::SfxId::Stnmov
            }
            _ => crate::sound::SfxId::Pstart,
        };
        let origin = level.sector_sound_origin(sec_idx);
        level.emit_sound(sfx, origin);
    }

    triggered
}

/// Vanilla `EV_StopPlat` (`p_plats.c`).
pub fn ev_stop_plat(level: &mut Level, line_idx: usize) {
    let tag = level.lines[line_idx].tag;
    for p in &mut level.plats {
        if p.active && p.tag == tag && p.status != PlatStatus::InStasis {
            p.old_status = p.status;
            p.status = PlatStatus::InStasis;
        }
    }
}

/// Vanilla `T_PlatRaise` (`p_plats.c`): advance a single plat thinker by one tic.
pub fn tick_single_plat(level: &mut Level, body: &mut PlayerBody, i: usize, rng: &mut DoomRng) {
    if i >= level.plats.len() || !level.plats[i].active {
        return;
    }
    let mut p = level.plats[i];

        match p.status {
            PlatStatus::Up => {
                let res = move_plane(level, body, p.sector, p.speed, p.high, CrushMode::from_bool(p.crush), 0, 1, rng);
                if matches!(p.plat_type, PlatType::RaiseAndChange | PlatType::RaiseToNearestAndChange)
                    && (level.level_time & 7) == 0
                {
                    let origin = level.sector_sound_origin(p.sector);
                    level.emit_sound(crate::sound::SfxId::Stnmov, origin);
                }
                if res == PlaneResult::Crushed && !p.crush {
                    p.count = p.wait;
                    p.status = PlatStatus::Down;
                    let origin = level.sector_sound_origin(p.sector);
                    level.emit_sound(crate::sound::SfxId::Pstart, origin);
                } else if res == PlaneResult::PastDest {
                    p.count = p.wait;
                    p.status = PlatStatus::Waiting;
                    let origin = level.sector_sound_origin(p.sector);
                    level.emit_sound(crate::sound::SfxId::Pstop, origin);
                    if matches!(
                        p.plat_type,
                        PlatType::BlazeDWUS
                            | PlatType::DownWaitUpStay
                            | PlatType::RaiseAndChange
                            | PlatType::RaiseToNearestAndChange
                    ) {
                        level.sectors[p.sector].has_special_data = false;
                        p.active = false;
                    }
                }
            }
            PlatStatus::Down => {
                let res = move_plane(level, body, p.sector, p.speed, p.low, CrushMode::None, 0, -1, rng);
                if res == PlaneResult::PastDest {
                    p.count = p.wait;
                    p.status = PlatStatus::Waiting;
                    let origin = level.sector_sound_origin(p.sector);
                    level.emit_sound(crate::sound::SfxId::Pstop, origin);
                }
            }
            PlatStatus::Waiting => {
                p.count -= 1;
                if p.count == 0 {
                    if level.sectors[p.sector].floor_height == p.low {
                        p.status = PlatStatus::Up;
                    } else {
                        p.status = PlatStatus::Down;
                    }
                    let origin = level.sector_sound_origin(p.sector);
                    level.emit_sound(crate::sound::SfxId::Pstart, origin);
                }
            }
            PlatStatus::InStasis => {}
        }

    level.plats[i] = p;
}

/// Vanilla `T_PlatRaise` (`p_plats.c`).
pub fn tick_plats(level: &mut Level, body: &mut PlayerBody, rng: &mut DoomRng) {
    for i in 0..level.plats.len() {
        tick_single_plat(level, body, i, rng);
    }
}

/// Vanilla `EV_DoCeiling` (`p_ceilng.c`).
pub fn ev_do_ceiling(level: &mut Level, line_idx: usize, ceiling_type: CeilingType) -> bool {
    let tag = level.lines[line_idx].tag;

    if matches!(
        ceiling_type,
        CeilingType::FastCrushAndRaise
            | CeilingType::SilentCrushAndRaise
            | CeilingType::CrushAndRaise
    ) {
        for c in &mut level.ceilings {
            if c.active && c.tag == tag && c.direction == 0 {
                c.direction = c.old_direction;
            }
        }
    }

    let matching = level.find_sectors_by_tag(tag);
    let mut triggered = false;

    for sec_idx in matching {
        if level.sectors[sec_idx].has_special_data {
            continue;
        }
        triggered = true;
        level.sectors[sec_idx].has_special_data = true;

        let sec_floor = level.sectors[sec_idx].floor_height;
        let sec_ceil = level.sectors[sec_idx].ceiling_height;
        let sec_tag = level.sectors[sec_idx].tag;

        let (crush, top_height, bottom_height, direction, speed) = match ceiling_type {
            CeilingType::FastCrushAndRaise => (
                true,
                sec_ceil,
                Fixed(sec_floor.0 + 8 * FRACUNIT),
                -1,
                Fixed(CEILSPEED.0 * 2),
            ),
            CeilingType::SilentCrushAndRaise | CeilingType::CrushAndRaise => {
                (true, sec_ceil, Fixed(sec_floor.0 + 8 * FRACUNIT), -1, CEILSPEED)
            }
            CeilingType::LowerAndCrush => {
                (false, sec_ceil, Fixed(sec_floor.0 + 8 * FRACUNIT), -1, CEILSPEED)
            }
            CeilingType::LowerToFloor => (false, sec_ceil, sec_floor, -1, CEILSPEED),
            CeilingType::RaiseToHighest => (
                false,
                level.find_highest_ceiling_surrounding(sec_idx),
                sec_floor,
                1,
                CEILSPEED,
            ),
        };

        let idx = level.ceilings.len();
        level.ceilings.push(CeilingThinker {
            sector: sec_idx,
            ceiling_type,
            bottom_height,
            top_height,
            speed,
            crush,
            direction,
            old_direction: direction,
            tag: sec_tag,
            active: true,
        });
        level.thinker_order.push(crate::level::ThinkerRef::Ceiling(idx));
    }

    triggered
}

/// Vanilla `EV_CeilingCrushStop` (`p_ceilng.c`).
pub fn ev_ceiling_crush_stop(level: &mut Level, line_idx: usize) -> bool {
    let tag = level.lines[line_idx].tag;
    let mut stopped = false;
    for c in &mut level.ceilings {
        if c.active && c.tag == tag && c.direction != 0 {
            c.old_direction = c.direction;
            c.direction = 0;
            stopped = true;
        }
    }
    stopped
}

/// Vanilla `T_MoveCeiling` (`p_ceilng.c`): advance a single ceiling thinker by one tic.
pub fn tick_single_ceiling(level: &mut Level, body: &mut PlayerBody, i: usize, rng: &mut DoomRng) {
    if i >= level.ceilings.len() || !level.ceilings[i].active {
        return;
    }
    let mut c = level.ceilings[i];

        match c.direction {
            1 => {
                let res = move_plane(level, body, c.sector, c.speed, c.top_height, CrushMode::None, 1, 1, rng);
                if (level.level_time & 7) == 0 && c.ceiling_type != CeilingType::SilentCrushAndRaise {
                    let origin = level.sector_sound_origin(c.sector);
                    level.emit_sound(crate::sound::SfxId::Stnmov, origin);
                }
                if res == PlaneResult::PastDest {
                    match c.ceiling_type {
                        CeilingType::RaiseToHighest => {
                            level.sectors[c.sector].has_special_data = false;
                            c.active = false;
                        }
                        CeilingType::SilentCrushAndRaise => {
                            let origin = level.sector_sound_origin(c.sector);
                            level.emit_sound(crate::sound::SfxId::Pstop, origin);
                            c.direction = -1;
                        }
                        CeilingType::FastCrushAndRaise | CeilingType::CrushAndRaise => {
                            c.direction = -1;
                        }
                        _ => {}
                    }
                }
            }
            -1 => {
                let res = move_plane(level, body, c.sector, c.speed, c.bottom_height, CrushMode::from_bool(c.crush), 1, -1, rng);
                if (level.level_time & 7) == 0 && c.ceiling_type != CeilingType::SilentCrushAndRaise {
                    let origin = level.sector_sound_origin(c.sector);
                    level.emit_sound(crate::sound::SfxId::Stnmov, origin);
                }
                if res == PlaneResult::PastDest {
                    match c.ceiling_type {
                        CeilingType::SilentCrushAndRaise => {
                            let origin = level.sector_sound_origin(c.sector);
                            level.emit_sound(crate::sound::SfxId::Pstop, origin);
                            c.speed = CEILSPEED;
                            c.direction = 1;
                        }
                        CeilingType::CrushAndRaise => {
                            c.speed = CEILSPEED;
                            c.direction = 1;
                        }
                        CeilingType::FastCrushAndRaise => c.direction = 1,
                        CeilingType::LowerAndCrush | CeilingType::LowerToFloor => {
                            level.sectors[c.sector].has_special_data = false;
                            c.active = false;
                        }
                        _ => {}
                    }
                } else if res == PlaneResult::Crushed
                    && matches!(
                        c.ceiling_type,
                        CeilingType::SilentCrushAndRaise
                            | CeilingType::CrushAndRaise
                            | CeilingType::LowerAndCrush
                    )
                {
                    c.speed = Fixed(CEILSPEED.0 / 8);
                }
            }
            _ => {}
        }

    level.ceilings[i] = c;
}

/// Vanilla `T_MoveCeiling` (`p_ceilng.c`).
pub fn tick_ceilings(level: &mut Level, body: &mut PlayerBody, rng: &mut DoomRng) {
    for i in 0..level.ceilings.len() {
        tick_single_ceiling(level, body, i, rng);
    }
}

/// Vanilla `EV_Teleport` (`p_telept.c`) for player or monster.
pub fn ev_teleport_actor(
    level: &mut Level,
    body: &mut PlayerBody,
    actor: crate::things::TargetRef,
    line_idx: usize,
    side: usize,
    rng: &mut DoomRng,
) -> bool {
    use crate::things::{TargetRef, MF_MISSILE};

    // Don't teleport missiles.
    if let TargetRef::Mobj(idx) = actor {
        if (level.things[idx].flags & MF_MISSILE) != 0 {
            return false;
        }
    }

    // Don't teleport if hit back of line, so you can get out of teleporter.
    if side == 1 {
        return false;
    }

    let tag = level.lines[line_idx].tag;
    // Vanilla `EV_Teleport` (`p_telept.c:75-97`): outer loop iterates sectors in index order
    // matching `tag`, inner loop picks the first `MT_TELEPORTMAN` in that sector.
    let mut dest = None;
    for sec_idx in level.find_sectors_by_tag(tag) {
        if let Some(d) = level
            .teleport_dests
            .iter()
            .copied()
            .find(|d| d.sector == sec_idx)
        {
            dest = Some(d);
            break;
        }
    }

    let Some(d) = dest else {
        return false;
    };

    let (old_x, old_y, old_z) = match actor {
        TargetRef::Player(pi) => (crate::player::pbody(level, body, pi).x, crate::player::pbody(level, body, pi).y, crate::player::pbody(level, body, pi).z),
        TargetRef::Mobj(idx) => {
            let mo = &level.things[idx];
            (mo.x, mo.y, mo.z)
        }
    };

    if !crate::collision::teleport_move(level, body, actor, d.x, d.y, rng) {
        return false;
    }

    // Vanilla `EV_Teleport` (`doom_og/p_telept.c:106`) sets `thing->z = thing->floorz`.
    // Final Doom's original executable (`exe_final`, cl4) omits that assignment and
    // preserves the pre-teleport `z` (`chocolate-doom/p_telept.c:99-105`; DSDA
    // `compat_level == finaldoom_compatibility`, `prboom2/src/p_telept.c:277`). The
    // later `final2` release fixed it. Gate on `TELEPORTER_BUG_UNFIXED`.
    let teleporter_bug = level.compat.contains(CompatFlags::TELEPORTER_BUG_UNFIXED);
    let new_z = match actor {
        TargetRef::Player(_) => {
            if !teleporter_bug {
                body.z = body.floorz;
            }
            body.angle = d.angle;
            body.momx = Fixed::ZERO;
            body.momy = Fixed::ZERO;
            body.momz = Fixed::ZERO;
            body.reactiontime = 18;
            body.z
        }
        TargetRef::Mobj(idx) => {
            let mo = &mut level.things[idx];
            if !teleporter_bug {
                mo.z = mo.floorz;
            }
            mo.angle = d.angle;
            mo.momx = Fixed::ZERO;
            mo.momy = Fixed::ZERO;
            mo.momz = Fixed::ZERO;
            mo.z
        }
    };

    // Vanilla `EV_Teleport` (`p_telept.c:111-118`) spawns 2 `MT_TFOG` mobjs:
    // source `(oldx, oldy, oldz)` and destination 20 map units ahead along `d.angle`,
    // emitting `sfx_telept` at both locations. Each calls `P_SpawnMobj` (`P_Random()`).
    let old_fog_origin = level.alloc_synthetic_origin_id();
    level.teleport_fogs.push(crate::weapons::TeleportFog {
        x: old_x,
        y: old_y,
        z: old_z,
        step: 0,
        tics: 6,
        active: true,
        origin_id: old_fog_origin,
    });
    let _ = rng.p_random();
    level.emit_sound(
        crate::sound::SfxId::Telept,
        crate::sound::SoundOrigin::World {
            x: old_x.0,
            y: old_y.0,
            id: old_fog_origin,
        },
    );
    let dest_x = Fixed(d.x.0.wrapping_add(20 * crate::tables::fine_cosine(d.angle).0));
    let dest_y = Fixed(d.y.0.wrapping_add(20 * crate::tables::fine_sine(d.angle).0));
    // The teleported actor keeps its stale z on cl4 (`TELEPORTER_BUG_UNFIXED`),
    // but the destination fog is purely visual; spawning it at the stale source
    // height leaves it floating at the old floor level and it quickly drops out
    // of view as the player settles/falls to the destination floor. Place the
    // destination fog at the destination sector floor (same as vanilla when
    // thing->z is set to thing->floorz).
    let dest_fog_z = if teleporter_bug {
        level
            .sectors
            .get(d.sector)
            .map(|s| s.floor_height)
            .unwrap_or(new_z)
    } else {
        new_z
    };
    let dest_fog_origin = level.alloc_synthetic_origin_id();
    level.teleport_fogs.push(crate::weapons::TeleportFog {
        x: dest_x,
        y: dest_y,
        z: dest_fog_z,
        step: 0,
        tics: 6,
        active: true,
        origin_id: dest_fog_origin,
    });
    let _ = rng.p_random();
    level.emit_sound(
        crate::sound::SfxId::Telept,
        crate::sound::SoundOrigin::World {
            x: dest_x.0,
            y: dest_y.0,
            id: dest_fog_origin,
        },
    );
    true
}

/// Vanilla `EV_Teleport` (`p_telept.c`) for the player.
pub fn ev_teleport(
    level: &mut Level,
    body: &mut PlayerBody,
    line_idx: usize,
    side: usize,
    rng: &mut DoomRng,
) -> bool {
    ev_teleport_actor(level, body, crate::things::TargetRef::Player(body.player_index), line_idx, side, rng)
}

/// Vanilla `P_CrossSpecialLine` (`p_spec.c:491-536`) for non-player mobjs.
/// Returns `true` if `P_TeleportMove` was invoked (which resets global `numspechit = 0`).
pub fn cross_special_line_mobj(
    level: &mut Level,
    body: &mut PlayerBody,
    mobj_idx: usize,
    line_idx: usize,
    old_side: usize,
    rng: &mut DoomRng,
) -> bool {
    use crate::info::MobjType;
    use crate::things::TargetRef;

    // Vanilla `P_CrossSpecialLine` (`doom_og/p_spec.c:503`) only skips the
    // player line triggers when `!thing->player`. A voodoo doll is an
    // `MT_PLAYER` whose `player` pointer still points at its owner, so it
    // takes the full player path (e.g. walkover special 2 opens doors).
    if level.things[mobj_idx].is_voodoo_doll {
        return cross_special_line_impl(level, body, Some(mobj_idx), line_idx, old_side, rng);
    }

    match level.things[mobj_idx].mobj_type {
        MobjType::MT_ROCKET
        | MobjType::MT_PLASMA
        | MobjType::MT_BFG
        | MobjType::MT_TROOPSHOT
        | MobjType::MT_HEADSHOT
        | MobjType::MT_BRUISERSHOT => return false,
        _ => {}
    }

    let special = level.lines[line_idx].special;
    match special {
        4 => {
            ev_do_door(level, line_idx, DoorType::Normal);
            level.lines[line_idx].special = 0;
        }
        10 => {
            ev_do_plat(level, line_idx, PlatType::DownWaitUpStay, 0);
            level.lines[line_idx].special = 0;
        }
        39 => {
            let ok = ev_teleport_actor(level, body, TargetRef::Mobj(mobj_idx), line_idx, old_side, rng);
            level.lines[line_idx].special = 0;
            return ok;
        }
        88 => {
            ev_do_plat(level, line_idx, PlatType::DownWaitUpStay, 0);
        }
        97 => {
            return ev_teleport_actor(level, body, TargetRef::Mobj(mobj_idx), line_idx, old_side, rng);
        }
        125 => {
            let ok = ev_teleport_actor(level, body, TargetRef::Mobj(mobj_idx), line_idx, old_side, rng);
            level.lines[line_idx].special = 0;
            return ok;
        }
        126 => {
            return ev_teleport_actor(level, body, TargetRef::Mobj(mobj_idx), line_idx, old_side, rng);
        }
        _ => {}
    }
    false
}

/// Vanilla `P_CrossSpecialLine` (`p_spec.c`): walkover linedef triggers.
pub fn cross_special_line(
    level: &mut Level,
    body: &mut PlayerBody,
    line_idx: usize,
    old_side: usize,
    rng: &mut DoomRng,
) -> bool {
    cross_special_line_impl(level, body, None, line_idx, old_side, rng)
}

/// Shared player `P_CrossSpecialLine` path for the live player body
/// (`actor_mobj == None`) or a player-owned voodoo-doll mobj (`Some(idx)`).
fn cross_special_line_impl(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_mobj: Option<usize>,
    line_idx: usize,
    old_side: usize,
    rng: &mut DoomRng,
) -> bool {
    let special = level.lines[line_idx].special;
    match special {
        // One-shot walkover triggers
        2 => {
            ev_do_door(level, line_idx, DoorType::Open);
            level.lines[line_idx].special = 0;
        }
        3 => {
            ev_do_door(level, line_idx, DoorType::Close);
            level.lines[line_idx].special = 0;
        }
        4 => {
            ev_do_door(level, line_idx, DoorType::Normal);
            level.lines[line_idx].special = 0;
        }
        5 => {
            ev_do_floor(level, line_idx, FloorType::RaiseFloor);
            level.lines[line_idx].special = 0;
        }
        8 => {
            ev_build_stairs(level, line_idx, StairType::Build8);
            level.lines[line_idx].special = 0;
        }
        12 => {
            ev_light_turn_on(level, line_idx, 0);
            level.lines[line_idx].special = 0;
        }
        13 => {
            ev_light_turn_on(level, line_idx, 255);
            level.lines[line_idx].special = 0;
        }
        17 => {
            ev_start_light_strobing(level, line_idx, rng);
            level.lines[line_idx].special = 0;
        }
        35 => {
            ev_light_turn_on(level, line_idx, 35);
            level.lines[line_idx].special = 0;
        }
        79 => {
            ev_light_turn_on(level, line_idx, 35);
        }
        80 => {
            ev_light_turn_on(level, line_idx, 0);
        }
        81 => {
            ev_light_turn_on(level, line_idx, 255);
        }
        104 => {
            ev_turn_tag_lights_off(level, line_idx);
            level.lines[line_idx].special = 0;
        }
        100 => {
            ev_build_stairs(level, line_idx, StairType::Turbo16);
            level.lines[line_idx].special = 0;
        }
        6 => {
            ev_do_ceiling(level, line_idx, CeilingType::FastCrushAndRaise);
            level.lines[line_idx].special = 0;
        }
        10 => {
            ev_do_plat(level, line_idx, PlatType::DownWaitUpStay, 0);
            level.lines[line_idx].special = 0;
        }
        16 => {
            ev_do_door(level, line_idx, DoorType::Close30ThenOpen);
            level.lines[line_idx].special = 0;
        }
        19 => {
            ev_do_floor(level, line_idx, FloorType::LowerFloor);
            level.lines[line_idx].special = 0;
        }
        22 => {
            ev_do_plat(level, line_idx, PlatType::RaiseToNearestAndChange, 0);
            level.lines[line_idx].special = 0;
        }
        25 => {
            ev_do_ceiling(level, line_idx, CeilingType::CrushAndRaise);
            level.lines[line_idx].special = 0;
        }
        30 => {
            ev_do_floor(level, line_idx, FloorType::RaiseToTexture);
            level.lines[line_idx].special = 0;
        }
        36 => {
            ev_do_floor(level, line_idx, FloorType::TurboLower);
            level.lines[line_idx].special = 0;
        }
        37 => {
            ev_do_floor(level, line_idx, FloorType::LowerAndChange);
            level.lines[line_idx].special = 0;
        }
        38 => {
            ev_do_floor(level, line_idx, FloorType::LowerFloorToLowest);
            level.lines[line_idx].special = 0;
        }
        39 => {
            let ok = match actor_mobj {
                Some(idx) => ev_teleport_actor(
                    level,
                    body,
                    crate::things::TargetRef::Mobj(idx),
                    line_idx,
                    old_side,
                    rng,
                ),
                None => ev_teleport(level, body, line_idx, old_side, rng),
            };
            if ok {
                level.lines[line_idx].special = 0;
                return true;
            }
            level.lines[line_idx].special = 0;
        }
        40 => {
            ev_do_ceiling(level, line_idx, CeilingType::RaiseToHighest);
            ev_do_floor(level, line_idx, FloorType::LowerFloorToLowest);
            level.lines[line_idx].special = 0;
        }
        44 => {
            ev_do_ceiling(level, line_idx, CeilingType::LowerAndCrush);
            level.lines[line_idx].special = 0;
        }
        52 => level.exit_requested = Some(ExitKind::Normal),
        53 => {
            ev_do_plat_with_rng(level, line_idx, PlatType::PerpetualRaise, 0, Some(rng));
            level.lines[line_idx].special = 0;
        }
        54 => {
            ev_stop_plat(level, line_idx);
            level.lines[line_idx].special = 0;
        }
        56 => {
            ev_do_floor(level, line_idx, FloorType::RaiseFloorCrush);
            level.lines[line_idx].special = 0;
        }
        57 => {
            ev_ceiling_crush_stop(level, line_idx);
            level.lines[line_idx].special = 0;
        }
        58 => {
            ev_do_floor(level, line_idx, FloorType::RaiseFloor24);
            level.lines[line_idx].special = 0;
        }
        59 => {
            ev_do_floor(level, line_idx, FloorType::RaiseFloor24AndChange);
            level.lines[line_idx].special = 0;
        }
        108 => {
            ev_do_door(level, line_idx, DoorType::BlazeRaise);
            level.lines[line_idx].special = 0;
        }
        109 => {
            ev_do_door(level, line_idx, DoorType::BlazeOpen);
            level.lines[line_idx].special = 0;
        }
        110 => {
            ev_do_door(level, line_idx, DoorType::BlazeClose);
            level.lines[line_idx].special = 0;
        }
        119 => {
            ev_do_floor(level, line_idx, FloorType::RaiseFloorToNearest);
            level.lines[line_idx].special = 0;
        }
        121 => {
            ev_do_plat(level, line_idx, PlatType::BlazeDWUS, 0);
            level.lines[line_idx].special = 0;
        }
        124 => level.exit_requested = Some(ExitKind::Secret),
        130 => {
            ev_do_floor(level, line_idx, FloorType::RaiseFloorTurbo);
            level.lines[line_idx].special = 0;
        }
        141 => {
            ev_do_ceiling(level, line_idx, CeilingType::SilentCrushAndRaise);
            level.lines[line_idx].special = 0;
        }

        // Repeatable walkover triggers
        72 => {
            ev_do_ceiling(level, line_idx, CeilingType::LowerAndCrush);
        }
        73 => {
            ev_do_ceiling(level, line_idx, CeilingType::CrushAndRaise);
        }
        74 => {
            ev_ceiling_crush_stop(level, line_idx);
        }
        75 => {
            ev_do_door(level, line_idx, DoorType::Close);
        }
        76 => {
            ev_do_door(level, line_idx, DoorType::Close30ThenOpen);
        }
        77 => {
            ev_do_ceiling(level, line_idx, CeilingType::FastCrushAndRaise);
        }
        82 => {
            ev_do_floor(level, line_idx, FloorType::LowerFloorToLowest);
        }
        83 => {
            ev_do_floor(level, line_idx, FloorType::LowerFloor);
        }
        84 => {
            ev_do_floor(level, line_idx, FloorType::LowerAndChange);
        }
        86 => {
            ev_do_door(level, line_idx, DoorType::Open);
        }
        87 => {
            ev_do_plat_with_rng(level, line_idx, PlatType::PerpetualRaise, 0, Some(rng));
        }
        88 => {
            ev_do_plat(level, line_idx, PlatType::DownWaitUpStay, 0);
        }
        89 => ev_stop_plat(level, line_idx),
        90 => {
            ev_do_door(level, line_idx, DoorType::Normal);
        }
        91 => {
            ev_do_floor(level, line_idx, FloorType::RaiseFloor);
        }
        92 => {
            ev_do_floor(level, line_idx, FloorType::RaiseFloor24);
        }
        93 => {
            ev_do_floor(level, line_idx, FloorType::RaiseFloor24AndChange);
        }
        94 => {
            ev_do_floor(level, line_idx, FloorType::RaiseFloorCrush);
        }
        95 => {
            ev_do_plat(level, line_idx, PlatType::RaiseToNearestAndChange, 0);
        }
        96 => {
            ev_do_floor(level, line_idx, FloorType::RaiseToTexture);
        }
        97 => {
            let ok = match actor_mobj {
                Some(idx) => ev_teleport_actor(
                    level,
                    body,
                    crate::things::TargetRef::Mobj(idx),
                    line_idx,
                    old_side,
                    rng,
                ),
                None => ev_teleport(level, body, line_idx, old_side, rng),
            };
            if ok {
                return true;
            }
        }
        98 => {
            ev_do_floor(level, line_idx, FloorType::TurboLower);
        }
        105 => {
            ev_do_door(level, line_idx, DoorType::BlazeRaise);
        }
        106 => {
            ev_do_door(level, line_idx, DoorType::BlazeOpen);
        }
        107 => {
            ev_do_door(level, line_idx, DoorType::BlazeClose);
        }
        120 => {
            ev_do_plat(level, line_idx, PlatType::BlazeDWUS, 0);
        }
        128 => {
            ev_do_floor(level, line_idx, FloorType::RaiseFloorToNearest);
        }
        129 => {
            ev_do_floor(level, line_idx, FloorType::RaiseFloorTurbo);
        }
        _ => {}
    }
    false
}

/// Vanilla `P_ShootSpecialLine` (`p_spec.c`): gun/fist-activated linedef triggers.
pub fn shoot_special_line(level: &mut Level, line_idx: usize, is_player: bool) {
    let special = level.lines[line_idx].special;
    if !is_player && special != 46 {
        return;
    }
    match special {
        24 => {
            // G1 Raise Floor
            ev_do_floor(level, line_idx, FloorType::RaiseFloor);
            change_switch_texture(level, line_idx, false);
        }
        46 => {
            // GR Open Door
            ev_do_door(level, line_idx, DoorType::Open);
            change_switch_texture(level, line_idx, true);
        }
        47 => {
            // G1 Raise Floor to Nearest and Change
            ev_do_plat(level, line_idx, PlatType::RaiseToNearestAndChange, 0);
            change_switch_texture(level, line_idx, false);
        }
        _ => {}
    }
}

/// Advance all active sector thinkers by one tic.
pub fn tick_sector_thinkers(level: &mut Level, body: &mut PlayerBody, rng: &mut DoomRng) {
    tick_doors(level, body, rng);
    tick_floors(level, body, rng);
    tick_plats(level, body, rng);
    tick_ceilings(level, body, rng);
    tick_buttons(level);
}