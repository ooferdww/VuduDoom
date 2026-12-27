use crate::collision::collect_line_intercepts;
use crate::compat::CompatFlags;
use crate::fixed::{Fixed, FRACBITS, FRACUNIT};
use crate::intermission::ExitKind;
use crate::specials::{
    ev_build_stairs, ev_ceiling_crush_stop, ev_do_ceiling, ev_do_change, ev_do_donut,
    ev_do_elevator, ev_do_floor, ev_do_plat, ev_do_plat_with_rng, ev_stop_plat, CeilingType,
    ChangeType, ElevatorType, FloorType, PlatType, StairType,
};
use crate::level::{point_on_line_side, Level};
use crate::lights::{ev_light_turn_on, ev_start_light_strobing, ev_turn_tag_lights_off};
use crate::switches::change_switch_texture;
use crate::player::PlayerBody;
use crate::tables::{fine_cosine, fine_sine};
use crate::things::{
    IT_BLUECARD, IT_BLUESKULL, IT_REDCARD, IT_REDSKULL, IT_YELLOWCARD, IT_YELLOWSKULL,
};

pub const USERANGE: i32 = 64 * FRACUNIT;
pub const VDOORSPEED: Fixed = Fixed(2 * FRACUNIT);
pub const VDOORWAIT: i32 = 150;

