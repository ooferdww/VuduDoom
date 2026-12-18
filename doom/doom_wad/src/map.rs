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

/// BSP node child leaf flag (`doomdata.h`).
pub const NF_SUBSECTOR: u16 = 0x8000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapVertex {
    pub x: i16,
    pub y: i16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapSidedef {
    pub texture_offset: i16,
    pub row_offset: i16,
    pub top_texture: [u8; 8],
    pub bottom_texture: [u8; 8],
    pub mid_texture: [u8; 8],
    pub sector: i16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapLinedef {
    pub v1: i16,
    pub v2: i16,
    pub flags: u16,
    pub special: i16,
    pub tag: i16,
    pub sidenum: [i16; 2],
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
    pub num_segs: i16,
    pub first_seg: i16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapSeg {
    pub v1: i16,
    pub v2: i16,
    pub angle: i16,
    pub linedef: i16,
    pub side: i16,
    pub offset: i16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapNode {
    pub x: i16,
    pub y: i16,
    pub dx: i16,
    pub dy: i16,
    pub bbox: [[i16; 4]; 2],
    pub children: [u16; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapThing {
    pub x: i16,
    pub y: i16,
    pub angle: i16,
    pub thing_type: i16,
    pub options: i16,
}

/// Raw parsed Vanilla map lumps ready to be loaded into `doom_sim`.
#[derive(Debug, Clone)]
pub struct MapLumps {
    pub things: Vec<MapThing>,
    pub linedefs: Vec<MapLinedef>,
    pub sidedefs: Vec<MapSidedef>,
    pub vertexes: Vec<MapVertex>,
    pub segs: Vec<MapSeg>,
    pub subsectors: Vec<MapSubsector>,
    pub nodes: Vec<MapNode>,
    pub sectors: Vec<MapSector>,
    pub reject: Vec<u8>,
    pub blockmap: Vec<u8>,
}

impl MapLumps {
    /// Load all 10 standard map lumps following the map marker (e.g. `"E1M1"` or `"MAP01"`).
    pub fn load(stack: &WadStack, map_name: &str) -> Option<Self> {
        let marker = stack.find_lump(map_name)?;
        Some(Self {
            things: parse_things(stack.lump_data(marker + ML_THINGS)?),
            linedefs: parse_linedefs(stack.lump_data(marker + ML_LINEDEFS)?),
            sidedefs: parse_sidedefs(stack.lump_data(marker + ML_SIDEDEFS)?),
            vertexes: parse_vertexes(stack.lump_data(marker + ML_VERTEXES)?),
            segs: parse_segs(stack.lump_data(marker + ML_SEGS)?),
            subsectors: parse_subsectors(stack.lump_data(marker + ML_SSECTORS)?),
            nodes: parse_nodes(stack.lump_data(marker + ML_NODES)?),
            sectors: parse_sectors(stack.lump_data(marker + ML_SECTORS)?),
            reject: stack.lump_data(marker + ML_REJECT)?.to_vec(),
            blockmap: stack.lump_data(marker + ML_BLOCKMAP)?.to_vec(),
        })
    }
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
fn bytes8(b: &[u8], o: usize) -> [u8; 8] {
    [b[o], b[o + 1], b[o + 2], b[o + 3], b[o + 4], b[o + 5], b[o + 6], b[o + 7]]
}

pub fn parse_vertexes(data: &[u8]) -> Vec<MapVertex> {
    data.chunks_exact(4)
        .map(|c| MapVertex { x: i16_le(c, 0), y: i16_le(c, 2) })
        .collect()
}

pub fn parse_sidedefs(data: &[u8]) -> Vec<MapSidedef> {
    data.chunks_exact(30)
        .map(|c| MapSidedef {
            texture_offset: i16_le(c, 0),
            row_offset: i16_le(c, 2),
            top_texture: bytes8(c, 4),
            bottom_texture: bytes8(c, 12),
            mid_texture: bytes8(c, 20),
            sector: i16_le(c, 28),
        })
        .collect()
}

pub fn parse_linedefs(data: &[u8]) -> Vec<MapLinedef> {
    data.chunks_exact(14)
        .map(|c| MapLinedef {
            v1: i16_le(c, 0),
            v2: i16_le(c, 2),
            flags: u16_le(c, 4),
            special: i16_le(c, 6),
            tag: i16_le(c, 8),
            sidenum: [i16_le(c, 10), i16_le(c, 12)],
        })
        .collect()
}

pub fn parse_sectors(data: &[u8]) -> Vec<MapSector> {
    data.chunks_exact(26)
        .map(|c| MapSector {
            floor_height: i16_le(c, 0),
            ceiling_height: i16_le(c, 2),
            floor_pic: bytes8(c, 4),
            ceiling_pic: bytes8(c, 12),
            light_level: i16_le(c, 20),
            special: i16_le(c, 22),
            tag: i16_le(c, 24),
        })
        .collect()
}

pub fn parse_subsectors(data: &[u8]) -> Vec<MapSubsector> {
    data.chunks_exact(4)
        .map(|c| MapSubsector { num_segs: i16_le(c, 0), first_seg: i16_le(c, 2) })
        .collect()
}

pub fn parse_segs(data: &[u8]) -> Vec<MapSeg> {
    data.chunks_exact(12)
        .map(|c| MapSeg {
            v1: i16_le(c, 0),
            v2: i16_le(c, 2),
            angle: i16_le(c, 4),
            linedef: i16_le(c, 6),
            side: i16_le(c, 8),
            offset: i16_le(c, 10),
        })
        .collect()
}

pub fn parse_nodes(data: &[u8]) -> Vec<MapNode> {
    data.chunks_exact(28)
        .map(|c| MapNode {
            x: i16_le(c, 0),
            y: i16_le(c, 2),
            dx: i16_le(c, 4),
            dy: i16_le(c, 6),
            bbox: [
                [i16_le(c, 8), i16_le(c, 10), i16_le(c, 12), i16_le(c, 14)],
                [i16_le(c, 16), i16_le(c, 18), i16_le(c, 20), i16_le(c, 22)],
            ],
            children: [u16_le(c, 24), u16_le(c, 26)],
        })
        .collect()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vertex_and_thing_lumps() {
        let mut vbytes = Vec::new();
        vbytes.extend_from_slice(&(-96i16).to_le_bytes());
        vbytes.extend_from_slice(&784i16.to_le_bytes());
        let verts = parse_vertexes(&vbytes);
        assert_eq!(verts, vec![MapVertex { x: -96, y: 784 }]);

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
}