use doom_wad::map::ML_TWOSIDED;

use crate::boom::PrClass;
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
/// Boom `ELEVATORSPEED` (`P_SPEC.H:40`): `FRACUNIT*4`.
pub const ELEVATORSPEED: Fixed = Fixed(4 * FRACUNIT);

#[inline]
fn set_ceiling_pic(level: &mut Level, sec_idx: usize, pic: [u8; 8]) {
    let sec = &mut level.sectors[sec_idx];
    sec.ceiling_pic = pic;
    sec.ceiling_is_sky = crate::level::is_sky_flat(&pic);
}

#[inline]
fn boom_sector_blocked(level: &Level, class: crate::boom::SectorClass, sec: usize) -> bool {
    if level.compat.contains(CompatFlags::BOOM_SPECIALS) {
        crate::boom::sector_active(level, class, sec)
    } else {
        level.sectors[sec].has_special_data
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloorType {
    LowerFloor,
    LowerFloorToLowest,
    TurboLower,
    RaiseFloor,
    RaiseFloorToNearest,
    RaiseFloor24,
    RaiseFloor32Turbo,
    RaiseFloor512,
    RaiseFloorCrush,
    RaiseFloorTurbo,
    RaiseFloor24AndChange,
    RaiseToTexture,
    LowerFloor24,
    LowerFloor32Turbo,
    LowerFloorToNearest,
    LowerAndChange,
    DonutRaise,
    // Boom generalized floor movers (`floor_e` in `P_SPEC.H`).
    GenFloor,
    GenFloorChg,
    GenFloorChg0,
    GenFloorChgT,
    GenBuildStair,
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
    /// Boom floormove_t.oldspecial transferred on completion (lowerAndChange
    /// and generalized type-changing floors); legacy saves leave this zero.
    pub new_oldspecial: i16,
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
    /// Boom instant floor/ceiling toggle (`toggleUpDn`, `P_PLATS.C`).
    ToggleUpDn,
    GenLift,
    GenPerpetual,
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
    /// Boom extended ceiling movers (`lowerToLowest`/`lowerToMaxFloor`).
    LowerToLowest,
    LowerToMaxFloor,
    // Boom generalized ceiling movers/crushers (`ceiling_e` in `P_SPEC.H`).
    GenCeiling,
    GenCeilingChg,
    GenCeilingChg0,
    GenCeilingChgT,
    GenCrusher,
    GenSilentCrusher,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CeilingThinker {
    pub sector: usize,
    pub ceiling_type: CeilingType,
    pub bottom_height: Fixed,
    pub top_height: Fixed,
    pub speed: Fixed,
    /// Boom `ceiling_t.oldspeed` used to restore generalized crusher speed.
    pub old_speed: Fixed,
    pub crush: bool,
    pub direction: i32,
    pub old_direction: i32,
    /// Boom generalized ceiling type/texture transfer state; zero/empty for
    /// legacy ceiling types and legacy saves.
    pub new_special: i16,
    pub new_oldspecial: i16,
    pub texture: [u8; 8],
    pub tag: i16,
    pub active: bool,
}

/// Boom `EV_DoChange` mode (`change_e` in `P_SPEC.H`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeType {
    TrigChangeOnly,
    NumChangeOnly,
}

/// Boom `EV_DoElevator` action (`elevator_e` in `P_SPEC.H`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElevatorType {
    ElevateDown,
    ElevateUp,
    ElevateCurrent,
}

/// Boom `elevator_t` (`P_SPEC.H`): synchronized floor/ceiling mover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ElevatorThinker {
    pub sector: usize,
    pub direction: i32,
    pub speed: Fixed,
    pub floor_dest: Fixed,
    pub ceiling_dest: Fixed,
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
        if boom_sector_blocked(level, crate::boom::SectorClass::Floor, sec_idx) {
            continue;
        }
        triggered = true;
        level.sectors[sec_idx].has_special_data = true;

        let sec_floor = level.sectors[sec_idx].floor_height;
        let sec_ceil = level.sectors[sec_idx].ceiling_height;
        let mut crush = CrushMode::None;
        let mut new_special = 0i16;
        let mut new_oldspecial = 0i16;
        let mut texture = [0u8; 8];
        let boom_specials = level.compat.contains(CompatFlags::BOOM_SPECIALS);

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
                if boom_specials {
                    new_oldspecial = level.sectors[sec_idx].oldspecial;
                }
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
                                if boom_specials {
                                    new_oldspecial = level.sectors[os].oldspecial;
                                }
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
            FloorType::RaiseFloor32Turbo => {
                (1, Fixed(FLOORSPEED.0 * 4), Fixed(sec_floor.0 + 32 * FRACUNIT))
            }
            FloorType::LowerFloor24 => (-1, FLOORSPEED, Fixed(sec_floor.0 + 24 * FRACUNIT)),
            FloorType::LowerFloor32Turbo => {
                (-1, Fixed(FLOORSPEED.0 * 4), Fixed(sec_floor.0 + 32 * FRACUNIT))
            }
            FloorType::LowerFloorToNearest => (
                -1,
                FLOORSPEED,
                level.find_next_lowest_floor(sec_idx, sec_floor),
            ),
            FloorType::RaiseFloor24AndChange => {
                if let Some(front_sec) = line_idx.and_then(|li| level.lines[li].front_sector) {
                    level.sectors[sec_idx].floor_pic = level.sectors[front_sec].floor_pic;
                    level.sectors[sec_idx].special = level.sectors[front_sec].special;
                    if level.compat.contains(CompatFlags::BOOM_SPECIALS) {
                        level.sectors[sec_idx].oldspecial = level.sectors[front_sec].oldspecial;
                    }
                }
                (1, FLOORSPEED, Fixed(sec_floor.0 + 24 * FRACUNIT))
            }
            FloorType::RaiseFloor512 => (1, FLOORSPEED, Fixed(sec_floor.0 + 512 * FRACUNIT)),
            FloorType::RaiseToTexture => {
                // Vanilla `raiseToTexture` (`p_floor.c:372-401`): includes untextured (`-`)
                // lower sides as texture `0` (`AASHITTY`/`AASTINKY`) due to `bottomtexture >= 0`.
                // Boom's non-compatibility model skips texture `0`, starts from 32000 and
                // clamps the destination (`P_FLOOR.C:555-593`).
                let mut minsize = if boom_specials {
                    32000 * FRACUNIT
                } else {
                    i32::MAX
                };
                let num_lines = level.sectors[sec_idx].lines.len();
                for i in 0..num_lines {
                    let li = level.sectors[sec_idx].lines[i];
                    let ld = level.lines[li];
                    if (ld.flags & ML_TWOSIDED) != 0 {
                        for raw in [&ld.front_bot_tex, &ld.back_bot_tex] {
                            if boom_specials && (raw[0] == 0 || raw[0] == b'-') {
                                continue;
                            }
                            let h = level.texture_height(raw).0;
                            if h < minsize {
                                minsize = h;
                            }
                        }
                    }
                }
                if boom_specials {
                    let mut dest = (sec_floor.0 >> 16).wrapping_add(minsize >> 16);
                    if dest > 32000 {
                        dest = 32000;
                    }
                    (1, FLOORSPEED, Fixed(dest.wrapping_shl(16)))
                } else {
                    (1, FLOORSPEED, Fixed(sec_floor.0.wrapping_add(minsize)))
                }
            }
            FloorType::DonutRaise => (1, Fixed(FLOORSPEED.0 / 2), sec_floor),
            // Generalized floor variants are spawned by `boom::ev_do_gen_floor`.
            FloorType::GenFloor
            | FloorType::GenFloorChg
            | FloorType::GenFloorChg0
            | FloorType::GenFloorChgT
            | FloorType::GenBuildStair => {
                unreachable!("generalized floor types must use boom::ev_do_gen_floor")
            }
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
            new_oldspecial,
            texture,
            active: true,
        });
        level.thinker_order.push(crate::level::ThinkerRef::Floor(idx));
    }

    triggered
}

