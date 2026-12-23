use crate::collision::collect_line_intercepts;
use crate::fixed::{Fixed, FRACBITS, FRACUNIT};
use crate::intermission::ExitKind;
use crate::specials::{
    ev_build_stairs, ev_do_ceiling, ev_do_donut, ev_do_floor, ev_do_plat, CeilingType, FloorType,
    PlatType, StairType,
};
use crate::level::{point_on_line_side, Level};
use crate::lights::ev_light_turn_on;
use crate::switches::change_switch_texture;
use crate::player::PlayerBody;
use crate::tables::{fine_cosine, fine_sine};
use crate::things::{
    IT_BLUECARD, IT_BLUESKULL, IT_REDCARD, IT_REDSKULL, IT_YELLOWCARD, IT_YELLOWSKULL,
};

pub const USERANGE: i32 = 64 * FRACUNIT;
pub const VDOORSPEED: Fixed = Fixed(2 * FRACUNIT);
pub const VDOORWAIT: i32 = 150;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaneResult {
    Ok,
    Crushed,
    PastDest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DoorType {
    Normal,
    Close30ThenOpen,
    Close,
    Open,
    RaiseIn5Mins,
    BlazeRaise,
    BlazeOpen,
    BlazeClose,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DoorThinker {
    pub sector: usize,
    pub door_type: DoorType,
    pub top_height: Fixed,
    pub speed: Fixed,
    /// `1` = up, `0` = waiting at top, `-1` = down, `2` = initial wait.
    pub direction: i32,
    pub top_wait: i32,
    pub top_countdown: i32,
    pub active: bool,
}

/// Vanilla `T_MovePlane` `crush` argument. Vanilla passes an uninitialized
/// truthy field for `EV_BuildStairs` floors that is not equal to `true` (1):
/// `P_ChangeSector` still treats it as crushing for damage, but
/// `T_MovePlane`'s `crush == true` test is false so blocked stairs revert.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrushMode {
    None,
    True,
    Uninitialized,
}

impl CrushMode {
    pub fn from_bool(value: bool) -> Self {
        if value {
            CrushMode::True
        } else {
            CrushMode::None
        }
    }

    /// Vanilla `if (crushchange && ...)`: any non-zero crush value damages.
    pub fn damages(self) -> bool {
        !matches!(self, CrushMode::None)
    }

    /// Vanilla `if (crush == true)`: only the literal 1 stops/reverts behavior.
    pub fn is_true(self) -> bool {
        matches!(self, CrushMode::True)
    }
}

/// Vanilla `T_MovePlane` (`p_floor.c`) for ceiling/floor movement with `P_ChangeSector`.
pub fn move_plane(
    level: &mut Level,
    body: &mut PlayerBody,
    sector_idx: usize,
    speed: Fixed,
    dest: Fixed,
    crush: CrushMode,
    floor_or_ceiling: i32,
    direction: i32,
    rng: &mut crate::rng::DoomRng,
) -> PlaneResult {
    if sector_idx >= level.sectors.len() {
        return PlaneResult::PastDest;
    }

    let leveltime = level.level_time as u32;

    match floor_or_ceiling {
        0 => match direction {
            -1 => {
                let lastpos = level.sectors[sector_idx].floor_height;
                if lastpos - speed < dest {
                    level.sectors[sector_idx].floor_height = dest;
                    if crate::collision::change_sector(level, body, sector_idx, crush.damages(), leveltime, rng) {
                        level.sectors[sector_idx].floor_height = lastpos;
                        crate::collision::change_sector(level, body, sector_idx, crush.damages(), leveltime, rng);
                    }
                    return PlaneResult::PastDest;
                }
                level.sectors[sector_idx].floor_height = lastpos - speed;
                if crate::collision::change_sector(level, body, sector_idx, crush.damages(), leveltime, rng) {
                    level.sectors[sector_idx].floor_height = lastpos;
                    crate::collision::change_sector(level, body, sector_idx, crush.damages(), leveltime, rng);
                    return PlaneResult::Crushed;
                }
            }
            1 => {
                let lastpos = level.sectors[sector_idx].floor_height;
                if lastpos + speed > dest {
                    level.sectors[sector_idx].floor_height = dest;
                    if crate::collision::change_sector(level, body, sector_idx, crush.damages(), leveltime, rng) {
                        level.sectors[sector_idx].floor_height = lastpos;
                        crate::collision::change_sector(level, body, sector_idx, crush.damages(), leveltime, rng);
                    }
                    return PlaneResult::PastDest;
                }
                level.sectors[sector_idx].floor_height = lastpos + speed;
                if crate::collision::change_sector(level, body, sector_idx, crush.damages(), leveltime, rng) {
                    if crush.is_true() {
                        return PlaneResult::Crushed;
                    }
                    level.sectors[sector_idx].floor_height = lastpos;
                    crate::collision::change_sector(level, body, sector_idx, crush.damages(), leveltime, rng);
                    return PlaneResult::Crushed;
                }
            }
            _ => {}
        },
        1 => match direction {
            -1 => {
                let lastpos = level.sectors[sector_idx].ceiling_height;
                if lastpos - speed < dest {
                    level.sectors[sector_idx].ceiling_height = dest;
                    if crate::collision::change_sector(level, body, sector_idx, crush.damages(), leveltime, rng) {
                        level.sectors[sector_idx].ceiling_height = lastpos;
                        crate::collision::change_sector(level, body, sector_idx, crush.damages(), leveltime, rng);
                    }
                    return PlaneResult::PastDest;
                }
                level.sectors[sector_idx].ceiling_height -= speed;
                if crate::collision::change_sector(level, body, sector_idx, crush.damages(), leveltime, rng) {
                    if crush.is_true() {
                        return PlaneResult::Crushed;
                    }
                    level.sectors[sector_idx].ceiling_height = lastpos;
                    crate::collision::change_sector(level, body, sector_idx, crush.damages(), leveltime, rng);
                    return PlaneResult::Crushed;
                }
            }
            1 => {
                let lastpos = level.sectors[sector_idx].ceiling_height;
                if lastpos + speed > dest {
                    level.sectors[sector_idx].ceiling_height = dest;
                    if crate::collision::change_sector(level, body, sector_idx, crush.damages(), leveltime, rng) {
                        level.sectors[sector_idx].ceiling_height = lastpos;
                        crate::collision::change_sector(level, body, sector_idx, crush.damages(), leveltime, rng);
                    }
                    return PlaneResult::PastDest;
                }
                level.sectors[sector_idx].ceiling_height += speed;
                crate::collision::change_sector(level, body, sector_idx, crush.damages(), leveltime, rng);
            }
            _ => {}
        },
        _ => {}
    }

    PlaneResult::Ok
}

/// Vanilla `T_VerticalDoor` (`p_doors.c`): advance a single door thinker by one tic.
pub fn tick_single_door(
    level: &mut Level,
    body: &mut PlayerBody,
    i: usize,
    rng: &mut crate::rng::DoomRng,
) {
    if i >= level.doors.len() || !level.doors[i].active {
        return;
    }
    let door = level.doors[i];

        match door.direction {
            0 => {
                // Waiting at top
                level.doors[i].top_countdown -= 1;
                if level.doors[i].top_countdown == 0 {
                    match door.door_type {
                        DoorType::BlazeRaise => {
                            level.doors[i].direction = -1;
                            let origin = level.sector_sound_origin(door.sector);
                            level.emit_sound(crate::sound::SfxId::Bdcls, origin);
                        }
                        DoorType::Normal => {
                            level.doors[i].direction = -1;
                            let origin = level.sector_sound_origin(door.sector);
                            level.emit_sound(crate::sound::SfxId::Dorcls, origin);
                        }
                        DoorType::Close30ThenOpen => {
                            level.doors[i].direction = 1;
                            let origin = level.sector_sound_origin(door.sector);
                            level.emit_sound(crate::sound::SfxId::Doropn, origin);
                        }
                        _ => {}
                    }
                }
            }
            2 => {
                // Initial wait (raiseIn5Mins)
                level.doors[i].top_countdown -= 1;
                if level.doors[i].top_countdown == 0 && door.door_type == DoorType::RaiseIn5Mins {
                    level.doors[i].direction = 1;
                    level.doors[i].door_type = DoorType::Normal;
                    let origin = level.sector_sound_origin(door.sector);
                    level.emit_sound(crate::sound::SfxId::Doropn, origin);
                }
            }
            -1 => {
                // Closing
                let floor_h = level.sectors[door.sector].floor_height;
                let res = move_plane(level, body, door.sector, door.speed, floor_h, CrushMode::None, 1, -1, rng);
                if res == PlaneResult::PastDest {
                    match door.door_type {
                        DoorType::BlazeRaise | DoorType::BlazeClose => {
                            level.sectors[door.sector].has_special_data = false;
                            level.doors[i].active = false;
                            // Vanilla bug (`p_doors.c:128-134`): blazing doors play `sfx_bdcls`
                            // a second time when they finish closing.
                            let origin = level.sector_sound_origin(door.sector);
                            level.emit_sound(crate::sound::SfxId::Bdcls, origin);
                        }
                        DoorType::Normal | DoorType::Close => {
                            level.sectors[door.sector].has_special_data = false;
                            level.doors[i].active = false;
                        }
                        DoorType::Close30ThenOpen => {
                            level.doors[i].direction = 0;
                            level.doors[i].top_countdown = 35 * 30;
                        }
                        _ => {}
                    }
                } else if res == PlaneResult::Crushed {
                    if !matches!(door.door_type, DoorType::BlazeClose | DoorType::Close) {
                        level.doors[i].direction = 1;
                        let origin = level.sector_sound_origin(door.sector);
                        level.emit_sound(crate::sound::SfxId::Doropn, origin);
                    }
                }
            }
            1 => {
                // Opening
                let res = move_plane(level, body, door.sector, door.speed, door.top_height, CrushMode::None, 1, 1, rng);
                if res == PlaneResult::PastDest {
                    match door.door_type {
                        DoorType::BlazeRaise | DoorType::Normal => {
                            level.doors[i].direction = 0;
                            level.doors[i].top_countdown = door.top_wait;
                        }
                        DoorType::Close30ThenOpen | DoorType::BlazeOpen | DoorType::Open => {
                            level.sectors[door.sector].has_special_data = false;
                            level.doors[i].active = false;
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
}

/// Vanilla `T_VerticalDoor` (`p_doors.c`): advance all active door thinkers by one tic.
pub fn tick_doors(level: &mut Level, body: &mut PlayerBody, rng: &mut crate::rng::DoomRng) {
    for i in 0..level.doors.len() {
        tick_single_door(level, body, i, rng);
    }
}

/// Vanilla `EV_VerticalDoor` (`p_doors.c`): manual untagged doors (specials 1, 26-28, 31-34, 117-118).
pub fn ev_vertical_door(
    level: &mut Level,
    line_idx: usize,
    cards: &[bool; 6],
    message: &mut Option<crate::player::MessageKey>,
) {
    let Some(ld) = level.lines.get(line_idx).copied() else {
        return;
    };

    match ld.special {
        26 | 32 if !cards[IT_BLUECARD] && !cards[IT_BLUESKULL] => {
            *message = Some(crate::player::MessageKey::BlueDoor);
            level.emit_sound(crate::sound::SfxId::Oof, crate::sound::SoundOrigin::Global);
            return;
        }
        27 | 34 if !cards[IT_YELLOWCARD] && !cards[IT_YELLOWSKULL] => {
            *message = Some(crate::player::MessageKey::YellowDoor);
            level.emit_sound(crate::sound::SfxId::Oof, crate::sound::SoundOrigin::Global);
            return;
        }
        28 | 33 if !cards[IT_REDCARD] && !cards[IT_REDSKULL] => {
            *message = Some(crate::player::MessageKey::RedDoor);
            level.emit_sound(crate::sound::SfxId::Oof, crate::sound::SoundOrigin::Global);
            return;
        }
        _ => {}
    }

    let Some(sec_idx) = ld.back_sector else {
        return;
    };

    // If the sector already has an active door thinker, toggle direction on "raise" doors.
    // Vanilla quirk (`p_doors.c:368`): D1 open doors (`31..=34`, `118`) do NOT return here;
    // they fall through and spawn an additional `DoorThinker` on the same sector!
    if level.sectors[sec_idx].has_special_data {
        if matches!(ld.special, 1 | 26 | 27 | 28 | 117) {
            // Vanilla `EV_VerticalDoor` (`p_doors.c:416-437`): toggling an already-active
            // manual door reverses direction silently without playing a sound.
            if let Some(door) = level.doors.iter_mut().rfind(|d| d.active && d.sector == sec_idx) {
                door.direction = if door.direction == -1 { 1 } else { -1 };
            }
            return;
        }
    }

    let (door_type, speed, clear_special) = match ld.special {
        1 | 26 | 27 | 28 => (DoorType::Normal, VDOORSPEED, false),
        31 | 32 | 33 | 34 => (DoorType::Open, VDOORSPEED, true),
        117 => (DoorType::BlazeRaise, Fixed(VDOORSPEED.0 * 4), false),
        118 => (DoorType::BlazeOpen, Fixed(VDOORSPEED.0 * 4), true),
        _ => return,
    };

    if clear_special {
        level.lines[line_idx].special = 0;
    }

    let open_sfx = if matches!(door_type, DoorType::BlazeRaise | DoorType::BlazeOpen) {
        crate::sound::SfxId::Bdopn
    } else {
        crate::sound::SfxId::Doropn
    };
    let origin = level.sector_sound_origin(sec_idx);
    level.emit_sound(open_sfx, origin);

    let top_height = Fixed(level.find_lowest_ceiling_surrounding(sec_idx).0 - 4 * FRACUNIT);
    level.sectors[sec_idx].has_special_data = true;
    let idx = level.doors.len();
    level.doors.push(DoorThinker {
        sector: sec_idx,
        door_type,
        top_height,
        speed,
        direction: 1,
        top_wait: VDOORWAIT,
        top_countdown: 0,
        active: true,
    });
    level.thinker_order.push(crate::level::ThinkerRef::Door(idx));
}

/// Vanilla `P_UseSpecialLine` + `EV_VerticalDoor` (`p_switch.c:218-246`, `p_doors.c:455-525`)
/// for non-player mobjs (monsters).
///
/// Rejects `ML_SECRET` lines and only accepts specials 1, 32, 33, 34 (with 32/33/34
/// rejected silently inside `EV_VerticalDoor` since monsters have no player/keys).
/// For special 1, monsters may re-open a closing door (`direction == -1`) but never
/// close an already-opening/open door.
pub fn use_special_line_mobj(level: &mut Level, line_idx: usize) -> bool {
    let Some(ld) = level.lines.get(line_idx).copied() else {
        return false;
    };

    if (ld.flags & doom_wad::map::ML_SECRET) != 0 {
        return false;
    }

    match ld.special {
        1 => {}
        32 | 33 | 34 => {
            // `P_UseSpecialLine` accepts 32/33/34 and calls `EV_VerticalDoor`,
            // which returns early for `!thing->player`, then `P_UseSpecialLine` returns true.
            return true;
        }
        _ => return false,
    }

    let Some(sec_idx) = ld.back_sector else {
        return true;
    };

    if level.sectors[sec_idx].has_special_data {
        if let Some(door) = level.doors.iter_mut().rfind(|d| d.active && d.sector == sec_idx) {
            if door.direction == -1 {
                door.direction = 1;
            }
        }
        return true;
    }

    let origin = level.sector_sound_origin(sec_idx);
    level.emit_sound(crate::sound::SfxId::Doropn, origin);

    let top_height = Fixed(level.find_lowest_ceiling_surrounding(sec_idx).0 - 4 * FRACUNIT);
    level.sectors[sec_idx].has_special_data = true;
    let idx = level.doors.len();
    level.doors.push(DoorThinker {
        sector: sec_idx,
        door_type: DoorType::Normal,
        top_height,
        speed: VDOORSPEED,
        direction: 1,
        top_wait: VDOORWAIT,
        top_countdown: 0,
        active: true,
    });
    level.thinker_order.push(crate::level::ThinkerRef::Door(idx));
    true
}

/// Vanilla `EV_DoLockedDoor` (`p_doors.c`): tagged blazing locked doors (`99`, `133..=137`).
pub fn ev_do_locked_door(
    level: &mut Level,
    line_idx: usize,
    door_type: DoorType,
    cards: &[bool; 6],
    message: &mut Option<crate::player::MessageKey>,
) -> bool {
    match level.lines[line_idx].special {
        99 | 133 if !cards[IT_BLUECARD] && !cards[IT_BLUESKULL] => {
            *message = Some(crate::player::MessageKey::BlueObject);
            level.emit_sound(crate::sound::SfxId::Oof, crate::sound::SoundOrigin::Global);
            return false;
        }
        134 | 135 if !cards[IT_REDCARD] && !cards[IT_REDSKULL] => {
            *message = Some(crate::player::MessageKey::RedObject);
            level.emit_sound(crate::sound::SfxId::Oof, crate::sound::SoundOrigin::Global);
            return false;
        }
        136 | 137 if !cards[IT_YELLOWCARD] && !cards[IT_YELLOWSKULL] => {
            *message = Some(crate::player::MessageKey::YellowObject);
            level.emit_sound(crate::sound::SfxId::Oof, crate::sound::SoundOrigin::Global);
            return false;
        }
        _ => {}
    }
    ev_do_door(level, line_idx, door_type)
}

/// Vanilla `EV_DoDoor` (`p_doors.c`): tagged door specials.
pub fn ev_do_door(level: &mut Level, line_idx: usize, door_type: DoorType) -> bool {
    let tag = level.lines[line_idx].tag;
    ev_do_door_by_tag(level, tag, door_type)
}

/// Vanilla `EV_DoDoor` keyed directly by sector tag (used by `A_KeenDie` and `A_BossDeath`).
pub fn ev_do_door_by_tag(level: &mut Level, tag: i16, door_type: DoorType) -> bool {
    let matching_sectors = level.find_sectors_by_tag(tag);
    let mut triggered = false;

    for sec_idx in matching_sectors {
        if level.sectors[sec_idx].has_special_data {
            continue;
        }
        triggered = true;
        level.sectors[sec_idx].has_special_data = true;
        let (direction, speed, top_height) = match door_type {
            DoorType::BlazeClose => (
                -1,
                Fixed(VDOORSPEED.0 * 4),
                Fixed(level.find_lowest_ceiling_surrounding(sec_idx).0 - 4 * FRACUNIT),
            ),
            DoorType::Close => (
                -1,
                VDOORSPEED,
                Fixed(level.find_lowest_ceiling_surrounding(sec_idx).0 - 4 * FRACUNIT),
            ),
            DoorType::Close30ThenOpen => (-1, VDOORSPEED, level.sectors[sec_idx].ceiling_height),
            DoorType::BlazeRaise | DoorType::BlazeOpen => (
                1,
                Fixed(VDOORSPEED.0 * 4),
                Fixed(level.find_lowest_ceiling_surrounding(sec_idx).0 - 4 * FRACUNIT),
            ),
            DoorType::Normal | DoorType::Open => (
                1,
                VDOORSPEED,
                Fixed(level.find_lowest_ceiling_surrounding(sec_idx).0 - 4 * FRACUNIT),
            ),
            DoorType::RaiseIn5Mins => (
                2,
                VDOORSPEED,
                Fixed(level.find_lowest_ceiling_surrounding(sec_idx).0 - 4 * FRACUNIT),
            ),
        };

        // Vanilla `EV_DoDoor` (`p_doors.c:326-338`): only play open sound when
        // `door->topheight != sec->ceilingheight`.
        let door_sfx = match door_type {
            DoorType::BlazeClose => crate::sound::SfxId::Bdcls,
            DoorType::Close | DoorType::Close30ThenOpen => crate::sound::SfxId::Dorcls,
            DoorType::BlazeRaise | DoorType::BlazeOpen => {
                if top_height != level.sectors[sec_idx].ceiling_height {
                    crate::sound::SfxId::Bdopn
                } else {
                    crate::sound::SfxId::None
                }
            }
            DoorType::Normal | DoorType::Open => {
                if top_height != level.sectors[sec_idx].ceiling_height {
                    crate::sound::SfxId::Doropn
                } else {
                    crate::sound::SfxId::None
                }
            }
            DoorType::RaiseIn5Mins => crate::sound::SfxId::None,
        };
        if door_sfx != crate::sound::SfxId::None {
            let origin = level.sector_sound_origin(sec_idx);
            level.emit_sound(door_sfx, origin);
        }

        let idx = level.doors.len();
        level.doors.push(DoorThinker {
            sector: sec_idx,
            door_type,
            top_height,
            speed,
            direction,
            top_wait: VDOORWAIT,
            top_countdown: 0,
            active: true,
        });
        level.thinker_order.push(crate::level::ThinkerRef::Door(idx));
    }

    triggered
}

/// Vanilla `P_SpawnDoorCloseIn30` (`p_doors.c:505-522`): sector special 10.
pub fn spawn_door_close_in_30(level: &mut Level, sec_idx: usize) {
    level.sectors[sec_idx].has_special_data = true;
    level.sectors[sec_idx].special = 0;
    let idx = level.doors.len();
    level.doors.push(DoorThinker {
        sector: sec_idx,
        door_type: DoorType::Normal,
        top_height: Fixed::ZERO,
        speed: VDOORSPEED,
        direction: 0,
        top_wait: VDOORWAIT,
        top_countdown: 30 * 35,
        active: true,
    });
    level.thinker_order.push(crate::level::ThinkerRef::Door(idx));
}

/// Vanilla `P_SpawnDoorRaiseIn5Mins` (`p_doors.c:528-550`): sector special 14.
pub fn spawn_door_raise_in_5_mins(level: &mut Level, sec_idx: usize) {
    level.sectors[sec_idx].has_special_data = true;
    level.sectors[sec_idx].special = 0;
    let top_height = Fixed(level.find_lowest_ceiling_surrounding(sec_idx).0 - 4 * FRACUNIT);
    let idx = level.doors.len();
    level.doors.push(DoorThinker {
        sector: sec_idx,
        door_type: DoorType::RaiseIn5Mins,
        top_height,
        speed: VDOORSPEED,
        direction: 2,
        top_wait: VDOORWAIT,
        top_countdown: 5 * 60 * 35,
        active: true,
    });
    level.thinker_order.push(crate::level::ThinkerRef::Door(idx));
}

/// Vanilla `P_UseSpecialLine` (`p_switch.c`) — door specials subset.
pub fn use_special_line(
    level: &mut Level,
    line_idx: usize,
    side: usize,
    cards: &[bool; 6],
    message: &mut Option<crate::player::MessageKey>,
) -> bool {
    if side != 0 {
        return false;
    }
    let special = level.lines[line_idx].special;
    match special {
        1 | 26 | 27 | 28 | 31 | 32 | 33 | 34 | 117 | 118 => {
            ev_vertical_door(level, line_idx, cards, message);
        }
        11 => {
            change_switch_texture(level, line_idx, false);
            level.exit_requested = Some(ExitKind::Normal);
        }
        51 => {
            change_switch_texture(level, line_idx, false);
            level.exit_requested = Some(ExitKind::Secret);
        }
        29 => {
            if ev_do_door(level, line_idx, DoorType::Normal) {
                change_switch_texture(level, line_idx, false);
            }
        }
        50 => {
            if ev_do_door(level, line_idx, DoorType::Close) {
                change_switch_texture(level, line_idx, false);
            }
        }
        103 => {
            if ev_do_door(level, line_idx, DoorType::Open) {
                change_switch_texture(level, line_idx, false);
            }
        }
        111 => {
            if ev_do_door(level, line_idx, DoorType::BlazeRaise) {
                change_switch_texture(level, line_idx, false);
            }
        }
        112 => {
            if ev_do_door(level, line_idx, DoorType::BlazeOpen) {
                change_switch_texture(level, line_idx, false);
            }
        }
        113 => {
            if ev_do_door(level, line_idx, DoorType::BlazeClose) {
                change_switch_texture(level, line_idx, false);
            }
        }
        42 => {
            if ev_do_door(level, line_idx, DoorType::Close) {
                change_switch_texture(level, line_idx, true);
            }
        }
        61 => {
            if ev_do_door(level, line_idx, DoorType::Open) {
                change_switch_texture(level, line_idx, true);
            }
        }
        63 => {
            if ev_do_door(level, line_idx, DoorType::Normal) {
                change_switch_texture(level, line_idx, true);
            }
        }
        114 => {
            if ev_do_door(level, line_idx, DoorType::BlazeRaise) {
                change_switch_texture(level, line_idx, true);
            }
        }
        115 => {
            if ev_do_door(level, line_idx, DoorType::BlazeOpen) {
                change_switch_texture(level, line_idx, true);
            }
        }
        116 => {
            if ev_do_door(level, line_idx, DoorType::BlazeClose) {
                change_switch_texture(level, line_idx, true);
            }
        }
        // S1 Blazing Locked Doors (`p_switch.c`)
        133 | 135 | 137 => {
            if ev_do_locked_door(level, line_idx, DoorType::BlazeOpen, cards, message) {
                change_switch_texture(level, line_idx, false);
            }
        }
        // SR Blazing Locked Doors (`p_switch.c`)
        99 | 134 | 136 => {
            if ev_do_locked_door(level, line_idx, DoorType::BlazeOpen, cards, message) {
                change_switch_texture(level, line_idx, true);
            }
        }
        // One-shot switches (floors, plats, ceilings)
        7 => {
            if ev_build_stairs(level, line_idx, StairType::Build8) {
                change_switch_texture(level, line_idx, false);
            }
        }
        9 => {
            if ev_do_donut(level, line_idx) {
                change_switch_texture(level, line_idx, false);
            }
        }
        127 => {
            if ev_build_stairs(level, line_idx, StairType::Turbo16) {
                change_switch_texture(level, line_idx, false);
            }
        }
        138 => {
            ev_light_turn_on(level, line_idx, 255);
            change_switch_texture(level, line_idx, true);
        }
        139 => {
            ev_light_turn_on(level, line_idx, 35);
            change_switch_texture(level, line_idx, true);
        }
        14 => {
            if ev_do_plat(level, line_idx, PlatType::RaiseAndChange, 32) {
                change_switch_texture(level, line_idx, false);
            }
        }
        15 => {
            if ev_do_plat(level, line_idx, PlatType::RaiseAndChange, 24) {
                change_switch_texture(level, line_idx, false);
            }
        }
        18 => {
            if ev_do_floor(level, line_idx, FloorType::RaiseFloorToNearest) {
                change_switch_texture(level, line_idx, false);
            }
        }
        20 => {
            if ev_do_plat(level, line_idx, PlatType::RaiseToNearestAndChange, 0) {
                change_switch_texture(level, line_idx, false);
            }
        }
        21 => {
            if ev_do_plat(level, line_idx, PlatType::DownWaitUpStay, 0) {
                change_switch_texture(level, line_idx, false);
            }
        }
        23 => {
            if ev_do_floor(level, line_idx, FloorType::LowerFloorToLowest) {
                change_switch_texture(level, line_idx, false);
            }
        }
        41 => {
            if ev_do_ceiling(level, line_idx, CeilingType::LowerToFloor) {
                change_switch_texture(level, line_idx, false);
            }
        }
        49 => {
            if ev_do_ceiling(level, line_idx, CeilingType::CrushAndRaise) {
                change_switch_texture(level, line_idx, false);
            }
        }
        55 => {
            if ev_do_floor(level, line_idx, FloorType::RaiseFloorCrush) {
                change_switch_texture(level, line_idx, false);
            }
        }
        71 => {
            if ev_do_floor(level, line_idx, FloorType::TurboLower) {
                change_switch_texture(level, line_idx, false);
            }
        }
        101 => {
            if ev_do_floor(level, line_idx, FloorType::RaiseFloor) {
                change_switch_texture(level, line_idx, false);
            }
        }
        102 => {
            if ev_do_floor(level, line_idx, FloorType::LowerFloor) {
                change_switch_texture(level, line_idx, false);
            }
        }
        122 => {
            if ev_do_plat(level, line_idx, PlatType::BlazeDWUS, 0) {
                change_switch_texture(level, line_idx, false);
            }
        }
        131 => {
            if ev_do_floor(level, line_idx, FloorType::RaiseFloorTurbo) {
                change_switch_texture(level, line_idx, false);
            }
        }
        140 => {
            if ev_do_floor(level, line_idx, FloorType::RaiseFloor512) {
                change_switch_texture(level, line_idx, false);
            }
        }
        // Repeatable buttons (floors, plats, ceilings)
        43 => {
            if ev_do_ceiling(level, line_idx, CeilingType::LowerToFloor) {
                change_switch_texture(level, line_idx, true);
            }
        }
        45 => {
            if ev_do_floor(level, line_idx, FloorType::LowerFloor) {
                change_switch_texture(level, line_idx, true);
            }
        }
        60 => {
            if ev_do_floor(level, line_idx, FloorType::LowerFloorToLowest) {
                change_switch_texture(level, line_idx, true);
            }
        }
        62 => {
            if ev_do_plat(level, line_idx, PlatType::DownWaitUpStay, 1) {
                change_switch_texture(level, line_idx, true);
            }
        }
        64 => {
            if ev_do_floor(level, line_idx, FloorType::RaiseFloor) {
                change_switch_texture(level, line_idx, true);
            }
        }
        65 => {
            if ev_do_floor(level, line_idx, FloorType::RaiseFloorCrush) {
                change_switch_texture(level, line_idx, true);
            }
        }
        66 => {
            if ev_do_plat(level, line_idx, PlatType::RaiseAndChange, 24) {
                change_switch_texture(level, line_idx, true);
            }
        }
        67 => {
            if ev_do_plat(level, line_idx, PlatType::RaiseAndChange, 32) {
                change_switch_texture(level, line_idx, true);
            }
        }
        68 => {
            if ev_do_plat(level, line_idx, PlatType::RaiseToNearestAndChange, 0) {
                change_switch_texture(level, line_idx, true);
            }
        }
        69 => {
            if ev_do_floor(level, line_idx, FloorType::RaiseFloorToNearest) {
                change_switch_texture(level, line_idx, true);
            }
        }
        70 => {
            if ev_do_floor(level, line_idx, FloorType::TurboLower) {
                change_switch_texture(level, line_idx, true);
            }
        }
        123 => {
            if ev_do_plat(level, line_idx, PlatType::BlazeDWUS, 0) {
                change_switch_texture(level, line_idx, true);
            }
        }
        132 => {
            if ev_do_floor(level, line_idx, FloorType::RaiseFloorTurbo) {
                change_switch_texture(level, line_idx, true);
            }
        }
        _ => {}
    }
    true
}

/// Vanilla `P_UseLines` + `PTR_UseTraverse` (`p_map.c`).
pub fn use_lines(body: &mut PlayerBody, level: &mut Level) {
    let x1 = body.x;
    let y1 = body.y;
    let x2 = Fixed(x1.0.wrapping_add((USERANGE >> FRACBITS) * fine_cosine(body.angle).0));
    let y2 = Fixed(y1.0.wrapping_add((USERANGE >> FRACBITS) * fine_sine(body.angle).0));

    let mut intercepts = collect_line_intercepts(level, x1, y1, x2, y2);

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
        if ld.special == 0 {
            let opening = level.line_opening(&ld);
            if opening.openrange.0 <= 0 {
                // Can't use through a solid wall (`PTR_UseTraverse` -> `sfx_noway`)
                // Vanilla `P_UseLines` (`p_map.c:1147`): `S_StartSound(usething, sfx_noway)`
                // on `player->mo` (Player origin).
                level.emit_sound(
                    crate::sound::SfxId::Noway,
                    crate::sound::SoundOrigin::Player,
                );
                return;
            }
            continue;
        }

        let side = point_on_line_side(body.x, body.y, &ld);
        use_special_line(level, inc.line_idx, side, &body.cards, &mut body.message);
        return;
    }
}