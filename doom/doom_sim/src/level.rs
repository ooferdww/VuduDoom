use std::collections::HashMap;

use doom_wad::map::{normalize_name8, MapLumps, ML_TWOSIDED, NF_SUBSECTOR};
use doom_wad::stack::WadStack;

use crate::compat::{CompatFlags, ULTIMATE_DOOM_BASE};
use crate::doors::DoorThinker;
use crate::fixed::{Fixed, FRACBITS, FRACUNIT};
use crate::game_tables::GameTables;
use crate::info::MobjType;
use crate::intermission::ExitKind;
use crate::lights::{spawn_sector_light_specials, LightThinker};
use crate::rng::DoomRng;
use crate::specials::{CeilingThinker, FloorThinker, PlatThinker};
use crate::switches::Button;
use crate::weapons::{Missile, Puff};
use crate::things::{
    MapThingSpawn, Mobj, TargetRef, MF_AMBUSH, MF_CORPSE, MF_COUNTKILL, MF_DROPOFF, MF_FLOAT,
    MF_NOBLOCKMAP, MF_NOGRAVITY, MF_NOSECTOR, MF_SHOOTABLE, MF_SKULLFLY, MF_SOLID,
    MF_SPAWNCEILING,
};
use crate::tables::{slope_div, tan_to_angle, ANG180, ANG270, ANG45, ANG90};

pub const BOXTOP: usize = 0;
pub const BOXBOTTOM: usize = 1;
pub const BOXLEFT: usize = 2;
pub const BOXRIGHT: usize = 3;