#[inline]
fn boom_ceiling_blocked(level: &Level, sec: usize) -> bool {
    if level.compat.contains(CompatFlags::BOOM_SPECIALS) {
        crate::boom::sector_active(level, crate::boom::SectorClass::Ceiling, sec)
    } else {
        level.sectors[sec].has_special_data
    }
}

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
    // Boom generalized door types (`vldoor_e` in `P_SPEC.H`).
    GenRaise,
    GenBlazeRaise,
    GenOpen,
    GenBlazeOpen,
    GenClose,
    GenBlazeClose,
    GenCdO,
    GenBlazeCdO,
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
    /// Boom `vldoor_t.line`: linedef that spawned this door for manual-door
    /// lighting. Always `None` outside cl9; persisted in Boom v3 `BOOM`.
    pub line: Option<usize>,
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
    let boom = level.compat.contains(CompatFlags::BOOM_SPECIALS);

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
                    if boom {
                        // Boom `T_MovePlane` (`P_FLOOR.C:97-103`) ignores the
                        // `P_CheckSector` return value while a floor is
                        // lowering without reaching its destination.
                        return PlaneResult::Ok;
                    }
                    level.sectors[sector_idx].floor_height = lastpos;
                    crate::collision::change_sector(level, body, sector_idx, crush.damages(), leveltime, rng);
                    return PlaneResult::Crushed;
                }
            }
            1 => {
                // Boom cl9: `demo_compatibility == false`, so floors clamp to
                // the current ceiling and blocked floors always restore lastpos.
                let lastpos = level.sectors[sector_idx].floor_height;
                let destheight = if boom {
                    let ceil = level.sectors[sector_idx].ceiling_height;
                    if dest.0 < ceil.0 { dest } else { ceil }
                } else {
                    dest
                };
                if lastpos + speed > destheight {
                    level.sectors[sector_idx].floor_height = destheight;
                    if crate::collision::change_sector(level, body, sector_idx, crush.damages(), leveltime, rng) {
                        level.sectors[sector_idx].floor_height = lastpos;
                        crate::collision::change_sector(level, body, sector_idx, crush.damages(), leveltime, rng);
                    }
                    return PlaneResult::PastDest;
                }
                level.sectors[sector_idx].floor_height = lastpos + speed;
                if crate::collision::change_sector(level, body, sector_idx, crush.damages(), leveltime, rng) {
                    if !boom && crush.is_true() {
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
                // Boom cl9: ceilings clamp to the current floor before moving.
                let lastpos = level.sectors[sector_idx].ceiling_height;
                let destheight = if boom {
                    let floor = level.sectors[sector_idx].floor_height;
                    if dest.0 > floor.0 { dest } else { floor }
                } else {
                    dest
                };
                if lastpos - speed < destheight {
                    level.sectors[sector_idx].ceiling_height = destheight;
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

/// Boom `T_VerticalDoor` (`P_DOORS.C:171-190`, `250-269`): manual tagged
/// doors toggle lighting on the line's tag when they finish closing/opening.
/// Reads the line's *current* special because Boom clears D1-open specials and
/// generalized PushOnce specials before the thinker reaches its destination.
fn boom_door_lighting(level: &mut Level, door: DoorThinker, closing: bool) {
    if !level.compat.contains(CompatFlags::BOOM_SPECIALS) || level.boom.compatibility {
        return;
    }
    let Some(line_idx) = door.line else {
        return;
    };
    let Some(line) = level.lines.get(line_idx).copied() else {
        return;
    };
    if line.tag == 0 {
        return;
    }
    let special = line.special;
    let generalized_manual =
        special > crate::boom::GEN_LOCKED_BASE as i16 && (special & 6) == 6;
    let classic_manual = matches!(
        special,
        1 | 31 | 26 | 27 | 28 | 32 | 33 | 34 | 117 | 118
    );
    if !(generalized_manual || classic_manual) {
        return;
    }
    if closing {
        ev_turn_tag_lights_off(level, line_idx);
    } else {
        ev_light_turn_on(level, line_idx, 0);
    }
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
    let boom = level.compat.contains(CompatFlags::BOOM_SPECIALS);
    let door = level.doors[i];

        match door.direction {
            0 => {
                // Waiting at top
                level.doors[i].top_countdown -= 1;
                if level.doors[i].top_countdown == 0 {
                    match door.door_type {
                        DoorType::BlazeRaise | DoorType::GenBlazeRaise => {
                            level.doors[i].direction = -1;
                            let origin = level.sector_sound_origin(door.sector);
                            level.emit_sound(crate::sound::SfxId::Bdcls, origin);
                        }
                        DoorType::Normal | DoorType::GenRaise => {
                            level.doors[i].direction = -1;
                            let origin = level.sector_sound_origin(door.sector);
                            level.emit_sound(crate::sound::SfxId::Dorcls, origin);
                        }
                        DoorType::Close30ThenOpen | DoorType::GenCdO => {
                            level.doors[i].direction = 1;
                            let origin = level.sector_sound_origin(door.sector);
                            level.emit_sound(crate::sound::SfxId::Doropn, origin);
                        }
                        DoorType::GenBlazeCdO => {
                            level.doors[i].direction = 1;
                            let origin = level.sector_sound_origin(door.sector);
                            level.emit_sound(crate::sound::SfxId::Bdopn, origin);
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
                        DoorType::BlazeRaise
                        | DoorType::BlazeClose
                        | DoorType::GenBlazeRaise
                        | DoorType::GenBlazeClose => {
                            level.sectors[door.sector].has_special_data = false;
                            level.doors[i].active = false;
                            // Vanilla bug (`p_doors.c:128-134`): blazing doors play `sfx_bdcls`
                            // a second time when they finish closing. Boom only does this in
                            // compatibility mode (`P_DOORS.C:137-139`).
                            if !boom || level.boom.compatibility {
                                let origin = level.sector_sound_origin(door.sector);
                                level.emit_sound(crate::sound::SfxId::Bdcls, origin);
                            }
                        }
                        DoorType::Normal
                        | DoorType::Close
                        | DoorType::GenRaise
                        | DoorType::GenClose => {
                            level.sectors[door.sector].has_special_data = false;
                            level.doors[i].active = false;
                        }
                        DoorType::Close30ThenOpen => {
                            level.doors[i].direction = 0;
                            level.doors[i].top_countdown = 35 * 30;
                        }
                        DoorType::GenCdO | DoorType::GenBlazeCdO => {
                            level.doors[i].direction = 0;
                            level.doors[i].top_countdown = door.top_wait;
                        }
                        _ => {}
                    }
                    boom_door_lighting(level, door, true);
                } else if res == PlaneResult::Crushed {
                    if !matches!(
                        door.door_type,
                        DoorType::GenClose
                            | DoorType::GenBlazeClose
                            | DoorType::BlazeClose
                            | DoorType::Close
                    ) {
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
                        DoorType::BlazeRaise
                        | DoorType::Normal
                        | DoorType::GenRaise
                        | DoorType::GenBlazeRaise => {
                            level.doors[i].direction = 0;
                            level.doors[i].top_countdown = door.top_wait;
                        }
                        DoorType::Close30ThenOpen
                        | DoorType::BlazeOpen
                        | DoorType::Open
                        | DoorType::GenBlazeOpen
                        | DoorType::GenOpen
                        | DoorType::GenCdO
                        | DoorType::GenBlazeCdO => {
                            level.sectors[door.sector].has_special_data = false;
                            level.doors[i].active = false;
                        }
                        _ => {}
                    }
                    boom_door_lighting(level, door, false);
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
        if level.compat.contains(CompatFlags::BOOM_SPECIALS) {
            // Boom `EV_VerticalDoor` (`P_DOORS.C:497-501`): pushing a door
            // line with no second side plays the "oof" sound and returns 0.
            level.emit_sound(crate::sound::SfxId::Oof, crate::sound::SoundOrigin::Player);
        }
        return;
    };

    // If the sector already has an active door thinker, toggle direction on "raise" doors.
    // Vanilla quirk (`p_doors.c:368`): D1 open doors (`31..=34`, `118`) do NOT return here;
    // they fall through and spawn an additional `DoorThinker` on the same sector!
    if boom_ceiling_blocked(level, sec_idx) {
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
        line: if level.compat.contains(CompatFlags::BOOM_SPECIALS) {
            Some(line_idx)
        } else {
            None
        },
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
pub fn use_special_line_mobj(
    level: &mut Level,
    body: &mut PlayerBody,
    actor_idx: usize,
    line_idx: usize,
    rng: &mut crate::rng::DoomRng,
) -> bool {
    let Some(ld) = level.lines.get(line_idx).copied() else {
        return false;
    };

    if level.compat.contains(CompatFlags::BOOM_SPECIALS)
        && (ld.special as u16) >= crate::boom::GEN_CRUSHER_BASE
    {
        let cards = [false; 6];
        let mut message = None;
        return crate::boom::use_generalized(
            level,
            line_idx,
            false,
            &cards,
            &mut message,
            rng,
        );
    }

    if (ld.flags & doom_wad::map::ML_SECRET) != 0 {
        return false;
    }

    // Boom `P_UseSpecialLine` monster allowlist before `P_CheckTag`.
    if !matches!(ld.special, 1 | 32 | 33 | 34 | 174 | 195 | 209 | 210) {
        return false;
    }
    if level.compat.contains(CompatFlags::BOOM_SPECIALS)
        && !crate::boom::check_tag(level.boom.compatibility, ld.special, ld.tag)
    {
        return false;
    }
    match ld.special {
        174 | 195 => {
            let actor = crate::things::TargetRef::Mobj(actor_idx);
            let ok = crate::specials::ev_teleport_actor(
                level, body, actor, line_idx, 0, rng,
            );
            if ok {
                change_switch_texture(level, line_idx, ld.special == 195);
            }
            return true;
        }
        209 | 210 => {
            let actor = crate::things::TargetRef::Mobj(actor_idx);
            let ok = crate::boom::ev_silent_teleport(
                level, body, actor, line_idx, 0, rng,
            );
            if ok {
                change_switch_texture(level, line_idx, ld.special == 210);
            }
            return true;
        }
        32 | 33 | 34 => {
            // `P_UseSpecialLine` accepts 32/33/34 and calls `EV_VerticalDoor`,
            // which returns early for `!thing->player`, then `P_UseSpecialLine` returns true.
            return true;
        }
        1 => {}
        _ => return false,
    }

    let Some(sec_idx) = ld.back_sector else {
        return true;
    };

    if boom_ceiling_blocked(level, sec_idx) {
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
        line: if level.compat.contains(CompatFlags::BOOM_SPECIALS) {
            Some(line_idx)
        } else {
            None
        },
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
    let line = if level.compat.contains(CompatFlags::BOOM_SPECIALS) {
        Some(line_idx)
    } else {
        None
    };
    ev_do_door_for_tag(level, tag, door_type, line)
}

/// Vanilla `EV_DoDoor` keyed directly by sector tag (used by `A_KeenDie` and `A_BossDeath`).
pub fn ev_do_door_by_tag(level: &mut Level, tag: i16, door_type: DoorType) -> bool {
    ev_do_door_for_tag(level, tag, door_type, None)
}

fn ev_do_door_for_tag(
    level: &mut Level,
    tag: i16,
    door_type: DoorType,
    line: Option<usize>,
) -> bool {
    let matching_sectors = level.find_sectors_by_tag(tag);
    let mut triggered = false;

    for sec_idx in matching_sectors {
        if boom_ceiling_blocked(level, sec_idx) {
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
            // Generalized door variants are spawned by `boom` handlers, never
            // through this vanilla helper; map them compatibly for exhaustiveness.
            DoorType::GenBlazeRaise | DoorType::GenBlazeOpen => (
                1,
                Fixed(VDOORSPEED.0 * 4),
                Fixed(level.find_lowest_ceiling_surrounding(sec_idx).0 - 4 * FRACUNIT),
            ),
            DoorType::GenRaise | DoorType::GenOpen => (
                1,
                VDOORSPEED,
                Fixed(level.find_lowest_ceiling_surrounding(sec_idx).0 - 4 * FRACUNIT),
            ),
            DoorType::GenBlazeClose => (
                -1,
                Fixed(VDOORSPEED.0 * 4),
                Fixed(level.find_lowest_ceiling_surrounding(sec_idx).0 - 4 * FRACUNIT),
            ),
            DoorType::GenClose => (
                -1,
                VDOORSPEED,
                Fixed(level.find_lowest_ceiling_surrounding(sec_idx).0 - 4 * FRACUNIT),
            ),
            DoorType::GenCdO | DoorType::GenBlazeCdO => (
                -1,
                if door_type == DoorType::GenBlazeCdO {
                    Fixed(VDOORSPEED.0 * 4)
                } else {
                    VDOORSPEED
                },
                level.sectors[sec_idx].ceiling_height,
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
            DoorType::GenBlazeRaise | DoorType::GenBlazeOpen => {
                if top_height != level.sectors[sec_idx].ceiling_height {
                    crate::sound::SfxId::Bdopn
                } else {
                    crate::sound::SfxId::None
                }
            }
            DoorType::GenRaise | DoorType::GenOpen => {
                if top_height != level.sectors[sec_idx].ceiling_height {
                    crate::sound::SfxId::Doropn
                } else {
                    crate::sound::SfxId::None
                }
            }
            DoorType::GenBlazeClose => crate::sound::SfxId::Bdcls,
            DoorType::GenClose | DoorType::GenCdO | DoorType::GenBlazeCdO => {
                crate::sound::SfxId::Dorcls
            }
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
            line,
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
        // `P_SpawnDoorCloseIn30` (`doom_og/p_doors.c:505-522`,
        // `boom202/P_DOORS.C:610-628`) does not assign `topwait`, leaving it
        // zero-initialized; after a blocked close it waits forever rather than
        // re-closing after the normal door wait.
        top_wait: 0,
        top_countdown: 30 * 35,
        active: true,
        line: None,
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
        line: None,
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
    rng: &mut crate::rng::DoomRng,
) -> bool {
    if side != 0 {
        return false;
    }
    let special = level.lines[line_idx].special;
    if level.compat.contains(CompatFlags::BOOM_SPECIALS) {
        if (special as u16) >= crate::boom::GEN_CRUSHER_BASE {
            return crate::boom::use_generalized(
                level,
                line_idx,
                true,
                cards,
                message,
                rng,
            );
        }
        let tag = level.lines[line_idx].tag;
        if !crate::boom::check_tag(level.boom.compatibility, special, tag) {
            return false;
        }
    }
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

/// Boom v2.02 `P_UseSpecialLine` switch dispatch (`P_SWITCH.C:221-760`) for
/// cl9 player use. `demo_compatibility` is permanently false, so every
/// switch texture update checks the handler result exactly as Boom does.
fn use_special_line_boom(
    level: &mut Level,
    body: &mut PlayerBody,
    line_idx: usize,
    side: usize,
    rng: &mut crate::rng::DoomRng,
) -> bool {
    if side != 0 {
        return false;
    }
    let special = level.lines[line_idx].special;
    if (special as u16) >= crate::boom::GEN_CRUSHER_BASE {
        let cards = body.cards;
        let mut message = body.message;
        let ret = crate::boom::use_generalized(
            level,
            line_idx,
            true,
            &cards,
            &mut message,
            rng,
        );
        body.message = message;
        return ret;
    }
    let tag = level.lines[line_idx].tag;
    if !crate::boom::check_tag(level.boom.compatibility, special, tag) {
        return false;
    }
    let actor = crate::things::TargetRef::Player(body.player_index);

    macro_rules! sw {
        ($ok:expr, $reuse:expr) => {
            if $ok {
                change_switch_texture(level, line_idx, $reuse);
            }
        };
    }

    match special {
        1 | 26 | 27 | 28 | 31 | 32 | 33 | 34 | 117 | 118 => {
            ev_vertical_door(level, line_idx, &body.cards, &mut body.message);
        }
        7 => sw!(ev_build_stairs(level, line_idx, StairType::Build8), false),
        9 => sw!(ev_do_donut(level, line_idx), false),
        11 => {
            change_switch_texture(level, line_idx, false);
            level.exit_requested = Some(ExitKind::Normal);
        }
        14 => sw!(ev_do_plat(level, line_idx, PlatType::RaiseAndChange, 32), false),
        15 => sw!(ev_do_plat(level, line_idx, PlatType::RaiseAndChange, 24), false),
        18 => sw!(
            ev_do_floor(level, line_idx, FloorType::RaiseFloorToNearest),
            false
        ),
        20 => sw!(
            ev_do_plat(level, line_idx, PlatType::RaiseToNearestAndChange, 0),
            false
        ),
        21 => sw!(
            ev_do_plat(level, line_idx, PlatType::DownWaitUpStay, 0),
            false
        ),
        23 => sw!(
            ev_do_floor(level, line_idx, FloorType::LowerFloorToLowest),
            false
        ),
        29 => sw!(ev_do_door(level, line_idx, DoorType::Normal), false),
        41 => sw!(ev_do_ceiling(level, line_idx, CeilingType::LowerToFloor), false),
        49 => sw!(ev_do_ceiling(level, line_idx, CeilingType::CrushAndRaise), false),
        50 => sw!(ev_do_door(level, line_idx, DoorType::Close), false),
        51 => {
            change_switch_texture(level, line_idx, false);
            level.exit_requested = Some(ExitKind::Secret);
        }
        55 => sw!(
            ev_do_floor(level, line_idx, FloorType::RaiseFloorCrush),
            false
        ),
        71 => sw!(ev_do_floor(level, line_idx, FloorType::TurboLower), false),
        101 => sw!(ev_do_floor(level, line_idx, FloorType::RaiseFloor), false),
        102 => sw!(ev_do_floor(level, line_idx, FloorType::LowerFloor), false),
        103 => sw!(ev_do_door(level, line_idx, DoorType::Open), false),
        111 => sw!(ev_do_door(level, line_idx, DoorType::BlazeRaise), false),
        112 => sw!(ev_do_door(level, line_idx, DoorType::BlazeOpen), false),
        113 => sw!(ev_do_door(level, line_idx, DoorType::BlazeClose), false),
        122 => sw!(ev_do_plat(level, line_idx, PlatType::BlazeDWUS, 0), false),
        127 => sw!(ev_build_stairs(level, line_idx, StairType::Turbo16), false),
        131 => sw!(
            ev_do_floor(level, line_idx, FloorType::RaiseFloorTurbo),
            false
        ),
        133 | 135 | 137 => sw!(
            ev_do_locked_door(
                level,
                line_idx,
                DoorType::BlazeOpen,
                &body.cards,
                &mut body.message
            ),
            false
        ),
        140 => sw!(ev_do_floor(level, line_idx, FloorType::RaiseFloor512), false),

        // Extended S1 switches.
        158 => sw!(
            ev_do_floor(level, line_idx, FloorType::RaiseToTexture),
            false
        ),
        159 => sw!(
            ev_do_floor(level, line_idx, FloorType::LowerAndChange),
            false
        ),
        160 => sw!(
            ev_do_floor(level, line_idx, FloorType::RaiseFloor24AndChange),
            false
        ),
        161 => sw!(ev_do_floor(level, line_idx, FloorType::RaiseFloor24), false),
        162 => sw!(
            ev_do_plat_with_rng(level, line_idx, PlatType::PerpetualRaise, 0, Some(&mut *rng)),
            false
        ),
        163 => {
            ev_stop_plat(level, line_idx);
            change_switch_texture(level, line_idx, false);
        }
        164 => sw!(
            ev_do_ceiling(level, line_idx, CeilingType::FastCrushAndRaise),
            false
        ),
        165 => sw!(
            ev_do_ceiling(level, line_idx, CeilingType::SilentCrushAndRaise),
            false
        ),
        166 => {
            let ok = ev_do_ceiling(level, line_idx, CeilingType::RaiseToHighest)
                || ev_do_floor(level, line_idx, FloorType::LowerFloorToLowest);
            sw!(ok, false);
        }
        167 => sw!(
            ev_do_ceiling(level, line_idx, CeilingType::LowerAndCrush),
            false
        ),
        168 => sw!(ev_ceiling_crush_stop(level, line_idx), false),
        169 => {
            ev_light_turn_on(level, line_idx, 0);
            change_switch_texture(level, line_idx, false);
        }
        170 => {
            ev_light_turn_on(level, line_idx, 35);
            change_switch_texture(level, line_idx, false);
        }
        171 => {
            ev_light_turn_on(level, line_idx, 255);
            change_switch_texture(level, line_idx, false);
        }
        172 => {
            ev_start_light_strobing(level, line_idx, rng);
            change_switch_texture(level, line_idx, false);
        }
        173 => {
            ev_turn_tag_lights_off(level, line_idx);
            change_switch_texture(level, line_idx, false);
        }
        174 => {
            let ok = crate::specials::ev_teleport_actor(
                level, body, actor, line_idx, side, rng,
            );
            sw!(ok, false);
        }
        175 => sw!(
            ev_do_door(level, line_idx, DoorType::Close30ThenOpen),
            false
        ),
        189 => sw!(ev_do_change(level, line_idx, ChangeType::TrigChangeOnly), false),
        203 => sw!(
            ev_do_ceiling(level, line_idx, CeilingType::LowerToLowest),
            false
        ),
        204 => sw!(
            ev_do_ceiling(level, line_idx, CeilingType::LowerToMaxFloor),
            false
        ),
        209 => {
            let ok = crate::boom::ev_silent_teleport(
                level, body, actor, line_idx, side, rng,
            );
            sw!(ok, false);
        }
        241 => sw!(ev_do_change(level, line_idx, ChangeType::NumChangeOnly), false),
        221 => sw!(
            ev_do_floor(level, line_idx, FloorType::LowerFloorToNearest),
            false
        ),
        229 => sw!(ev_do_elevator(level, line_idx, ElevatorType::ElevateUp), false),
        233 => sw!(
            ev_do_elevator(level, line_idx, ElevatorType::ElevateDown),
            false
        ),
        237 => sw!(
            ev_do_elevator(level, line_idx, ElevatorType::ElevateCurrent),
            false
        ),

        // Extended SR switches.
        78 => sw!(ev_do_change(level, line_idx, ChangeType::NumChangeOnly), true),
        176 => sw!(
            ev_do_floor(level, line_idx, FloorType::RaiseToTexture),
            true
        ),
        177 => sw!(
            ev_do_floor(level, line_idx, FloorType::LowerAndChange),
            true
        ),
        178 => sw!(ev_do_floor(level, line_idx, FloorType::RaiseFloor512), true),
        179 => sw!(
            ev_do_floor(level, line_idx, FloorType::RaiseFloor24AndChange),
            true
        ),
        180 => sw!(ev_do_floor(level, line_idx, FloorType::RaiseFloor24), true),
        181 => {
            ev_do_plat_with_rng(level, line_idx, PlatType::PerpetualRaise, 0, Some(&mut *rng));
            change_switch_texture(level, line_idx, true);
        }
        182 => {
            ev_stop_plat(level, line_idx);
            change_switch_texture(level, line_idx, true);
        }
        183 => sw!(
            ev_do_ceiling(level, line_idx, CeilingType::FastCrushAndRaise),
            true
        ),
        184 => sw!(
            ev_do_ceiling(level, line_idx, CeilingType::CrushAndRaise),
            true
        ),
        185 => sw!(
            ev_do_ceiling(level, line_idx, CeilingType::SilentCrushAndRaise),
            true
        ),
        186 => {
            let ok = ev_do_ceiling(level, line_idx, CeilingType::RaiseToHighest)
                || ev_do_floor(level, line_idx, FloorType::LowerFloorToLowest);
            sw!(ok, true);
        }
        187 => sw!(
            ev_do_ceiling(level, line_idx, CeilingType::LowerAndCrush),
            true
        ),
        188 => sw!(ev_ceiling_crush_stop(level, line_idx), true),
        190 => sw!(ev_do_change(level, line_idx, ChangeType::TrigChangeOnly), true),
        191 => sw!(ev_do_donut(level, line_idx), true),
        192 => {
            ev_light_turn_on(level, line_idx, 0);
            change_switch_texture(level, line_idx, true);
        }
        193 => {
            ev_start_light_strobing(level, line_idx, rng);
            change_switch_texture(level, line_idx, true);
        }
        194 => {
            ev_turn_tag_lights_off(level, line_idx);
            change_switch_texture(level, line_idx, true);
        }
        195 => {
            let ok = crate::specials::ev_teleport_actor(
                level, body, actor, line_idx, side, rng,
            );
            sw!(ok, true);
        }
        196 => sw!(
            ev_do_door(level, line_idx, DoorType::Close30ThenOpen),
            true
        ),
        205 => sw!(
            ev_do_ceiling(level, line_idx, CeilingType::LowerToLowest),
            true
        ),
        206 => sw!(
            ev_do_ceiling(level, line_idx, CeilingType::LowerToMaxFloor),
            true
        ),
        210 => {
            let ok = crate::boom::ev_silent_teleport(
                level, body, actor, line_idx, side, rng,
            );
            sw!(ok, true);
        }
        211 => sw!(
            ev_do_plat(level, line_idx, PlatType::ToggleUpDn, 0),
            true
        ),
        222 => sw!(
            ev_do_floor(level, line_idx, FloorType::LowerFloorToNearest),
            true
        ),
        230 => sw!(ev_do_elevator(level, line_idx, ElevatorType::ElevateUp), true),
        234 => sw!(
            ev_do_elevator(level, line_idx, ElevatorType::ElevateDown),
            true
        ),
        238 => sw!(
            ev_do_elevator(level, line_idx, ElevatorType::ElevateCurrent),
            true
        ),
        258 => sw!(ev_build_stairs(level, line_idx, StairType::Build8), true),
        259 => sw!(ev_build_stairs(level, line_idx, StairType::Turbo16), true),

        // Repeatable buttons (same as Boom's non-inner switch cases).
        42 => sw!(ev_do_door(level, line_idx, DoorType::Close), true),
        43 => sw!(ev_do_ceiling(level, line_idx, CeilingType::LowerToFloor), true),
        45 => sw!(ev_do_floor(level, line_idx, FloorType::LowerFloor), true),
        60 => sw!(
            ev_do_floor(level, line_idx, FloorType::LowerFloorToLowest),
            true
        ),
        61 => sw!(ev_do_door(level, line_idx, DoorType::Open), true),
        62 => sw!(
            ev_do_plat(level, line_idx, PlatType::DownWaitUpStay, 1),
            true
        ),
        63 => sw!(ev_do_door(level, line_idx, DoorType::Normal), true),
        64 => sw!(ev_do_floor(level, line_idx, FloorType::RaiseFloor), true),
        65 => sw!(
            ev_do_floor(level, line_idx, FloorType::RaiseFloorCrush),
            true
        ),
        66 => sw!(ev_do_plat(level, line_idx, PlatType::RaiseAndChange, 24), true),
        67 => sw!(ev_do_plat(level, line_idx, PlatType::RaiseAndChange, 32), true),
        68 => sw!(
            ev_do_plat(level, line_idx, PlatType::RaiseToNearestAndChange, 0),
            true
        ),
        69 => sw!(
            ev_do_floor(level, line_idx, FloorType::RaiseFloorToNearest),
            true
        ),
        70 => sw!(ev_do_floor(level, line_idx, FloorType::TurboLower), true),
        114 => sw!(ev_do_door(level, line_idx, DoorType::BlazeRaise), true),
        115 => sw!(ev_do_door(level, line_idx, DoorType::BlazeOpen), true),
        116 => sw!(ev_do_door(level, line_idx, DoorType::BlazeClose), true),
        123 => sw!(ev_do_plat(level, line_idx, PlatType::BlazeDWUS, 0), true),
        132 => sw!(
            ev_do_floor(level, line_idx, FloorType::RaiseFloorTurbo),
            true
        ),
        99 | 134 | 136 => sw!(
            ev_do_locked_door(
                level,
                line_idx,
                DoorType::BlazeOpen,
                &body.cards,
                &mut body.message
            ),
            true
        ),
        138 => {
            ev_light_turn_on(level, line_idx, 255);
            change_switch_texture(level, line_idx, true);
        }
        139 => {
            ev_light_turn_on(level, line_idx, 35);
            change_switch_texture(level, line_idx, true);
        }
        _ => {}
    }
    true
}

/// Boom `P_UseLines` first `P_PathTraverse` (`PTR_UseTraverse`,
/// `P_MAP.C:1352-1390`). Returns `true` when traversal reached the end (which
/// triggers the second `PTR_NoWayTraverse` pass).
fn use_traverse_boom(
    body: &mut PlayerBody,
    level: &mut Level,
    x1: Fixed,
    y1: Fixed,
    x2: Fixed,
    y2: Fixed,
    rng: &mut crate::rng::DoomRng,
) -> bool {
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
                // Can't use through a wall (`PTR_UseTraverse` -> `sfx_noway`).
                level.emit_sound(
                    crate::sound::SfxId::Noway,
                    crate::sound::SoundOrigin::Player,
                );
                return false;
            }
            continue;
        }

        let side = point_on_line_side(body.x, body.y, &ld);
        use_special_line_boom(level, body, inc.line_idx, side, rng);
        // cl9 has `demo_compatibility == false`; only ML_PASSUSE allows use to
        // continue past a special line.
        if (level.lines[inc.line_idx].flags & doom_wad::map::ML_PASSUSE) == 0 {
            return false;
        }
    }
    true
}

/// Boom `P_UseLines` second `P_PathTraverse` (`PTR_NoWayTraverse`,
/// `P_MAP.C:1399-1412`). Returns `false` if a blocking linedef should play
/// `sfx_noway`.
fn noway_traverse_boom(body: &PlayerBody, level: &mut Level, x1: Fixed, y1: Fixed, x2: Fixed, y2: Fixed) -> bool {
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
        let continues = if ld.special != 0 {
            true // ignore specials
        } else if (ld.flags & doom_wad::map::ML_BLOCKING) != 0 {
            false // always blocking
        } else {
            let opening = level.line_opening(&ld);
            !(opening.openrange.0 <= 0
                || opening.openbottom > body.z + Fixed(24 * FRACUNIT)
                || opening.opentop < body.z + body.height)
        };
        if !continues {
            return false;
        }
    }
    true
}

/// Vanilla `P_UseLines` + `PTR_UseTraverse` (`p_map.c`), with Boom's
/// `ML_PASSUSE`/`PTR_NoWayTraverse` behavior gated for cl9.
pub fn use_lines(body: &mut PlayerBody, level: &mut Level, rng: &mut crate::rng::DoomRng) {
    let x1 = body.x;
    let y1 = body.y;
    let x2 = Fixed(x1.0.wrapping_add((USERANGE >> FRACBITS) * fine_cosine(body.angle).0));
    let y2 = Fixed(y1.0.wrapping_add((USERANGE >> FRACBITS) * fine_sine(body.angle).0));

    if level.compat.contains(CompatFlags::BOOM_MOVE) {
        // Boom `P_UseLines` (`P_MAP.C:1419-1447`): first traverse performs use
        // actions; only if it completes does the second pass look for a
        // blocking wall to play `sfx_noway`.
        if use_traverse_boom(body, level, x1, y1, x2, y2, rng)
            && !noway_traverse_boom(body, level, x1, y1, x2, y2)
        {
            level.emit_sound(
                crate::sound::SfxId::Noway,
                crate::sound::SoundOrigin::Player,
            );
        }
        return;
    }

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
        use_special_line(
            level,
            inc.line_idx,
            side,
            &body.cards,
            &mut body.message,
            rng,
        );
        return;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boom::{BoomOptions, BoomState};
    use crate::compat::BOOM_LEVEL_BASE;
    use crate::game_tables::GameTables;
    use crate::player::NetGameConfig;
    use crate::rng::DoomRng;
    use doom_wad::map::{MapLumps, MapSector, MapSubsector};

    #[test]
    fn door_close_in_30_keeps_zero_top_wait() {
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
        spawn_door_close_in_30(&mut level, 0);
        assert_eq!(level.doors.len(), 1);
        let door = level.doors[0];
        assert_eq!(door.direction, 0);
        assert_eq!(door.top_wait, 0);
        assert_eq!(door.top_countdown, 30 * 35);
    }
}
