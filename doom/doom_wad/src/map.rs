use crate::stack::WadStack;

/// Standard lump offsets relative to a map marker (`E1M1`, `MAP01`, etc.).
pub const ML_THINGS: usize = 1;
pub const ML_LINEDEFS: usize = 2;
pub const ML_SIDEDEFS: usize = 3;
pub const ML_VERTEXES: usize = 4;
pub const ML_SEGS: usize = 5;
pub const ML_SSECTORS: usize = 6;
pub const ML_NODES: usize = 7;
pub const ML_SECTORS: usize = 8;
pub const ML_REJECT: usize = 9;
pub const ML_BLOCKMAP: usize = 10;

/// LineDef flags (`doomdata.h`).
pub const ML_BLOCKING: u16 = 1;
pub const ML_BLOCKMONSTERS: u16 = 2;
pub const ML_TWOSIDED: u16 = 4;
pub const ML_DONTPEGTOP: u16 = 8;
pub const ML_DONTPEGBOTTOM: u16 = 16;
pub const ML_SECRET: u16 = 32;
pub const ML_SOUNDBLOCK: u16 = 64;
pub const ML_DONTDRAW: u16 = 128;
pub const ML_MAPPED: u16 = 256;
/// Boom: linedef absorbs use by player; allow multiple push/switch triggers.
pub const ML_PASSUSE: u16 = 512;

/// Linedef side index sentinel (`0xFFFF` on disk / unsigned 16-bit indices).
pub const NO_INDEX: u16 = 0xFFFF;

/// BSP node child leaf flag (`doomdata.h`, widened to 32-bit children).
pub const NF_SUBSECTOR: i32 = 0x8000_0000u32 as i32;

/// Fixed-point map coordinate constants (same `FRACBITS` scale as runtime).
pub const MAP_FRACBITS: u32 = 16;
pub const MAP_FRACUNIT: i32 = 1 << MAP_FRACBITS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapVertex {
    /// Fixed-point map coordinate (`FRACUNIT` = one map unit).
    pub x: i32,
    pub y: i32,
}

