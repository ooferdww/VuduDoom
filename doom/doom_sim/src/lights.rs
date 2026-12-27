use doom_wad::map::ML_TWOSIDED;

use crate::boom::PrClass;
use crate::compat::CompatFlags;
use crate::level::Level;
use crate::rng::DoomRng;

pub const STROBEBRIGHT: i32 = 5;
pub const FASTDARK: i32 = 15;
pub const SLOWDARK: i32 = 35;
pub const GLOWSPEED: i16 = 8;

/// Vanilla sector lighting thinkers (`p_lights.c`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightThinker {
    FireFlicker {
        sector: usize,
        count: i32,
        maxlight: i16,
        minlight: i16,
    },
    LightFlash {
        sector: usize,
        count: i32,
        maxlight: i16,
        minlight: i16,
        maxtime: i32,
        mintime: i32,
    },
    StrobeFlash {
        sector: usize,
        count: i32,
        minlight: i16,
        maxlight: i16,
        darktime: i32,
        brighttime: i32,
    },
    Glow {
        sector: usize,
        minlight: i16,
        maxlight: i16,
        direction: i8,
    },
}

/// Vanilla `P_FindMinSurroundingLight` (`p_spec.c`).
fn find_min_surrounding_light(level: &Level, sec_idx: usize, max: i16) -> i16 {
    let mut min = max;
    for &li in &level.sectors[sec_idx].lines {
        let ld = &level.lines[li];
        if (ld.flags & ML_TWOSIDED) == 0 {
            continue;
        }
        let other = if ld.front_sector == Some(sec_idx) {
            ld.back_sector
        } else if ld.back_sector == Some(sec_idx) {
            ld.front_sector
        } else {
            None
        };
        if let Some(o) = other {
            let light = level.sectors[o].light_level;
            if light < min {
                min = light;
            }
        }
    }
    min
}

/// Vanilla `P_SpawnSpecials` sector lighting loop (`p_spec.c` / `p_lights.c`).
pub fn spawn_sector_light_specials(level: &mut Level, rng: &mut DoomRng) {
    let boom = level.compat.contains(CompatFlags::BOOM_LOADING);
    let num_sectors = level.sectors.len();
    for sec_idx in 0..num_sectors {
        let special = level.sectors[sec_idx].special;
        if special == 0 {
            continue;
        }
        // Boom `P_SpawnSpecials` dispatches on `special & 31` and light
        // constructors clear only those low bits, preserving Boom extended
        // flags (`SECRET_MASK`, damage, friction, push). Vanilla keeps its
        // exact full-value match and `special = 0` behavior.
        let kind = if boom { special & 31 } else { special };
        match kind {
            1 => {
                // `P_SpawnLightFlash`
                let maxlight = level.sectors[sec_idx].light_level;
                let minlight = find_min_surrounding_light(level, sec_idx, maxlight);
                if boom {
                    level.sectors[sec_idx].special &= !31;
                } else {
                    level.sectors[sec_idx].special = 0;
                }
                let maxtime = 64;
                let mintime = 7;
                let count = ((level.p_random(rng, PrClass::PrLights) as i32) & maxtime) + 1;
                let light_idx = level.lights.len();
                level.lights.push(LightThinker::LightFlash {
                    sector: sec_idx,
                    count,
                    maxlight,
                    minlight,
                    maxtime,
                    mintime,
                });
                level.thinker_order.push(crate::level::ThinkerRef::Light(light_idx));
            }
            2 => {
                // `P_SpawnStrobeFlash(sec, FASTDARK, 0)`
                spawn_strobe_flash(level, sec_idx, FASTDARK, false, rng);
            }
            3 => {
                // `P_SpawnStrobeFlash(sec, SLOWDARK, 0)`
                spawn_strobe_flash(level, sec_idx, SLOWDARK, false, rng);
            }
            4 => {
                // `P_SpawnStrobeFlash(sec, FASTDARK, 0); sec->special = 4;`
                spawn_strobe_flash(level, sec_idx, FASTDARK, false, rng);
                if boom {
                    // Boom `P_SPEC.C:2436`: `special |= 3 << DAMAGE_SHIFT`.
                    level.sectors[sec_idx].special |= 3 << 5;
                } else {
                    level.sectors[sec_idx].special = 4;
                }
            }
            8 => {
                // `P_SpawnGlowingLight` (`p_lights.c:341-356`)
                let maxlight = level.sectors[sec_idx].light_level;
                let minlight = find_min_surrounding_light(level, sec_idx, maxlight);
                if boom {
                    level.sectors[sec_idx].special &= !31;
                } else {
                    level.sectors[sec_idx].special = 0;
                }
                let light_idx = level.lights.len();
                level.lights.push(LightThinker::Glow {
                    sector: sec_idx,
                    minlight,
                    maxlight,
                    direction: -1,
                });
                level.thinker_order.push(crate::level::ThinkerRef::Light(light_idx));
            }
            9 => {
                // Secret sector (`p_spec.c:1303-1306`). Boom computes
                // `totalsecret` from sector flags when the level loads
                // (`P_SpawnSpecials` top-level `SECRET_MASK`/`special < 32`
                // checks), so the legacy `total_secrets` counter is only
                // maintained for Vanilla compatibility paths.
                if !boom {
                    level.total_secrets += 1;
                }
            }
            10 => {
                // Door closes 30 seconds after level start (`p_spec.c:1308-1311`)
                crate::doors::spawn_door_close_in_30(level, sec_idx);
            }
            12 => {
                // `P_SpawnStrobeFlash(sec, SLOWDARK, 1)`
                spawn_strobe_flash(level, sec_idx, SLOWDARK, true, rng);
            }
            13 => {
                // `P_SpawnStrobeFlash(sec, FASTDARK, 1)`
                spawn_strobe_flash(level, sec_idx, FASTDARK, true, rng);
            }
            14 => {
                // Door opens 5 minutes after level start (`p_spec.c:1323-1326`)
                crate::doors::spawn_door_raise_in_5_mins(level, sec_idx);
            }
            17 => {
                // `P_SpawnFireFlicker`
                let maxlight = level.sectors[sec_idx].light_level;
                let minlight = find_min_surrounding_light(level, sec_idx, maxlight) + 16;
                if boom {
                    level.sectors[sec_idx].special &= !31;
                } else {
                    level.sectors[sec_idx].special = 0;
                }
                let light_idx = level.lights.len();
                level.lights.push(LightThinker::FireFlicker {
                    sector: sec_idx,
                    count: 4,
                    maxlight,
                    minlight,
                });
                level.thinker_order.push(crate::level::ThinkerRef::Light(light_idx));
            }
            _ => {}
        }
    }
}