pub const MAPBLOCKSHIFT: i32 = FRACBITS + 7; // 128-unit map blocks
pub const MAPBLOCKSIZE: i32 = 128 * FRACUNIT;
pub const MAPBTOFRAC: i32 = MAPBLOCKSHIFT - FRACBITS; // 7

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlopeType {
    Horizontal,
    Vertical,
    Positive,
    Negative,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Vertex {
    pub x: Fixed,
    pub y: Fixed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sector {
    pub floor_height: Fixed,
    pub ceiling_height: Fixed,
    pub light_level: i16,
    pub special: i16,
    pub tag: i16,
    pub floor_pic: [u8; 8],
    /// Actual ceiling flat name (Vanilla `sector_t.ceilingpic` identity).
    pub ceiling_pic: [u8; 8],
    pub ceiling_is_sky: bool,
    pub has_special_data: bool,
    pub lines: Vec<usize>,
    pub soundtarget: Option<TargetRef>,
    pub soundtraversed: i32,
    pub validcount: u32,
    pub thinglist: Option<usize>,
    pub blockbox: [i32; 4],
}

/// Entry in `Level::thinker_order` preserving Vanilla `thinkercap` FIFO execution order (`p_tick.c`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThinkerRef {
    Player(usize),
    Mobj(usize),
    Door(usize),
    Floor(usize),
    Plat(usize),
    Ceiling(usize),
    Light(usize),
    Missile(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SideDef {
    pub texture_offset: Fixed,
    pub row_offset: Fixed,
    pub top_tex: [u8; 8],
    pub bottom_tex: [u8; 8],
    pub mid_tex: [u8; 8],
    pub sector: usize,
}

/// Vanilla `skyflatnum`/`R_FlatNumForName("F_SKY1")` match: WAD flat names are
/// case-insensitive (`W_CheckNumForName` uses `strncasecmp`), so PWADs that
/// author sector flats as `f_sky1` still mean the sky flat.
#[inline]
pub fn is_sky_flat(name: &[u8; 8]) -> bool {
    normalize_name8(name) == *b"F_SKY1\0\0"
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineDef {
    pub v1: Vertex,
    pub v2: Vertex,
    pub dx: Fixed,
    pub dy: Fixed,
    pub flags: u16,
    pub special: i16,
    pub tag: i16,
    pub slopetype: SlopeType,
    pub bbox: [Fixed; 4],
    pub front_sector: Option<usize>,
    pub back_sector: Option<usize>,
    pub front_top_tex: [u8; 8],
    pub front_mid_tex: [u8; 8],
    pub front_bot_tex: [u8; 8],
    pub back_top_tex: [u8; 8],
    pub back_mid_tex: [u8; 8],
    pub back_bot_tex: [u8; 8],
    /// Vanilla `linedef_t.sidenum[2]` (`-1` = absent side).
    pub sidenum: [i16; 2],
    pub valid_count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seg {
    pub linedef: usize,
    pub front_sector: usize,
    pub back_sector: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Subsector {
    pub sector: usize,
    pub num_segs: usize,
    pub first_seg: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Node {
    pub x: Fixed,
    pub y: Fixed,
    pub dx: Fixed,
    pub dy: Fixed,
    pub bbox: [[Fixed; 4]; 2],
    pub children: [u16; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DivLine {
    pub x: Fixed,
    pub y: Fixed,
    pub dx: Fixed,
    pub dy: Fixed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineOpening {
    pub opentop: Fixed,
    pub openbottom: Fixed,
    pub openrange: Fixed,
    pub lowfloor: Fixed,
}

#[derive(Debug, Clone)]
pub struct Blockmap {
    pub orgx: Fixed,
    pub orgy: Fixed,
    pub width: i32,
    pub height: i32,
    lump: Vec<i16>,
}

impl Blockmap {
    pub fn parse(raw: &[u8]) -> Option<Self> {
        if raw.len() < 8 {
            return None;
        }
        let lump: Vec<i16> = raw
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect();
        let orgx = Fixed::from_int(lump[0] as i32);
        let orgy = Fixed::from_int(lump[1] as i32);
        let width = lump[2] as i32;
        let height = lump[3] as i32;
        if width < 0 || height < 0 {
            return None;
        }
        Some(Self { orgx, orgy, width, height, lump })
    }

    /// Return the slice of linedef indices in block `(bx, by)`, up to the `-1` terminator.
    pub fn block_lines(&self, bx: i32, by: i32) -> &[i16] {
        if bx < 0 || by < 0 || bx >= self.width || by >= self.height {
            return &[];
        }
        let grid_idx = 4 + (by as usize) * (self.width as usize) + (bx as usize);
        let Some(&offset_raw) = self.lump.get(grid_idx) else {
            return &[];
        };
        let offset = (offset_raw as u16) as usize;
        let Some(tail) = self.lump.get(offset..) else {
            return &[];
        };
        let end = tail.iter().position(|&v| v == -1).unwrap_or(tail.len());
        &tail[..end]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TeleportDest {
    pub x: Fixed,
    pub y: Fixed,
    pub angle: u32,
    pub sector: usize,
}

/// Sentinel index in `Level::blocklinks` representing `PlayerBody`.
pub const PLAYER_BLOCK_ID: usize = usize::MAX;
pub const MAX_DEATHMATCH_STARTS: usize = 10;
pub const BODYQUESIZE: usize = 32;
pub const ITEMQUESIZE: usize = 128;

/// Entry in Vanilla `itemrespawnque` (`p_mobj.c`) for `-altdeath` (`deathmatch == 2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemRespawnEntry {
    pub spawnpoint: MapThingSpawn,
    pub time: i32,
}

/// Runtime level geometry and spatial indices (`p_setup.c`).
#[derive(Debug, Clone)]
pub struct Level {
    pub vertexes: Vec<Vertex>,
    pub sectors: Vec<Sector>,
    pub sides: Vec<SideDef>,
    pub lines: Vec<LineDef>,
    pub segs: Vec<Seg>,
    pub subsectors: Vec<Subsector>,
    pub nodes: Vec<Node>,
    pub blockmap: Blockmap,
    pub reject: Vec<u8>,
    pub things: Vec<Mobj>,
    /// Intrusive LIFO head-pointer per blockmap cell (`doom_og/p_maputl.c:P_SetThingPosition`).
    pub blocklinks: Vec<Option<usize>>,
    /// Vanilla `p_map.c` globals `tmthing`/`tmfloorz`/`tmceilingz`: overwritten by re-entrant `P_CheckPosition` calls
    /// (e.g. when a charging Lost Soul wakes a monster whose `A_Chase` calls `P_TryMove`).
    pub tmthing: Option<usize>,
    pub tmfloorz: Fixed,
    pub tmceilingz: Fixed,
    /// Vanilla `p_map.c` global `ceilingline`: reset to `None` by `P_CheckPosition`,
    /// updated by line checks, and can remain stale after a re-entrant check.
    pub tmceilingline: Option<usize>,
    /// Doubly-linked `blocklinks` pointers for `PlayerBody` (`PLAYER_BLOCK_ID`).
    pub player_bprev: Option<usize>,
    pub player_bnext: Option<usize>,
    pub player_bidx: Option<usize>,
    /// Unified FIFO thinker queue matching Vanilla `thinkercap` (`doom_og/p_tick.c`).
    pub thinker_order: Vec<ThinkerRef>,
    pub doors: Vec<DoorThinker>,
    pub floors: Vec<FloorThinker>,
    pub plats: Vec<PlatThinker>,
    pub ceilings: Vec<CeilingThinker>,
    pub lights: Vec<LightThinker>,
    pub buttons: Vec<Button>,
    pub missiles: Vec<Missile>,
    pub puffs: Vec<Puff>,
    pub teleport_fogs: Vec<crate::weapons::TeleportFog>,
    pub sound_events: Vec<crate::sound::SoundEvent>,
    /// Monotonic origin IDs for synthetic emitters (teleport fog visuals).
    pub next_synthetic_origin_id: u32,
    pub teleport_dests: Vec<TeleportDest>,
    pub exit_requested: Option<ExitKind>,
    pub valid_count: u32,
    pub level_time: i32,
    /// Global game tic (`gametic`, not reset on level transitions), used by cl2
    /// checks that follow Doom 2 v1.9 global-tic behavior (e.g. `A_Tracer`).
    pub game_time: i32,
    /// Vanilla `p_map.c` global `floatok`: set by `P_TryMove`, and can be clobbered
    /// by re-entrant `P_TryMove` calls during nested actions (cl2 parity).
    pub floatok: bool,
    /// Vanilla `p_map.c` global `numspechit` reset side effect: `P_TeleportMove`
    /// sets `numspechit = 0` at entry (even if the move fails), which terminates
    /// the `while (numspechit--)` special-line loop in `P_TryMove` (cl2 parity).
    pub spechit_reset: bool,
    /// DSDA/PrBoom+ demo-footer `overrun_spechit_emulate` switch.
    pub overrun_spechit_emulate: bool,
    /// DSDA/PrBoom+ demo-footer `overrun_intercept_emulate` switch.
    pub overrun_intercept_emulate: bool,
    pub texture_heights: HashMap<[u8; 8], Fixed>,
    pub texture0_height: Fixed,
    pub total_secrets: u32,
    pub totalkills: u32,
    pub killcount: u32,
    pub totalitems: u32,
    pub totalsecret: u32,
    pub brain_targets: Vec<usize>,
    pub brain_target_on: usize,
    pub brain_easy: bool,
    pub skill: u8,
    pub fastparm: bool,
    pub respawnmonsters: bool,
    pub episode: u8,
    pub map: u8,
    pub is_commercial: bool,
    /// Simulation-facing complevel compatibility bitset (`COMPAT_PLAN.md` §4).
    pub compat: CompatFlags,
    // --- Multiplayer / Netgame state (`doomstat.h`, `g_game.c`, `p_mobj.c`) ---
    pub netgame: bool,
    pub deathmatch: u8,
    pub playeringame: [bool; crate::player::MAXPLAYERS],
    pub consoleplayer: usize,
    pub playerstarts: [Option<MapThingSpawn>; crate::player::MAXPLAYERS],
    /// Stashed non-active player bodies (the active one lives in the caller's `body`).
    pub pbodies: [Option<crate::player::PlayerBody>; crate::player::MAXPLAYERS],
    /// Blockmap mirror mobj for each non-console player (kept in sync with its `PlayerBody`).
    pub player_mobj: [Option<usize>; crate::player::MAXPLAYERS],
    pub deathmatchstarts: Vec<MapThingSpawn>,
    pub bodyque: [Option<usize>; BODYQUESIZE],
    pub bodyqueslot: usize,
    pub itemrespawnque: [Option<ItemRespawnEntry>; ITEMQUESIZE],
    pub iquehead: usize,
    pub iquetail: usize,
    /// Optional `-timer` / `-avg` deathmatch level timer in tics (`p_spec.c`).
    pub level_timer_tics: Option<i32>,
    /// Active mutable game tables (Vanilla defaults or DeH/BEX patched).
    pub tables: GameTables,
}

impl Level {
    /// Build a bounds-checked runtime `Level` with default UV skill and monsters enabled.
    pub fn from_map_lumps(lumps: &MapLumps) -> Option<Self> {
        Self::from_map_lumps_with_options(lumps, 3, false)
    }

    /// Parse `TEXTURE1` and optional `TEXTURE2` heights for Vanilla `raiseToTexture` (`r_data.c`).
    pub fn apply_overrun_config(&mut self, cfg: crate::demo::DemoOverrunConfig) {
        self.overrun_spechit_emulate = cfg.spechit_emulate;
        self.overrun_intercept_emulate = cfg.intercept_emulate;
    }

    pub fn load_texture_heights(&mut self, stack: &WadStack) {
        self.texture_heights.clear();
        let mut first_set = false;
        for lump_name in ["TEXTURE1", "TEXTURE2"] {
            let Some(data) = stack.lump_data_by_name(lump_name) else {
                continue;
            };
            if data.len() < 4 {
                continue;
            }
            let num = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
            for i in 0..num {
                let off_pos = 4 + i * 4;
                if off_pos + 4 > data.len() {
                    break;
                }
                let off = u32::from_le_bytes([
                    data[off_pos],
                    data[off_pos + 1],
                    data[off_pos + 2],
                    data[off_pos + 3],
                ]) as usize;
                if off + 16 > data.len() {
                    continue;
                }
                let mut raw = [0u8; 8];
                raw.copy_from_slice(&data[off..off + 8]);
                let name = normalize_name8(&raw);
                let height = i16::from_le_bytes([data[off + 14], data[off + 15]]) as i32;
                let fixed_h = Fixed::from_int(height);
                if !first_set {
                    self.texture0_height = fixed_h;
                    first_set = true;
                }
                self.texture_heights.insert(name, fixed_h);
            }
        }
    }

    /// Vanilla `textureheight[texnum]` lookup.
    /// Empty / `"-"` textures resolve to texture `0` (`AASHITTY`/`AASTINKY`), preserving the
    /// Vanilla `raiseToTexture` bug (`p_floor.c:385`: `side->bottomtexture >= 0`).
    #[inline]
    pub fn texture_height(&self, raw: &[u8; 8]) -> Fixed {
        if raw[0] == 0 || raw[0] == b'-' {
            return self.texture0_height;
        }
        let key = normalize_name8(raw);
        self.texture_heights
            .get(&key)
            .copied()
            .unwrap_or(self.texture0_height)
    }

    /// Build a bounds-checked runtime `Level` from parsed WAD `MapLumps`, spawning map things
    /// according to Vanilla `P_SpawnMapThing` (`skill`: 0..=4, `nomonsters`).
    pub fn from_map_lumps_with_options(
        lumps: &MapLumps,
        skill: u8,
        nomonsters: bool,
    ) -> Option<Self> {
        let mut rng = DoomRng::new();
        Self::from_map_lumps_with_rng(lumps, skill, nomonsters, &mut rng)
    }

    /// Build a bounds-checked runtime `Level` with deterministic Vanilla `DoomRng`
    /// (`P_LoadThings` + `P_SpawnSpecials`) using default single-player `NetGameConfig`.
    pub fn from_map_lumps_with_rng(
        lumps: &MapLumps,
        skill: u8,
        nomonsters: bool,
        rng: &mut DoomRng,
    ) -> Option<Self> {
        Self::from_map_lumps_with_netgame(
            lumps,
            skill,
            nomonsters,
            crate::player::NetGameConfig::default(),
            ULTIMATE_DOOM_BASE,
            rng,
        )
    }

    /// Build a bounds-checked runtime `Level` with deterministic Vanilla `DoomRng`,
    /// explicit `NetGameConfig` (`netgame`, `deathmatch` 0/1/2, `playeringame`), and
    /// simulation-facing compatibility flags.
    pub fn from_map_lumps_with_netgame(
        lumps: &MapLumps,
        skill: u8,
        nomonsters: bool,
        net: crate::player::NetGameConfig,
        compat: CompatFlags,
        rng: &mut DoomRng,
    ) -> Option<Self> {
        Self::from_map_lumps_with_netgame_tables(lumps, skill, nomonsters, net, compat, GameTables::vanilla(), rng)
    }

    pub fn from_map_lumps_with_netgame_tables(
        lumps: &MapLumps,
        skill: u8,
        nomonsters: bool,
        net: crate::player::NetGameConfig,
        compat: CompatFlags,
        tables: GameTables,
        rng: &mut DoomRng,
    ) -> Option<Self> {
        let blockmap = Blockmap::parse(&lumps.blockmap)?;

        let vertexes: Vec<Vertex> = lumps
            .vertexes
            .iter()
            .map(|v| Vertex {
                x: Fixed::from_int(v.x as i32),
                y: Fixed::from_int(v.y as i32),
            })
            .collect();

        let mut sectors: Vec<Sector> = lumps
            .sectors
            .iter()
            .map(|s| Sector {
                floor_height: Fixed::from_int(s.floor_height as i32),
                ceiling_height: Fixed::from_int(s.ceiling_height as i32),
                light_level: s.light_level,
                special: s.special,
                tag: s.tag,
                floor_pic: s.floor_pic,
                ceiling_pic: s.ceiling_pic,
                ceiling_is_sky: is_sky_flat(&s.ceiling_pic),
                has_special_data: false,
                lines: Vec::new(),
                soundtarget: None,
                soundtraversed: 0,
                validcount: 0,
                thinglist: None,
                blockbox: [0; 4],
            })
            .collect();

        let sides: Vec<SideDef> = lumps
            .sidedefs
            .iter()
            .map(|s| {
                let sector = (s.sector.max(0) as usize).min(sectors.len().saturating_sub(1));
                SideDef {
                    texture_offset: Fixed::from_int(s.texture_offset as i32),
                    row_offset: Fixed::from_int(s.row_offset as i32),
                    top_tex: s.top_texture,
                    bottom_tex: s.bottom_texture,
                    mid_tex: s.mid_texture,
                    sector,
                }
            })
            .collect();

        let mut lines = Vec::with_capacity(lumps.linedefs.len());
        for mld in &lumps.linedefs {
            let v1 = *vertexes.get(mld.v1 as usize)?;
            let v2 = *vertexes.get(mld.v2 as usize)?;
            let dx = v2.x - v1.x;
            let dy = v2.y - v1.y;

            let slopetype = if dx.0 == 0 {
                SlopeType::Vertical
            } else if dy.0 == 0 {
                SlopeType::Horizontal
            } else if dy.div(dx).0 > 0 {
                SlopeType::Positive
            } else {
                SlopeType::Negative
            };

            let mut bbox = [Fixed::ZERO; 4];
            if v1.x < v2.x {
                bbox[BOXLEFT] = v1.x;
                bbox[BOXRIGHT] = v2.x;
            } else {
                bbox[BOXLEFT] = v2.x;
                bbox[BOXRIGHT] = v1.x;
            }
            if v1.y < v2.y {
                bbox[BOXBOTTOM] = v1.y;
                bbox[BOXTOP] = v2.y;
            } else {
                bbox[BOXBOTTOM] = v2.y;
                bbox[BOXTOP] = v1.y;
            }

            let front_sector = if mld.sidenum[0] >= 0 {
                sides.get(mld.sidenum[0] as usize).map(|s| s.sector)
            } else {
                None
            };
            let back_sector = if mld.sidenum[1] >= 0 {
                sides.get(mld.sidenum[1] as usize).map(|s| s.sector)
            } else {
                None
            };

            let (front_top_tex, front_mid_tex, front_bot_tex) = if mld.sidenum[0] >= 0 {
                lumps
                    .sidedefs
                    .get(mld.sidenum[0] as usize)
                    .map(|sd| (sd.top_texture, sd.mid_texture, sd.bottom_texture))
                    .unwrap_or(([0; 8], [0; 8], [0; 8]))
            } else {
                ([0; 8], [0; 8], [0; 8])
            };
            let (back_top_tex, back_mid_tex, back_bot_tex) = if mld.sidenum[1] >= 0 {
                lumps
                    .sidedefs
                    .get(mld.sidenum[1] as usize)
                    .map(|sd| (sd.top_texture, sd.mid_texture, sd.bottom_texture))
                    .unwrap_or(([0; 8], [0; 8], [0; 8]))
            } else {
                ([0; 8], [0; 8], [0; 8])
            };

            lines.push(LineDef {
                v1,
                v2,
                dx,
                dy,
                flags: mld.flags,
                special: mld.special,
                tag: mld.tag,
                slopetype,
                bbox,
                front_sector,
                back_sector,
                front_top_tex,
                front_mid_tex,
                front_bot_tex,
                back_top_tex,
                back_mid_tex,
                back_bot_tex,
                sidenum: mld.sidenum,
                valid_count: 0,
            });
        }

        let nodes: Vec<Node> = lumps
            .nodes
            .iter()
            .map(|n| {
                let mut bbox = [[Fixed::ZERO; 4]; 2];
                for j in 0..2 {
                    for k in 0..4 {
                        bbox[j][k] = Fixed::from_int(n.bbox[j][k] as i32);
                    }
                }
                Node {
                    x: Fixed::from_int(n.x as i32),
                    y: Fixed::from_int(n.y as i32),
                    dx: Fixed::from_int(n.dx as i32),
                    dy: Fixed::from_int(n.dy as i32),
                    bbox,
                    children: n.children,
                }
            })
            .collect();

        // Build runtime segs (`P_LoadSegs`) for `P_CrossSubsector` in `sight.rs`.
        let segs: Vec<Seg> = lumps
            .segs
            .iter()
            .map(|seg| {
                let linedef = (seg.linedef.max(0) as usize).min(lines.len().saturating_sub(1));
                let side = if seg.side == 0 { 0usize } else { 1usize };
                let (front_sector, back_sector) = if let Some(mld) = lumps.linedefs.get(linedef) {
                    let front = mld
                        .sidenum
                        .get(side)
                        .and_then(|&s| if s >= 0 { sides.get(s as usize) } else { None })
                        .map(|sd| sd.sector)
                        .unwrap_or(0);
                    let back = if (mld.flags & ML_TWOSIDED) != 0 {
                        mld.sidenum
                            .get(side ^ 1)
                            .and_then(|&s| if s >= 0 { sides.get(s as usize) } else { None })
                            .map(|sd| sd.sector)
                    } else {
                        None
                    };
                    (front, back)
                } else {
                    (0, None)
                };
                Seg {
                    linedef,
                    front_sector,
                    back_sector,
                }
            })
            .collect();

        // Link each subsector to its sector via its first seg (`P_GroupLines`).
        let mut subsectors = Vec::with_capacity(lumps.subsectors.len());
        for ss in &lumps.subsectors {
            let first_seg = ss.first_seg.max(0) as usize;
            let num_segs = ss.num_segs.max(0) as usize;
            let sector = lumps
                .segs
                .get(first_seg)
                .and_then(|seg| {
                    let ld = lumps.linedefs.get(seg.linedef as usize)?;
                    let side_idx = ld.sidenum.get(seg.side as usize).copied()?;
                    sides.get(side_idx as usize).map(|s| s.sector)
                })
                .unwrap_or(0);
            subsectors.push(Subsector { sector, num_segs, first_seg });
        }

        // Populate per-sector linedef lists and blockboxes (`P_GroupLines`).
        for (line_idx, ld) in lines.iter().enumerate() {
            if let Some(f) = ld.front_sector {
                sectors[f].lines.push(line_idx);
            }
            if let Some(b) = ld.back_sector {
                if Some(b) != ld.front_sector {
                    sectors[b].lines.push(line_idx);
                }
            }
        }

        let maxradius = 32 * FRACUNIT;
        for sec in &mut sectors {
            let mut bbox = [Fixed(i32::MIN), Fixed(i32::MAX), Fixed(i32::MAX), Fixed(i32::MIN)];
            for &line_idx in &sec.lines {
                let ld = &lines[line_idx];
                for v in [ld.v1, ld.v2] {
                    if v.x < bbox[BOXLEFT] {
                        bbox[BOXLEFT] = v.x;
                    }
                    if v.x > bbox[BOXRIGHT] {
                        bbox[BOXRIGHT] = v.x;
                    }
                    if v.y < bbox[BOXBOTTOM] {
                        bbox[BOXBOTTOM] = v.y;
                    }
                    if v.y > bbox[BOXTOP] {
                        bbox[BOXTOP] = v.y;
                    }
                }
            }
            if !sec.lines.is_empty() && blockmap.width > 0 && blockmap.height > 0 {
                let top = ((bbox[BOXTOP].0 - blockmap.orgy.0 + maxradius) >> MAPBLOCKSHIFT)
                    .min(blockmap.height - 1);
                let bottom = ((bbox[BOXBOTTOM].0 - blockmap.orgy.0 - maxradius) >> MAPBLOCKSHIFT)
                    .max(0);
                let right = ((bbox[BOXRIGHT].0 - blockmap.orgx.0 + maxradius) >> MAPBLOCKSHIFT)
                    .min(blockmap.width - 1);
                let left = ((bbox[BOXLEFT].0 - blockmap.orgx.0 - maxradius) >> MAPBLOCKSHIFT)
                    .max(0);
                sec.blockbox = [top, bottom, left, right];
            }
        }

        let num_blocks = (blockmap.width as usize).saturating_mul(blockmap.height as usize);
        let fast_monsters = skill == 4;
        let totalsecret = sectors.iter().filter(|s| s.special == 9).count() as u32;
        let mut level = Self {
            vertexes,
            sectors,
            sides,
            lines,
            segs,
            subsectors,
            nodes,
            blockmap,
            reject: lumps.reject.clone(),
            things: Vec::new(),
            blocklinks: vec![None; num_blocks],
            player_bprev: None,
            player_bnext: None,
            player_bidx: None,
            tmthing: None,
            tmfloorz: Fixed::ZERO,
            tmceilingz: Fixed::ZERO,
            tmceilingline: None,
            thinker_order: Vec::new(),
            doors: Vec::new(),
            floors: Vec::new(),
            plats: Vec::new(),
            ceilings: Vec::new(),
            lights: Vec::new(),
            buttons: Vec::new(),
            missiles: Vec::new(),
            puffs: Vec::new(),
            teleport_fogs: Vec::new(),
            sound_events: Vec::new(),
            next_synthetic_origin_id: crate::sound::SYNTHETIC_ORIGIN_ID_BASE,
            teleport_dests: Vec::new(),
            exit_requested: None,
            valid_count: 1,
            level_time: 0,
            game_time: 0,
            floatok: false,
            spechit_reset: false,
            overrun_spechit_emulate: true,
            overrun_intercept_emulate: true,
            texture_heights: HashMap::new(),
            texture0_height: Fixed::from_int(64),
            total_secrets: 0,
            totalkills: 0,
            killcount: 0,
            totalitems: 0,
            totalsecret,
            brain_targets: Vec::new(),
            brain_target_on: 0,
            brain_easy: false,
            skill,
            fastparm: false,
            respawnmonsters: skill == 4,
            episode: 1,
            map: 1,
            is_commercial: true,
            compat,
            netgame: net.netgame,
            deathmatch: net.deathmatch,
            playeringame: net.playeringame,
            consoleplayer: net.consoleplayer.min(crate::player::MAXPLAYERS - 1),
            playerstarts: [None; crate::player::MAXPLAYERS],
            pbodies: [None; crate::player::MAXPLAYERS],
            player_mobj: [None; crate::player::MAXPLAYERS],
            deathmatchstarts: Vec::with_capacity(MAX_DEATHMATCH_STARTS),
            bodyque: [None; BODYQUESIZE],
            bodyqueslot: 0,
            itemrespawnque: [None; ITEMQUESIZE],
            iquehead: 0,
            iquetail: 0,
            level_timer_tics: None,
            tables,
        };

        let skill_bit: i16 = match skill {
            0 => 1,
            4 => 4,
            s => 1i16 << (s.saturating_sub(1).min(2)),
        };

        // Vanilla `P_SpawnPlayer` overwrites `players[0].mo`, leaving earlier Player 1 starts
        // as live `MT_PLAYER` voodoo-doll mobjs in the world (`p_mobj.c:642-676`).
        let console_idx = level.consoleplayer.min(crate::player::MAXPLAYERS - 1);
        let console_type = console_idx as i16 + 1;
        let last_p1_idx = lumps.things.iter().rposition(|t| t.thing_type == console_type);

        for (mt_idx, mt) in lumps.things.iter().enumerate() {
            // Save player starts (1..=4) and deathmatch starts (11)
            if (1..=4).contains(&mt.thing_type) {
                let p_idx = (mt.thing_type - 1) as usize;
                level.playerstarts[p_idx] = Some(MapThingSpawn {
                    x: mt.x,
                    y: mt.y,
                    angle: mt.angle,
                    kind: mt.thing_type,
                    options: mt.options,
                });
                // In deathmatch, players are spawned via `G_DeathMatchSpawnPlayer` after `P_LoadThings`.
                if level.deathmatch != 0 {
                    continue;
                }
            }
            if mt.thing_type == 11 {
                if level.deathmatchstarts.len() < MAX_DEATHMATCH_STARTS {
                    level.deathmatchstarts.push(MapThingSpawn {
                        x: mt.x,
                        y: mt.y,
                        angle: mt.angle,
                        kind: mt.thing_type,
                        options: mt.options,
                    });
                }
                continue;
            }
            // Player start (`P_SpawnPlayer` -> `P_SpawnMobj` -> `lastlook`). The console player
            // owns the live `PlayerBody`; other players become inert `MT_PLAYER` mobjs.
            if (1..=4).contains(&mt.thing_type) {
                let p_idx = (mt.thing_type - 1) as usize;
                if !level.playeringame[p_idx] {
                    continue;
                }
                let lastlook = (rng.p_random() % 4) as u8;
                let is_last = lumps.things.iter().rposition(|t| t.thing_type == mt.thing_type) == Some(mt_idx);
                if !is_last || p_idx != console_idx {
                    let x = Fixed::from_int(mt.x as i32);
                    let y = Fixed::from_int(mt.y as i32);
                    let ss_idx = level.point_in_subsector(x, y);
                    let sec_idx = level.subsectors.get(ss_idx).map(|s| s.sector).unwrap_or(0);
                    let floorz = level.sectors[sec_idx].floor_height;
                    let ceilingz = level.sectors[sec_idx].ceiling_height;
                    let info = &level.tables.mobjinfo[MobjType::MT_PLAYER as usize];
                    let st = &level.tables.states[info.spawnstate as usize];
                    let angle = ANG45.wrapping_mul((mt.angle / 45) as u32);
                    let thing_idx = level.things.len();
                    level.things.push(Mobj {
                        doomednum: 1,
                        mobj_type: MobjType::MT_PLAYER,
                        state: info.spawnstate,
                        sprite: st.sprite,
                        frame: st.frame,
                        tics: st.tics,
                        x,
                        y,
                        z: floorz,
                        angle,
                        momx: Fixed::ZERO,
                        momy: Fixed::ZERO,
                        momz: Fixed::ZERO,
                        floorz,
                        ceilingz,
                        subsector: ss_idx,
                        radius: Fixed(info.radius),
                        height: Fixed(info.height),
                        flags: info.flags,
                        health: info.spawnhealth,
                        movedir: 0,
                        movecount: 0,
                        reactiontime: if skill == 4 { 0 } else { info.reactiontime },
                        threshold: 0,
                        lastlook,
                        target: None,
                        tracer: None,
                        bprev: None,
                        bnext: None,
                        sprev: None,
                        snext: None,
                        is_voodoo_doll: true,
                        spawnpoint: MapThingSpawn {
                            x: mt.x,
                            y: mt.y,
                            angle: mt.angle,
                            kind: mt.thing_type,
                            options: mt.options,
                        },
                        anim_frame: 0,
                        anim_tics: -1,
                        exploding: false,
                        active: true,
                    });
                    level.set_thing_position(thing_idx);
                    if is_last {
                        // Non-console player: blockmap mirror mobj (no thinker).
                        level.things[thing_idx].is_voodoo_doll = false;
                        level.player_mobj[p_idx] = Some(thing_idx);
                    } else {
                        level.thinker_order.push(ThinkerRef::Mobj(thing_idx));
                    }
                }
                if is_last {
                    if p_idx != console_idx {
                        // Non-console player: live `PlayerBody` stashed in `level.pbodies`.
                        let x = Fixed::from_int(mt.x as i32);
                        let y = Fixed::from_int(mt.y as i32);
                        let ss_idx = level.point_in_subsector(x, y);
                        let sec_idx = level.subsectors.get(ss_idx).map(|s| s.sector).unwrap_or(0);
                        let floorz = level.sectors[sec_idx].floor_height;
                        let ceilingz = level.sectors[sec_idx].ceiling_height;
                        let deg = mt.angle.rem_euclid(360) as u32;
                        let bam = if deg % 45 == 0 {
                            ANG45.wrapping_mul(deg / 45)
                        } else {
                            ((deg as f64) * (4_294_967_296.0 / 360.0)).round() as u32
                        };
                        let mut pb = crate::player::PlayerBody::spawn_with_tables(&level.tables, x, y, floorz, ceilingz, bam);
                        pb.player_index = p_idx;
                        pb.usedown = true;
                        pb.attackdown = true;
                        level.pbodies[p_idx] = Some(pb);
                    }
                    level.thinker_order.push(ThinkerRef::Player(p_idx));
                }
                continue;
            }
            // Skip multiplayer-only things in single-player (`p_mobj.c:740`)
            if !level.netgame && (mt.options & 16) != 0 {
                continue;
            }
            // Skill filter
            if (mt.options & skill_bit) == 0 {
                continue;
            }

            let x = Fixed::from_int(mt.x as i32);
            let y = Fixed::from_int(mt.y as i32);
            let ss_idx = level.point_in_subsector(x, y);
            let sec_idx = level.subsectors.get(ss_idx).map(|s| s.sector).unwrap_or(0);

            // Teleport destination (`MT_TELEPORTMAN`, doomednum 14)
            if mt.thing_type == 14 {
                let _ = rng.p_random(); // `P_SpawnMobj` `lastlook`
                let deg = mt.angle.rem_euclid(360) as u32;
                let angle = ANG45.wrapping_mul(deg / 45);
                level.teleport_dests.push(TeleportDest { x, y, angle, sector: sec_idx });
                continue;
            }

            let Some(mobj_type) = level.tables.mobj_type_by_doomednum(mt.thing_type) else {
                continue;
            };
            let info = &level.tables.mobjinfo[mobj_type as usize];
            // Vanilla `p_mobj.c:764`: suppress `MF_NOTDMATCH` (keys) in deathmatch
            if level.deathmatch != 0 && (info.flags & crate::things::MF_NOTDMATCH) != 0 {
                continue;
            }
            if nomonsters && (mobj_type == MobjType::MT_SKULL || (info.flags & MF_COUNTKILL) != 0) {
                continue;
            }

            let sec = &level.sectors[sec_idx];
            let floorz = sec.floor_height;
            let ceilingz = sec.ceiling_height;
            let z = if (info.flags & MF_SPAWNCEILING) != 0 {
                ceilingz - Fixed(info.height)
            } else {
                floorz
            };

            let thing_idx = level.things.len();
            let lastlook = (rng.p_random() % 4) as u8; // `P_SpawnMobj` `lastlook = P_Random() % MAXPLAYERS`
            let st = &level.tables.states[info.spawnstate as usize];
            let base_tics = level.tables.state_tics(info.spawnstate, fast_monsters);
            let tics = if base_tics > 0 {
                1 + (rng.p_random() as i32 % base_tics) // `P_SpawnMapThing` (`p_mobj.c:788`)
            } else {
                base_tics
            };
            let mut flags = info.flags;
            if (flags & MF_COUNTKILL) != 0 {
                level.totalkills += 1;
            }
            if (flags & crate::things::MF_COUNTITEM) != 0 {
                level.totalitems += 1;
            }
            if (mt.options & 8) != 0 {
                flags |= MF_AMBUSH; // `MTF_AMBUSH`
            }
            let angle = ANG45.wrapping_mul((mt.angle / 45) as u32);
            let legacy_anim_tics = if st.tics > 0 { tics as i16 } else { -1 };

            level.things.push(Mobj {
                doomednum: mt.thing_type,
                mobj_type,
                state: info.spawnstate,
                sprite: st.sprite,
                frame: st.frame,
                tics,
                x,
                y,
                z,
                angle,
                momx: Fixed::ZERO,
                momy: Fixed::ZERO,
                momz: Fixed::ZERO,
                floorz,
                ceilingz,
                subsector: ss_idx,
                radius: Fixed(info.radius),
                height: Fixed(info.height),
                flags,
                health: info.spawnhealth,
                movedir: 0,
                movecount: 0,
                reactiontime: if skill == 4 { 0 } else { info.reactiontime },
                threshold: 0,
                lastlook,
                target: None,
                tracer: None,
                bprev: None,
                bnext: None,
                sprev: None,
                snext: None,
                is_voodoo_doll: false,
                spawnpoint: MapThingSpawn {
                    x: mt.x,
                    y: mt.y,
                    angle: mt.angle,
                    kind: mt.thing_type,
                    options: mt.options,
                },
                anim_frame: 0,
                anim_tics: legacy_anim_tics,
                exploding: false,
                active: true,
            });

            level.set_thing_position(thing_idx);
            level.thinker_order.push(ThinkerRef::Mobj(thing_idx));
        }

        if level.deathmatch != 0 {
            level.spawn_deathmatch_players_initial(rng);
        } else if last_p1_idx.is_none() {
            level.thinker_order.push(ThinkerRef::Player(console_idx));
        }

        spawn_sector_light_specials(&mut level, rng);
        Some(level)
    }

    /// Vanilla `P_SetThingPosition` (`doom_og/p_maputl.c:414-450`):
    /// Links `thing_idx` at the HEAD (LIFO) of its sector's `thinglist` (unless `MF_NOSECTOR`)
    /// and its blockmap cell's `blocklinks` (unless `MF_NOBLOCKMAP`).
    pub fn set_thing_position(&mut self, thing_idx: usize) {
        let (x, y, flags) = {
            let t = &self.things[thing_idx];
            (t.x, t.y, t.flags)
        };
        let ss_idx = self.point_in_subsector(x, y);
        self.things[thing_idx].subsector = ss_idx;

        if (flags & MF_NOSECTOR) == 0 {
            let sec_idx = self.subsectors.get(ss_idx).map(|s| s.sector).unwrap_or(0);
            let old_head = self.sectors[sec_idx].thinglist;
            self.things[thing_idx].sprev = None;
            self.things[thing_idx].snext = old_head;
            if let Some(next_idx) = old_head {
                self.things[next_idx].sprev = Some(thing_idx);
            }
            self.sectors[sec_idx].thinglist = Some(thing_idx);
        }

        if (flags & MF_NOBLOCKMAP) == 0 {
            let bx = (x.0 - self.blockmap.orgx.0) >> MAPBLOCKSHIFT;
            let by = (y.0 - self.blockmap.orgy.0) >> MAPBLOCKSHIFT;
            if bx >= 0 && bx < self.blockmap.width && by >= 0 && by < self.blockmap.height {
                let bidx = (by as usize) * (self.blockmap.width as usize) + (bx as usize);
                let old_head = self.blocklinks[bidx];
                self.things[thing_idx].bprev = None;
                self.things[thing_idx].bnext = old_head;
                if let Some(next_idx) = old_head {
                    if next_idx == PLAYER_BLOCK_ID {
                        self.player_bprev = Some(thing_idx);
                    } else {
                        self.things[next_idx].bprev = Some(thing_idx);
                    }
                }
                self.blocklinks[bidx] = Some(thing_idx);
            } else {
                self.things[thing_idx].bprev = None;
                self.things[thing_idx].bnext = None;
            }
        }
    }

    /// Vanilla `P_UnsetThingPosition` (`doom_og/p_maputl.c:366-409`):
    /// Unlinks `thing_idx` from its sector's `thinglist` and blockmap cell's `blocklinks` in O(1).
    pub fn unset_thing_position(&mut self, thing_idx: usize) {
        let (x, y, flags, ss_idx, sprev, snext, bprev, bnext) = {
            let t = &self.things[thing_idx];
            (t.x, t.y, t.flags, t.subsector, t.sprev, t.snext, t.bprev, t.bnext)
        };

        if (flags & MF_NOSECTOR) == 0 {
            if let Some(next_idx) = snext {
                self.things[next_idx].sprev = sprev;
            }
            if let Some(prev_idx) = sprev {
                self.things[prev_idx].snext = snext;
            } else {
                let sec_idx = self.subsectors.get(ss_idx).map(|s| s.sector).unwrap_or(0);
                if self.sectors[sec_idx].thinglist == Some(thing_idx) {
                    self.sectors[sec_idx].thinglist = snext;
                }
            }
            self.things[thing_idx].sprev = None;
            self.things[thing_idx].snext = None;
        }

        if (flags & MF_NOBLOCKMAP) == 0 {
            if let Some(next_idx) = bnext {
                if next_idx == PLAYER_BLOCK_ID {
                    self.player_bprev = bprev;
                } else {
                    self.things[next_idx].bprev = bprev;
                }
            }
            if let Some(prev_idx) = bprev {
                if prev_idx == PLAYER_BLOCK_ID {
                    self.player_bnext = bnext;
                } else {
                    self.things[prev_idx].bnext = bnext;
                }
            } else {
                let bx = (x.0 - self.blockmap.orgx.0) >> MAPBLOCKSHIFT;
                let by = (y.0 - self.blockmap.orgy.0) >> MAPBLOCKSHIFT;
                if bx >= 0 && bx < self.blockmap.width && by >= 0 && by < self.blockmap.height {
                    let bidx = (by as usize) * (self.blockmap.width as usize) + (bx as usize);
                    if self.blocklinks[bidx] == Some(thing_idx) {
                        self.blocklinks[bidx] = bnext;
                    }
                }
            }
            self.things[thing_idx].bprev = None;
            self.things[thing_idx].bnext = None;
        }
    }

    /// Next entry in a `blocklinks` chain, handling `PLAYER_BLOCK_ID`.
    #[inline]
    pub fn block_next(&self, idx: usize) -> Option<usize> {
        if idx == PLAYER_BLOCK_ID {
            self.player_bnext
        } else {
            self.things[idx].bnext
        }
    }

    /// Unlink player `pi` from the blockmap (console: sentinel; others: mirror mobj).
    pub fn player_unlink(&mut self, pi: usize) {
        if pi == self.consoleplayer {
            self.unset_player_block_position();
        } else if let Some(mi) = self.player_mobj.get(pi).copied().flatten() {
            self.unset_thing_position(mi);
        }
    }

    /// Copy mutable `PlayerBody` state into its non-console mirror mobj without relinking.
    fn refresh_player_mirror(&mut self, mi: usize, body: &crate::player::PlayerBody) {
        let mo = &mut self.things[mi];
        mo.x = body.x;
        mo.y = body.y;
        mo.z = body.z;
        mo.angle = body.angle;
        mo.floorz = body.floorz;
        mo.ceilingz = body.ceilingz;
        mo.momx = body.momx;
        mo.momy = body.momy;
        mo.momz = body.momz;
        mo.height = body.height;
        mo.radius = body.radius;
        mo.health = body.mobj_health;
        if crate::cheats::player_noclip(body) {
            mo.flags |= crate::things::MF_NOCLIP;
        } else {
            mo.flags &= !crate::things::MF_NOCLIP;
        }
        // Vanilla clears the player mobj's flags only when that mobj is
        // killed (`p_inter.c:675-717`); voodoo-doll death leaves the main
        // `player->mo` shootable/solid.
        if body.mobj_health <= 0 {
            mo.flags &= !(crate::things::MF_SHOOTABLE
                | crate::things::MF_FLOAT
                | crate::things::MF_SKULLFLY
                | crate::things::MF_SOLID);
            mo.flags |= crate::things::MF_CORPSE | crate::things::MF_DROPOFF;
        } else {
            mo.flags |= crate::things::MF_SOLID | crate::things::MF_SHOOTABLE;
            mo.flags &= !(crate::things::MF_CORPSE | crate::things::MF_DROPOFF);
        }
    }

    /// Refresh a non-console player's mirror mobj fields without touching blockmap links.
    /// Vanilla players are single mobjs: damage/death clears `MF_SHOOTABLE`/`MF_SOLID`
    /// immediately, so line attacks and collisions in the same tic must see the update.
    pub fn sync_player_mirror_fields(&mut self, body: &crate::player::PlayerBody) {
        let pi = body.player_index;
        if pi == self.consoleplayer {
            return;
        }
        if let Some(mi) = self.player_mobj.get(pi).copied().flatten() {
            self.refresh_player_mirror(mi, body);
        }
    }

    /// Refresh a non-console player's mirror mobj without moving it in the blockmap.
    /// Vanilla's player mobj only re-enters `blocklinks` on `P_TryMove`/teleport, so
    /// relinking every tic would change LIFO collision order.
    pub fn sync_player_mirror(&mut self, body: &crate::player::PlayerBody) {
        let pi = body.player_index;
        if pi == self.consoleplayer {
            return;
        }
        let Some(mi) = self.player_mobj.get(pi).copied().flatten() else {
            return;
        };
        let (ox, oy) = (self.things[mi].x, self.things[mi].y);
        let old_bx = (ox.0 - self.blockmap.orgx.0) >> MAPBLOCKSHIFT;
        let old_by = (oy.0 - self.blockmap.orgy.0) >> MAPBLOCKSHIFT;
        let new_bx = (body.x.0 - self.blockmap.orgx.0) >> MAPBLOCKSHIFT;
        let new_by = (body.y.0 - self.blockmap.orgy.0) >> MAPBLOCKSHIFT;
        let cell_changed = (old_bx, old_by) != (new_bx, new_by);
        if cell_changed {
            self.unset_thing_position(mi);
        }
        self.refresh_player_mirror(mi, body);
        if cell_changed {
            self.set_thing_position(mi);
        }
    }

    /// Link player `body` into the blockmap and refresh its mirror mobj (non-console).
    pub fn player_link(&mut self, body: &crate::player::PlayerBody) {
        let pi = body.player_index;
        if pi == self.consoleplayer {
            self.set_player_block_position(body.x, body.y);
        } else if let Some(mi) = self.player_mobj.get(pi).copied().flatten() {
            self.refresh_player_mirror(mi, body);
            self.set_thing_position(mi);
        }
    }

    /// Link `PlayerBody` (`PLAYER_BLOCK_ID`) at the LIFO head of its blockmap cell.
    pub fn set_player_block_position(&mut self, x: Fixed, y: Fixed) {
        let bx = (x.0 - self.blockmap.orgx.0) >> MAPBLOCKSHIFT;
        let by = (y.0 - self.blockmap.orgy.0) >> MAPBLOCKSHIFT;
        if bx >= 0 && bx < self.blockmap.width && by >= 0 && by < self.blockmap.height {
            let bidx = (by as usize) * (self.blockmap.width as usize) + (bx as usize);
            let old_head = self.blocklinks[bidx];
            self.player_bprev = None;
            self.player_bnext = old_head;
            self.player_bidx = Some(bidx);
            if let Some(next_idx) = old_head {
                if next_idx != PLAYER_BLOCK_ID {
                    self.things[next_idx].bprev = Some(PLAYER_BLOCK_ID);
                }
            }
            self.blocklinks[bidx] = Some(PLAYER_BLOCK_ID);
        } else {
            self.player_bprev = None;
            self.player_bnext = None;
            self.player_bidx = None;
        }
    }

    /// Unlink `PlayerBody` (`PLAYER_BLOCK_ID`) from its blockmap cell in O(1).
    pub fn unset_player_block_position(&mut self) {
        let bprev = self.player_bprev;
        let bnext = self.player_bnext;
        if let Some(next_idx) = bnext {
            if next_idx != PLAYER_BLOCK_ID {
                self.things[next_idx].bprev = bprev;
            }
        }
        if let Some(prev_idx) = bprev {
            if prev_idx != PLAYER_BLOCK_ID {
                self.things[prev_idx].bnext = bnext;
            }
        } else if let Some(bidx) = self.player_bidx {
            if self.blocklinks[bidx] == Some(PLAYER_BLOCK_ID) {
                self.blocklinks[bidx] = bnext;
            }
        }
        self.player_bprev = None;
        self.player_bnext = None;
        self.player_bidx = None;
    }

    /// Collect thing indices in block `(bx, by)` in exact Vanilla LIFO `blocklinks` order.
    pub fn block_thing_indices(&self, bx: i32, by: i32) -> Vec<usize> {
        let mut out = Vec::new();
        if bx < 0 || by < 0 || bx >= self.blockmap.width || by >= self.blockmap.height {
            return out;
        }
        let bidx = (by as usize) * (self.blockmap.width as usize) + (bx as usize);
        let mut cur = self.blocklinks[bidx];
        while let Some(idx) = cur {
            cur = self.block_next(idx);
            if idx != PLAYER_BLOCK_ID {
                out.push(idx);
            }
        }
        out
    }

    #[inline]
    pub fn next_valid_count(&mut self) -> u32 {
        self.valid_count = self.valid_count.wrapping_add(1);
        self.valid_count
    }

    /// Vanilla `R_PointInSubsector`: returns the subsector index containing `(x, y)`.
    pub fn point_in_subsector(&self, x: Fixed, y: Fixed) -> usize {
        if self.nodes.is_empty() {
            return 0;
        }
        let mut nodenum = (self.nodes.len() - 1) as u16;
        while (nodenum & NF_SUBSECTOR) == 0 {
            let Some(node) = self.nodes.get(nodenum as usize) else {
                return 0;
            };
            let side = point_on_node_side(x, y, node);
            nodenum = node.children[side];
        }
        let ss_idx = (nodenum & !NF_SUBSECTOR) as usize;
        ss_idx.min(self.subsectors.len().saturating_sub(1))
    }

    /// Vanilla `P_LineOpening`: computes the vertical opening window of a two-sided line.
    pub fn line_opening(&self, ld: &LineDef) -> LineOpening {
        let (Some(front_idx), Some(back_idx)) = (ld.front_sector, ld.back_sector) else {
            return LineOpening {
                opentop: Fixed::ZERO,
                openbottom: Fixed::ZERO,
                openrange: Fixed::ZERO,
                lowfloor: Fixed::ZERO,
            };
        };
        let front = &self.sectors[front_idx];
        let back = &self.sectors[back_idx];

        let opentop = if front.ceiling_height < back.ceiling_height {
            front.ceiling_height
        } else {
            back.ceiling_height
        };

        let (openbottom, lowfloor) = if front.floor_height > back.floor_height {
            (front.floor_height, back.floor_height)
        } else {
            (back.floor_height, front.floor_height)
        };

        LineOpening {
            opentop,
            openbottom,
            openrange: opentop - openbottom,
            lowfloor,
        }
    }

    /// Vanilla `P_FindLowestCeilingSurrounding` (`p_spec.c`).
    pub fn find_lowest_ceiling_surrounding(&self, sector_idx: usize) -> Fixed {
        let mut height = Fixed(i32::MAX);
        for &line_idx in &self.sectors[sector_idx].lines {
            let ld = &self.lines[line_idx];
            if (ld.flags & ML_TWOSIDED) == 0 {
                continue;
            }
            let other_idx = if ld.front_sector == Some(sector_idx) {
                ld.back_sector
            } else {
                ld.front_sector
            };
            if let Some(oi) = other_idx {
                if self.sectors[oi].ceiling_height < height {
                    height = self.sectors[oi].ceiling_height;
                }
            }
        }
        height
    }

    /// Vanilla `P_FindHighestCeilingSurrounding` (`p_spec.c`).
    pub fn find_highest_ceiling_surrounding(&self, sector_idx: usize) -> Fixed {
        let mut height = Fixed::ZERO;
        for &line_idx in &self.sectors[sector_idx].lines {
            let ld = &self.lines[line_idx];
            if (ld.flags & ML_TWOSIDED) == 0 {
                continue;
            }
            let other_idx = if ld.front_sector == Some(sector_idx) {
                ld.back_sector
            } else {
                ld.front_sector
            };
            if let Some(oi) = other_idx {
                if self.sectors[oi].ceiling_height > height {
                    height = self.sectors[oi].ceiling_height;
                }
            }
        }
        height
    }

    /// Vanilla `P_FindLowestFloorSurrounding` (`p_spec.c`).
    pub fn find_lowest_floor_surrounding(&self, sector_idx: usize) -> Fixed {
        let mut floor = self.sectors[sector_idx].floor_height;
        for &line_idx in &self.sectors[sector_idx].lines {
            let ld = &self.lines[line_idx];
            if (ld.flags & ML_TWOSIDED) == 0 {
                continue;
            }
            let other_idx = if ld.front_sector == Some(sector_idx) {
                ld.back_sector
            } else {
                ld.front_sector
            };
            if let Some(oi) = other_idx {
                if self.sectors[oi].floor_height < floor {
                    floor = self.sectors[oi].floor_height;
                }
            }
        }
        floor
    }

    /// Vanilla `P_FindHighestFloorSurrounding` (`p_spec.c`).
    pub fn find_highest_floor_surrounding(&self, sector_idx: usize) -> Fixed {
        let mut floor = Fixed(-500 * FRACUNIT);
        for &line_idx in &self.sectors[sector_idx].lines {
            let ld = &self.lines[line_idx];
            if (ld.flags & ML_TWOSIDED) == 0 {
                continue;
            }
            let other_idx = if ld.front_sector == Some(sector_idx) {
                ld.back_sector
            } else {
                ld.front_sector
            };
            if let Some(oi) = other_idx {
                if self.sectors[oi].floor_height > floor {
                    floor = self.sectors[oi].floor_height;
                }
            }
        }
        floor
    }

    /// Vanilla `P_FindNextHighestFloor` (`p_spec.c`).
    ///
    /// Matches Chocolate-Doom's vanilla stack-overflow emulation
    /// (`chocolate-doom/p_spec.c:331-402`): the original DOS executable keeps
    /// scanning past `MAX_ADJOINING_SECTORS` (20); at `h == 21` the stack
    /// overflow also updates the running `height` threshold, and the returned
    /// minimum searches all 22 stored entries. Vudu previously broke at 20
    /// entries, which picked the wrong target height on PRCP MAP25 sector 383.
    pub fn find_next_highest_floor(&self, sector_idx: usize, current_height: Fixed) -> Fixed {
        const MAX_ADJOINING_SECTORS: usize = 20;
        let mut heights = Vec::new();
        let mut height = current_height;
        for &line_idx in &self.sectors[sector_idx].lines {
            let ld = &self.lines[line_idx];
            if (ld.flags & ML_TWOSIDED) == 0 {
                continue;
            }
            let other_idx = if ld.front_sector == Some(sector_idx) {
                ld.back_sector
            } else {
                ld.front_sector
            };
            if let Some(oi) = other_idx {
                let other_floor = self.sectors[oi].floor_height;
                if other_floor > height {
                    if heights.len() == MAX_ADJOINING_SECTORS + 1 {
                        // Emulation of the vanilla stack overflow at h == 21
                        // (`chocolate-doom/p_spec.c:356-359`).
                        height = other_floor;
                    } else if heights.len() >= MAX_ADJOINING_SECTORS + 2 {
                        // Vanilla crashes at 22 overflowing sectors; avoid
                        // simulating out-of-bounds writes here.
                        break;
                    }
                    heights.push(other_floor);
                }
            }
        }
        heights.into_iter().min().unwrap_or(current_height)
    }

    /// Vanilla `P_FindSectorFromLineTag` (`p_spec.c`).
    pub fn find_sectors_by_tag(&self, tag: i16) -> Vec<usize> {
        self.sectors
            .iter()
            .enumerate()
            .filter_map(|(i, s)| (s.tag == tag).then_some(i))
            .collect()
    }

    /// Vanilla `P_BlockLinesIterator`:
    pub fn block_lines_iter<F>(&mut self, bx: i32, by: i32, valid: u32, mut f: F) -> bool
    where
        F: FnMut(usize, &LineDef, &[Sector]) -> bool,
    {
        let grid_idx = if bx < 0 || by < 0 || bx >= self.blockmap.width || by >= self.blockmap.height {
            return true;
        } else {
            4 + (by as usize) * (self.blockmap.width as usize) + (bx as usize)
        };

        let Some(&offset_raw) = self.blockmap.lump.get(grid_idx) else {
            return true;
        };
        let mut pos = (offset_raw as u16) as usize;

        while let Some(&raw_line_idx) = self.blockmap.lump.get(pos) {
            pos += 1;
            if raw_line_idx == -1 {
                break;
            }
            let line_idx = (raw_line_idx as u16) as usize;
            let Some(ld) = self.lines.get_mut(line_idx) else {
                continue;
            };
            if ld.valid_count == valid {
                continue;
            }
            ld.valid_count = valid;

            let ld_copy = *ld;
            if !f(line_idx, &ld_copy, &self.sectors) {
                return false;
            }
        }
        true
    }
}

/// Vanilla `R_PointOnSide` (`r_main.c`): returns 0 (front) or 1 (back).
#[inline]
pub fn point_on_node_side(x: Fixed, y: Fixed, node: &Node) -> usize {
    if node.dx.0 == 0 {
        return if x <= node.x {
            usize::from(node.dy.0 > 0)
        } else {
            usize::from(node.dy.0 < 0)
        };
    }
    if node.dy.0 == 0 {
        return if y <= node.y {
            usize::from(node.dx.0 < 0)
        } else {
            usize::from(node.dx.0 > 0)
        };
    }

    let dx = x - node.x;
    let dy = y - node.y;

    if ((node.dy.0 ^ node.dx.0 ^ dx.0 ^ dy.0) as u32 & 0x8000_0000) != 0 {
        return if ((node.dy.0 ^ dx.0) as u32 & 0x8000_0000) != 0 { 1 } else { 0 };
    }

    let left = Fixed(node.dy.0 >> FRACBITS).mul(dx);
    let right = dy.mul(Fixed(node.dx.0 >> FRACBITS));
    if right < left { 0 } else { 1 }
}

/// Vanilla `P_PointOnLineSide` (`p_maputl.c`): returns 0 (front) or 1 (back).
#[inline]
pub fn point_on_line_side(x: Fixed, y: Fixed, ld: &LineDef) -> usize {
    if ld.dx.0 == 0 {
        return if x <= ld.v1.x {
            usize::from(ld.dy.0 > 0)
        } else {
            usize::from(ld.dy.0 < 0)
        };
    }
    if ld.dy.0 == 0 {
        return if y <= ld.v1.y {
            usize::from(ld.dx.0 < 0)
        } else {
            usize::from(ld.dx.0 > 0)
        };
    }

    let dx = x - ld.v1.x;
    let dy = y - ld.v1.y;
    let left = Fixed(ld.dy.0 >> FRACBITS).mul(dx);
    let right = dy.mul(Fixed(ld.dx.0 >> FRACBITS));
    if right < left { 0 } else { 1 }
}

/// Vanilla `P_BoxOnLineSide` (`p_maputl.c`): returns 0, 1, or -1 if box crosses the line.
#[inline]
pub fn box_on_line_side(tmbox: &[Fixed; 4], ld: &LineDef) -> i32 {
    let (p1, p2) = match ld.slopetype {
        SlopeType::Horizontal => {
            let mut a = i32::from(tmbox[BOXTOP] > ld.v1.y);
            let mut b = i32::from(tmbox[BOXBOTTOM] > ld.v1.y);
            if ld.dx.0 < 0 {
                a ^= 1;
                b ^= 1;
            }
            (a, b)
        }
        SlopeType::Vertical => {
            let mut a = i32::from(tmbox[BOXRIGHT] < ld.v1.x);
            let mut b = i32::from(tmbox[BOXLEFT] < ld.v1.x);
            if ld.dy.0 < 0 {
                a ^= 1;
                b ^= 1;
            }
            (a, b)
        }
        SlopeType::Positive => (
            point_on_line_side(tmbox[BOXLEFT], tmbox[BOXTOP], ld) as i32,
            point_on_line_side(tmbox[BOXRIGHT], tmbox[BOXBOTTOM], ld) as i32,
        ),
        SlopeType::Negative => (
            point_on_line_side(tmbox[BOXRIGHT], tmbox[BOXTOP], ld) as i32,
            point_on_line_side(tmbox[BOXLEFT], tmbox[BOXBOTTOM], ld) as i32,
        ),
    };

    if p1 == p2 { p1 } else { -1 }
}

/// Vanilla `P_PointOnDivlineSide` (`p_maputl.c`).
#[inline]
pub fn point_on_divline_side(x: Fixed, y: Fixed, line: &DivLine) -> usize {
    if line.dx.0 == 0 {
        return if x <= line.x {
            usize::from(line.dy.0 > 0)
        } else {
            usize::from(line.dy.0 < 0)
        };
    }
    if line.dy.0 == 0 {
        return if y <= line.y {
            usize::from(line.dx.0 < 0)
        } else {
            usize::from(line.dx.0 > 0)
        };
    }

    let dx = x - line.x;
    let dy = y - line.y;

    if ((line.dy.0 ^ line.dx.0 ^ dx.0 ^ dy.0) as u32 & 0x8000_0000) != 0 {
        return if ((line.dy.0 ^ dx.0) as u32 & 0x8000_0000) != 0 { 1 } else { 0 };
    }

    let left = Fixed(line.dy.0 >> 8).mul(Fixed(dx.0 >> 8));
    let right = Fixed(dy.0 >> 8).mul(Fixed(line.dx.0 >> 8));
    if right < left { 0 } else { 1 }
}

/// Vanilla `P_InterceptVector` (`p_maputl.c`).
impl Level {
    /// Spawn (or respawn) player `p_idx` at `mthing` (`doom_og/p_mobj.c:P_SpawnPlayer`).
    pub fn spawn_player_at_start(
        &mut self,
        players: &mut [crate::player::PlayerBody; crate::player::MAXPLAYERS],
        p_idx: usize,
        mthing: &MapThingSpawn,
        rng: &mut DoomRng,
    ) -> u8 {
        if p_idx >= crate::player::MAXPLAYERS || !self.playeringame[p_idx] {
            return 0;
        }
        let respawning = players[p_idx].player_state == crate::player::PlayerState::Reborn;
        if respawning {
            // Vanilla `G_DoReborn` (`doom_og/g_game.c:937-938`): the old player
            // mobj stays in the world as a detached corpse (`mo->player = NULL`)
            // and all mobj pointers to it remain valid. In Vudu, non-console
            // players already have a mirror mobj in `things`; detach it and
            // retarget references to it. Console players have no mirror mobj,
            // so materialize their old mobj at the death spot.
            let old_body = players[p_idx];
            let old_mirror = if p_idx != self.consoleplayer {
                self.player_mobj.get(p_idx).copied().flatten()
            } else {
                None
            };
            let corpse_idx = if let Some(idx) = old_mirror {
                let st = self.tables.states[old_body.state as usize];
                let mo = &mut self.things[idx];
                mo.state = old_body.state;
                mo.sprite = st.sprite;
                mo.frame = st.frame;
                mo.tics = old_body.tics;
                mo.x = old_body.x;
                mo.y = old_body.y;
                mo.z = old_body.z;
                mo.angle = old_body.angle;
                mo.momx = old_body.momx;
                mo.momy = old_body.momy;
                mo.momz = old_body.momz;
                mo.floorz = old_body.floorz;
                mo.ceilingz = old_body.ceilingz;
                mo.height = old_body.height;
                mo.radius = old_body.radius;
                mo.health = old_body.mobj_health;
                idx
            } else {
                self.spawn_console_corpse(&old_body)
            };
            self.retarget_player_references(players, p_idx, corpse_idx);
            // Vanilla `G_CheckSpot` (`doom_og/g_game.c:871-875`) moves the
            // detached old player mobj into `bodyque`.
            let slot = self.bodyqueslot % BODYQUESIZE;
            if self.bodyqueslot >= BODYQUESIZE {
                if let Some(evict) = self.bodyque[slot] {
                    crate::mobj::remove_mobj(self, evict);
                }
            }
            self.bodyque[slot] = Some(corpse_idx);
            self.bodyqueslot += 1;
            players[p_idx].reborn_with_tables(&self.tables);
            // Vanilla `G_DoReborn` leaves the old `MT_PLAYER` mobj in its
            // original thinker slot; it keeps sliding, cycling its death
            // state, and can still be targeted. `P_SpawnPlayer` then appends a
            // fresh `MT_PLAYER` mobj at the END of the thinker list
            // (`doom_og/p_mobj.c:665`, `p_mobj.c:531`). Replace the old Player
            // thinker slot with the detached corpse mobj and append the new
            // live player slot at the end.
            let mut placed = false;
            for t in &mut self.thinker_order {
                if matches!(*t, ThinkerRef::Player(pi) if pi == p_idx) {
                    *t = ThinkerRef::Mobj(corpse_idx);
                    placed = true;
                    break;
                }
            }
            if !placed {
                self.thinker_order.push(ThinkerRef::Mobj(corpse_idx));
            }
            self.thinker_order
                .retain(|t| !matches!(t, ThinkerRef::Player(pi) if *pi == p_idx));
            self.thinker_order.push(ThinkerRef::Player(p_idx));
        }
        let x = Fixed::from_int(mthing.x as i32);
        let y = Fixed::from_int(mthing.y as i32);
        let ss_idx = self.point_in_subsector(x, y);
        let sec_idx = self.subsectors.get(ss_idx).map(|s| s.sector).unwrap_or(0);
        let floorz = self.sectors[sec_idx].floor_height;
        let ceilingz = self.sectors[sec_idx].ceiling_height;
        let angle = ANG45.wrapping_mul((mthing.angle / 45) as u32);
        let lastlook = (rng.p_random() % 4) as u8; // `P_SpawnMobj` `lastlook`

        let p = &mut players[p_idx];
        p.x = x;
        p.y = y;
        p.z = floorz;
        p.floorz = floorz;
        p.ceilingz = ceilingz;
        p.angle = angle;
        p.momx = Fixed::ZERO;
        p.momy = Fixed::ZERO;
        p.momz = Fixed::ZERO;
        p.height = crate::player::PLAYER_HEIGHT;
        p.radius = crate::player::PLAYER_RADIUS;
        p.viewheight = crate::player::VIEWHEIGHT;
        p.deltaviewheight = Fixed::ZERO;
        p.bob = Fixed::ZERO;
        p.health = 100;
        // `P_SpawnPlayer` (`p_mobj.c:673`): `mobj->health = p->health`.
        p.mobj_health = p.health;
        p.player_state = crate::player::PlayerState::Live;
        // Vanilla `P_SpawnPlayer` creates a fresh `MT_PLAYER` via `P_SpawnMobj`,
        // which initializes state/tics from `mobjinfo[MT_PLAYER].spawnstate`.
        let spawnstate = self.tables.mobjinfo[MobjType::MT_PLAYER as usize].spawnstate;
        p.state = spawnstate;
        p.tics = self.tables.states[spawnstate as usize].tics;
        p.player_index = p_idx;
        p.usedown = true;
        p.attackdown = true;
        if self.deathmatch != 0 {
            p.cards = [true; 6];
        }
        if respawning && p_idx != self.consoleplayer {
            // Vanilla `P_SpawnPlayer` (`doom_og/p_mobj.c:665`) allocates a fresh
            // `MT_PLAYER` mobj for the respawned player instead of reusing the
            // detached corpse. The live body already carries the player's
            // thinker; `player_link` refreshes and links this new mirror.
            let info = &self.tables.mobjinfo[MobjType::MT_PLAYER as usize];
            let st = &self.tables.states[info.spawnstate as usize];
            let thing_idx = self.things.len();
            self.things.push(Mobj {
                doomednum: p_idx as i16 + 1,
                mobj_type: MobjType::MT_PLAYER,
                state: info.spawnstate,
                sprite: st.sprite,
                frame: st.frame,
                tics: st.tics,
                x,
                y,
                z: floorz,
                angle,
                momx: Fixed::ZERO,
                momy: Fixed::ZERO,
                momz: Fixed::ZERO,
                floorz,
                ceilingz,
                subsector: ss_idx,
                radius: Fixed(info.radius),
                height: Fixed(info.height),
                flags: info.flags,
                health: info.spawnhealth,
                movedir: 0,
                movecount: 0,
                reactiontime: if self.skill == 4 { 0 } else { info.reactiontime },
                threshold: 0,
                lastlook,
                target: None,
                tracer: None,
                bprev: None,
                bnext: None,
                sprev: None,
                snext: None,
                is_voodoo_doll: false,
                spawnpoint: MapThingSpawn {
                    x: mthing.x,
                    y: mthing.y,
                    angle: mthing.angle,
                    kind: p_idx as i16 + 1,
                    options: mthing.options,
                },
                anim_frame: 0,
                anim_tics: -1,
                exploding: false,
                active: true,
            });
            self.player_mobj[p_idx] = Some(thing_idx);
        }
        lastlook
    }

    /// Materialize the old `MT_PLAYER` mobj for a respawning console player.
    /// Non-console players already have a mirror mobj; console players use the
    /// blockmap sentinel instead.
    fn spawn_console_corpse(&mut self, old_body: &crate::player::PlayerBody) -> usize {
        let info = self.tables.mobjinfo[MobjType::MT_PLAYER as usize];
        let st = self.tables.states[old_body.state as usize];
        let ss_idx = self.point_in_subsector(old_body.x, old_body.y);
        let mut flags = info.flags;
        if old_body.mobj_health <= 0 {
            // Vanilla `P_KillMobj` (`doom_og/p_inter.c:675-681,705`).
            flags &= !(MF_SHOOTABLE | MF_FLOAT | MF_SKULLFLY | MF_NOGRAVITY | MF_SOLID);
            flags |= MF_CORPSE | MF_DROPOFF;
        }
        let thing_idx = self.things.len();
        self.things.push(Mobj {
            doomednum: -1,
            mobj_type: MobjType::MT_PLAYER,
            state: old_body.state,
            sprite: st.sprite,
            frame: st.frame,
            tics: old_body.tics,
            x: old_body.x,
            y: old_body.y,
            z: old_body.z,
            angle: old_body.angle,
            momx: old_body.momx,
            momy: old_body.momy,
            momz: old_body.momz,
            floorz: old_body.floorz,
            ceilingz: old_body.ceilingz,
            subsector: ss_idx,
            radius: old_body.radius,
            height: old_body.height,
            flags,
            health: old_body.mobj_health,
            movedir: 0,
            movecount: 0,
            reactiontime: info.reactiontime,
            threshold: 0,
            lastlook: 0,
            target: None,
            tracer: None,
            bprev: None,
            bnext: None,
            sprev: None,
            snext: None,
            is_voodoo_doll: false,
            spawnpoint: MapThingSpawn::default(),
            anim_frame: 0,
            anim_tics: -1,
            exploding: false,
            active: true,
        });
        self.set_thing_position(thing_idx);
        thing_idx
    }

    /// Vanilla `G_DoReborn` (`doom_og/g_game.c:937-938`) dissociates the dead
    /// player mobj; all pointers to it remain valid and keep addressing that
    /// corpse. Vudu stores player targets as `TargetRef::Player(pi)`, so on
    /// respawn redirect those references to the detached corpse mobj.
    fn retarget_player_references(
        &mut self,
        players: &mut [crate::player::PlayerBody; crate::player::MAXPLAYERS],
        p_idx: usize,
        corpse_idx: usize,
    ) {
        let stale = TargetRef::Player(p_idx);
        let fresh = TargetRef::Mobj(corpse_idx);
        for sec in &mut self.sectors {
            if sec.soundtarget == Some(stale) {
                sec.soundtarget = Some(fresh);
            }
        }
        for mo in &mut self.things {
            if mo.target == Some(stale) {
                mo.target = Some(fresh);
            }
            if mo.tracer == Some(stale) {
                mo.tracer = Some(fresh);
            }
        }
        for pb in players.iter_mut() {
            if pb.attacker == Some(stale) {
                pb.attacker = Some(fresh);
            }
        }
    }

    /// Vanilla `G_CheckSpot` (`doom_og/g_game.c:844-889`).
    pub fn check_spot(
        &mut self,
        players: &mut [crate::player::PlayerBody; crate::player::MAXPLAYERS],
        p_idx: usize,
        mthing: &MapThingSpawn,
        rng: &mut DoomRng,
    ) -> bool {
        let x = Fixed::from_int(mthing.x as i32);
        let y = Fixed::from_int(mthing.y as i32);

        // Vanilla `G_CheckSpot` (`doom_og/g_game.c:868`): reject the spot if
        // `P_CheckPosition(players[playernum].mo, x, y)` is blocked by lines,
        // things or another live player. The respawning player's body is the
        // mover (self-skipped via `player_mobj`; dead bodies are non-solid).
        // `check_position` looks up the console player's stashed body for the
        // `PLAYER_BLOCK_ID` sentinel; when the console body is currently active
        // in the caller, provide it temporarily for the check.
        let console = self.consoleplayer;
        let stash_console = console != p_idx && self.pbodies[console].is_none();
        if stash_console {
            self.pbodies[console] = Some(players[console]);
        }
        let radius = players[p_idx].radius;
        let spot_free =
            crate::collision::check_position(self, Some(&mut players[p_idx]), x, y, radius)
                .is_some();
        if stash_console {
            self.pbodies[console] = None;
        }
        if !spot_free {
            return false;
        }

        // Queue old corpse into `bodyque` if respawning
        if let Some(old_idx) = players[p_idx].thing_idx.take() {
            let slot = self.bodyqueslot % BODYQUESIZE;
            if self.bodyqueslot >= BODYQUESIZE {
                if let Some(evict) = self.bodyque[slot] {
                    crate::mobj::remove_mobj(self, evict);
                }
            }
            self.bodyque[slot] = Some(old_idx);
            self.bodyqueslot += 1;
        }

        // Spawn teleport fog (`MT_TFOG`) 20 units ahead of spawn point
        let an = ANG45.wrapping_mul((mthing.angle / 45) as u32);
        let fog_x = x + Fixed(20 * crate::tables::fine_cosine(an).0);
        let fog_y = y + Fixed(20 * crate::tables::fine_sine(an).0);
        let ss_idx = self.point_in_subsector(fog_x, fog_y);
        let sec_idx = self.subsectors.get(ss_idx).map(|s| s.sector).unwrap_or(0);
        let floorz = self.sectors[sec_idx].floor_height;
        let fog_idx = crate::mobj::spawn_mobj(self, fog_x, fog_y, floorz, MobjType::MT_TFOG, rng);
        if players[self.consoleplayer].viewheight.0 != 1 {
            self.emit_mobj_sound(fog_idx, crate::sound::SfxId::Telept);
        }
        true
    }

    /// Vanilla `P_SetupLevel` initial deathmatch spawning (`doom_og/p_setup.c:663-676`):
    /// `P_LoadThings` has finished, then every active player picks a random deathmatch
    /// start with `P_Random() % selections` and `P_SpawnPlayer` consumes `lastlook`.
    fn spawn_deathmatch_players_initial(&mut self, rng: &mut DoomRng) {
        let console_idx = self.consoleplayer;
        let mut players = [crate::player::PlayerBody::spawn_with_tables(
            &self.tables,
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::ZERO,
            0,
        ); crate::player::MAXPLAYERS];
        for (i, p) in players.iter_mut().enumerate() {
            p.player_index = i;
        }
        let selections = self.deathmatchstarts.len();
        for p_idx in 0..crate::player::MAXPLAYERS {
            if !self.playeringame[p_idx] {
                continue;
            }
            let mut chosen: Option<MapThingSpawn> = None;
            if selections >= 4 {
                for _ in 0..20 {
                    let i = (rng.p_random() as usize) % selections;
                    let spot = self.deathmatchstarts[i];
                    let sx = Fixed::from_int(spot.x as i32);
                    let sy = Fixed::from_int(spot.y as i32);
                    // `G_CheckSpot` first-spawn path: no corpse/fog RNG, just compare
                    // positions of previously spawned lower-numbered players.
                    let mut clear = true;
                    for j in 0..p_idx {
                        if self.playeringame[j] && players[j].x == sx && players[j].y == sy {
                            clear = false;
                            break;
                        }
                    }
                    if clear {
                        chosen = Some(spot);
                        break;
                    }
                }
            }
            let spot = chosen
                .or(self.playerstarts[p_idx])
                .unwrap_or_default();
            let lastlook = self.spawn_player_at_start(&mut players, p_idx, &spot, rng);
            self.pbodies[p_idx] = Some(players[p_idx]);
            if p_idx != console_idx {
                // Non-console player: blockmap mirror mobj with the same `lastlook`.
                let body = players[p_idx];
                let ss_idx = self.point_in_subsector(body.x, body.y);
                let sec_idx = self.subsectors.get(ss_idx).map(|s| s.sector).unwrap_or(0);
                let floorz = self.sectors[sec_idx].floor_height;
                let ceilingz = self.sectors[sec_idx].ceiling_height;
                let info = &self.tables.mobjinfo[MobjType::MT_PLAYER as usize];
                let st = &self.tables.states[info.spawnstate as usize];
                let thing_idx = self.things.len();
                self.things.push(Mobj {
                    doomednum: p_idx as i16 + 1,
                    mobj_type: MobjType::MT_PLAYER,
                    state: info.spawnstate,
                    sprite: st.sprite,
                    frame: st.frame,
                    tics: st.tics,
                    x: body.x,
                    y: body.y,
                    z: floorz,
                    angle: body.angle,
                    momx: Fixed::ZERO,
                    momy: Fixed::ZERO,
                    momz: Fixed::ZERO,
                    floorz,
                    ceilingz,
                    subsector: ss_idx,
                    radius: Fixed(info.radius),
                    height: Fixed(info.height),
                    flags: info.flags,
                    health: info.spawnhealth,
                    movedir: 0,
                    movecount: 0,
                    reactiontime: if self.skill == 4 { 0 } else { info.reactiontime },
                    threshold: 0,
                    lastlook,
                    target: None,
                    tracer: None,
                    bprev: None,
                    bnext: None,
                    sprev: None,
                    snext: None,
                    is_voodoo_doll: false,
                    spawnpoint: MapThingSpawn {
                        x: spot.x,
                        y: spot.y,
                        angle: spot.angle,
                        kind: p_idx as i16 + 1,
                        options: spot.options,
                    },
                    anim_frame: 0,
                    anim_tics: -1,
                    exploding: false,
                    active: true,
                });
                self.set_thing_position(thing_idx);
                self.player_mobj[p_idx] = Some(thing_idx);
            }
            self.thinker_order.push(ThinkerRef::Player(p_idx));
        }
    }

    /// Vanilla `G_DeathMatchSpawnPlayer` (`doom_og/g_game.c:897-919`).
    pub fn deathmatch_spawn_player(
        &mut self,
        players: &mut [crate::player::PlayerBody; crate::player::MAXPLAYERS],
        p_idx: usize,
        rng: &mut DoomRng,
    ) {
        let selections = self.deathmatchstarts.len();
        if selections >= 4 {
            for _ in 0..20 {
                let i = (rng.p_random() as usize) % selections;
                let spot = self.deathmatchstarts[i];
                if self.check_spot(players, p_idx, &spot, rng) {
                    let _ = self.spawn_player_at_start(players, p_idx, &spot, rng);
                    return;
                }
            }
        }
        if let Some(spot) = self.playerstarts[p_idx] {
            let _ = self.spawn_player_at_start(players, p_idx, &spot, rng);
        }
    }

    /// Vanilla `G_DoReborn` (`doom_og/g_game.c:924-967`) for netgame in-place respawn.
    pub fn do_reborn(
        &mut self,
        players: &mut [crate::player::PlayerBody; crate::player::MAXPLAYERS],
        p_idx: usize,
        rng: &mut DoomRng,
    ) {
        if !self.netgame {
            return;
        }
        if self.deathmatch != 0 {
            self.deathmatch_spawn_player(players, p_idx, rng);
            return;
        }
        if let Some(spot) = self.playerstarts[p_idx] {
            if self.check_spot(players, p_idx, &spot, rng) {
                let _ = self.spawn_player_at_start(players, p_idx, &spot, rng);
                return;
            }
        }
        for i in 0..crate::player::MAXPLAYERS {
            if let Some(spot) = self.playerstarts[i] {
                if self.check_spot(players, p_idx, &spot, rng) {
                    let _ = self.spawn_player_at_start(players, p_idx, &spot, rng);
                    return;
                }
            }
        }
        if let Some(spot) = self.playerstarts[p_idx] {
            let _ = self.spawn_player_at_start(players, p_idx, &spot, rng);
        }
    }
}

#[inline]
pub fn intercept_vector(v2: &DivLine, v1: &DivLine) -> Fixed {
    let den = Fixed(v1.dy.0 >> 8).mul(v2.dx) - Fixed(v1.dx.0 >> 8).mul(v2.dy);
    if den.0 == 0 {
        return Fixed::ZERO;
    }
    let num = Fixed((v1.x.0 - v2.x.0) >> 8).mul(v1.dy)
        + Fixed((v2.y.0 - v1.y.0) >> 8).mul(v1.dx);
    num.div(den)
}

/// Vanilla `P_AproxDistance` (`p_maputl.c`).
#[inline]
pub fn approx_distance(dx: Fixed, dy: Fixed) -> Fixed {
    let ax = dx.0.wrapping_abs();
    let ay = dy.0.wrapping_abs();
    if ax < ay {
        Fixed(ax.wrapping_add(ay).wrapping_sub(ax >> 1))
    } else {
        Fixed(ax.wrapping_add(ay).wrapping_sub(ay >> 1))
    }
}

/// Vanilla `R_PointToAngle2` (`r_main.c`).
pub fn point_to_angle(x1: Fixed, y1: Fixed, x2: Fixed, y2: Fixed) -> u32 {
    let x = x2.0.wrapping_sub(x1.0);
    let y = y2.0.wrapping_sub(y1.0);
    if x == 0 && y == 0 {
        return 0;
    }
    if x >= 0 {
        if y >= 0 {
            if x > y {
                tan_to_angle(slope_div(y as u32, x as u32))
            } else {
                ANG90.wrapping_sub(1).wrapping_sub(tan_to_angle(slope_div(x as u32, y as u32)))
            }
        } else {
            let ay = y.wrapping_neg() as u32;
            if (x as u32) > ay {
                tan_to_angle(slope_div(ay, x as u32)).wrapping_neg()
            } else {
                ANG270.wrapping_add(tan_to_angle(slope_div(x as u32, ay)))
            }
        }
    } else {
        let ax = x.wrapping_neg() as u32;
        if y >= 0 {
            if ax > (y as u32) {
                ANG180.wrapping_sub(1).wrapping_sub(tan_to_angle(slope_div(y as u32, ax)))
            } else {
                ANG90.wrapping_add(tan_to_angle(slope_div(ax, y as u32)))
            }
        } else {
            let ay = y.wrapping_neg() as u32;
            if ax > ay {
                ANG180.wrapping_add(tan_to_angle(slope_div(ay, ax)))
            } else {
                ANG270.wrapping_sub(1).wrapping_sub(tan_to_angle(slope_div(ax, ay)))
            }
        }
    }
}

impl Level {
    /// Queue a sound effect event for the host audio engine.
    #[inline]
    pub fn emit_sound(&mut self, sfx: crate::sound::SfxId, origin: crate::sound::SoundOrigin) {
        self.sound_events.push(crate::sound::SoundEvent::Start { sfx, origin });
    }

    /// Queue a mobj sound (`S_StartSound(mobj, sfx)`) using its stable origin ID.
    #[inline]
    pub fn emit_mobj_sound(&mut self, idx: usize, sfx: crate::sound::SfxId) {
        if sfx == crate::sound::SfxId::None {
            return;
        }
        let Some(mo) = self.things.get(idx) else {
            return;
        };
        let origin = crate::sound::SoundOrigin::World {
            x: mo.x.0,
            y: mo.y.0,
            id: crate::sound::mobj_origin_id(idx),
        };
        self.emit_sound(sfx, origin);
    }

    /// Allocate a stable origin ID for a synthetic (non-mobj) emitter such as a teleport fog.
    #[inline]
    pub fn alloc_synthetic_origin_id(&mut self) -> u32 {
        let id = self.next_synthetic_origin_id;
        self.next_synthetic_origin_id = id.wrapping_add(1);
        id
    }

    /// Queue a stop-sound event for a specific world origin ID.
    #[inline]
    pub fn stop_sound(&mut self, origin_id: u32) {
        self.sound_events.push(crate::sound::SoundEvent::Stop { origin_id });
    }

    /// Compute a sector's Vanilla `soundorg` (bounding-box midpoint of its linedefs)
    /// with a stable namespaced origin ID.
    pub fn sector_sound_origin(&self, sec_idx: usize) -> crate::sound::SoundOrigin {
        let mut min_x = i32::MAX;
        let mut max_x = i32::MIN;
        let mut min_y = i32::MAX;
        let mut max_y = i32::MIN;
        let mut found = false;
        for ld in &self.lines {
            if ld.front_sector == Some(sec_idx) || ld.back_sector == Some(sec_idx) {
                for v in [ld.v1, ld.v2] {
                    min_x = min_x.min(v.x.raw());
                    max_x = max_x.max(v.x.raw());
                    min_y = min_y.min(v.y.raw());
                    max_y = max_y.max(v.y.raw());
                }
                found = true;
            }
        }
        if found {
            crate::sound::SoundOrigin::World {
                x: min_x + ((max_x - min_x) >> 1),
                y: min_y + ((max_y - min_y) >> 1),
                id: crate::sound::sector_origin_id(sec_idx),
            }
        } else {
            crate::sound::SoundOrigin::Global
        }
    }
}