/// Boom `EV_DoChange` (`P_FLOOR.C:637`): change floor texture and sector type
/// without moving any plane. Returns true when at least one tagged sector exists
/// (matching `rtn = 1` before the numeric-model lookup).
pub fn ev_do_change(level: &mut Level, line_idx: usize, change_type: ChangeType) -> bool {
    let tag = level.lines[line_idx].tag;
    let front = level.lines[line_idx].front_sector;
    let matching = level.find_sectors_by_tag(tag);
    let mut rtn = false;
    for sec_idx in matching {
        rtn = true;
        match change_type {
            ChangeType::TrigChangeOnly => {
                if let Some(front_sec) = front {
                    let (pic, special, oldspecial) = {
                        let fs = &level.sectors[front_sec];
                        (fs.floor_pic, fs.special, fs.oldspecial)
                    };
                    let sec = &mut level.sectors[sec_idx];
                    sec.floor_pic = pic;
                    sec.special = special;
                    sec.oldspecial = oldspecial;
                }
            }
            ChangeType::NumChangeOnly => {
                let height = level.sectors[sec_idx].floor_height;
                if let Some(model) = level.find_model_floor_sector(height, sec_idx) {
                    let (pic, special, oldspecial) = {
                        let ms = &level.sectors[model];
                        (ms.floor_pic, ms.special, ms.oldspecial)
                    };
                    let sec = &mut level.sectors[sec_idx];
                    sec.floor_pic = pic;
                    sec.special = special;
                    sec.oldspecial = oldspecial;
                }
            }
        }
    }
    rtn
}

/// Boom `EV_DoElevator` (`P_FLOOR.C:914`): parallel floor/ceiling mover.
pub fn ev_do_elevator(level: &mut Level, line_idx: usize, elev_type: ElevatorType) -> bool {
    let line = level.lines[line_idx];
    let tag = line.tag;
    let matching = level.find_sectors_by_tag(tag);
    let mut triggered = false;

    for sec_idx in matching {
        if boom_sector_blocked(level, crate::boom::SectorClass::Floor, sec_idx)
            || boom_sector_blocked(level, crate::boom::SectorClass::Ceiling, sec_idx)
        {
            continue;
        }
        triggered = true;
        let sec_floor = level.sectors[sec_idx].floor_height;
        let sec_ceil = level.sectors[sec_idx].ceiling_height;
        let ceildiff = Fixed(sec_ceil.0.wrapping_sub(sec_floor.0));
        let (direction, floor_dest) = match elev_type {
            ElevatorType::ElevateDown => (
                -1,
                level.find_next_lowest_floor(sec_idx, sec_floor),
            ),
            ElevatorType::ElevateUp => (
                1,
                level.find_next_highest_floor(sec_idx, sec_floor),
            ),
            ElevatorType::ElevateCurrent => {
                let dest = line
                    .front_sector
                    .map(|s| level.sectors[s].floor_height)
                    .unwrap_or(sec_floor);
                (if dest > sec_floor { 1 } else { -1 }, dest)
            }
        };
        let ceiling_dest = Fixed(floor_dest.0.wrapping_add(ceildiff.0));

        level.sectors[sec_idx].has_special_data = true;
        let idx = level.elevators.len();
        level.elevators.push(ElevatorThinker {
            sector: sec_idx,
            direction,
            speed: ELEVATORSPEED,
            floor_dest,
            ceiling_dest,
            active: true,
        });
        level.thinker_order.push(crate::level::ThinkerRef::Elevator(idx));
    }
    triggered
}

/// Boom `T_MoveElevator` (`P_FLOOR.C:337`): advance one elevator thinker.
pub fn tick_single_elevator(level: &mut Level, body: &mut PlayerBody, i: usize, rng: &mut DoomRng) {
    if i >= level.elevators.len() || !level.elevators[i].active {
        return;
    }
    let mut e = level.elevators[i];
    let res;
    if e.direction < 0 {
        // Moving down: ceiling first, then floor if the ceiling was not blocked.
        res = move_plane(
            level,
            body,
            e.sector,
            e.speed,
            e.ceiling_dest,
            CrushMode::None,
            1,
            e.direction,
            rng,
        );
        if res == PlaneResult::Ok || res == PlaneResult::PastDest {
            move_plane(
                level,
                body,
                e.sector,
                e.speed,
                e.floor_dest,
                CrushMode::None,
                0,
                e.direction,
                rng,
            );
        }
    } else {
        // Moving up: floor first, then ceiling if the floor was not blocked.
        res = move_plane(
            level,
            body,
            e.sector,
            e.speed,
            e.floor_dest,
            CrushMode::None,
            0,
            e.direction,
            rng,
        );
        if res == PlaneResult::Ok || res == PlaneResult::PastDest {
            move_plane(
                level,
                body,
                e.sector,
                e.speed,
                e.ceiling_dest,
                CrushMode::None,
                1,
                e.direction,
                rng,
            );
        }
    }

    if (level.level_time & 7) == 0 {
        let origin = level.sector_sound_origin(e.sector);
        level.emit_sound(crate::sound::SfxId::Stnmov, origin);
    }

    if res == PlaneResult::PastDest {
        level.sectors[e.sector].has_special_data = false;
        e.active = false;
        let origin = level.sector_sound_origin(e.sector);
        level.emit_sound(crate::sound::SfxId::Pstop, origin);
    }
    level.elevators[i] = e;
}