fn spawn_strobe_flash(
    level: &mut Level,
    sec_idx: usize,
    fast_or_slow: i32,
    in_sync: bool,
    rng: &mut DoomRng,
) {
    let maxlight = level.sectors[sec_idx].light_level;
    let mut minlight = find_min_surrounding_light(level, sec_idx, maxlight);
    if minlight == maxlight {
        minlight = 0;
    }
    if level.compat.contains(CompatFlags::BOOM_LOADING) {
        level.sectors[sec_idx].special &= !31;
    } else {
        level.sectors[sec_idx].special = 0;
    }
    let count = if !in_sync {
        ((level.p_random(rng, PrClass::PrLights) as i32) & 7) + 1
    } else {
        1
    };
    let light_idx = level.lights.len();
    level.lights.push(LightThinker::StrobeFlash {
        sector: sec_idx,
        count,
        minlight,
        maxlight,
        darktime: fast_or_slow,
        brighttime: STROBEBRIGHT,
    });
    level.thinker_order.push(crate::level::ThinkerRef::Light(light_idx));
}

/// Step a single sector light thinker by one tic (`T_FireFlicker`, `T_LightFlash`, `T_StrobeFlash`, `T_Glow`).
pub fn tick_single_light_thinker(level: &mut Level, i: usize, rng: &mut DoomRng) {
    if i >= level.lights.len() {
        return;
    }
    let mut light = level.lights[i];
    match &mut light {
            LightThinker::FireFlicker {
                sector,
                count,
                maxlight,
                minlight,
            } => {
                *count -= 1;
                if *count == 0 {
                    let amount = (((level.p_random(rng, PrClass::PrLights) as i32) & 3) * 16) as i16;
                    let cur = level.sectors[*sector].light_level;
                    if cur - amount < *minlight {
                        level.sectors[*sector].light_level = *minlight;
                    } else {
                        level.sectors[*sector].light_level = *maxlight - amount;
                    }
                    *count = 4;
                }
            }
            LightThinker::LightFlash {
                sector,
                count,
                maxlight,
                minlight,
                maxtime,
                mintime,
            } => {
                *count -= 1;
                if *count == 0 {
                    if level.sectors[*sector].light_level == *maxlight {
                        level.sectors[*sector].light_level = *minlight;
                        *count = ((level.p_random(rng, PrClass::PrLights) as i32) & *mintime) + 1;
                    } else {
                        level.sectors[*sector].light_level = *maxlight;
                        *count = ((level.p_random(rng, PrClass::PrLights) as i32) & *maxtime) + 1;
                    }
                }
            }
            LightThinker::StrobeFlash {
                sector,
                count,
                minlight,
                maxlight,
                darktime,
                brighttime,
            } => {
                *count -= 1;
                if *count == 0 {
                    if level.sectors[*sector].light_level == *minlight {
                        level.sectors[*sector].light_level = *maxlight;
                        *count = *brighttime;
                    } else {
                        level.sectors[*sector].light_level = *minlight;
                        *count = *darktime;
                    }
                }
            }
            LightThinker::Glow {
                sector,
                minlight,
                maxlight,
                direction,
            } => match *direction {
                -1 => {
                    level.sectors[*sector].light_level -= GLOWSPEED;
                    if level.sectors[*sector].light_level <= *minlight {
                        level.sectors[*sector].light_level += GLOWSPEED;
                        *direction = 1;
                    }
                }
                _ => {
                    level.sectors[*sector].light_level += GLOWSPEED;
                    if level.sectors[*sector].light_level >= *maxlight {
                        level.sectors[*sector].light_level -= GLOWSPEED;
                        *direction = -1;
                    }
                }
            },
        }
        level.lights[i] = light;
}