impl MapVertex {
    pub const fn from_map_units(x: i32, y: i32) -> Self {
        Self {
            x: x * MAP_FRACUNIT,
            y: y * MAP_FRACUNIT,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapSidedef {
    pub texture_offset: i16,
    pub row_offset: i16,
    pub top_texture: [u8; 8],
    pub bottom_texture: [u8; 8],
    pub mid_texture: [u8; 8],
    /// Unsigned 16-bit sector index, normalized to `0` when out of range.
    pub sector: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapLinedef {
    /// Unsigned 16-bit vertex indices.
    pub v1: u16,
    pub v2: u16,
    pub flags: u16,
    pub special: i16,
    pub tag: i16,
    /// Unsigned 16-bit side indices (`NO_INDEX` = absent side).
    pub sidenum: [u16; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapSector {
    pub floor_height: i16,
    pub ceiling_height: i16,
    pub floor_pic: [u8; 8],
    pub ceiling_pic: [u8; 8],
    pub light_level: i16,
    pub special: i16,
    pub tag: i16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapSubsector {
    pub num_segs: u32,
    pub first_seg: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapSeg {
    pub v1: u32,
    pub v2: u32,
    /// 32-bit BAM angle.
    pub angle: i32,
    pub linedef: u16,
    /// Normalized to `0` or `1`.
    pub side: i16,
    /// Recomputed fixed-point texture offset.
    pub offset: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapNode {
    /// Fixed-point partition line and bounding boxes.
    pub x: i32,
    pub y: i32,
    pub dx: i32,
    pub dy: i32,
    pub bbox: [[i32; 4]; 2],
    /// 32-bit child indices with `NF_SUBSECTOR` (`-1` is preserved for vanilla
    /// `0xFFFF` children).
    pub children: [i32; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapThing {
    pub x: i16,
    pub y: i16,
    pub angle: i16,
    pub thing_type: i16,
    pub options: i16,
}

/// Raw parsed map lumps ready to be loaded into `doom_sim`.
#[derive(Debug, Clone)]
pub struct MapLumps {
    pub things: Vec<MapThing>,
    pub linedefs: Vec<MapLinedef>,
    pub sidedefs: Vec<MapSidedef>,
    pub vertexes: Vec<MapVertex>,
    /// Original `VERTEXES` before `XNOD`/`ZNOD` replacement, kept for
    /// `BLOCKMAP` rebuild parity (the blockmap is built before extended nodes).
    pub blockmap_vertexes: Vec<MapVertex>,
    pub segs: Vec<MapSeg>,
    pub subsectors: Vec<MapSubsector>,
    pub nodes: Vec<MapNode>,
    pub sectors: Vec<MapSector>,
    pub reject: Vec<u8>,
    /// Raw or missing BLOCKMAP lump bytes; `doom_sim` expands or rebuilds the
    /// 32-bit in-memory blockmap while constructing the level.
    pub blockmap: Vec<u8>,
}

impl MapLumps {
    /// Load all standard map lumps following the map marker (e.g. `"E1M1"` or `"MAP01"`).
    pub fn load(stack: &WadStack, map_name: &str) -> Option<Self> {
        Self::load_with_options(stack, map_name, true)
    }

    /// Load map lumps with `reject_emulate` controlling Vanilla `PadRejectArray`
    /// header emulation when the `REJECT` lump is short (demo footer
    /// `overrun_reject_emulate`).
    pub fn load_with_options(
        stack: &WadStack,
        map_name: &str,
        reject_emulate: bool,
    ) -> Option<Self> {
        Self::load_with_options_full(stack, map_name, reject_emulate, false, false)
    }

    /// Extended loader with an explicit blockmap rebuild request.
    pub fn load_with_options_ex(
        stack: &WadStack,
        map_name: &str,
        reject_emulate: bool,
        force_blockmap_rebuild: bool,
    ) -> Option<Self> {
        Self::load_with_options_full(
            stack,
            map_name,
            reject_emulate,
            false,
            force_blockmap_rebuild,
        )
    }

    /// Full loader exposing the separate Vanilla overrun quirks
    /// (`overrun_reject_emulate`, `overrun_missedbackside_emulate`) and the
    /// blockmap rebuild flag.
    pub fn load_with_options_full(
        stack: &WadStack,
        map_name: &str,
        reject_emulate: bool,
        preserve_missed_backside: bool,
        force_blockmap_rebuild: bool,
    ) -> Option<Self> {
        let marker = stack.find_lump(map_name)?;

        // THINGS is read positionally. LINEDEFS..SECTORS must come from the
        // same WAD source as the marker, matching the structural check the
        // classic loader performs before attempting to read map data.
        let things_data = map_lump_data(stack, marker, ML_THINGS)?;
        let linedefs_data = required_map_lump(stack, marker, ML_LINEDEFS)?;
        let sidedefs_data = required_map_lump(stack, marker, ML_SIDEDEFS)?;
        let vertexes_data = required_map_lump(stack, marker, ML_VERTEXES)?;
        let segs_data = required_map_lump(stack, marker, ML_SEGS)?;
        let ssectors_data = required_map_lump(stack, marker, ML_SSECTORS)?;
        let nodes_data = required_map_lump(stack, marker, ML_NODES)?;
        let sectors_data = required_map_lump(stack, marker, ML_SECTORS)?;

        // REJECT and BLOCKMAP are positional like the original loader: a
        // missing/trailing lump has length 0, and short data is safely padded
        // or rebuilt instead of rejecting the map.
        let reject_data = map_lump_data(stack, marker, ML_REJECT);
        let blockmap_data = map_lump_data(stack, marker, ML_BLOCKMAP);

        let things = parse_things(things_data);
        let mut vertexes = parse_vertexes(vertexes_data);
        let blockmap_vertexes = vertexes.clone();
        let sectors = parse_sectors(sectors_data);
        if sectors.is_empty() {
            return None;
        }
        let mut sidedefs = parse_sidedefs(sidedefs_data);
        normalize_sidedef_sectors(&mut sidedefs, sectors.len());

        let mut linedefs = parse_linedefs(linedefs_data);
        if !linedefs.is_empty() && sidedefs.is_empty() {
            return None;
        }
        if !normalize_linedefs(
            &mut linedefs,
            sidedefs.len(),
            vertexes.len(),
            preserve_missed_backside,
        ) {
            return None;
        }
        unshare_scrolling_sides(&mut linedefs, &mut sidedefs);

        if is_gl_node_lump(ssectors_data)
            || is_gl_node_lump(segs_data)
            || is_gl_node_lump(nodes_data)
        {
            return None;
        }

        let subsectors;
        let mut segs;
        let mut nodes;
        let recompute_z_angles;
        if nodes_data.starts_with(b"XNOD") || nodes_data.starts_with(b"ZNOD") {
            let payload_owned;
            let payload: &[u8] = if nodes_data.starts_with(b"ZNOD") {
                payload_owned = inflate_zlib(&nodes_data[4..])?;
                &payload_owned
            } else {
                &nodes_data[4..]
            };
            let z = parse_z_nodes(payload, &vertexes)?;
            vertexes = z.vertexes;
            subsectors = z.subsectors;
            segs = z.segs;
            nodes = z.nodes;
            recompute_z_angles = true;
        } else if nodes_data.starts_with(b"xNd4\0\0\0\0") {
            subsectors = parse_subsectors_v4(ssectors_data);
            nodes = parse_nodes_v4(nodes_data);
            segs = parse_segs_v4(segs_data);
            recompute_z_angles = false;
        } else {
            subsectors = parse_subsectors(ssectors_data);
            nodes = parse_nodes(nodes_data);
            normalize_vanilla_nodes(&mut nodes, subsectors.len());
            segs = parse_segs(segs_data);
            recompute_z_angles = false;
        }

        if linedefs
            .iter()
            .any(|ld| ld.v1 as usize >= vertexes.len() || ld.v2 as usize >= vertexes.len())
        {
            return None;
        }
        normalize_segs(
            &mut segs,
            &vertexes,
            &linedefs,
            recompute_z_angles,
        )?;

        let reject = pad_short_reject(
            reject_data.unwrap_or(&[]).to_vec(),
            &linedefs,
            &sidedefs,
            sectors.len(),
            reject_emulate,
        );
        let blockmap = if force_blockmap_rebuild {
            Vec::new()
        } else {
            blockmap_data.unwrap_or(&[]).to_vec()
        };

        Some(Self {
            things,
            linedefs,
            sidedefs,
            vertexes,
            blockmap_vertexes,
            segs,
            subsectors,
            nodes,
            sectors,
            reject,
            blockmap,
        })
    }
}

fn map_lump_data<'a>(stack: &'a WadStack, marker: usize, offset: usize) -> Option<&'a [u8]> {
    let idx = marker.checked_add(offset)?;
    stack.lump_data(idx)
}

fn required_map_lump<'a>(stack: &'a WadStack, marker: usize, offset: usize) -> Option<&'a [u8]> {
    let idx = marker.checked_add(offset)?;
    if !stack.same_lump_source(marker, idx) {
        return None;
    }
    stack.lump_data(idx)
}

fn normalize_sidedef_sectors(sidedefs: &mut [MapSidedef], num_sectors: usize) {
    for sd in sidedefs {
        if sd.sector as usize >= num_sectors {
            sd.sector = 0;
        }
    }
}

fn normalize_linedefs(
    linedefs: &mut [MapLinedef],
    num_sides: usize,
    num_vertexes: usize,
    preserve_missed_backside: bool,
) -> bool {
    for ld in linedefs {
        if ld.v1 as usize >= num_vertexes || ld.v2 as usize >= num_vertexes {
            return false;
        }
        for j in 0..2 {
            let raw = ld.sidenum[j];
            if raw == NO_INDEX || raw as usize >= num_sides {
                ld.sidenum[j] = NO_INDEX;
            }
        }
        if ld.sidenum[0] == NO_INDEX {
            if num_sides == 0 {
                return false;
            }
            ld.sidenum[0] = 0;
        }
        if ld.sidenum[1] == NO_INDEX
            && (ld.flags & ML_TWOSIDED) != 0
            && !preserve_missed_backside
        {
            ld.flags &= !ML_TWOSIDED;
        }
    }
    true
}

/// Split shared sidedefs touched by Boom scrolling specials so each scrolling
/// linedef owns its texture offsets instead of accumulating speed on a shared
/// sidedef.
fn unshare_scrolling_sides(linedefs: &mut [MapLinedef], sidedefs: &mut Vec<MapSidedef>) {
    let mut affected = vec![false; linedefs.len()];
    for i in 0..linedefs.len() {
        let special = linedefs[i].special;
        if matches!(special, 48 | 85 | 255) {
            affected[i] = true;
        }
        // 254 scrolls tagged walls; 249/218 are the displacement/accelerative
        // aliases that map to 254. 1024-1026 are the tag-controlled side
        // scrollers.
        if matches!(special, 254 | 249 | 218 | 1024 | 1025 | 1026)
            && (!matches!(special, 1024 | 1025 | 1026) || linedefs[i].tag != 0)
        {
            let tag = linedefs[i].tag;
            for j in 0..linedefs.len() {
                if j != i && linedefs[j].tag == tag {
                    affected[j] = true;
                }
            }
        }
    }
    if !affected.iter().any(|&a| a) {
        return;
    }

    let mut refs = vec![0usize; sidedefs.len()];
    for ld in linedefs.iter() {
        for side in ld.sidenum {
            if side != NO_INDEX && (side as usize) < refs.len() {
                refs[side as usize] += 1;
            }
        }
    }
    for i in 0..linedefs.len() {
        if !affected[i] {
            continue;
        }
        let old = linedefs[i].sidenum[0];
        if old == NO_INDEX {
            continue;
        }
        let old_idx = old as usize;
        if old_idx >= sidedefs.len() || refs[old_idx] <= 1 {
            continue;
        }
        if sidedefs.len() >= NO_INDEX as usize {
            break;
        }
        let cloned = sidedefs[old_idx];
        let new_idx = sidedefs.len();
        sidedefs.push(cloned);
        refs.push(1);
        refs[old_idx] -= 1;
        linedefs[i].sidenum[0] = new_idx as u16;
    }
}

/// Vanilla/Chocolate-Doom `P_LoadReject` + `PadRejectArray`:
/// a REJECT lump shorter than `(numsectors^2+7)/8` is padded with the bytes of
/// an emulated `doom.exe` zone block header after the lump, then zeroes.
/// `totallines` matches `P_GroupLines`'s count of sector-line entries;
/// `rejectpad[0]` is the emulated `((totallines * 4 + 3) & ~3) + 24` zone size.
fn pad_short_reject(
    reject: Vec<u8>,
    linedefs: &[MapLinedef],
    sidedefs: &[MapSidedef],
    num_sectors: usize,
    emulate_header: bool,
) -> Vec<u8> {
    let required = (num_sectors * num_sectors + 7) / 8;
    if reject.len() >= required {
        return reject;
    }

    let side_sector = |side: u16| -> Option<u16> {
        if side == NO_INDEX {
            return None;
        }
        sidedefs.get(side as usize).map(|sd| sd.sector)
    };
    let mut totallines: usize = 0;
    for ld in linedefs {
        let front = side_sector(ld.sidenum[0]);
        if front.is_some() {
            totallines += 1;
        }
        let back = side_sector(ld.sidenum[1]);
        if back.is_some() && back != front {
            totallines += 1;
        }
    }

    let pad0 = ((totallines * 4 + 3) & !3) + 24;
    let rejectpad: [u32; 4] = [pad0 as u32, 0, 50, 0x1d4a11];
    let mut padded = vec![0u8; required];
    padded[..reject.len()].copy_from_slice(&reject);
    if emulate_header {
        for i in 0..(required - reject.len()).min(16) {
            let value = rejectpad[i / 4];
            padded[reject.len() + i] = ((value >> ((i % 4) * 8)) & 0xff) as u8;
        }
    }
    padded
}

/// Normalize an 8-byte WAD texture/flat name the way Vanilla
/// `W_CheckNumForName` normalizes its query: uppercase through the first NUL
/// and zero-pad the remainder. Mixed-case map fields are common in custom WADs
/// (and even IWADs) but Vanilla resolves all WAD names case-insensitively.
pub fn normalize_name8(raw: &[u8; 8]) -> [u8; 8] {
    let mut out = [0u8; 8];
    for i in 0..8 {
        let b = raw[i];
        if b == 0 {
            break;
        }
        out[i] = b.to_ascii_uppercase();
    }
    out
}

#[inline]
fn i16_le(b: &[u8], o: usize) -> i16 {
    i16::from_le_bytes([b[o], b[o + 1]])
}

#[inline]
fn u16_le(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}

#[inline]
fn i32_le(b: &[u8], o: usize) -> i32 {
    i32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

#[inline]
fn bytes8(b: &[u8], o: usize) -> [u8; 8] {
    [b[o], b[o + 1], b[o + 2], b[o + 3], b[o + 4], b[o + 5], b[o + 6], b[o + 7]]
}

pub fn parse_vertexes(data: &[u8]) -> Vec<MapVertex> {
    data.chunks_exact(4)
        .map(|c| MapVertex {
            x: (i16_le(c, 0) as i32) << MAP_FRACBITS,
            y: (i16_le(c, 2) as i32) << MAP_FRACBITS,
        })
        .collect()
}

pub fn parse_sidedefs(data: &[u8]) -> Vec<MapSidedef> {
    data.chunks_exact(30)
        .map(|c| MapSidedef {
            texture_offset: i16_le(c, 0),
            row_offset: i16_le(c, 2),
            top_texture: normalize_name8(&bytes8(c, 4)),
            bottom_texture: normalize_name8(&bytes8(c, 12)),
            mid_texture: normalize_name8(&bytes8(c, 20)),
            sector: u16_le(c, 28),
        })
        .collect()
}

pub fn parse_linedefs(data: &[u8]) -> Vec<MapLinedef> {
    data.chunks_exact(14)
        .map(|c| MapLinedef {
            v1: u16_le(c, 0),
            v2: u16_le(c, 2),
            flags: u16_le(c, 4),
            special: i16_le(c, 6),
            tag: i16_le(c, 8),
            sidenum: [u16_le(c, 10), u16_le(c, 12)],
        })
        .collect()
}

pub fn parse_sectors(data: &[u8]) -> Vec<MapSector> {
    data.chunks_exact(26)
        .map(|c| MapSector {
            floor_height: i16_le(c, 0),
            ceiling_height: i16_le(c, 2),
            floor_pic: normalize_name8(&bytes8(c, 4)),
            ceiling_pic: normalize_name8(&bytes8(c, 12)),
            light_level: i16_le(c, 20),
            special: i16_le(c, 22),
            tag: i16_le(c, 24),
        })
        .collect()
}

pub fn parse_subsectors(data: &[u8]) -> Vec<MapSubsector> {
    data.chunks_exact(4)
        .map(|c| MapSubsector {
            num_segs: u16_le(c, 0) as u32,
            first_seg: u16_le(c, 2) as u32,
        })
        .collect()
}

fn parse_subsectors_v4(data: &[u8]) -> Vec<MapSubsector> {
    data.chunks_exact(6)
        .map(|c| MapSubsector {
            num_segs: u16_le(c, 0) as u32,
            first_seg: i32_le(c, 2).max(0) as u32,
        })
        .collect()
}

pub fn parse_segs(data: &[u8]) -> Vec<MapSeg> {
    data.chunks_exact(12)
        .map(|c| MapSeg {
            v1: u16_le(c, 0) as u32,
            v2: u16_le(c, 2) as u32,
            angle: (i16_le(c, 4) as i32) << MAP_FRACBITS,
            linedef: u16_le(c, 6),
            side: i16_le(c, 8),
            offset: 0,
        })
        .collect()
}

fn parse_segs_v4(data: &[u8]) -> Vec<MapSeg> {
    data.chunks_exact(16)
        .map(|c| MapSeg {
            v1: i32_le(c, 0) as u32,
            v2: i32_le(c, 4) as u32,
            angle: (i16_le(c, 8) as i32) << MAP_FRACBITS,
            linedef: u16_le(c, 10),
            side: i16_le(c, 12),
            offset: 0,
        })
        .collect()
}

fn vanilla_child(raw: u16) -> i32 {
    if raw == 0xFFFF {
        -1
    } else if (raw & 0x8000) != 0 {
        ((raw & 0x7FFF) as i32) | NF_SUBSECTOR
    } else {
        raw as i32
    }
}

pub fn parse_nodes(data: &[u8]) -> Vec<MapNode> {
    data.chunks_exact(28)
        .map(|c| MapNode {
            x: (i16_le(c, 0) as i32) << MAP_FRACBITS,
            y: (i16_le(c, 2) as i32) << MAP_FRACBITS,
            dx: (i16_le(c, 4) as i32) << MAP_FRACBITS,
            dy: (i16_le(c, 6) as i32) << MAP_FRACBITS,
            bbox: [
                [
                    (i16_le(c, 8) as i32) << MAP_FRACBITS,
                    (i16_le(c, 10) as i32) << MAP_FRACBITS,
                    (i16_le(c, 12) as i32) << MAP_FRACBITS,
                    (i16_le(c, 14) as i32) << MAP_FRACBITS,
                ],
                [
                    (i16_le(c, 16) as i32) << MAP_FRACBITS,
                    (i16_le(c, 18) as i32) << MAP_FRACBITS,
                    (i16_le(c, 20) as i32) << MAP_FRACBITS,
                    (i16_le(c, 22) as i32) << MAP_FRACBITS,
                ],
            ],
            children: [vanilla_child(u16_le(c, 24)), vanilla_child(u16_le(c, 26))],
        })
        .collect()
}

fn parse_nodes_v4(data: &[u8]) -> Vec<MapNode> {
    data.get(8..)
        .map(|d| {
            d.chunks_exact(32)
                .map(|c| MapNode {
                    x: (i16_le(c, 0) as i32) << MAP_FRACBITS,
                    y: (i16_le(c, 2) as i32) << MAP_FRACBITS,
                    dx: (i16_le(c, 4) as i32) << MAP_FRACBITS,
                    dy: (i16_le(c, 6) as i32) << MAP_FRACBITS,
                    bbox: [
                        [
                            (i16_le(c, 8) as i32) << MAP_FRACBITS,
                            (i16_le(c, 10) as i32) << MAP_FRACBITS,
                            (i16_le(c, 12) as i32) << MAP_FRACBITS,
                            (i16_le(c, 14) as i32) << MAP_FRACBITS,
                        ],
                        [
                            (i16_le(c, 16) as i32) << MAP_FRACBITS,
                            (i16_le(c, 18) as i32) << MAP_FRACBITS,
                            (i16_le(c, 20) as i32) << MAP_FRACBITS,
                            (i16_le(c, 22) as i32) << MAP_FRACBITS,
                        ],
                    ],
                    children: [i32_le(c, 24), i32_le(c, 28)],
                })
                .collect()
        })
        .unwrap_or_default()
}

fn normalize_vanilla_nodes(nodes: &mut [MapNode], num_subsectors: usize) {
    for node in nodes {
        for child in &mut node.children {
            if *child == -1 {
                continue;
            }
            if (*child & NF_SUBSECTOR) != 0 {
                let mut idx = (*child & !NF_SUBSECTOR) as usize;
                if idx >= num_subsectors {
                    idx = 0;
                }
                *child = (idx as i32) | NF_SUBSECTOR;
            }
        }
    }
}

struct ZNodes {
    vertexes: Vec<MapVertex>,
    subsectors: Vec<MapSubsector>,
    segs: Vec<MapSeg>,
    nodes: Vec<MapNode>,
}

struct ByteCursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> ByteCursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn read_bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(len)?;
        let bytes = self.data.get(self.pos..end)?;
        self.pos = end;
        Some(bytes)
    }

    fn read_u8(&mut self) -> Option<u8> {
        Some(self.read_bytes(1)?[0])
    }

    fn read_u16(&mut self) -> Option<u16> {
        let b = self.read_bytes(2)?;
        Some(u16::from_le_bytes([b[0], b[1]]))
    }

    fn read_i16(&mut self) -> Option<i16> {
        let b = self.read_bytes(2)?;
        Some(i16::from_le_bytes([b[0], b[1]]))
    }

    fn read_u32(&mut self) -> Option<u32> {
        let b = self.read_bytes(4)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_i32(&mut self) -> Option<i32> {
        let b = self.read_bytes(4)?;
        Some(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}

fn parse_z_nodes(payload: &[u8], original_vertexes: &[MapVertex]) -> Option<ZNodes> {
    let mut cur = ByteCursor::new(payload);
    let org_verts = cur.read_u32()? as usize;
    let new_verts = cur.read_u32()? as usize;
    if org_verts > original_vertexes.len() {
        return None;
    }
    let new_vert_bytes = new_verts.checked_mul(8)?;
    if cur.remaining() < new_vert_bytes {
        return None;
    }
    let mut vertexes = Vec::with_capacity(org_verts.checked_add(new_verts)?);
    vertexes.extend_from_slice(&original_vertexes[..org_verts]);
    for _ in 0..new_verts {
        let x = cur.read_i32()?;
        let y = cur.read_i32()?;
        vertexes.push(MapVertex { x, y });
    }

    let num_subs = cur.read_u32()? as usize;
    if num_subs == 0 {
        return None;
    }
    let sub_bytes = num_subs.checked_mul(4)?;
    if cur.remaining() < sub_bytes {
        return None;
    }
    let mut subsectors = Vec::with_capacity(num_subs);
    let mut curr_seg: u64 = 0;
    for _ in 0..num_subs {
        let num_segs = cur.read_u32()?;
        let first_seg = u32::try_from(curr_seg).ok()?;
        subsectors.push(MapSubsector {
            num_segs,
            first_seg,
        });
        curr_seg = curr_seg.checked_add(num_segs as u64)?;
    }
    let expected_segs = u32::try_from(curr_seg).ok()?;

    let num_segs = cur.read_u32()?;
    if num_segs != expected_segs {
        return None;
    }
    let seg_bytes = (num_segs as usize).checked_mul(11)?;
    if cur.remaining() < seg_bytes {
        return None;
    }
    let mut segs = Vec::with_capacity(num_segs as usize);
    for _ in 0..num_segs {
        let v1 = cur.read_u32()?;
        let v2 = cur.read_u32()?;
        let linedef = cur.read_u16()?;
        let side = cur.read_u8()? as i16;
        segs.push(MapSeg {
            v1,
            v2,
            angle: 0,
            linedef,
            side,
            offset: 0,
        });
    }

    let num_nodes = cur.read_u32()? as usize;
    let node_bytes = num_nodes.checked_mul(32)?;
    if cur.remaining() < node_bytes {
        return None;
    }
    let mut nodes = Vec::with_capacity(num_nodes);
    for _ in 0..num_nodes {
        let x = (cur.read_i16()? as i32) << MAP_FRACBITS;
        let y = (cur.read_i16()? as i32) << MAP_FRACBITS;
        let dx = (cur.read_i16()? as i32) << MAP_FRACBITS;
        let dy = (cur.read_i16()? as i32) << MAP_FRACBITS;
        let mut bbox = [[0i32; 4]; 2];
        for side in &mut bbox {
            for value in side {
                *value = (cur.read_i16()? as i32) << MAP_FRACBITS;
            }
        }
        let children = [cur.read_i32()?, cur.read_i32()?];
        nodes.push(MapNode {
            x,
            y,
            dx,
            dy,
            bbox,
            children,
        });
    }

    Some(ZNodes {
        vertexes,
        subsectors,
        segs,
        nodes,
    })
}

fn get_offset(v1: MapVertex, v2: MapVertex) -> i32 {
    let a = (v1.x.wrapping_sub(v2.x) as f32) / (MAP_FRACUNIT as f32);
    let b = (v1.y.wrapping_sub(v2.y) as f32) / (MAP_FRACUNIT as f32);
    let d = ((a * a + b * b) as f64).sqrt() * (MAP_FRACUNIT as f64);
    d as i32
}

const ANG90: u32 = 0x4000_0000;
const ANG180: u32 = 0x8000_0000;
const ANG270: u32 = 0xC000_0000;
const SLOPERANGE: usize = 2048;

#[inline]
fn slope_div(num: u32, den: u32) -> usize {
    if den < 512 {
        return SLOPERANGE;
    }
    let ans = num.wrapping_shl(3) / (den >> 8);
    if ans as usize <= SLOPERANGE {
        ans as usize
    } else {
        SLOPERANGE
    }
}

#[inline]
fn tan_to_angle(idx: usize) -> u32 {
    TANTOANGLE[idx.min(SLOPERANGE)]
}

/// Fixed-point `R_PointToAngle2` matching the classic BAM angle table.
fn point_to_angle2(v1: MapVertex, v2: MapVertex) -> i32 {
    let mut x = v2.x.wrapping_sub(v1.x);
    let mut y = v2.y.wrapping_sub(v1.y);
    if x == 0 && y == 0 {
        return 0;
    }
    let angle = if x >= 0 {
        if y >= 0 {
            if x > y {
                tan_to_angle(slope_div(y as u32, x as u32))
            } else {
                ANG90.wrapping_sub(1).wrapping_sub(tan_to_angle(slope_div(x as u32, y as u32)))
            }
        } else {
            y = y.wrapping_neg();
            if x > y {
                tan_to_angle(slope_div(y as u32, x as u32)).wrapping_neg()
            } else {
                ANG270.wrapping_add(tan_to_angle(slope_div(x as u32, y as u32)))
            }
        }
    } else {
        x = x.wrapping_neg();
        if y >= 0 {
            if x > y {
                ANG180.wrapping_sub(1).wrapping_sub(tan_to_angle(slope_div(y as u32, x as u32)))
            } else {
                ANG90.wrapping_add(tan_to_angle(slope_div(x as u32, y as u32)))
            }
        } else {
            y = y.wrapping_neg();
            if x > y {
                ANG180.wrapping_add(tan_to_angle(slope_div(y as u32, x as u32)))
            } else {
                ANG270.wrapping_sub(1).wrapping_sub(tan_to_angle(slope_div(x as u32, y as u32)))
            }
        }
    };
    angle as i32
}

fn normalize_segs(
    segs: &mut [MapSeg],
    vertexes: &[MapVertex],
    linedefs: &[MapLinedef],
    recompute_angle: bool,
) -> Option<()> {
    for seg in segs {
        if seg.linedef as usize >= linedefs.len() {
            return None;
        }
        if seg.side != 0 && seg.side != 1 {
            seg.side = 1;
        }
        let ld = linedefs[seg.linedef as usize];
        if seg.v1 as usize >= vertexes.len() || seg.v2 as usize >= vertexes.len() {
            let side = seg.side as usize;
            let uses_front_side = ld.sidenum.get(side).copied() == Some(ld.sidenum[0]);
            if uses_front_side {
                seg.v1 = ld.v1 as u32;
                seg.v2 = ld.v2 as u32;
            } else {
                seg.v1 = ld.v2 as u32;
                seg.v2 = ld.v1 as u32;
            }
        }
        if seg.v1 as usize >= vertexes.len() || seg.v2 as usize >= vertexes.len() {
            return None;
        }
        let endpoint = (if seg.side != 0 { ld.v2 } else { ld.v1 }) as usize;
        let ep = *vertexes.get(endpoint)?;
        seg.offset = get_offset(vertexes[seg.v1 as usize], ep);
        if recompute_angle {
            seg.angle = point_to_angle2(vertexes[seg.v1 as usize], vertexes[seg.v2 as usize]);
        }
    }
    Some(())
}

fn is_gl_node_lump(data: &[u8]) -> bool {
    const MAGICS4: [&[u8; 4]; 6] = [b"XGLN", b"ZGLN", b"XGL2", b"ZGL2", b"XGL3", b"ZGL3"];
    const MAGICS_CLASSIC: [&[u8; 4]; 4] = [b"gNd2", b"gNd3", b"gNd4", b"gNd5"];
    data.get(..4).is_some_and(|head| {
        MAGICS4.iter().any(|m| head == *m) || MAGICS_CLASSIC.iter().any(|m| head == *m)
    })
}

pub fn parse_things(data: &[u8]) -> Vec<MapThing> {
    data.chunks_exact(10)
        .map(|c| MapThing {
            x: i16_le(c, 0),
            y: i16_le(c, 2),
            angle: i16_le(c, 4),
            thing_type: i16_le(c, 6),
            options: i16_le(c, 8),
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Embedded zlib/DEFLATE decoder for compressed ZNOD map nodes.
// ---------------------------------------------------------------------------

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bits: u32,
    bit_len: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            bits: 0,
            bit_len: 0,
        }
    }

    fn read(&mut self, n: u32) -> Option<u32> {
        if n == 0 {
            return Some(0);
        }
        while self.bit_len < n {
            let byte = *self.data.get(self.pos)? as u32;
            self.pos += 1;
            self.bits |= byte << self.bit_len;
            self.bit_len += 8;
        }
        let mask = (1u32 << n) - 1;
        let value = self.bits & mask;
        self.bits >>= n;
        self.bit_len -= n;
        Some(value)
    }

    fn align_byte(&mut self) {
        let drop = self.bit_len & 7;
        self.bits >>= drop;
        self.bit_len -= drop;
    }
}

struct Huffman {
    count: [u16; 16],
    symbols: Vec<u16>,
}

impl Huffman {
    fn new(lengths: &[u8]) -> Option<Self> {
        let mut count = [0u16; 16];
        for &len in lengths {
            if len > 15 {
                return None;
            }
            if len > 0 {
                count[len as usize] += 1;
            }
        }
        let mut left = 1i32;
        for len in 1..=15 {
            left <<= 1;
            left -= count[len] as i32;
            if left < 0 {
                return None;
            }
        }
        let mut offs = [0usize; 16];
        let mut total = 0usize;
        for len in 1..=15 {
            offs[len] = total;
            total += count[len] as usize;
        }
        let mut symbols = vec![0u16; total];
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                let off = offs[len as usize];
                symbols[off] = sym as u16;
                offs[len as usize] += 1;
            }
        }
        Some(Self { count, symbols })
    }

    fn decode(&self, br: &mut BitReader<'_>) -> Option<u16> {
        let mut code = 0i32;
        let mut first = 0i32;
        let mut index = 0i32;
        for len in 1..=15 {
            code |= br.read(1)? as i32;
            let count = self.count[len] as i32;
            if code - count < first {
                let pos = index + (code - first);
                if pos < 0 {
                    return None;
                }
                return self.symbols.get(pos as usize).copied();
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        None
    }
}

fn inflate_zlib(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 2 {
        return None;
    }
    let cmf = data[0];
    let flg = data[1];
    if (cmf & 0x0F) != 8 || (cmf >> 4) > 7 {
        return None;
    }
    if (((cmf as u16) << 8) | flg as u16) % 31 != 0 {
        return None;
    }
    // Preset dictionaries are not used by ZNOD streams.
    if (flg & 0x20) != 0 {
        return None;
    }
    let mut br = BitReader::new(&data[2..]);
    let mut out = Vec::new();

    const LEN_BASE: [usize; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99,
        115, 131, 163, 195, 227, 258,
    ];
    const LEN_EXTRA: [u32; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5,
        0,
    ];
    const DIST_BASE: [usize; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025,
        1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
    ];
    const DIST_EXTRA: [u32; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11,
        12, 12, 13, 13,
    ];
    const CL_ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];

    loop {
        let final_block = br.read(1)?;
        let block_type = br.read(2)?;
        match block_type {
            0 => {
                br.align_byte();
                let len = br.read(8)? | (br.read(8)? << 8);
                let nlen = br.read(8)? | (br.read(8)? << 8);
                if (len as u16) ^ (nlen as u16) != 0xFFFF {
                    return None;
                }
                for _ in 0..len {
                    out.push(br.read(8)? as u8);
                }
            }
            1 | 2 => {
                let (lit_tree, dist_tree) = if block_type == 1 {
                    let mut lit_len = [0u8; 288];
                    for l in lit_len.iter_mut().take(144) {
                        *l = 8;
                    }
                    for l in lit_len.iter_mut().take(256).skip(144) {
                        *l = 9;
                    }
                    for l in lit_len.iter_mut().take(280).skip(256) {
                        *l = 7;
                    }
                    for l in lit_len.iter_mut().skip(280) {
                        *l = 8;
                    }
                    let dist_len = [5u8; 32];
                    (Huffman::new(&lit_len)?, Huffman::new(&dist_len)?)
                } else {
                    let hlit = br.read(5)? as usize + 257;
                    let hdist = br.read(5)? as usize + 1;
                    let hclen = br.read(4)? as usize + 4;
                    let mut cl_len = [0u8; 19];
                    for &idx in CL_ORDER.iter().take(hclen) {
                        cl_len[idx] = br.read(3)? as u8;
                    }
                    let cl_tree = Huffman::new(&cl_len)?;
                    let total = hlit.checked_add(hdist)?;
                    let mut lengths = Vec::with_capacity(total);
                    while lengths.len() < total {
                        let sym = cl_tree.decode(&mut br)?;
                        match sym {
                            0..=15 => lengths.push(sym as u8),
                            16 => {
                                let prev = *lengths.last()?;
                                let repeat = 3 + br.read(2)? as usize;
                                if lengths.len().checked_add(repeat)? > total {
                                    return None;
                                }
                                for _ in 0..repeat {
                                    lengths.push(prev);
                                }
                            }
                            17 => {
                                let repeat = 3 + br.read(3)? as usize;
                                if lengths.len().checked_add(repeat)? > total {
                                    return None;
                                }
                                for _ in 0..repeat {
                                    lengths.push(0);
                                }
                            }
                            18 => {
                                let repeat = 11 + br.read(7)? as usize;
                                if lengths.len().checked_add(repeat)? > total {
                                    return None;
                                }
                                for _ in 0..repeat {
                                    lengths.push(0);
                                }
                            }
                            _ => return None,
                        }
                    }
                    let lit_decl = lengths.get(..hlit)?;
                    let dist_decl = lengths.get(hlit..total)?;
                    (Huffman::new(lit_decl)?, Huffman::new(dist_decl)?)
                };

                loop {
                    let sym = lit_tree.decode(&mut br)? as usize;
                    if sym < 256 {
                        out.push(sym as u8);
                    } else if sym == 256 {
                        break;
                    } else if sym <= 285 {
                        let li = sym - 257;
                        let len = LEN_BASE[li] + br.read(LEN_EXTRA[li])? as usize;
                        let dsym = dist_tree.decode(&mut br)? as usize;
                        if dsym >= 30 {
                            return None;
                        }
                        let dist = DIST_BASE[dsym] + br.read(DIST_EXTRA[dsym])? as usize;
                        if dist == 0 || dist > out.len() {
                            return None;
                        }
                        for _ in 0..len {
                            let byte = out[out.len() - dist];
                            out.push(byte);
                        }
                    } else {
                        return None;
                    }
                }
            }
            _ => return None,
        }
        if final_block != 0 {
            break;
        }
    }
    Some(out)
}

pub const TANTOANGLE: [u32; 2049] = [
    0, 333772, 667544, 1001315, 1335086, 1668857, 2002626, 2336395,
    2670163, 3003929, 3337694, 3671457, 4005219, 4338979, 4672736, 5006492,
    5340245, 5673995, 6007743, 6341488, 6675230, 7008968, 7342704, 7676435,
    8010164, 8343888, 8677609, 9011325, 9345037, 9678744, 10012447, 10346145,
    10679838, 11013526, 11347209, 11680887, 12014558, 12348225, 12681885, 13015539,
    13349187, 13682829, 14016464, 14350092, 14683714, 15017328, 15350936, 15684536,
    16018129, 16351714, 16685291, 17018860, 17352422, 17685974, 18019518, 18353054,
    18686582, 19020100, 19353610, 19687110, 20020600, 20354080, 20687552, 21021014,
    21354466, 21687906, 22021338, 22354758, 22688168, 23021568, 23354956, 23688332,
    24021698, 24355052, 24688396, 25021726, 25355046, 25688352, 26021648, 26354930,
    26688200, 27021456, 27354702, 27687932, 28021150, 28354356, 28687548, 29020724,
    29353888, 29687038, 30020174, 30353296, 30686404, 31019496, 31352574, 31685636,
    32018684, 32351718, 32684734, 33017736, 33350722, 33683692, 34016648, 34349584,
    34682508, 35015412, 35348300, 35681172, 36014028, 36346868, 36679688, 37012492,
    37345276, 37678044, 38010792, 38343524, 38676240, 39008936, 39341612, 39674272,
    40006912, 40339532, 40672132, 41004716, 41337276, 41669820, 42002344, 42334848,
    42667332, 42999796, 43332236, 43664660, 43997060, 44329444, 44661800, 44994140,
    45326456, 45658752, 45991028, 46323280, 46655512, 46987720, 47319908, 47652072,
    47984212, 48316332, 48648428, 48980500, 49312548, 49644576, 49976580, 50308556,
    50640512, 50972444, 51304352, 51636236, 51968096, 52299928, 52631740, 52963524,
    53295284, 53627020, 53958728, 54290412, 54622068, 54953704, 55285308, 55616888,
    55948444, 56279972, 56611472, 56942948, 57274396, 57605816, 57937212, 58268576,
    58599916, 58931228, 59262512, 59593768, 59924992, 60256192, 60587364, 60918508,
    61249620, 61580704, 61911760, 62242788, 62573788, 62904756, 63235692, 63566604,
    63897480, 64228332, 64559148, 64889940, 65220696, 65551424, 65882120, 66212788,
    66543420, 66874024, 67204600, 67535136, 67865648, 68196120, 68526568, 68856984,
    69187360, 69517712, 69848024, 70178304, 70508560, 70838776, 71168960, 71499112,
    71829224, 72159312, 72489360, 72819376, 73149360, 73479304, 73809216, 74139096,
    74468936, 74798744, 75128520, 75458264, 75787968, 76117632, 76447264, 76776864,
    77106424, 77435952, 77765440, 78094888, 78424304, 78753688, 79083032, 79412336,
    79741608, 80070840, 80400032, 80729192, 81058312, 81387392, 81716432, 82045440,
    82374408, 82703336, 83032224, 83361080, 83689896, 84018664, 84347400, 84676096,
    85004760, 85333376, 85661952, 85990488, 86318984, 86647448, 86975864, 87304240,
    87632576, 87960872, 88289128, 88617344, 88945520, 89273648, 89601736, 89929792,
    90257792, 90585760, 90913688, 91241568, 91569408, 91897200, 92224960, 92552672,
    92880336, 93207968, 93535552, 93863088, 94190584, 94518040, 94845448, 95172816,
    95500136, 95827416, 96154648, 96481832, 96808976, 97136080, 97463136, 97790144,
    98117112, 98444032, 98770904, 99097736, 99424520, 99751256, 100077944, 100404592,
    100731192, 101057744, 101384248, 101710712, 102037128, 102363488, 102689808, 103016080,
    103342312, 103668488, 103994616, 104320696, 104646736, 104972720, 105298656, 105624552,
    105950392, 106276184, 106601928, 106927624, 107253272, 107578872, 107904416, 108229920,
    108555368, 108880768, 109206120, 109531416, 109856664, 110181872, 110507016, 110832120,
    111157168, 111482168, 111807112, 112132008, 112456856, 112781648, 113106392, 113431080,
    113755720, 114080312, 114404848, 114729328, 115053760, 115378136, 115702464, 116026744,
    116350960, 116675128, 116999248, 117323312, 117647320, 117971272, 118295176, 118619024,
    118942816, 119266560, 119590248, 119913880, 120237456, 120560984, 120884456, 121207864,
    121531224, 121854528, 122177784, 122500976, 122824112, 123147200, 123470224, 123793200,
    124116120, 124438976, 124761784, 125084528, 125407224, 125729856, 126052432, 126374960,
    126697424, 127019832, 127342184, 127664472, 127986712, 128308888, 128631008, 128953072,
    129275080, 129597024, 129918912, 130240744, 130562520, 130884232, 131205888, 131527480,
    131849016, 132170496, 132491912, 132813272, 133134576, 133455816, 133776992, 134098120,
    134419184, 134740176, 135061120, 135382000, 135702816, 136023584, 136344272, 136664912,
    136985488, 137306016, 137626464, 137946864, 138267184, 138587456, 138907664, 139227808,
    139547904, 139867920, 140187888, 140507776, 140827616, 141147392, 141467104, 141786752,
    142106336, 142425856, 142745312, 143064720, 143384048, 143703312, 144022512, 144341664,
    144660736, 144979744, 145298704, 145617584, 145936400, 146255168, 146573856, 146892480,
    147211040, 147529536, 147847968, 148166336, 148484640, 148802880, 149121056, 149439152,
    149757200, 150075168, 150393072, 150710912, 151028688, 151346400, 151664048, 151981616,
    152299136, 152616576, 152933952, 153251264, 153568496, 153885680, 154202784, 154519824,
    154836784, 155153696, 155470528, 155787296, 156104000, 156420624, 156737200, 157053696,
    157370112, 157686480, 158002768, 158318976, 158635136, 158951216, 159267232, 159583168,
    159899040, 160214848, 160530592, 160846256, 161161840, 161477376, 161792832, 162108208,
    162423520, 162738768, 163053952, 163369040, 163684080, 163999040, 164313936, 164628752,
    164943504, 165258176, 165572784, 165887312, 166201776, 166516160, 166830480, 167144736,
    167458912, 167773008, 168087040, 168400992, 168714880, 169028688, 169342432, 169656096,
    169969696, 170283216, 170596672, 170910032, 171223344, 171536576, 171849728, 172162800,
    172475808, 172788736, 173101600, 173414384, 173727104, 174039728, 174352288, 174664784,
    174977200, 175289536, 175601792, 175913984, 176226096, 176538144, 176850096, 177161984,
    177473792, 177785536, 178097200, 178408784, 178720288, 179031728, 179343088, 179654368,
    179965568, 180276704, 180587744, 180898720, 181209616, 181520448, 181831184, 182141856,
    182452448, 182762960, 183073408, 183383760, 183694048, 184004240, 184314368, 184624416,
    184934400, 185244288, 185554096, 185863840, 186173504, 186483072, 186792576, 187102000,
    187411344, 187720608, 188029808, 188338912, 188647936, 188956896, 189265760, 189574560,
    189883264, 190191904, 190500448, 190808928, 191117312, 191425632, 191733872, 192042016,
    192350096, 192658096, 192966000, 193273840, 193581584, 193889264, 194196848, 194504352,
    194811792, 195119136, 195426400, 195733584, 196040688, 196347712, 196654656, 196961520,
    197268304, 197574992, 197881616, 198188144, 198494592, 198800960, 199107248, 199413456,
    199719584, 200025616, 200331584, 200637456, 200943248, 201248960, 201554576, 201860128,
    202165584, 202470960, 202776256, 203081456, 203386592, 203691632, 203996592, 204301472,
    204606256, 204910976, 205215600, 205520144, 205824592, 206128960, 206433248, 206737456,
    207041584, 207345616, 207649568, 207953424, 208257216, 208560912, 208864512, 209168048,
    209471488, 209774832, 210078112, 210381296, 210684384, 210987408, 211290336, 211593184,
    211895936, 212198608, 212501184, 212803680, 213106096, 213408432, 213710672, 214012816,
    214314880, 214616864, 214918768, 215220576, 215522288, 215823920, 216125472, 216426928,
    216728304, 217029584, 217330784, 217631904, 217932928, 218233856, 218534704, 218835472,
    219136144, 219436720, 219737216, 220037632, 220337952, 220638192, 220938336, 221238384,
    221538352, 221838240, 222138032, 222437728, 222737344, 223036880, 223336304, 223635664,
    223934912, 224234096, 224533168, 224832160, 225131072, 225429872, 225728608, 226027232,
    226325776, 226624240, 226922608, 227220880, 227519056, 227817152, 228115168, 228413088,
    228710912, 229008640, 229306288, 229603840, 229901312, 230198688, 230495968, 230793152,
    231090256, 231387280, 231684192, 231981024, 232277760, 232574416, 232870960, 233167440,
    233463808, 233760096, 234056288, 234352384, 234648384, 234944304, 235240128, 235535872,
    235831504, 236127056, 236422512, 236717888, 237013152, 237308336, 237603424, 237898416,
    238193328, 238488144, 238782864, 239077488, 239372016, 239666464, 239960816, 240255072,
    240549232, 240843312, 241137280, 241431168, 241724960, 242018656, 242312256, 242605776,
    242899200, 243192512, 243485744, 243778896, 244071936, 244364880, 244657744, 244950496,
    245243168, 245535744, 245828224, 246120608, 246412912, 246705104, 246997216, 247289216,
    247581136, 247872960, 248164688, 248456320, 248747856, 249039296, 249330640, 249621904,
    249913056, 250204128, 250495088, 250785968, 251076736, 251367424, 251658016, 251948512,
    252238912, 252529200, 252819408, 253109520, 253399536, 253689456, 253979280, 254269008,
    254558640, 254848176, 255137632, 255426976, 255716224, 256005376, 256294432, 256583392,
    256872256, 257161024, 257449696, 257738272, 258026752, 258315136, 258603424, 258891600,
    259179696, 259467696, 259755600, 260043392, 260331104, 260618704, 260906224, 261193632,
    261480960, 261768176, 262055296, 262342320, 262629248, 262916080, 263202816, 263489456,
    263776000, 264062432, 264348784, 264635024, 264921168, 265207216, 265493168, 265779024,
    266064784, 266350448, 266636000, 266921472, 267206832, 267492096, 267777264, 268062336,
    268347312, 268632192, 268916960, 269201632, 269486208, 269770688, 270055072, 270339360,
    270623552, 270907616, 271191616, 271475488, 271759296, 272042976, 272326560, 272610048,
    272893440, 273176736, 273459936, 273743040, 274026048, 274308928, 274591744, 274874432,
    275157024, 275439520, 275721920, 276004224, 276286432, 276568512, 276850528, 277132416,
    277414240, 277695936, 277977536, 278259040, 278540448, 278821728, 279102944, 279384032,
    279665056, 279945952, 280226752, 280507456, 280788064, 281068544, 281348960, 281629248,
    281909472, 282189568, 282469568, 282749440, 283029248, 283308960, 283588544, 283868032,
    284147424, 284426720, 284705920, 284985024, 285264000, 285542912, 285821696, 286100384,
    286378976, 286657440, 286935840, 287214112, 287492320, 287770400, 288048384, 288326240,
    288604032, 288881696, 289159264, 289436768, 289714112, 289991392, 290268576, 290545632,
    290822592, 291099456, 291376224, 291652896, 291929440, 292205888, 292482272, 292758528,
    293034656, 293310720, 293586656, 293862496, 294138240, 294413888, 294689440, 294964864,
    295240192, 295515424, 295790560, 296065600, 296340512, 296615360, 296890080, 297164704,
    297439200, 297713632, 297987936, 298262144, 298536256, 298810240, 299084160, 299357952,
    299631648, 299905248, 300178720, 300452128, 300725408, 300998592, 301271680, 301544640,
    301817536, 302090304, 302362976, 302635520, 302908000, 303180352, 303452608, 303724768,
    303996800, 304268768, 304540608, 304812320, 305083968, 305355520, 305626944, 305898272,
    306169472, 306440608, 306711616, 306982528, 307253344, 307524064, 307794656, 308065152,
    308335552, 308605856, 308876032, 309146112, 309416096, 309685984, 309955744, 310225408,
    310494976, 310764448, 311033824, 311303072, 311572224, 311841280, 312110208, 312379040,
    312647776, 312916416, 313184960, 313453376, 313721696, 313989920, 314258016, 314526016,
    314793920, 315061728, 315329408, 315597024, 315864512, 316131872, 316399168, 316666336,
    316933408, 317200384, 317467232, 317733984, 318000640, 318267200, 318533632, 318799968,
    319066208, 319332352, 319598368, 319864288, 320130112, 320395808, 320661408, 320926912,
    321192320, 321457632, 321722816, 321987904, 322252864, 322517760, 322782528, 323047200,
    323311744, 323576192, 323840544, 324104800, 324368928, 324632992, 324896928, 325160736,
    325424448, 325688096, 325951584, 326215008, 326478304, 326741504, 327004608, 327267584,
    327530464, 327793248, 328055904, 328318496, 328580960, 328843296, 329105568, 329367712,
    329629760, 329891680, 330153536, 330415264, 330676864, 330938400, 331199808, 331461120,
    331722304, 331983392, 332244384, 332505280, 332766048, 333026752, 333287296, 333547776,
    333808128, 334068384, 334328544, 334588576, 334848512, 335108352, 335368064, 335627712,
    335887200, 336146624, 336405920, 336665120, 336924224, 337183200, 337442112, 337700864,
    337959552, 338218112, 338476576, 338734944, 338993184, 339251328, 339509376, 339767296,
    340025120, 340282848, 340540480, 340797984, 341055392, 341312704, 341569888, 341826976,
    342083968, 342340832, 342597600, 342854272, 343110848, 343367296, 343623648, 343879904,
    344136032, 344392064, 344648000, 344903808, 345159520, 345415136, 345670656, 345926048,
    346181344, 346436512, 346691616, 346946592, 347201440, 347456224, 347710880, 347965440,
    348219872, 348474208, 348728448, 348982592, 349236608, 349490528, 349744320, 349998048,
    350251648, 350505152, 350758528, 351011808, 351264992, 351518048, 351771040, 352023872,
    352276640, 352529280, 352781824, 353034272, 353286592, 353538816, 353790944, 354042944,
    354294880, 354546656, 354798368, 355049952, 355301440, 355552800, 355804096, 356055264,
    356306304, 356557280, 356808128, 357058848, 357309504, 357560032, 357810464, 358060768,
    358311008, 358561088, 358811104, 359060992, 359310784, 359560480, 359810048, 360059520,
    360308896, 360558144, 360807296, 361056352, 361305312, 361554144, 361802880, 362051488,
    362300032, 362548448, 362796736, 363044960, 363293056, 363541024, 363788928, 364036704,
    364284384, 364531936, 364779392, 365026752, 365274016, 365521152, 365768192, 366015136,
    366261952, 366508672, 366755296, 367001792, 367248192, 367494496, 367740704, 367986784,
    368232768, 368478656, 368724416, 368970080, 369215648, 369461088, 369706432, 369951680,
    370196800, 370441824, 370686752, 370931584, 371176288, 371420896, 371665408, 371909792,
    372154080, 372398272, 372642336, 372886304, 373130176, 373373952, 373617600, 373861152,
    374104608, 374347936, 374591168, 374834304, 375077312, 375320224, 375563040, 375805760,
    376048352, 376290848, 376533248, 376775520, 377017696, 377259776, 377501728, 377743584,
    377985344, 378227008, 378468544, 378709984, 378951328, 379192544, 379433664, 379674688,
    379915584, 380156416, 380397088, 380637696, 380878176, 381118560, 381358848, 381599040,
    381839104, 382079072, 382318912, 382558656, 382798304, 383037856, 383277280, 383516640,
    383755840, 383994976, 384233984, 384472896, 384711712, 384950400, 385188992, 385427488,
    385665888, 385904160, 386142336, 386380384, 386618368, 386856224, 387093984, 387331616,
    387569152, 387806592, 388043936, 388281152, 388518272, 388755296, 388992224, 389229024,
    389465728, 389702336, 389938816, 390175200, 390411488, 390647680, 390883744, 391119712,
    391355584, 391591328, 391826976, 392062528, 392297984, 392533312, 392768544, 393003680,
    393238720, 393473632, 393708448, 393943168, 394177760, 394412256, 394646656, 394880960,
    395115136, 395349216, 395583200, 395817088, 396050848, 396284512, 396518080, 396751520,
    396984864, 397218112, 397451264, 397684288, 397917248, 398150080, 398382784, 398615424,
    398847936, 399080320, 399312640, 399544832, 399776928, 400008928, 400240832, 400472608,
    400704288, 400935872, 401167328, 401398720, 401629984, 401861120, 402092192, 402323136,
    402553984, 402784736, 403015360, 403245888, 403476320, 403706656, 403936896, 404167008,
    404397024, 404626944, 404856736, 405086432, 405316032, 405545536, 405774912, 406004224,
    406233408, 406462464, 406691456, 406920320, 407149088, 407377760, 407606336, 407834784,
    408063136, 408291392, 408519520, 408747584, 408975520, 409203360, 409431072, 409658720,
    409886240, 410113664, 410340992, 410568192, 410795296, 411022304, 411249216, 411476032,
    411702720, 411929312, 412155808, 412382176, 412608480, 412834656, 413060736, 413286720,
    413512576, 413738336, 413964000, 414189568, 414415040, 414640384, 414865632, 415090784,
    415315840, 415540800, 415765632, 415990368, 416215008, 416439552, 416663968, 416888288,
    417112512, 417336640, 417560672, 417784576, 418008384, 418232096, 418455712, 418679200,
    418902624, 419125920, 419349120, 419572192, 419795200, 420018080, 420240864, 420463552,
    420686144, 420908608, 421130976, 421353280, 421575424, 421797504, 422019488, 422241344,
    422463104, 422684768, 422906336, 423127776, 423349120, 423570400, 423791520, 424012576,
    424233536, 424454368, 424675104, 424895744, 425116288, 425336736, 425557056, 425777280,
    425997408, 426217440, 426437376, 426657184, 426876928, 427096544, 427316064, 427535488,
    427754784, 427974016, 428193120, 428412128, 428631040, 428849856, 429068544, 429287168,
    429505664, 429724064, 429942368, 430160576, 430378656, 430596672, 430814560, 431032352,
    431250048, 431467616, 431685120, 431902496, 432119808, 432336992, 432554080, 432771040,
    432987936, 433204736, 433421408, 433637984, 433854464, 434070848, 434287104, 434503296,
    434719360, 434935360, 435151232, 435367008, 435582656, 435798240, 436013696, 436229088,
    436444352, 436659520, 436874592, 437089568, 437304416, 437519200, 437733856, 437948416,
    438162880, 438377248, 438591520, 438805696, 439019744, 439233728, 439447584, 439661344,
    439875008, 440088576, 440302048, 440515392, 440728672, 440941824, 441154880, 441367872,
    441580736, 441793472, 442006144, 442218720, 442431168, 442643552, 442855808, 443067968,
    443280032, 443492000, 443703872, 443915648, 444127296, 444338880, 444550336, 444761696,
    444972992, 445184160, 445395232, 445606176, 445817056, 446027840, 446238496, 446449088,
    446659552, 446869920, 447080192, 447290400, 447500448, 447710432, 447920320, 448130112,
    448339776, 448549376, 448758848, 448968224, 449177536, 449386720, 449595808, 449804800,
    450013664, 450222464, 450431168, 450639776, 450848256, 451056640, 451264960, 451473152,
    451681248, 451889248, 452097152, 452304960, 452512672, 452720288, 452927808, 453135232,
    453342528, 453549760, 453756864, 453963904, 454170816, 454377632, 454584384, 454791008,
    454997536, 455203968, 455410304, 455616544, 455822688, 456028704, 456234656, 456440512,
    456646240, 456851904, 457057472, 457262912, 457468256, 457673536, 457878688, 458083744,
    458288736, 458493600, 458698368, 458903040, 459107616, 459312096, 459516480, 459720768,
    459924960, 460129056, 460333056, 460536960, 460740736, 460944448, 461148064, 461351584,
    461554976, 461758304, 461961536, 462164640, 462367680, 462570592, 462773440, 462976160,
    463178816, 463381344, 463583776, 463786144, 463988384, 464190560, 464392608, 464594560,
    464796448, 464998208, 465199872, 465401472, 465602944, 465804320, 466005600, 466206816,
    466407904, 466608896, 466809824, 467010624, 467211328, 467411936, 467612480, 467812896,
    468013216, 468213440, 468413600, 468613632, 468813568, 469013440, 469213184, 469412832,
    469612416, 469811872, 470011232, 470210528, 470409696, 470608800, 470807776, 471006688,
    471205472, 471404192, 471602784, 471801312, 471999712, 472198048, 472396288, 472594400,
    472792448, 472990400, 473188256, 473385984, 473583648, 473781216, 473978688, 474176064,
    474373344, 474570528, 474767616, 474964608, 475161504, 475358336, 475555040, 475751648,
    475948192, 476144608, 476340928, 476537184, 476733312, 476929376, 477125344, 477321184,
    477516960, 477712640, 477908224, 478103712, 478299104, 478494400, 478689600, 478884704,
    479079744, 479274656, 479469504, 479664224, 479858880, 480053408, 480247872, 480442240,
    480636512, 480830656, 481024736, 481218752, 481412640, 481606432, 481800128, 481993760,
    482187264, 482380704, 482574016, 482767264, 482960416, 483153472, 483346432, 483539296,
    483732064, 483924768, 484117344, 484309856, 484502240, 484694560, 484886784, 485078912,
    485270944, 485462880, 485654720, 485846464, 486038144, 486229696, 486421184, 486612576,
    486803840, 486995040, 487186176, 487377184, 487568096, 487758912, 487949664, 488140320,
    488330880, 488521312, 488711712, 488901984, 489092160, 489282240, 489472256, 489662176,
    489851968, 490041696, 490231328, 490420896, 490610336, 490799712, 490988960, 491178144,
    491367232, 491556224, 491745120, 491933920, 492122656, 492311264, 492499808, 492688256,
    492876608, 493064864, 493253056, 493441120, 493629120, 493817024, 494004832, 494192544,
    494380160, 494567712, 494755136, 494942496, 495129760, 495316928, 495504000, 495691008,
    495877888, 496064704, 496251424, 496438048, 496624608, 496811040, 496997408, 497183680,
    497369856, 497555936, 497741920, 497927840, 498113632, 498299360, 498484992, 498670560,
    498856000, 499041376, 499226656, 499411840, 499596928, 499781920, 499966848, 500151680,
    500336416, 500521056, 500705600, 500890080, 501074464, 501258752, 501442944, 501627040,
    501811072, 501995008, 502178848, 502362592, 502546240, 502729824, 502913312, 503096704,
    503280000, 503463232, 503646368, 503829408, 504012352, 504195200, 504377984, 504560672,
    504743264, 504925760, 505108192, 505290496, 505472736, 505654912, 505836960, 506018944,
    506200832, 506382624, 506564320, 506745952, 506927488, 507108928, 507290272, 507471552,
    507652736, 507833824, 508014816, 508195744, 508376576, 508557312, 508737952, 508918528,
    509099008, 509279392, 509459680, 509639904, 509820032, 510000064, 510180000, 510359872,
    510539648, 510719328, 510898944, 511078432, 511257856, 511437216, 511616448, 511795616,
    511974688, 512153664, 512332576, 512511392, 512690112, 512868768, 513047296, 513225792,
    513404160, 513582432, 513760640, 513938784, 514116800, 514294752, 514472608, 514650368,
    514828064, 515005664, 515183168, 515360608, 515537952, 515715200, 515892352, 516069440,
    516246432, 516423328, 516600160, 516776896, 516953536, 517130112, 517306592, 517482976,
    517659264, 517835488, 518011616, 518187680, 518363648, 518539520, 518715296, 518891008,
    519066624, 519242144, 519417600, 519592960, 519768256, 519943424, 520118528, 520293568,
    520468480, 520643328, 520818112, 520992800, 521167392, 521341888, 521516320, 521690656,
    521864896, 522039072, 522213152, 522387168, 522561056, 522734912, 522908640, 523082304,
    523255872, 523429376, 523602784, 523776096, 523949312, 524122464, 524295552, 524468512,
    524641440, 524814240, 524986976, 525159616, 525332192, 525504640, 525677056, 525849344,
    526021568, 526193728, 526365792, 526537760, 526709632, 526881440, 527053152, 527224800,
    527396352, 527567840, 527739200, 527910528, 528081728, 528252864, 528423936, 528594880,
    528765760, 528936576, 529107296, 529277920, 529448480, 529618944, 529789344, 529959648,
    530129856, 530300000, 530470048, 530640000, 530809888, 530979712, 531149440, 531319072,
    531488608, 531658080, 531827488, 531996800, 532166016, 532335168, 532504224, 532673184,
    532842080, 533010912, 533179616, 533348288, 533516832, 533685312, 533853728, 534022048,
    534190272, 534358432, 534526496, 534694496, 534862400, 535030240, 535197984, 535365632,
    535533216, 535700704, 535868128, 536035456, 536202720, 536369888, 536536992, 536704000,
    536870912,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vertex_and_thing_lumps() {
        let mut vbytes = Vec::new();
        vbytes.extend_from_slice(&(-96i16).to_le_bytes());
        vbytes.extend_from_slice(&784i16.to_le_bytes());
        let verts = parse_vertexes(&vbytes);
        assert_eq!(
            verts,
            vec![MapVertex {
                x: -96 * MAP_FRACUNIT,
                y: 784 * MAP_FRACUNIT
            }]
        );

        let mut tbytes = Vec::new();
        for v in [-96i16, 784, 90, 1, 7] {
            tbytes.extend_from_slice(&v.to_le_bytes());
        }
        let things = parse_things(&tbytes);
        assert_eq!(
            things,
            vec![MapThing { x: -96, y: 784, angle: 90, thing_type: 1, options: 7 }]
        );
    }

    #[test]
    fn parses_unsigned_linedef_and_sidedef_indices() {
        let mut side = vec![0u8; 30];
        side[28..30].copy_from_slice(&0x8001u16.to_le_bytes());
        let sides = parse_sidedefs(&side);
        assert_eq!(sides[0].sector, 0x8001);

        let mut line = vec![0u8; 14];
        line[0..2].copy_from_slice(&0xFFFEu16.to_le_bytes());
        line[2..4].copy_from_slice(&0x8002u16.to_le_bytes());
        line[10..12].copy_from_slice(&0xFFFEu16.to_le_bytes());
        line[12..14].copy_from_slice(&NO_INDEX.to_le_bytes());
        let lines = parse_linedefs(&line);
        assert_eq!(lines[0].v1, 0xFFFE);
        assert_eq!(lines[0].v2, 0x8002);
        assert_eq!(lines[0].sidenum, [0xFFFE, NO_INDEX]);
    }

    #[test]
    fn normalizes_vanilla_node_children_and_rejects_invalid_subsectors() {
        let mut raw = vec![0u8; 28];
        raw[24..26].copy_from_slice(&0xFFFFu16.to_le_bytes());
        raw[26..28].copy_from_slice(&0x8003u16.to_le_bytes());
        let mut nodes = parse_nodes(&raw);
        assert_eq!(nodes[0].children, [-1, NF_SUBSECTOR | 3]);
        normalize_vanilla_nodes(&mut nodes, 2);
        assert_eq!(nodes[0].children, [-1, NF_SUBSECTOR]);
    }

    #[test]
    fn parses_deepbsp_v4_subsectors_nodes_and_segs() {
        let mut subs = vec![0u8; 6];
        subs[0..2].copy_from_slice(&2u16.to_le_bytes());
        subs[2..6].copy_from_slice(&0x0001_0005i32.to_le_bytes());
        let s = parse_subsectors_v4(&subs);
        assert_eq!(s, vec![MapSubsector { num_segs: 2, first_seg: 0x0001_0005 }]);

        let mut nodes = vec![0u8; 8 + 32];
        nodes[..8].copy_from_slice(b"xNd4\0\0\0\0");
        nodes[8..10].copy_from_slice(&(-4i16).to_le_bytes());
        nodes[32..36].copy_from_slice(&(-1i32).to_le_bytes());
        nodes[36..40].copy_from_slice(&(NF_SUBSECTOR | 7).to_le_bytes());
        let n = parse_nodes_v4(&nodes);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].x, -4 * MAP_FRACUNIT);
        assert_eq!(n[0].children, [-1, NF_SUBSECTOR | 7]);

        let mut seg = vec![0u8; 16];
        seg[0..4].copy_from_slice(&(-1i32).to_le_bytes());
        seg[4..8].copy_from_slice(&3i32.to_le_bytes());
        seg[10..12].copy_from_slice(&5u16.to_le_bytes());
        seg[12..14].copy_from_slice(&2i16.to_le_bytes());
        let segs = parse_segs_v4(&seg);
        assert_eq!(segs[0].v1, u32::MAX);
        assert_eq!(segs[0].v2, 3);
        assert_eq!(segs[0].linedef, 5);
        assert_eq!(segs[0].side, 2);
    }

    #[test]
    fn parses_znod_payload_and_inflates_zlib_block() {
        let mut payload = Vec::new();
        payload.extend_from_slice(&1u32.to_le_bytes()); // orgVerts
        payload.extend_from_slice(&1u32.to_le_bytes()); // newVerts
        payload.extend_from_slice(&(10 * MAP_FRACUNIT).to_le_bytes());
        payload.extend_from_slice(&(-20 * MAP_FRACUNIT).to_le_bytes());
        payload.extend_from_slice(&1u32.to_le_bytes()); // numSubs
        payload.extend_from_slice(&1u32.to_le_bytes()); // numsegs
        payload.extend_from_slice(&1u32.to_le_bytes()); // numSegs
        payload.extend_from_slice(&0u32.to_le_bytes()); // v1
        payload.extend_from_slice(&1u32.to_le_bytes()); // v2
        payload.extend_from_slice(&0u16.to_le_bytes()); // linedef
        payload.push(0); // side
        payload.extend_from_slice(&0u32.to_le_bytes()); // numNodes

        let original = vec![MapVertex::from_map_units(0, 0)];
        let z = parse_z_nodes(&payload, &original).expect("znod payload");
        assert_eq!(z.vertexes.len(), 2);
        assert_eq!(z.vertexes[0], original[0]);
        assert_eq!(z.vertexes[1], MapVertex::from_map_units(10, -20));
        let mut bad_payload = payload.clone();
        bad_payload[..4].copy_from_slice(&2u32.to_le_bytes());
        assert!(parse_z_nodes(&bad_payload, &original).is_none());
        assert_eq!(
            z.subsectors,
            vec![MapSubsector { num_segs: 1, first_seg: 0 }]
        );
        assert_eq!(z.segs.len(), 1);

        // Minimal zlib stream using a stored DEFLATE block around "hi".
        let zlib = [
            0x78, 0x01, 0x01, 0x02, 0x00, 0xFD, 0xFF, b'h', b'i', 0x00, 0x00, 0x00, 0x00,
        ];
        assert_eq!(inflate_zlib(&zlib).unwrap(), b"hi");
    }

    #[test]
    fn normalizes_seg_fallback_offset_and_side() {
        let vertexes = vec![
            MapVertex::from_map_units(0, 0),
            MapVertex::from_map_units(3, 4),
        ];
        let lines = vec![MapLinedef {
            v1: 0,
            v2: 1,
            flags: 0,
            special: 0,
            tag: 0,
            sidenum: [0, 0],
        }];
        let mut segs = vec![MapSeg {
            v1: 99,
            v2: 1,
            angle: 0,
            linedef: 0,
            side: 7,
            offset: 0,
        }];
        normalize_segs(&mut segs, &vertexes, &lines, true).unwrap();
        assert_eq!(segs[0].side, 1);
        assert_eq!(segs[0].v1, 0);
        assert_eq!(segs[0].v2, 1);
        assert_eq!(segs[0].offset, 5 * MAP_FRACUNIT);
    }

    #[test]
    fn unshares_scrolling_sides_without_touching_other_walls() {
        let mut sides = vec![
            MapSidedef {
                texture_offset: 0,
                row_offset: 0,
                top_texture: [0; 8],
                bottom_texture: [0; 8],
                mid_texture: [0; 8],
                sector: 0,
            };
            1
        ];
        let mut lines = vec![
            MapLinedef {
                v1: 0,
                v2: 1,
                flags: 0,
                special: 48,
                tag: 0,
                sidenum: [0, NO_INDEX],
            },
            MapLinedef {
                v1: 1,
                v2: 2,
                flags: 0,
                special: 0,
                tag: 0,
                sidenum: [0, NO_INDEX],
            },
        ];
        unshare_scrolling_sides(&mut lines, &mut sides);
        assert_eq!(sides.len(), 2);
        assert_ne!(lines[0].sidenum[0], lines[1].sidenum[0]);
    }

    #[test]
    fn normalizes_linedef_sides_and_missed_backside_option() {
        let base = MapLinedef {
            v1: 0,
            v2: 1,
            flags: ML_TWOSIDED,
            special: 0,
            tag: 0,
            sidenum: [NO_INDEX, NO_INDEX],
        };
        let mut lines = vec![base];
        assert!(normalize_linedefs(&mut lines, 1, 2, false));
        assert_eq!(lines[0].sidenum, [0, NO_INDEX]);
        assert_eq!(lines[0].flags & ML_TWOSIDED, 0);

        let mut lines = vec![base];
        assert!(normalize_linedefs(&mut lines, 1, 2, true));
        assert_eq!(lines[0].sidenum, [0, NO_INDEX]);
        assert_ne!(lines[0].flags & ML_TWOSIDED, 0);

        let mut lines = vec![MapLinedef {
            v1: 0,
            v2: 1,
            flags: ML_TWOSIDED,
            special: 0,
            tag: 0,
            sidenum: [9, 0],
        }];
        assert!(normalize_linedefs(&mut lines, 1, 2, false));
        assert_eq!(lines[0].sidenum, [0, 0]);
        assert_ne!(lines[0].flags & ML_TWOSIDED, 0);

        let mut lines = vec![MapLinedef {
            v1: 2,
            v2: 1,
            flags: 0,
            special: 0,
            tag: 0,
            sidenum: [0, NO_INDEX],
        }];
        assert!(!normalize_linedefs(&mut lines, 1, 2, false));
    }

    #[test]
    fn pads_short_reject_and_only_emulates_header_when_requested() {
        let side = |sector: u16| MapSidedef {
            texture_offset: 0,
            row_offset: 0,
            top_texture: [0; 8],
            bottom_texture: [0; 8],
            mid_texture: [0; 8],
            sector,
        };
        let sides = vec![side(0), side(1)];
        let line = |sidenum: [u16; 2]| MapLinedef {
            v1: 0,
            v2: 1,
            flags: 0,
            special: 0,
            tag: 0,
            sidenum,
        };
        let lines = vec![line([0, 1]), line([1, NO_INDEX])];

        let plain = pad_short_reject(vec![0xAA], &lines, &sides, 12, false);
        assert_eq!(plain.len(), 18);
        assert_eq!(plain[0], 0xAA);
        assert!(plain[1..].iter().all(|&b| b == 0));

        let emulated = pad_short_reject(Vec::new(), &lines, &sides, 12, true);
        assert_eq!(emulated.len(), 18);
        let header = [
            0x24u8, 0, 0, 0, 0, 0, 0, 0, 50, 0, 0, 0, 0x11, 0x4a, 0x1d, 0,
        ];
        assert_eq!(&emulated[..16], &header[..]);
        assert_eq!(&emulated[16..], &[0u8, 0][..]);

        let long = vec![0x55; 18];
        assert_eq!(
            pad_short_reject(long.clone(), &lines, &sides, 12, true),
            long
        );
    }

    #[test]
    fn unshares_tagged_side_scroller_targets() {
        let side = MapSidedef {
            texture_offset: 0,
            row_offset: 0,
            top_texture: [0; 8],
            bottom_texture: [0; 8],
            mid_texture: [0; 8],
            sector: 0,
        };
        let mut sides = vec![side];
        let mut lines = vec![
            MapLinedef {
                v1: 0,
                v2: 1,
                flags: 0,
                special: 1025,
                tag: 7,
                sidenum: [0, NO_INDEX],
            },
            MapLinedef {
                v1: 1,
                v2: 2,
                flags: 0,
                special: 0,
                tag: 7,
                sidenum: [0, NO_INDEX],
            },
            MapLinedef {
                v1: 2,
                v2: 3,
                flags: 0,
                special: 0,
                tag: 8,
                sidenum: [0, NO_INDEX],
            },
        ];
        unshare_scrolling_sides(&mut lines, &mut sides);
        assert_eq!(sides.len(), 2);
        assert_eq!(lines[0].sidenum[0], 0);
        assert_ne!(lines[1].sidenum[0], 0);
        assert_eq!(lines[2].sidenum[0], 0);
    }
}