/// Boom generalized stair-build lock release (`P_FLOOR.C:300-326`): once one
/// step finishes, promote its lock and clear the whole chain only when every
/// step in the chain has finished.
fn release_generalized_stair_lock(level: &mut Level, start: usize) {
    if start >= level.sectors.len() || level.sectors[start].stairlock != -2 {
        return;
    }
    level.sectors[start].stairlock = -1;
    let mut sec = start;

    // Search backward for an unfinished step.
    loop {
        let prev = level.sectors[sec].prev_sec;
        if prev < 0 {
            break;
        }
        let pi = prev as usize;
        if pi >= level.sectors.len()
            || level.sectors[pi].stairlock == -2
            || pi == sec
        {
            break;
        }
        sec = pi;
    }
    if level.sectors[sec].prev_sec != -1 {
        return;
    }

    // All previous steps are done; search forward for an unfinished step.
    sec = start;
    loop {
        let next = level.sectors[sec].next_sec;
        if next < 0 {
            break;
        }
        let ni = next as usize;
        if ni >= level.sectors.len()
            || level.sectors[ni].stairlock == -2
            || ni == sec
        {
            break;
        }
        sec = ni;
    }
    if level.sectors[sec].next_sec != -1 {
        return;
    }

    // All steps are done: clear the chain locks (including the head).
    loop {
        let prev = level.sectors[sec].prev_sec;
        level.sectors[sec].stairlock = 0;
        if prev < 0 {
            break;
        }
        let pi = prev as usize;
        if pi >= level.sectors.len() || pi == sec {
            break;
        }
        sec = pi;
    }
}

/// Vanilla `T_MoveFloor` (`p_floor.c`): advance a single floor thinker by one tic.
pub fn tick_single_floor(level: &mut Level, body: &mut PlayerBody, i: usize, rng: &mut DoomRng) {
    if i >= level.floors.len() || !level.floors[i].active {
        return;
    }
    let boom = level.compat.contains(CompatFlags::BOOM_SPECIALS);
    let mut f = level.floors[i];
    let res = move_plane(level, body, f.sector, f.speed, f.dest_height, f.crush, 0, f.direction, rng);
    if (level.level_time & 7) == 0 {
        let origin = level.sector_sound_origin(f.sector);
        level.emit_sound(crate::sound::SfxId::Stnmov, origin);
    }
    if res == PlaneResult::PastDest {
        let origin = level.sector_sound_origin(f.sector);
        level.emit_sound(crate::sound::SfxId::Pstop, origin);
        if f.direction == 1 {
            match f.floor_type {
                FloorType::DonutRaise => {
                    level.sectors[f.sector].special = f.new_special;
                    level.sectors[f.sector].floor_pic = f.texture;
                }
                FloorType::GenFloorChgT | FloorType::GenFloorChg0 if boom => {
                    level.sectors[f.sector].special = f.new_special;
                    level.sectors[f.sector].oldspecial = f.new_oldspecial;
                    level.sectors[f.sector].floor_pic = f.texture;
                }
                FloorType::GenFloorChg if boom => {
                    level.sectors[f.sector].floor_pic = f.texture;
                }
                _ => {}
            }
        } else if f.direction == -1 {
            match f.floor_type {
                FloorType::LowerAndChange => {
                    level.sectors[f.sector].special = f.new_special;
                    if boom {
                        level.sectors[f.sector].oldspecial = f.new_oldspecial;
                    }
                    level.sectors[f.sector].floor_pic = f.texture;
                }
                FloorType::GenFloorChgT | FloorType::GenFloorChg0 if boom => {
                    level.sectors[f.sector].special = f.new_special;
                    level.sectors[f.sector].oldspecial = f.new_oldspecial;
                    level.sectors[f.sector].floor_pic = f.texture;
                }
                FloorType::GenFloorChg if boom => {
                    level.sectors[f.sector].floor_pic = f.texture;
                }
                _ => {}
            }
        }
        level.sectors[f.sector].has_special_data = false;
        f.active = false;
        if boom {
            release_generalized_stair_lock(level, f.sector);
        }
    }
    level.floors[i] = f;
}

/// Vanilla `T_MoveFloor` (`p_floor.c`).
pub fn tick_floors(level: &mut Level, body: &mut PlayerBody, rng: &mut DoomRng) {
    for i in 0..level.floors.len() {
        tick_single_floor(level, body, i, rng);
    }
}

