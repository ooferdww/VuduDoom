//! Vanilla wall switch texture toggling (`p_switch.c` and `p_spec.c:1128-1154`).

use crate::compat::CompatFlags;
use crate::level::Level;
use doom_wad::map::NO_INDEX;
use doom_wad::stack::WadStack;

/// 1 second in tics (`BUTTONTIME` in `p_spec.h`).
pub const BUTTONTIME: i32 = 35;
/// Maximum simultaneous timed buttons (`MAXBUTTONS` in `p_spec.h`).
pub const MAXBUTTONS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitchWhere {
    Top,
    Middle,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Button {
    pub line: usize,
    pub where_tex: SwitchWhere,
    pub orig_tex: [u8; 8],
    pub timer: i32,
}

/// Complete Vanilla `alphSwitchList` (`p_switch.c:48-95`): 40 `SW1*` <-> `SW2*` pairs.
const SWITCH_PAIRS: &[(&[u8], &[u8])] = &[
    // Doom shareware episode 1
    (b"SW1BRCOM", b"SW2BRCOM"),
    (b"SW1BRN1", b"SW2BRN1"),
    (b"SW1BRN2", b"SW2BRN2"),
    (b"SW1BRNGN", b"SW2BRNGN"),
    (b"SW1BROWN", b"SW2BROWN"),
    (b"SW1COMM", b"SW2COMM"),
    (b"SW1COMP", b"SW2COMP"),
    (b"SW1DIRT", b"SW2DIRT"),
    (b"SW1EXIT", b"SW2EXIT"),
    (b"SW1GRAY", b"SW2GRAY"),
    (b"SW1GRAY1", b"SW2GRAY1"),
    (b"SW1METAL", b"SW2METAL"),
    (b"SW1PIPE", b"SW2PIPE"),
    (b"SW1SLAD", b"SW2SLAD"),
    (b"SW1STARG", b"SW2STARG"),
    (b"SW1STON1", b"SW2STON1"),
    (b"SW1STON2", b"SW2STON2"),
    (b"SW1STONE", b"SW2STONE"),
    (b"SW1STRTN", b"SW2STRTN"),
    // Doom registered episodes 2 & 3
    (b"SW1BLUE", b"SW2BLUE"),
    (b"SW1CMT", b"SW2CMT"),
    (b"SW1GARG", b"SW2GARG"),
    (b"SW1GSTON", b"SW2GSTON"),
    (b"SW1HOT", b"SW2HOT"),
    (b"SW1LION", b"SW2LION"),
    (b"SW1SATYR", b"SW2SATYR"),
    (b"SW1SKIN", b"SW2SKIN"),
    (b"SW1VINE", b"SW2VINE"),
    (b"SW1WOOD", b"SW2WOOD"),
    // Doom II
    (b"SW1PANEL", b"SW2PANEL"),
    (b"SW1ROCK", b"SW2ROCK"),
    (b"SW1MET2", b"SW2MET2"),
    (b"SW1WDMET", b"SW2WDMET"),
    (b"SW1BRIK", b"SW2BRIK"),
    (b"SW1MOD1", b"SW2MOD1"),
    (b"SW1ZIM", b"SW2ZIM"),
    (b"SW1STON6", b"SW2STON6"),
    (b"SW1TEK", b"SW2TEK"),
    (b"SW1MARB", b"SW2MARB"),
    (b"SW1SKULL", b"SW2SKULL"),
];

fn to_name8(s: &[u8]) -> [u8; 8] {
    let mut out = [0u8; 8];
    for (i, &b) in s.iter().take(8).enumerate() {
        if b == 0 {
            break;
        }
        out[i] = b.to_ascii_uppercase();
    }
    out
}

/// Boom's built-in `SWITCHES` predef list (`boom202/INFO.C` `switches` /
/// `DEFSWANI.DAT`): first 19 pairs episode 1 (shareware), next 10 episode 2
/// (registered/retail DOOM), last 11 episode 3 (DOOM II).
fn boom_default_switch_pairs(episode: i16) -> Vec<([u8; 8], [u8; 8])> {
    SWITCH_PAIRS
        .iter()
        .enumerate()
        .filter_map(|(i, &(a, b))| {
            let pair_episode: i16 = if i < 19 {
                1
            } else if i < 29 {
                2
            } else {
                3
            };
            (pair_episode <= episode).then(|| (to_name8(a), to_name8(b)))
        })
        .collect()
}

/// Parse a packed `SWITCHES` lump (`switchlist_t`: `char name1[9]`,
/// `char name2[9]`, little-endian `i16 episode`; 20 bytes per record) using
/// Boom `P_InitSwitchList`'s signed episode filter and episode-0 terminator.
pub fn parse_boom_switch_pairs(data: &[u8], episode: i16) -> Vec<([u8; 8], [u8; 8])> {
    let mut out = Vec::new();
    for rec in data.chunks_exact(20) {
        let rec_episode = i16::from_le_bytes([rec[18], rec[19]]);
        if rec_episode <= episode {
            if rec_episode == 0 {
                break;
            }
            out.push((to_name8(&rec[0..9]), to_name8(&rec[9..18])));
        }
    }
    out
}

/// Boom `P_InitSwitchList`: use the last `SWITCHES` lump in the WAD stack if
/// present, otherwise Boom's built-in default table.
pub fn load_boom_switch_pairs(stack: &WadStack, episode: i16) -> Vec<([u8; 8], [u8; 8])> {
    match stack.lump_data_by_name("SWITCHES") {
        Some(data) => parse_boom_switch_pairs(data, episode),
        None => boom_default_switch_pairs(episode),
    }
}

/// Vanilla `P_StartButton` (`p_switch.c:155-190`).
fn start_button(level: &mut Level, line_idx: usize, where_tex: SwitchWhere, orig_tex: [u8; 8]) {
    if level.buttons.iter().any(|b| b.timer > 0 && b.line == line_idx) {
        return;
    }
    if level.buttons.len() < MAXBUTTONS {
        level.buttons.push(Button {
            line: line_idx,
            where_tex,
            orig_tex,
            timer: BUTTONTIME,
        });
    }
}

/// Vanilla `P_ChangeSwitchTexture` (`p_switch.c:201-263`).
pub fn change_switch_texture(level: &mut Level, line_idx: usize, use_again: bool) {
    if !use_again {
        level.lines[line_idx].special = 0;
    }

    let top = level.lines[line_idx].front_top_tex;
    let mid = level.lines[line_idx].front_mid_tex;
    let bot = level.lines[line_idx].front_bot_tex;
    let norm_top = to_name8(&top);
    let norm_mid = to_name8(&mid);
    let norm_bot = to_name8(&bot);

    // Vanilla `P_ChangeSwitchTexture` (`p_switch.c:224-262`): outer loop iterates
    // `switchlist` in order and checks `top`, `mid`, `bot` inside. cl9 uses
    // the Boom `SWITCHES` table (default superset if the loader was bypassed).
    let boom = level.compat.contains(CompatFlags::BOOM_BASE);
    let pairs: Vec<([u8; 8], [u8; 8])> = if boom {
        match &level.boom_switch_pairs {
            Some(pairs) => pairs.clone(),
            None => boom_default_switch_pairs(3),
        }
    } else {
        SWITCH_PAIRS.iter().map(|&(a, b)| (to_name8(a), to_name8(b))).collect()
    };
    let mut changed = false;
    for (na, nb) in pairs {
        for (src, dst) in [(na, nb), (nb, na)] {
            if norm_top == src {
                level.lines[line_idx].front_top_tex = dst;
                changed = true;
                if use_again {
                    start_button(level, line_idx, SwitchWhere::Top, top);
                }
                break;
            } else if norm_mid == src {
                level.lines[line_idx].front_mid_tex = dst;
                changed = true;
                if use_again {
                    start_button(level, line_idx, SwitchWhere::Middle, mid);
                }
                break;
            } else if norm_bot == src {
                level.lines[line_idx].front_bot_tex = dst;
                changed = true;
                if use_again {
                    start_button(level, line_idx, SwitchWhere::Bottom, bot);
                }
                break;
            }
        }
        if changed {
            break;
        }
    }
    if changed {
        // Keep the full SideDef storage in sync with the runtime front-line fields.
        let line = level.lines[line_idx];
        if line.sidenum[0] != NO_INDEX {
            if let Some(side) = level.sides.get_mut(line.sidenum[0] as usize) {
                side.top_tex = line.front_top_tex;
                side.bottom_tex = line.front_bot_tex;
                side.mid_tex = line.front_mid_tex;
            }
        }
        let sfx = if boom {
            // Boom `P_ChangeSwitchTexture` (`P_SWITCH.C:154-165`) clears the
            // special before this test, so a one-shot exit switch plays
            // `swtchn` unless `line->special == 11` still remains.
            if level.lines[line_idx].special == 11 {
                crate::sound::SfxId::Swtchx
            } else {
                crate::sound::SfxId::Swtchn
            }
        } else if level.exit_requested.is_some() {
            crate::sound::SfxId::Swtchx
        } else {
            crate::sound::SfxId::Swtchn
        };
        if let Some(sec_idx) = level.lines[line_idx].front_sector {
            let origin = level.sector_sound_origin(sec_idx);
            level.emit_sound(sfx, origin);
        } else {
            level.emit_sound(sfx, crate::sound::SoundOrigin::Global);
        }
    }
}

/// Vanilla `P_UpdateSpecials` button countdown (`p_spec.c:1128-1154`).
pub fn tick_buttons(level: &mut Level) {
    let mut i = 0;
    while i < level.buttons.len() {
        level.buttons[i].timer -= 1;
        if level.buttons[i].timer <= 0 {
            let btn = level.buttons.swap_remove(i);
            let restored = if let Some(line) = level.lines.get_mut(btn.line) {
                match btn.where_tex {
                    SwitchWhere::Top => line.front_top_tex = btn.orig_tex,
                    SwitchWhere::Middle => line.front_mid_tex = btn.orig_tex,
                    SwitchWhere::Bottom => line.front_bot_tex = btn.orig_tex,
                }
                Some((line.sidenum[0], line.front_sector))
            } else {
                None
            };
            if let Some((sidenum0, front_sec)) = restored {
                if sidenum0 != NO_INDEX {
                    if let (Some(line), Some(side)) = (
                        level.lines.get(btn.line),
                        level.sides.get_mut(sidenum0 as usize),
                    ) {
                        side.top_tex = line.front_top_tex;
                        side.bottom_tex = line.front_bot_tex;
                        side.mid_tex = line.front_mid_tex;
                    }
                }
                let origin = front_sec
                    .map(|s| level.sector_sound_origin(s))
                    .unwrap_or(crate::sound::SoundOrigin::Global);
                level.emit_sound(crate::sound::SfxId::Swtchn, origin);
            }
        } else {
            i += 1;
        }
    }
}