/// Vanilla `EV_StartLightStrobing` (`p_lights.c:215`): linedef special 17.
pub fn ev_start_light_strobing(level: &mut Level, line_idx: usize, rng: &mut DoomRng) {
    let tag = level.lines[line_idx].tag;
    let matching = level.find_sectors_by_tag(tag);
    let boom = level.compat.contains(CompatFlags::BOOM_SPECIALS);
    for sec_idx in matching {
        // Boom v2.02's light spawners never assign `sector->lightingdata`, so
        // the `P_SectorActive(lighting_special, sec)` check in
        // `EV_StartLightStrobing` always returns false and a new strobe is
        // started even when a lighting thinker already exists. Vanilla keeps
        // its `specialdata` check.
        if !boom && level.sectors[sec_idx].has_special_data {
            continue;
        }
        spawn_strobe_flash(level, sec_idx, SLOWDARK, false, rng);
    }
}

/// Vanilla `EV_TurnTagLightsOff` (`p_lights.c:236`): sets tagged sectors to min adjacent light.
pub fn ev_turn_tag_lights_off(level: &mut Level, line_idx: usize) {
    let tag = level.lines[line_idx].tag;
    let matching = level.find_sectors_by_tag(tag);
    for sec_idx in matching {
        let cur = level.sectors[sec_idx].light_level;
        let min = find_min_surrounding_light(level, sec_idx, cur);
        level.sectors[sec_idx].light_level = min;
    }
}

/// Vanilla `EV_LightTurnOn` (`p_lights.c:267-306`): if `bright == 0`, computes max adjacent
/// light on the first tagged sector and reuses it for all subsequent tagged sectors.
pub fn ev_light_turn_on(level: &mut Level, line_idx: usize, mut bright: i16) {
    let tag = level.lines[line_idx].tag;
    let matching = level.find_sectors_by_tag(tag);
    // Boom `P_LIGHTS.C:378-421`: with `compatibility == false` each tagged
    // sector searches its own maximum neighbor light; only compatibility mode
    // reuses the first sector's result. cl2-4 keep the Vanilla/legacy path.
    let boom_per_sector = level.compat.contains(CompatFlags::BOOM_SPECIALS)
        && !level.boom.compatibility;
    for sec_idx in matching {
        let mut tbright = bright;
        if bright == 0 {
            let mut max_light = 0i16;
            for &li in &level.sectors[sec_idx].lines {
                let ld = &level.lines[li];
                if (ld.flags & ML_TWOSIDED) == 0 {
                    continue;
                }
                let other = if ld.front_sector == Some(sec_idx) {
                    ld.back_sector
                } else if ld.back_sector == Some(sec_idx) {
                    ld.front_sector
                } else {
                    None
                };
                if let Some(o) = other {
                    let l = level.sectors[o].light_level;
                    if l > max_light {
                        max_light = l;
                    }
                }
            }
            tbright = max_light;
            if !boom_per_sector {
                bright = tbright;
            }
        }
        level.sectors[sec_idx].light_level = tbright;
    }
}