/// Boom `T_MoveElevator` thinkers.
pub fn tick_elevators(level: &mut Level, body: &mut PlayerBody, rng: &mut DoomRng) {
    for i in 0..level.elevators.len() {
        tick_single_elevator(level, body, i, rng);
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
    let boom = level.compat.contains(CompatFlags::BOOM_SPECIALS);
    let crush = if boom {
        match stair_type {
            StairType::Build8 => CrushMode::None,
            StairType::Turbo16 => CrushMode::True,
        }
    } else {
        CrushMode::Uninitialized
    };

    for start_sec in matching {
        if boom_sector_blocked(level, crate::boom::SectorClass::Floor, start_sec) {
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
        // `T_MovePlane`'s blocked-plane test. Boom cl9 initializes it explicitly
        // (`boom202/P_FLOOR.C:739-746`).
        let idx = level.floors.len();
        level.floors.push(FloorThinker {
            sector: sec_idx,
            floor_type: FloorType::RaiseFloor,
            direction: 1,
            speed,
            dest_height: height,
            crush,
            new_special: 0,
            new_oldspecial: 0,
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
                // Vanilla increments `height` before checking `specialdata`;
                // Boom cl9 increments after the active check
                // (`boom202/P_FLOOR.C:782-790`).
                if !boom {
                    height += stairsize;
                }
                if boom_sector_blocked(level, crate::boom::SectorClass::Floor, next_sec) {
                    continue;
                }
                if boom {
                    height += stairsize;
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
                    crush,
                    new_special: 0,
                    new_oldspecial: 0,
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
        if boom_sector_blocked(level, crate::boom::SectorClass::Floor, s1) {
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
        if level.compat.contains(CompatFlags::BOOM_SPECIALS)
            && boom_sector_blocked(level, crate::boom::SectorClass::Floor, s2)
        {
            continue;
        }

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
                new_oldspecial: 0,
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
                new_oldspecial: 0,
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

    if matches!(plat_type, PlatType::PerpetualRaise | PlatType::ToggleUpDn) {
        for p in &mut level.plats {
            if p.active && p.tag == tag && p.status == PlatStatus::InStasis {
                if p.plat_type == PlatType::ToggleUpDn {
                    p.status = if p.old_status == PlatStatus::Up {
                        PlatStatus::Down
                    } else {
                        PlatStatus::Up
                    };
                } else {
                    p.status = p.old_status;
                }
            }
        }
    }

    let matching = level.find_sectors_by_tag(tag);
    // Boom `toggleUpDn`: `rtn = 1` before the sector scan, even if only
    // in-stasis toggle plats were reactivated.
    let mut triggered = plat_type == PlatType::ToggleUpDn;

    for sec_idx in matching {
        if boom_sector_blocked(level, crate::boom::SectorClass::Floor, sec_idx) {
            continue;
        }
        triggered = true;
        level.sectors[sec_idx].has_special_data = true;

        let sec_floor = level.sectors[sec_idx].floor_height;
        let sec_ceil = level.sectors[sec_idx].ceiling_height;
        let (speed, low, high, wait, status) = match plat_type {
            PlatType::RaiseToNearestAndChange => {
                if let Some(front_sec) = level.lines[line_idx].front_sector {
                    level.sectors[sec_idx].floor_pic = level.sectors[front_sec].floor_pic;
                }
                level.sectors[sec_idx].special = 0;
                if level.compat.contains(CompatFlags::BOOM_SPECIALS) {
                    level.sectors[sec_idx].oldspecial = 0;
                }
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
                    if (level.p_random(r, PrClass::PrPlats) & 1) == 0 {
                        PlatStatus::Up
                    } else {
                        PlatStatus::Down
                    }
                } else {
                    PlatStatus::Up
                };
                (PLATSPEED, l, h, 35 * PLATWAIT, status)
            }
            PlatType::ToggleUpDn => (
                PLATSPEED,
                sec_ceil,
                sec_floor,
                35 * PLATWAIT,
                PlatStatus::Down,
            ),
            // Generalized plats are spawned by `boom::ev_do_gen_lift`.
            PlatType::GenLift | PlatType::GenPerpetual => {
                unreachable!("generalized lift types must use boom::ev_do_gen_lift")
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
            crush: plat_type == PlatType::ToggleUpDn,
            tag,
            active: true,
        });
        level.thinker_order.push(crate::level::ThinkerRef::Plat(idx));
        let sfx = match plat_type {
            PlatType::RaiseAndChange | PlatType::RaiseToNearestAndChange => {
                crate::sound::SfxId::Stnmov
            }
            PlatType::ToggleUpDn => crate::sound::SfxId::None,
            _ => crate::sound::SfxId::Pstart,
        };
        if sfx != crate::sound::SfxId::None {
            let origin = level.sector_sound_origin(sec_idx);
            level.emit_sound(sfx, origin);
        }
    }

    triggered
}

/// Vanilla `EV_StopPlat` (`p_plats.c`). Boom returns true unconditionally;
/// Vanilla callers ignore the value and still clear W1/S1 lines.
pub fn ev_stop_plat(level: &mut Level, line_idx: usize) -> bool {
    let tag = level.lines[line_idx].tag;
    for p in &mut level.plats {
        if p.active && p.tag == tag && p.status != PlatStatus::InStasis {
            p.old_status = p.status;
            p.status = PlatStatus::InStasis;
        }
    }
    true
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
                    if p.plat_type == PlatType::ToggleUpDn {
                        // Silent instant toggle: remember stroke endpoint and wait for
                        // the next activation.
                        p.old_status = p.status;
                        p.status = PlatStatus::InStasis;
                    } else {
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
                                | PlatType::GenLift
                        ) {
                            level.sectors[p.sector].has_special_data = false;
                            p.active = false;
                        }
                    }
                }
            }
            PlatStatus::Down => {
                let res = move_plane(level, body, p.sector, p.speed, p.low, CrushMode::None, 0, -1, rng);
                if res == PlaneResult::PastDest {
                    if p.plat_type == PlatType::ToggleUpDn {
                        p.old_status = p.status;
                        p.status = PlatStatus::InStasis;
                    } else {
                        p.count = p.wait;
                        p.status = PlatStatus::Waiting;
                        let origin = level.sector_sound_origin(p.sector);
                        level.emit_sound(crate::sound::SfxId::Pstop, origin);
                        if level.compat.contains(CompatFlags::BOOM_SPECIALS)
                            && matches!(
                                p.plat_type,
                                PlatType::RaiseAndChange | PlatType::RaiseToNearestAndChange
                            )
                        {
                            level.sectors[p.sector].has_special_data = false;
                            p.active = false;
                        }
                    }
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

    let mut triggered = false;
    if matches!(
        ceiling_type,
        CeilingType::FastCrushAndRaise
            | CeilingType::SilentCrushAndRaise
            | CeilingType::CrushAndRaise
    ) {
        for c in &mut level.ceilings {
            if c.active && c.tag == tag && c.direction == 0 {
                c.direction = c.old_direction;
                triggered = true;
            }
        }
    }

    let matching = level.find_sectors_by_tag(tag);

    for sec_idx in matching {
        if boom_sector_blocked(level, crate::boom::SectorClass::Ceiling, sec_idx) {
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
            CeilingType::LowerToLowest => (
                false,
                sec_ceil,
                level.find_lowest_ceiling_surrounding(sec_idx),
                -1,
                CEILSPEED,
            ),
            CeilingType::LowerToMaxFloor => (
                false,
                sec_ceil,
                level.find_highest_floor_surrounding(sec_idx),
                -1,
                CEILSPEED,
            ),
            CeilingType::RaiseToHighest => (
                false,
                level.find_highest_ceiling_surrounding(sec_idx),
                sec_floor,
                1,
                CEILSPEED,
            ),
            // Generalized ceiling variants are spawned by `boom::ev_do_gen_*`.
            CeilingType::GenCeiling
            | CeilingType::GenCeilingChg
            | CeilingType::GenCeilingChg0
            | CeilingType::GenCeilingChgT
            | CeilingType::GenCrusher
            | CeilingType::GenSilentCrusher => {
                unreachable!("generalized ceiling types must use boom handlers")
            }
        };

        let idx = level.ceilings.len();
        level.ceilings.push(CeilingThinker {
            sector: sec_idx,
            ceiling_type,
            bottom_height,
            top_height,
            speed,
            old_speed: speed,
            crush,
            direction,
            old_direction: direction,
            new_special: 0,
            new_oldspecial: 0,
            texture: [0; 8],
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
    let boom = level.compat.contains(CompatFlags::BOOM_SPECIALS);
    let mut c = level.ceilings[i];

        match c.direction {
            1 => {
                let res = move_plane(level, body, c.sector, c.speed, c.top_height, CrushMode::None, 1, 1, rng);
                let silent = matches!(
                    c.ceiling_type,
                    CeilingType::SilentCrushAndRaise
                        | CeilingType::GenSilentCrusher
                );
                if (level.level_time & 7) == 0 && !silent {
                    let origin = level.sector_sound_origin(c.sector);
                    level.emit_sound(crate::sound::SfxId::Stnmov, origin);
                }
                if res == PlaneResult::PastDest {
                    match c.ceiling_type {
                        CeilingType::RaiseToHighest | CeilingType::GenCeiling => {
                            level.sectors[c.sector].has_special_data = false;
                            c.active = false;
                        }
                        CeilingType::GenCeilingChgT
                        | CeilingType::GenCeilingChg0
                            if boom =>
                        {
                            level.sectors[c.sector].special = c.new_special;
                            level.sectors[c.sector].oldspecial = c.new_oldspecial;
                            set_ceiling_pic(level, c.sector, c.texture);
                            level.sectors[c.sector].has_special_data = false;
                            c.active = false;
                        }
                        CeilingType::GenCeilingChg if boom => {
                            set_ceiling_pic(level, c.sector, c.texture);
                            level.sectors[c.sector].has_special_data = false;
                            c.active = false;
                        }
                        CeilingType::SilentCrushAndRaise => {
                            let origin = level.sector_sound_origin(c.sector);
                            level.emit_sound(crate::sound::SfxId::Pstop, origin);
                            c.direction = -1;
                        }
                        CeilingType::GenSilentCrusher
                        | CeilingType::GenCrusher
                        | CeilingType::FastCrushAndRaise
                        | CeilingType::CrushAndRaise => {
                            c.direction = -1;
                        }
                        _ => {}
                    }
                }
            }
            -1 => {
                let res = move_plane(level, body, c.sector, c.speed, c.bottom_height, CrushMode::from_bool(c.crush), 1, -1, rng);
                let silent = matches!(
                    c.ceiling_type,
                    CeilingType::SilentCrushAndRaise
                        | CeilingType::GenSilentCrusher
                );
                if (level.level_time & 7) == 0 && !silent {
                    let origin = level.sector_sound_origin(c.sector);
                    level.emit_sound(crate::sound::SfxId::Stnmov, origin);
                }
                if res == PlaneResult::PastDest {
                    match c.ceiling_type {
                        CeilingType::GenSilentCrusher | CeilingType::GenCrusher if boom => {
                            if c.old_speed.0 < CEILSPEED.0 * 3 {
                                c.speed = c.old_speed;
                            }
                            c.direction = 1;
                        }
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
                        CeilingType::GenCeilingChgT
                        | CeilingType::GenCeilingChg0
                            if boom =>
                        {
                            level.sectors[c.sector].special = c.new_special;
                            level.sectors[c.sector].oldspecial = c.new_oldspecial;
                            set_ceiling_pic(level, c.sector, c.texture);
                            level.sectors[c.sector].has_special_data = false;
                            c.active = false;
                        }
                        CeilingType::GenCeilingChg if boom => {
                            set_ceiling_pic(level, c.sector, c.texture);
                            level.sectors[c.sector].has_special_data = false;
                            c.active = false;
                        }
                        CeilingType::LowerAndCrush
                        | CeilingType::LowerToFloor
                        | CeilingType::LowerToLowest
                        | CeilingType::LowerToMaxFloor
                        | CeilingType::GenCeiling => {
                            level.sectors[c.sector].has_special_data = false;
                            c.active = false;
                        }
                        _ => {}
                    }
                } else if res == PlaneResult::Crushed {
                    match c.ceiling_type {
                        CeilingType::GenCrusher
                        | CeilingType::GenSilentCrusher
                            if boom =>
                        {
                            if c.old_speed.0 < CEILSPEED.0 * 3 {
                                c.speed = Fixed(CEILSPEED.0 / 8);
                            }
                        }
                        CeilingType::SilentCrushAndRaise
                        | CeilingType::CrushAndRaise
                        | CeilingType::LowerAndCrush => {
                            c.speed = Fixed(CEILSPEED.0 / 8);
                        }
                        _ => {}
                    }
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
            body.viewz = body.z + body.viewheight;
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
    // emitting `sfx_telept` at both locations. Each calls `P_SpawnMobj` (`P_Random()`,
    // via `spawn_mobj`) and is a real thinker that can be carried by scrollers,
    // cross special lines, and expire through `S_TFOG..S_TFOG10`.
    let old_fog_idx = crate::mobj::spawn_mobj(
        level,
        old_x,
        old_y,
        old_z,
        crate::info::MobjType::MT_TFOG,
        rng,
    );
    level.emit_mobj_sound(old_fog_idx, crate::sound::SfxId::Telept);
    let dest_x = Fixed(d.x.0.wrapping_add(20 * crate::tables::fine_cosine(d.angle).0));
    let dest_y = Fixed(d.y.0.wrapping_add(20 * crate::tables::fine_sine(d.angle).0));
    let dest_fog_idx = crate::mobj::spawn_mobj(
        level,
        dest_x,
        dest_y,
        new_z,
        crate::info::MobjType::MT_TFOG,
        rng,
    );
    level.emit_mobj_sound(dest_fog_idx, crate::sound::SfxId::Telept);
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

fn boom_cross_teleport(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_mobj: Option<usize>,
    line_idx: usize,
    side: usize,
    rng: &mut DoomRng,
) -> bool {
    match actor_mobj {
        Some(idx) => ev_teleport_actor(
            level,
            body,
            crate::things::TargetRef::Mobj(idx),
            line_idx,
            side,
            rng,
        ),
        None => ev_teleport(level, body, line_idx, side, rng),
    }
}

fn boom_cross_silent_teleport(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_mobj: Option<usize>,
    line_idx: usize,
    side: usize,
    rng: &mut DoomRng,
) -> bool {
    let actor = match actor_mobj {
        Some(idx) => crate::things::TargetRef::Mobj(idx),
        None => crate::things::TargetRef::Player(body.player_index),
    };
    crate::boom::ev_silent_teleport(level, body, actor, line_idx, side, rng)
}

fn boom_cross_silent_line_teleport(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_mobj: Option<usize>,
    line_idx: usize,
    side: usize,
    reverse: bool,
    rng: &mut DoomRng,
) -> bool {
    let actor = match actor_mobj {
        Some(idx) => crate::things::TargetRef::Mobj(idx),
        None => crate::things::TargetRef::Player(body.player_index),
    };
    crate::boom::ev_silent_line_teleport(level, body, actor, line_idx, side, reverse, rng)
}

/// Boom v2.02 `P_CrossSpecialLine` (`P_SPEC.C:1085-1960`) for cl9.
/// `demo_compatibility` is permanently false, so W1 lines clear only when the
/// handler reports success; WR lines never clear. Returns true when a
/// teleport move was attempted successfully (the caller also checks
/// `level.spechit_reset`, which `P_TeleportMove` sets even when blocked).
fn cross_special_line_boom(
    level: &mut Level,
    body: &mut PlayerBody,
    is_player: bool,
    actor_mobj: Option<usize>,
    line_idx: usize,
    side: usize,
    rng: &mut DoomRng,
) -> bool {
    use crate::boom::GEN_CRUSHER_BASE;

    let special = level.lines[line_idx].special;
    if (special as u16) >= GEN_CRUSHER_BASE {
        crate::boom::cross_generalized(level, line_idx, is_player, body, rng);
        return false;
    }
    if !is_player
        && !matches!(
            special,
            4 | 10 | 39 | 88 | 97 | 125 | 126 | 207 | 208 | 243 | 244 | 262..=269
        )
    {
        return false;
    }
    let tag = level.lines[line_idx].tag;
    if !crate::boom::check_tag(level.boom.compatibility, special, tag) {
        return false;
    }

    macro_rules! clear_on {
        ($ok:expr) => {
            if $ok {
                level.lines[line_idx].special = 0;
            }
        };
    }

    let mut teleported = false;
    match special {
        // --- Walk-once (W1) triggers ---
        2 => clear_on!(ev_do_door(level, line_idx, DoorType::Open)),
        3 => clear_on!(ev_do_door(level, line_idx, DoorType::Close)),
        4 => clear_on!(ev_do_door(level, line_idx, DoorType::Normal)),
        5 => clear_on!(ev_do_floor(level, line_idx, FloorType::RaiseFloor)),
        6 => clear_on!(ev_do_ceiling(level, line_idx, CeilingType::FastCrushAndRaise)),
        8 => clear_on!(ev_build_stairs(level, line_idx, StairType::Build8)),
        10 => clear_on!(ev_do_plat(level, line_idx, PlatType::DownWaitUpStay, 0)),
        12 => {
            ev_light_turn_on(level, line_idx, 0);
            clear_on!(true);
        }
        13 => {
            ev_light_turn_on(level, line_idx, 255);
            clear_on!(true);
        }
        16 => clear_on!(ev_do_door(level, line_idx, DoorType::Close30ThenOpen)),
        17 => {
            ev_start_light_strobing(level, line_idx, rng);
            clear_on!(true);
        }
        19 => clear_on!(ev_do_floor(level, line_idx, FloorType::LowerFloor)),
        22 => clear_on!(ev_do_plat(
            level,
            line_idx,
            PlatType::RaiseToNearestAndChange,
            0
        )),
        25 => clear_on!(ev_do_ceiling(level, line_idx, CeilingType::CrushAndRaise)),
        30 => clear_on!(ev_do_floor(level, line_idx, FloorType::RaiseToTexture)),
        35 => {
            ev_light_turn_on(level, line_idx, 35);
            clear_on!(true);
        }
        36 => clear_on!(ev_do_floor(level, line_idx, FloorType::TurboLower)),
        37 => clear_on!(ev_do_floor(level, line_idx, FloorType::LowerAndChange)),
        38 => clear_on!(ev_do_floor(
            level,
            line_idx,
            FloorType::LowerFloorToLowest
        )),
        39 => {
            let ok = boom_cross_teleport(level, body, actor_mobj, line_idx, side, rng);
            clear_on!(ok);
            teleported = ok;
        }
        40 => {
            // cl9 (`!demo_compatibility`): only raise ceiling, no floor lower.
            clear_on!(ev_do_ceiling(level, line_idx, CeilingType::RaiseToHighest));
        }
        44 => clear_on!(ev_do_ceiling(level, line_idx, CeilingType::LowerAndCrush)),
        52 => level.exit_requested = Some(ExitKind::Normal),
        53 => clear_on!(ev_do_plat_with_rng(
            level,
            line_idx,
            PlatType::PerpetualRaise,
            0,
            Some(rng)
        )),
        54 => {
            ev_stop_plat(level, line_idx);
            clear_on!(true);
        }
        56 => clear_on!(ev_do_floor(level, line_idx, FloorType::RaiseFloorCrush)),
        57 => clear_on!(ev_ceiling_crush_stop(level, line_idx)),
        58 => clear_on!(ev_do_floor(level, line_idx, FloorType::RaiseFloor24)),
        59 => clear_on!(ev_do_floor(
            level,
            line_idx,
            FloorType::RaiseFloor24AndChange
        )),
        100 => clear_on!(ev_build_stairs(level, line_idx, StairType::Turbo16)),
        104 => {
            ev_turn_tag_lights_off(level, line_idx);
            clear_on!(true);
        }
        108 => clear_on!(ev_do_door(level, line_idx, DoorType::BlazeRaise)),
        109 => clear_on!(ev_do_door(level, line_idx, DoorType::BlazeOpen)),
        110 => clear_on!(ev_do_door(level, line_idx, DoorType::BlazeClose)),
        119 => clear_on!(ev_do_floor(
            level,
            line_idx,
            FloorType::RaiseFloorToNearest
        )),
        121 => clear_on!(ev_do_plat(level, line_idx, PlatType::BlazeDWUS, 0)),
        124 => level.exit_requested = Some(ExitKind::Secret),
        125 => {
            if !is_player {
                let ok = boom_cross_teleport(level, body, actor_mobj, line_idx, side, rng);
                clear_on!(ok);
                teleported = ok;
            }
        }
        130 => clear_on!(ev_do_floor(level, line_idx, FloorType::RaiseFloorTurbo)),
        141 => clear_on!(ev_do_ceiling(
            level,
            line_idx,
            CeilingType::SilentCrushAndRaise
        )),
        // Extended W1 types.
        142 => clear_on!(ev_do_floor(level, line_idx, FloorType::RaiseFloor512)),
        143 => clear_on!(ev_do_plat(level, line_idx, PlatType::RaiseAndChange, 24)),
        144 => clear_on!(ev_do_plat(level, line_idx, PlatType::RaiseAndChange, 32)),
        145 => clear_on!(ev_do_ceiling(level, line_idx, CeilingType::LowerToFloor)),
        146 => clear_on!(ev_do_donut(level, line_idx)),
        199 => clear_on!(ev_do_ceiling(level, line_idx, CeilingType::LowerToLowest)),
        200 => clear_on!(ev_do_ceiling(level, line_idx, CeilingType::LowerToMaxFloor)),
        207 => {
            let ok = boom_cross_silent_teleport(level, body, actor_mobj, line_idx, side, rng);
            clear_on!(ok);
            teleported = ok;
        }
        153 => clear_on!(ev_do_change(level, line_idx, ChangeType::TrigChangeOnly)),
        239 => clear_on!(ev_do_change(level, line_idx, ChangeType::NumChangeOnly)),
        219 => clear_on!(ev_do_floor(
            level,
            line_idx,
            FloorType::LowerFloorToNearest
        )),
        227 => clear_on!(ev_do_elevator(level, line_idx, ElevatorType::ElevateUp)),
        231 => clear_on!(ev_do_elevator(level, line_idx, ElevatorType::ElevateDown)),
        235 => clear_on!(ev_do_elevator(level, line_idx, ElevatorType::ElevateCurrent)),
        243 => {
            let ok = boom_cross_silent_line_teleport(
                level, body, actor_mobj, line_idx, side, false, rng,
            );
            clear_on!(ok);
            teleported = ok;
        }
        262 => {
            let ok = boom_cross_silent_line_teleport(
                level, body, actor_mobj, line_idx, side, true, rng,
            );
            clear_on!(ok);
            teleported = ok;
        }
        264 => {
            if !is_player {
                let ok = boom_cross_silent_line_teleport(
                    level, body, actor_mobj, line_idx, side, true, rng,
                );
                clear_on!(ok);
                teleported = ok;
            }
        }
        266 => {
            if !is_player {
                let ok = boom_cross_silent_line_teleport(
                    level, body, actor_mobj, line_idx, side, false, rng,
                );
                clear_on!(ok);
                teleported = ok;
            }
        }
        268 => {
            if !is_player {
                let ok =
                    boom_cross_silent_teleport(level, body, actor_mobj, line_idx, side, rng);
                clear_on!(ok);
                teleported = ok;
            }
        }

        // --- Walk-many (WR) triggers ---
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
        79 => {
            ev_light_turn_on(level, line_idx, 35);
        }
        80 => {
            ev_light_turn_on(level, line_idx, 0);
        }
        81 => {
            ev_light_turn_on(level, line_idx, 255);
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
        89 => {
            ev_stop_plat(level, line_idx);
        }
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
            teleported = boom_cross_teleport(level, body, actor_mobj, line_idx, side, rng);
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
        126 => {
            if !is_player {
                teleported =
                    boom_cross_teleport(level, body, actor_mobj, line_idx, side, rng);
            }
        }
        128 => {
            ev_do_floor(level, line_idx, FloorType::RaiseFloorToNearest);
        }
        129 => {
            ev_do_floor(level, line_idx, FloorType::RaiseFloorTurbo);
        }
        // Extended WR types.
        147 => {
            ev_do_floor(level, line_idx, FloorType::RaiseFloor512);
        }
        148 => {
            ev_do_plat(level, line_idx, PlatType::RaiseAndChange, 24);
        }
        149 => {
            ev_do_plat(level, line_idx, PlatType::RaiseAndChange, 32);
        }
        150 => {
            ev_do_ceiling(level, line_idx, CeilingType::SilentCrushAndRaise);
        }
        151 => {
            ev_do_ceiling(level, line_idx, CeilingType::RaiseToHighest);
            ev_do_floor(level, line_idx, FloorType::LowerFloorToLowest);
        }
        152 => {
            ev_do_ceiling(level, line_idx, CeilingType::LowerToFloor);
        }
        256 => {
            ev_build_stairs(level, line_idx, StairType::Build8);
        }
        257 => {
            ev_build_stairs(level, line_idx, StairType::Turbo16);
        }
        155 => {
            ev_do_donut(level, line_idx);
        }
        156 => {
            ev_start_light_strobing(level, line_idx, rng);
        }
        157 => {
            ev_turn_tag_lights_off(level, line_idx);
        }
        201 => {
            ev_do_ceiling(level, line_idx, CeilingType::LowerToLowest);
        }
        202 => {
            ev_do_ceiling(level, line_idx, CeilingType::LowerToMaxFloor);
        }
        208 => {
            teleported =
                boom_cross_silent_teleport(level, body, actor_mobj, line_idx, side, rng);
        }
        212 => {
            ev_do_plat(level, line_idx, PlatType::ToggleUpDn, 0);
        }
        154 => {
            ev_do_change(level, line_idx, ChangeType::TrigChangeOnly);
        }
        240 => {
            ev_do_change(level, line_idx, ChangeType::NumChangeOnly);
        }
        220 => {
            ev_do_floor(level, line_idx, FloorType::LowerFloorToNearest);
        }
        228 => {
            ev_do_elevator(level, line_idx, ElevatorType::ElevateUp);
        }
        232 => {
            ev_do_elevator(level, line_idx, ElevatorType::ElevateDown);
        }
        236 => {
            ev_do_elevator(level, line_idx, ElevatorType::ElevateCurrent);
        }
        244 => {
            teleported = boom_cross_silent_line_teleport(
                level, body, actor_mobj, line_idx, side, false, rng,
            );
        }
        263 => {
            teleported = boom_cross_silent_line_teleport(
                level, body, actor_mobj, line_idx, side, true, rng,
            );
        }
        265 => {
            if !is_player {
                teleported = boom_cross_silent_line_teleport(
                    level, body, actor_mobj, line_idx, side, true, rng,
                );
            }
        }
        267 => {
            if !is_player {
                teleported = boom_cross_silent_line_teleport(
                    level, body, actor_mobj, line_idx, side, false, rng,
                );
            }
        }
        269 => {
            if !is_player {
                teleported =
                    boom_cross_silent_teleport(level, body, actor_mobj, line_idx, side, rng);
            }
        }
        _ => {}
    }
    teleported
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
    if level.compat.contains(CompatFlags::BOOM_SPECIALS) {
        return cross_special_line_boom(
            level,
            body,
            false,
            Some(mobj_idx),
            line_idx,
            old_side,
            rng,
        );
    }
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
    if level.compat.contains(CompatFlags::BOOM_SPECIALS) {
        return cross_special_line_boom(
            level,
            body,
            true,
            actor_mobj,
            line_idx,
            old_side,
            rng,
        );
    }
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
        89 => {
            ev_stop_plat(level, line_idx);
        }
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
pub fn shoot_special_line(
    level: &mut Level,
    body: &mut PlayerBody,
    rng: &mut DoomRng,
    line_idx: usize,
    is_player: bool,
) {
    let special = level.lines[line_idx].special;
    let boom = level.compat.contains(CompatFlags::BOOM_SPECIALS);
    if boom && (special as u16) >= crate::boom::GEN_CRUSHER_BASE {
        crate::boom::shoot_generalized(level, line_idx, is_player, body, rng);
        return;
    }
    if !is_player && special != 46 {
        return;
    }
    if boom {
        let tag = level.lines[line_idx].tag;
        if !crate::boom::check_tag(level.boom.compatibility, special, tag) {
            return;
        }
    }
    match special {
        24 => {
            // G1 Raise Floor
            let changed = ev_do_floor(level, line_idx, FloorType::RaiseFloor);
            if !boom || changed {
                change_switch_texture(level, line_idx, false);
            }
        }
        46 => {
            // GR Open Door
            ev_do_door(level, line_idx, DoorType::Open);
            change_switch_texture(level, line_idx, true);
        }
        47 => {
            // G1 Raise Floor to Nearest and Change
            let changed = ev_do_plat(level, line_idx, PlatType::RaiseToNearestAndChange, 0);
            if !boom || changed {
                change_switch_texture(level, line_idx, false);
            }
        }
        197 if boom => {
            // cl9 extended G1 exit to next level (`P_SPEC.C:2121`).
            change_switch_texture(level, line_idx, false);
            level.exit_requested = Some(ExitKind::Normal);
        }
        198 if boom => {
            // cl9 extended G1 secret exit (`P_SPEC.C:2127`).
            change_switch_texture(level, line_idx, false);
            level.exit_requested = Some(ExitKind::Secret);
        }
        _ => {}
    }
}

/// Advance all active sector thinkers by one tic.
pub fn tick_sector_thinkers(level: &mut Level, body: &mut PlayerBody, rng: &mut DoomRng) {
    tick_doors(level, body, rng);
    tick_floors(level, body, rng);
    tick_elevators(level, body, rng);
    tick_plats(level, body, rng);
    tick_ceilings(level, body, rng);
    tick_buttons(level);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boom::{BoomOptions, BoomState};
    use crate::compat::BOOM_LEVEL_BASE;
    use crate::game_tables::GameTables;
    use crate::player::NetGameConfig;
    use doom_wad::map::{MapLumps, MapSector, MapSubsector};

    #[test]
    fn ceiling_texture_change_keeps_sky_cache_in_sync() {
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
                floor_pic: *b"FLOOR4_8",
                ceiling_pic: *b"F_SKY1\0\0",
                light_level: 160,
                special: 0,
                tag: 0,
            }],
            reject: vec![],
            blockmap: raw,
        };
        let mut rng = DoomRng::new();
        let mut level = Level::from_map_lumps_with_netgame_tables_boom(
            &lumps,
            1,
            false,
            NetGameConfig::default(),
            BOOM_LEVEL_BASE,
            GameTables::vanilla(),
            BoomState::new(BoomOptions::default()),
            &mut rng,
        )
        .expect("minimal boom level");
        assert!(level.sectors[0].ceiling_is_sky);
        set_ceiling_pic(&mut level, 0, *b"CEIL3_5\0");
        assert!(!level.sectors[0].ceiling_is_sky);
        set_ceiling_pic(&mut level, 0, *b"F_SKY1\0\0");
        assert!(level.sectors[0].ceiling_is_sky);
    }

    #[test]
    fn raise_to_texture_skips_texture_zero_in_boom_model() {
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
                ceiling_height: 4096,
                floor_pic: [0; 8],
                ceiling_pic: [0; 8],
                light_level: 160,
                special: 0,
                tag: 7,
            }],
            reject: vec![],
            blockmap: raw,
        };
        let build = |compat| {
            let mut rng = DoomRng::new();
            let mut level = Level::from_map_lumps_with_netgame_tables_boom(
                &lumps,
                1,
                false,
                NetGameConfig::default(),
                compat,
                GameTables::vanilla(),
                BoomState::new(BoomOptions::default()),
                &mut rng,
            )
            .expect("minimal level");
            level.texture0_height = Fixed::from_int(64);
            level
                .texture_heights
                .insert(*b"BIGTEX\0\0", Fixed::from_int(128));
            level.lines.push(crate::level::LineDef {
                v1: crate::level::Vertex {
                    x: Fixed::ZERO,
                    y: Fixed::ZERO,
                },
                v2: crate::level::Vertex {
                    x: Fixed::ZERO,
                    y: Fixed::ZERO,
                },
                dx: Fixed::ZERO,
                dy: Fixed::ZERO,
                flags: ML_TWOSIDED,
                special: 0,
                tag: 7,
                slopetype: crate::level::SlopeType::Horizontal,
                bbox: [Fixed::ZERO; 4],
                front_sector: Some(0),
                back_sector: Some(0),
                front_top_tex: [0; 8],
                front_mid_tex: [0; 8],
                front_bot_tex: *b"-\0\0\0\0\0\0\0",
                back_top_tex: [0; 8],
                back_mid_tex: [0; 8],
                back_bot_tex: *b"BIGTEX\0\0",
                sidenum: [0, 1],
                tranlump: -1,
                valid_count: 0,
            });
            level.sectors[0].lines.push(0);
            assert!(ev_do_floor(&mut level, 0, FloorType::RaiseToTexture));
            level.floors[0].dest_height
        };

        assert_eq!(build(BOOM_LEVEL_BASE), Fixed::from_int(128));
        assert_eq!(
            build(crate::compat::ULTIMATE_DOOM_BASE),
            Fixed::from_int(64)
        );
    }
}