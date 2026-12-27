//! Vanilla Doom 1.10 savegame core serialization/parsing (Phases 1 & 2) and
//! the lossless Vudu native extension (Phase 3).
//!
//! Pure simulation-side code: no OS/file I/O and no `unsafe`. The Vanilla core
//! format and native extension layout are defined in `SAVELOAD_FORMAT_SPEC.md`.

use std::collections::HashMap;
use std::fmt;

use doom_wad::map::{NF_SUBSECTOR, NO_INDEX};
use doom_wad::stack::WadStack;

use crate::boom::{
    BoomOptions, BoomRng, BoomSecActor, BoomSecNode, BoomState, BoomTouching, FrictionThinker,
    PusherThinker, PusherType, ScrollThinker, ScrollType,
};
use crate::compat::CompatFlags;
use crate::demo::TicCmd;
use crate::doors::{CrushMode, DoorThinker, DoorType};
use crate::fixed::{Fixed, FRACBITS, FRACUNIT};
use crate::game_tables::GameTables;
use crate::info::{MobjType, SpriteNum, StateNum};
use crate::level::{
    ItemRespawnEntry, Level, TeleportDest, ThinkerRef, BODYQUESIZE, ITEMQUESIZE, MAPBLOCKSHIFT,
    PLAYER_BLOCK_ID,
};
use crate::lights::LightThinker;
use crate::player::{MessageKey, PlayerBody, PlayerState, MAXPLAYERS};
use crate::rng::DoomRng;
use crate::savegame_tables::{
    mobj_type_from_index, mobj_type_to_index, sprite_from_index, sprite_to_index, state_from_index,
    state_to_index,
};
use crate::sound::SfxId;
use crate::specials::{
    CeilingThinker, CeilingType, ElevatorThinker, FloorThinker, FloorType, PlatStatus,
    PlatThinker, PlatType,
};
use crate::switches::{Button, SwitchWhere, MAXBUTTONS};
use crate::things::{
    MapThingSpawn, Mobj, TargetRef, MF_NOBLOCKMAP, MF_NOSECTOR,
};
use crate::weapons::{
    flash_state_from_wire, flash_wire_index, psprite_state_from_wire, psprite_wire_index,
    FlashState, Missile, MissileKind, PspriteState, Puff, TeleportFog, WeaponState, TFOG_FRAMES,
    WP_NOCHANGE,
};

pub const SAVEGAMESIZE: usize = 0x2c000; // 180,224
pub const SAVESTRINGSIZE: usize = 24;
pub const VERSIONSIZE: usize = 16;
pub const VERSION: u32 = 110;
pub const MAX_NATIVE_SAVE_SIZE: usize = 16 * 1024 * 1024;
pub const MOBJ_SIZESAVE: usize = 154;
pub const PLAYER_RECORD_SIZE: usize = 280;
pub const CONSISTENCY_BYTE: u8 = 0x1d;

pub const TC_END: u8 = 0;
pub const TC_MOBJ: u8 = 1;

pub const TC_CEILING: u8 = 0;
pub const TC_DOOR: u8 = 1;
pub const TC_FLOOR: u8 = 2;
pub const TC_PLAT: u8 = 3;
pub const TC_FLASH: u8 = 4;
pub const TC_STROBE: u8 = 5;
pub const TC_GLOW: u8 = 6;
pub const TC_ENDSPECIALS: u8 = 7;

const MAX_RECORDS: usize = 1_000_000;

/// Rich serialization/parse error with byte offset context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveError {
    pub context: &'static str,
    pub offset: Option<usize>,
    pub detail: String,
}

impl SaveError {
    fn new(context: &'static str, detail: impl Into<String>) -> Self {
        Self {
            context,
            offset: None,
            detail: detail.into(),
        }
    }

    fn at(context: &'static str, offset: usize, detail: impl Into<String>) -> Self {
        Self {
            context,
            offset: Some(offset),
            detail: detail.into(),
        }
    }
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.offset {
            Some(off) => write!(f, "{} at byte {}: {}", self.context, off, self.detail),
            None => write!(f, "{}: {}", self.context, self.detail),
        }
    }
}

impl std::error::Error for SaveError {}

pub type SaveResult<T> = Result<T, SaveError>;

fn fail<T>(context: &'static str, detail: impl Into<String>) -> SaveResult<T> {
    Err(SaveError::new(context, detail))
}

// ---------------------------------------------------------------------------
// Bounded writer / reader primitives
// ---------------------------------------------------------------------------

/// Bounded little-endian writer with a hard size cap.
pub struct Writer {
    buf: Vec<u8>,
    limit: usize,
}

impl Writer {
    pub fn new(limit: usize) -> Self {
        Self {
            buf: Vec::new(),
            limit,
        }
    }

    pub fn with_capacity(limit: usize, capacity: usize) -> Self {
        Self {
            buf: Vec::with_capacity(capacity.min(limit)),
            limit,
        }
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.buf
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }

    fn ensure_room(&self, n: usize) -> SaveResult<()> {
        let end = self
            .buf
            .len()
            .checked_add(n)
            .ok_or_else(|| SaveError::at("write", self.buf.len(), "length overflow"))?;
        if end > self.limit {
            return Err(SaveError::at(
                "write",
                self.buf.len(),
                format!("exceeds limit {} (needs {})", self.limit, end),
            ));
        }
        Ok(())
    }

    pub fn write_u8(&mut self, v: u8) -> SaveResult<()> {
        self.ensure_room(1)?;
        self.buf.push(v);
        Ok(())
    }

    pub fn write_i8(&mut self, v: i8) -> SaveResult<()> {
        self.write_u8(v as u8)
    }

    pub fn write_u16(&mut self, v: u16) -> SaveResult<()> {
        self.write_bytes(&v.to_le_bytes())
    }

    pub fn write_i16(&mut self, v: i16) -> SaveResult<()> {
        self.write_bytes(&v.to_le_bytes())
    }

    pub fn write_u32(&mut self, v: u32) -> SaveResult<()> {
        self.write_bytes(&v.to_le_bytes())
    }

    pub fn write_u64(&mut self, v: u64) -> SaveResult<()> {
        self.write_bytes(&v.to_le_bytes())
    }

    pub fn write_i32(&mut self, v: i32) -> SaveResult<()> {
        self.write_bytes(&v.to_le_bytes())
    }

    pub fn write_bytes(&mut self, bytes: &[u8]) -> SaveResult<()> {
        self.ensure_room(bytes.len())?;
        self.buf.extend_from_slice(bytes);
        Ok(())
    }

    pub fn write_zeros(&mut self, n: usize) -> SaveResult<()> {
        self.ensure_room(n)?;
        self.buf.resize(self.buf.len() + n, 0);
        Ok(())
    }

    /// Vanilla `PADSAVEP`: advance to next 4-byte boundary relative to buffer start.
    pub fn align4(&mut self) -> SaveResult<()> {
        let pad = (4usize.wrapping_sub(self.buf.len() & 3)) & 3;
        self.write_zeros(pad)
    }

    pub fn write_name8(&mut self, name: &[u8; 8]) -> SaveResult<()> {
        self.write_bytes(name)
    }
}

/// Bounded parser over a byte slice. Cursor arithmetic is always checked.
pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    pub fn len(&self) -> usize {
        self.data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn check_avail(&self, n: usize, context: &'static str) -> SaveResult<()> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| SaveError::at(context, self.pos, "cursor overflow"))?;
        if end > self.data.len() {
            return Err(SaveError::at(
                context,
                self.pos,
                format!("truncated: need {} bytes, have {}", n, self.remaining()),
            ));
        }
        Ok(())
    }

    pub fn read_bytes(&mut self, n: usize, context: &'static str) -> SaveResult<&'a [u8]> {
        self.check_avail(n, context)?;
        let start = self.pos;
        self.pos += n;
        Ok(&self.data[start..self.pos])
    }

    pub fn skip(&mut self, n: usize, context: &'static str) -> SaveResult<()> {
        self.check_avail(n, context)?;
        self.pos += n;
        Ok(())
    }

    pub fn read_u8(&mut self, context: &'static str) -> SaveResult<u8> {
        let b = self.read_bytes(1, context)?;
        Ok(b[0])
    }

    pub fn read_i8(&mut self, context: &'static str) -> SaveResult<i8> {
        Ok(self.read_u8(context)? as i8)
    }

    pub fn read_u16(&mut self, context: &'static str) -> SaveResult<u16> {
        let b = self.read_bytes(2, context)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    pub fn read_i16(&mut self, context: &'static str) -> SaveResult<i16> {
        let b = self.read_bytes(2, context)?;
        Ok(i16::from_le_bytes([b[0], b[1]]))
    }

    pub fn read_u32(&mut self, context: &'static str) -> SaveResult<u32> {
        let b = self.read_bytes(4, context)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn read_u64(&mut self, context: &'static str) -> SaveResult<u64> {
        let b = self.read_bytes(8, context)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    pub fn read_i32(&mut self, context: &'static str) -> SaveResult<i32> {
        let b = self.read_bytes(4, context)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn read_name8(&mut self, context: &'static str) -> SaveResult<[u8; 8]> {
        let b = self.read_bytes(8, context)?;
        let mut out = [0u8; 8];
        out.copy_from_slice(b);
        Ok(out)
    }

    pub fn peek_u8(&self, context: &'static str) -> SaveResult<u8> {
        self.data
            .get(self.pos)
            .copied()
            .ok_or_else(|| SaveError::at(context, self.pos, "unexpected end of input"))
    }

    /// Vanilla `PADSAVEP`: skip padding to the next 4-byte boundary from buffer start.
    pub fn align4(&mut self, context: &'static str) -> SaveResult<()> {
        let pad = (4usize.wrapping_sub(self.pos & 3)) & 3;
        self.skip(pad, context)
    }

    /// MSB-first 3-byte Vanilla `leveltime` field.
    pub fn read_leveltime24(&mut self, context: &'static str) -> SaveResult<i32> {
        let b = self.read_bytes(3, context)?;
        Ok(((b[0] as i32) << 16) | ((b[1] as i32) << 8) | (b[2] as i32))
    }

    pub fn expect_eof(&self, context: &'static str) -> SaveResult<()> {
        if self.pos != self.data.len() {
            return Err(SaveError::at(
                context,
                self.pos,
                format!("{} trailing byte(s)", self.remaining()),
            ));
        }
        Ok(())
    }
}

pub fn write_leveltime24(w: &mut Writer, leveltime: i32) -> SaveResult<()> {
    let t = leveltime.max(0) as u32;
    w.write_u8(((t >> 16) & 0xff) as u8)?;
    w.write_u8(((t >> 8) & 0xff) as u8)?;
    w.write_u8((t & 0xff) as u8)
}

/// Encode a save description as 24 zero-padded bytes; accepts at most 23 printable ASCII bytes.
pub fn encode_description(description: &str) -> SaveResult<[u8; SAVESTRINGSIZE]> {
    let bytes = description.as_bytes();
    if bytes.len() > SAVESTRINGSIZE - 1 {
        return fail(
            "description",
            format!("length {} exceeds max {}", bytes.len(), SAVESTRINGSIZE - 1),
        );
    }
    let mut out = [0u8; SAVESTRINGSIZE];
    for (i, &b) in bytes.iter().enumerate() {
        if !(0x20..=0x7e).contains(&b) {
            return fail(
                "description",
                format!("non-printable/non-ASCII byte 0x{:02x} at {}", b, i),
            );
        }
        out[i] = b;
    }
    Ok(out)
}

/// Decode a fixed 24-byte description for display, stopping at NUL and sanitizing bytes.
pub fn decode_description(raw: &[u8; SAVESTRINGSIZE]) -> String {
    let mut out = String::new();
    for &b in raw {
        if b == 0 {
            break;
        }
        if (0x20..=0x7e).contains(&b) {
            out.push(b as char);
        } else {
            out.push('?');
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Vanilla header
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VanillaHeader {
    pub description: [u8; SAVESTRINGSIZE],
    pub skill: u8,
    pub episode: u8,
    pub map: u8,
    pub playeringame: [bool; MAXPLAYERS],
    pub level_time: i32,
}

impl VanillaHeader {
    pub fn description_string(&self) -> String {
        decode_description(&self.description)
    }
}

pub fn write_header(w: &mut Writer, header: &VanillaHeader) -> SaveResult<()> {
    if header.skill > 4 {
        return fail("header", format!("invalid skill {}", header.skill));
    }
    if header.episode == 0 || header.map == 0 {
        return fail(
            "header",
            format!("invalid episode/map {}/{}", header.episode, header.map),
        );
    }
    if header.level_time < 0 {
        return fail("header", format!("negative leveltime {}", header.level_time));
    }
    w.write_bytes(&header.description)?;
    let mut version = [0u8; VERSIONSIZE];
    version[..12].copy_from_slice(b"version 110\0");
    w.write_bytes(&version)?;
    w.write_u8(header.skill)?;
    w.write_u8(header.episode)?;
    w.write_u8(header.map)?;
    for &active in &header.playeringame {
        w.write_u8(if active { 1 } else { 0 })?;
    }
    write_leveltime24(w, header.level_time)?;
    // Writer emits zero padding at 0x32..0x34; callers align before player record.
    Ok(())
}

pub fn parse_header(data: &[u8]) -> SaveResult<VanillaHeader> {
    let mut r = Reader::new(data);
    parse_header_from_reader(&mut r)
}

fn parse_header_from_reader(r: &mut Reader<'_>) -> SaveResult<VanillaHeader> {
    if r.len() < 50 {
        return fail(
            "header",
            format!("input too short: {} bytes (need at least 50)", r.len()),
        );
    }
    let description = r.read_name8("header.description")?;
    let mut description24 = [0u8; SAVESTRINGSIZE];
    description24[..8].copy_from_slice(&description);
    let rest = r.read_bytes(16, "header.description")?;
    description24[8..24].copy_from_slice(rest);

    let version = r.read_bytes(16, "header.version")?;
    if &version[..12] != b"version 110\0" {
        return fail("header.version", "unsupported or malformed version (expected version 110)");
    }

    let skill = r.read_u8("header.skill")?;
    if skill > 4 {
        return fail("header.skill", format!("skill {} out of range 0..=4", skill));
    }
    let episode = r.read_u8("header.episode")?;
    let map = r.read_u8("header.map")?;
    if episode == 0 || map == 0 {
        return fail(
            "header.episode_map",
            format!("episode {} / map {} must be nonzero", episode, map),
        );
    }
    let mut playeringame = [false; MAXPLAYERS];
    let mut any_active = false;
    for slot in &mut playeringame {
        let b = r.read_u8("header.playeringame")?;
        match b {
            0 => {}
            1 => {
                *slot = true;
                any_active = true;
            }
            other => {
                return fail(
                    "header.playeringame",
                    format!("byte {} is not 0 or 1", other),
                );
            }
        }
    }
    if !any_active {
        return fail("header.playeringame", "no active player in save header");
    }
    let level_time = r.read_leveltime24("header.leveltime")?;
    Ok(VanillaHeader {
        description: description24,
        skill,
        episode,
        map,
        playeringame,
        level_time,
    })
}

// ---------------------------------------------------------------------------
// WAD texture / flat numeric conversion (r_data.c semantics)
// ---------------------------------------------------------------------------

fn normalize_name8(raw: &[u8; 8]) -> [u8; 8] {
    let mut out = [0u8; 8];
    let mut ended = false;
    for i in 0..8 {
        let b = raw[i];
        if ended || b == 0 {
            ended = true;
            out[i] = 0;
        } else {
            out[i] = b.to_ascii_uppercase();
        }
    }
    out
}

fn name8_from_str(s: &str) -> [u8; 8] {
    let mut out = [0u8; 8];
    for (i, b) in s.as_bytes().iter().take(8).enumerate() {
        out[i] = *b;
    }
    normalize_name8(&out)
}

const FNV1A_64_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV1A_64_PRIME: u64 = 0x0000_0100_0000_01b3;

fn hash_bytes(h: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *h ^= b as u64;
        *h = h.wrapping_mul(FNV1A_64_PRIME);
    }
}

fn hash_u32(h: &mut u64, v: u32) {
    hash_bytes(h, &v.to_le_bytes());
}

fn hash_u64(h: &mut u64, v: u64) {
    hash_bytes(h, &v.to_le_bytes());
}

fn hash_i32(h: &mut u64, v: i32) {
    hash_bytes(h, &v.to_le_bytes());
}

#[derive(Debug, Clone)]
pub struct VanillaWadTables {
    textures: Vec<[u8; 8]>,
    flats: Vec<[u8; 8]>,
    first_flat: usize,
    last_flat: usize,
    /// Last global lump index for each normalized flat name (`W_CheckNumForName` behavior).
    flat_last_global: HashMap<[u8; 8], usize>,
    /// Number of lumps in the WAD stack used to build these tables (native identity).
    wad_num_lumps: u32,
    /// FNV-1a 64-bit fingerprint over the WAD stack lump directory (names + sizes).
    wad_fingerprint: u64,
}

impl VanillaWadTables {
    pub fn from_stack(stack: &WadStack) -> SaveResult<Self> {
        let firstflat = stack
            .find_lump("F_START")
            .ok_or_else(|| SaveError::new("wad", "F_START lump not found"))?
            .checked_add(1)
            .ok_or_else(|| SaveError::new("wad", "F_START index overflow"))?;
        let lastflat = stack
            .find_lump("F_END")
            .ok_or_else(|| SaveError::new("wad", "F_END lump not found"))?
            .checked_sub(1)
            .ok_or_else(|| SaveError::new("wad", "F_END index underflow"))?;
        if firstflat > lastflat || lastflat >= stack.num_lumps() {
            return fail(
                "wad",
                format!(
                    "invalid flat range first={} last={} num_lumps={}",
                    firstflat,
                    lastflat,
                    stack.num_lumps()
                ),
            );
        }
        let mut flats = Vec::with_capacity(lastflat - firstflat + 1);
        for idx in firstflat..=lastflat {
            let name = stack
                .lump_name(idx)
                .ok_or_else(|| SaveError::at("wad.flat", idx, "missing flat lump name"))?;
            let bytes = name.as_bytes();
            if bytes.is_empty() || bytes.len() > 8 {
                return fail(
                    "wad.flat",
                    format!("flat lump '{}' has invalid name length", name),
                );
            }
            flats.push(name8_from_str(name));
        }

        let mut flat_last_global = HashMap::new();
        for idx in 0..stack.num_lumps() {
            if let Some(name) = stack.lump_name(idx) {
                flat_last_global.insert(name8_from_str(name), idx);
            }
        }

        let mut textures = Vec::new();
        let tex1 = stack
            .lump_data_by_name("TEXTURE1")
            .ok_or_else(|| SaveError::new("wad.texture", "TEXTURE1 lump not found"))?;
        parse_texture_names(tex1, &mut textures)?;
        if let Some(tex2) = stack.lump_data_by_name("TEXTURE2") {
            parse_texture_names(tex2, &mut textures)?;
        }

        let num_lumps = stack.num_lumps();
        if num_lumps > u32::MAX as usize {
            return fail("wad", "WAD stack lump count exceeds u32");
        }
        let mut h = FNV1A_64_OFFSET;
        hash_u32(&mut h, num_lumps as u32);
        for idx in 0..num_lumps {
            let name = stack.lump_name(idx).unwrap_or("");
            let name8 = name8_from_str(name);
            hash_bytes(&mut h, &name8);
            let size = stack.lump_info(idx).map(|info| info.size).unwrap_or(0) as u64;
            hash_u64(&mut h, size);
        }

        Ok(Self {
            textures,
            flats,
            first_flat: firstflat,
            last_flat: lastflat,
            flat_last_global,
            wad_num_lumps: num_lumps as u32,
            wad_fingerprint: h,
        })
    }

    pub fn wad_num_lumps(&self) -> u32 {
        self.wad_num_lumps
    }

    pub fn wad_fingerprint(&self) -> u64 {
        self.wad_fingerprint
    }

    pub fn num_textures(&self) -> usize {
        self.textures.len()
    }

    pub fn num_flats(&self) -> usize {
        self.flats.len()
    }

    /// Vanilla `R_TextureNumForName` / `R_CheckTextureNumForName`: `"-"` or empty maps to 0.
    pub fn texture_index_for_name(&self, raw: &[u8; 8]) -> SaveResult<usize> {
        if raw[0] == 0 || raw[0] == b'-' {
            return Ok(0);
        }
        let key = normalize_name8(raw);
        self.textures
            .iter()
            .position(|t| *t == key)
            .ok_or_else(|| {
                SaveError::new(
                    "wad.texture",
                    format!("texture '{}' not found", name8_display(&key)),
                )
            })
    }

    /// Inverse mapping. Index 0 maps back to Vudu's empty/no-texture marker.
    pub fn texture_name_for_index(&self, index: usize) -> SaveResult<[u8; 8]> {
        if index == 0 {
            return Ok([0u8; 8]);
        }
        self.textures
            .get(index)
            .copied()
            .ok_or_else(|| SaveError::new("wad.texture", format!("texture index {} out of range", index)))
    }

    /// Vanilla `R_FlatNumForName`: `W_CheckNumForName(name) - firstflat`.
    pub fn flat_index_for_name(&self, raw: &[u8; 8]) -> SaveResult<usize> {
        if raw[0] == 0 {
            return fail("wad.flat", "empty flat name");
        }
        let key = normalize_name8(raw);
        let global = *self.flat_last_global.get(&key).ok_or_else(|| {
            SaveError::new(
                "wad.flat",
                format!("flat '{}' not found", name8_display(&key)),
            )
        })?;
        if global < self.first_flat || global > self.last_flat {
            return fail(
                "wad.flat",
                format!(
                    "flat '{}' resolves outside F_START..F_END ({} not in {}..={})",
                    name8_display(&key),
                    global,
                    self.first_flat,
                    self.last_flat
                ),
            );
        }
        let index = global - self.first_flat;
        if self.flats.get(index).copied() != Some(key) {
            return fail(
                "wad.flat",
                format!("flat '{}' directory mismatch at index {}", name8_display(&key), index),
            );
        }
        Ok(index)
    }

    pub fn flat_name_for_index(&self, index: usize) -> SaveResult<[u8; 8]> {
        self.flats.get(index).copied().ok_or_else(|| {
            SaveError::new(
                "wad.flat",
                format!(
                    "flat index {} out of range (numflats={})",
                    index,
                    self.flats.len()
                ),
            )
        })
    }
}

fn name8_display(name: &[u8; 8]) -> String {
    let end = name.iter().position(|&b| b == 0).unwrap_or(8);
    String::from_utf8_lossy(&name[..end]).into_owned()
}

fn parse_texture_names(data: &[u8], out: &mut Vec<[u8; 8]>) -> SaveResult<()> {
    if data.len() < 4 {
        return fail("wad.texture", "texture lump shorter than 4 bytes");
    }
    let count = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
    let table_end = 4usize
        .checked_add(
            count
                .checked_mul(4)
                .ok_or_else(|| SaveError::new("wad.texture", "texture count overflow"))?,
        )
        .ok_or_else(|| SaveError::new("wad.texture", "texture table overflow"))?;
    if table_end > data.len() {
        return fail(
            "wad.texture",
            format!("texture offset table truncated (count={})", count),
        );
    }
    for i in 0..count {
        let off_pos = 4 + i * 4;
        let off = u32::from_le_bytes([
            data[off_pos],
            data[off_pos + 1],
            data[off_pos + 2],
            data[off_pos + 3],
        ]) as usize;
        let end = off
            .checked_add(8)
            .ok_or_else(|| SaveError::new("wad.texture", "texture entry offset overflow"))?;
        if end > data.len() {
            return fail(
                "wad.texture",
                format!("texture entry {} offset {} out of range", i, off),
            );
        }
        let mut raw = [0u8; 8];
        raw.copy_from_slice(&data[off..off + 8]);
        out.push(normalize_name8(&raw));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Player record
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VanillaPlayerRecord {
    pub player_state: PlayerState,
    pub cmd: TicCmd,
    pub viewz: Fixed,
    pub viewheight: Fixed,
    pub delta_view_height: Fixed,
    pub bob: Fixed,
    pub health: i32,
    pub armorpoints: i32,
    pub armortype: i32,
    /// [invulnerability, strength, invisibility, ironfeet, allmap, infrared]
    pub powers: [i32; 6],
    pub cards: [bool; 6],
    pub backpack: bool,
    pub frags: [i32; MAXPLAYERS],
    pub ready_weapon: usize,
    pub pending_weapon: usize,
    pub weapon_owned: [bool; 9],
    pub ammo: [i32; 4],
    pub max_ammo: [i32; 4],
    pub attackdown: bool,
    pub usedown: bool,
    pub cheats: i32,
    pub refire: i32,
    pub kill_count: u32,
    pub item_count: u32,
    pub secret_count: u32,
    pub damage_count: i32,
    pub bonus_count: i32,
    pub extralight: i32,
    pub fixedcolormap: i32,
    pub colormap: i32,
    pub ps_state: StateNum,
    pub ps_tics: i32,
    pub ps_sx: Fixed,
    pub ps_sy: Fixed,
    pub flash_state: StateNum,
    pub flash_tics: i32,
    pub flash_sx: Fixed,
    pub flash_sy: Fixed,
    pub didsecret: bool,
}

fn player_state_to_wire(s: PlayerState) -> i32 {
    match s {
        PlayerState::Live => 0,
        PlayerState::Dead => 1,
        PlayerState::Reborn => 2,
    }
}

fn player_state_from_wire(v: i32) -> SaveResult<PlayerState> {
    match v {
        0 => Ok(PlayerState::Live),
        1 => Ok(PlayerState::Dead),
        2 => Ok(PlayerState::Reborn),
        _ => fail("player.playerstate", format!("invalid player state {}", v)),
    }
}

fn read_bool_i32(r: &mut Reader<'_>, context: &'static str) -> SaveResult<bool> {
    match r.read_i32(context)? {
        0 => Ok(false),
        1 => Ok(true),
        v => fail(context, format!("boolean value {} is not 0 or 1", v)),
    }
}

fn read_nonneg_i32(r: &mut Reader<'_>, context: &'static str) -> SaveResult<i32> {
    let v = r.read_i32(context)?;
    if v < 0 {
        return fail(context, format!("negative value {}", v));
    }
    Ok(v)
}

fn read_bool_loose(r: &mut Reader<'_>, context: &'static str) -> SaveResult<bool> {
    Ok(r.read_i32(context)? != 0)
}

/// Validate player-record fields that affect simulation/renderer invariants.
/// Used for parsed wire records and for staging apply (which may receive a
/// caller-constructed `VanillaSave` directly).
fn validate_player_record_fields(p: &VanillaPlayerRecord) -> SaveResult<()> {
    if p.health < 0 || p.armorpoints < 0 {
        return fail("player.health", "negative health/armor");
    }
    if !(0..=2).contains(&p.armortype) {
        return fail("player.armortype", format!("invalid armortype {}", p.armortype));
    }
    for (name, v) in [
        ("invulnerability", p.powers[0]),
        ("strength", p.powers[1]),
        ("invisibility", p.powers[2]),
        ("ironfeet", p.powers[3]),
        ("allmap", p.powers[4]),
        ("infrared", p.powers[5]),
    ] {
        if v < 0 {
            return fail("player.powers", format!("negative {} power {}", name, v));
        }
    }
    if p.ready_weapon > 8 {
        return fail("player.readyweapon", format!("invalid ready weapon {}", p.ready_weapon));
    }
    if p.pending_weapon > WP_NOCHANGE {
        return fail(
            "player.pendingweapon",
            format!("invalid pending weapon {}", p.pending_weapon),
        );
    }
    for &a in &p.ammo {
        if a < 0 {
            return fail("player.ammo", format!("negative ammo {}", a));
        }
    }
    for &a in &p.max_ammo {
        if a < 0 {
            return fail("player.maxammo", format!("negative maxammo {}", a));
        }
    }
    for (name, v) in [
        ("killcount", p.kill_count),
        ("itemcount", p.item_count),
        ("secretcount", p.secret_count),
    ] {
        if v > i32::MAX as u32 {
            return fail("player.stats", format!("{} {} exceeds i32", name, v));
        }
    }
    if !(0..=32).contains(&p.extralight) {
        return fail("player.extralight", format!("extralight {} out of safe range", p.extralight));
    }
    if !(0..=32).contains(&p.fixedcolormap) {
        return fail(
            "player.fixedcolormap",
            format!("fixedcolormap {} out of safe range", p.fixedcolormap),
        );
    }
    if !(0..=3).contains(&p.colormap) {
        return fail("player.colormap", format!("colormap {} out of range 0..=3", p.colormap));
    }
    if p.ps_tics < -1 {
        return fail("player.psprite.tics", format!("psprite tics {} < -1", p.ps_tics));
    }
    if p.flash_tics < -1 {
        return fail("player.flash.tics", format!("flash tics {} < -1", p.flash_tics));
    }
    if p.viewheight.0 < 0 || p.viewheight.0 > 64 * FRACUNIT {
        return fail("player.viewheight", format!("viewheight {} out of safe range", p.viewheight.0));
    }
    for (name, v) in [
        ("deltaviewheight", p.delta_view_height.0),
        ("bob", p.bob.0),
        ("ps_sx", p.ps_sx.0),
        ("ps_sy", p.ps_sy.0),
        ("flash_sx", p.flash_sx.0),
        ("flash_sy", p.flash_sy.0),
    ] {
        if !(-(4096 * FRACUNIT)..=(4096 * FRACUNIT)).contains(&v) {
            return fail("player.fixed", format!("{} {} out of safe range", name, v));
        }
    }
    Ok(())
}

fn write_player_record(
    w: &mut Writer,
    body: &PlayerBody,
    fallback: bool,
    didsecret: bool,
) -> SaveResult<()> {
    let ready = body.weapons.ready_weapon;
    if ready > 8 {
        return fail("player.readyweapon", format!("invalid ready weapon {}", ready));
    }
    let pending = body.weapons.pending_weapon;
    if pending > WP_NOCHANGE {
        return fail("player.pendingweapon", format!("invalid pending weapon {}", pending));
    }
    if !(0..=2).contains(&body.armortype) {
        return fail("player.armortype", format!("invalid armortype {}", body.armortype));
    }
    if body.health < 0 || body.armorpoints < 0 {
        return fail("player.health", "negative health/armor");
    }
    for (name, v) in [
        ("invulnerability", body.invulnerability_tics),
        ("strength", body.strength_tics),
        ("invisibility", body.invisibility_tics),
        ("ironfeet", body.ironfeet_tics),
        ("allmap", body.allmap_tics),
        ("infrared", body.infrared_tics),
    ] {
        if v < 0 {
            return fail("player.powers", format!("negative {} power {}", name, v));
        }
    }
    let ps_wire = match crate::weapons::psprite_canonical_wire(body.weapons.ps_state, ready) {
        Some(wire) => wire,
        None if fallback => 0, // S_NULL placeholder; native extension restores exact psprite
        None => {
            return fail(
                "player.psprite",
                format!(
                    "psprite state {:?} is not canonical for Vanilla wire",
                    body.weapons.ps_state
                ),
            )
        }
    };
    let ps_i32 = i32::try_from(ps_wire)
        .map_err(|_| SaveError::new("player.psprite", "psprite state index overflow"))?;
    let flash_wire = match crate::weapons::flash_canonical_wire(body.weapons.flash_state) {
        Some(wire) => i32::try_from(wire)
            .map_err(|_| SaveError::new("player.flash", "flash state index overflow"))?,
        None if fallback => 0,
        None => {
            return fail(
                "player.flash",
                format!(
                    "flash state {:?} is not canonical for Vanilla wire",
                    body.weapons.flash_state
                ),
            )
        }
    };
    let count = |v: u32, ctx: &'static str| -> SaveResult<i32> {
        match i32::try_from(v) {
            Ok(n) => Ok(n),
            Err(_) if fallback => Ok(i32::MAX),
            Err(_) => Err(SaveError::new(ctx, "counter exceeds i32")),
        }
    };
    let bound = |v: i32, lo: i32, hi: i32, name: &'static str| -> SaveResult<i32> {
        if (lo..=hi).contains(&v) {
            Ok(v)
        } else if fallback {
            Ok(v.clamp(lo, hi))
        } else {
            fail(
                "player.fixed",
                format!("{} {} out of safe range {}..={}", name, v, lo, hi),
            )
        }
    };
    let fixed_limit = 4096 * FRACUNIT;
    let viewheight = bound(body.viewheight.0, 0, 64 * FRACUNIT, "viewheight")?;
    let deltaviewheight = bound(body.deltaviewheight.0, -fixed_limit, fixed_limit, "deltaviewheight")?;
    let bob = bound(body.bob.0, -fixed_limit, fixed_limit, "bob")?;
    let ps_tics = bound(body.weapons.ps_tics, -1, i32::MAX, "ps_tics")?;
    let ps_sx = bound(body.weapons.ps_sx.0, -fixed_limit, fixed_limit, "ps_sx")?;
    let ps_sy = bound(body.weapons.ps_sy.0, -fixed_limit, fixed_limit, "ps_sy")?;
    let flash_tics = bound(body.weapons.flash_tics, -1, i32::MAX, "flash_tics")?;
    let flash_sx = bound(body.weapons.flash_sx.0, -fixed_limit, fixed_limit, "flash_sx")?;
    let flash_sy = bound(body.weapons.flash_sy.0, -fixed_limit, fixed_limit, "flash_sy")?;
    let extralight = bound(body.extralight, 0, 32, "extralight")?;
    let fixedcolormap = bound(body.fixedcolormap, 0, 32, "fixedcolormap")?;
    let colormap = bound(body.colormap, 0, 3, "colormap")?;

    let start = w.len();
    w.write_i32(0)?; // mo
    w.write_i32(player_state_to_wire(body.player_state))?;
    w.write_i8(body.cmd.forward_move)?;
    w.write_i8(body.cmd.side_move)?;
    w.write_i16(body.cmd.angle_turn)?;
    w.write_i16(0)?; // consistancy
    w.write_u8(0)?; // chatchar
    w.write_u8(body.cmd.buttons)?;
    w.write_i32(body.viewz.0)?;
    w.write_i32(viewheight)?;
    w.write_i32(deltaviewheight)?;
    w.write_i32(bob)?;
    w.write_i32(body.health)?;
    w.write_i32(body.armorpoints)?;
    w.write_i32(body.armortype)?;
    for p in [
        body.invulnerability_tics,
        body.strength_tics,
        body.invisibility_tics,
        body.ironfeet_tics,
        body.allmap_tics,
        body.infrared_tics,
    ] {
        w.write_i32(p)?;
    }
    for c in body.cards {
        w.write_i32(if c { 1 } else { 0 })?;
    }
    w.write_i32(if body.weapons.backpack { 1 } else { 0 })?;
    for f in body.frags {
        w.write_i32(f)?;
    }
    w.write_i32(ready as i32)?;
    w.write_i32(pending as i32)?;
    for owned in body.weapons.owned {
        w.write_i32(if owned { 1 } else { 0 })?;
    }
    for a in body.weapons.ammo {
        if a < 0 {
            return fail("player.ammo", format!("negative ammo {}", a));
        }
        w.write_i32(a)?;
    }
    for a in body.weapons.max_ammo {
        if a < 0 {
            return fail("player.maxammo", format!("negative maxammo {}", a));
        }
        w.write_i32(a)?;
    }
    w.write_i32(if body.attackdown { 1 } else { 0 })?;
    w.write_i32(if body.usedown { 1 } else { 0 })?;
    w.write_i32(body.cheats)?;
    w.write_i32(body.weapons.refire)?;
    w.write_i32(count(body.kill_count, "player.killcount")?)?;
    w.write_i32(count(body.item_count, "player.itemcount")?)?;
    w.write_i32(count(body.secret_count, "player.secretcount")?)?;
    w.write_i32(0)?; // message
    w.write_i32(body.damagecount)?;
    w.write_i32(body.bonuscount)?;
    w.write_i32(0)?; // attacker
    w.write_i32(extralight)?;
    w.write_i32(fixedcolormap)?;
    w.write_i32(colormap)?;
    // psprites[0] = weapon
    w.write_i32(ps_i32)?;
    w.write_i32(ps_tics)?;
    w.write_i32(ps_sx)?;
    w.write_i32(ps_sy)?;
    // psprites[1] = flash
    w.write_i32(flash_wire)?;
    w.write_i32(flash_tics)?;
    w.write_i32(flash_sx)?;
    w.write_i32(flash_sy)?;
    w.write_i32(if didsecret { 1 } else { 0 })?; // didsecret
    let written = w.len().checked_sub(start).unwrap_or(0);
    if written != PLAYER_RECORD_SIZE {
        return fail(
            "player",
            format!("internal error: wrote {} bytes, expected {}", written, PLAYER_RECORD_SIZE),
        );
    }
    Ok(())
}

fn read_player_record(r: &mut Reader<'_>) -> SaveResult<VanillaPlayerRecord> {
    let start = r.pos();
    let _mo = r.read_u32("player.mo")?; // raw pointer, ignored
    let player_state = player_state_from_wire(r.read_i32("player.playerstate")?)?;
    let forward_move = r.read_i8("player.cmd.forwardmove")?;
    let side_move = r.read_i8("player.cmd.sidemove")?;
    let angle_turn = r.read_i16("player.cmd.angleturn")?;
    let _consistancy = r.read_i16("player.cmd.consistancy")?;
    let _chatchar = r.read_u8("player.cmd.chatchar")?;
    let buttons = r.read_u8("player.cmd.buttons")?;
    let cmd = TicCmd {
        forward_move,
        side_move,
        angle_turn,
        buttons,
    };
    let viewz = Fixed(r.read_i32("player.viewz")?);
    let viewheight = Fixed(r.read_i32("player.viewheight")?);
    let delta_view_height = Fixed(r.read_i32("player.deltaviewheight")?);
    let bob = Fixed(r.read_i32("player.bob")?);
    let health = read_nonneg_i32(r, "player.health")?;
    let armorpoints = read_nonneg_i32(r, "player.armorpoints")?;
    let armortype = r.read_i32("player.armortype")?;
    if !(0..=2).contains(&armortype) {
        return fail("player.armortype", format!("invalid armortype {}", armortype));
    }
    let mut powers = [0i32; 6];
    for p in &mut powers {
        *p = read_nonneg_i32(r, "player.powers")?;
    }
    let mut cards = [false; 6];
    for c in &mut cards {
        *c = read_bool_i32(r, "player.cards")?;
    }
    let backpack = read_bool_i32(r, "player.backpack")?;
    let mut frags = [0i32; MAXPLAYERS];
    for f in &mut frags {
        *f = r.read_i32("player.frags")?;
    }
    let ready_weapon = r.read_i32("player.readyweapon")?;
    if !(0..=8).contains(&ready_weapon) {
        return fail("player.readyweapon", format!("invalid readyweapon {}", ready_weapon));
    }
    let ready_weapon = ready_weapon as usize;
    let pending_weapon = r.read_i32("player.pendingweapon")?;
    if !(0..=9).contains(&pending_weapon) {
        return fail(
            "player.pendingweapon",
            format!("invalid pendingweapon {}", pending_weapon),
        );
    }
    let pending_weapon = pending_weapon as usize;
    let mut weapon_owned = [false; 9];
    for o in &mut weapon_owned {
        *o = read_bool_i32(r, "player.weaponowned")?;
    }
    let mut ammo = [0i32; 4];
    for a in &mut ammo {
        *a = read_nonneg_i32(r, "player.ammo")?;
    }
    let mut max_ammo = [0i32; 4];
    for a in &mut max_ammo {
        *a = read_nonneg_i32(r, "player.maxammo")?;
    }
    let attackdown = read_bool_loose(r, "player.attackdown")?;
    let usedown = read_bool_loose(r, "player.usedown")?;
    let cheats = r.read_i32("player.cheats")?;
    let refire = r.read_i32("player.refire")?;
    let kill_count = read_nonneg_i32(r, "player.killcount")? as u32;
    let item_count = read_nonneg_i32(r, "player.itemcount")? as u32;
    let secret_count = read_nonneg_i32(r, "player.secretcount")? as u32;
    let _message = r.read_u32("player.message")?;
    let damage_count = r.read_i32("player.damagecount")?;
    let bonus_count = r.read_i32("player.bonuscount")?;
    let _attacker = r.read_u32("player.attacker")?;
    let extralight = r.read_i32("player.extralight")?;
    let fixedcolormap = r.read_i32("player.fixedcolormap")?;
    let colormap = r.read_i32("player.colormap")?;

    let ps_state_idx = r.read_i32("player.psprite.state")?;
    if ps_state_idx < 0 {
        return fail("player.psprite.state", format!("negative state index {}", ps_state_idx));
    }
    let _ = psprite_state_from_wire(ps_state_idx as u32, ready_weapon).ok_or_else(|| {
        SaveError::new(
            "player.psprite.state",
            format!(
                "non-canonical psprite state index {} for readyweapon {}",
                ps_state_idx, ready_weapon
            ),
        )
    })?;
    let ps_state = state_from_index(ps_state_idx as u32).ok_or_else(|| {
        SaveError::new(
            "player.psprite.state",
            format!("psprite state index {} out of range", ps_state_idx),
        )
    })?;
    let ps_tics = r.read_i32("player.psprite.tics")?;
    let ps_sx = Fixed(r.read_i32("player.psprite.sx")?);
    let ps_sy = Fixed(r.read_i32("player.psprite.sy")?);

    let flash_state_idx = r.read_i32("player.flash.state")?;
    if flash_state_idx < 0 {
        return fail("player.flash.state", format!("negative flash index {}", flash_state_idx));
    }
    let _ = flash_state_from_wire(flash_state_idx as u32).ok_or_else(|| {
        SaveError::new(
            "player.flash.state",
            format!("non-canonical flash state index {}", flash_state_idx),
        )
    })?;
    let flash_state = state_from_index(flash_state_idx as u32).ok_or_else(|| {
        SaveError::new(
            "player.flash.state",
            format!("flash state index {} out of range", flash_state_idx),
        )
    })?;
    let flash_tics = r.read_i32("player.flash.tics")?;
    let flash_sx = Fixed(r.read_i32("player.flash.sx")?);
    let flash_sy = Fixed(r.read_i32("player.flash.sy")?);
    let didsecret = read_bool_i32(r, "player.didsecret")?;

    let consumed = r.pos().checked_sub(start).unwrap_or(0);
    if consumed != PLAYER_RECORD_SIZE {
        return fail(
            "player",
            format!("internal error: read {} bytes, expected {}", consumed, PLAYER_RECORD_SIZE),
        );
    }

    let record = VanillaPlayerRecord {
        player_state,
        cmd,
        viewz,
        viewheight,
        delta_view_height,
        bob,
        health,
        armorpoints,
        armortype,
        powers,
        cards,
        backpack,
        frags,
        ready_weapon,
        pending_weapon,
        weapon_owned,
        ammo,
        max_ammo,
        attackdown,
        usedown,
        cheats,
        refire,
        kill_count,
        item_count,
        secret_count,
        damage_count,
        bonus_count,
        extralight,
        fixedcolormap,
        colormap,
        ps_state,
        ps_tics,
        ps_sx,
        ps_sy,
        flash_state,
        flash_tics,
        flash_sx,
        flash_sy,
        didsecret,
    };
    validate_player_record_fields(&record)?;
    Ok(record)
}

// ---------------------------------------------------------------------------
// World overlay
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VanillaSectorOverlay {
    pub floor_height: Fixed,
    pub ceiling_height: Fixed,
    pub floor_pic: [u8; 8],
    pub ceiling_pic: [u8; 8],
    pub light_level: i16,
    pub special: i16,
    pub tag: i16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VanillaSideOverlay {
    pub texture_offset: Fixed,
    pub row_offset: Fixed,
    pub top_tex: [u8; 8],
    pub bottom_tex: [u8; 8],
    pub mid_tex: [u8; 8],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VanillaLineOverlay {
    pub flags: u16,
    pub special: i16,
    pub tag: i16,
    pub sides: [Option<VanillaSideOverlay>; 2],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VanillaWorldOverlay {
    pub sectors: Vec<VanillaSectorOverlay>,
    pub lines: Vec<VanillaLineOverlay>,
}

fn fixed_to_map_i16(v: Fixed, context: &'static str, fallback: bool) -> SaveResult<i16> {
    let map_units = v.0 >> FRACBITS;
    match i16::try_from(map_units) {
        Ok(v) => Ok(v),
        Err(_) if fallback => Ok(map_units.clamp(i16::MIN as i32, i16::MAX as i32) as i16),
        Err(_) => fail(
            context,
            format!("map-unit value {} out of i16 range", map_units),
        ),
    }
}

fn index_to_i16(index: usize, context: &'static str) -> SaveResult<i16> {
    i16::try_from(index)
        .map_err(|_| SaveError::new(context, format!("index {} exceeds i16", index)))
}

fn write_flat_index_core(
    w: &mut Writer,
    wad: &VanillaWadTables,
    name: &[u8; 8],
    context: &'static str,
    fallback: bool,
) -> SaveResult<()> {
    let idx = match wad.flat_index_for_name(name) {
        Ok(idx) => idx,
        Err(_) if fallback => {
            if wad.num_flats() == 0 {
                return fail(context, "no flats available for native fallback");
            }
            0
        }
        Err(e) => return Err(e),
    };
    w.write_i16(index_to_i16(idx, context)?)
}

fn write_texture_index_core(
    w: &mut Writer,
    wad: &VanillaWadTables,
    name: &[u8; 8],
    context: &'static str,
    fallback: bool,
) -> SaveResult<()> {
    let idx = match wad.texture_index_for_name(name) {
        Ok(idx) => idx,
        Err(_) if fallback => 0,
        Err(e) => return Err(e),
    };
    w.write_i16(index_to_i16(idx, context)?)
}

fn write_world(
    w: &mut Writer,
    level: &Level,
    wad: &VanillaWadTables,
    fallback: bool,
) -> SaveResult<()> {
    for sec in &level.sectors {
        w.write_i16(fixed_to_map_i16(sec.floor_height, "sector.floorheight", fallback)?)?;
        w.write_i16(fixed_to_map_i16(sec.ceiling_height, "sector.ceilingheight", fallback)?)?;
        write_flat_index_core(w, wad, &sec.floor_pic, "sector.floorpic", fallback)?;
        write_flat_index_core(w, wad, &sec.ceiling_pic, "sector.ceilingpic", fallback)?;
        w.write_i16(sec.light_level)?;
        w.write_i16(sec.special)?;
        w.write_i16(sec.tag)?;
    }
    for line in &level.lines {
        w.write_u16(line.flags)?;
        w.write_i16(line.special)?;
        w.write_i16(line.tag)?;
        for j in 0..2 {
            let side_idx = line.sidenum[j];
            if side_idx == NO_INDEX {
                continue;
            }
            let side = level.sides.get(side_idx as usize).ok_or_else(|| {
                SaveError::new(
                    "line.sidenum",
                    format!("sidenum {} out of range {}", side_idx, level.sides.len()),
                )
            })?;
            w.write_i16(fixed_to_map_i16(side.texture_offset, "side.textureoffset", fallback)?)?;
            w.write_i16(fixed_to_map_i16(side.row_offset, "side.rowoffset", fallback)?)?;
            write_texture_index_core(w, wad, &side.top_tex, "side.toptexture", fallback)?;
            write_texture_index_core(w, wad, &side.bottom_tex, "side.bottomtexture", fallback)?;
            write_texture_index_core(w, wad, &side.mid_tex, "side.midtexture", fallback)?;
        }
    }
    Ok(())
}

fn read_flat_index(
    r: &mut Reader<'_>,
    wad: &VanillaWadTables,
    context: &'static str,
) -> SaveResult<[u8; 8]> {
    let raw = r.read_i16(context)?;
    if raw < 0 {
        return fail(context, format!("negative flat index {}", raw));
    }
    wad.flat_name_for_index(raw as usize)
}

fn read_texture_index(
    r: &mut Reader<'_>,
    wad: &VanillaWadTables,
    context: &'static str,
) -> SaveResult<[u8; 8]> {
    let raw = r.read_i16(context)?;
    if raw < 0 {
        return fail(context, format!("negative texture index {}", raw));
    }
    wad.texture_name_for_index(raw as usize)
}

fn read_world(
    r: &mut Reader<'_>,
    base: &Level,
    wad: &VanillaWadTables,
) -> SaveResult<VanillaWorldOverlay> {
    let mut sectors = Vec::with_capacity(base.sectors.len());
    for i in 0..base.sectors.len() {
        let floor_height = Fixed::from_int(r.read_i16("world.sector.floorheight")? as i32);
        let ceiling_height = Fixed::from_int(r.read_i16("world.sector.ceilingheight")? as i32);
        let floor_pic = read_flat_index(r, wad, "world.sector.floorpic")?;
        let ceiling_pic = read_flat_index(r, wad, "world.sector.ceilingpic")?;
        let light_level = r.read_i16("world.sector.lightlevel")?;
        let special = r.read_i16("world.sector.special")?;
        let tag = r.read_i16("world.sector.tag")?;
        sectors.push(VanillaSectorOverlay {
            floor_height,
            ceiling_height,
            floor_pic,
            ceiling_pic,
            light_level,
            special,
            tag,
        });
        let _ = i;
    }

    let mut lines = Vec::with_capacity(base.lines.len());
    for base_line in &base.lines {
        let flags = r.read_u16("world.line.flags")?;
        let special = r.read_i16("world.line.special")?;
        let tag = r.read_i16("world.line.tag")?;
        let mut sides = [None, None];
        for j in 0..2 {
            let side_idx = base_line.sidenum[j];
            if side_idx == NO_INDEX {
                continue;
            }
            if side_idx as usize >= base.sides.len() {
                return fail(
                    "world.line.sidenum",
                    format!("base map sidenum {} invalid", side_idx),
                );
            }
            let texture_offset = Fixed::from_int(r.read_i16("world.side.textureoffset")? as i32);
            let row_offset = Fixed::from_int(r.read_i16("world.side.rowoffset")? as i32);
            let top_tex = read_texture_index(r, wad, "world.side.toptexture")?;
            let bottom_tex = read_texture_index(r, wad, "world.side.bottomtexture")?;
            let mid_tex = read_texture_index(r, wad, "world.side.midtexture")?;
            sides[j] = Some(VanillaSideOverlay {
                texture_offset,
                row_offset,
                top_tex,
                bottom_tex,
                mid_tex,
            });
        }
        lines.push(VanillaLineOverlay {
            flags,
            special,
            tag,
            sides,
        });
    }
    Ok(VanillaWorldOverlay { sectors, lines })
}

// ---------------------------------------------------------------------------
// Mobj records and specials
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VanillaMobjRecord {
    pub x: Fixed,
    pub y: Fixed,
    pub z: Fixed,
    pub angle: u32,
    pub sprite: SpriteNum,
    pub frame: u32,
    pub floorz: Fixed,
    pub ceilingz: Fixed,
    pub radius: Fixed,
    pub height: Fixed,
    pub momx: Fixed,
    pub momy: Fixed,
    pub momz: Fixed,
    pub mobj_type: MobjType,
    pub tics: i32,
    pub state: StateNum,
    pub flags: u32,
    pub health: i32,
    pub movedir: u8,
    pub movecount: i32,
    pub reactiontime: i32,
    pub threshold: i32,
    /// 0-based player index from Vanilla `player` field (None = 0).
    pub player: Option<usize>,
    pub lastlook: u8,
    pub spawnpoint: MapThingSpawn,
}

fn write_mobj_payload(w: &mut Writer, m: &SyntheticMobj<'_>) -> SaveResult<()> {
    let start = w.len();
    w.write_zeros(12)?; // thinker prev/next/function
    w.write_i32(m.x.0)?;
    w.write_i32(m.y.0)?;
    w.write_i32(m.z.0)?;
    w.write_zeros(8)?; // snext/sprev
    w.write_u32(m.angle)?;
    w.write_i32(sprite_to_index(m.sprite) as i32)?;
    w.write_u32(m.frame)?;
    w.write_zeros(8)?; // bnext/bprev
    w.write_zeros(4)?; // subsector
    w.write_i32(m.floorz.0)?;
    w.write_i32(m.ceilingz.0)?;
    w.write_i32(m.radius.0)?;
    w.write_i32(m.height.0)?;
    w.write_i32(m.momx.0)?;
    w.write_i32(m.momy.0)?;
    w.write_i32(m.momz.0)?;
    w.write_i32(0)?; // validcount
    w.write_i32(mobj_type_to_index(m.mobj_type) as i32)?;
    w.write_i32(0)?; // info pointer
    w.write_i32(m.tics)?;
    w.write_i32(state_to_index(m.state) as i32)?;
    w.write_u32(m.flags)?;
    w.write_i32(m.health)?;
    w.write_i32(m.movedir as i32)?;
    w.write_i32(m.movecount)?;
    w.write_i32(0)?; // target pointer (Vanilla clears on load)
    w.write_i32(m.reactiontime)?;
    w.write_i32(m.threshold)?;
    w.write_i32(match m.player {
        Some(pi) => (pi as i32) + 1,
        None => 0,
    })?;
    w.write_i32(m.lastlook as i32)?;
    w.write_i16(m.spawnpoint.x)?;
    w.write_i16(m.spawnpoint.y)?;
    w.write_i16(m.spawnpoint.angle)?;
    w.write_i16(m.spawnpoint.kind)?;
    w.write_i16(m.spawnpoint.options)?;
    w.write_i32(0)?; // tracer pointer (safety: always None)
    let written = w.len().checked_sub(start).unwrap_or(0);
    if written != MOBJ_SIZESAVE {
        return fail(
            "mobj",
            format!("internal error: wrote {} bytes, expected {}", written, MOBJ_SIZESAVE),
        );
    }
    Ok(())
}

struct SyntheticMobj<'a> {
    x: Fixed,
    y: Fixed,
    z: Fixed,
    angle: u32,
    sprite: SpriteNum,
    frame: u32,
    floorz: Fixed,
    ceilingz: Fixed,
    radius: Fixed,
    height: Fixed,
    momx: Fixed,
    momy: Fixed,
    momz: Fixed,
    mobj_type: MobjType,
    tics: i32,
    state: StateNum,
    flags: u32,
    health: i32,
    movedir: u8,
    movecount: i32,
    reactiontime: i32,
    threshold: i32,
    player: Option<usize>,
    lastlook: u8,
    spawnpoint: MapThingSpawn,
    _marker: std::marker::PhantomData<&'a ()>,
}

impl<'a> SyntheticMobj<'a> {
    fn from_mobj(m: &'a Mobj, player: Option<usize>) -> Self {
        Self {
            x: m.x,
            y: m.y,
            z: m.z,
            angle: m.angle,
            sprite: m.sprite,
            frame: m.frame,
            floorz: m.floorz,
            ceilingz: m.ceilingz,
            radius: m.radius,
            height: m.height,
            momx: m.momx,
            momy: m.momy,
            momz: m.momz,
            mobj_type: m.mobj_type,
            tics: m.tics,
            state: m.state,
            flags: m.flags,
            health: m.health,
            movedir: m.movedir,
            movecount: m.movecount,
            reactiontime: m.reactiontime,
            threshold: m.threshold,
            player,
            lastlook: m.lastlook,
            spawnpoint: m.spawnpoint,
            _marker: std::marker::PhantomData,
        }
    }

    fn synthetic_player(body: &'a PlayerBody, tables: &GameTables) -> Self {
        let info = tables.mobjinfo[MobjType::MT_PLAYER as usize];
        let state = match body.player_state {
            PlayerState::Dead => StateNum::S_PLAY_DIE7,
            PlayerState::Live | PlayerState::Reborn => StateNum::S_PLAY,
        };
        let st = tables.states[state_to_index(state) as usize];
        let mut flags = info.flags;
        if !body.mobj_shootable {
            flags &= !(crate::things::MF_SHOOTABLE
                | crate::things::MF_FLOAT
                | crate::things::MF_SKULLFLY
                | crate::things::MF_NOGRAVITY
                | crate::things::MF_SOLID);
            flags |= crate::things::MF_CORPSE | crate::things::MF_DROPOFF;
        }
        let spawnpoint = MapThingSpawn {
            x: 0,
            y: 0,
            angle: 0,
            kind: 1,
            options: 0,
        };
        Self {
            x: body.x,
            y: body.y,
            z: body.z,
            angle: body.angle,
            sprite: st.sprite,
            frame: st.frame,
            floorz: body.floorz,
            ceilingz: body.ceilingz,
            radius: body.radius,
            height: body.height,
            momx: body.momx,
            momy: body.momy,
            momz: body.momz,
            mobj_type: MobjType::MT_PLAYER,
            tics: st.tics,
            state,
            flags,
            health: body.mobj_health,
            movedir: 0,
            movecount: 0,
            reactiontime: body.reactiontime,
            threshold: 0,
            player: Some(body.player_index),
            lastlook: 0,
            spawnpoint,
            _marker: std::marker::PhantomData,
        }
    }
}

fn read_mobj_payload(
    r: &mut Reader<'_>,
    header: &VanillaHeader,
) -> SaveResult<VanillaMobjRecord> {
    let start = r.pos();
    let _thinker = r.read_bytes(12, "mobj.thinker")?;
    let x = Fixed(r.read_i32("mobj.x")?);
    let y = Fixed(r.read_i32("mobj.y")?);
    let z = Fixed(r.read_i32("mobj.z")?);
    let _snext_sprev = r.read_bytes(8, "mobj.slinks")?;
    let angle = r.read_u32("mobj.angle")?;
    let sprite_idx = r.read_i32("mobj.sprite")?;
    if sprite_idx < 0 {
        return fail("mobj.sprite", format!("negative sprite index {}", sprite_idx));
    }
    let sprite = sprite_from_index(sprite_idx as u32).ok_or_else(|| {
        SaveError::new("mobj.sprite", format!("sprite index {} out of range", sprite_idx))
    })?;
    let frame = r.read_u32("mobj.frame")?;
    let _blinks = r.read_bytes(8, "mobj.blinks")?;
    let _subsector = r.read_u32("mobj.subsector")?;
    let floorz = Fixed(r.read_i32("mobj.floorz")?);
    let ceilingz = Fixed(r.read_i32("mobj.ceilingz")?);
    let radius = Fixed(r.read_i32("mobj.radius")?);
    let height = Fixed(r.read_i32("mobj.height")?);
    let momx = Fixed(r.read_i32("mobj.momx")?);
    let momy = Fixed(r.read_i32("mobj.momy")?);
    let momz = Fixed(r.read_i32("mobj.momz")?);
    let _validcount = r.read_i32("mobj.validcount")?;
    let type_idx = r.read_i32("mobj.type")?;
    if type_idx < 0 {
        return fail("mobj.type", format!("negative mobj type {}", type_idx));
    }
    let mobj_type = mobj_type_from_index(type_idx as u32).ok_or_else(|| {
        SaveError::new("mobj.type", format!("mobj type {} out of range", type_idx))
    })?;
    let _info = r.read_u32("mobj.info")?;
    let tics = r.read_i32("mobj.tics")?;
    let state_idx = r.read_i32("mobj.state")?;
    if state_idx < 0 {
        return fail("mobj.state", format!("negative state index {}", state_idx));
    }
    let state = state_from_index(state_idx as u32).ok_or_else(|| {
        SaveError::new("mobj.state", format!("state index {} out of range", state_idx))
    })?;
    let flags = r.read_u32("mobj.flags")?;
    let health = r.read_i32("mobj.health")?;
    let movedir = r.read_i32("mobj.movedir")?;
    if !(0..=8).contains(&movedir) {
        return fail("mobj.movedir", format!("movedir {} out of range", movedir));
    }
    let movecount = r.read_i32("mobj.movecount")?;
    let _target = r.read_u32("mobj.target")?;
    let reactiontime = r.read_i32("mobj.reactiontime")?;
    let threshold = r.read_i32("mobj.threshold")?;
    let player_raw = r.read_i32("mobj.player")?;
    let player = if player_raw == 0 {
        None
    } else {
        if player_raw < 1 || player_raw > MAXPLAYERS as i32 {
            return fail("mobj.player", format!("player index+1 {} out of range", player_raw));
        }
        let pi = (player_raw - 1) as usize;
        if !header.playeringame[pi] {
            return fail(
                "mobj.player",
                format!("mobj references inactive player {}", pi),
            );
        }
        if mobj_type != MobjType::MT_PLAYER {
            return fail(
                "mobj.player",
                format!("non-player mobj type {:?} has player field {}", mobj_type, player_raw),
            );
        }
        Some(pi)
    };
    let lastlook_raw = r.read_i32("mobj.lastlook")?;
    if !(0..=255).contains(&lastlook_raw) {
        return fail("mobj.lastlook", format!("lastlook {} out of u8 range", lastlook_raw));
    }
    let spawnpoint = MapThingSpawn {
        x: r.read_i16("mobj.spawnpoint.x")?,
        y: r.read_i16("mobj.spawnpoint.y")?,
        angle: r.read_i16("mobj.spawnpoint.angle")?,
        kind: r.read_i16("mobj.spawnpoint.kind")?,
        options: r.read_i16("mobj.spawnpoint.options")?,
    };
    let _tracer = r.read_u32("mobj.tracer")?;
    let consumed = r.pos().checked_sub(start).unwrap_or(0);
    if consumed != MOBJ_SIZESAVE {
        return fail(
            "mobj",
            format!("internal error: read {} bytes, expected {}", consumed, MOBJ_SIZESAVE),
        );
    }
    Ok(VanillaMobjRecord {
        x,
        y,
        z,
        angle,
        sprite,
        frame,
        floorz,
        ceilingz,
        radius,
        height,
        momx,
        momy,
        momz,
        mobj_type,
        tics,
        state,
        flags,
        health,
        movedir: movedir as u8,
        movecount,
        reactiontime,
        threshold,
        player,
        lastlook: lastlook_raw as u8,
        spawnpoint,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VanillaSpecialRecord {
    Ceiling(CeilingThinker),
    Door(DoorThinker),
    Floor(FloorThinker),
    Plat(PlatThinker),
    Light(LightThinker),
}

fn ceiling_type_to_wire(t: CeilingType) -> i32 {
    match t {
        CeilingType::LowerToFloor => 0,
        CeilingType::RaiseToHighest => 1,
        CeilingType::LowerAndCrush => 2,
        CeilingType::CrushAndRaise => 3,
        CeilingType::FastCrushAndRaise => 4,
        CeilingType::SilentCrushAndRaise => 5,
        // Boom-only variants are rejected by `validate_singleplayer` until the
        // Phase 9.5 Boom save section; values are distinct placeholders.
        CeilingType::GenCeiling => 100,
        CeilingType::GenCeilingChg => 101,
        CeilingType::GenCeilingChg0 => 102,
        CeilingType::GenCeilingChgT => 103,
        CeilingType::GenCrusher => 104,
        CeilingType::GenSilentCrusher => 105,
        CeilingType::LowerToLowest => 106,
        CeilingType::LowerToMaxFloor => 107,
    }
}

fn ceiling_type_from_wire(v: i32, allow_boom: bool) -> SaveResult<CeilingType> {
    Ok(match v {
        0 => CeilingType::LowerToFloor,
        1 => CeilingType::RaiseToHighest,
        2 => CeilingType::LowerAndCrush,
        3 => CeilingType::CrushAndRaise,
        4 => CeilingType::FastCrushAndRaise,
        5 => CeilingType::SilentCrushAndRaise,
        100..=107 if allow_boom => match v {
            100 => CeilingType::GenCeiling,
            101 => CeilingType::GenCeilingChg,
            102 => CeilingType::GenCeilingChg0,
            103 => CeilingType::GenCeilingChgT,
            104 => CeilingType::GenCrusher,
            105 => CeilingType::GenSilentCrusher,
            106 => CeilingType::LowerToLowest,
            107 => CeilingType::LowerToMaxFloor,
            _ => unreachable!(),
        },
        100..=107 => {
            return fail(
                "special.ceiling.type",
                "Boom generalized/extended ceilings require the Phase 9.5 Boom save section",
            )
        }
        _ => return fail("special.ceiling.type", format!("invalid ceiling type {}", v)),
    })
}

fn door_type_to_wire(t: DoorType) -> i32 {
    match t {
        DoorType::Normal => 0,
        DoorType::Close30ThenOpen => 1,
        DoorType::Close => 2,
        DoorType::Open => 3,
        DoorType::RaiseIn5Mins => 4,
        DoorType::BlazeRaise => 5,
        DoorType::BlazeOpen => 6,
        DoorType::BlazeClose => 7,
        DoorType::GenRaise => 100,
        DoorType::GenBlazeRaise => 101,
        DoorType::GenOpen => 102,
        DoorType::GenBlazeOpen => 103,
        DoorType::GenClose => 104,
        DoorType::GenBlazeClose => 105,
        DoorType::GenCdO => 106,
        DoorType::GenBlazeCdO => 107,
    }
}

fn door_type_from_wire(v: i32, allow_boom: bool) -> SaveResult<DoorType> {
    Ok(match v {
        0 => DoorType::Normal,
        1 => DoorType::Close30ThenOpen,
        2 => DoorType::Close,
        3 => DoorType::Open,
        4 => DoorType::RaiseIn5Mins,
        5 => DoorType::BlazeRaise,
        6 => DoorType::BlazeOpen,
        7 => DoorType::BlazeClose,
        100..=107 if allow_boom => match v {
            100 => DoorType::GenRaise,
            101 => DoorType::GenBlazeRaise,
            102 => DoorType::GenOpen,
            103 => DoorType::GenBlazeOpen,
            104 => DoorType::GenClose,
            105 => DoorType::GenBlazeClose,
            106 => DoorType::GenCdO,
            107 => DoorType::GenBlazeCdO,
            _ => unreachable!(),
        },
        100..=107 => {
            return fail(
                "special.door.type",
                "Boom generalized doors require the Phase 9.5 Boom save section",
            )
        }
        _ => return fail("special.door.type", format!("invalid door type {}", v)),
    })
}

/// Vudu FloorType -> Vanilla `floor_e` (order differs!).
fn floor_type_to_wire(t: FloorType) -> i32 {
    match t {
        FloorType::LowerFloor => 0,
        FloorType::LowerFloorToLowest => 1,
        FloorType::TurboLower => 2,
        FloorType::RaiseFloor => 3,
        FloorType::RaiseFloorToNearest => 4,
        FloorType::RaiseToTexture => 5,
        FloorType::LowerAndChange => 6,
        FloorType::RaiseFloor24 => 7,
        FloorType::RaiseFloor24AndChange => 8,
        FloorType::RaiseFloorCrush => 9,
        FloorType::RaiseFloorTurbo => 10,
        FloorType::DonutRaise => 11,
        FloorType::RaiseFloor512 => 12,
        FloorType::GenFloor => 100,
        FloorType::GenFloorChg => 101,
        FloorType::GenFloorChg0 => 102,
        FloorType::GenFloorChgT => 103,
        FloorType::GenBuildStair => 104,
        FloorType::RaiseFloor32Turbo => 105,
        FloorType::LowerFloor24 => 106,
        FloorType::LowerFloor32Turbo => 107,
        FloorType::LowerFloorToNearest => 108,
    }
}

fn floor_type_from_wire(v: i32, allow_boom: bool) -> SaveResult<FloorType> {
    Ok(match v {
        0 => FloorType::LowerFloor,
        1 => FloorType::LowerFloorToLowest,
        2 => FloorType::TurboLower,
        3 => FloorType::RaiseFloor,
        4 => FloorType::RaiseFloorToNearest,
        5 => FloorType::RaiseToTexture,
        6 => FloorType::LowerAndChange,
        7 => FloorType::RaiseFloor24,
        8 => FloorType::RaiseFloor24AndChange,
        9 => FloorType::RaiseFloorCrush,
        10 => FloorType::RaiseFloorTurbo,
        11 => FloorType::DonutRaise,
        12 => FloorType::RaiseFloor512,
        100..=108 if allow_boom => match v {
            100 => FloorType::GenFloor,
            101 => FloorType::GenFloorChg,
            102 => FloorType::GenFloorChg0,
            103 => FloorType::GenFloorChgT,
            104 => FloorType::GenBuildStair,
            105 => FloorType::RaiseFloor32Turbo,
            106 => FloorType::LowerFloor24,
            107 => FloorType::LowerFloor32Turbo,
            108 => FloorType::LowerFloorToNearest,
            _ => unreachable!(),
        },
        100..=108 => {
            return fail(
                "special.floor.type",
                "Boom generalized/extended floors require the Phase 9.5 Boom save section",
            )
        }
        _ => return fail("special.floor.type", format!("invalid floor type {}", v)),
    })
}

fn crush_to_wire(c: CrushMode) -> i32 {
    match c {
        CrushMode::None => 0,
        CrushMode::True => 1,
        CrushMode::Uninitialized => 10,
    }
}

fn crush_from_wire(v: i32) -> CrushMode {
    match v {
        0 => CrushMode::None,
        1 => CrushMode::True,
        _ => CrushMode::Uninitialized,
    }
}

fn plat_status_to_wire(s: PlatStatus) -> i32 {
    match s {
        PlatStatus::Up => 0,
        PlatStatus::Down => 1,
        PlatStatus::Waiting => 2,
        PlatStatus::InStasis => 3,
    }
}

fn plat_status_from_wire(v: i32, context: &'static str) -> SaveResult<PlatStatus> {
    Ok(match v {
        0 => PlatStatus::Up,
        1 => PlatStatus::Down,
        2 => PlatStatus::Waiting,
        3 => PlatStatus::InStasis,
        _ => return fail(context, format!("invalid plat status {}", v)),
    })
}

fn plat_type_to_wire(t: PlatType) -> i32 {
    match t {
        PlatType::PerpetualRaise => 0,
        PlatType::DownWaitUpStay => 1,
        PlatType::RaiseAndChange => 2,
        PlatType::RaiseToNearestAndChange => 3,
        PlatType::BlazeDWUS => 4,
        PlatType::GenLift => 100,
        PlatType::GenPerpetual => 101,
        PlatType::ToggleUpDn => 102,
    }
}

fn plat_type_from_wire(v: i32, allow_boom: bool) -> SaveResult<PlatType> {
    Ok(match v {
        0 => PlatType::PerpetualRaise,
        1 => PlatType::DownWaitUpStay,
        2 => PlatType::RaiseAndChange,
        3 => PlatType::RaiseToNearestAndChange,
        4 => PlatType::BlazeDWUS,
        100..=102 if allow_boom => match v {
            100 => PlatType::GenLift,
            101 => PlatType::GenPerpetual,
            102 => PlatType::ToggleUpDn,
            _ => unreachable!(),
        },
        100..=102 => {
            return fail(
                "special.plat.type",
                "Boom generalized/toggle plats require the Phase 9.5 Boom save section",
            )
        }
        _ => return fail("special.plat.type", format!("invalid plat type {}", v)),
    })
}

fn write_special(
    w: &mut Writer,
    level: &Level,
    rec: &VanillaSpecialRecord,
    wad: &VanillaWadTables,
    fallback: bool,
) -> SaveResult<()> {
    match rec {
        VanillaSpecialRecord::Ceiling(c) => {
            if c.sector >= level.sectors.len() {
                return fail("special.ceiling.sector", format!("sector {} out of range", c.sector));
            }
            w.write_u8(TC_CEILING)?;
            w.align4()?;
            let start = w.len();
            w.write_zeros(12)?; // thinker prev/next/function (ignored on load)
            w.write_i32(ceiling_type_to_wire(c.ceiling_type))?;
            w.write_i32(c.sector as i32)?;
            w.write_i32(c.bottom_height.0)?;
            w.write_i32(c.top_height.0)?;
            w.write_i32(c.speed.0)?;
            w.write_i32(if c.crush { 1 } else { 0 })?;
            w.write_i32(c.direction)?;
            w.write_i32(c.tag as i32)?;
            w.write_i32(c.old_direction)?;
            if w.len() - start != 48 {
                return fail("special.ceiling", "internal size mismatch");
            }
        }
        VanillaSpecialRecord::Door(d) => {
            if d.sector >= level.sectors.len() {
                return fail("special.door.sector", format!("sector {} out of range", d.sector));
            }
            w.write_u8(TC_DOOR)?;
            w.align4()?;
            let start = w.len();
            w.write_zeros(12)?; // thinker prev/next/function (ignored on load)
            w.write_i32(door_type_to_wire(d.door_type))?;
            w.write_i32(d.sector as i32)?;
            w.write_i32(d.top_height.0)?;
            w.write_i32(d.speed.0)?;
            w.write_i32(d.direction)?;
            w.write_i32(d.top_wait)?;
            w.write_i32(d.top_countdown)?;
            if w.len() - start != 40 {
                return fail("special.door", "internal size mismatch");
            }
        }
        VanillaSpecialRecord::Floor(f) => {
            if f.sector >= level.sectors.len() {
                return fail("special.floor.sector", format!("sector {} out of range", f.sector));
            }
            let tex_idx = if f.texture == [0u8; 8] {
                if matches!(f.floor_type, FloorType::LowerAndChange | FloorType::DonutRaise)
                    && !fallback
                {
                    return fail(
                        "special.floor.texture",
                        "empty texture for texture-changing floor special",
                    );
                }
                if fallback && wad.num_flats() == 0 {
                    return fail("special.floor.texture", "no flats available for native fallback");
                }
                0i16
            } else {
                match wad.flat_index_for_name(&f.texture) {
                    Ok(idx) => index_to_i16(idx, "special.floor.texture")?,
                    Err(_) if fallback => {
                        if wad.num_flats() == 0 {
                            return fail(
                                "special.floor.texture",
                                "no flats available for native fallback",
                            );
                        }
                        0i16
                    }
                    Err(e) => return Err(e),
                }
            };
            w.write_u8(TC_FLOOR)?;
            w.align4()?;
            let start = w.len();
            w.write_zeros(12)?; // thinker prev/next/function (ignored on load)
            w.write_i32(floor_type_to_wire(f.floor_type))?;
            w.write_i32(crush_to_wire(f.crush))?;
            w.write_i32(f.sector as i32)?;
            w.write_i32(f.direction)?;
            w.write_i32(f.new_special as i32)?;
            w.write_i16(tex_idx)?;
            w.write_i32(f.dest_height.0)?;
            w.write_i32(f.speed.0)?;
            if w.len() - start != 42 {
                return fail("special.floor", "internal size mismatch");
            }
        }
        VanillaSpecialRecord::Plat(p) => {
            if p.sector >= level.sectors.len() {
                return fail("special.plat.sector", format!("sector {} out of range", p.sector));
            }
            w.write_u8(TC_PLAT)?;
            w.align4()?;
            let start = w.len();
            w.write_zeros(12)?; // thinker prev/next/function (ignored on load)
            w.write_i32(p.sector as i32)?;
            w.write_i32(p.speed.0)?;
            w.write_i32(p.low.0)?;
            w.write_i32(p.high.0)?;
            w.write_i32(p.wait)?;
            w.write_i32(p.count)?;
            w.write_i32(plat_status_to_wire(p.status))?;
            w.write_i32(plat_status_to_wire(p.old_status))?;
            w.write_i32(if p.crush { 1 } else { 0 })?;
            w.write_i32(p.tag as i32)?;
            w.write_i32(plat_type_to_wire(p.plat_type))?;
            if w.len() - start != 56 {
                return fail("special.plat", "internal size mismatch");
            }
        }
        VanillaSpecialRecord::Light(l) => match l {
            LightThinker::FireFlicker { .. } => {
                return fail("special.light", "FireFlicker is not representable on Vanilla core");
            }
            LightThinker::LightFlash {
                sector,
                count,
                maxlight,
                minlight,
                maxtime,
                mintime,
            } => {
                if *sector >= level.sectors.len() {
                    return fail("special.flash.sector", "sector out of range");
                }
                w.write_u8(TC_FLASH)?;
                w.align4()?;
                let start = w.len();
                w.write_zeros(12)?; // thinker prev/next/function (ignored on load)
                w.write_i32(*sector as i32)?;
                w.write_i32(*count)?;
                w.write_i32(*maxlight as i32)?;
                w.write_i32(*minlight as i32)?;
                w.write_i32(*maxtime)?;
                w.write_i32(*mintime)?;
                if w.len() - start != 36 {
                    return fail("special.flash", "internal size mismatch");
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
                if *sector >= level.sectors.len() {
                    return fail("special.strobe.sector", "sector out of range");
                }
                w.write_u8(TC_STROBE)?;
                w.align4()?;
                let start = w.len();
                w.write_zeros(12)?; // thinker prev/next/function (ignored on load)
                w.write_i32(*sector as i32)?;
                w.write_i32(*count)?;
                w.write_i32(*minlight as i32)?;
                w.write_i32(*maxlight as i32)?;
                w.write_i32(*darktime)?;
                w.write_i32(*brighttime)?;
                if w.len() - start != 36 {
                    return fail("special.strobe", "internal size mismatch");
                }
            }
            LightThinker::Glow {
                sector,
                minlight,
                maxlight,
                direction,
            } => {
                if *sector >= level.sectors.len() {
                    return fail("special.glow.sector", "sector out of range");
                }
                w.write_u8(TC_GLOW)?;
                w.align4()?;
                let start = w.len();
                w.write_zeros(12)?; // thinker prev/next/function (ignored on load)
                w.write_i32(*sector as i32)?;
                w.write_i32(*minlight as i32)?;
                w.write_i32(*maxlight as i32)?;
                w.write_i32(*direction as i32)?;
                if w.len() - start != 28 {
                    return fail("special.glow", "internal size mismatch");
                }
            }
        },
    }
    Ok(())
}

fn read_i16_checked(v: i32, context: &'static str) -> SaveResult<i16> {
    i16::try_from(v).map_err(|_| SaveError::new(context, format!("value {} out of i16 range", v)))
}

fn read_special(
    r: &mut Reader<'_>,
    class: u8,
    sectors_len: usize,
    wad: &VanillaWadTables,
    allow_boom: bool,
) -> SaveResult<VanillaSpecialRecord> {
    let sector_index = |v: i32, ctx: &'static str| -> SaveResult<usize> {
        if v < 0 || v as usize >= sectors_len {
            return fail(ctx, format!("sector index {} out of range {}", v, sectors_len));
        }
        Ok(v as usize)
    };
    match class {
        TC_CEILING => {
            let start = r.pos();
            let _thinker = r.read_bytes(12, "special.ceiling.thinker")?;
            let ceiling_type = ceiling_type_from_wire(r.read_i32("special.ceiling.type")?, allow_boom)?;
            let sector = sector_index(r.read_i32("special.ceiling.sector")?, "special.ceiling.sector")?;
            let bottom_height = Fixed(r.read_i32("special.ceiling.bottomheight")?);
            let top_height = Fixed(r.read_i32("special.ceiling.topheight")?);
            let speed = Fixed(r.read_i32("special.ceiling.speed")?);
            let crush = r.read_i32("special.ceiling.crush")? != 0;
            let direction = r.read_i32("special.ceiling.direction")?;
            let tag = read_i16_checked(r.read_i32("special.ceiling.tag")?, "special.ceiling.tag")?;
            let old_direction = r.read_i32("special.ceiling.olddirection")?;
            if r.pos() - start != 48 {
                return fail("special.ceiling", "internal size mismatch");
            }
            Ok(VanillaSpecialRecord::Ceiling(CeilingThinker {
                sector,
                ceiling_type,
                bottom_height,
                top_height,
                speed,
                old_speed: speed,
                crush,
                direction,
                old_direction,
                new_special: 0,
                new_oldspecial: 0,
                texture: [0; 8],
                tag,
                active: true,
            }))
        }
        TC_DOOR => {
            let start = r.pos();
            let _thinker = r.read_bytes(12, "special.door.thinker")?;
            let door_type = door_type_from_wire(r.read_i32("special.door.type")?, allow_boom)?;
            let sector = sector_index(r.read_i32("special.door.sector")?, "special.door.sector")?;
            let top_height = Fixed(r.read_i32("special.door.topheight")?);
            let speed = Fixed(r.read_i32("special.door.speed")?);
            let direction = r.read_i32("special.door.direction")?;
            let top_wait = r.read_i32("special.door.topwait")?;
            let top_countdown = r.read_i32("special.door.topcountdown")?;
            if r.pos() - start != 40 {
                return fail("special.door", "internal size mismatch");
            }
            Ok(VanillaSpecialRecord::Door(DoorThinker {
                sector,
                door_type,
                top_height,
                speed,
                direction,
                top_wait,
                top_countdown,
                active: true,
                line: None,
            }))
        }
        TC_FLOOR => {
            let start = r.pos();
            let _thinker = r.read_bytes(12, "special.floor.thinker")?;
            let floor_type = floor_type_from_wire(r.read_i32("special.floor.type")?, allow_boom)?;
            let crush = crush_from_wire(r.read_i32("special.floor.crush")?);
            let sector = sector_index(r.read_i32("special.floor.sector")?, "special.floor.sector")?;
            let direction = r.read_i32("special.floor.direction")?;
            let new_special = read_i16_checked(
                r.read_i32("special.floor.newspecial")?,
                "special.floor.newspecial",
            )?;
            let texture_raw = r.read_i16("special.floor.texture")?;
            let texture = if texture_raw < 0 {
                if matches!(floor_type, FloorType::LowerAndChange | FloorType::DonutRaise) {
                    return fail(
                        "special.floor.texture",
                        format!("negative flat index {} for texture-changing floor", texture_raw),
                    );
                }
                [0u8; 8]
            } else {
                wad.flat_name_for_index(texture_raw as usize)?
            };
            let dest_height = Fixed(r.read_i32("special.floor.destheight")?);
            let speed = Fixed(r.read_i32("special.floor.speed")?);
            if r.pos() - start != 42 {
                return fail("special.floor", "internal size mismatch");
            }
            Ok(VanillaSpecialRecord::Floor(FloorThinker {
                sector,
                floor_type,
                crush,
                direction,
                speed,
                dest_height,
                new_special,
                new_oldspecial: 0,
                texture,
                active: true,
            }))
        }
        TC_PLAT => {
            let start = r.pos();
            let _thinker = r.read_bytes(12, "special.plat.thinker")?;
            let sector = sector_index(r.read_i32("special.plat.sector")?, "special.plat.sector")?;
            let speed = Fixed(r.read_i32("special.plat.speed")?);
            let low = Fixed(r.read_i32("special.plat.low")?);
            let high = Fixed(r.read_i32("special.plat.high")?);
            let wait = r.read_i32("special.plat.wait")?;
            let count = r.read_i32("special.plat.count")?;
            let status = plat_status_from_wire(r.read_i32("special.plat.status")?, "special.plat.status")?;
            let old_status = plat_status_from_wire(
                r.read_i32("special.plat.oldstatus")?,
                "special.plat.oldstatus",
            )?;
            let crush = r.read_i32("special.plat.crush")? != 0;
            let tag = read_i16_checked(r.read_i32("special.plat.tag")?, "special.plat.tag")?;
            let plat_type = plat_type_from_wire(r.read_i32("special.plat.type")?, allow_boom)?;
            if r.pos() - start != 56 {
                return fail("special.plat", "internal size mismatch");
            }
            Ok(VanillaSpecialRecord::Plat(PlatThinker {
                sector,
                plat_type,
                status,
                old_status,
                speed,
                low,
                high,
                wait,
                count,
                crush,
                tag,
                active: true,
            }))
        }
        TC_FLASH => {
            let start = r.pos();
            let _thinker = r.read_bytes(12, "special.flash.thinker")?;
            let sector = sector_index(r.read_i32("special.flash.sector")?, "special.flash.sector")?;
            let count = r.read_i32("special.flash.count")?;
            let maxlight = read_i16_checked(r.read_i32("special.flash.maxlight")?, "special.flash.maxlight")?;
            let minlight = read_i16_checked(r.read_i32("special.flash.minlight")?, "special.flash.minlight")?;
            let maxtime = r.read_i32("special.flash.maxtime")?;
            let mintime = r.read_i32("special.flash.mintime")?;
            if r.pos() - start != 36 {
                return fail("special.flash", "internal size mismatch");
            }
            Ok(VanillaSpecialRecord::Light(LightThinker::LightFlash {
                sector,
                count,
                maxlight,
                minlight,
                maxtime,
                mintime,
            }))
        }
        TC_STROBE => {
            let start = r.pos();
            let _thinker = r.read_bytes(12, "special.strobe.thinker")?;
            let sector = sector_index(r.read_i32("special.strobe.sector")?, "special.strobe.sector")?;
            let count = r.read_i32("special.strobe.count")?;
            let minlight = read_i16_checked(r.read_i32("special.strobe.minlight")?, "special.strobe.minlight")?;
            let maxlight = read_i16_checked(r.read_i32("special.strobe.maxlight")?, "special.strobe.maxlight")?;
            let darktime = r.read_i32("special.strobe.darktime")?;
            let brighttime = r.read_i32("special.strobe.brighttime")?;
            if r.pos() - start != 36 {
                return fail("special.strobe", "internal size mismatch");
            }
            Ok(VanillaSpecialRecord::Light(LightThinker::StrobeFlash {
                sector,
                count,
                minlight,
                maxlight,
                darktime,
                brighttime,
            }))
        }
        TC_GLOW => {
            let start = r.pos();
            let _thinker = r.read_bytes(12, "special.glow.thinker")?;
            let sector = sector_index(r.read_i32("special.glow.sector")?, "special.glow.sector")?;
            let minlight = read_i16_checked(r.read_i32("special.glow.minlight")?, "special.glow.minlight")?;
            let maxlight = read_i16_checked(r.read_i32("special.glow.maxlight")?, "special.glow.maxlight")?;
            let direction_raw = r.read_i32("special.glow.direction")?;
            let direction = i8::try_from(direction_raw).map_err(|_| {
                SaveError::new("special.glow.direction", format!("direction {} out of i8", direction_raw))
            })?;
            if r.pos() - start != 28 {
                return fail("special.glow", "internal size mismatch");
            }
            Ok(VanillaSpecialRecord::Light(LightThinker::Glow {
                sector,
                minlight,
                maxlight,
                direction,
            }))
        }
        _ => fail("specials", format!("unknown special class {}", class)),
    }
}

// ---------------------------------------------------------------------------
// Vanilla core snapshot + encode/decode/apply
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VanillaSave {
    pub header: VanillaHeader,
    pub player: VanillaPlayerRecord,
    pub world: VanillaWorldOverlay,
    pub mobjs: Vec<VanillaMobjRecord>,
    pub specials: Vec<VanillaSpecialRecord>,
}

fn is_generalized_floor_type(t: FloorType) -> bool {
    matches!(
        t,
        FloorType::GenFloor
            | FloorType::GenFloorChg
            | FloorType::GenFloorChg0
            | FloorType::GenFloorChgT
            | FloorType::GenBuildStair
    )
}

fn is_boom_extended_floor_type(t: FloorType) -> bool {
    matches!(
        t,
        FloorType::RaiseFloor32Turbo
            | FloorType::LowerFloor24
            | FloorType::LowerFloor32Turbo
            | FloorType::LowerFloorToNearest
    )
}

fn is_generalized_plat_type(t: PlatType) -> bool {
    matches!(t, PlatType::GenLift | PlatType::GenPerpetual)
}

fn is_generalized_ceiling_type(t: CeilingType) -> bool {
    matches!(
        t,
        CeilingType::GenCeiling
            | CeilingType::GenCeilingChg
            | CeilingType::GenCeilingChg0
            | CeilingType::GenCeilingChgT
            | CeilingType::GenCrusher
            | CeilingType::GenSilentCrusher
    )
}

fn is_boom_extended_ceiling_type(t: CeilingType) -> bool {
    matches!(t, CeilingType::LowerToLowest | CeilingType::LowerToMaxFloor)
}

fn is_generalized_door_type(t: DoorType) -> bool {
    matches!(
        t,
        DoorType::GenRaise
            | DoorType::GenBlazeRaise
            | DoorType::GenOpen
            | DoorType::GenBlazeOpen
            | DoorType::GenClose
            | DoorType::GenBlazeClose
            | DoorType::GenCdO
            | DoorType::GenBlazeCdO
    )
}

fn validate_singleplayer(level: &Level, body: &PlayerBody) -> SaveResult<()> {
    if level.netgame || level.deathmatch != 0 {
        return fail("save", "single-player only (netgame/deathmatch unsupported)");
    }
    if level.playeringame != [true, false, false, false] || level.consoleplayer != 0 {
        return fail("save", "single-player only (player 0 must be the sole active/console player)");
    }
    if body.player_index != 0 {
        return fail("save", "active PlayerBody must be player 0");
    }
    if level.pbodies.iter().any(|p| p.is_some()) || level.player_mobj.iter().any(|p| p.is_some()) {
        return fail("save", "multiplayer player bodies/mirrors are unsupported");
    }
    if level.compat.contains(CompatFlags::BOOM_BASE) {
        return Ok(());
    }
    // Boom generalized movers and stair-build locks are not part of the legacy
    // native SPECIALS/native-extension layout; reject on non-Boom bases rather
    // than lose Boom-only transfer/release state (the BOOM section covers cl9).
    if level.floors.iter().any(|f| is_generalized_floor_type(f.floor_type))
        || level.plats.iter().any(|p| is_generalized_plat_type(p.plat_type))
        || level
            .ceilings
            .iter()
            .any(|c| is_generalized_ceiling_type(c.ceiling_type))
        || level.doors.iter().any(|d| is_generalized_door_type(d.door_type))
    {
        return fail(
            "save.boom.generalized",
            "Boom generalized movers require the Phase 9.5 Boom save section",
        );
    }
    if level.floors.iter().any(|f| is_boom_extended_floor_type(f.floor_type))
        || level.plats.iter().any(|p| p.plat_type == PlatType::ToggleUpDn)
        || level
            .ceilings
            .iter()
            .any(|c| is_boom_extended_ceiling_type(c.ceiling_type))
    {
        return fail(
            "save.boom.extended",
            "Boom extended movers require the Phase 9.5 Boom save section",
        );
    }
    if level.elevators.iter().any(|e| e.active) {
        return fail(
            "save.boom.elevator",
            "Boom elevators require the Phase 9.5 Boom save section",
        );
    }
    if level.sectors.iter().any(|s| s.stairlock != 0) {
        return fail(
            "save.boom.stairlock",
            "Boom generalized stair buildings require the Phase 9.5 Boom save section",
        );
    }
    Ok(())
}

fn validate_no_hybrid(level: &Level) -> SaveResult<()> {
    if !level.puffs.is_empty() || !level.teleport_fogs.is_empty() || !level.missiles.is_empty() {
        return fail(
            "save",
            format!(
                "Vudu hybrid vectors non-empty (puffs={}, teleport_fogs={}, missiles={}); Phase 3 extension required",
                level.puffs.len(),
                level.teleport_fogs.len(),
                level.missiles.len()
            ),
        );
    }
    Ok(())
}

fn fallback_claim_sector(
    fallback: bool,
    owned: &mut [bool],
    sec: usize,
) -> SaveResult<bool> {
    match owned.get_mut(sec) {
        Some(flag) => {
            if *flag {
                if fallback {
                    Ok(false)
                } else {
                    fail(
                        "save.special",
                        format!("duplicate active plane-special owner for sector {}", sec),
                    )
                }
            } else {
                *flag = true;
                Ok(true)
            }
        }
        // Out-of-range sectors are rejected by write_special.
        None => Ok(true),
    }
}

/// Serialize a single-player Vudu level + active player into the Vanilla core format.
pub fn encode_vanilla_core(
    level: &Level,
    body: &PlayerBody,
    wad: &VanillaWadTables,
    description: &str,
) -> SaveResult<Vec<u8>> {
    encode_vanilla_core_inner(level, body, wad, description, false, false)
}

/// Serialize a Vanilla core save with an explicit `player.didsecret` value.
pub fn encode_vanilla_core_with_didsecret(
    level: &Level,
    body: &PlayerBody,
    wad: &VanillaWadTables,
    description: &str,
    didsecret: bool,
) -> SaveResult<Vec<u8>> {
    encode_vanilla_core_inner(level, body, wad, description, false, didsecret)
}

fn encode_vanilla_core_inner(
    level: &Level,
    body: &PlayerBody,
    wad: &VanillaWadTables,
    description: &str,
    fallback: bool,
    didsecret: bool,
) -> SaveResult<Vec<u8>> {
    validate_singleplayer(level, body)?;
    if !fallback {
        validate_no_hybrid(level)?;
    }
    if !fallback {
        for &t in &level.thinker_order {
            if matches!(t, ThinkerRef::Missile(_)) {
                return fail(
                    "save.thinker_order",
                    "stale ThinkerRef::Missile present; legacy missile thinkers are unsupported",
                );
            }
            if !level.compat.contains(CompatFlags::BOOM_BASE)
                && matches!(
                    t,
                    ThinkerRef::Friction(_)
                        | ThinkerRef::Scroll(_)
                        | ThinkerRef::Pusher(_)
                        | ThinkerRef::Elevator(_)
                )
            {
                return fail(
                    "save.thinker_order",
                    "Boom thinkers require the Phase 9.5 Boom save section",
                );
            }
        }
    }

    let description = encode_description(description)?;
    let header = VanillaHeader {
        description,
        skill: level.skill,
        episode: level.episode,
        map: level.map,
        playeringame: [true, false, false, false],
        level_time: level.level_time,
    };

    let mut w = Writer::with_capacity(SAVEGAMESIZE, 4096);
    write_header(&mut w, &header)?;
    // Vanilla `PADSAVEP()` before each active player; header ends at 50 -> 52.
    w.align4()?;
    write_player_record(&mut w, body, fallback, didsecret)?;
    write_world(&mut w, level, wad, fallback)?;

    // --- mobjs: unified thinker order; synthesize console player mobj. ---
    // Vanilla spawns every map thing, including `MT_TELEPORTMAN` (doomednum 14),
    // as an ordinary inert mobj thinker. Vudu stores those map things separately
    // in `Level::teleport_dests`, so synthesize matching Vanilla records here.
    // Emitting them as a block preserves their relative thinker order (which is
    // what `EV_Teleport` uses to pick the first destination in a tagged sector).
    // If the level already carries active `MT_TELEPORTMAN` mobjs (non-canonical
    // Vudu state), those are emitted through `thinker_order` instead.
    let has_teleportman_mobj = level
        .things
        .iter()
        .any(|m| m.active && m.mobj_type == MobjType::MT_TELEPORTMAN);
    if !has_teleportman_mobj {
        let info = level.tables.mobjinfo[MobjType::MT_TELEPORTMAN as usize];
        let st = level.tables.states[state_to_index(info.spawnstate) as usize];
        for td in &level.teleport_dests {
            let Some(sec) = level.sectors.get(td.sector) else {
                return fail(
                    "save.teleportman",
                    format!("teleport destination sector {} out of range", td.sector),
                );
            };
            let deg = ((td.angle >> 29) * 45) as i16;
            let synth = SyntheticMobj {
                x: td.x,
                y: td.y,
                z: sec.floor_height,
                angle: td.angle,
                sprite: st.sprite,
                frame: st.frame,
                floorz: sec.floor_height,
                ceilingz: sec.ceiling_height,
                radius: Fixed(info.radius),
                height: Fixed(info.height),
                momx: Fixed::ZERO,
                momy: Fixed::ZERO,
                momz: Fixed::ZERO,
                mobj_type: MobjType::MT_TELEPORTMAN,
                tics: st.tics,
                state: info.spawnstate,
                flags: info.flags,
                health: info.spawnhealth,
                movedir: 0,
                movecount: 0,
                reactiontime: if level.skill == 4 { 0 } else { info.reactiontime },
                threshold: 0,
                player: None,
                lastlook: 0,
                spawnpoint: MapThingSpawn {
                    x: fixed_to_map_i16(td.x, "teleportman.spawnpoint.x", fallback)?,
                    y: fixed_to_map_i16(td.y, "teleportman.spawnpoint.y", fallback)?,
                    angle: deg,
                    kind: 14,
                    options: 0,
                },
                _marker: std::marker::PhantomData,
            };
            w.write_u8(TC_MOBJ)?;
            w.align4()?;
            write_mobj_payload(&mut w, &synth)?;
        }
    }
    let mut emitted_mobj = vec![false; level.things.len()];
    let mut seen_refs = vec![false; level.things.len()];
    let mut emitted_player = false;
    for &t in &level.thinker_order {
        match t {
            ThinkerRef::Player(pi) => {
                if pi != 0 {
                    return fail("save.thinker_order", format!("unsupported player ref {}", pi));
                }
                if emitted_player {
                    return fail("save.thinker_order", "duplicate Player(0) thinker ref");
                }
                emitted_player = true;
                let synth = SyntheticMobj::synthetic_player(body, &level.tables);
                w.write_u8(TC_MOBJ)?;
                w.align4()?;
                write_mobj_payload(&mut w, &synth)?;
            }
            ThinkerRef::Mobj(idx) => {
                if idx >= level.things.len() {
                    return fail(
                        "save.thinker_order",
                        format!("mobj index {} out of range {}", idx, level.things.len()),
                    );
                }
                let m = &level.things[idx];
                if !m.active {
                    continue;
                }
                if seen_refs[idx] {
                    return fail("save.thinker_order", format!("duplicate mobj ref {}", idx));
                }
                seen_refs[idx] = true;
                let player = if fallback {
                    if m.mobj_type == MobjType::MT_PLAYER
                        && (m.is_voodoo_doll || m.spawnpoint.kind == 1)
                    {
                        Some(0)
                    } else {
                        None
                    }
                } else if m.is_voodoo_doll
                    || (m.mobj_type == MobjType::MT_PLAYER && m.spawnpoint.kind == 1)
                {
                    if emitted_player {
                        return fail(
                            "save.mobj",
                            "player-owned mobj appears after Player(0); in Vanilla it would overwrite player->mo",
                        );
                    }
                    Some(0)
                } else if m.mobj_type == MobjType::MT_PLAYER {
                    // A stray non-voodoo player type cannot be represented as single-player.
                    return fail("save.mobj", "non-voodoo MT_PLAYER mobj unsupported");
                } else {
                    None
                };
                emitted_mobj[idx] = true;
                let synth = SyntheticMobj::from_mobj(m, player);
                w.write_u8(TC_MOBJ)?;
                w.align4()?;
                write_mobj_payload(&mut w, &synth)?;
            }
            _ => {}
        }
    }
    if !emitted_player {
        return fail("save.thinker_order", "Player(0) missing from thinker_order");
    }
    for (idx, m) in level.things.iter().enumerate() {
        if m.active && !emitted_mobj[idx] {
            return fail(
                "save.mobj",
                format!("active mobj {} omitted from thinker_order", idx),
            );
        }
    }
    w.write_u8(TC_END)?;

    // --- specials in unified thinker order ---
    let mut door_seen = vec![false; level.doors.len()];
    let mut floor_seen = vec![false; level.floors.len()];
    let mut plat_seen = vec![false; level.plats.len()];
    let mut ceiling_seen = vec![false; level.ceilings.len()];
    let mut light_seen = vec![false; level.lights.len()];
    let mut sector_owned = vec![false; level.sectors.len()];
    let mut emitting: Option<VanillaSpecialRecord> = None;
    for &t in &level.thinker_order {
        match t {
            ThinkerRef::Door(idx) => {
                let Some(d) = level.doors.get(idx).copied() else {
                    return fail("save.thinker_order", format!("door index {} out of range", idx));
                };
                if d.active {
                    if door_seen[idx] {
                        return fail("save.special", "duplicate door thinker ref");
                    }
                    door_seen[idx] = true;
                    if fallback_claim_sector(fallback, &mut sector_owned, d.sector)? {
                        emitting = Some(VanillaSpecialRecord::Door(d));
                    }
                }
            }
            ThinkerRef::Floor(idx) => {
                let Some(f) = level.floors.get(idx).copied() else {
                    return fail("save.thinker_order", format!("floor index {} out of range", idx));
                };
                if f.active {
                    if floor_seen[idx] {
                        return fail("save.special", "duplicate floor thinker ref");
                    }
                    floor_seen[idx] = true;
                    if fallback_claim_sector(fallback, &mut sector_owned, f.sector)? {
                        emitting = Some(VanillaSpecialRecord::Floor(f));
                    }
                }
            }
            ThinkerRef::Plat(idx) => {
                let Some(p) = level.plats.get(idx).copied() else {
                    return fail("save.thinker_order", format!("plat index {} out of range", idx));
                };
                if p.active {
                    if plat_seen[idx] {
                        return fail("save.special", "duplicate plat thinker ref");
                    }
                    plat_seen[idx] = true;
                    if fallback_claim_sector(fallback, &mut sector_owned, p.sector)? {
                        emitting = Some(VanillaSpecialRecord::Plat(p));
                    }
                }
            }
            ThinkerRef::Ceiling(idx) => {
                let Some(c) = level.ceilings.get(idx).copied() else {
                    return fail("save.thinker_order", format!("ceiling index {} out of range", idx));
                };
                if c.active {
                    if ceiling_seen[idx] {
                        return fail("save.special", "duplicate ceiling thinker ref");
                    }
                    ceiling_seen[idx] = true;
                    if fallback_claim_sector(fallback, &mut sector_owned, c.sector)? {
                        emitting = Some(VanillaSpecialRecord::Ceiling(c));
                    }
                }
            }
            ThinkerRef::Light(idx) => {
                let Some(l) = level.lights.get(idx).copied() else {
                    return fail("save.thinker_order", format!("light index {} out of range", idx));
                };
                // FireFlicker is omitted on Vanilla core (Vanilla P_ArchiveSpecials bug).
                if matches!(l, LightThinker::FireFlicker { .. }) {
                    continue;
                }
                if light_seen[idx] {
                    return fail("save.special", "duplicate light thinker ref");
                }
                light_seen[idx] = true;
                emitting = Some(VanillaSpecialRecord::Light(l));
            }
            _ => {}
        }
        if let Some(rec) = emitting.take() {
            write_special(&mut w, level, &rec, wad, fallback)?;
        }
    }
    for (idx, d) in level.doors.iter().enumerate() {
        if d.active && !door_seen[idx] {
            return fail("save.special", format!("active door {} omitted from thinker_order", idx));
        }
    }
    for (idx, f) in level.floors.iter().enumerate() {
        if f.active && !floor_seen[idx] {
            return fail("save.special", format!("active floor {} omitted from thinker_order", idx));
        }
    }
    for (idx, p) in level.plats.iter().enumerate() {
        if p.active && !plat_seen[idx] {
            return fail("save.special", format!("active plat {} omitted from thinker_order", idx));
        }
    }
    for (idx, c) in level.ceilings.iter().enumerate() {
        if c.active && !ceiling_seen[idx] {
            return fail("save.special", format!("active ceiling {} omitted from thinker_order", idx));
        }
    }
    for (idx, l) in level.lights.iter().enumerate() {
        if !matches!(l, LightThinker::FireFlicker { .. }) && !light_seen[idx] {
            return fail("save.special", format!("active light {} omitted from thinker_order", idx));
        }
    }
    w.write_u8(TC_ENDSPECIALS)?;
    w.write_u8(CONSISTENCY_BYTE)?;
    if w.len() > SAVEGAMESIZE {
        return fail(
            "save",
            format!("Vanilla save size {} exceeds SAVEGAMESIZE {}", w.len(), SAVEGAMESIZE),
        );
    }
    Ok(w.into_bytes())
}

/// Parse and fully validate a Vanilla core save against a freshly loaded base map.
/// Does not mutate `base` or any live game state.
pub fn decode_vanilla_core(
    data: &[u8],
    wad: &VanillaWadTables,
    base: &Level,
) -> SaveResult<VanillaSave> {
    let (save, consumed) = decode_vanilla_core_prefix(data, wad, base)?;
    if consumed != data.len() {
        return fail(
            "save.trailing",
            format!("{} trailing byte(s)", data.len() - consumed),
        );
    }
    Ok(save)
}

/// Parse and fully validate a Vanilla core save up to the `0x1d` consistency byte.
/// Returns the parsed save and the byte offset immediately after `0x1d`, so the
/// native layer can inspect an optional trailing extension.
fn decode_vanilla_core_prefix(
    data: &[u8],
    wad: &VanillaWadTables,
    base: &Level,
) -> SaveResult<(VanillaSave, usize)> {
    if data.len() > MAX_NATIVE_SAVE_SIZE {
        return fail(
            "save",
            format!("input size {} exceeds cap {}", data.len(), MAX_NATIVE_SAVE_SIZE),
        );
    }
    let mut r = Reader::new(data);
    let header = parse_header_from_reader(&mut r)?;

    if header.playeringame != [true, false, false, false] {
        return fail(
            "save",
            "single-player only: header playeringame must be [1,0,0,0]",
        );
    }
    if base.skill != header.skill || base.episode != header.episode || base.map != header.map {
        return fail(
            "save",
            format!(
                "base map mismatch: header skill/episode/map {}/{}/{} vs base {}/{}/{}",
                header.skill, header.episode, header.map, base.skill, base.episode, base.map
            ),
        );
    }

    r.align4("player.align")?;
    let player = read_player_record(&mut r)?;
    let world = read_world(&mut r, base, wad)?;

    let mut mobjs = Vec::new();
    loop {
        if mobjs.len() >= MAX_RECORDS {
            return fail("thinkers", "mobj record cap exceeded");
        }
        let class = r.read_u8("thinkers.class")?;
        match class {
            TC_END => break,
            TC_MOBJ => {
                r.align4("mobj.align")?;
                mobjs.push(read_mobj_payload(&mut r, &header)?);
            }
            other => {
                return fail(
                    "thinkers.class",
                    format!("unknown thinker class {} at byte {}", other, r.pos() - 1),
                );
            }
        }
    }
    let canonical_player = mobjs
        .iter()
        .rposition(|m| m.player == Some(0))
        .ok_or_else(|| SaveError::new("mobj.player", "save has no player mobj (player=1)"))?;
    if mobjs[canonical_player].mobj_type != MobjType::MT_PLAYER {
        return fail("mobj.player", "last player-owned mobj is not MT_PLAYER");
    }

    let mut specials = Vec::new();
    let mut sector_owner = vec![false; base.sectors.len()];
    loop {
        if specials.len() >= MAX_RECORDS {
            return fail("specials", "special record cap exceeded");
        }
        let class = r.read_u8("specials.class")?;
        if class == TC_ENDSPECIALS {
            break;
        }
        r.align4("special.align")?;
        let allow_boom = base.compat.contains(CompatFlags::BOOM_BASE);
        let rec = read_special(&mut r, class, base.sectors.len(), wad, allow_boom)?;
        let owner_sector = match &rec {
            VanillaSpecialRecord::Ceiling(c) => Some(c.sector),
            VanillaSpecialRecord::Door(d) => Some(d.sector),
            VanillaSpecialRecord::Floor(f) => Some(f.sector),
            VanillaSpecialRecord::Plat(p) => Some(p.sector),
            VanillaSpecialRecord::Light(_) => None,
        };
        if let Some(sec) = owner_sector {
            if let Some(flag) = sector_owner.get_mut(sec) {
                if *flag {
                    return fail(
                        "specials.sector",
                        format!("duplicate plane-special owner for sector {}", sec),
                    );
                }
                *flag = true;
            } else {
                return fail("specials.sector", format!("sector {} out of range", sec));
            }
        }
        specials.push(rec);
    }
    let consistency = r.read_u8("consistency")?;
    if consistency != CONSISTENCY_BYTE {
        return fail(
            "consistency",
            format!("expected 0x1d, found 0x{:02x}", consistency),
        );
    }
    let consumed = r.pos();

    Ok((
        VanillaSave {
            header,
            player,
            world,
            mobjs,
            specials,
        },
        consumed,
    ))
}

// ---------------------------------------------------------------------------
// Applying a validated Vanilla save to a fresh staging level
// ---------------------------------------------------------------------------

fn clear_level_for_load(level: &mut Level, header: &VanillaHeader, rng: &mut DoomRng) {
    for sec in &mut level.sectors {
        sec.has_special_data = false;
        sec.oldspecial = 0;
        sec.stairlock = 0;
        sec.prev_sec = -1;
        sec.next_sec = -1;
        sec.heightsec = None;
        sec.floor_xoffs = Fixed::ZERO;
        sec.floor_yoffs = Fixed::ZERO;
        sec.ceiling_xoffs = Fixed::ZERO;
        sec.ceiling_yoffs = Fixed::ZERO;
        sec.floorlightsec = None;
        sec.ceilinglightsec = None;
        sec.soundtarget = None;
        sec.soundtraversed = 0;
        sec.validcount = 0;
        sec.thinglist = None;
    }
    level.things.clear();
    for slot in &mut level.blocklinks {
        *slot = None;
    }
    level.player_bprev = None;
    level.player_bnext = None;
    level.player_bidx = None;
    level.tmthing = None;
    level.tmfloorz = Fixed::ZERO;
    level.tmceilingz = Fixed::ZERO;
    level.tmceilingline = None;
    level.thinker_order.clear();
    level.doors.clear();
    level.floors.clear();
    level.plats.clear();
    level.ceilings.clear();
    level.lights.clear();
    level.elevators.clear();
    level.friction_thinkers.clear();
    level.scrollers.clear();
    level.pushers.clear();
    level.boom_touch = crate::boom::BoomTouching::new(level.sectors.len());
    level.buttons.clear();
    level.missiles.clear();
    level.puffs.clear();
    level.teleport_fogs.clear();
    level.sound_events.clear();
    level.exit_requested = None;
    level.valid_count = 1;
    level.floatok = false;
    level.spechit_reset = false;
    level.brain_targets.clear();
    level.brain_target_on = 0;
    level.brain_easy = false;
    level.bodyque = [None; BODYQUESIZE];
    level.bodyqueslot = 0;
    level.itemrespawnque = [None; ITEMQUESIZE];
    level.iquehead = 0;
    level.iquetail = 0;
    level.level_timer_tics = None;
    level.pbodies = [None; MAXPLAYERS];
    level.player_mobj = [None; MAXPLAYERS];
    level.netgame = false;
    level.deathmatch = 0;
    level.playeringame = [true, false, false, false];
    level.consoleplayer = 0;
    level.skill = header.skill;
    level.episode = header.episode;
    level.map = header.map;
    level.level_time = header.level_time;
    level.game_time = header.level_time;
    for line in &mut level.lines {
        line.valid_count = 0;
    }
    rng.clear();
}

/// Apply a fully validated Vanilla save to a fresh staging level/body.
///
/// `level` must be a freshly loaded base map matching the header. All validation
/// that can fail happens before mutation; on error the caller should discard staging.
pub fn apply_vanilla_staging(
    level: &mut Level,
    body: &mut PlayerBody,
    rng: &mut DoomRng,
    save: &VanillaSave,
) -> SaveResult<()> {
    // --- Pre-validate everything fallible before mutating staging. ---
    if save.header.skill > 4
        || save.header.episode == 0
        || save.header.map == 0
        || save.header.level_time < 0
        || save.header.playeringame != [true, false, false, false]
    {
        return fail("apply", "invalid save header");
    }
    if level.skill != save.header.skill
        || level.episode != save.header.episode
        || level.map != save.header.map
    {
        return fail(
            "apply",
            format!(
                "staging map mismatch: header skill/episode/map {}/{}/{} vs staged {}/{}/{}",
                save.header.skill,
                save.header.episode,
                save.header.map,
                level.skill,
                level.episode,
                level.map
            ),
        );
    }
    if level.sectors.is_empty() {
        return fail("apply", "staging level has no sectors");
    }
    if level.sectors.len() != save.world.sectors.len()
        || level.lines.len() != save.world.lines.len()
    {
        return fail(
            "apply",
            format!(
                "staging map geometry mismatch: sectors {} vs {}, lines {} vs {}",
                level.sectors.len(),
                save.world.sectors.len(),
                level.lines.len(),
                save.world.lines.len()
            ),
        );
    }
    validate_player_record_fields(&save.player)?;

    let mut side_map: Vec<[Option<usize>; 2]> = Vec::with_capacity(level.lines.len());
    for (i, line) in level.lines.iter().enumerate() {
        let mut mapped = [None, None];
        for j in 0..2 {
            let side_num = line.sidenum[j];
            let present_in_base = side_num != NO_INDEX;
            if present_in_base != save.world.lines[i].sides[j].is_some() {
                return fail(
                    "apply",
                    format!("staging map side presence mismatch at line {} side {}", i, j),
                );
            }
            if side_num != NO_INDEX {
                let side_idx = side_num as usize;
                if side_idx >= level.sides.len() {
                    return fail("apply", format!("base map sidenum {} out of range", side_num));
                }
                mapped[j] = Some(side_idx);
            }
        }
        side_map.push(mapped);
    }

    let canonical_idx = save
        .mobjs
        .iter()
        .rposition(|m| m.player == Some(0))
        .ok_or_else(|| SaveError::new("apply", "save has no player mobj"))?;
    if save.mobjs[canonical_idx].mobj_type != MobjType::MT_PLAYER {
        return fail("apply", "canonical player mobj is not MT_PLAYER");
    }
    for (i, rec) in save.mobjs.iter().enumerate() {
        if rec.movedir > 8 {
            return fail(
                "apply",
                format!("mobj {} movedir {} out of range 0..=8", i, rec.movedir),
            );
        }
        match rec.player {
            None => {}
            Some(0) => {
                if rec.mobj_type != MobjType::MT_PLAYER {
                    return fail(
                        "apply",
                        format!("mobj {} is player-owned but not MT_PLAYER", i),
                    );
                }
            }
            Some(pi) => {
                return fail(
                    "apply",
                    format!("mobj {} references unsupported player {}", i, pi),
                );
            }
        }
    }

    let mut sector_owner = vec![false; level.sectors.len()];
    let mut claim_owner = |sec: usize, ctx: &'static str| -> SaveResult<()> {
        let Some(flag) = sector_owner.get_mut(sec) else {
            return fail(ctx, format!("sector {} out of range", sec));
        };
        if *flag {
            return fail(ctx, format!("duplicate plane-special owner for sector {}", sec));
        }
        *flag = true;
        Ok(())
    };
    for rec in &save.specials {
        match rec {
            VanillaSpecialRecord::Ceiling(c) => {
                claim_owner(c.sector, "apply.ceiling")?;
            }
            VanillaSpecialRecord::Door(d) => {
                claim_owner(d.sector, "apply.door")?;
            }
            VanillaSpecialRecord::Floor(f) => {
                if f.texture == [0u8; 8]
                    && matches!(f.floor_type, FloorType::LowerAndChange | FloorType::DonutRaise)
                {
                    return fail(
                        "apply.floor",
                        "empty texture for texture-changing floor special",
                    );
                }
                claim_owner(f.sector, "apply.floor")?;
            }
            VanillaSpecialRecord::Plat(p) => {
                claim_owner(p.sector, "apply.plat")?;
            }
            VanillaSpecialRecord::Light(l) => match l {
                LightThinker::FireFlicker { .. } => {
                    return fail("apply.light", "FireFlicker cannot appear in Vanilla core");
                }
                LightThinker::LightFlash { sector, .. }
                | LightThinker::StrobeFlash { sector, .. }
                | LightThinker::Glow { sector, .. } => {
                    if *sector >= level.sectors.len() {
                        return fail("apply.light", format!("sector {} out of range", sector));
                    }
                }
            },
        }
    }
    drop(claim_owner);

    // --- Mutation phase below must not fail. ---
    clear_level_for_load(level, &save.header, rng);

    // World overlay first (thinker load then sees restored sector heights/flats).
    for (i, rec) in save.world.sectors.iter().enumerate() {
        let sec = &mut level.sectors[i];
        sec.floor_height = rec.floor_height;
        sec.ceiling_height = rec.ceiling_height;
        sec.floor_pic = rec.floor_pic;
        sec.ceiling_pic = rec.ceiling_pic;
        sec.ceiling_is_sky = crate::level::is_sky_flat(&rec.ceiling_pic);
        sec.light_level = rec.light_level;
        sec.special = rec.special;
        sec.tag = rec.tag;
    }
    for (i, rec) in save.world.lines.iter().enumerate() {
        {
            let line = &mut level.lines[i];
            line.flags = rec.flags;
            line.special = rec.special;
            line.tag = rec.tag;
            line.valid_count = 0;
        }
        for j in 0..2 {
            let (Some(side_idx), Some(srec)) = (side_map[i][j], rec.sides[j]) else {
                continue;
            };
            {
                let side = &mut level.sides[side_idx];
                side.texture_offset = srec.texture_offset;
                side.row_offset = srec.row_offset;
                side.top_tex = srec.top_tex;
                side.bottom_tex = srec.bottom_tex;
                side.mid_tex = srec.mid_tex;
            }
            let line = &mut level.lines[i];
            if j == 0 {
                line.front_top_tex = srec.top_tex;
                line.front_mid_tex = srec.mid_tex;
                line.front_bot_tex = srec.bottom_tex;
            } else {
                line.back_top_tex = srec.top_tex;
                line.back_mid_tex = srec.mid_tex;
                line.back_bot_tex = srec.bottom_tex;
            }
        }
    }

    // Build canonical player body from player record + canonical player mobj.
    let prec = &save.player;
    let pmo = &save.mobjs[canonical_idx];
    let pss = level.point_in_subsector(pmo.x, pmo.y);
    let psec = level.subsectors.get(pss).map(|s| s.sector).unwrap_or(0);
    let p_floorz = level.sectors[psec].floor_height;
    let p_ceilingz = level.sectors[psec].ceiling_height;
    let mut new_body = PlayerBody::spawn_with_tables(&level.tables, pmo.x, pmo.y, p_floorz, p_ceilingz, pmo.angle);
    new_body.x = pmo.x;
    new_body.y = pmo.y;
    new_body.z = pmo.z;
    new_body.angle = pmo.angle;
    new_body.momx = pmo.momx;
    new_body.momy = pmo.momy;
    new_body.momz = pmo.momz;
    new_body.floorz = p_floorz;
    new_body.ceilingz = p_ceilingz;
    new_body.radius = pmo.radius;
    new_body.height = pmo.height;
    new_body.reactiontime = pmo.reactiontime;
    new_body.viewheight = prec.viewheight;
    new_body.deltaviewheight = prec.delta_view_height;
    new_body.bob = prec.bob;
    new_body.usedown = prec.usedown;
    new_body.attackdown = prec.attackdown;
    new_body.cards = prec.cards;
    new_body.invulnerability_tics = prec.powers[0];
    new_body.strength_tics = prec.powers[1];
    new_body.invisibility_tics = prec.powers[2];
    new_body.ironfeet_tics = prec.powers[3];
    new_body.allmap_tics = prec.powers[4];
    new_body.infrared_tics = prec.powers[5];
    new_body.damagecount = prec.damage_count;
    new_body.bonuscount = prec.bonus_count;
    new_body.health = prec.health;
    // Canonical `player->mo->health` comes from the saved player mobj record,
    // separate from `player_t.health` (`prec.health`).
    new_body.mobj_health = pmo.health;
    new_body.mobj_shootable = (pmo.flags & crate::things::MF_SHOOTABLE) != 0;
    new_body.armorpoints = prec.armorpoints;
    new_body.armortype = prec.armortype;
    new_body.player_state = prec.player_state;
    new_body.extralight = prec.extralight;
    new_body.cheats = prec.cheats;
    new_body.fixedcolormap = prec.fixedcolormap;
    new_body.colormap = prec.colormap;
    new_body.cmd = prec.cmd;
    new_body.viewz = prec.viewz;
    new_body.attacker_pos = None;
    new_body.attacker = None;
    new_body.just_attacked = false;
    new_body.message = None;
    new_body.pain_sound_tics = 0;
    new_body.death_sound_tics = 0;
    new_body.pending_death_sfx = None;
    new_body.item_count = prec.item_count;
    new_body.secret_count = prec.secret_count;
    new_body.kill_count = prec.kill_count;
    new_body.player_index = 0;
    new_body.frags = prec.frags;
    new_body.thing_idx = None;
    let mut weapons = WeaponState::new_game_with_tables(&level.tables);
    weapons.ready_weapon = prec.ready_weapon;
    weapons.pending_weapon = prec.pending_weapon;
    weapons.owned = prec.weapon_owned;
    weapons.ammo = prec.ammo;
    weapons.max_ammo = prec.max_ammo;
    weapons.backpack = prec.backpack;
    weapons.refire = prec.refire;
    weapons.ps_state = prec.ps_state;
    weapons.ps_tics = prec.ps_tics;
    weapons.ps_sx = prec.ps_sx;
    weapons.ps_sy = prec.ps_sy;
    weapons.flash_state = prec.flash_state;
    weapons.flash_tics = prec.flash_tics;
    weapons.flash_sx = prec.flash_sx;
    weapons.flash_sy = prec.flash_sy;
    new_body.weapons = weapons;

    // Vanilla saves contain `MT_TELEPORTMAN` map things as ordinary mobjs.
    // Vudu tracks those destinations separately in `Level::teleport_dests`;
    // rebuild the list in file order (preserving first-match semantics) and do
    // not create duplicate inert mobj thinkers for them.
    level.teleport_dests.clear();

    // Rebuild mobjs in file order; head insertion reproduces LIFO links.
    for (i, rec) in save.mobjs.iter().enumerate() {
        if i == canonical_idx {
            level.player_link(&new_body);
            level.thinker_order.push(ThinkerRef::Player(0));
            continue;
        }
        if rec.mobj_type == MobjType::MT_TELEPORTMAN {
            let ss = level.point_in_subsector(rec.x, rec.y);
            let sec_idx = level.subsectors.get(ss).map(|s| s.sector).unwrap_or(0);
            level.teleport_dests.push(TeleportDest {
                x: rec.x,
                y: rec.y,
                angle: rec.angle,
                sector: sec_idx,
            });
            continue;
        }
        let info = level.tables.mobjinfo[rec.mobj_type as usize];
        let doomednum = if rec.spawnpoint.kind > 0 {
            rec.spawnpoint.kind
        } else {
            info.doomednum as i16
        };
        let is_voodoo = rec.player == Some(0) && rec.mobj_type == MobjType::MT_PLAYER;
        let idx = level.things.len();
        level.things.push(Mobj {
            doomednum,
            mobj_type: rec.mobj_type,
            state: rec.state,
            sprite: rec.sprite,
            frame: rec.frame,
            tics: rec.tics,
            x: rec.x,
            y: rec.y,
            z: rec.z,
            angle: rec.angle,
            momx: rec.momx,
            momy: rec.momy,
            momz: rec.momz,
            floorz: Fixed::ZERO,
            ceilingz: Fixed::ZERO,
            subsector: 0,
            radius: rec.radius,
            height: rec.height,
            flags: rec.flags,
            health: rec.health,
            friction: crate::boom::ORIG_FRICTION,
            movefactor: crate::boom::ORIG_FRICTION_FACTOR,
            movedir: rec.movedir,
            movecount: rec.movecount,
            reactiontime: rec.reactiontime,
            threshold: rec.threshold,
            lastlook: rec.lastlook,
            target: None,
            lastenemy: None,
            tracer: None,
            bprev: None,
            bnext: None,
            sprev: None,
            snext: None,
            is_voodoo_doll: is_voodoo,
            spawnpoint: rec.spawnpoint,
            anim_frame: 0,
            anim_tics: {
                let spawn_tics = level.tables.states[info.spawnstate as usize].tics;
                if spawn_tics > 0 && rec.tics > 0 {
                    rec.tics.min(i16::MAX as i32) as i16
                } else {
                    -1
                }
            },
            exploding: false,
            active: true,
        });
        level.set_thing_position(idx);
        let ss = level.things[idx].subsector;
        let sec_idx = level.subsectors.get(ss).map(|s| s.sector).unwrap_or(0);
        level.things[idx].floorz = level.sectors[sec_idx].floor_height;
        level.things[idx].ceilingz = level.sectors[sec_idx].ceiling_height;
        level.thinker_order.push(ThinkerRef::Mobj(idx));
    }

    // Rebuild specials after all mobjs (Vanilla split-order semantics).
    for rec in &save.specials {
        match *rec {
            VanillaSpecialRecord::Ceiling(mut c) => {
                c.active = true;
                level.sectors[c.sector].has_special_data = true;
                let idx = level.ceilings.len();
                level.ceilings.push(c);
                level.thinker_order.push(ThinkerRef::Ceiling(idx));
            }
            VanillaSpecialRecord::Door(mut d) => {
                d.active = true;
                level.sectors[d.sector].has_special_data = true;
                let idx = level.doors.len();
                level.doors.push(d);
                level.thinker_order.push(ThinkerRef::Door(idx));
            }
            VanillaSpecialRecord::Floor(mut f) => {
                f.active = true;
                level.sectors[f.sector].has_special_data = true;
                let idx = level.floors.len();
                level.floors.push(f);
                level.thinker_order.push(ThinkerRef::Floor(idx));
            }
            VanillaSpecialRecord::Plat(mut p) => {
                p.active = true;
                level.sectors[p.sector].has_special_data = true;
                let idx = level.plats.len();
                level.plats.push(p);
                level.thinker_order.push(ThinkerRef::Plat(idx));
            }
            VanillaSpecialRecord::Light(l) => {
                let idx = level.lights.len();
                level.lights.push(l);
                level.thinker_order.push(ThinkerRef::Light(idx));
            }
        }
    }

    level.killcount = new_body.kill_count;
    *body = new_body;
    Ok(())
}

/// Convenience: decode + apply to a fresh staging level/body.
pub fn load_vanilla_into_staging(
    data: &[u8],
    wad: &VanillaWadTables,
    level: &mut Level,
    body: &mut PlayerBody,
    rng: &mut DoomRng,
) -> SaveResult<VanillaHeader> {
    let parsed = decode_vanilla_core(data, wad, level)?;
    let header = parsed.header.clone();
    apply_vanilla_staging(level, body, rng, &parsed)?;
    Ok(header)
}

// ---------------------------------------------------------------------------
// Phase 3: native Vudu extension (lossless state)
// ---------------------------------------------------------------------------

pub const NATIVE_MAGIC: [u8; 8] = *b"VUDUSAVE";
pub const NATIVE_VERSION: u16 = 2;
/// Legacy native extension version (no DeH identity in `SESS`). Accepted on
/// decode; the absent DeH identity is interpreted as vanilla (`false`, `0`).
pub const NATIVE_VERSION_V1: u16 = 1;
/// Boom (cl9) native extension version: the 9 Vanilla sections plus a `BOOM`
/// section carrying Boom-only state. Only valid on a `BOOM_BASE` level.
pub const NATIVE_VERSION_BOOM: u16 = 3;
pub const NATIVE_HEADER_SIZE: usize = 20;
pub const NATIVE_FLAGS_NONE: u16 = 0;

pub const NATIVE_TAG_SESSION: [u8; 4] = *b"SESS";
pub const NATIVE_TAG_WORLD: [u8; 4] = *b"WRLD";
pub const NATIVE_TAG_PLAYER: [u8; 4] = *b"PLYR";
pub const NATIVE_TAG_THINKERS: [u8; 4] = *b"THNK";
pub const NATIVE_TAG_MOBJS: [u8; 4] = *b"MOBJ";
pub const NATIVE_TAG_SPECIALS: [u8; 4] = *b"SPEC";
pub const NATIVE_TAG_BUTTONS: [u8; 4] = *b"BTTN";
pub const NATIVE_TAG_QUEUES: [u8; 4] = *b"QUEU";
pub const NATIVE_TAG_HYBRIDS: [u8; 4] = *b"HYBR";
pub const NATIVE_TAG_BOOM: [u8; 4] = *b"BOOM";

const NATIVE_SECTION_COUNT: usize = 9;
const NATIVE_BOOM_SECTION_COUNT: usize = 10;

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = 0u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (0xedb8_8320u32 & mask);
        }
    }
    !crc
}

fn read_bool_u8(r: &mut Reader<'_>, context: &'static str) -> SaveResult<bool> {
    match r.read_u8(context)? {
        0 => Ok(false),
        1 => Ok(true),
        other => fail(context, format!("boolean byte {} is not 0 or 1", other)),
    }
}

fn write_bool(w: &mut Writer, v: bool) -> SaveResult<()> {
    w.write_u8(if v { 1 } else { 0 })
}

fn read_u32_count(
    r: &mut Reader<'_>,
    min_record_bytes: usize,
    context: &'static str,
) -> SaveResult<usize> {
    let raw = r.read_u32(context)?;
    let count = raw as usize;
    if count > MAX_RECORDS {
        return fail(context, format!("record count {} exceeds cap", count));
    }
    if min_record_bytes > 0 {
        let need = count
            .checked_mul(min_record_bytes)
            .ok_or_else(|| SaveError::new(context, "record count size overflow"))?;
        if need > r.remaining() {
            return fail(
                context,
                format!(
                    "record count {} needs at least {} bytes, only {} remain",
                    count,
                    need,
                    r.remaining()
                ),
            );
        }
    }
    Ok(count)
}

fn checked_usize_to_u32(v: usize, context: &'static str) -> SaveResult<u32> {
    u32::try_from(v).map_err(|_| SaveError::new(context, format!("value {} exceeds u32", v)))
}

fn checked_usize_to_u16(v: usize, context: &'static str) -> SaveResult<u16> {
    u16::try_from(v).map_err(|_| SaveError::new(context, format!("value {} exceeds u16", v)))
}

// Native save message wire IDs are the stable `MessageKey` discriminants in
// `player.rs`; they intentionally do not depend on DeH/BEX string patches.
fn message_to_wire(msg: Option<MessageKey>) -> SaveResult<u16> {
    Ok(match msg {
        None => u16::MAX,
        Some(key) => key.wire_id(),
    })
}

fn message_from_wire(id: u16) -> SaveResult<Option<MessageKey>> {
    if id == u16::MAX {
        return Ok(None);
    }
    MessageKey::from_wire(id)
        .map(Some)
        .ok_or_else(|| SaveError::new("player.message", format!("unknown message id {}", id)))
}

fn sfx_to_wire(s: SfxId) -> u16 {
    match s {
        SfxId::None => 0, SfxId::Pistol => 1, SfxId::Shotgn => 2, SfxId::Sgcock => 3,
        SfxId::Dshtgn => 4, SfxId::Dbopn => 5, SfxId::Dbcls => 6, SfxId::Dbload => 7,
        SfxId::Plasma => 8, SfxId::Bfg => 9, SfxId::Sawup => 10, SfxId::Sawidl => 11,
        SfxId::Sawful => 12, SfxId::Sawhit => 13, SfxId::Rlaunc => 14, SfxId::Rxplod => 15,
        SfxId::Firsht => 16, SfxId::Firxpl => 17, SfxId::Pstart => 18, SfxId::Pstop => 19,
        SfxId::Doropn => 20, SfxId::Dorcls => 21, SfxId::Stnmov => 22, SfxId::Swtchn => 23,
        SfxId::Swtchx => 24, SfxId::Plpain => 25, SfxId::Dmpain => 26, SfxId::Popain => 27,
        SfxId::Vipain => 28, SfxId::Mnpain => 29, SfxId::Pepain => 30, SfxId::Slop => 31,
        SfxId::Itemup => 32, SfxId::Wpnup => 33, SfxId::Oof => 34, SfxId::Telept => 35,
        SfxId::Posit1 => 36, SfxId::Posit2 => 37, SfxId::Posit3 => 38, SfxId::Bgsit1 => 39,
        SfxId::Bgsit2 => 40, SfxId::Sgtsit => 41, SfxId::Cacsit => 42, SfxId::Brssit => 43,
        SfxId::Cybsit => 44, SfxId::Spisit => 45, SfxId::Bspsit => 46, SfxId::Kntsit => 47,
        SfxId::Vilsit => 48, SfxId::Mansit => 49, SfxId::Pesit => 50, SfxId::Sklatk => 51,
        SfxId::Sgtatk => 52, SfxId::Skepch => 53, SfxId::Vilatk => 54, SfxId::Claw => 55,
        SfxId::Skeswg => 56, SfxId::Pldeth => 57, SfxId::Pdiehi => 58, SfxId::Podth1 => 59,
        SfxId::Podth2 => 60, SfxId::Podth3 => 61, SfxId::Bgdth1 => 62, SfxId::Bgdth2 => 63,
        SfxId::Sgtdth => 64, SfxId::Cacdth => 65, SfxId::Skldth => 66, SfxId::Brsdth => 67,
        SfxId::Cybdth => 68, SfxId::Spidth => 69, SfxId::Bspdth => 70, SfxId::Vildth => 71,
        SfxId::Kntdth => 72, SfxId::Pedth => 73, SfxId::Skedth => 74, SfxId::Posact => 75,
        SfxId::Bgact => 76, SfxId::Dmact => 77, SfxId::Bspact => 78, SfxId::Bspwlk => 79,
        SfxId::Vilact => 80, SfxId::Noway => 81, SfxId::Barexp => 82, SfxId::Punch => 83,
        SfxId::Hoof => 84, SfxId::Metal => 85, SfxId::Chgun => 86, SfxId::Tink => 87,
        SfxId::Bdopn => 88, SfxId::Bdcls => 89, SfxId::Itmbk => 90, SfxId::Flame => 91,
        SfxId::Flamst => 92, SfxId::Getpow => 93, SfxId::Bospit => 94, SfxId::Boscub => 95,
        SfxId::Bossit => 96, SfxId::Bospn => 97, SfxId::Bosdth => 98, SfxId::Manatk => 99,
        SfxId::Mandth => 100, SfxId::Sssit => 101, SfxId::Ssdth => 102, SfxId::Keenpn => 103,
        SfxId::Keendt => 104, SfxId::Skeact => 105, SfxId::Skesit => 106, SfxId::Skeatk => 107,
        SfxId::Radio => 108,
    }
}

fn sfx_from_wire(v: u16) -> SaveResult<SfxId> {
    Ok(match v {
        0 => SfxId::None, 1 => SfxId::Pistol, 2 => SfxId::Shotgn, 3 => SfxId::Sgcock,
        4 => SfxId::Dshtgn, 5 => SfxId::Dbopn, 6 => SfxId::Dbcls, 7 => SfxId::Dbload,
        8 => SfxId::Plasma, 9 => SfxId::Bfg, 10 => SfxId::Sawup, 11 => SfxId::Sawidl,
        12 => SfxId::Sawful, 13 => SfxId::Sawhit, 14 => SfxId::Rlaunc, 15 => SfxId::Rxplod,
        16 => SfxId::Firsht, 17 => SfxId::Firxpl, 18 => SfxId::Pstart, 19 => SfxId::Pstop,
        20 => SfxId::Doropn, 21 => SfxId::Dorcls, 22 => SfxId::Stnmov, 23 => SfxId::Swtchn,
        24 => SfxId::Swtchx, 25 => SfxId::Plpain, 26 => SfxId::Dmpain, 27 => SfxId::Popain,
        28 => SfxId::Vipain, 29 => SfxId::Mnpain, 30 => SfxId::Pepain, 31 => SfxId::Slop,
        32 => SfxId::Itemup, 33 => SfxId::Wpnup, 34 => SfxId::Oof, 35 => SfxId::Telept,
        36 => SfxId::Posit1, 37 => SfxId::Posit2, 38 => SfxId::Posit3, 39 => SfxId::Bgsit1,
        40 => SfxId::Bgsit2, 41 => SfxId::Sgtsit, 42 => SfxId::Cacsit, 43 => SfxId::Brssit,
        44 => SfxId::Cybsit, 45 => SfxId::Spisit, 46 => SfxId::Bspsit, 47 => SfxId::Kntsit,
        48 => SfxId::Vilsit, 49 => SfxId::Mansit, 50 => SfxId::Pesit, 51 => SfxId::Sklatk,
        52 => SfxId::Sgtatk, 53 => SfxId::Skepch, 54 => SfxId::Vilatk, 55 => SfxId::Claw,
        56 => SfxId::Skeswg, 57 => SfxId::Pldeth, 58 => SfxId::Pdiehi, 59 => SfxId::Podth1,
        60 => SfxId::Podth2, 61 => SfxId::Podth3, 62 => SfxId::Bgdth1, 63 => SfxId::Bgdth2,
        64 => SfxId::Sgtdth, 65 => SfxId::Cacdth, 66 => SfxId::Skldth, 67 => SfxId::Brsdth,
        68 => SfxId::Cybdth, 69 => SfxId::Spidth, 70 => SfxId::Bspdth, 71 => SfxId::Vildth,
        72 => SfxId::Kntdth, 73 => SfxId::Pedth, 74 => SfxId::Skedth, 75 => SfxId::Posact,
        76 => SfxId::Bgact, 77 => SfxId::Dmact, 78 => SfxId::Bspact, 79 => SfxId::Bspwlk,
        80 => SfxId::Vilact, 81 => SfxId::Noway, 82 => SfxId::Barexp, 83 => SfxId::Punch,
        84 => SfxId::Hoof, 85 => SfxId::Metal, 86 => SfxId::Chgun, 87 => SfxId::Tink,
        88 => SfxId::Bdopn, 89 => SfxId::Bdcls, 90 => SfxId::Itmbk, 91 => SfxId::Flame,
        92 => SfxId::Flamst, 93 => SfxId::Getpow, 94 => SfxId::Bospit, 95 => SfxId::Boscub,
        96 => SfxId::Bossit, 97 => SfxId::Bospn, 98 => SfxId::Bosdth, 99 => SfxId::Manatk,
        100 => SfxId::Mandth, 101 => SfxId::Sssit, 102 => SfxId::Ssdth, 103 => SfxId::Keenpn,
        104 => SfxId::Keendt, 105 => SfxId::Skeact, 106 => SfxId::Skesit, 107 => SfxId::Skeatk,
        108 => SfxId::Radio,
        _ => return fail("sfx", format!("unknown sfx wire id {}", v)),
    })
}

fn psprite_native_encode(state: StateNum, ready_weapon: usize) -> SaveResult<(u8, i32, u32)> {
    if let Some(ps) = psprite_state_from_wire(state as u32, ready_weapon) {
        return psprite_native_encode_enum(ps, ready_weapon);
    }
    let idx = state_to_index(state);
    Ok((0xfe, idx as i32, 0xffff_ffff))
}

fn psprite_native_encode_enum(state: PspriteState, ready_weapon: usize) -> SaveResult<(u8, i32, u32)> {
    let tag = match state {
        PspriteState::None => 0,
        PspriteState::Ready => 1,
        PspriteState::Down => 2,
        PspriteState::Up => 3,
        PspriteState::SawReadyB => 4,
        PspriteState::Punch1 => 5,
        PspriteState::Punch2 => 6,
        PspriteState::Punch3 => 7,
        PspriteState::Punch4 => 8,
        PspriteState::Punch5 => 9,
        PspriteState::Pistol1 => 10,
        PspriteState::Pistol2 => 11,
        PspriteState::Pistol3 => 12,
        PspriteState::Pistol4 => 13,
        PspriteState::Sgun1 => 14,
        PspriteState::Sgun2 => 15,
        PspriteState::Sgun3 => 16,
        PspriteState::Sgun4 => 17,
        PspriteState::Sgun5 => 18,
        PspriteState::Sgun6 => 19,
        PspriteState::Sgun7 => 20,
        PspriteState::Sgun8 => 21,
        PspriteState::Sgun9 => 22,
        PspriteState::DSgun1 => 23,
        PspriteState::DSgun2 => 24,
        PspriteState::DSgun3 => 25,
        PspriteState::DSgun4 => 26,
        PspriteState::DSgun5 => 27,
        PspriteState::DSgun6 => 28,
        PspriteState::DSgun7 => 29,
        PspriteState::DSgun8 => 30,
        PspriteState::DSgun9 => 31,
        PspriteState::DSgun10 => 32,
        PspriteState::Chain1 => 33,
        PspriteState::Chain2 => 34,
        PspriteState::Chain3 => 35,
        PspriteState::Saw1 => 36,
        PspriteState::Saw2 => 37,
        PspriteState::Saw3 => 38,
        PspriteState::Missile1 => 39,
        PspriteState::Missile2 => 40,
        PspriteState::Missile3 => 41,
        PspriteState::Plasma1 => 42,
        PspriteState::Plasma2 => 43,
        PspriteState::Bfg1 => 44,
        PspriteState::Bfg2 => 45,
        PspriteState::Bfg3 => 46,
        PspriteState::Bfg4 => 47,
        PspriteState::GenericAtk(v) => {
            let canonical = 0xffff_ffffu32;
            return Ok((0xfe, v, canonical));
        }
    };
    let canonical = psprite_wire_index(state, ready_weapon).ok_or_else(|| {
        SaveError::new(
            "player.psprite.state",
            format!("psprite state {:?} has no canonical Vanilla index", state),
        )
    })?;
    Ok((tag, 0, canonical))
}

fn psprite_native_decode(
    tag: u8,
    payload: i32,
    canonical: u32,
    ready_weapon: usize,
    context: &'static str,
) -> SaveResult<StateNum> {
    if tag == 0xfe {
        if canonical != 0xffff_ffffu32 {
            return fail(context, "raw psprite must carry canonical sentinel 0xffffffff");
        }
        if payload < 0 {
            return fail(context, format!("negative raw psprite state index {}", payload));
        }
        return state_from_index(payload as u32)
            .ok_or_else(|| SaveError::new(context, format!("raw psprite state index {} out of range", payload)));
    }
    let state = psprite_native_decode_enum(tag, payload, canonical, ready_weapon, context)?;
    let wire = psprite_wire_index(state, ready_weapon)
        .ok_or_else(|| SaveError::new(context, format!("psprite state {:?} is not canonical", state)))?;
    state_from_index(wire).ok_or_else(|| SaveError::new(context, "canonical psprite index out of range".to_string()))
}

fn psprite_native_decode_enum(
    tag: u8,
    payload: i32,
    canonical: u32,
    ready_weapon: usize,
    context: &'static str,
) -> SaveResult<PspriteState> {
    if payload != 0 {
        return fail(context, format!("non-Generic psprite must have zero payload, got {}", payload));
    }
    let state = match tag {
        0 => PspriteState::None,
        1 => PspriteState::Ready,
        2 => PspriteState::Down,
        3 => PspriteState::Up,
        4 => PspriteState::SawReadyB,
        5 => PspriteState::Punch1,
        6 => PspriteState::Punch2,
        7 => PspriteState::Punch3,
        8 => PspriteState::Punch4,
        9 => PspriteState::Punch5,
        10 => PspriteState::Pistol1,
        11 => PspriteState::Pistol2,
        12 => PspriteState::Pistol3,
        13 => PspriteState::Pistol4,
        14 => PspriteState::Sgun1,
        15 => PspriteState::Sgun2,
        16 => PspriteState::Sgun3,
        17 => PspriteState::Sgun4,
        18 => PspriteState::Sgun5,
        19 => PspriteState::Sgun6,
        20 => PspriteState::Sgun7,
        21 => PspriteState::Sgun8,
        22 => PspriteState::Sgun9,
        23 => PspriteState::DSgun1,
        24 => PspriteState::DSgun2,
        25 => PspriteState::DSgun3,
        26 => PspriteState::DSgun4,
        27 => PspriteState::DSgun5,
        28 => PspriteState::DSgun6,
        29 => PspriteState::DSgun7,
        30 => PspriteState::DSgun8,
        31 => PspriteState::DSgun9,
        32 => PspriteState::DSgun10,
        33 => PspriteState::Chain1,
        34 => PspriteState::Chain2,
        35 => PspriteState::Chain3,
        36 => PspriteState::Saw1,
        37 => PspriteState::Saw2,
        38 => PspriteState::Saw3,
        39 => PspriteState::Missile1,
        40 => PspriteState::Missile2,
        41 => PspriteState::Missile3,
        42 => PspriteState::Plasma1,
        43 => PspriteState::Plasma2,
        44 => PspriteState::Bfg1,
        45 => PspriteState::Bfg2,
        46 => PspriteState::Bfg3,
        47 => PspriteState::Bfg4,
        _ => return fail(context, format!("unknown psprite tag {}", tag)),
    };
    let expected = psprite_wire_index(state, ready_weapon).ok_or_else(|| {
        SaveError::new(context, format!("psprite state {:?} is not canonical", state))
    })?;
    if canonical != expected {
        return fail(
            context,
            format!(
                "canonical psprite index {} does not match expected {} for {:?}",
                canonical, expected, state
            ),
        );
    }
    Ok(state)
}

fn flash_native_encode(state: StateNum) -> SaveResult<(u8, u32)> {
    if let Some(fs) = flash_state_from_wire(state as u32) {
        return flash_native_encode_enum(fs);
    }
    Ok((0xfe, state_to_index(state)))
}

fn flash_native_encode_enum(state: FlashState) -> SaveResult<(u8, u32)> {
    let tag = match state {
        FlashState::None => 0,
        FlashState::LightDone => 1,
        FlashState::PistolFlash => 2,
        FlashState::SgunFlash1 => 3,
        FlashState::SgunFlash2 => 4,
        FlashState::DSgunFlash1 => 5,
        FlashState::DSgunFlash2 => 6,
        FlashState::ChainFlash1 => 7,
        FlashState::ChainFlash2 => 8,
        FlashState::MissileFlash1 => 9,
        FlashState::MissileFlash2 => 10,
        FlashState::MissileFlash3 => 11,
        FlashState::MissileFlash4 => 12,
        FlashState::PlasmaFlash1 => 13,
        FlashState::PlasmaFlash2 => 14,
        FlashState::BfgFlash1 => 15,
        FlashState::BfgFlash2 => 16,
    };
    Ok((tag, flash_wire_index(state)))
}

fn flash_native_decode(tag: u8, canonical: u32, context: &'static str) -> SaveResult<StateNum> {
    if tag == 0xfe {
        return state_from_index(canonical)
            .ok_or_else(|| SaveError::new(context, format!("raw flash state index {} out of range", canonical)));
    }
    let state = flash_native_decode_enum(tag, canonical, context)?;
    let wire = flash_wire_index(state);
    state_from_index(wire).ok_or_else(|| SaveError::new(context, "canonical flash index out of range".to_string()))
}

fn flash_native_decode_enum(tag: u8, canonical: u32, context: &'static str) -> SaveResult<FlashState> {
    let state = match tag {
        0 => FlashState::None,
        1 => FlashState::LightDone,
        2 => FlashState::PistolFlash,
        3 => FlashState::SgunFlash1,
        4 => FlashState::SgunFlash2,
        5 => FlashState::DSgunFlash1,
        6 => FlashState::DSgunFlash2,
        7 => FlashState::ChainFlash1,
        8 => FlashState::ChainFlash2,
        9 => FlashState::MissileFlash1,
        10 => FlashState::MissileFlash2,
        11 => FlashState::MissileFlash3,
        12 => FlashState::MissileFlash4,
        13 => FlashState::PlasmaFlash1,
        14 => FlashState::PlasmaFlash2,
        15 => FlashState::BfgFlash1,
        16 => FlashState::BfgFlash2,
        _ => return fail(context, format!("unknown flash tag {}", tag)),
    };
    let expected = flash_wire_index(state);
    if canonical != expected {
        return fail(
            context,
            format!(
                "canonical flash index {} does not match expected {} for {:?}",
                canonical, expected, state
            ),
        );
    }
    Ok(state)
}

fn serialize_target_ref(w: &mut Writer, target: Option<TargetRef>) -> SaveResult<()> {
    match target {
        None => w.write_u8(0),
        Some(TargetRef::Player(pi)) => {
            w.write_u8(1)?;
            w.write_u32(checked_usize_to_u32(pi, "ref.player")?)
        }
        Some(TargetRef::Mobj(idx)) => {
            w.write_u8(2)?;
            w.write_u32(checked_usize_to_u32(idx, "ref.mobj")?)
        }
    }
}

fn read_target_ref(r: &mut Reader<'_>, context: &'static str) -> SaveResult<Option<TargetRef>> {
    let tag = r.read_u8(context)?;
    match tag {
        0 => Ok(None),
        1 => {
            let pi = r.read_u32(context)? as usize;
            if pi >= MAXPLAYERS {
                return fail(context, format!("player ref {} out of range", pi));
            }
            Ok(Some(TargetRef::Player(pi)))
        }
        2 => Ok(Some(TargetRef::Mobj(r.read_u32(context)? as usize))),
        other => fail(context, format!("unknown target-ref tag {}", other)),
    }
}

/// Link reference in blockmap chains. `PlayerBlock` is Vudu's `PLAYER_BLOCK_ID`.
fn serialize_block_link(w: &mut Writer, link: Option<usize>, context: &'static str) -> SaveResult<()> {
    match link {
        None => w.write_u8(0),
        Some(idx) if idx == PLAYER_BLOCK_ID => w.write_u8(1),
        Some(idx) => {
            w.write_u8(2)?;
            w.write_u32(checked_usize_to_u32(idx, context)?)
        }
    }
}

fn read_block_link(r: &mut Reader<'_>, context: &'static str) -> SaveResult<Option<usize>> {
    match r.read_u8(context)? {
        0 => Ok(None),
        1 => Ok(Some(PLAYER_BLOCK_ID)),
        2 => Ok(Some(r.read_u32(context)? as usize)),
        other => fail(context, format!("unknown block-link tag {}", other)),
    }
}

fn serialize_mobj_link(w: &mut Writer, link: Option<usize>, context: &'static str) -> SaveResult<()> {
    match link {
        None => w.write_u8(0),
        Some(idx) => {
            if idx == PLAYER_BLOCK_ID {
                return fail(context, "unexpected PLAYER_BLOCK_ID in sector link");
            }
            w.write_u8(1)?;
            w.write_u32(checked_usize_to_u32(idx, context)?)
        }
    }
}

fn read_mobj_link(r: &mut Reader<'_>, context: &'static str) -> SaveResult<Option<usize>> {
    match r.read_u8(context)? {
        0 => Ok(None),
        1 => Ok(Some(r.read_u32(context)? as usize)),
        other => fail(context, format!("unknown mobj-link tag {}", other)),
    }
}

fn serialize_opt_index_u32(w: &mut Writer, value: Option<usize>, context: &'static str) -> SaveResult<()> {
    match value {
        None => w.write_u32(0xffff_ffff),
        Some(idx) => {
            if idx == PLAYER_BLOCK_ID || idx > 0xffff_fffeusize {
                return fail(context, "index cannot be represented");
            }
            w.write_u32(checked_usize_to_u32(idx, context)?)
        }
    }
}

fn read_opt_index_u32(r: &mut Reader<'_>, context: &'static str) -> SaveResult<Option<usize>> {
    let raw = r.read_u32(context)?;
    if raw == 0xffff_ffff {
        Ok(None)
    } else {
        Ok(Some(raw as usize))
    }
}

fn serialize_name8(w: &mut Writer, name: &[u8; 8]) -> SaveResult<()> {
    w.write_bytes(name)
}

fn read_name8_ext(r: &mut Reader<'_>, context: &'static str) -> SaveResult<[u8; 8]> {
    r.read_name8(context)
}

fn serialize_spawnpoint(w: &mut Writer, sp: &MapThingSpawn) -> SaveResult<()> {
    w.write_i16(sp.x)?;
    w.write_i16(sp.y)?;
    w.write_i16(sp.angle)?;
    w.write_i16(sp.kind)?;
    w.write_i16(sp.options)
}

fn read_spawnpoint_ext(r: &mut Reader<'_>, context: &'static str) -> SaveResult<MapThingSpawn> {
    Ok(MapThingSpawn {
        x: r.read_i16(context)?,
        y: r.read_i16(context)?,
        angle: r.read_i16(context)?,
        kind: r.read_i16(context)?,
        options: r.read_i16(context)?,
    })
}

fn crush_native_to_wire(c: CrushMode) -> u8 {
    match c {
        CrushMode::None => 0,
        CrushMode::True => 1,
        CrushMode::Uninitialized => 2,
    }
}

fn crush_native_from_wire(v: u8, context: &'static str) -> SaveResult<CrushMode> {
    Ok(match v {
        0 => CrushMode::None,
        1 => CrushMode::True,
        2 => CrushMode::Uninitialized,
        _ => return fail(context, format!("unknown CrushMode value {}", v)),
    })
}

fn switch_where_to_wire(w: SwitchWhere) -> u8 {
    match w {
        SwitchWhere::Top => 0,
        SwitchWhere::Middle => 1,
        SwitchWhere::Bottom => 2,
    }
}

fn switch_where_from_wire(v: u8, context: &'static str) -> SaveResult<SwitchWhere> {
    Ok(match v {
        0 => SwitchWhere::Top,
        1 => SwitchWhere::Middle,
        2 => SwitchWhere::Bottom,
        _ => return fail(context, format!("unknown switch location {}", v)),
    })
}

fn missile_kind_to_wire(k: MissileKind) -> u8 {
    match k {
        MissileKind::Rocket => 0,
        MissileKind::Plasma => 1,
        MissileKind::Bfg => 2,
    }
}

fn missile_kind_from_wire(v: u8, context: &'static str) -> SaveResult<MissileKind> {
    Ok(match v {
        0 => MissileKind::Rocket,
        1 => MissileKind::Plasma,
        2 => MissileKind::Bfg,
        _ => return fail(context, format!("unknown missile kind {}", v)),
    })
}

fn light_tag_to_wire(l: LightThinker) -> u8 {
    match l {
        LightThinker::FireFlicker { .. } => 0,
        LightThinker::LightFlash { .. } => 1,
        LightThinker::StrobeFlash { .. } => 2,
        LightThinker::Glow { .. } => 3,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeSession {
    pub wad_num_lumps: u32,
    pub wad_fingerprint: u64,
    pub map_fingerprint: u64,
    pub skill: u8,
    pub episode: u8,
    pub map: u8,
    pub fastparm: bool,
    pub respawnmonsters: bool,
    pub is_commercial: bool,
    pub netgame: bool,
    pub deathmatch: u8,
    pub consoleplayer: u8,
    pub playeringame: [bool; MAXPLAYERS],
    pub didsecret: bool,
    pub compat_bits: u32,
    pub level_time: i32,
    pub game_time: i32,
    pub rnd_index: u8,
    pub prnd_index: u8,
    pub total_secrets: u32,
    pub totalkills: u32,
    pub totalitems: u32,
    pub totalsecret: u32,
    pub killcount: u32,
    pub mirror_mobj: [Option<usize>; MAXPLAYERS],
    pub has_pbody: [bool; MAXPLAYERS],
    pub deh_active: bool,
    pub deh_fingerprint: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeSector {
    pub floor_height: Fixed,
    pub ceiling_height: Fixed,
    pub light_level: i16,
    pub special: i16,
    pub tag: i16,
    pub floor_pic: [u8; 8],
    pub ceiling_pic: [u8; 8],
    pub ceiling_is_sky: bool,
    pub has_special_data: bool,
    pub soundtraversed: i32,
    pub soundtarget: Option<TargetRef>,
    pub thinglist: Option<usize>,
    // Boom extras (BOOM section only; defaults on Vanilla v1/v2 saves).
    pub oldspecial: i16,
    pub stairlock: i32,
    pub prev_sec: i32,
    pub next_sec: i32,
    pub heightsec: Option<usize>,
    pub floor_xoffs: Fixed,
    pub floor_yoffs: Fixed,
    pub ceiling_xoffs: Fixed,
    pub ceiling_yoffs: Fixed,
    pub floorlightsec: Option<usize>,
    pub ceilinglightsec: Option<usize>,
    pub bottommap: i32,
    pub midmap: i32,
    pub topmap: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeSide {
    pub texture_offset: Fixed,
    pub row_offset: Fixed,
    pub top_tex: [u8; 8],
    pub bottom_tex: [u8; 8],
    pub mid_tex: [u8; 8],
    pub special: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeLine {
    pub flags: u16,
    pub special: i16,
    pub tag: i16,
    pub front_top_tex: [u8; 8],
    pub front_mid_tex: [u8; 8],
    pub front_bot_tex: [u8; 8],
    pub back_top_tex: [u8; 8],
    pub back_mid_tex: [u8; 8],
    pub back_bot_tex: [u8; 8],
    pub tranlump: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeBoom {
    pub state: BoomState,
    pub onground: bool,
    pub frag_limit: Option<i32>,
    pub elevators: Vec<ElevatorThinker>,
    pub friction_thinkers: Vec<FrictionThinker>,
    pub scrollers: Vec<ScrollThinker>,
    pub pushers: Vec<PusherThinker>,
    pub touch: BoomTouching,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeExtension {
    pub session: NativeSession,
    pub sectors: Vec<NativeSector>,
    pub sides: Vec<NativeSide>,
    pub lines: Vec<NativeLine>,
    pub player: PlayerBody,
    pub thinker_order: Vec<ThinkerRef>,
    pub mobjs: Vec<Mobj>,
    pub blocklinks: Vec<Option<usize>>,
    pub player_bprev: Option<usize>,
    pub player_bnext: Option<usize>,
    pub player_bidx: Option<usize>,
    pub doors: Vec<DoorThinker>,
    pub floors: Vec<FloorThinker>,
    pub plats: Vec<PlatThinker>,
    pub ceilings: Vec<CeilingThinker>,
    pub lights: Vec<LightThinker>,
    pub buttons: Vec<Button>,
    pub brain_targets: Vec<usize>,
    pub brain_target_on: usize,
    pub brain_easy: bool,
    pub bodyque: [Option<usize>; BODYQUESIZE],
    pub bodyqueslot: usize,
    pub itemrespawnque: [Option<ItemRespawnEntry>; ITEMQUESIZE],
    pub iquehead: usize,
    pub iquetail: usize,
    pub level_timer_tics: Option<i32>,
    pub next_synthetic_origin_id: u32,
    pub missiles: Vec<Missile>,
    pub puffs: Vec<Puff>,
    pub teleport_fogs: Vec<TeleportFog>,
    pub boom: Option<NativeBoom>,
}

#[derive(Debug, Clone)]
pub struct NativeSave {
    pub header: VanillaHeader,
    pub core: VanillaSave,
    pub extension: Option<NativeExtension>,
}

impl NativeSave {
    pub fn didsecret(&self) -> bool {
        match &self.extension {
            Some(ext) => ext.session.didsecret,
            None => self.core.player.didsecret,
        }
    }

    pub fn has_extension(&self) -> bool {
        self.extension.is_some()
    }
}

#[derive(Debug, Clone)]
pub struct NativeLoadInfo {
    pub header: VanillaHeader,
    pub didsecret: bool,
    pub has_extension: bool,
}

fn hash_option_index(h: &mut u64, v: Option<usize>) {
    match v {
        None => hash_u32(h, 0xffff_ffff),
        Some(i) => hash_u64(h, i as u64),
    }
}

fn hash_spawnpoint(h: &mut u64, sp: &MapThingSpawn) {
    hash_i32(h, sp.x as i32);
    hash_i32(h, sp.y as i32);
    hash_i32(h, sp.angle as i32);
    hash_i32(h, sp.kind as i32);
    hash_i32(h, sp.options as i32);
}

/// Hash an absent side as legacy `-1` so existing save fingerprints stay stable.
#[inline]
fn legacy_sidenum_hash(side: u16) -> i32 {
    if side == NO_INDEX {
        -1
    } else {
        side as i32
    }
}

/// Normalize widened 32-bit BSP children to the legacy 16-bit leaf encoding for
/// fingerprint compatibility with saves created before extended nodes.
#[inline]
fn legacy_node_child_hash(child: i32) -> i32 {
    if child == -1 {
        return 0xFFFF;
    }
    if (child & NF_SUBSECTOR) != 0 {
        let idx = child & !NF_SUBSECTOR;
        if idx <= 0x7FFF {
            return 0x8000 | idx;
        }
    }
    child
}

/// Deterministic identity of immutable base-map geometry only (excluding
/// map-derived mutable/map-thing lists such as `teleport_dests`/starts).
fn immutable_world_fingerprint(level: &Level) -> u64 {
    let mut h = FNV1A_64_OFFSET;
    hash_u32(&mut h, level.vertexes.len() as u32);
    for v in &level.vertexes {
        hash_i32(&mut h, v.x.0);
        hash_i32(&mut h, v.y.0);
    }
    hash_u32(&mut h, level.sectors.len() as u32);
    for sec in &level.sectors {
        hash_u32(&mut h, sec.lines.len() as u32);
        for &li in &sec.lines {
            hash_u64(&mut h, li as u64);
        }
        for &bb in &sec.blockbox {
            hash_i32(&mut h, bb);
        }
    }
    hash_u32(&mut h, level.sides.len() as u32);
    for side in &level.sides {
        hash_u64(&mut h, side.sector as u64);
    }
    hash_u32(&mut h, level.lines.len() as u32);
    for line in &level.lines {
        hash_i32(&mut h, line.v1.x.0);
        hash_i32(&mut h, line.v1.y.0);
        hash_i32(&mut h, line.v2.x.0);
        hash_i32(&mut h, line.v2.y.0);
        hash_i32(&mut h, line.dx.0);
        hash_i32(&mut h, line.dy.0);
        for &bb in &line.bbox {
            hash_i32(&mut h, bb.0);
        }
        hash_option_index(&mut h, line.front_sector);
        hash_option_index(&mut h, line.back_sector);
        hash_i32(&mut h, legacy_sidenum_hash(line.sidenum[0]));
        hash_i32(&mut h, legacy_sidenum_hash(line.sidenum[1]));
    }
    hash_u32(&mut h, level.segs.len() as u32);
    for seg in &level.segs {
        hash_u64(&mut h, seg.linedef as u64);
        hash_u64(&mut h, seg.front_sector as u64);
        hash_option_index(&mut h, seg.back_sector);
    }
    hash_u32(&mut h, level.subsectors.len() as u32);
    for ss in &level.subsectors {
        hash_u64(&mut h, ss.sector as u64);
        hash_u64(&mut h, ss.num_segs as u64);
        hash_u64(&mut h, ss.first_seg as u64);
    }
    hash_u32(&mut h, level.nodes.len() as u32);
    for node in &level.nodes {
        hash_i32(&mut h, node.x.0);
        hash_i32(&mut h, node.y.0);
        hash_i32(&mut h, node.dx.0);
        hash_i32(&mut h, node.dy.0);
        for side in 0..2 {
            for k in 0..4 {
                hash_i32(&mut h, node.bbox[side][k].0);
            }
            hash_i32(&mut h, legacy_node_child_hash(node.children[side]));
        }
    }
    hash_u32(&mut h, level.blockmap.orgx.0 as u32);
    hash_u32(&mut h, level.blockmap.orgy.0 as u32);
    hash_i32(&mut h, level.blockmap.width);
    hash_i32(&mut h, level.blockmap.height);
    hash_u32(&mut h, level.reject.len() as u32);
    hash_bytes(&mut h, &level.reject);
    h
}

/// Deterministic identity of immutable base-map geometry and map metadata.
/// Mutable runtime fields (heights, lights, line specials/textures, things) are excluded.
fn map_fingerprint(level: &Level) -> u64 {
    let mut h = immutable_world_fingerprint(level);
    hash_u32(&mut h, level.teleport_dests.len() as u32);
    for td in &level.teleport_dests {
        hash_i32(&mut h, td.x.0);
        hash_i32(&mut h, td.y.0);
        hash_u32(&mut h, td.angle);
        hash_u64(&mut h, td.sector as u64);
    }
    for start in &level.playerstarts {
        match start {
            None => hash_u32(&mut h, 0),
            Some(sp) => {
                hash_u32(&mut h, 1);
                hash_spawnpoint(&mut h, sp);
            }
        }
    }
    hash_u32(&mut h, level.deathmatchstarts.len() as u32);
    for sp in &level.deathmatchstarts {
        hash_spawnpoint(&mut h, sp);
    }
    h
}

fn base_derived_fingerprint(level: &Level) -> u64 {
    let mut h = immutable_world_fingerprint(level);
    hash_u32(&mut h, level.compat.bits());
    hash_i32(&mut h, level.texture0_height.0);
    let mut textures: Vec<(&[u8; 8], Fixed)> =
        level.texture_heights.iter().map(|(k, &v)| (k, v)).collect();
    textures.sort_by(|a, b| a.0.cmp(b.0));
    hash_u32(&mut h, textures.len() as u32);
    for (name, height) in textures {
        hash_bytes(&mut h, name);
        hash_i32(&mut h, height.0);
    }
    for start in &level.playerstarts {
        match start {
            None => hash_u32(&mut h, 0),
            Some(sp) => {
                hash_u32(&mut h, 1);
                hash_spawnpoint(&mut h, sp);
            }
        }
    }
    hash_u32(&mut h, level.deathmatchstarts.len() as u32);
    for sp in &level.deathmatchstarts {
        hash_spawnpoint(&mut h, sp);
    }
    h
}

fn build_native_extension(
    level: &Level,
    body: &PlayerBody,
    rng: &DoomRng,
    wad: &VanillaWadTables,
    didsecret: bool,
) -> SaveResult<NativeExtension> {
    validate_singleplayer(level, body)?;
    let boom_base = level.compat.contains(CompatFlags::BOOM_BASE);
    let mut sectors = Vec::with_capacity(level.sectors.len());
    for sec in &level.sectors {
        let (
            oldspecial,
            stairlock,
            prev_sec,
            next_sec,
            heightsec,
            floor_xoffs,
            floor_yoffs,
            ceiling_xoffs,
            ceiling_yoffs,
            floorlightsec,
            ceilinglightsec,
            bottommap,
            midmap,
            topmap,
        ) = if boom_base {
            (
                sec.oldspecial,
                sec.stairlock,
                sec.prev_sec,
                sec.next_sec,
                sec.heightsec,
                sec.floor_xoffs,
                sec.floor_yoffs,
                sec.ceiling_xoffs,
                sec.ceiling_yoffs,
                sec.floorlightsec,
                sec.ceilinglightsec,
                sec.bottommap,
                sec.midmap,
                sec.topmap,
            )
        } else {
            (
                0,
                0,
                -1,
                -1,
                None,
                Fixed::ZERO,
                Fixed::ZERO,
                Fixed::ZERO,
                Fixed::ZERO,
                None,
                None,
                0,
                0,
                0,
            )
        };
        sectors.push(NativeSector {
            floor_height: sec.floor_height,
            ceiling_height: sec.ceiling_height,
            light_level: sec.light_level,
            special: sec.special,
            tag: sec.tag,
            floor_pic: sec.floor_pic,
            ceiling_pic: sec.ceiling_pic,
            ceiling_is_sky: sec.ceiling_is_sky,
            has_special_data: sec.has_special_data,
            soundtraversed: sec.soundtraversed,
            soundtarget: sec.soundtarget,
            thinglist: sec.thinglist,
            oldspecial,
            stairlock,
            prev_sec,
            next_sec,
            heightsec,
            floor_xoffs,
            floor_yoffs,
            ceiling_xoffs,
            ceiling_yoffs,
            floorlightsec,
            ceilinglightsec,
            bottommap,
            midmap,
            topmap,
        });
    }
    let mut sides = Vec::with_capacity(level.sides.len());
    for side in &level.sides {
        sides.push(NativeSide {
            texture_offset: side.texture_offset,
            row_offset: side.row_offset,
            top_tex: side.top_tex,
            bottom_tex: side.bottom_tex,
            mid_tex: side.mid_tex,
            special: if boom_base { side.special } else { 0 },
        });
    }
    let mut lines = Vec::with_capacity(level.lines.len());
    for line in &level.lines {
        lines.push(NativeLine {
            flags: line.flags,
            special: line.special,
            tag: line.tag,
            front_top_tex: line.front_top_tex,
            front_mid_tex: line.front_mid_tex,
            front_bot_tex: line.front_bot_tex,
            back_top_tex: line.back_top_tex,
            back_mid_tex: line.back_mid_tex,
            back_bot_tex: line.back_bot_tex,
            tranlump: if boom_base { line.tranlump } else { -1 },
        });
    }
    let mut mirror_mobj = [None; MAXPLAYERS];
    let mut has_pbody = [false; MAXPLAYERS];
    for i in 0..MAXPLAYERS {
        mirror_mobj[i] = level.player_mobj[i];
        has_pbody[i] = level.pbodies[i].is_some();
    }
    let session = NativeSession {
        wad_num_lumps: wad.wad_num_lumps(),
        wad_fingerprint: wad.wad_fingerprint(),
        map_fingerprint: map_fingerprint(level),
        skill: level.skill,
        episode: level.episode,
        map: level.map,
        fastparm: level.fastparm,
        respawnmonsters: level.respawnmonsters,
        is_commercial: level.is_commercial,
        netgame: level.netgame,
        deathmatch: level.deathmatch,
        consoleplayer: level.consoleplayer as u8,
        playeringame: level.playeringame,
        didsecret,
        compat_bits: level.compat.bits(),
        level_time: level.level_time,
        game_time: level.game_time,
        rnd_index: rng.rnd_index(),
        prnd_index: rng.prnd_index(),
        total_secrets: level.total_secrets,
        totalkills: level.totalkills,
        totalitems: level.totalitems,
        totalsecret: level.totalsecret,
        killcount: level.killcount,
        mirror_mobj,
        has_pbody,
        deh_active: level.tables.deh_active,
        deh_fingerprint: level.tables.deh_fingerprint,
    };
    let boom = if boom_base {
        Some(NativeBoom {
            state: level.boom,
            onground: level.boom_onground,
            frag_limit: level.boom_level_frag_limit,
            elevators: level.elevators.clone(),
            friction_thinkers: level.friction_thinkers.clone(),
            scrollers: level.scrollers.clone(),
            pushers: level.pushers.clone(),
            touch: level.boom_touch.clone(),
        })
    } else {
        None
    };
    Ok(NativeExtension {
        session,
        sectors,
        sides,
        lines,
        player: *body,
        thinker_order: level.thinker_order.clone(),
        mobjs: level.things.clone(),
        blocklinks: level.blocklinks.clone(),
        player_bprev: level.player_bprev,
        player_bnext: level.player_bnext,
        player_bidx: level.player_bidx,
        doors: level.doors.clone(),
        floors: level.floors.clone(),
        plats: level.plats.clone(),
        ceilings: level.ceilings.clone(),
        lights: level.lights.clone(),
        buttons: level.buttons.clone(),
        brain_targets: level.brain_targets.clone(),
        brain_target_on: level.brain_target_on,
        brain_easy: level.brain_easy,
        bodyque: level.bodyque,
        bodyqueslot: level.bodyqueslot,
        itemrespawnque: level.itemrespawnque,
        iquehead: level.iquehead,
        iquetail: level.iquetail,
        level_timer_tics: level.level_timer_tics,
        next_synthetic_origin_id: level.next_synthetic_origin_id,
        missiles: level.missiles.clone(),
        puffs: level.puffs.clone(),
        teleport_fogs: level.teleport_fogs.clone(),
        boom,
    })
}

fn write_session_section(w: &mut Writer, s: &NativeSession) -> SaveResult<()> {
    w.write_u32(s.wad_num_lumps)?;
    w.write_u64(s.wad_fingerprint)?;
    w.write_u64(s.map_fingerprint)?;
    w.write_u8(s.skill)?;
    w.write_u8(s.episode)?;
    w.write_u8(s.map)?;
    write_bool(w, s.fastparm)?;
    write_bool(w, s.respawnmonsters)?;
    write_bool(w, s.is_commercial)?;
    write_bool(w, s.netgame)?;
    w.write_u8(s.deathmatch)?;
    w.write_u8(s.consoleplayer)?;
    for &p in &s.playeringame {
        write_bool(w, p)?;
    }
    write_bool(w, s.didsecret)?;
    w.write_u32(s.compat_bits)?;
    w.write_i32(s.level_time)?;
    w.write_i32(s.game_time)?;
    w.write_u8(s.rnd_index)?;
    w.write_u8(s.prnd_index)?;
    w.write_u32(s.total_secrets)?;
    w.write_u32(s.totalkills)?;
    w.write_u32(s.totalitems)?;
    w.write_u32(s.totalsecret)?;
    w.write_u32(s.killcount)?;
    for i in 0..MAXPLAYERS {
        serialize_opt_index_u32(w, s.mirror_mobj[i], "session.mirror_mobj")?;
    }
    for &b in &s.has_pbody {
        write_bool(w, b)?;
    }
    // Version 2: DeH/BEX active identity and deterministic patch-stack hash.
    write_bool(w, s.deh_active)?;
    w.write_u64(s.deh_fingerprint)?;
    Ok(())
}

fn write_world_section(w: &mut Writer, ext: &NativeExtension) -> SaveResult<()> {
    w.write_u32(checked_usize_to_u32(ext.sectors.len(), "world.sectors")?)?;
    for sec in &ext.sectors {
        w.write_i32(sec.floor_height.0)?;
        w.write_i32(sec.ceiling_height.0)?;
        w.write_i16(sec.light_level)?;
        w.write_i16(sec.special)?;
        w.write_i16(sec.tag)?;
        serialize_name8(w, &sec.floor_pic)?;
        serialize_name8(w, &sec.ceiling_pic)?;
        write_bool(w, sec.ceiling_is_sky)?;
        write_bool(w, sec.has_special_data)?;
        w.write_i32(sec.soundtraversed)?;
        serialize_target_ref(w, sec.soundtarget)?;
        serialize_mobj_link(w, sec.thinglist, "world.sector.thinglist")?;
    }
    w.write_u32(checked_usize_to_u32(ext.sides.len(), "world.sides")?)?;
    for side in &ext.sides {
        w.write_i32(side.texture_offset.0)?;
        w.write_i32(side.row_offset.0)?;
        serialize_name8(w, &side.top_tex)?;
        serialize_name8(w, &side.bottom_tex)?;
        serialize_name8(w, &side.mid_tex)?;
    }
    w.write_u32(checked_usize_to_u32(ext.lines.len(), "world.lines")?)?;
    for line in &ext.lines {
        w.write_u16(line.flags)?;
        w.write_i16(line.special)?;
        w.write_i16(line.tag)?;
        serialize_name8(w, &line.front_top_tex)?;
        serialize_name8(w, &line.front_mid_tex)?;
        serialize_name8(w, &line.front_bot_tex)?;
        serialize_name8(w, &line.back_top_tex)?;
        serialize_name8(w, &line.back_mid_tex)?;
        serialize_name8(w, &line.back_bot_tex)?;
    }
    Ok(())
}

fn write_player_section(w: &mut Writer, p: &PlayerBody) -> SaveResult<()> {
    w.write_i32(p.x.0)?;
    w.write_i32(p.y.0)?;
    w.write_i32(p.z.0)?;
    w.write_u32(p.angle)?;
    w.write_i32(p.momx.0)?;
    w.write_i32(p.momy.0)?;
    w.write_i32(p.momz.0)?;
    w.write_i32(p.floorz.0)?;
    w.write_i32(p.ceilingz.0)?;
    w.write_i32(p.radius.0)?;
    w.write_i32(p.height.0)?;
    w.write_i32(p.reactiontime)?;
    w.write_i32(p.viewheight.0)?;
    w.write_i32(p.deltaviewheight.0)?;
    w.write_i32(p.bob.0)?;
    write_bool(w, p.usedown)?;
    write_bool(w, p.attackdown)?;
    for c in p.cards {
        write_bool(w, c)?;
    }
    for v in [
        p.invulnerability_tics,
        p.strength_tics,
        p.invisibility_tics,
        p.ironfeet_tics,
        p.allmap_tics,
        p.infrared_tics,
    ] {
        w.write_i32(v)?;
    }
    w.write_i32(p.damagecount)?;
    w.write_i32(p.bonuscount)?;
    w.write_i32(p.health)?;
    w.write_i32(p.armorpoints)?;
    w.write_i32(p.armortype)?;
    w.write_u8(player_state_to_wire(p.player_state) as u8)?;
    w.write_i32(p.extralight)?;
    w.write_i32(p.cheats)?;
    w.write_i32(p.fixedcolormap)?;
    w.write_i32(p.colormap)?;
    w.write_i8(p.cmd.forward_move)?;
    w.write_i8(p.cmd.side_move)?;
    w.write_i16(p.cmd.angle_turn)?;
    w.write_u8(p.cmd.buttons)?;
    w.write_i32(p.viewz.0)?;
    match p.attacker_pos {
        None => {
            w.write_u8(0)?;
            w.write_i32(0)?;
            w.write_i32(0)?;
        }
        Some((ax, ay)) => {
            w.write_u8(1)?;
            w.write_i32(ax.0)?;
            w.write_i32(ay.0)?;
        }
    }
    serialize_target_ref(w, p.attacker)?;
    write_bool(w, p.just_attacked)?;
    w.write_u16(message_to_wire(p.message)?)?;
    w.write_i32(p.pain_sound_tics)?;
    w.write_i32(p.death_sound_tics)?;
    w.write_u16(match p.pending_death_sfx {
        None => u16::MAX,
        Some(sfx) => sfx_to_wire(sfx),
    })?;
    w.write_u32(p.item_count)?;
    w.write_u32(p.secret_count)?;
    w.write_u32(p.kill_count)?;
    w.write_u32(checked_usize_to_u32(p.player_index, "player.index")?)?;
    for f in p.frags {
        w.write_i32(f)?;
    }
    serialize_opt_index_u32(w, p.thing_idx, "player.thing_idx")?;
    let wp = &p.weapons;
    w.write_u8(checked_usize_to_u16(wp.ready_weapon, "player.readyweapon")? as u8)?;
    w.write_u8(checked_usize_to_u16(wp.pending_weapon, "player.pendingweapon")? as u8)?;
    for owned in wp.owned {
        write_bool(w, owned)?;
    }
    for a in wp.ammo {
        w.write_i32(a)?;
    }
    for a in wp.max_ammo {
        w.write_i32(a)?;
    }
    write_bool(w, wp.backpack)?;
    w.write_i32(wp.refire)?;
    let (ps_tag, ps_payload, ps_canonical) = psprite_native_encode(wp.ps_state, wp.ready_weapon)?;
    w.write_u8(ps_tag)?;
    w.write_i32(ps_payload)?;
    w.write_u32(ps_canonical)?;
    w.write_i32(wp.ps_tics)?;
    w.write_i32(wp.ps_sx.0)?;
    w.write_i32(wp.ps_sy.0)?;
    let (flash_tag, flash_canonical) = flash_native_encode(wp.flash_state)?;
    w.write_u8(flash_tag)?;
    w.write_u32(flash_canonical)?;
    w.write_i32(wp.flash_tics)?;
    w.write_i32(wp.flash_sx.0)?;
    w.write_i32(wp.flash_sy.0)?;
    w.write_i32(p.mobj_health)?;
    write_bool(w, p.mobj_shootable)?;
    Ok(())
}

fn write_thinkers_section(w: &mut Writer, order: &[ThinkerRef], allow_boom: bool) -> SaveResult<()> {
    w.write_u32(checked_usize_to_u32(order.len(), "thinkers.count")?)?;
    for &t in order {
        let (tag, idx) = match t {
            ThinkerRef::Player(i) => (0u8, i),
            ThinkerRef::Mobj(i) => (1, i),
            ThinkerRef::Door(i) => (2, i),
            ThinkerRef::Floor(i) => (3, i),
            ThinkerRef::Plat(i) => (4, i),
            ThinkerRef::Ceiling(i) => (5, i),
            ThinkerRef::Light(i) => (6, i),
            ThinkerRef::Missile(i) => (7, i),
            ThinkerRef::Friction(i) if allow_boom => (8, i),
            ThinkerRef::Scroll(i) if allow_boom => (9, i),
            ThinkerRef::Pusher(i) if allow_boom => (10, i),
            ThinkerRef::Elevator(i) if allow_boom => (11, i),
            ThinkerRef::Friction(_)
            | ThinkerRef::Scroll(_)
            | ThinkerRef::Pusher(_)
            | ThinkerRef::Elevator(_) => {
                return fail(
                    "thinkers.tag",
                    "Boom thinkers require the Phase 9.5 Boom save section",
                );
            }
        };
        w.write_u8(tag)?;
        w.write_u32(checked_usize_to_u32(idx, "thinker.index")?)?;
    }
    Ok(())
}

fn write_mobjs_section(w: &mut Writer, ext: &NativeExtension) -> SaveResult<()> {
    w.write_u32(checked_usize_to_u32(ext.mobjs.len(), "mobjs.count")?)?;
    for m in &ext.mobjs {
        if m.movedir > 8 {
            return fail("mobj.movedir", format!("movedir {} out of range", m.movedir));
        }
        w.write_i16(m.doomednum)?;
        w.write_u32(mobj_type_to_index(m.mobj_type) as u32)?;
        w.write_u32(state_to_index(m.state) as u32)?;
        w.write_u32(sprite_to_index(m.sprite) as u32)?;
        w.write_u32(m.frame)?;
        w.write_i32(m.tics)?;
        w.write_i32(m.x.0)?;
        w.write_i32(m.y.0)?;
        w.write_i32(m.z.0)?;
        w.write_u32(m.angle)?;
        w.write_i32(m.momx.0)?;
        w.write_i32(m.momy.0)?;
        w.write_i32(m.momz.0)?;
        w.write_i32(m.floorz.0)?;
        w.write_i32(m.ceilingz.0)?;
        w.write_u32(checked_usize_to_u32(m.subsector, "mobj.subsector")?)?;
        w.write_i32(m.radius.0)?;
        w.write_i32(m.height.0)?;
        w.write_u32(m.flags)?;
        w.write_i32(m.health)?;
        w.write_u8(m.movedir)?;
        w.write_i32(m.movecount)?;
        w.write_i32(m.reactiontime)?;
        w.write_i32(m.threshold)?;
        w.write_u8(m.lastlook)?;
        serialize_target_ref(w, m.target)?;
        serialize_target_ref(w, m.tracer)?;
        serialize_block_link(w, m.bprev, "mobj.bprev")?;
        serialize_block_link(w, m.bnext, "mobj.bnext")?;
        serialize_mobj_link(w, m.sprev, "mobj.sprev")?;
        serialize_mobj_link(w, m.snext, "mobj.snext")?;
        write_bool(w, m.is_voodoo_doll)?;
        serialize_spawnpoint(w, &m.spawnpoint)?;
        w.write_u8(m.anim_frame)?;
        w.write_i16(m.anim_tics)?;
        write_bool(w, m.exploding)?;
        write_bool(w, m.active)?;
    }
    w.write_u32(checked_usize_to_u32(ext.blocklinks.len(), "mobjs.blocklinks")?)?;
    for &link in &ext.blocklinks {
        serialize_block_link(w, link, "mobjs.blocklink")?;
    }
    serialize_block_link(w, ext.player_bprev, "mobjs.player_bprev")?;
    serialize_block_link(w, ext.player_bnext, "mobjs.player_bnext")?;
    serialize_opt_index_u32(w, ext.player_bidx, "mobjs.player_bidx")?;
    Ok(())
}

fn write_specials_section(w: &mut Writer, ext: &NativeExtension) -> SaveResult<()> {
    w.write_u32(checked_usize_to_u32(ext.doors.len(), "specials.doors")?)?;
    for d in &ext.doors {
        w.write_u32(checked_usize_to_u32(d.sector, "door.sector")?)?;
        w.write_u32(door_type_to_wire(d.door_type) as u32)?;
        w.write_i32(d.top_height.0)?;
        w.write_i32(d.speed.0)?;
        w.write_i32(d.direction)?;
        w.write_i32(d.top_wait)?;
        w.write_i32(d.top_countdown)?;
        write_bool(w, d.active)?;
    }
    w.write_u32(checked_usize_to_u32(ext.floors.len(), "specials.floors")?)?;
    for f in &ext.floors {
        w.write_u32(checked_usize_to_u32(f.sector, "floor.sector")?)?;
        w.write_u32(floor_type_to_wire(f.floor_type) as u32)?;
        w.write_u8(crush_native_to_wire(f.crush))?;
        w.write_i32(f.direction)?;
        w.write_i32(f.speed.0)?;
        w.write_i32(f.dest_height.0)?;
        w.write_i16(f.new_special)?;
        serialize_name8(w, &f.texture)?;
        write_bool(w, f.active)?;
    }
    w.write_u32(checked_usize_to_u32(ext.plats.len(), "specials.plats")?)?;
    for p in &ext.plats {
        w.write_u32(checked_usize_to_u32(p.sector, "plat.sector")?)?;
        w.write_u32(plat_type_to_wire(p.plat_type) as u32)?;
        w.write_u32(plat_status_to_wire(p.status) as u32)?;
        w.write_u32(plat_status_to_wire(p.old_status) as u32)?;
        w.write_i32(p.speed.0)?;
        w.write_i32(p.low.0)?;
        w.write_i32(p.high.0)?;
        w.write_i32(p.wait)?;
        w.write_i32(p.count)?;
        write_bool(w, p.crush)?;
        w.write_i16(p.tag)?;
        write_bool(w, p.active)?;
    }
    w.write_u32(checked_usize_to_u32(ext.ceilings.len(), "specials.ceilings")?)?;
    for c in &ext.ceilings {
        w.write_u32(checked_usize_to_u32(c.sector, "ceiling.sector")?)?;
        w.write_u32(ceiling_type_to_wire(c.ceiling_type) as u32)?;
        w.write_i32(c.bottom_height.0)?;
        w.write_i32(c.top_height.0)?;
        w.write_i32(c.speed.0)?;
        write_bool(w, c.crush)?;
        w.write_i32(c.direction)?;
        w.write_i32(c.old_direction)?;
        w.write_i16(c.tag)?;
        write_bool(w, c.active)?;
    }
    w.write_u32(checked_usize_to_u32(ext.lights.len(), "specials.lights")?)?;
    for l in &ext.lights {
        w.write_u8(light_tag_to_wire(*l))?;
        match *l {
            LightThinker::FireFlicker { sector, count, maxlight, minlight } => {
                w.write_u32(checked_usize_to_u32(sector, "light.sector")?)?;
                w.write_i32(count)?;
                w.write_i16(maxlight)?;
                w.write_i16(minlight)?;
            }
            LightThinker::LightFlash { sector, count, maxlight, minlight, maxtime, mintime } => {
                w.write_u32(checked_usize_to_u32(sector, "light.sector")?)?;
                w.write_i32(count)?;
                w.write_i16(maxlight)?;
                w.write_i16(minlight)?;
                w.write_i32(maxtime)?;
                w.write_i32(mintime)?;
            }
            LightThinker::StrobeFlash { sector, count, minlight, maxlight, darktime, brighttime } => {
                w.write_u32(checked_usize_to_u32(sector, "light.sector")?)?;
                w.write_i32(count)?;
                w.write_i16(minlight)?;
                w.write_i16(maxlight)?;
                w.write_i32(darktime)?;
                w.write_i32(brighttime)?;
            }
            LightThinker::Glow { sector, minlight, maxlight, direction } => {
                w.write_u32(checked_usize_to_u32(sector, "light.sector")?)?;
                w.write_i16(minlight)?;
                w.write_i16(maxlight)?;
                w.write_i8(direction)?;
            }
        }
    }
    Ok(())
}

fn write_buttons_section(w: &mut Writer, ext: &NativeExtension) -> SaveResult<()> {
    if ext.buttons.len() > MAXBUTTONS {
        return fail("buttons", format!("button count {} exceeds MAXBUTTONS", ext.buttons.len()));
    }
    w.write_u32(ext.buttons.len() as u32)?;
    for b in &ext.buttons {
        w.write_u32(checked_usize_to_u32(b.line, "button.line")?)?;
        w.write_u8(switch_where_to_wire(b.where_tex))?;
        serialize_name8(w, &b.orig_tex)?;
        w.write_i32(b.timer)?;
    }
    Ok(())
}

fn write_queues_section(w: &mut Writer, ext: &NativeExtension) -> SaveResult<()> {
    w.write_u32(ext.next_synthetic_origin_id)?;
    w.write_u32(checked_usize_to_u32(ext.brain_targets.len(), "queues.brain_targets")?)?;
    for &ti in &ext.brain_targets {
        w.write_u32(checked_usize_to_u32(ti, "queues.brain_target")?)?;
    }
    w.write_u32(checked_usize_to_u32(ext.brain_target_on, "queues.brain_target_on")?)?;
    write_bool(w, ext.brain_easy)?;
    for slot in &ext.bodyque {
        serialize_opt_index_u32(w, *slot, "queues.bodyque")?;
    }
    w.write_u32(checked_usize_to_u32(ext.bodyqueslot, "queues.bodyqueslot")?)?;
    for slot in &ext.itemrespawnque {
        match slot {
            None => write_bool(w, false)?,
            Some(entry) => {
                write_bool(w, true)?;
                serialize_spawnpoint(w, &entry.spawnpoint)?;
                w.write_i32(entry.time)?;
            }
        }
    }
    w.write_u32(checked_usize_to_u32(ext.iquehead, "queues.iquehead")?)?;
    w.write_u32(checked_usize_to_u32(ext.iquetail, "queues.iquetail")?)?;
    match ext.level_timer_tics {
        None => write_bool(w, false)?,
        Some(v) => {
            write_bool(w, true)?;
            w.write_i32(v)?;
        }
    }
    Ok(())
}

fn write_hybrids_section(w: &mut Writer, ext: &NativeExtension) -> SaveResult<()> {
    w.write_u32(checked_usize_to_u32(ext.missiles.len(), "hybrids.missiles")?)?;
    for m in &ext.missiles {
        w.write_u8(missile_kind_to_wire(m.kind))?;
        w.write_i32(m.x.0)?;
        w.write_i32(m.y.0)?;
        w.write_i32(m.z.0)?;
        w.write_u32(m.angle)?;
        w.write_i32(m.momx.0)?;
        w.write_i32(m.momy.0)?;
        w.write_i32(m.momz.0)?;
        w.write_i32(m.radius.0)?;
        w.write_i32(m.height.0)?;
        w.write_i32(m.floorz.0)?;
        w.write_i32(m.ceilingz.0)?;
        write_bool(w, m.splash)?;
        write_bool(w, m.exploding)?;
        w.write_u8(m.anim_frame)?;
        w.write_i16(m.anim_tics)?;
        write_bool(w, m.active)?;
        w.write_u32(m.origin_id)?;
    }
    w.write_u32(checked_usize_to_u32(ext.puffs.len(), "hybrids.puffs")?)?;
    for p in &ext.puffs {
        w.write_i32(p.x.0)?;
        w.write_i32(p.y.0)?;
        w.write_i32(p.z.0)?;
        w.write_i32(p.momz.0)?;
        w.write_u8(p.frame)?;
        w.write_i16(p.tics)?;
        write_bool(w, p.active)?;
    }
    w.write_u32(checked_usize_to_u32(ext.teleport_fogs.len(), "hybrids.fogs")?)?;
    for f in &ext.teleport_fogs {
        w.write_i32(f.x.0)?;
        w.write_i32(f.y.0)?;
        w.write_i32(f.z.0)?;
        w.write_u8(f.step)?;
        w.write_i16(f.tics)?;
        write_bool(w, f.active)?;
        w.write_u32(f.origin_id)?;
    }
    Ok(())
}

fn scroll_type_to_wire(t: ScrollType) -> u8 {
    match t {
        ScrollType::Side => 0,
        ScrollType::Floor => 1,
        ScrollType::Ceiling => 2,
        ScrollType::Carry => 3,
        ScrollType::CarryCeiling => 4,
    }
}

fn scroll_type_from_wire(v: u8, context: &'static str) -> SaveResult<ScrollType> {
    Ok(match v {
        0 => ScrollType::Side,
        1 => ScrollType::Floor,
        2 => ScrollType::Ceiling,
        3 => ScrollType::Carry,
        4 => ScrollType::CarryCeiling,
        _ => return fail(context, format!("unknown scroll type {}", v)),
    })
}

fn pusher_type_to_wire(t: PusherType) -> u8 {
    match t {
        PusherType::Push => 0,
        PusherType::Pull => 1,
        PusherType::Wind => 2,
        PusherType::Current => 3,
    }
}

fn pusher_type_from_wire(v: u8, context: &'static str) -> SaveResult<PusherType> {
    Ok(match v {
        0 => PusherType::Push,
        1 => PusherType::Pull,
        2 => PusherType::Wind,
        3 => PusherType::Current,
        _ => return fail(context, format!("unknown pusher type {}", v)),
    })
}

fn serialize_boom_actor(w: &mut Writer, actor: BoomSecActor) -> SaveResult<()> {
    match actor {
        BoomSecActor::Mobj(idx) => {
            w.write_u8(0)?;
            w.write_u32(checked_usize_to_u32(idx, "boom.touch.actor")?)
        }
        BoomSecActor::Player(pi) => {
            w.write_u8(1)?;
            w.write_u32(checked_usize_to_u32(pi, "boom.touch.actor")?)
        }
    }
}

fn read_boom_actor(r: &mut Reader<'_>, context: &'static str) -> SaveResult<BoomSecActor> {
    let tag = r.read_u8(context)?;
    let idx = r.read_u32(context)? as usize;
    match tag {
        0 => Ok(BoomSecActor::Mobj(idx)),
        1 => Ok(BoomSecActor::Player(idx)),
        other => fail(context, format!("unknown boom touch actor tag {}", other)),
    }
}

fn write_boom_section(w: &mut Writer, ext: &NativeExtension) -> SaveResult<()> {
    let boom = ext
        .boom
        .as_ref()
        .ok_or_else(|| SaveError::new("boom.section", "missing NativeBoom"))?;
    let st = &boom.state;
    for &seed in &st.rng.seeds {
        w.write_u32(seed)?;
    }
    w.write_i32(st.rng.rndindex)?;
    w.write_i32(st.rng.prndindex)?;
    write_bool(w, st.compatibility)?;
    w.write_bytes(&st.options.encode())?;
    w.write_i32(st.levelstarttic)?;
    write_bool(w, st.general_translucency)?;
    write_bool(w, st.pitched_sounds)?;
    write_bool(w, st.autodetect_hom)?;
    w.write_i32(st.idmusnum)?;
    w.write_i32(st.max_player_corpse)?;
    write_bool(w, st.is_shareware)?;
    write_bool(w, boom.onground)?;
    match boom.frag_limit {
        None => {
            write_bool(w, false)?;
            w.write_i32(0)?;
        }
        Some(v) => {
            write_bool(w, true)?;
            w.write_i32(v)?;
        }
    }

    w.write_u32(checked_usize_to_u32(ext.sectors.len(), "boom.sectors")?)?;
    for sec in &ext.sectors {
        w.write_i16(sec.oldspecial)?;
        w.write_i32(sec.stairlock)?;
        w.write_i32(sec.prev_sec)?;
        w.write_i32(sec.next_sec)?;
        serialize_opt_index_u32(w, sec.heightsec, "boom.sector.heightsec")?;
        w.write_i32(sec.floor_xoffs.0)?;
        w.write_i32(sec.floor_yoffs.0)?;
        w.write_i32(sec.ceiling_xoffs.0)?;
        w.write_i32(sec.ceiling_yoffs.0)?;
        serialize_opt_index_u32(w, sec.floorlightsec, "boom.sector.floorlightsec")?;
        serialize_opt_index_u32(w, sec.ceilinglightsec, "boom.sector.ceilinglightsec")?;
        w.write_i32(sec.bottommap)?;
        w.write_i32(sec.midmap)?;
        w.write_i32(sec.topmap)?;
    }
    w.write_u32(checked_usize_to_u32(ext.sides.len(), "boom.sides")?)?;
    for side in &ext.sides {
        w.write_i32(side.special)?;
    }
    w.write_u32(checked_usize_to_u32(ext.lines.len(), "boom.lines")?)?;
    for line in &ext.lines {
        w.write_i32(line.tranlump)?;
    }
    w.write_u32(checked_usize_to_u32(ext.doors.len(), "boom.doors")?)?;
    for door in &ext.doors {
        serialize_opt_index_u32(w, door.line, "boom.door.line")?;
    }
    w.write_u32(checked_usize_to_u32(ext.mobjs.len(), "boom.mobjs")?)?;
    for m in &ext.mobjs {
        w.write_i32(m.friction.0)?;
        w.write_i32(m.movefactor)?;
        serialize_target_ref(w, m.lastenemy)?;
    }
    w.write_i32(ext.player.friction.0)?;
    w.write_i32(ext.player.movefactor)?;
    w.write_u32(state_to_index(ext.player.state))?;
    w.write_i32(ext.player.tics)?;
    w.write_u32(checked_usize_to_u32(ext.floors.len(), "boom.floors")?)?;
    for f in &ext.floors {
        w.write_i16(f.new_oldspecial)?;
    }
    w.write_u32(checked_usize_to_u32(ext.ceilings.len(), "boom.ceilings")?)?;
    for c in &ext.ceilings {
        w.write_i32(c.old_speed.0)?;
        w.write_i16(c.new_special)?;
        w.write_i16(c.new_oldspecial)?;
        serialize_name8(w, &c.texture)?;
    }
    w.write_u32(checked_usize_to_u32(boom.elevators.len(), "boom.elevators")?)?;
    for e in &boom.elevators {
        w.write_u32(checked_usize_to_u32(e.sector, "boom.elevator.sector")?)?;
        w.write_i32(e.direction)?;
        w.write_i32(e.speed.0)?;
        w.write_i32(e.floor_dest.0)?;
        w.write_i32(e.ceiling_dest.0)?;
        write_bool(w, e.active)?;
    }
    w.write_u32(checked_usize_to_u32(
        boom.friction_thinkers.len(),
        "boom.friction",
    )?)?;
    for f in &boom.friction_thinkers {
        w.write_u32(checked_usize_to_u32(f.sector, "boom.friction.sector")?)?;
        w.write_i32(f.friction.0)?;
        w.write_i32(f.movefactor)?;
    }
    w.write_u32(checked_usize_to_u32(boom.scrollers.len(), "boom.scrollers")?)?;
    for s in &boom.scrollers {
        w.write_u8(scroll_type_to_wire(s.scroll_type))?;
        w.write_i32(s.dx.0)?;
        w.write_i32(s.dy.0)?;
        w.write_u32(checked_usize_to_u32(s.affectee, "boom.scroll.affectee")?)?;
        serialize_opt_index_u32(w, s.control, "boom.scroll.control")?;
        w.write_i32(s.last_height.0)?;
        w.write_i32(s.vdx.0)?;
        w.write_i32(s.vdy.0)?;
        write_bool(w, s.accel)?;
    }
    w.write_u32(checked_usize_to_u32(boom.pushers.len(), "boom.pushers")?)?;
    for p in &boom.pushers {
        w.write_u8(pusher_type_to_wire(p.pusher_type))?;
        serialize_opt_index_u32(w, p.source, "boom.pusher.source")?;
        w.write_i32(p.x_mag)?;
        w.write_i32(p.y_mag)?;
        w.write_i32(p.magnitude)?;
        w.write_i32(p.radius)?;
        w.write_i32(p.x.0)?;
        w.write_i32(p.y.0)?;
        w.write_u32(checked_usize_to_u32(p.sector, "boom.pusher.sector")?)?;
    }

    let touch = &boom.touch;
    w.write_u32(checked_usize_to_u32(touch.nodes.len(), "boom.touch.nodes")?)?;
    for n in &touch.nodes {
        w.write_u32(checked_usize_to_u32(n.sector, "boom.touch.node.sector")?)?;
        serialize_boom_actor(w, n.actor)?;
        write_bool(w, n.present)?;
        write_bool(w, n.visited)?;
        serialize_opt_index_u32(w, n.tprev, "boom.touch.tprev")?;
        serialize_opt_index_u32(w, n.tnext, "boom.touch.tnext")?;
        serialize_opt_index_u32(w, n.sprev, "boom.touch.sprev")?;
        serialize_opt_index_u32(w, n.snext, "boom.touch.snext")?;
    }
    w.write_u32(checked_usize_to_u32(touch.free.len(), "boom.touch.free")?)?;
    for &idx in &touch.free {
        w.write_u32(checked_usize_to_u32(idx, "boom.touch.free.index")?)?;
    }
    w.write_u32(checked_usize_to_u32(
        touch.thing_heads.len(),
        "boom.touch.thing_heads",
    )?)?;
    for &head in &touch.thing_heads {
        serialize_opt_index_u32(w, head, "boom.touch.thing_head")?;
    }
    for &head in &touch.player_heads {
        serialize_opt_index_u32(w, head, "boom.touch.player_head")?;
    }
    w.write_u32(checked_usize_to_u32(
        touch.sector_heads.len(),
        "boom.touch.sector_heads",
    )?)?;
    for &head in &touch.sector_heads {
        serialize_opt_index_u32(w, head, "boom.touch.sector_head")?;
    }
    Ok(())
}

fn write_native_section(w: &mut Writer, tag: [u8; 4], payload: &[u8]) -> SaveResult<()> {
    w.write_bytes(&tag)?;
    w.write_u32(checked_usize_to_u32(payload.len(), "native.section")?)?;
    w.write_bytes(payload)
}

fn encode_native_extension(ext: &NativeExtension) -> SaveResult<Vec<u8>> {
    let mut body = Writer::new(MAX_NATIVE_SAVE_SIZE);
    let allow_boom = ext.boom.is_some();
    for (tag, writer_fn) in [
        (NATIVE_TAG_SESSION, (|w: &mut Writer, e: &NativeExtension| write_session_section(w, &e.session)) as fn(&mut Writer, &NativeExtension) -> SaveResult<()>),
        (NATIVE_TAG_WORLD, write_world_section),
        (NATIVE_TAG_PLAYER, |w: &mut Writer, e: &NativeExtension| write_player_section(w, &e.player)),
        (NATIVE_TAG_THINKERS, |w: &mut Writer, e: &NativeExtension| write_thinkers_section(w, &e.thinker_order, e.boom.is_some())),
        (NATIVE_TAG_MOBJS, write_mobjs_section),
        (NATIVE_TAG_SPECIALS, write_specials_section),
        (NATIVE_TAG_BUTTONS, write_buttons_section),
        (NATIVE_TAG_QUEUES, write_queues_section),
        (NATIVE_TAG_HYBRIDS, write_hybrids_section),
    ] {
        let mut sec = Writer::new(MAX_NATIVE_SAVE_SIZE);
        writer_fn(&mut sec, ext)?;
        let bytes = sec.into_bytes();
        write_native_section(&mut body, tag, &bytes)?;
    }
    if allow_boom {
        let mut sec = Writer::new(MAX_NATIVE_SAVE_SIZE);
        write_boom_section(&mut sec, ext)?;
        let bytes = sec.into_bytes();
        write_native_section(&mut body, NATIVE_TAG_BOOM, &bytes)?;
    }
    let payload = body.into_bytes();
    let mut out = Writer::new(MAX_NATIVE_SAVE_SIZE);
    out.write_bytes(&NATIVE_MAGIC)?;
    out.write_u16(if allow_boom {
        NATIVE_VERSION_BOOM
    } else {
        NATIVE_VERSION
    })?;
    out.write_u16(NATIVE_FLAGS_NONE)?;
    out.write_u32(checked_usize_to_u32(payload.len(), "native.payload")?)?;
    out.write_u32(crc32_ieee(&payload))?;
    out.write_bytes(&payload)?;
    Ok(out.into_bytes())
}

fn read_session_section(r: &mut Reader<'_>, version: u16) -> SaveResult<NativeSession> {
    let wad_num_lumps = r.read_u32("session.wad_lumps")?;
    let wad_fingerprint = r.read_u64("session.wad_fingerprint")?;
    let map_fingerprint = r.read_u64("session.map_fingerprint")?;
    let skill = r.read_u8("session.skill")?;
    let episode = r.read_u8("session.episode")?;
    let map = r.read_u8("session.map")?;
    let fastparm = read_bool_u8(r, "session.fastparm")?;
    let respawnmonsters = read_bool_u8(r, "session.respawnmonsters")?;
    let is_commercial = read_bool_u8(r, "session.is_commercial")?;
    let netgame = read_bool_u8(r, "session.netgame")?;
    let deathmatch = r.read_u8("session.deathmatch")?;
    let consoleplayer = r.read_u8("session.consoleplayer")?;
    let mut playeringame = [false; MAXPLAYERS];
    for p in &mut playeringame {
        *p = read_bool_u8(r, "session.playeringame")?;
    }
    let didsecret = read_bool_u8(r, "session.didsecret")?;
    let compat_bits = r.read_u32("session.compat")?;
    let level_time = r.read_i32("session.level_time")?;
    let game_time = r.read_i32("session.game_time")?;
    let rnd_index = r.read_u8("session.rnd_index")?;
    let prnd_index = r.read_u8("session.prnd_index")?;
    let total_secrets = r.read_u32("session.total_secrets")?;
    let totalkills = r.read_u32("session.totalkills")?;
    let totalitems = r.read_u32("session.totalitems")?;
    let totalsecret = r.read_u32("session.totalsecret")?;
    let killcount = r.read_u32("session.killcount")?;
    let mut mirror_mobj = [None; MAXPLAYERS];
    for m in &mut mirror_mobj {
        *m = read_opt_index_u32(r, "session.mirror_mobj")?;
    }
    let mut has_pbody = [false; MAXPLAYERS];
    for b in &mut has_pbody {
        *b = read_bool_u8(r, "session.has_pbody")?;
    }
    let (deh_active, deh_fingerprint) = if version >= NATIVE_VERSION {
        (
            read_bool_u8(r, "session.deh_active")?,
            r.read_u64("session.deh_fingerprint")?,
        )
    } else {
        // Legacy v1 SESS ends after has_pbody; absent identity means vanilla.
        (false, 0)
    };
    Ok(NativeSession {
        wad_num_lumps,
        wad_fingerprint,
        map_fingerprint,
        skill,
        episode,
        map,
        fastparm,
        respawnmonsters,
        is_commercial,
        netgame,
        deathmatch,
        consoleplayer,
        playeringame,
        didsecret,
        compat_bits,
        level_time,
        game_time,
        rnd_index,
        prnd_index,
        total_secrets,
        totalkills,
        totalitems,
        totalsecret,
        killcount,
        mirror_mobj,
        has_pbody,
        deh_active,
        deh_fingerprint,
    })
}

fn read_world_section(r: &mut Reader<'_>) -> SaveResult<(Vec<NativeSector>, Vec<NativeSide>, Vec<NativeLine>)> {
    let scount = read_u32_count(r, 32, "world.sector_count")?;
    let mut sectors = Vec::with_capacity(scount);
    for _ in 0..scount {
        let floor_height = Fixed(r.read_i32("world.sector.floor_height")?);
        let ceiling_height = Fixed(r.read_i32("world.sector.ceiling_height")?);
        let light_level = r.read_i16("world.sector.light_level")?;
        let special = r.read_i16("world.sector.special")?;
        let tag = r.read_i16("world.sector.tag")?;
        let floor_pic = read_name8_ext(r, "world.sector.floor_pic")?;
        let ceiling_pic = read_name8_ext(r, "world.sector.ceiling_pic")?;
        let ceiling_is_sky = read_bool_u8(r, "world.sector.ceiling_is_sky")?;
        let has_special_data = read_bool_u8(r, "world.sector.has_special_data")?;
        let soundtraversed = r.read_i32("world.sector.soundtraversed")?;
        let soundtarget = read_target_ref(r, "world.sector.soundtarget")?;
        let thinglist = read_mobj_link(r, "world.sector.thinglist")?;
        sectors.push(NativeSector {
            floor_height,
            ceiling_height,
            light_level,
            special,
            tag,
            floor_pic,
            ceiling_pic,
            ceiling_is_sky,
            has_special_data,
            soundtraversed,
            soundtarget,
            thinglist,
            oldspecial: 0,
            stairlock: 0,
            prev_sec: -1,
            next_sec: -1,
            heightsec: None,
            floor_xoffs: Fixed::ZERO,
            floor_yoffs: Fixed::ZERO,
            ceiling_xoffs: Fixed::ZERO,
            ceiling_yoffs: Fixed::ZERO,
            floorlightsec: None,
            ceilinglightsec: None,
            bottommap: 0,
            midmap: 0,
            topmap: 0,
        });
    }
    let side_count = read_u32_count(r, 24, "world.side_count")?;
    let mut sides = Vec::with_capacity(side_count);
    for _ in 0..side_count {
        sides.push(NativeSide {
            texture_offset: Fixed(r.read_i32("world.side.texture_offset")?),
            row_offset: Fixed(r.read_i32("world.side.row_offset")?),
            top_tex: read_name8_ext(r, "world.side.top_tex")?,
            bottom_tex: read_name8_ext(r, "world.side.bottom_tex")?,
            mid_tex: read_name8_ext(r, "world.side.mid_tex")?,
            special: 0,
        });
    }
    let line_count = read_u32_count(r, 48, "world.line_count")?;
    let mut lines = Vec::with_capacity(line_count);
    for _ in 0..line_count {
        lines.push(NativeLine {
            flags: r.read_u16("world.line.flags")?,
            special: r.read_i16("world.line.special")?,
            tag: r.read_i16("world.line.tag")?,
            front_top_tex: read_name8_ext(r, "world.line.front_top")?,
            front_mid_tex: read_name8_ext(r, "world.line.front_mid")?,
            front_bot_tex: read_name8_ext(r, "world.line.front_bot")?,
            back_top_tex: read_name8_ext(r, "world.line.back_top")?,
            back_mid_tex: read_name8_ext(r, "world.line.back_mid")?,
            back_bot_tex: read_name8_ext(r, "world.line.back_bot")?,
            tranlump: -1,
        });
    }
    Ok((sectors, sides, lines))
}

fn read_player_section(r: &mut Reader<'_>, tables: &GameTables) -> SaveResult<PlayerBody> {
    let x = Fixed(r.read_i32("player.x")?);
    let y = Fixed(r.read_i32("player.y")?);
    let z = Fixed(r.read_i32("player.z")?);
    let angle = r.read_u32("player.angle")?;
    let momx = Fixed(r.read_i32("player.momx")?);
    let momy = Fixed(r.read_i32("player.momy")?);
    let momz = Fixed(r.read_i32("player.momz")?);
    let floorz = Fixed(r.read_i32("player.floorz")?);
    let ceilingz = Fixed(r.read_i32("player.ceilingz")?);
    let radius = Fixed(r.read_i32("player.radius")?);
    let height = Fixed(r.read_i32("player.height")?);
    let reactiontime = r.read_i32("player.reactiontime")?;
    let viewheight = Fixed(r.read_i32("player.viewheight")?);
    let deltaviewheight = Fixed(r.read_i32("player.deltaviewheight")?);
    let bob = Fixed(r.read_i32("player.bob")?);
    let usedown = read_bool_u8(r, "player.usedown")?;
    let attackdown = read_bool_u8(r, "player.attackdown")?;
    let mut cards = [false; 6];
    for c in &mut cards {
        *c = read_bool_u8(r, "player.cards")?;
    }
    let invulnerability_tics = r.read_i32("player.power.invulnerability")?;
    let strength_tics = r.read_i32("player.power.strength")?;
    let invisibility_tics = r.read_i32("player.power.invisibility")?;
    let ironfeet_tics = r.read_i32("player.power.ironfeet")?;
    let allmap_tics = r.read_i32("player.power.allmap")?;
    let infrared_tics = r.read_i32("player.power.infrared")?;
    let damagecount = r.read_i32("player.damagecount")?;
    let bonuscount = r.read_i32("player.bonuscount")?;
    let health = r.read_i32("player.health")?;
    let armorpoints = r.read_i32("player.armorpoints")?;
    let armortype = r.read_i32("player.armortype")?;
    let ps_wire = r.read_u8("player.playerstate")?;
    let player_state = player_state_from_wire(ps_wire as i32)?;
    let extralight = r.read_i32("player.extralight")?;
    let cheats = r.read_i32("player.cheats")?;
    let fixedcolormap = r.read_i32("player.fixedcolormap")?;
    let colormap = r.read_i32("player.colormap")?;
    let cmd = TicCmd {
        forward_move: r.read_i8("player.cmd.forward")?,
        side_move: r.read_i8("player.cmd.side")?,
        angle_turn: r.read_i16("player.cmd.angle")?,
        buttons: r.read_u8("player.cmd.buttons")?,
    };
    let viewz = Fixed(r.read_i32("player.viewz")?);
    let has_attacker_pos = read_bool_u8(r, "player.attacker_pos.present")?;
    let ax = Fixed(r.read_i32("player.attacker_pos.x")?);
    let ay = Fixed(r.read_i32("player.attacker_pos.y")?);
    let attacker_pos = if has_attacker_pos {
        Some((ax, ay))
    } else {
        if ax.0 != 0 || ay.0 != 0 {
            return fail("player.attacker_pos", "absent attacker_pos must have zero payload");
        }
        None
    };
    let attacker = read_target_ref(r, "player.attacker")?;
    let just_attacked = read_bool_u8(r, "player.just_attacked")?;
    let message = message_from_wire(r.read_u16("player.message")?)?;
    let pain_sound_tics = r.read_i32("player.pain_sound_tics")?;
    let death_sound_tics = r.read_i32("player.death_sound_tics")?;
    let pending_raw = r.read_u16("player.pending_death_sfx")?;
    let pending_death_sfx = if pending_raw == u16::MAX {
        None
    } else {
        Some(sfx_from_wire(pending_raw)?)
    };
    let item_count = r.read_u32("player.item_count")?;
    let secret_count = r.read_u32("player.secret_count")?;
    let kill_count = r.read_u32("player.kill_count")?;
    let player_index = r.read_u32("player.index")? as usize;
    let mut frags = [0i32; MAXPLAYERS];
    for f in &mut frags {
        *f = r.read_i32("player.frags")?;
    }
    let thing_idx = read_opt_index_u32(r, "player.thing_idx")?;
    let ready_weapon = r.read_u8("player.readyweapon")? as usize;
    if ready_weapon > 8 {
        return fail("player.readyweapon", format!("invalid readyweapon {}", ready_weapon));
    }
    let pending_weapon = r.read_u8("player.pendingweapon")? as usize;
    if pending_weapon > WP_NOCHANGE {
        return fail("player.pendingweapon", format!("invalid pendingweapon {}", pending_weapon));
    }
    let mut owned = [false; 9];
    for o in &mut owned {
        *o = read_bool_u8(r, "player.weaponowned")?;
    }
    let mut ammo = [0i32; 4];
    for a in &mut ammo {
        *a = r.read_i32("player.ammo")?;
    }
    let mut max_ammo = [0i32; 4];
    for a in &mut max_ammo {
        *a = r.read_i32("player.maxammo")?;
    }
    let backpack = read_bool_u8(r, "player.backpack")?;
    let refire = r.read_i32("player.refire")?;
    let ps_tag = r.read_u8("player.psprite.tag")?;
    let ps_payload = r.read_i32("player.psprite.payload")?;
    let ps_canonical = r.read_u32("player.psprite.canonical")?;
    let ps_state = psprite_native_decode(
        ps_tag,
        ps_payload,
        ps_canonical,
        ready_weapon,
        "player.psprite.state",
    )?;
    let ps_tics = r.read_i32("player.psprite.tics")?;
    let ps_sx = Fixed(r.read_i32("player.psprite.sx")?);
    let ps_sy = Fixed(r.read_i32("player.psprite.sy")?);
    let flash_tag = r.read_u8("player.flash.tag")?;
    let flash_canonical = r.read_u32("player.flash.canonical")?;
    let flash_state = flash_native_decode(flash_tag, flash_canonical, "player.flash.state")?;
    let flash_tics = r.read_i32("player.flash.tics")?;
    let flash_sx = Fixed(r.read_i32("player.flash.sx")?);
    let flash_sy = Fixed(r.read_i32("player.flash.sy")?);
    let mobj_health = r.read_i32("player.mobj_health")?;
    let mobj_shootable = read_bool_u8(r, "player.mobj_shootable")?;

    let mut body = PlayerBody::spawn_with_tables(
        tables,
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::ZERO,
        0,
    );
    body.x = x;
    body.y = y;
    body.z = z;
    body.angle = angle;
    body.momx = momx;
    body.momy = momy;
    body.momz = momz;
    body.floorz = floorz;
    body.ceilingz = ceilingz;
    body.radius = radius;
    body.height = height;
    body.reactiontime = reactiontime;
    body.viewheight = viewheight;
    body.deltaviewheight = deltaviewheight;
    body.bob = bob;
    body.usedown = usedown;
    body.attackdown = attackdown;
    body.cards = cards;
    body.invulnerability_tics = invulnerability_tics;
    body.strength_tics = strength_tics;
    body.invisibility_tics = invisibility_tics;
    body.ironfeet_tics = ironfeet_tics;
    body.allmap_tics = allmap_tics;
    body.infrared_tics = infrared_tics;
    body.damagecount = damagecount;
    body.bonuscount = bonuscount;
    body.health = health;
    body.mobj_health = mobj_health;
    body.mobj_shootable = mobj_shootable;
    body.armorpoints = armorpoints;
    body.armortype = armortype;
    body.player_state = player_state;
    body.extralight = extralight;
    body.cheats = cheats;
    body.fixedcolormap = fixedcolormap;
    body.colormap = colormap;
    body.cmd = cmd;
    body.viewz = viewz;
    body.attacker_pos = attacker_pos;
    body.attacker = attacker;
    body.just_attacked = just_attacked;
    body.message = message;
    body.pain_sound_tics = pain_sound_tics;
    body.death_sound_tics = death_sound_tics;
    body.pending_death_sfx = pending_death_sfx;
    body.item_count = item_count;
    body.secret_count = secret_count;
    body.kill_count = kill_count;
    body.player_index = player_index;
    body.frags = frags;
    body.thing_idx = thing_idx;
    let mut weapons = WeaponState::new_game_with_tables(tables);
    weapons.ready_weapon = ready_weapon;
    weapons.pending_weapon = pending_weapon;
    weapons.owned = owned;
    weapons.ammo = ammo;
    weapons.max_ammo = max_ammo;
    weapons.backpack = backpack;
    weapons.refire = refire;
    weapons.ps_state = ps_state;
    weapons.ps_tics = ps_tics;
    weapons.ps_sx = ps_sx;
    weapons.ps_sy = ps_sy;
    weapons.flash_state = flash_state;
    weapons.flash_tics = flash_tics;
    weapons.flash_sx = flash_sx;
    weapons.flash_sy = flash_sy;
    body.weapons = weapons;
    Ok(body)
}

fn read_thinkers_section(r: &mut Reader<'_>, allow_boom: bool) -> SaveResult<Vec<ThinkerRef>> {
    let count = read_u32_count(r, 5, "thinkers.count")?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let tag = r.read_u8("thinkers.tag")?;
        let idx = r.read_u32("thinkers.index")? as usize;
        let t = match tag {
            0 => ThinkerRef::Player(idx),
            1 => ThinkerRef::Mobj(idx),
            2 => ThinkerRef::Door(idx),
            3 => ThinkerRef::Floor(idx),
            4 => ThinkerRef::Plat(idx),
            5 => ThinkerRef::Ceiling(idx),
            6 => ThinkerRef::Light(idx),
            7 => ThinkerRef::Missile(idx),
            8 if allow_boom => ThinkerRef::Friction(idx),
            9 if allow_boom => ThinkerRef::Scroll(idx),
            10 if allow_boom => ThinkerRef::Pusher(idx),
            11 if allow_boom => ThinkerRef::Elevator(idx),
            8..=11 => {
                return fail(
                    "thinkers.tag",
                    "Boom thinkers require the Phase 9.5 Boom save section",
                )
            }
            _ => return fail("thinkers.tag", format!("unknown thinker tag {}", tag)),
        };
        out.push(t);
    }
    Ok(out)
}

struct ParsedMobjs {
    mobjs: Vec<Mobj>,
    blocklinks: Vec<Option<usize>>,
    player_bprev: Option<usize>,
    player_bnext: Option<usize>,
    player_bidx: Option<usize>,
}

fn read_mobjs_section(r: &mut Reader<'_>) -> SaveResult<ParsedMobjs> {
    let count = read_u32_count(r, 100, "mobjs.count")?;
    let mut mobjs = Vec::with_capacity(count);
    for _ in 0..count {
        let doomednum = r.read_i16("mobj.doomednum")?;
        let type_raw = r.read_u32("mobj.type")?;
        let mobj_type = mobj_type_from_index(type_raw)
            .ok_or_else(|| SaveError::new("mobj.type", format!("mobj type index {} out of range", type_raw)))?;
        let state_raw = r.read_u32("mobj.state")?;
        let state = state_from_index(state_raw)
            .ok_or_else(|| SaveError::new("mobj.state", format!("state index {} out of range", state_raw)))?;
        let sprite_raw = r.read_u32("mobj.sprite")?;
        let sprite = sprite_from_index(sprite_raw)
            .ok_or_else(|| SaveError::new("mobj.sprite", format!("sprite index {} out of range", sprite_raw)))?;
        let frame = r.read_u32("mobj.frame")?;
        let tics = r.read_i32("mobj.tics")?;
        let x = Fixed(r.read_i32("mobj.x")?);
        let y = Fixed(r.read_i32("mobj.y")?);
        let z = Fixed(r.read_i32("mobj.z")?);
        let angle = r.read_u32("mobj.angle")?;
        let momx = Fixed(r.read_i32("mobj.momx")?);
        let momy = Fixed(r.read_i32("mobj.momy")?);
        let momz = Fixed(r.read_i32("mobj.momz")?);
        let floorz = Fixed(r.read_i32("mobj.floorz")?);
        let ceilingz = Fixed(r.read_i32("mobj.ceilingz")?);
        let subsector = r.read_u32("mobj.subsector")? as usize;
        let radius = Fixed(r.read_i32("mobj.radius")?);
        let height = Fixed(r.read_i32("mobj.height")?);
        let flags = r.read_u32("mobj.flags")?;
        let health = r.read_i32("mobj.health")?;
        let movedir = r.read_u8("mobj.movedir")?;
        if movedir > 8 {
            return fail("mobj.movedir", format!("movedir {} out of range", movedir));
        }
        let movecount = r.read_i32("mobj.movecount")?;
        let reactiontime = r.read_i32("mobj.reactiontime")?;
        let threshold = r.read_i32("mobj.threshold")?;
        let lastlook = r.read_u8("mobj.lastlook")?;
        let target = read_target_ref(r, "mobj.target")?;
        let tracer = read_target_ref(r, "mobj.tracer")?;
        let bprev = read_block_link(r, "mobj.bprev")?;
        let bnext = read_block_link(r, "mobj.bnext")?;
        let sprev = read_mobj_link(r, "mobj.sprev")?;
        let snext = read_mobj_link(r, "mobj.snext")?;
        let is_voodoo_doll = read_bool_u8(r, "mobj.is_voodoo_doll")?;
        let spawnpoint = read_spawnpoint_ext(r, "mobj.spawnpoint")?;
        let anim_frame = r.read_u8("mobj.anim_frame")?;
        let anim_tics = r.read_i16("mobj.anim_tics")?;
        let exploding = read_bool_u8(r, "mobj.exploding")?;
        let active = read_bool_u8(r, "mobj.active")?;
        mobjs.push(Mobj {
            doomednum,
            mobj_type,
            state,
            sprite,
            frame,
            tics,
            x,
            y,
            z,
            angle,
            momx,
            momy,
            momz,
            floorz,
            ceilingz,
            subsector,
            radius,
            height,
            flags,
            health,
            friction: crate::boom::ORIG_FRICTION,
            movefactor: crate::boom::ORIG_FRICTION_FACTOR,
            movedir,
            movecount,
            reactiontime,
            threshold,
            lastlook,
            target,
            lastenemy: None,
            tracer,
            bprev,
            bnext,
            sprev,
            snext,
            is_voodoo_doll,
            spawnpoint,
            anim_frame,
            anim_tics,
            exploding,
            active,
        });
    }
    let block_count = read_u32_count(r, 1, "mobjs.blocklinks")?;
    let mut blocklinks = Vec::with_capacity(block_count);
    for _ in 0..block_count {
        blocklinks.push(read_block_link(r, "mobjs.blocklink")?);
    }
    let player_bprev = read_block_link(r, "mobjs.player_bprev")?;
    let player_bnext = read_block_link(r, "mobjs.player_bnext")?;
    let player_bidx = read_opt_index_u32(r, "mobjs.player_bidx")?;
    Ok(ParsedMobjs {
        mobjs,
        blocklinks,
        player_bprev,
        player_bnext,
        player_bidx,
    })
}

struct ParsedSpecials {
    doors: Vec<DoorThinker>,
    floors: Vec<FloorThinker>,
    plats: Vec<PlatThinker>,
    ceilings: Vec<CeilingThinker>,
    lights: Vec<LightThinker>,
}

fn read_specials_section(r: &mut Reader<'_>, allow_boom: bool) -> SaveResult<ParsedSpecials> {
    let door_count = read_u32_count(r, 20, "specials.doors")?;
    let mut doors = Vec::with_capacity(door_count);
    for _ in 0..door_count {
        doors.push(DoorThinker {
            sector: r.read_u32("door.sector")? as usize,
            door_type: door_type_from_wire(r.read_u32("door.type")? as i32, allow_boom)?,
            top_height: Fixed(r.read_i32("door.top_height")?),
            speed: Fixed(r.read_i32("door.speed")?),
            direction: r.read_i32("door.direction")?,
            top_wait: r.read_i32("door.top_wait")?,
            top_countdown: r.read_i32("door.top_countdown")?,
            active: read_bool_u8(r, "door.active")?,
            line: None,
        });
    }
    let floor_count = read_u32_count(r, 20, "specials.floors")?;
    let mut floors = Vec::with_capacity(floor_count);
    for _ in 0..floor_count {
        floors.push(FloorThinker {
            sector: r.read_u32("floor.sector")? as usize,
            floor_type: floor_type_from_wire(r.read_u32("floor.type")? as i32, allow_boom)?,
            crush: crush_native_from_wire(r.read_u8("floor.crush")?, "floor.crush")?,
            direction: r.read_i32("floor.direction")?,
            speed: Fixed(r.read_i32("floor.speed")?),
            dest_height: Fixed(r.read_i32("floor.dest_height")?),
            new_special: r.read_i16("floor.new_special")?,
            new_oldspecial: 0,
            texture: read_name8_ext(r, "floor.texture")?,
            active: read_bool_u8(r, "floor.active")?,
        });
    }
    let plat_count = read_u32_count(r, 20, "specials.plats")?;
    let mut plats = Vec::with_capacity(plat_count);
    for _ in 0..plat_count {
        plats.push(PlatThinker {
            sector: r.read_u32("plat.sector")? as usize,
            plat_type: plat_type_from_wire(r.read_u32("plat.type")? as i32, allow_boom)?,
            status: plat_status_from_wire(r.read_u32("plat.status")? as i32, "plat.status")?,
            old_status: plat_status_from_wire(r.read_u32("plat.old_status")? as i32, "plat.old_status")?,
            speed: Fixed(r.read_i32("plat.speed")?),
            low: Fixed(r.read_i32("plat.low")?),
            high: Fixed(r.read_i32("plat.high")?),
            wait: r.read_i32("plat.wait")?,
            count: r.read_i32("plat.count")?,
            crush: read_bool_u8(r, "plat.crush")?,
            tag: r.read_i16("plat.tag")?,
            active: read_bool_u8(r, "plat.active")?,
        });
    }
    let ceiling_count = read_u32_count(r, 20, "specials.ceilings")?;
    let mut ceilings = Vec::with_capacity(ceiling_count);
    for _ in 0..ceiling_count {
        let sector = r.read_u32("ceiling.sector")? as usize;
        let ceiling_type = ceiling_type_from_wire(r.read_u32("ceiling.type")? as i32, allow_boom)?;
        let bottom_height = Fixed(r.read_i32("ceiling.bottom_height")?);
        let top_height = Fixed(r.read_i32("ceiling.top_height")?);
        let speed = Fixed(r.read_i32("ceiling.speed")?);
        let crush = read_bool_u8(r, "ceiling.crush")?;
        let direction = r.read_i32("ceiling.direction")?;
        let old_direction = r.read_i32("ceiling.old_direction")?;
        ceilings.push(CeilingThinker {
            sector,
            ceiling_type,
            bottom_height,
            top_height,
            speed,
            old_speed: speed,
            crush,
            direction,
            old_direction,
            new_special: 0,
            new_oldspecial: 0,
            texture: [0; 8],
            tag: r.read_i16("ceiling.tag")?,
            active: read_bool_u8(r, "ceiling.active")?,
        });
    }
    let light_count = read_u32_count(r, 1, "specials.lights")?;
    let mut lights = Vec::with_capacity(light_count.min(1024));
    for _ in 0..light_count {
        let tag = r.read_u8("light.tag")?;
        let light = match tag {
            0 => LightThinker::FireFlicker {
                sector: r.read_u32("light.sector")? as usize,
                count: r.read_i32("light.count")?,
                maxlight: r.read_i16("light.maxlight")?,
                minlight: r.read_i16("light.minlight")?,
            },
            1 => LightThinker::LightFlash {
                sector: r.read_u32("light.sector")? as usize,
                count: r.read_i32("light.count")?,
                maxlight: r.read_i16("light.maxlight")?,
                minlight: r.read_i16("light.minlight")?,
                maxtime: r.read_i32("light.maxtime")?,
                mintime: r.read_i32("light.mintime")?,
            },
            2 => LightThinker::StrobeFlash {
                sector: r.read_u32("light.sector")? as usize,
                count: r.read_i32("light.count")?,
                minlight: r.read_i16("light.minlight")?,
                maxlight: r.read_i16("light.maxlight")?,
                darktime: r.read_i32("light.darktime")?,
                brighttime: r.read_i32("light.brighttime")?,
            },
            3 => LightThinker::Glow {
                sector: r.read_u32("light.sector")? as usize,
                minlight: r.read_i16("light.minlight")?,
                maxlight: r.read_i16("light.maxlight")?,
                direction: r.read_i8("light.direction")?,
            },
            _ => return fail("light.tag", format!("unknown light tag {}", tag)),
        };
        lights.push(light);
    }
    Ok(ParsedSpecials {
        doors,
        floors,
        plats,
        ceilings,
        lights,
    })
}

fn read_buttons_section(r: &mut Reader<'_>) -> SaveResult<Vec<Button>> {
    let count = read_u32_count(r, 17, "buttons.count")?;
    if count > MAXBUTTONS {
        return fail("buttons.count", format!("button count {} exceeds MAXBUTTONS {}", count, MAXBUTTONS));
    }
    let mut buttons = Vec::with_capacity(count);
    for _ in 0..count {
        buttons.push(Button {
            line: r.read_u32("button.line")? as usize,
            where_tex: switch_where_from_wire(r.read_u8("button.where")?, "button.where")?,
            orig_tex: read_name8_ext(r, "button.orig_tex")?,
            timer: r.read_i32("button.timer")?,
        });
    }
    Ok(buttons)
}

struct ParsedQueues {
    brain_targets: Vec<usize>,
    brain_target_on: usize,
    brain_easy: bool,
    bodyque: [Option<usize>; BODYQUESIZE],
    bodyqueslot: usize,
    itemrespawnque: [Option<ItemRespawnEntry>; ITEMQUESIZE],
    iquehead: usize,
    iquetail: usize,
    level_timer_tics: Option<i32>,
    next_synthetic_origin_id: u32,
}

fn read_queues_section(r: &mut Reader<'_>) -> SaveResult<ParsedQueues> {
    let next_synthetic_origin_id = r.read_u32("queues.next_origin")?;
    let bt_count = read_u32_count(r, 4, "queues.brain_targets")?;
    let mut brain_targets = Vec::with_capacity(bt_count);
    for _ in 0..bt_count {
        brain_targets.push(r.read_u32("queues.brain_target")? as usize);
    }
    let brain_target_on = r.read_u32("queues.brain_target_on")? as usize;
    let brain_easy = read_bool_u8(r, "queues.brain_easy")?;
    let mut bodyque = [None; BODYQUESIZE];
    for slot in &mut bodyque {
        *slot = read_opt_index_u32(r, "queues.bodyque")?;
    }
    let bodyqueslot = r.read_u32("queues.bodyqueslot")? as usize;
    let mut itemrespawnque = [None; ITEMQUESIZE];
    for slot in &mut itemrespawnque {
        if read_bool_u8(r, "queues.itemrespawn.present")? {
            let spawnpoint = read_spawnpoint_ext(r, "queues.itemrespawn.spawnpoint")?;
            let time = r.read_i32("queues.itemrespawn.time")?;
            *slot = Some(ItemRespawnEntry { spawnpoint, time });
        }
    }
    let iquehead = r.read_u32("queues.iquehead")? as usize;
    let iquetail = r.read_u32("queues.iquetail")? as usize;
    let level_timer_tics = if read_bool_u8(r, "queues.timer.present")? {
        Some(r.read_i32("queues.timer.value")?)
    } else {
        None
    };
    Ok(ParsedQueues {
        brain_targets,
        brain_target_on,
        brain_easy,
        bodyque,
        bodyqueslot,
        itemrespawnque,
        iquehead,
        iquetail,
        level_timer_tics,
        next_synthetic_origin_id,
    })
}

struct ParsedHybrids {
    missiles: Vec<Missile>,
    puffs: Vec<Puff>,
    teleport_fogs: Vec<TeleportFog>,
}

fn read_hybrids_section(r: &mut Reader<'_>) -> SaveResult<ParsedHybrids> {
    let missile_count = read_u32_count(r, 32, "hybrids.missiles")?;
    let mut missiles = Vec::with_capacity(missile_count);
    for _ in 0..missile_count {
        missiles.push(Missile {
            kind: missile_kind_from_wire(r.read_u8("missile.kind")?, "missile.kind")?,
            x: Fixed(r.read_i32("missile.x")?),
            y: Fixed(r.read_i32("missile.y")?),
            z: Fixed(r.read_i32("missile.z")?),
            angle: r.read_u32("missile.angle")?,
            momx: Fixed(r.read_i32("missile.momx")?),
            momy: Fixed(r.read_i32("missile.momy")?),
            momz: Fixed(r.read_i32("missile.momz")?),
            radius: Fixed(r.read_i32("missile.radius")?),
            height: Fixed(r.read_i32("missile.height")?),
            floorz: Fixed(r.read_i32("missile.floorz")?),
            ceilingz: Fixed(r.read_i32("missile.ceilingz")?),
            splash: read_bool_u8(r, "missile.splash")?,
            exploding: read_bool_u8(r, "missile.exploding")?,
            anim_frame: r.read_u8("missile.anim_frame")?,
            anim_tics: r.read_i16("missile.anim_tics")?,
            active: read_bool_u8(r, "missile.active")?,
            origin_id: r.read_u32("missile.origin_id")?,
        });
    }
    let puff_count = read_u32_count(r, 12, "hybrids.puffs")?;
    let mut puffs = Vec::with_capacity(puff_count);
    for _ in 0..puff_count {
        puffs.push(Puff {
            x: Fixed(r.read_i32("puff.x")?),
            y: Fixed(r.read_i32("puff.y")?),
            z: Fixed(r.read_i32("puff.z")?),
            momz: Fixed(r.read_i32("puff.momz")?),
            frame: r.read_u8("puff.frame")?,
            tics: r.read_i16("puff.tics")?,
            active: read_bool_u8(r, "puff.active")?,
        });
    }
    let fog_count = read_u32_count(r, 12, "hybrids.fogs")?;
    let mut teleport_fogs = Vec::with_capacity(fog_count);
    for _ in 0..fog_count {
        teleport_fogs.push(TeleportFog {
            x: Fixed(r.read_i32("fog.x")?),
            y: Fixed(r.read_i32("fog.y")?),
            z: Fixed(r.read_i32("fog.z")?),
            step: r.read_u8("fog.step")?,
            tics: r.read_i16("fog.tics")?,
            active: read_bool_u8(r, "fog.active")?,
            origin_id: r.read_u32("fog.origin_id")?,
        });
    }
    Ok(ParsedHybrids {
        missiles,
        puffs,
        teleport_fogs,
    })
}

fn block_cell_for(base: &Level, x: Fixed, y: Fixed) -> Option<usize> {
    if base.blockmap.width <= 0 || base.blockmap.height <= 0 {
        return None;
    }
    let bx = (x.0 - base.blockmap.orgx.0) >> MAPBLOCKSHIFT;
    let by = (y.0 - base.blockmap.orgy.0) >> MAPBLOCKSHIFT;
    if bx < 0 || by < 0 || bx >= base.blockmap.width || by >= base.blockmap.height {
        return None;
    }
    let w = base.blockmap.width as usize;
    let h = base.blockmap.height as usize;
    let bidx = (by as usize).checked_mul(w)?.checked_add(bx as usize)?;
    if bidx < w.checked_mul(h)? && bidx < base.blocklinks.len() {
        Some(bidx)
    } else {
        None
    }
}

fn validate_native_target_ref(
    target: Option<TargetRef>,
    mobj_count: usize,
    context: &'static str,
) -> SaveResult<()> {
    match target {
        None => Ok(()),
        Some(TargetRef::Player(pi)) => {
            if pi != 0 {
                return fail(context, format!("unsupported player target ref {}", pi));
            }
            Ok(())
        }
        Some(TargetRef::Mobj(idx)) => {
            if idx >= mobj_count {
                return fail(
                    context,
                    format!("mobj target ref {} out of range {}", idx, mobj_count),
                );
            }
            Ok(())
        }
    }
}

fn light_sector(l: &LightThinker) -> usize {
    match *l {
        LightThinker::FireFlicker { sector, .. }
        | LightThinker::LightFlash { sector, .. }
        | LightThinker::StrobeFlash { sector, .. }
        | LightThinker::Glow { sector, .. } => sector,
    }
}

fn validate_boom_touch(
    touch: &BoomTouching,
    n_sectors: usize,
    n_mobjs: usize,
) -> SaveResult<()> {
    if touch.sector_heads.len() != n_sectors {
        return fail(
            "native.boom.touch.sector_heads",
            format!(
                "sector_heads length {} does not match sectors {}",
                touch.sector_heads.len(),
                n_sectors
            ),
        );
    }
    if touch.thing_heads.len() > n_mobjs {
        return fail(
            "native.boom.touch.thing_heads",
            format!(
                "thing_heads length {} exceeds mobjs {}",
                touch.thing_heads.len(),
                n_mobjs
            ),
        );
    }
    let n_nodes = touch.nodes.len();
    let mut is_free = vec![false; n_nodes];
    let mut free_seen = vec![false; n_nodes];
    for &ni in &touch.free {
        if ni >= n_nodes {
            return fail(
                "native.boom.touch.free",
                format!("free node index {} out of range {}", ni, n_nodes),
            );
        }
        if free_seen[ni] {
            return fail(
                "native.boom.touch.free",
                format!("duplicate free node index {}", ni),
            );
        }
        free_seen[ni] = true;
        is_free[ni] = true;
    }

    let mut in_actor_list = vec![false; n_nodes];
    let mut in_sector_list = vec![false; n_nodes];

    let check_node_common = |ni: usize, want_actor: Option<BoomSecActor>| -> SaveResult<()> {
        if ni >= n_nodes {
            return fail(
                "native.boom.touch.nodes",
                format!("node index {} out of range {}", ni, n_nodes),
            );
        }
        let node = &touch.nodes[ni];
        if node.sector >= n_sectors {
            return fail(
                "native.boom.touch.nodes",
                format!(
                    "node {} sector {} out of range {}",
                    ni, node.sector, n_sectors
                ),
            );
        }
        match node.actor {
            BoomSecActor::Mobj(idx) => {
                if idx >= n_mobjs {
                    return fail(
                        "native.boom.touch.nodes",
                        format!("node {} mobj actor {} out of range {}", ni, idx, n_mobjs),
                    );
                }
            }
            BoomSecActor::Player(pi) => {
                if pi != 0 {
                    return fail(
                        "native.boom.touch.nodes",
                        format!("node {} unsupported player actor {}", ni, pi),
                    );
                }
            }
        }
        if let Some(want) = want_actor {
            if node.actor != want {
                return fail(
                    "native.boom.touch.nodes",
                    format!("node {} actor does not match its actor list head", ni),
                );
            }
        }
        Ok(())
    };

    // Walk every actor thread (thing_heads + player_heads).
    let mut walk_actor = |actor: BoomSecActor, head: Option<usize>| -> SaveResult<()> {
        let mut prev: Option<usize> = None;
        let mut cur = head;
        let mut steps = 0usize;
        while let Some(ni) = cur {
            check_node_common(ni, Some(actor))?;
            if is_free[ni] {
                return fail(
                    "native.boom.touch.nodes",
                    format!("free node {} is linked in actor list", ni),
                );
            }
            if in_actor_list[ni] {
                return fail(
                    "native.boom.touch.nodes",
                    format!("node {} appears more than once in actor lists", ni),
                );
            }
            let node = &touch.nodes[ni];
            if node.tprev != prev {
                return fail(
                    "native.boom.touch.nodes",
                    format!("node {} tprev mismatch", ni),
                );
            }
            in_actor_list[ni] = true;
            prev = Some(ni);
            cur = node.tnext;
            steps += 1;
            if steps > n_nodes {
                return fail(
                    "native.boom.touch.nodes",
                    "cycle in boom touch actor list",
                );
            }
        }
        Ok(())
    };
    for (idx, &head) in touch.thing_heads.iter().enumerate() {
        if let Some(ni) = head {
            if ni >= n_nodes {
                return fail(
                    "native.boom.touch.thing_heads",
                    format!("thing head {} node {} out of range", idx, ni),
                );
            }
            walk_actor(BoomSecActor::Mobj(idx), Some(ni))?;
        }
    }
    for (pi, &head) in touch.player_heads.iter().enumerate() {
        if pi != 0 && head.is_some() {
            return fail(
                "native.boom.touch.player_heads",
                format!("unsupported player {} touch head", pi),
            );
        }
        if let Some(ni) = head {
            if ni >= n_nodes {
                return fail(
                    "native.boom.touch.player_heads",
                    format!("player head {} node {} out of range", pi, ni),
                );
            }
            walk_actor(BoomSecActor::Player(pi), Some(ni))?;
        }
    }
    for (sec, &head) in touch.sector_heads.iter().enumerate() {
        let mut prev: Option<usize> = None;
        let mut cur = head;
        let mut steps = 0usize;
        while let Some(ni) = cur {
            if ni >= n_nodes {
                return fail(
                    "native.boom.touch.sector_heads",
                    format!("sector {} head node {} out of range", sec, ni),
                );
            }
            if is_free[ni] {
                return fail(
                    "native.boom.touch.nodes",
                    format!("free node {} is linked in sector list", ni),
                );
            }
            if in_sector_list[ni] {
                return fail(
                    "native.boom.touch.nodes",
                    format!("node {} appears more than once in sector lists", ni),
                );
            }
            let node = &touch.nodes[ni];
            if node.sector != sec {
                return fail(
                    "native.boom.touch.nodes",
                    format!(
                        "node {} sector {} linked in sector {} list",
                        ni, node.sector, sec
                    ),
                );
            }
            if node.sprev != prev {
                return fail(
                    "native.boom.touch.nodes",
                    format!("node {} sprev mismatch", ni),
                );
            }
            in_sector_list[ni] = true;
            prev = Some(ni);
            cur = node.snext;
            steps += 1;
            if steps > n_nodes {
                return fail(
                    "native.boom.touch.nodes",
                    "cycle in boom touch sector list",
                );
            }
        }
    }
    for ni in 0..n_nodes {
        if is_free[ni] {
            if in_actor_list[ni] || in_sector_list[ni] {
                return fail(
                    "native.boom.touch.nodes",
                    format!("free node {} is still linked", ni),
                );
            }
        } else if !in_actor_list[ni] || !in_sector_list[ni] {
            return fail(
                "native.boom.touch.nodes",
                format!("allocated node {} is not linked on both threads", ni),
            );
        }
    }
    Ok(())
}

/// Validate a native extension structurally before encoding or applying it.
/// `base` is either the live level (encode) or the freshly loaded base map
/// (decode/apply); immutable map geometry is cross-checked by fingerprint.
fn validate_native_extension(
    ext: &NativeExtension,
    base: &Level,
    wad: &VanillaWadTables,
    core: Option<&VanillaSave>,
) -> SaveResult<()> {
    let s = &ext.session;
    if s.wad_num_lumps != wad.wad_num_lumps() || s.wad_fingerprint != wad.wad_fingerprint() {
        return fail(
            "native.session.wad",
            format!(
                "WAD identity mismatch: save lumps={} fp={:016x}, current lumps={} fp={:016x}",
                s.wad_num_lumps,
                s.wad_fingerprint,
                wad.wad_num_lumps(),
                wad.wad_fingerprint()
            ),
        );
    }
    let current_map_fp = map_fingerprint(base);
    if s.map_fingerprint != current_map_fp {
        return fail(
            "native.session.map",
            format!(
                "map identity mismatch: save fp={:016x}, current fp={:016x}",
                s.map_fingerprint, current_map_fp
            ),
        );
    }
    // DeH/BEX identity (version 2+; legacy v1 decodes as inactive/0 = vanilla).
    // The fingerprint covers the applied patch stack bytes/order, while the
    // staging level was built from the active tables, so mismatches are refused
    // before any mutation. `native.session.deh` is user-visible in the app.
    if !s.deh_active && s.deh_fingerprint != 0 {
        return fail(
            "native.session.deh",
            format!(
                "malformed DeH identity in save: inactive with fingerprint {:016x}",
                s.deh_fingerprint
            ),
        );
    }
    if s.deh_active && s.deh_fingerprint == 0 {
        return fail(
            "native.session.deh",
            "malformed DeH identity in save: active with zero fingerprint",
        );
    }
    if s.deh_active != base.tables.deh_active
        || s.deh_fingerprint != base.tables.deh_fingerprint
    {
        return fail(
            "native.session.deh",
            format!(
                "DeHackEd/BEX identity mismatch: save active={} fp={:016x}, current active={} fp={:016x}; load requires the same DeH/BEX patches in the same stack and order",
                s.deh_active,
                s.deh_fingerprint,
                base.tables.deh_active,
                base.tables.deh_fingerprint
            ),
        );
    }
    if s.skill > 4 || s.episode == 0 || s.map == 0 {
        return fail(
            "native.session",
            format!("invalid skill/episode/map {}/{}/{}", s.skill, s.episode, s.map),
        );
    }
    if s.skill != base.skill || s.episode != base.episode || s.map != base.map {
        return fail(
            "native.session",
            format!(
                "session skill/episode/map {}/{}/{} does not match base {}/{}/{}",
                s.skill, s.episode, s.map, base.skill, base.episode, base.map
            ),
        );
    }
    if s.netgame
        || s.deathmatch != 0
        || s.consoleplayer != 0
        || s.playeringame != [true, false, false, false]
    {
        return fail(
            "native.session",
            "native saves are single-player only (netgame/deathmatch/extra players rejected)",
        );
    }
    if s.compat_bits != base.compat.bits() {
        return fail(
            "native.session.compat",
            format!(
                "compat bits 0x{:08x} do not match base level 0x{:08x}",
                s.compat_bits,
                base.compat.bits()
            ),
        );
    }
    if s.level_time < 0 || s.game_time < 0 {
        return fail(
            "native.session.time",
            format!("negative level_time/game_time {}/{}", s.level_time, s.game_time),
        );
    }
    if s.mirror_mobj.iter().any(|m| m.is_some()) || s.has_pbody.iter().any(|b| *b) {
        return fail(
            "native.session.players",
            "single-player native save cannot carry multiplayer mirrors/bodies",
        );
    }
    if let Some(core) = core {
        let h = &core.header;
        if h.skill != s.skill
            || h.episode != s.episode
            || h.map != s.map
            || h.playeringame != [true, false, false, false]
        {
            return fail("native.session", "extension header disagrees with Vanilla core header");
        }
        if core.player.didsecret != s.didsecret {
            return fail(
                "native.session.didsecret",
                format!(
                    "Vanilla core player.didsecret {} disagrees with extension session.didsecret {}",
                    core.player.didsecret, s.didsecret
                ),
            );
        }
        let truncated = ((s.level_time as u32) & 0x00ff_ffff) as i32;
        if h.level_time != truncated {
            return fail(
                "native.session.time",
                format!(
                    "Vanilla core leveltime {} does not match 24-bit truncation {} of native {}",
                    h.level_time, truncated, s.level_time
                ),
            );
        }
    }

    let n_sectors = base.sectors.len();
    let n_mobjs = ext.mobjs.len();
    if ext.sectors.len() != n_sectors
        || ext.sides.len() != base.sides.len()
        || ext.lines.len() != base.lines.len()
    {
        return fail(
            "native.world",
            format!(
                "world geometry count mismatch: save sectors/sides/lines {}/{}/{}, base {}/{}/{}",
                ext.sectors.len(),
                ext.sides.len(),
                ext.lines.len(),
                base.sectors.len(),
                base.sides.len(),
                base.lines.len()
            ),
        );
    }
    if ext.blocklinks.len() != base.blocklinks.len() {
        return fail(
            "native.mobjs.blocklinks",
            format!(
                "blocklinks length {} does not match base blockmap {}",
                ext.blocklinks.len(),
                base.blocklinks.len()
            ),
        );
    }
    let boom_base = base.compat.contains(CompatFlags::BOOM_BASE);
    if boom_base != ext.boom.is_some() {
        return fail(
            "native.version",
            if boom_base {
                "Boom (cl9) native save is missing the BOOM section"
            } else {
                "BOOM section present on non-Boom base"
            },
        );
    }
    if let Some(boom) = &ext.boom {
        if boom.state.is_shareware != base.boom.is_shareware {
            return fail(
                "native.boom.shareware",
                format!(
                    "Boom shareware flag {} disagrees with host base {}",
                    boom.state.is_shareware, base.boom.is_shareware
                ),
            );
        }
        if !(0..=255).contains(&boom.state.rng.rndindex)
            || !(0..=255).contains(&boom.state.rng.prndindex)
        {
            return fail(
                "native.boom.rng",
                format!(
                    "Boom RNG indices out of range ({}, {})",
                    boom.state.rng.rndindex, boom.state.rng.prndindex
                ),
            );
        }
        let n_sectors_i32 = i32::try_from(n_sectors).unwrap_or(i32::MAX);
        for (i, sec) in ext.sectors.iter().enumerate() {
            if sec.prev_sec < -1 || sec.prev_sec >= n_sectors_i32 {
                return fail(
                    "native.boom.sector.prev_sec",
                    format!("sector {} prev_sec {} out of range", i, sec.prev_sec),
                );
            }
            if sec.next_sec < -1 || sec.next_sec >= n_sectors_i32 {
                return fail(
                    "native.boom.sector.next_sec",
                    format!("sector {} next_sec {} out of range", i, sec.next_sec),
                );
            }
            if let Some(hs) = sec.heightsec {
                if hs >= n_sectors {
                    return fail(
                        "native.boom.sector.heightsec",
                        format!("sector {} heightsec {} out of range", i, hs),
                    );
                }
            }
            if let Some(ls) = sec.floorlightsec {
                if ls >= n_sectors {
                    return fail(
                        "native.boom.sector.floorlightsec",
                        format!("sector {} floorlightsec {} out of range", i, ls),
                    );
                }
            }
            if let Some(ls) = sec.ceilinglightsec {
                if ls >= n_sectors {
                    return fail(
                        "native.boom.sector.ceilinglightsec",
                        format!("sector {} ceilinglightsec {} out of range", i, ls),
                    );
                }
            }
            if sec.bottommap < 0 || sec.midmap < 0 || sec.topmap < 0 {
                return fail(
                    "native.boom.sector.colormap",
                    format!(
                        "sector {} negative colormap {}/{}/{}",
                        i, sec.bottommap, sec.midmap, sec.topmap
                    ),
                );
            }
        }
        for (i, m) in ext.mobjs.iter().enumerate() {
            validate_native_target_ref(m.lastenemy, n_mobjs, "native.boom.mobj.lastenemy")?;
            let _ = i;
        }
        for (i, e) in boom.elevators.iter().enumerate() {
            if e.sector >= n_sectors {
                return fail(
                    "native.boom.elevator",
                    format!("elevator {} sector {} out of range", i, e.sector),
                );
            }
        }
        for (i, f) in boom.friction_thinkers.iter().enumerate() {
            if f.sector >= n_sectors {
                return fail(
                    "native.boom.friction",
                    format!("friction thinker {} sector {} out of range", i, f.sector),
                );
            }
        }
        for (i, s) in boom.scrollers.iter().enumerate() {
            if let Some(c) = s.control {
                if c >= n_sectors {
                    return fail(
                        "native.boom.scroll",
                        format!("scroller {} control sector {} out of range", i, c),
                    );
                }
            }
            let max = match s.scroll_type {
                ScrollType::Side => base.sides.len(),
                ScrollType::Floor
                | ScrollType::Ceiling
                | ScrollType::Carry
                | ScrollType::CarryCeiling => n_sectors,
            };
            if s.affectee >= max {
                return fail(
                    "native.boom.scroll",
                    format!(
                        "scroller {} affectee {} out of range {}",
                        i, s.affectee, max
                    ),
                );
            }
        }
        for (i, p) in boom.pushers.iter().enumerate() {
            if let Some(src) = p.source {
                if src >= n_mobjs {
                    return fail(
                        "native.boom.pusher",
                        format!("pusher {} source {} out of range", i, src),
                    );
                }
            }
            if p.sector >= n_sectors {
                return fail(
                    "native.boom.pusher",
                    format!("pusher {} sector {} out of range", i, p.sector),
                );
            }
        }
        for (i, d) in ext.doors.iter().enumerate() {
            if let Some(li) = d.line {
                if li >= base.lines.len() {
                    return fail(
                        "native.boom.door_line",
                        format!(
                            "door {} activating line {} out of range {}",
                            i,
                            li,
                            base.lines.len()
                        ),
                    );
                }
            }
        }
        validate_boom_touch(&boom.touch, n_sectors, n_mobjs)?;
    }
    for sec in &ext.sectors {
        if sec.ceiling_is_sky != crate::level::is_sky_flat(&sec.ceiling_pic) {
            return fail(
                "native.world.sector",
                "ceiling_is_sky disagrees with ceiling_pic sky identity",
            );
        }
        validate_native_target_ref(sec.soundtarget, n_mobjs, "native.world.soundtarget")?;
        if let Some(idx) = sec.thinglist {
            if idx >= n_mobjs {
                return fail(
                    "native.world.thinglist",
                    format!("sector thinglist head {} out of range {}", idx, n_mobjs),
                );
            }
        }
    }

    // --- Player ---
    let p = &ext.player;
    if p.player_index != 0 {
        return fail("native.player", format!("player_index {} must be 0", p.player_index));
    }
    if p.weapons.ready_weapon > 8 {
        return fail(
            "native.player.readyweapon",
            format!("invalid ready weapon {}", p.weapons.ready_weapon),
        );
    }
    if p.weapons.pending_weapon > WP_NOCHANGE {
        return fail(
            "native.player.pendingweapon",
            format!("invalid pending weapon {}", p.weapons.pending_weapon),
        );
    }
    if let Some(ti) = p.thing_idx {
        if ti >= n_mobjs {
            return fail(
                "native.player.thing_idx",
                format!("thing_idx {} out of range {}", ti, n_mobjs),
            );
        }
    }
    validate_native_target_ref(p.attacker, n_mobjs, "native.player.attacker")?;
    let _ = message_to_wire(p.message)?;
    let _ = psprite_native_encode(p.weapons.ps_state, p.weapons.ready_weapon)?;
    let _ = flash_native_encode(p.weapons.flash_state)?;
    if p.health < 0 || p.armorpoints < 0 {
        return fail(
            "native.player.health",
            format!("negative health/armor {}/{}", p.health, p.armorpoints),
        );
    }
    if !(0..=2).contains(&p.armortype) {
        return fail(
            "native.player.armortype",
            format!("armortype {} out of range 0..=2", p.armortype),
        );
    }
    for (name, v) in [
        ("invulnerability", p.invulnerability_tics),
        ("strength", p.strength_tics),
        ("invisibility", p.invisibility_tics),
        ("ironfeet", p.ironfeet_tics),
        ("allmap", p.allmap_tics),
        ("infrared", p.infrared_tics),
    ] {
        if v < 0 {
            return fail(
                "native.player.powers",
                format!("negative {} power timer {}", name, v),
            );
        }
    }
    for a in p.weapons.ammo {
        if a < 0 {
            return fail("native.player.ammo", format!("negative ammo {}", a));
        }
    }
    for a in p.weapons.max_ammo {
        if a < 0 {
            return fail("native.player.maxammo", format!("negative max ammo {}", a));
        }
    }
    for (name, v) in [
        ("item_count", p.item_count),
        ("secret_count", p.secret_count),
        ("kill_count", p.kill_count),
    ] {
        if v > i32::MAX as u32 {
            return fail(
                "native.player.stats",
                format!("{} {} exceeds i32", name, v),
            );
        }
    }
    if !(0..=32).contains(&p.extralight) {
        return fail(
            "native.player.extralight",
            format!("extralight {} out of range 0..=32", p.extralight),
        );
    }
    if !(0..=32).contains(&p.fixedcolormap) {
        return fail(
            "native.player.fixedcolormap",
            format!("fixedcolormap {} out of range 0..=32", p.fixedcolormap),
        );
    }
    if !(0..=3).contains(&p.colormap) {
        return fail(
            "native.player.colormap",
            format!("colormap {} out of range 0..=3", p.colormap),
        );
    }
    if p.weapons.ps_tics < -1 {
        return fail(
            "native.player.psprite.tics",
            format!("psprite tics {} < -1", p.weapons.ps_tics),
        );
    }
    if p.weapons.flash_tics < -1 {
        return fail(
            "native.player.flash.tics",
            format!("flash tics {} < -1", p.weapons.flash_tics),
        );
    }
    if p.viewheight.0 < 0 || p.viewheight.0 > 64 * FRACUNIT {
        return fail(
            "native.player.viewheight",
            format!("viewheight {} out of range", p.viewheight.0),
        );
    }
    if s.killcount != p.kill_count {
        return fail(
            "native.stats.killcount",
            format!(
                "session killcount {} disagrees with player kill_count {}",
                s.killcount, p.kill_count
            ),
        );
    }

    // --- Mobjs, refs, sector lists, blockmap lists ---
    for (i, m) in ext.mobjs.iter().enumerate() {
        if m.subsector >= base.subsectors.len() {
            return fail(
                "native.mobj.subsector",
                format!(
                    "mobj {} subsector {} out of range {}",
                    i,
                    m.subsector,
                    base.subsectors.len()
                ),
            );
        }
        if m.movedir > 8 {
            return fail(
                "native.mobj.movedir",
                format!("mobj {} movedir {} out of range", i, m.movedir),
            );
        }
        validate_native_target_ref(m.target, n_mobjs, "native.mobj.target")?;
        validate_native_target_ref(m.tracer, n_mobjs, "native.mobj.tracer")?;
        if m.active {
            let expected_subsector = base.point_in_subsector(m.x, m.y);
            if m.subsector != expected_subsector {
                return fail(
                    "native.mobj.subsector",
                    format!(
                        "active mobj {} at ({},{}) has subsector {} but coordinates map to {}",
                        i, m.x.0, m.y.0, m.subsector, expected_subsector
                    ),
                );
            }
        }
    }

    let mut in_sector = vec![false; n_mobjs];
    for (si, srec) in ext.sectors.iter().enumerate() {
        let mut prev: Option<usize> = None;
        let mut cur = srec.thinglist;
        let mut steps = 0usize;
        while let Some(idx) = cur {
            if idx >= n_mobjs {
                return fail(
                    "native.world.thinglist",
                    format!("sector {} thinglist index {} out of range {}", si, idx, n_mobjs),
                );
            }
            if in_sector[idx] {
                return fail(
                    "native.world.thinglist",
                    format!("sector {} thinglist cycle/duplicate at mobj {}", si, idx),
                );
            }
            let m = &ext.mobjs[idx];
            if !m.active {
                return fail(
                    "native.world.thinglist",
                    format!("sector {} thinglist links inactive mobj {}", si, idx),
                );
            }
            if (m.flags & MF_NOSECTOR) != 0 {
                return fail(
                    "native.world.thinglist",
                    format!("sector {} thinglist links MF_NOSECTOR mobj {}", si, idx),
                );
            }
            if m.sprev != prev {
                return fail(
                    "native.world.thinglist",
                    format!("sector {} thinglist sprev mismatch at mobj {}", si, idx),
                );
            }
            let Some(ss) = base.subsectors.get(m.subsector) else {
                return fail("native.world.thinglist", "mobj subsector out of range");
            };
            if ss.sector != si {
                return fail(
                    "native.world.thinglist",
                    format!(
                        "mobj {} subsector {} belongs to sector {}, but is linked in sector {}",
                        idx, m.subsector, ss.sector, si
                    ),
                );
            }
            in_sector[idx] = true;
            prev = Some(idx);
            cur = m.snext;
            steps += 1;
            if steps > n_mobjs {
                return fail("native.world.thinglist", "sector thinglist cycle");
            }
        }
    }
    for (i, m) in ext.mobjs.iter().enumerate() {
        let should_be_linked = m.active && (m.flags & MF_NOSECTOR) == 0;
        if should_be_linked {
            if !in_sector[i] {
                return fail(
                    "native.world.thinglist",
                    format!("active sector-linked mobj {} omitted from sector thinglists", i),
                );
            }
        } else if m.sprev.is_some() || m.snext.is_some() {
            return fail(
                "native.world.thinglist",
                format!("mobj {} has unexpected sector links sprev={:?} snext={:?}", i, m.sprev, m.snext),
            );
        }
    }

    let mut in_block = vec![false; n_mobjs];
    let mut player_sentinel_seen = 0usize;
    for (bidx, &head) in ext.blocklinks.iter().enumerate() {
        let mut prev: Option<usize> = None;
        let mut cur = head;
        let mut steps = 0usize;
        while let Some(idx) = cur {
            if idx == PLAYER_BLOCK_ID {
                if ext.player_bprev != prev {
                    return fail(
                        "native.mobjs.player_bprev",
                        format!("block {} player_bprev mismatch", bidx),
                    );
                }
                if ext.player_bidx != Some(bidx) {
                    return fail(
                        "native.mobjs.player_bidx",
                        format!(
                            "player sentinel in block {} but player_bidx is {:?}",
                            bidx, ext.player_bidx
                        ),
                    );
                }
                if block_cell_for(base, ext.player.x, ext.player.y) != Some(bidx) {
                    return fail(
                        "native.mobjs.player_block",
                        format!("player coordinates do not map to block {}", bidx),
                    );
                }
                player_sentinel_seen += 1;
                if player_sentinel_seen > 1 {
                    return fail("native.mobjs.blocklinks", "player sentinel appears more than once");
                }
                prev = Some(PLAYER_BLOCK_ID);
                cur = ext.player_bnext;
            } else {
                if idx >= n_mobjs {
                    return fail(
                        "native.mobjs.blocklinks",
                        format!("block {} link index {} out of range {}", bidx, idx, n_mobjs),
                    );
                }
                if in_block[idx] {
                    return fail(
                        "native.mobjs.blocklinks",
                        format!("block {} link cycle/duplicate at mobj {}", bidx, idx),
                    );
                }
                let m = &ext.mobjs[idx];
                if !m.active {
                    return fail(
                        "native.mobjs.blocklinks",
                        format!("block {} links inactive mobj {}", bidx, idx),
                    );
                }
                if (m.flags & MF_NOBLOCKMAP) != 0 {
                    return fail(
                        "native.mobjs.blocklinks",
                        format!("block {} links MF_NOBLOCKMAP mobj {}", bidx, idx),
                    );
                }
                if m.bprev != prev {
                    return fail(
                        "native.mobjs.blocklinks",
                        format!("block {} bprev mismatch at mobj {}", bidx, idx),
                    );
                }
                if block_cell_for(base, m.x, m.y) != Some(bidx) {
                    return fail(
                        "native.mobjs.blocklinks",
                        format!("mobj {} coordinates do not map to block {}", idx, bidx),
                    );
                }
                in_block[idx] = true;
                prev = Some(idx);
                cur = m.bnext;
            }
            steps += 1;
            if steps > n_mobjs.saturating_add(1) {
                return fail("native.mobjs.blocklinks", "blocklink cycle");
            }
        }
    }
    for (i, m) in ext.mobjs.iter().enumerate() {
        let cell = block_cell_for(base, m.x, m.y);
        let should_be_linked = m.active && (m.flags & MF_NOBLOCKMAP) == 0 && cell.is_some();
        if should_be_linked {
            if !in_block[i] {
                return fail(
                    "native.mobjs.blocklinks",
                    format!("active blockmap-linked mobj {} omitted from blocklinks", i),
                );
            }
        } else if m.bprev.is_some() || m.bnext.is_some() {
            return fail(
                "native.mobjs.blocklinks",
                format!("mobj {} has unexpected block links bprev={:?} bnext={:?}", i, m.bprev, m.bnext),
            );
        }
    }
    if ext.player_bprev == Some(PLAYER_BLOCK_ID) || ext.player_bnext == Some(PLAYER_BLOCK_ID) {
        return fail(
            "native.mobjs.player_links",
            "player_bprev/player_bnext cannot use PLAYER_BLOCK_ID sentinel",
        );
    }
    match ext.player_bidx {
        Some(bidx) => {
            if bidx >= ext.blocklinks.len() {
                return fail(
                    "native.mobjs.player_bidx",
                    format!("player_bidx {} out of range {}", bidx, ext.blocklinks.len()),
                );
            }
            if player_sentinel_seen != 1 {
                return fail("native.mobjs.player_block", "player_bidx is set but sentinel is absent");
            }
            if block_cell_for(base, ext.player.x, ext.player.y) != Some(bidx) {
                return fail("native.mobjs.player_block", "player coordinates disagree with player_bidx");
            }
        }
        None => {
            if player_sentinel_seen != 0
                || ext.player_bprev.is_some()
                || ext.player_bnext.is_some()
            {
                return fail(
                    "native.mobjs.player_block",
                    "unlinked player still has blockmap sentinel/links",
                );
            }
        }
    }

    // --- Specials / lights ---
    for d in &ext.doors {
        if d.sector >= n_sectors {
            return fail("native.door", format!("door sector {} out of range", d.sector));
        }
    }
    for f in &ext.floors {
        if f.sector >= n_sectors {
            return fail("native.floor", format!("floor sector {} out of range", f.sector));
        }
    }
    for p in &ext.plats {
        if p.sector >= n_sectors {
            return fail("native.plat", format!("plat sector {} out of range", p.sector));
        }
    }
    for c in &ext.ceilings {
        if c.sector >= n_sectors {
            return fail("native.ceiling", format!("ceiling sector {} out of range", c.sector));
        }
    }
    for l in &ext.lights {
        if light_sector(l) >= n_sectors {
            return fail("native.light", "light sector out of range");
        }
    }
    for b in &ext.buttons {
        if b.line >= base.lines.len() {
            return fail("native.button", format!("button line {} out of range", b.line));
        }
    }

    // --- Sector special flag consistency ---
    // `Sector::has_special_data` is Vudu's equivalent of Vanilla
    // `sector_t.specialdata`, but it is a bool rather than a refcounted
    // pointer. Vanilla's D1-open-door bug (`doors.rs:EV_VerticalDoor`, matching
    // `doom_og/p_doors.c`) can add a second active door thinker to a sector
    // whose flag is already set, and either thinker may later clear the flag
    // when it finishes while the other remains active. Therefore an active
    // plane thinker without the flag is legitimate; the reverse (flag set with
    // no active plane thinker) would mean load state with a dangling ownership
    // marker, so reject it.
    let mut has_active_plane = vec![false; n_sectors];
    for d in &ext.doors {
        if d.active {
            if let Some(slot) = has_active_plane.get_mut(d.sector) {
                *slot = true;
            }
        }
    }
    for f in &ext.floors {
        if f.active {
            if let Some(slot) = has_active_plane.get_mut(f.sector) {
                *slot = true;
            }
        }
    }
    for p in &ext.plats {
        if p.active {
            if let Some(slot) = has_active_plane.get_mut(p.sector) {
                *slot = true;
            }
        }
    }
    for c in &ext.ceilings {
        if c.active {
            if let Some(slot) = has_active_plane.get_mut(c.sector) {
                *slot = true;
            }
        }
    }
    if let Some(boom) = &ext.boom {
        for e in &boom.elevators {
            if e.active {
                if let Some(slot) = has_active_plane.get_mut(e.sector) {
                    *slot = true;
                }
            }
        }
    }
    for (i, sec) in ext.sectors.iter().enumerate() {
        if sec.has_special_data && !has_active_plane[i] {
            return fail(
                "native.world.special_data",
                format!(
                    "sector {} has_special_data=true but no active plane thinker owns it",
                    i
                ),
            );
        }
    }

    // --- Queues ---
    for &ti in &ext.brain_targets {
        if ti >= n_mobjs {
            return fail(
                "native.queues.brain_target",
                format!("brain target mobj {} out of range {}", ti, n_mobjs),
            );
        }
    }
    if ext.brain_targets.is_empty() {
        if ext.brain_target_on != 0 {
            return fail("native.queues.brain", "empty brain_targets must have target_on 0");
        }
    } else if ext.brain_target_on >= ext.brain_targets.len() {
        return fail(
            "native.queues.brain",
            format!(
                "brain_target_on {} out of range {}",
                ext.brain_target_on,
                ext.brain_targets.len()
            ),
        );
    }
    for slot in &ext.bodyque {
        if let Some(idx) = *slot {
            if idx >= n_mobjs {
                return fail(
                    "native.queues.bodyque",
                    format!("bodyque mobj {} out of range {}", idx, n_mobjs),
                );
            }
        }
    }
    if ext.iquehead >= ITEMQUESIZE || ext.iquetail >= ITEMQUESIZE {
        return fail(
            "native.queues.itemrespawn",
            format!("itemrespawn head/tail {}/{} out of range", ext.iquehead, ext.iquetail),
        );
    }

    // --- Hybrids ---
    for f in &ext.teleport_fogs {
        if f.step as usize >= TFOG_FRAMES.len() {
            return fail(
                "native.fog.step",
                format!("teleport fog step {} out of range", f.step),
            );
        }
    }

    // --- Unified thinker order ---
    let mut player_seen = false;
    let mut mobj_seen = vec![false; n_mobjs];
    let mut door_seen = vec![false; ext.doors.len()];
    let mut floor_seen = vec![false; ext.floors.len()];
    let mut plat_seen = vec![false; ext.plats.len()];
    let mut ceiling_seen = vec![false; ext.ceilings.len()];
    let mut light_seen = vec![false; ext.lights.len()];
    let mut missile_seen = vec![false; ext.missiles.len()];
    let mut elevator_seen = vec![false; ext.boom.as_ref().map_or(0, |b| b.elevators.len())];
    let mut friction_seen =
        vec![false; ext.boom.as_ref().map_or(0, |b| b.friction_thinkers.len())];
    let mut scroll_seen = vec![false; ext.boom.as_ref().map_or(0, |b| b.scrollers.len())];
    let mut pusher_seen = vec![false; ext.boom.as_ref().map_or(0, |b| b.pushers.len())];
    for &t in &ext.thinker_order {
        match t {
            ThinkerRef::Player(pi) => {
                if pi != 0 {
                    return fail("native.thinkers", format!("unsupported player thinker {}", pi));
                }
                if player_seen {
                    return fail("native.thinkers", "duplicate Player(0) thinker ref");
                }
                player_seen = true;
            }
            ThinkerRef::Mobj(idx) => {
                if idx >= n_mobjs {
                    return fail("native.thinkers", format!("mobj thinker {} out of range", idx));
                }
                if mobj_seen[idx] {
                    return fail("native.thinkers", format!("duplicate mobj thinker {}", idx));
                }
                mobj_seen[idx] = true;
            }
            ThinkerRef::Door(idx) => {
                if idx >= ext.doors.len() {
                    return fail("native.thinkers", format!("door thinker {} out of range", idx));
                }
                if door_seen[idx] {
                    return fail("native.thinkers", format!("duplicate door thinker {}", idx));
                }
                door_seen[idx] = true;
            }
            ThinkerRef::Floor(idx) => {
                if idx >= ext.floors.len() {
                    return fail("native.thinkers", format!("floor thinker {} out of range", idx));
                }
                if floor_seen[idx] {
                    return fail("native.thinkers", format!("duplicate floor thinker {}", idx));
                }
                floor_seen[idx] = true;
            }
            ThinkerRef::Plat(idx) => {
                if idx >= ext.plats.len() {
                    return fail("native.thinkers", format!("plat thinker {} out of range", idx));
                }
                if plat_seen[idx] {
                    return fail("native.thinkers", format!("duplicate plat thinker {}", idx));
                }
                plat_seen[idx] = true;
            }
            ThinkerRef::Ceiling(idx) => {
                if idx >= ext.ceilings.len() {
                    return fail("native.thinkers", format!("ceiling thinker {} out of range", idx));
                }
                if ceiling_seen[idx] {
                    return fail("native.thinkers", format!("duplicate ceiling thinker {}", idx));
                }
                ceiling_seen[idx] = true;
            }
            ThinkerRef::Light(idx) => {
                if idx >= ext.lights.len() {
                    return fail("native.thinkers", format!("light thinker {} out of range", idx));
                }
                if light_seen[idx] {
                    return fail("native.thinkers", format!("duplicate light thinker {}", idx));
                }
                light_seen[idx] = true;
            }
            ThinkerRef::Missile(idx) => {
                if idx >= ext.missiles.len() {
                    return fail("native.thinkers", format!("missile thinker {} out of range", idx));
                }
                if missile_seen[idx] {
                    return fail("native.thinkers", format!("duplicate missile thinker {}", idx));
                }
                missile_seen[idx] = true;
            }
            ThinkerRef::Friction(idx) => {
                if idx >= friction_seen.len() {
                    return fail(
                        "native.thinkers",
                        format!("friction thinker {} out of range", idx),
                    );
                }
                if friction_seen[idx] {
                    return fail(
                        "native.thinkers",
                        format!("duplicate friction thinker {}", idx),
                    );
                }
                friction_seen[idx] = true;
            }
            ThinkerRef::Scroll(idx) => {
                if idx >= scroll_seen.len() {
                    return fail("native.thinkers", format!("scroll thinker {} out of range", idx));
                }
                if scroll_seen[idx] {
                    return fail(
                        "native.thinkers",
                        format!("duplicate scroll thinker {}", idx),
                    );
                }
                scroll_seen[idx] = true;
            }
            ThinkerRef::Pusher(idx) => {
                if idx >= pusher_seen.len() {
                    return fail("native.thinkers", format!("pusher thinker {} out of range", idx));
                }
                if pusher_seen[idx] {
                    return fail(
                        "native.thinkers",
                        format!("duplicate pusher thinker {}", idx),
                    );
                }
                pusher_seen[idx] = true;
            }
            ThinkerRef::Elevator(idx) => {
                if idx >= elevator_seen.len() {
                    return fail(
                        "native.thinkers",
                        format!("elevator thinker {} out of range", idx),
                    );
                }
                if elevator_seen[idx] {
                    return fail(
                        "native.thinkers",
                        format!("duplicate elevator thinker {}", idx),
                    );
                }
                elevator_seen[idx] = true;
            }
        }
    }
    if !player_seen {
        return fail("native.thinkers", "Player(0) missing from thinker_order");
    }
    for (i, m) in ext.mobjs.iter().enumerate() {
        if m.active && !mobj_seen[i] {
            return fail(
                "native.thinkers",
                format!("active mobj {} omitted from thinker_order", i),
            );
        }
    }
    for (i, d) in ext.doors.iter().enumerate() {
        if d.active && !door_seen[i] {
            return fail("native.thinkers", format!("active door {} omitted from thinker_order", i));
        }
    }
    for (i, f) in ext.floors.iter().enumerate() {
        if f.active && !floor_seen[i] {
            return fail("native.thinkers", format!("active floor {} omitted from thinker_order", i));
        }
    }
    for (i, p) in ext.plats.iter().enumerate() {
        if p.active && !plat_seen[i] {
            return fail("native.thinkers", format!("active plat {} omitted from thinker_order", i));
        }
    }
    for (i, c) in ext.ceilings.iter().enumerate() {
        if c.active && !ceiling_seen[i] {
            return fail("native.thinkers", format!("active ceiling {} omitted from thinker_order", i));
        }
    }
    for (i, _) in ext.lights.iter().enumerate() {
        if !light_seen[i] {
            return fail("native.thinkers", format!("light {} omitted from thinker_order", i));
        }
    }
    if let Some(boom) = &ext.boom {
        for (i, _) in boom.friction_thinkers.iter().enumerate() {
            if !friction_seen[i] {
                return fail(
                    "native.thinkers",
                    format!("friction thinker {} omitted from thinker_order", i),
                );
            }
        }
        for (i, _) in boom.scrollers.iter().enumerate() {
            if !scroll_seen[i] {
                return fail(
                    "native.thinkers",
                    format!("scroll thinker {} omitted from thinker_order", i),
                );
            }
        }
        for (i, _) in boom.pushers.iter().enumerate() {
            if !pusher_seen[i] {
                return fail(
                    "native.thinkers",
                    format!("pusher thinker {} omitted from thinker_order", i),
                );
            }
        }
        for (i, e) in boom.elevators.iter().enumerate() {
            if e.active && !elevator_seen[i] {
                return fail(
                    "native.thinkers",
                    format!("active elevator {} omitted from thinker_order", i),
                );
            }
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct BoomSectorExtra {
    oldspecial: i16,
    stairlock: i32,
    prev_sec: i32,
    next_sec: i32,
    heightsec: Option<usize>,
    floor_xoffs: Fixed,
    floor_yoffs: Fixed,
    ceiling_xoffs: Fixed,
    ceiling_yoffs: Fixed,
    floorlightsec: Option<usize>,
    ceilinglightsec: Option<usize>,
    bottommap: i32,
    midmap: i32,
    topmap: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct BoomMobjExtra {
    friction: Fixed,
    movefactor: i32,
    lastenemy: Option<TargetRef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct BoomCeilingExtra {
    old_speed: Fixed,
    new_special: i16,
    new_oldspecial: i16,
    texture: [u8; 8],
}

struct ParsedBoom {
    state: BoomState,
    onground: bool,
    frag_limit: Option<i32>,
    sector_extras: Vec<BoomSectorExtra>,
    side_specials: Vec<i32>,
    line_tranlumps: Vec<i32>,
    door_lines: Vec<Option<usize>>,
    mobj_extras: Vec<BoomMobjExtra>,
    player_friction: Fixed,
    player_movefactor: i32,
    player_state: StateNum,
    player_tics: i32,
    floor_new_oldspecial: Vec<i16>,
    ceiling_extras: Vec<BoomCeilingExtra>,
    elevators: Vec<ElevatorThinker>,
    friction_thinkers: Vec<FrictionThinker>,
    scrollers: Vec<ScrollThinker>,
    pushers: Vec<PusherThinker>,
    touch: BoomTouching,
}

fn read_boom_section(r: &mut Reader<'_>) -> SaveResult<ParsedBoom> {
    let mut seeds = [0u32; 50];
    for seed in &mut seeds {
        *seed = r.read_u32("boom.rng.seed")?;
    }
    let rndindex = r.read_i32("boom.rng.rndindex")?;
    let prndindex = r.read_i32("boom.rng.prndindex")?;
    if !(0..=255).contains(&rndindex) || !(0..=255).contains(&prndindex) {
        return fail(
            "boom.rng",
            format!("rng indices out of range ({}, {})", rndindex, prndindex),
        );
    }
    let compatibility = read_bool_u8(r, "boom.compatibility")?;
    let options_raw = r.read_bytes(64, "boom.options")?;
    let mut options_bytes = [0u8; 64];
    options_bytes.copy_from_slice(options_raw);
    let options = BoomOptions::decode(&options_bytes)
        .ok_or_else(|| SaveError::new("boom.options", "short options block"))?;
    if options.encode() != options_bytes {
        return fail("boom.options", "non-canonical Boom options block");
    }
    let levelstarttic = r.read_i32("boom.levelstarttic")?;
    let general_translucency = read_bool_u8(r, "boom.general_translucency")?;
    let pitched_sounds = read_bool_u8(r, "boom.pitched_sounds")?;
    let autodetect_hom = read_bool_u8(r, "boom.autodetect_hom")?;
    let idmusnum = r.read_i32("boom.idmusnum")?;
    let max_player_corpse = r.read_i32("boom.max_player_corpse")?;
    let is_shareware = read_bool_u8(r, "boom.is_shareware")?;
    let state = BoomState {
        rng: BoomRng {
            seeds,
            rndindex,
            prndindex,
        },
        compatibility,
        options,
        levelstarttic,
        general_translucency,
        pitched_sounds,
        autodetect_hom,
        idmusnum,
        max_player_corpse,
        is_shareware,
    };
    let onground = read_bool_u8(r, "boom.onground")?;
    let frag_present = read_bool_u8(r, "boom.frag_limit.present")?;
    let frag_value = r.read_i32("boom.frag_limit.value")?;
    let frag_limit = if frag_present {
        Some(frag_value)
    } else {
        if frag_value != 0 {
            return fail(
                "boom.frag_limit",
                "absent frag limit must have zero payload",
            );
        }
        None
    };

    let sector_count = read_u32_count(r, 54, "boom.sector_count")?;
    let mut sector_extras = Vec::with_capacity(sector_count);
    for _ in 0..sector_count {
        sector_extras.push(BoomSectorExtra {
            oldspecial: r.read_i16("boom.sector.oldspecial")?,
            stairlock: r.read_i32("boom.sector.stairlock")?,
            prev_sec: r.read_i32("boom.sector.prev_sec")?,
            next_sec: r.read_i32("boom.sector.next_sec")?,
            heightsec: read_opt_index_u32(r, "boom.sector.heightsec")?,
            floor_xoffs: Fixed(r.read_i32("boom.sector.floor_xoffs")?),
            floor_yoffs: Fixed(r.read_i32("boom.sector.floor_yoffs")?),
            ceiling_xoffs: Fixed(r.read_i32("boom.sector.ceiling_xoffs")?),
            ceiling_yoffs: Fixed(r.read_i32("boom.sector.ceiling_yoffs")?),
            floorlightsec: read_opt_index_u32(r, "boom.sector.floorlightsec")?,
            ceilinglightsec: read_opt_index_u32(r, "boom.sector.ceilinglightsec")?,
            bottommap: r.read_i32("boom.sector.bottommap")?,
            midmap: r.read_i32("boom.sector.midmap")?,
            topmap: r.read_i32("boom.sector.topmap")?,
        });
    }
    let side_count = read_u32_count(r, 4, "boom.side_count")?;
    let mut side_specials = Vec::with_capacity(side_count);
    for _ in 0..side_count {
        side_specials.push(r.read_i32("boom.side.special")?);
    }
    let line_count = read_u32_count(r, 4, "boom.line_count")?;
    let mut line_tranlumps = Vec::with_capacity(line_count);
    for _ in 0..line_count {
        line_tranlumps.push(r.read_i32("boom.line.tranlump")?);
    }
    let door_count = read_u32_count(r, 4, "boom.door_count")?;
    let mut door_lines = Vec::with_capacity(door_count);
    for _ in 0..door_count {
        door_lines.push(read_opt_index_u32(r, "boom.door.line")?);
    }
    let mobj_count = read_u32_count(r, 9, "boom.mobj_count")?;
    let mut mobj_extras = Vec::with_capacity(mobj_count);
    for _ in 0..mobj_count {
        mobj_extras.push(BoomMobjExtra {
            friction: Fixed(r.read_i32("boom.mobj.friction")?),
            movefactor: r.read_i32("boom.mobj.movefactor")?,
            lastenemy: read_target_ref(r, "boom.mobj.lastenemy")?,
        });
    }
    let player_friction = Fixed(r.read_i32("boom.player.friction")?);
    let player_movefactor = r.read_i32("boom.player.movefactor")?;
    let player_state_raw = r.read_u32("boom.player.state")?;
    let player_state = state_from_index(player_state_raw).ok_or_else(|| {
        SaveError::new(
            "boom.player.state",
            format!("state index {} out of range", player_state_raw),
        )
    })?;
    let player_tics = r.read_i32("boom.player.tics")?;
    let floor_count = read_u32_count(r, 2, "boom.floor_count")?;
    let mut floor_new_oldspecial = Vec::with_capacity(floor_count);
    for _ in 0..floor_count {
        floor_new_oldspecial.push(r.read_i16("boom.floor.new_oldspecial")?);
    }
    let ceiling_count = read_u32_count(r, 16, "boom.ceiling_count")?;
    let mut ceiling_extras = Vec::with_capacity(ceiling_count);
    for _ in 0..ceiling_count {
        ceiling_extras.push(BoomCeilingExtra {
            old_speed: Fixed(r.read_i32("boom.ceiling.old_speed")?),
            new_special: r.read_i16("boom.ceiling.new_special")?,
            new_oldspecial: r.read_i16("boom.ceiling.new_oldspecial")?,
            texture: read_name8_ext(r, "boom.ceiling.texture")?,
        });
    }
    let elevator_count = read_u32_count(r, 21, "boom.elevators")?;
    let mut elevators = Vec::with_capacity(elevator_count);
    for _ in 0..elevator_count {
        elevators.push(ElevatorThinker {
            sector: r.read_u32("boom.elevator.sector")? as usize,
            direction: r.read_i32("boom.elevator.direction")?,
            speed: Fixed(r.read_i32("boom.elevator.speed")?),
            floor_dest: Fixed(r.read_i32("boom.elevator.floor_dest")?),
            ceiling_dest: Fixed(r.read_i32("boom.elevator.ceiling_dest")?),
            active: read_bool_u8(r, "boom.elevator.active")?,
        });
    }
    let friction_count = read_u32_count(r, 12, "boom.friction_thinkers")?;
    let mut friction_thinkers = Vec::with_capacity(friction_count);
    for _ in 0..friction_count {
        friction_thinkers.push(FrictionThinker {
            sector: r.read_u32("boom.friction.sector")? as usize,
            friction: Fixed(r.read_i32("boom.friction.value")?),
            movefactor: r.read_i32("boom.friction.movefactor")?,
        });
    }
    let scroll_count = read_u32_count(r, 30, "boom.scrollers")?;
    let mut scrollers = Vec::with_capacity(scroll_count);
    for _ in 0..scroll_count {
        let scroll_type_raw = r.read_u8("boom.scroll.type")?;
        let scroll_type = scroll_type_from_wire(scroll_type_raw, "boom.scroll.type")?;
        scrollers.push(ScrollThinker {
            scroll_type,
            dx: Fixed(r.read_i32("boom.scroll.dx")?),
            dy: Fixed(r.read_i32("boom.scroll.dy")?),
            affectee: r.read_u32("boom.scroll.affectee")? as usize,
            control: read_opt_index_u32(r, "boom.scroll.control")?,
            last_height: Fixed(r.read_i32("boom.scroll.last_height")?),
            vdx: Fixed(r.read_i32("boom.scroll.vdx")?),
            vdy: Fixed(r.read_i32("boom.scroll.vdy")?),
            accel: read_bool_u8(r, "boom.scroll.accel")?,
        });
    }
    let pusher_count = read_u32_count(r, 33, "boom.pushers")?;
    let mut pushers = Vec::with_capacity(pusher_count);
    for _ in 0..pusher_count {
        let pusher_type_raw = r.read_u8("boom.pusher.type")?;
        let pusher_type = pusher_type_from_wire(pusher_type_raw, "boom.pusher.type")?;
        pushers.push(PusherThinker {
            pusher_type,
            source: read_opt_index_u32(r, "boom.pusher.source")?,
            x_mag: r.read_i32("boom.pusher.x_mag")?,
            y_mag: r.read_i32("boom.pusher.y_mag")?,
            magnitude: r.read_i32("boom.pusher.magnitude")?,
            radius: r.read_i32("boom.pusher.radius")?,
            x: Fixed(r.read_i32("boom.pusher.x")?),
            y: Fixed(r.read_i32("boom.pusher.y")?),
            sector: r.read_u32("boom.pusher.sector")? as usize,
        });
    }

    let node_count = read_u32_count(r, 27, "boom.touch.nodes")?;
    let mut nodes = Vec::with_capacity(node_count);
    for _ in 0..node_count {
        nodes.push(BoomSecNode {
            sector: r.read_u32("boom.touch.node.sector")? as usize,
            actor: read_boom_actor(r, "boom.touch.node.actor")?,
            present: read_bool_u8(r, "boom.touch.node.present")?,
            visited: read_bool_u8(r, "boom.touch.node.visited")?,
            tprev: read_opt_index_u32(r, "boom.touch.node.tprev")?,
            tnext: read_opt_index_u32(r, "boom.touch.node.tnext")?,
            sprev: read_opt_index_u32(r, "boom.touch.node.sprev")?,
            snext: read_opt_index_u32(r, "boom.touch.node.snext")?,
        });
    }
    let free_count = read_u32_count(r, 4, "boom.touch.free")?;
    let mut free = Vec::with_capacity(free_count);
    for _ in 0..free_count {
        free.push(r.read_u32("boom.touch.free.index")? as usize);
    }
    let thing_head_count = read_u32_count(r, 4, "boom.touch.thing_heads")?;
    let mut thing_heads = Vec::with_capacity(thing_head_count);
    for _ in 0..thing_head_count {
        thing_heads.push(read_opt_index_u32(r, "boom.touch.thing_head")?);
    }
    let mut player_heads = [None; MAXPLAYERS];
    for head in &mut player_heads {
        *head = read_opt_index_u32(r, "boom.touch.player_head")?;
    }
    let sector_head_count = read_u32_count(r, 4, "boom.touch.sector_heads")?;
    let mut sector_heads = Vec::with_capacity(sector_head_count);
    for _ in 0..sector_head_count {
        sector_heads.push(read_opt_index_u32(r, "boom.touch.sector_head")?);
    }
    let touch = BoomTouching {
        nodes,
        free,
        thing_heads,
        player_heads,
        sector_heads,
    };

    Ok(ParsedBoom {
        state,
        onground,
        frag_limit,
        sector_extras,
        side_specials,
        line_tranlumps,
        door_lines,
        mobj_extras,
        player_friction,
        player_movefactor,
        player_state,
        player_tics,
        floor_new_oldspecial,
        ceiling_extras,
        elevators,
        friction_thinkers,
        scrollers,
        pushers,
        touch,
    })
}

fn parse_native_extension(
    trailing: &[u8],
    wad: &VanillaWadTables,
    base: &Level,
    core: &VanillaSave,
) -> SaveResult<NativeExtension> {
    if trailing.len() < NATIVE_HEADER_SIZE {
        return fail(
            "native.header",
            format!("extension is {} bytes, shorter than header", trailing.len()),
        );
    }
    let mut r = Reader::new(trailing);
    let magic = r.read_bytes(8, "native.magic")?;
    if magic != NATIVE_MAGIC {
        return fail("native.magic", "trailing bytes are not a VUDUSAVE extension");
    }
    let version = r.read_u16("native.version")?;
    let boom_base = base.compat.contains(CompatFlags::BOOM_BASE);
    if version == NATIVE_VERSION_BOOM {
        if !boom_base {
            return fail(
                "native.version",
                "Boom native extension version 3 requires a Boom (cl9) base level",
            );
        }
    } else if boom_base && version != NATIVE_VERSION_BOOM {
        return fail(
            "native.version",
            format!(
                "Boom (cl9) base requires native extension version {}",
                NATIVE_VERSION_BOOM
            ),
        );
    } else if version != NATIVE_VERSION && version != NATIVE_VERSION_V1 {
        return fail(
            "native.version",
            format!(
                "unsupported native extension version {} (expected {} or legacy {})",
                version, NATIVE_VERSION, NATIVE_VERSION_V1
            ),
        );
    }
    let allow_boom = version == NATIVE_VERSION_BOOM;
    let flags = r.read_u16("native.flags")?;
    if flags != NATIVE_FLAGS_NONE {
        return fail("native.flags", format!("unsupported native flags 0x{:04x}", flags));
    }
    let payload_len = r.read_u32("native.payload_len")? as usize;
    let checksum = r.read_u32("native.checksum")?;
    if payload_len != r.remaining() {
        return fail(
            "native.length",
            format!(
                "declared payload length {} does not match remaining {} bytes",
                payload_len,
                r.remaining()
            ),
        );
    }
    let payload = r.read_bytes(payload_len, "native.payload")?;
    r.expect_eof("native.trailing")?;
    let actual_crc = crc32_ieee(payload);
    if actual_crc != checksum {
        return fail(
            "native.checksum",
            format!(
                "CRC32 mismatch: declared 0x{:08x}, computed 0x{:08x}",
                checksum, actual_crc
            ),
        );
    }

    let mut pr = Reader::new(payload);
    let mut session: Option<NativeSession> = None;
    let mut world: Option<(Vec<NativeSector>, Vec<NativeSide>, Vec<NativeLine>)> = None;
    let mut player: Option<PlayerBody> = None;
    let mut thinker_order: Option<Vec<ThinkerRef>> = None;
    let mut mobjs: Option<ParsedMobjs> = None;
    let mut specials: Option<ParsedSpecials> = None;
    let mut buttons: Option<Vec<Button>> = None;
    let mut queues: Option<ParsedQueues> = None;
    let mut hybrids: Option<ParsedHybrids> = None;
    let mut boom: Option<ParsedBoom> = None;
    let mut seen_count = 0usize;

    while pr.remaining() > 0 {
        if pr.remaining() < 8 {
            return fail("native.sections", "truncated section header");
        }
        let tag_bytes = pr.read_bytes(4, "native.section.tag")?;
        let mut tag = [0u8; 4];
        tag.copy_from_slice(tag_bytes);
        let len = pr.read_u32("native.section.len")? as usize;
        if len > pr.remaining() {
            return fail(
                "native.section.len",
                format!(
                    "section '{}' length {} exceeds remaining {} bytes",
                    name8_display(&[tag[0], tag[1], tag[2], tag[3], 0, 0, 0, 0]),
                    len,
                    pr.remaining()
                ),
            );
        }
        let bytes = pr.read_bytes(len, "native.section.body")?;
        let mut sr = Reader::new(bytes);
        let duplicate = match tag {
            NATIVE_TAG_SESSION => {
                if session.is_some() {
                    true
                } else {
                    session = Some(read_session_section(&mut sr, version)?);
                    false
                }
            }
            NATIVE_TAG_WORLD => {
                if world.is_some() {
                    true
                } else {
                    world = Some(read_world_section(&mut sr)?);
                    false
                }
            }
            NATIVE_TAG_PLAYER => {
                if player.is_some() {
                    true
                } else {
                    player = Some(read_player_section(&mut sr, &base.tables)?);
                    false
                }
            }
            NATIVE_TAG_THINKERS => {
                if thinker_order.is_some() {
                    true
                } else {
                    thinker_order = Some(read_thinkers_section(&mut sr, allow_boom)?);
                    false
                }
            }
            NATIVE_TAG_MOBJS => {
                if mobjs.is_some() {
                    true
                } else {
                    mobjs = Some(read_mobjs_section(&mut sr)?);
                    false
                }
            }
            NATIVE_TAG_SPECIALS => {
                if specials.is_some() {
                    true
                } else {
                    specials = Some(read_specials_section(&mut sr, allow_boom)?);
                    false
                }
            }
            NATIVE_TAG_BUTTONS => {
                if buttons.is_some() {
                    true
                } else {
                    buttons = Some(read_buttons_section(&mut sr)?);
                    false
                }
            }
            NATIVE_TAG_QUEUES => {
                if queues.is_some() {
                    true
                } else {
                    queues = Some(read_queues_section(&mut sr)?);
                    false
                }
            }
            NATIVE_TAG_HYBRIDS => {
                if hybrids.is_some() {
                    true
                } else {
                    hybrids = Some(read_hybrids_section(&mut sr)?);
                    false
                }
            }
            NATIVE_TAG_BOOM => {
                if !allow_boom {
                    return fail(
                        "native.section.tag",
                        "BOOM section is only valid in native extension version 3",
                    );
                }
                if boom.is_some() {
                    true
                } else {
                    boom = Some(read_boom_section(&mut sr)?);
                    false
                }
            }
            _ => {
                return fail(
                    "native.section.tag",
                    format!("unknown native section tag {:?}", tag),
                );
            }
        };
        if duplicate {
            return fail(
                "native.section.duplicate",
                format!("duplicate native section tag {:?}", tag),
            );
        }
        sr.expect_eof("native.section.trailing")?;
        seen_count += 1;
    }
    let expected_sections = if allow_boom {
        NATIVE_BOOM_SECTION_COUNT
    } else {
        NATIVE_SECTION_COUNT
    };
    if seen_count != expected_sections {
        return fail(
            "native.sections",
            format!("expected {} native sections, found {}", expected_sections, seen_count),
        );
    }
    let session = session.ok_or_else(|| SaveError::new("native.sections", "missing SESS section"))?;
    let (mut sectors, mut sides, mut lines) =
        world.ok_or_else(|| SaveError::new("native.sections", "missing WRLD section"))?;
    let mut player = player.ok_or_else(|| SaveError::new("native.sections", "missing PLYR section"))?;
    let thinker_order =
        thinker_order.ok_or_else(|| SaveError::new("native.sections", "missing THNK section"))?;
    let mut mobjs = mobjs.ok_or_else(|| SaveError::new("native.sections", "missing MOBJ section"))?;
    let mut specials =
        specials.ok_or_else(|| SaveError::new("native.sections", "missing SPEC section"))?;
    let buttons =
        buttons.ok_or_else(|| SaveError::new("native.sections", "missing BTTN section"))?;
    let queues = queues.ok_or_else(|| SaveError::new("native.sections", "missing QUEU section"))?;
    let hybrids =
        hybrids.ok_or_else(|| SaveError::new("native.sections", "missing HYBR section"))?;

    let boom = if let Some(pb) = boom {
        if pb.sector_extras.len() != sectors.len() {
            return fail(
                "native.boom.sector_count",
                format!(
                    "BOOM sector extras {} do not match world sectors {}",
                    pb.sector_extras.len(),
                    sectors.len()
                ),
            );
        }
        if pb.side_specials.len() != sides.len() {
            return fail(
                "native.boom.side_count",
                format!(
                    "BOOM side specials {} do not match world sides {}",
                    pb.side_specials.len(),
                    sides.len()
                ),
            );
        }
        if pb.line_tranlumps.len() != lines.len() {
            return fail(
                "native.boom.line_count",
                format!(
                    "BOOM line tranlumps {} do not match world lines {}",
                    pb.line_tranlumps.len(),
                    lines.len()
                ),
            );
        }
        if pb.mobj_extras.len() != mobjs.mobjs.len() {
            return fail(
                "native.boom.mobj_count",
                format!(
                    "BOOM mobj extras {} do not match MOBJ records {}",
                    pb.mobj_extras.len(),
                    mobjs.mobjs.len()
                ),
            );
        }
        if pb.door_lines.len() != specials.doors.len() {
            return fail(
                "native.boom.door_count",
                format!(
                    "BOOM door lines {} do not match SPECIAL doors {}",
                    pb.door_lines.len(),
                    specials.doors.len()
                ),
            );
        }
        if pb.floor_new_oldspecial.len() != specials.floors.len() {
            return fail(
                "native.boom.floor_count",
                format!(
                    "BOOM floor extras {} do not match SPECIAL floors {}",
                    pb.floor_new_oldspecial.len(),
                    specials.floors.len()
                ),
            );
        }
        if pb.ceiling_extras.len() != specials.ceilings.len() {
            return fail(
                "native.boom.ceiling_count",
                format!(
                    "BOOM ceiling extras {} do not match SPECIAL ceilings {}",
                    pb.ceiling_extras.len(),
                    specials.ceilings.len()
                ),
            );
        }
        for (sec, extra) in sectors.iter_mut().zip(pb.sector_extras.into_iter()) {
            sec.oldspecial = extra.oldspecial;
            sec.stairlock = extra.stairlock;
            sec.prev_sec = extra.prev_sec;
            sec.next_sec = extra.next_sec;
            sec.heightsec = extra.heightsec;
            sec.floor_xoffs = extra.floor_xoffs;
            sec.floor_yoffs = extra.floor_yoffs;
            sec.ceiling_xoffs = extra.ceiling_xoffs;
            sec.ceiling_yoffs = extra.ceiling_yoffs;
            sec.floorlightsec = extra.floorlightsec;
            sec.ceilinglightsec = extra.ceilinglightsec;
            sec.bottommap = extra.bottommap;
            sec.midmap = extra.midmap;
            sec.topmap = extra.topmap;
        }
        for (side, special) in sides.iter_mut().zip(pb.side_specials.into_iter()) {
            side.special = special;
        }
        for (line, tranlump) in lines.iter_mut().zip(pb.line_tranlumps.into_iter()) {
            line.tranlump = tranlump;
        }
        for (door, line) in specials
            .doors
            .iter_mut()
            .zip(pb.door_lines.into_iter())
        {
            door.line = line;
        }
        for (m, extra) in mobjs.mobjs.iter_mut().zip(pb.mobj_extras.into_iter()) {
            m.friction = extra.friction;
            m.movefactor = extra.movefactor;
            m.lastenemy = extra.lastenemy;
        }
        player.friction = pb.player_friction;
        player.movefactor = pb.player_movefactor;
        player.state = pb.player_state;
        player.tics = pb.player_tics;
        for (f, new_oldspecial) in specials
            .floors
            .iter_mut()
            .zip(pb.floor_new_oldspecial.into_iter())
        {
            f.new_oldspecial = new_oldspecial;
        }
        for (c, extra) in specials.ceilings.iter_mut().zip(pb.ceiling_extras.into_iter()) {
            c.old_speed = extra.old_speed;
            c.new_special = extra.new_special;
            c.new_oldspecial = extra.new_oldspecial;
            c.texture = extra.texture;
        }
        Some(NativeBoom {
            state: pb.state,
            onground: pb.onground,
            frag_limit: pb.frag_limit,
            elevators: pb.elevators,
            friction_thinkers: pb.friction_thinkers,
            scrollers: pb.scrollers,
            pushers: pb.pushers,
            touch: pb.touch,
        })
    } else {
        None
    };

    let ext = NativeExtension {
        session,
        sectors,
        sides,
        lines,
        player,
        thinker_order,
        mobjs: mobjs.mobjs,
        blocklinks: mobjs.blocklinks,
        player_bprev: mobjs.player_bprev,
        player_bnext: mobjs.player_bnext,
        player_bidx: mobjs.player_bidx,
        doors: specials.doors,
        floors: specials.floors,
        plats: specials.plats,
        ceilings: specials.ceilings,
        lights: specials.lights,
        buttons,
        brain_targets: queues.brain_targets,
        brain_target_on: queues.brain_target_on,
        brain_easy: queues.brain_easy,
        bodyque: queues.bodyque,
        bodyqueslot: queues.bodyqueslot,
        itemrespawnque: queues.itemrespawnque,
        iquehead: queues.iquehead,
        iquetail: queues.iquetail,
        level_timer_tics: queues.level_timer_tics,
        next_synthetic_origin_id: queues.next_synthetic_origin_id,
        missiles: hybrids.missiles,
        puffs: hybrids.puffs,
        teleport_fogs: hybrids.teleport_fogs,
        boom,
    };
    validate_native_extension(&ext, base, wad, Some(core))?;
    Ok(ext)
}

/// Encode a complete native Vudu save: Vanilla core (strict if possible, relaxed
/// fallback for Vudu-only states) followed by the lossless native extension.
pub fn encode_native_save(
    level: &Level,
    body: &PlayerBody,
    rng: &DoomRng,
    wad: &VanillaWadTables,
    description: &str,
    didsecret: bool,
) -> SaveResult<Vec<u8>> {
    validate_singleplayer(level, body)?;
    let ext = build_native_extension(level, body, rng, wad, didsecret)?;
    validate_native_extension(&ext, level, wad, None)?;
    let ext_bytes = encode_native_extension(&ext)?;
    let core_bytes = match encode_vanilla_core_inner(level, body, wad, description, false, didsecret) {
        Ok(bytes) => bytes,
        Err(_) => encode_vanilla_core_inner(level, body, wad, description, true, didsecret)?,
    };
    let total = core_bytes
        .len()
        .checked_add(ext_bytes.len())
        .ok_or_else(|| SaveError::new("native.save", "combined save size overflow"))?;
    if total > MAX_NATIVE_SAVE_SIZE {
        return fail(
            "native.save",
            format!("combined save size {} exceeds cap {}", total, MAX_NATIVE_SAVE_SIZE),
        );
    }
    let mut out = Writer::new(MAX_NATIVE_SAVE_SIZE);
    out.write_bytes(&core_bytes)?;
    out.write_bytes(&ext_bytes)?;
    let data = out.into_bytes();
    verify_encoded_native_save(&data, wad, level, body, rng, &ext, didsecret)?;
    Ok(data)
}

/// Parse a native save. Vanilla-only saves (EOF immediately after the core
/// `0x1d` byte) are accepted with no extension; any trailing bytes must parse
/// as a complete, checksummed, validated native extension.
pub fn decode_native_save(
    data: &[u8],
    wad: &VanillaWadTables,
    base: &Level,
) -> SaveResult<NativeSave> {
    let (core, consumed) = decode_vanilla_core_prefix(data, wad, base)?;
    let extension = if consumed == data.len() {
        None
    } else {
        Some(parse_native_extension(&data[consumed..], wad, base, &core)?)
    };
    let header = core.header.clone();
    Ok(NativeSave {
        header,
        core,
        extension,
    })
}

/// Apply a decoded native save to a fresh staging level/body/RNG.
pub fn apply_native_staging(
    level: &mut Level,
    body: &mut PlayerBody,
    rng: &mut DoomRng,
    wad: &VanillaWadTables,
    save: &NativeSave,
) -> SaveResult<()> {
    let Some(ext) = &save.extension else {
        return apply_vanilla_staging(level, body, rng, &save.core);
    };
    // Pre-validate everything fallible against the actual staging map before mutation.
    validate_native_extension(ext, level, wad, Some(&save.core))?;
    if save.header.playeringame != [true, false, false, false] {
        return fail("native.apply", "invalid save header playeringame");
    }

    // --- Mutation phase below must not fail. ---
    clear_level_for_load(level, &save.header, rng);
    if level.compat.contains(CompatFlags::BOOM_BASE) {
        // Boom `G_DoLoadGame` reads the saved options and then calls
        // `G_InitNew` -> `G_SetFastParms(fastparm || skill == sk_nightmare)`.
        // The app supplies staging tables in the non-fast base form.
        let mut fast_parms = crate::boom::FastParmsState::default();
        fast_parms.set(
            &mut level.tables,
            ext.session.fastparm || ext.session.skill == 4,
        );
    }
    for (i, rec) in ext.sectors.iter().enumerate() {
        let sec = &mut level.sectors[i];
        sec.floor_height = rec.floor_height;
        sec.ceiling_height = rec.ceiling_height;
        sec.light_level = rec.light_level;
        sec.special = rec.special;
        sec.oldspecial = rec.oldspecial;
        sec.stairlock = rec.stairlock;
        sec.prev_sec = rec.prev_sec;
        sec.next_sec = rec.next_sec;
        sec.tag = rec.tag;
        sec.floor_pic = rec.floor_pic;
        sec.ceiling_pic = rec.ceiling_pic;
        sec.ceiling_is_sky = rec.ceiling_is_sky;
        sec.heightsec = rec.heightsec;
        sec.floor_xoffs = rec.floor_xoffs;
        sec.floor_yoffs = rec.floor_yoffs;
        sec.ceiling_xoffs = rec.ceiling_xoffs;
        sec.ceiling_yoffs = rec.ceiling_yoffs;
        sec.floorlightsec = rec.floorlightsec;
        sec.ceilinglightsec = rec.ceilinglightsec;
        sec.bottommap = rec.bottommap;
        sec.midmap = rec.midmap;
        sec.topmap = rec.topmap;
        sec.has_special_data = rec.has_special_data;
        sec.soundtraversed = rec.soundtraversed;
        sec.soundtarget = rec.soundtarget;
        sec.thinglist = rec.thinglist;
    }
    for (i, rec) in ext.sides.iter().enumerate() {
        let side = &mut level.sides[i];
        side.texture_offset = rec.texture_offset;
        side.row_offset = rec.row_offset;
        side.top_tex = rec.top_tex;
        side.bottom_tex = rec.bottom_tex;
        side.mid_tex = rec.mid_tex;
        side.special = rec.special;
    }
    for (i, rec) in ext.lines.iter().enumerate() {
        let line = &mut level.lines[i];
        line.flags = rec.flags;
        line.special = rec.special;
        line.tag = rec.tag;
        line.front_top_tex = rec.front_top_tex;
        line.front_mid_tex = rec.front_mid_tex;
        line.front_bot_tex = rec.front_bot_tex;
        line.back_top_tex = rec.back_top_tex;
        line.back_mid_tex = rec.back_mid_tex;
        line.back_bot_tex = rec.back_bot_tex;
        line.tranlump = rec.tranlump;
        line.valid_count = 0;
    }

    let s = &ext.session;
    level.skill = s.skill;
    level.episode = s.episode;
    level.map = s.map;
    level.fastparm = s.fastparm;
    level.respawnmonsters = s.respawnmonsters;
    level.is_commercial = s.is_commercial;
    level.netgame = s.netgame;
    level.deathmatch = s.deathmatch;
    level.consoleplayer = s.consoleplayer as usize;
    level.playeringame = s.playeringame;
    level.compat = CompatFlags::from_bits(s.compat_bits);
    level.level_time = s.level_time;
    level.game_time = s.game_time;
    level.total_secrets = s.total_secrets;
    level.totalkills = s.totalkills;
    level.totalitems = s.totalitems;
    level.totalsecret = s.totalsecret;
    level.killcount = s.killcount;
    level.pbodies = [None; MAXPLAYERS];
    level.player_mobj = s.mirror_mobj;
    level.next_synthetic_origin_id = ext.next_synthetic_origin_id;

    level.things = ext.mobjs.clone();
    level.blocklinks = ext.blocklinks.clone();
    level.player_bprev = ext.player_bprev;
    level.player_bnext = ext.player_bnext;
    level.player_bidx = ext.player_bidx;
    level.thinker_order = ext.thinker_order.clone();
    level.doors = ext.doors.clone();
    level.floors = ext.floors.clone();
    level.plats = ext.plats.clone();
    level.ceilings = ext.ceilings.clone();
    level.lights = ext.lights.clone();
    level.buttons = ext.buttons.clone();
    level.brain_targets = ext.brain_targets.clone();
    level.brain_target_on = ext.brain_target_on;
    level.brain_easy = ext.brain_easy;
    level.bodyque = ext.bodyque;
    level.bodyqueslot = ext.bodyqueslot;
    level.itemrespawnque = ext.itemrespawnque;
    level.iquehead = ext.iquehead;
    level.iquetail = ext.iquetail;
    level.level_timer_tics = ext.level_timer_tics;
    level.missiles = ext.missiles.clone();
    level.puffs = ext.puffs.clone();
    level.teleport_fogs = ext.teleport_fogs.clone();

    if let Some(boom) = &ext.boom {
        let host_shareware = level.boom.is_shareware;
        let mut state = boom.state;
        state.is_shareware = host_shareware;
        level.boom = state;
        level.boom_onground = boom.onground;
        level.boom_level_frag_limit = boom.frag_limit;
        level.elevators = boom.elevators.clone();
        level.friction_thinkers = boom.friction_thinkers.clone();
        level.scrollers = boom.scrollers.clone();
        level.pushers = boom.pushers.clone();
        level.boom_touch = boom.touch.clone();
    }

    *body = ext.player;
    body.weapons.refresh_tables(&level.tables);
    rng.restore_indices(s.rnd_index, s.prnd_index);
    Ok(())
}

/// Field-by-field round-trip equality check for two native extensions. Any
/// discrepancy is reported with the mismatching field group so debug runs can
/// localize a serialization/apply bug immediately. Also compares the canonical
/// wire bytes as a belt-and-braces check of the extension encoder.
fn verify_native_extensions_equal(
    expected: &NativeExtension,
    actual: &NativeExtension,
) -> SaveResult<()> {
    macro_rules! cmp_field {
        ($name:literal, $a:expr, $b:expr) => {
            if $a != $b {
                return fail(
                    "consistency.native_roundtrip",
                    format!("native field group `{}` changed across save/load", $name),
                );
            }
        };
    }
    // Exhaustive pattern (no `..`): adding a field to `NativeExtension` must
    // be accompanied by a comparison here so omissions cannot slip through.
    let NativeExtension {
        session: _,
        sectors: _,
        sides: _,
        lines: _,
        player: _,
        thinker_order: _,
        mobjs: _,
        blocklinks: _,
        player_bprev: _,
        player_bnext: _,
        player_bidx: _,
        doors: _,
        floors: _,
        plats: _,
        ceilings: _,
        lights: _,
        buttons: _,
        brain_targets: _,
        brain_target_on: _,
        brain_easy: _,
        bodyque: _,
        bodyqueslot: _,
        itemrespawnque: _,
        iquehead: _,
        iquetail: _,
        level_timer_tics: _,
        next_synthetic_origin_id: _,
        missiles: _,
        puffs: _,
        teleport_fogs: _,
        boom: _,
    } = expected;
    cmp_field!("session", expected.session, actual.session);
    cmp_field!("sectors", expected.sectors, actual.sectors);
    cmp_field!("sides", expected.sides, actual.sides);
    cmp_field!("lines", expected.lines, actual.lines);
    cmp_field!("player", expected.player, actual.player);
    cmp_field!("thinker_order", expected.thinker_order, actual.thinker_order);
    cmp_field!("mobjs", expected.mobjs, actual.mobjs);
    cmp_field!("blocklinks", expected.blocklinks, actual.blocklinks);
    cmp_field!("player_bprev", expected.player_bprev, actual.player_bprev);
    cmp_field!("player_bnext", expected.player_bnext, actual.player_bnext);
    cmp_field!("player_bidx", expected.player_bidx, actual.player_bidx);
    cmp_field!("doors", expected.doors, actual.doors);
    cmp_field!("floors", expected.floors, actual.floors);
    cmp_field!("plats", expected.plats, actual.plats);
    cmp_field!("ceilings", expected.ceilings, actual.ceilings);
    cmp_field!("lights", expected.lights, actual.lights);
    cmp_field!("buttons", expected.buttons, actual.buttons);
    cmp_field!("brain_targets", expected.brain_targets, actual.brain_targets);
    cmp_field!("brain_target_on", expected.brain_target_on, actual.brain_target_on);
    cmp_field!("brain_easy", expected.brain_easy, actual.brain_easy);
    cmp_field!("bodyque", expected.bodyque, actual.bodyque);
    cmp_field!("bodyqueslot", expected.bodyqueslot, actual.bodyqueslot);
    cmp_field!("itemrespawnque", expected.itemrespawnque, actual.itemrespawnque);
    cmp_field!("iquehead", expected.iquehead, actual.iquehead);
    cmp_field!("iquetail", expected.iquetail, actual.iquetail);
    cmp_field!("level_timer_tics", expected.level_timer_tics, actual.level_timer_tics);
    cmp_field!(
        "next_synthetic_origin_id",
        expected.next_synthetic_origin_id,
        actual.next_synthetic_origin_id
    );
    cmp_field!("missiles", expected.missiles, actual.missiles);
    cmp_field!("puffs", expected.puffs, actual.puffs);
    cmp_field!("teleport_fogs", expected.teleport_fogs, actual.teleport_fogs);
    cmp_field!("boom", expected.boom, actual.boom);

    let expected_bytes = encode_native_extension(expected)?;
    let actual_bytes = encode_native_extension(actual)?;
    if expected_bytes != actual_bytes {
        let mut diff = expected_bytes.len().min(actual_bytes.len());
        for i in 0..diff {
            if expected_bytes[i] != actual_bytes[i] {
                diff = i;
                break;
            }
        }
        return fail(
            "consistency.native_roundtrip.wire",
            format!(
                "canonical extension bytes differ (expected {} bytes, got {}; first diff at {})",
                expected_bytes.len(),
                actual_bytes.len(),
                diff
            ),
        );
    }
    Ok(())
}

/// Verify that transient/scratch fields cleared during load really are reset.
fn verify_transient_reset(level: &Level) -> SaveResult<()> {
    if level.tmthing.is_some()
        || level.tmfloorz != Fixed::ZERO
        || level.tmceilingz != Fixed::ZERO
        || level.tmceilingline.is_some()
    {
        return fail("consistency.transient", "collision scratch globals (tm*) were not reset");
    }
    if level.valid_count != 1 || level.floatok || level.spechit_reset {
        return fail(
            "consistency.transient",
            format!(
                "scratch flags not reset (valid_count={}, floatok={}, spechit_reset={})",
                level.valid_count, level.floatok, level.spechit_reset
            ),
        );
    }
    if !level.sound_events.is_empty() || level.exit_requested.is_some() {
        return fail(
            "consistency.transient",
            "sound_events/exit_requested were not cleared on load",
        );
    }
    if level.pbodies.iter().any(|p| p.is_some()) || level.player_mobj.iter().any(|p| p.is_some()) {
        return fail(
            "consistency.transient",
            "single-player load left multiplayer bodies or mirror mobjs",
        );
    }
    for (i, sec) in level.sectors.iter().enumerate() {
        if sec.validcount != 0 {
            return fail(
                "consistency.transient",
                format!("sector {} validcount {} was not reset to 0", i, sec.validcount),
            );
        }
    }
    for (i, line) in level.lines.iter().enumerate() {
        if line.valid_count != 0 {
            return fail(
                "consistency.transient",
                format!("line {} valid_count {} was not reset to 0", i, line.valid_count),
            );
        }
    }
    Ok(())
}

/// Exhaustive structural check that the loaded Vanilla-only staging state
/// matches every field in the decoded core records. (The Vanilla core is
/// intentionally lossy for fields not in the archive, but everything it does
/// carry must be applied exactly.)
fn verify_vanilla_core_loaded(
    core: &VanillaSave,
    level: &Level,
    body: &PlayerBody,
    rng: &DoomRng,
    didsecret: bool,
) -> SaveResult<()> {
    macro_rules! chk {
        ($ctx:literal, $name:literal, $a:expr, $b:expr) => {
            if $a != $b {
                return fail(
                    $ctx,
                    format!("{} mismatch after Vanilla load", $name),
                );
            }
        };
    }
    let h = &core.header;
    chk!("consistency.vanilla.header", "skill", level.skill, h.skill);
    chk!("consistency.vanilla.header", "episode", level.episode, h.episode);
    chk!("consistency.vanilla.header", "map", level.map, h.map);
    chk!("consistency.vanilla.header", "level_time", level.level_time, h.level_time);
    chk!("consistency.vanilla.header", "game_time", level.game_time, h.level_time);
    chk!(
        "consistency.vanilla.header",
        "playeringame",
        level.playeringame,
        [true, false, false, false]
    );
    chk!("consistency.vanilla.header", "netgame", level.netgame, false);
    chk!("consistency.vanilla.header", "deathmatch", level.deathmatch, 0);
    chk!("consistency.vanilla.header", "consoleplayer", level.consoleplayer, 0);
    chk!(
        "consistency.vanilla.header",
        "didsecret",
        didsecret,
        core.player.didsecret
    );
    chk!(
        "consistency.vanilla.rng",
        "rnd_index",
        rng.rnd_index(),
        0
    );
    chk!(
        "consistency.vanilla.rng",
        "prnd_index",
        rng.prnd_index(),
        0
    );

    // --- World overlay ---
    if core.world.sectors.len() != level.sectors.len() {
        return fail(
            "consistency.vanilla.world",
            format!(
                "sector count mismatch: core {}, level {}",
                core.world.sectors.len(),
                level.sectors.len()
            ),
        );
    }
    for (i, rec) in core.world.sectors.iter().enumerate() {
        let sec = &level.sectors[i];
        chk!("consistency.vanilla.world", "sector.floor_height", sec.floor_height, rec.floor_height);
        chk!("consistency.vanilla.world", "sector.ceiling_height", sec.ceiling_height, rec.ceiling_height);
        chk!("consistency.vanilla.world", "sector.floor_pic", sec.floor_pic, rec.floor_pic);
        chk!("consistency.vanilla.world", "sector.ceiling_pic", sec.ceiling_pic, rec.ceiling_pic);
        chk!(
            "consistency.vanilla.world",
            "sector.ceiling_is_sky",
            sec.ceiling_is_sky,
            crate::level::is_sky_flat(&rec.ceiling_pic)
        );
        chk!("consistency.vanilla.world", "sector.light_level", sec.light_level, rec.light_level);
        chk!("consistency.vanilla.world", "sector.special", sec.special, rec.special);
        chk!("consistency.vanilla.world", "sector.tag", sec.tag, rec.tag);
        chk!("consistency.vanilla.world", "sector.soundtarget", sec.soundtarget, None);
        chk!("consistency.vanilla.world", "sector.soundtraversed", sec.soundtraversed, 0);
        chk!("consistency.vanilla.world", "sector.validcount", sec.validcount, 0);
    }
    if core.world.lines.len() != level.lines.len() {
        return fail(
            "consistency.vanilla.world",
            format!(
                "line count mismatch: core {}, level {}",
                core.world.lines.len(),
                level.lines.len()
            ),
        );
    }
    for (i, rec) in core.world.lines.iter().enumerate() {
        let line = &level.lines[i];
        chk!("consistency.vanilla.world", "line.flags", line.flags, rec.flags);
        chk!("consistency.vanilla.world", "line.special", line.special, rec.special);
        chk!("consistency.vanilla.world", "line.tag", line.tag, rec.tag);
        chk!("consistency.vanilla.world", "line.valid_count", line.valid_count, 0);
        for j in 0..2 {
            let Some(srec) = rec.sides[j] else {
                continue;
            };
            let side_num = line.sidenum[j];
            if side_num == NO_INDEX || side_num as usize >= level.sides.len() {
                return fail(
                    "consistency.vanilla.world",
                    format!("line {} side {} has invalid sidenum {}", i, j, side_num),
                );
            }
            let side = &level.sides[side_num as usize];
            chk!(
                "consistency.vanilla.world",
                "side.texture_offset",
                side.texture_offset,
                srec.texture_offset
            );
            chk!(
                "consistency.vanilla.world",
                "side.row_offset",
                side.row_offset,
                srec.row_offset
            );
            chk!("consistency.vanilla.world", "side.top_tex", side.top_tex, srec.top_tex);
            chk!("consistency.vanilla.world", "side.bottom_tex", side.bottom_tex, srec.bottom_tex);
            chk!("consistency.vanilla.world", "side.mid_tex", side.mid_tex, srec.mid_tex);
            let (ltop, lmid, lbot) = if j == 0 {
                (line.front_top_tex, line.front_mid_tex, line.front_bot_tex)
            } else {
                (line.back_top_tex, line.back_mid_tex, line.back_bot_tex)
            };
            chk!("consistency.vanilla.world", "line.front/back top_tex", ltop, srec.top_tex);
            chk!("consistency.vanilla.world", "line.front/back mid_tex", lmid, srec.mid_tex);
            chk!("consistency.vanilla.world", "line.front/back bot_tex", lbot, srec.bottom_tex);
        }
    }

    // --- Specials ---
    let mut expected_owned = vec![false; level.sectors.len()];
    let mut di = 0usize;
    let mut fi = 0usize;
    let mut pi = 0usize;
    let mut ci = 0usize;
    let mut li = 0usize;
    let mut expected_thinker: Vec<ThinkerRef> = Vec::new();
    let mut expected_mobjs: Vec<&VanillaMobjRecord> = Vec::new();
    let canonical_idx = core
        .mobjs
        .iter()
        .rposition(|m| m.player == Some(0))
        .ok_or_else(|| SaveError::new("consistency.vanilla.mobj", "no canonical player mobj"))?;
    if core.mobjs[canonical_idx].mobj_type != MobjType::MT_PLAYER {
        return fail(
            "consistency.vanilla.mobj",
            "canonical player mobj is not MT_PLAYER",
        );
    }
    for (i, rec) in core.mobjs.iter().enumerate() {
        if i == canonical_idx {
            expected_thinker.push(ThinkerRef::Player(0));
        } else if rec.mobj_type != MobjType::MT_TELEPORTMAN {
            let idx = expected_mobjs.len();
            expected_mobjs.push(rec);
            expected_thinker.push(ThinkerRef::Mobj(idx));
        }
    }
    for rec in &core.specials {
        match *rec {
            VanillaSpecialRecord::Ceiling(mut c) => {
                c.active = true;
                if ci >= level.ceilings.len() || level.ceilings[ci] != c {
                    return fail(
                        "consistency.vanilla.special",
                        format!("ceiling {} mismatch after Vanilla load", ci),
                    );
                }
                if c.sector >= expected_owned.len() || expected_owned[c.sector] {
                    return fail(
                        "consistency.vanilla.special",
                        format!("ceiling {} has invalid/duplicate sector {}", ci, c.sector),
                    );
                }
                expected_owned[c.sector] = true;
                expected_thinker.push(ThinkerRef::Ceiling(ci));
                ci += 1;
            }
            VanillaSpecialRecord::Door(mut d) => {
                d.active = true;
                if di >= level.doors.len() || level.doors[di] != d {
                    return fail(
                        "consistency.vanilla.special",
                        format!("door {} mismatch after Vanilla load", di),
                    );
                }
                if d.sector >= expected_owned.len() || expected_owned[d.sector] {
                    return fail(
                        "consistency.vanilla.special",
                        format!("door {} has invalid/duplicate sector {}", di, d.sector),
                    );
                }
                expected_owned[d.sector] = true;
                expected_thinker.push(ThinkerRef::Door(di));
                di += 1;
            }
            VanillaSpecialRecord::Floor(mut f) => {
                f.active = true;
                if fi >= level.floors.len() || level.floors[fi] != f {
                    return fail(
                        "consistency.vanilla.special",
                        format!("floor {} mismatch after Vanilla load", fi),
                    );
                }
                if f.sector >= expected_owned.len() || expected_owned[f.sector] {
                    return fail(
                        "consistency.vanilla.special",
                        format!("floor {} has invalid/duplicate sector {}", fi, f.sector),
                    );
                }
                expected_owned[f.sector] = true;
                expected_thinker.push(ThinkerRef::Floor(fi));
                fi += 1;
            }
            VanillaSpecialRecord::Plat(mut p) => {
                p.active = true;
                if pi >= level.plats.len() || level.plats[pi] != p {
                    return fail(
                        "consistency.vanilla.special",
                        format!("plat {} mismatch after Vanilla load", pi),
                    );
                }
                if p.sector >= expected_owned.len() || expected_owned[p.sector] {
                    return fail(
                        "consistency.vanilla.special",
                        format!("plat {} has invalid/duplicate sector {}", pi, p.sector),
                    );
                }
                expected_owned[p.sector] = true;
                expected_thinker.push(ThinkerRef::Plat(pi));
                pi += 1;
            }
            VanillaSpecialRecord::Light(l) => {
                if li >= level.lights.len() || level.lights[li] != l {
                    return fail(
                        "consistency.vanilla.special",
                        format!("light {} mismatch after Vanilla load", li),
                    );
                }
                expected_thinker.push(ThinkerRef::Light(li));
                li += 1;
            }
        }
    }
    if di != level.doors.len()
        || fi != level.floors.len()
        || pi != level.plats.len()
        || ci != level.ceilings.len()
        || li != level.lights.len()
    {
        return fail(
            "consistency.vanilla.special",
            format!(
                "special counts mismatch: doors {}/{}, floors {}/{}, plats {}/{}, ceilings {}/{}, lights {}/{}",
                di,
                level.doors.len(),
                fi,
                level.floors.len(),
                pi,
                level.plats.len(),
                ci,
                level.ceilings.len(),
                li,
                level.lights.len()
            ),
        );
    }
    for (i, sec) in level.sectors.iter().enumerate() {
        if sec.has_special_data != expected_owned[i] {
            return fail(
                "consistency.vanilla.world",
                format!(
                    "sector {} has_special_data={} expected {} after Vanilla load",
                    i, sec.has_special_data, expected_owned[i]
                ),
            );
        }
    }
    if !level.buttons.is_empty()
        || !level.brain_targets.is_empty()
        || level.brain_target_on != 0
        || level.brain_easy
        || level.bodyque.iter().any(|q| q.is_some())
        || level.bodyqueslot != 0
        || level.itemrespawnque.iter().any(|q| q.is_some())
        || level.iquehead != 0
        || level.iquetail != 0
        || level.level_timer_tics.is_some()
        || !level.missiles.is_empty()
        || !level.puffs.is_empty()
        || !level.teleport_fogs.is_empty()
    {
        return fail(
            "consistency.vanilla.queues",
            "Vanilla load left non-archived runtime queues/hybrids non-empty",
        );
    }

    // --- Mobjs and thinker order ---
    if level.things.len() != expected_mobjs.len() {
        return fail(
            "consistency.vanilla.mobj",
            format!(
                "mobj count mismatch: expected {}, level {}",
                expected_mobjs.len(),
                level.things.len()
            ),
        );
    }
    for (i, rec) in expected_mobjs.iter().enumerate() {
        let m = &level.things[i];
        let info = level.tables.mobjinfo[rec.mobj_type as usize];
        let doomednum = if rec.spawnpoint.kind > 0 {
            rec.spawnpoint.kind
        } else {
            info.doomednum as i16
        };
        let is_voodoo = rec.player == Some(0) && rec.mobj_type == MobjType::MT_PLAYER;
        let spawn_tics = level.tables.states[info.spawnstate as usize].tics;
        let expected_anim_tics = if spawn_tics > 0 && rec.tics > 0 {
            rec.tics.min(i16::MAX as i32) as i16
        } else {
            -1
        };
        let expected_ss = level.point_in_subsector(rec.x, rec.y);
        let sec_idx = level.subsectors.get(expected_ss).map(|s| s.sector).unwrap_or(0);
        let expected_floorz = level.sectors[sec_idx].floor_height;
        let expected_ceilingz = level.sectors[sec_idx].ceiling_height;
        chk!("consistency.vanilla.mobj", "mobj.doomednum", m.doomednum, doomednum);
        chk!("consistency.vanilla.mobj", "mobj.mobj_type", m.mobj_type, rec.mobj_type);
        chk!("consistency.vanilla.mobj", "mobj.state", m.state, rec.state);
        chk!("consistency.vanilla.mobj", "mobj.sprite", m.sprite, rec.sprite);
        chk!("consistency.vanilla.mobj", "mobj.frame", m.frame, rec.frame);
        chk!("consistency.vanilla.mobj", "mobj.tics", m.tics, rec.tics);
        chk!("consistency.vanilla.mobj", "mobj.x", m.x, rec.x);
        chk!("consistency.vanilla.mobj", "mobj.y", m.y, rec.y);
        chk!("consistency.vanilla.mobj", "mobj.z", m.z, rec.z);
        chk!("consistency.vanilla.mobj", "mobj.angle", m.angle, rec.angle);
        chk!("consistency.vanilla.mobj", "mobj.momx", m.momx, rec.momx);
        chk!("consistency.vanilla.mobj", "mobj.momy", m.momy, rec.momy);
        chk!("consistency.vanilla.mobj", "mobj.momz", m.momz, rec.momz);
        chk!("consistency.vanilla.mobj", "mobj.floorz", m.floorz, expected_floorz);
        chk!("consistency.vanilla.mobj", "mobj.ceilingz", m.ceilingz, expected_ceilingz);
        chk!("consistency.vanilla.mobj", "mobj.subsector", m.subsector, expected_ss);
        chk!("consistency.vanilla.mobj", "mobj.radius", m.radius, rec.radius);
        chk!("consistency.vanilla.mobj", "mobj.height", m.height, rec.height);
        chk!("consistency.vanilla.mobj", "mobj.flags", m.flags, rec.flags);
        chk!("consistency.vanilla.mobj", "mobj.health", m.health, rec.health);
        chk!("consistency.vanilla.mobj", "mobj.movedir", m.movedir, rec.movedir);
        chk!("consistency.vanilla.mobj", "mobj.movecount", m.movecount, rec.movecount);
        chk!("consistency.vanilla.mobj", "mobj.reactiontime", m.reactiontime, rec.reactiontime);
        chk!("consistency.vanilla.mobj", "mobj.threshold", m.threshold, rec.threshold);
        chk!("consistency.vanilla.mobj", "mobj.lastlook", m.lastlook, rec.lastlook);
        chk!("consistency.vanilla.mobj", "mobj.target", m.target, None);
        chk!("consistency.vanilla.mobj", "mobj.tracer", m.tracer, None);
        chk!("consistency.vanilla.mobj", "mobj.is_voodoo_doll", m.is_voodoo_doll, is_voodoo);
        chk!("consistency.vanilla.mobj", "mobj.spawnpoint", m.spawnpoint, rec.spawnpoint);
        chk!("consistency.vanilla.mobj", "mobj.anim_frame", m.anim_frame, 0);
        chk!("consistency.vanilla.mobj", "mobj.anim_tics", m.anim_tics, expected_anim_tics);
        chk!("consistency.vanilla.mobj", "mobj.exploding", m.exploding, false);
        chk!("consistency.vanilla.mobj", "mobj.active", m.active, true);
    }
    let mut expected_teleports: Vec<TeleportDest> = Vec::new();
    for rec in &core.mobjs {
        if rec.mobj_type == MobjType::MT_TELEPORTMAN {
            let ss = level.point_in_subsector(rec.x, rec.y);
            let sec_idx = level.subsectors.get(ss).map(|s| s.sector).unwrap_or(0);
            expected_teleports.push(TeleportDest {
                x: rec.x,
                y: rec.y,
                angle: rec.angle,
                sector: sec_idx,
            });
        }
    }
    chk!(
        "consistency.vanilla.teleport",
        "teleport_dests",
        level.teleport_dests,
        expected_teleports
    );
    chk!(
        "consistency.vanilla.thinkers",
        "thinker_order",
        level.thinker_order,
        expected_thinker
    );

    // --- Player body + canonical player mobj ---
    let prec = &core.player;
    let pmo = &core.mobjs[canonical_idx];
    let pss = level.point_in_subsector(pmo.x, pmo.y);
    let psec = level.subsectors.get(pss).map(|s| s.sector).unwrap_or(0);
    let p_floorz = level.sectors[psec].floor_height;
    let p_ceilingz = level.sectors[psec].ceiling_height;
    chk!("consistency.vanilla.player", "body.x", body.x, pmo.x);
    chk!("consistency.vanilla.player", "body.y", body.y, pmo.y);
    chk!("consistency.vanilla.player", "body.z", body.z, pmo.z);
    chk!("consistency.vanilla.player", "body.angle", body.angle, pmo.angle);
    chk!("consistency.vanilla.player", "body.momx", body.momx, pmo.momx);
    chk!("consistency.vanilla.player", "body.momy", body.momy, pmo.momy);
    chk!("consistency.vanilla.player", "body.momz", body.momz, pmo.momz);
    chk!("consistency.vanilla.player", "body.floorz", body.floorz, p_floorz);
    chk!("consistency.vanilla.player", "body.ceilingz", body.ceilingz, p_ceilingz);
    chk!("consistency.vanilla.player", "body.radius", body.radius, pmo.radius);
    chk!("consistency.vanilla.player", "body.height", body.height, pmo.height);
    chk!(
        "consistency.vanilla.player",
        "body.reactiontime",
        body.reactiontime,
        pmo.reactiontime
    );
    chk!("consistency.vanilla.player", "body.viewheight", body.viewheight, prec.viewheight);
    chk!(
        "consistency.vanilla.player",
        "body.deltaviewheight",
        body.deltaviewheight,
        prec.delta_view_height
    );
    chk!("consistency.vanilla.player", "body.bob", body.bob, prec.bob);
    chk!("consistency.vanilla.player", "body.usedown", body.usedown, prec.usedown);
    chk!("consistency.vanilla.player", "body.attackdown", body.attackdown, prec.attackdown);
    chk!("consistency.vanilla.player", "body.cards", body.cards, prec.cards);
    chk!(
        "consistency.vanilla.player",
        "body.invulnerability_tics",
        body.invulnerability_tics,
        prec.powers[0]
    );
    chk!(
        "consistency.vanilla.player",
        "body.strength_tics",
        body.strength_tics,
        prec.powers[1]
    );
    chk!(
        "consistency.vanilla.player",
        "body.invisibility_tics",
        body.invisibility_tics,
        prec.powers[2]
    );
    chk!(
        "consistency.vanilla.player",
        "body.ironfeet_tics",
        body.ironfeet_tics,
        prec.powers[3]
    );
    chk!(
        "consistency.vanilla.player",
        "body.allmap_tics",
        body.allmap_tics,
        prec.powers[4]
    );
    chk!(
        "consistency.vanilla.player",
        "body.infrared_tics",
        body.infrared_tics,
        prec.powers[5]
    );
    chk!(
        "consistency.vanilla.player",
        "body.damagecount",
        body.damagecount,
        prec.damage_count
    );
    chk!(
        "consistency.vanilla.player",
        "body.bonuscount",
        body.bonuscount,
        prec.bonus_count
    );
    chk!("consistency.vanilla.player", "body.health", body.health, prec.health);
    chk!(
        "consistency.vanilla.player",
        "body.mobj_health",
        body.mobj_health,
        pmo.health
    );
    chk!(
        "consistency.vanilla.player",
        "body.armorpoints",
        body.armorpoints,
        prec.armorpoints
    );
    chk!("consistency.vanilla.player", "body.armortype", body.armortype, prec.armortype);
    chk!("consistency.vanilla.player", "body.player_state", body.player_state, prec.player_state);
    chk!("consistency.vanilla.player", "body.extralight", body.extralight, prec.extralight);
    chk!("consistency.vanilla.player", "body.cheats", body.cheats, prec.cheats);
    chk!(
        "consistency.vanilla.player",
        "body.fixedcolormap",
        body.fixedcolormap,
        prec.fixedcolormap
    );
    chk!("consistency.vanilla.player", "body.colormap", body.colormap, prec.colormap);
    chk!("consistency.vanilla.player", "body.cmd", body.cmd, prec.cmd);
    chk!("consistency.vanilla.player", "body.viewz", body.viewz, prec.viewz);
    chk!("consistency.vanilla.player", "body.attacker_pos", body.attacker_pos, None);
    chk!("consistency.vanilla.player", "body.attacker", body.attacker, None);
    chk!("consistency.vanilla.player", "body.just_attacked", body.just_attacked, false);
    chk!("consistency.vanilla.player", "body.message", body.message, None);
    chk!("consistency.vanilla.player", "body.pain_sound_tics", body.pain_sound_tics, 0);
    chk!("consistency.vanilla.player", "body.death_sound_tics", body.death_sound_tics, 0);
    chk!(
        "consistency.vanilla.player",
        "body.pending_death_sfx",
        body.pending_death_sfx,
        None
    );
    chk!("consistency.vanilla.player", "body.item_count", body.item_count, prec.item_count);
    chk!("consistency.vanilla.player", "body.secret_count", body.secret_count, prec.secret_count);
    chk!("consistency.vanilla.player", "body.kill_count", body.kill_count, prec.kill_count);
    chk!("consistency.vanilla.player", "body.player_index", body.player_index, 0);
    chk!("consistency.vanilla.player", "body.frags", body.frags, prec.frags);
    chk!("consistency.vanilla.player", "body.thing_idx", body.thing_idx, None);
    chk!(
        "consistency.vanilla.player",
        "body.weapons.ready_weapon",
        body.weapons.ready_weapon,
        prec.ready_weapon
    );
    chk!(
        "consistency.vanilla.player",
        "body.weapons.pending_weapon",
        body.weapons.pending_weapon,
        prec.pending_weapon
    );
    chk!(
        "consistency.vanilla.player",
        "body.weapons.owned",
        body.weapons.owned,
        prec.weapon_owned
    );
    chk!(
        "consistency.vanilla.player",
        "body.weapons.ammo",
        body.weapons.ammo,
        prec.ammo
    );
    chk!(
        "consistency.vanilla.player",
        "body.weapons.max_ammo",
        body.weapons.max_ammo,
        prec.max_ammo
    );
    chk!(
        "consistency.vanilla.player",
        "body.weapons.backpack",
        body.weapons.backpack,
        prec.backpack
    );
    chk!(
        "consistency.vanilla.player",
        "body.weapons.refire",
        body.weapons.refire,
        prec.refire
    );
    chk!(
        "consistency.vanilla.player",
        "body.weapons.ps_state",
        body.weapons.ps_state,
        prec.ps_state
    );
    chk!(
        "consistency.vanilla.player",
        "body.weapons.ps_tics",
        body.weapons.ps_tics,
        prec.ps_tics
    );
    chk!(
        "consistency.vanilla.player",
        "body.weapons.ps_sx",
        body.weapons.ps_sx,
        prec.ps_sx
    );
    chk!(
        "consistency.vanilla.player",
        "body.weapons.ps_sy",
        body.weapons.ps_sy,
        prec.ps_sy
    );
    chk!(
        "consistency.vanilla.player",
        "body.weapons.flash_state",
        body.weapons.flash_state,
        prec.flash_state
    );
    chk!(
        "consistency.vanilla.player",
        "body.weapons.flash_tics",
        body.weapons.flash_tics,
        prec.flash_tics
    );
    chk!(
        "consistency.vanilla.player",
        "body.weapons.flash_sx",
        body.weapons.flash_sx,
        prec.flash_sx
    );
    chk!(
        "consistency.vanilla.player",
        "body.weapons.flash_sy",
        body.weapons.flash_sy,
        prec.flash_sy
    );
    chk!(
        "consistency.vanilla.player",
        "level.killcount",
        level.killcount,
        body.kill_count
    );
    Ok(())
}

/// Reset every saved mutable field on a cloned level before applying an
/// encoded save in the encode self-check. This makes fields accidentally
/// omitted from the extension fail the source-vs-staging comparison instead
/// of silently retaining the live value (a clone without this reset would
/// mask missing coverage).
fn reset_mutable_for_self_check(level: &mut Level) {
    for sec in &mut level.sectors {
        sec.floor_height = Fixed::ZERO;
        sec.ceiling_height = Fixed::ZERO;
        sec.light_level = 0;
        sec.special = 0;
        sec.oldspecial = 0;
        sec.stairlock = 0;
        sec.prev_sec = -1;
        sec.next_sec = -1;
        sec.tag = 0;
        sec.floor_pic = [0u8; 8];
        sec.ceiling_pic = [0u8; 8];
        sec.ceiling_is_sky = false;
        sec.heightsec = None;
        sec.floor_xoffs = Fixed::ZERO;
        sec.floor_yoffs = Fixed::ZERO;
        sec.ceiling_xoffs = Fixed::ZERO;
        sec.ceiling_yoffs = Fixed::ZERO;
        sec.floorlightsec = None;
        sec.ceilinglightsec = None;
        sec.bottommap = 0;
        sec.midmap = 0;
        sec.topmap = 0;
        sec.has_special_data = false;
        sec.soundtarget = None;
        sec.soundtraversed = 0;
        sec.validcount = 0;
        sec.thinglist = None;
    }
    for side in &mut level.sides {
        side.texture_offset = Fixed::ZERO;
        side.row_offset = Fixed::ZERO;
        side.top_tex = [0u8; 8];
        side.bottom_tex = [0u8; 8];
        side.mid_tex = [0u8; 8];
        side.special = 0;
    }
    for line in &mut level.lines {
        line.flags = 0;
        line.special = 0;
        line.tag = 0;
        line.front_top_tex = [0u8; 8];
        line.front_mid_tex = [0u8; 8];
        line.front_bot_tex = [0u8; 8];
        line.back_top_tex = [0u8; 8];
        line.back_mid_tex = [0u8; 8];
        line.back_bot_tex = [0u8; 8];
        line.tranlump = -1;
        line.valid_count = 0;
    }
    level.things.clear();
    for slot in &mut level.blocklinks {
        *slot = None;
    }
    level.tmthing = None;
    level.tmfloorz = Fixed::ZERO;
    level.tmceilingz = Fixed::ZERO;
    level.tmceilingline = None;
    level.player_bprev = None;
    level.player_bnext = None;
    level.player_bidx = None;
    level.thinker_order.clear();
    level.doors.clear();
    level.floors.clear();
    level.plats.clear();
    level.ceilings.clear();
    level.lights.clear();
    level.elevators.clear();
    level.friction_thinkers.clear();
    level.scrollers.clear();
    level.pushers.clear();
    level.boom_touch = crate::boom::BoomTouching::new(level.sectors.len());
    level.buttons.clear();
    level.missiles.clear();
    level.puffs.clear();
    level.teleport_fogs.clear();
    level.sound_events.clear();
    level.next_synthetic_origin_id = 0;
    level.exit_requested = None;
    level.valid_count = 1;
    level.level_time = 0;
    level.game_time = 0;
    level.floatok = false;
    level.spechit_reset = false;
    level.total_secrets = 0;
    level.totalkills = 0;
    level.killcount = 0;
    level.totalitems = 0;
    level.totalsecret = 0;
    level.brain_targets.clear();
    level.brain_target_on = 0;
    level.brain_easy = false;
    level.fastparm = false;
    level.respawnmonsters = false;
    level.is_commercial = false;
    level.netgame = false;
    level.deathmatch = 0;
    level.playeringame = [true, false, false, false];
    level.consoleplayer = 0;
    level.pbodies = [None; MAXPLAYERS];
    level.player_mobj = [None; MAXPLAYERS];
    level.bodyque = [None; BODYQUESIZE];
    level.bodyqueslot = 0;
    level.itemrespawnque = [None; ITEMQUESIZE];
    level.iquehead = 0;
    level.iquetail = 0;
    level.level_timer_tics = None;
    if level.compat.contains(CompatFlags::BOOM_BASE) {
        let shareware = level.boom.is_shareware;
        let mut options = BoomOptions::default();
        options.rngseed = 0;
        level.boom = BoomState {
            rng: BoomRng::new(),
            compatibility: false,
            options,
            levelstarttic: 0,
            general_translucency: false,
            pitched_sounds: false,
            autodetect_hom: false,
            idmusnum: 0,
            max_player_corpse: 0,
            is_shareware: shareware,
        };
        level.boom_onground = false;
        level.boom_level_frag_limit = None;
    }
    // Preserve geometry, compat/skill/episode/map (needed by pre-apply
    // validation), texture heights, teleport destinations, and player/deathmatch
    // starts (base-map-derived fields validated by the fingerprints).
}

/// Compare every saved mutable field of a source level/body/RNG against the
/// result of applying an encoded save into a cleared staging clone. This catches
/// any field omitted from (or wrongly restored by) the native extension, not
/// just mismatches within the extension snapshot itself.
fn verify_loaded_matches_source(
    source_level: &Level,
    source_body: &PlayerBody,
    source_rng: &DoomRng,
    loaded_level: &Level,
    loaded_body: &PlayerBody,
    loaded_rng: &DoomRng,
) -> SaveResult<()> {
    macro_rules! chk {
        ($name:literal, $a:expr, $b:expr) => {
            if $a != $b {
                return fail(
                    "consistency.encode.source",
                    format!("loaded state differs from save source at `{}`", $name),
                );
            }
        };
    }
    // Session/world envelope.
    chk!("skill", loaded_level.skill, source_level.skill);
    chk!("episode", loaded_level.episode, source_level.episode);
    chk!("map", loaded_level.map, source_level.map);
    chk!("fastparm", loaded_level.fastparm, source_level.fastparm);
    chk!(
        "respawnmonsters",
        loaded_level.respawnmonsters,
        source_level.respawnmonsters
    );
    chk!(
        "is_commercial",
        loaded_level.is_commercial,
        source_level.is_commercial
    );
    chk!("netgame", loaded_level.netgame, source_level.netgame);
    chk!("deathmatch", loaded_level.deathmatch, source_level.deathmatch);
    chk!(
        "consoleplayer",
        loaded_level.consoleplayer,
        source_level.consoleplayer
    );
    chk!(
        "playeringame",
        loaded_level.playeringame,
        source_level.playeringame
    );
    chk!("compat", loaded_level.compat, source_level.compat);
    chk!("level_time", loaded_level.level_time, source_level.level_time);
    chk!("game_time", loaded_level.game_time, source_level.game_time);
    chk!(
        "total_secrets",
        loaded_level.total_secrets,
        source_level.total_secrets
    );
    chk!("totalkills", loaded_level.totalkills, source_level.totalkills);
    chk!("killcount", loaded_level.killcount, source_level.killcount);
    chk!("totalitems", loaded_level.totalitems, source_level.totalitems);
    chk!("totalsecret", loaded_level.totalsecret, source_level.totalsecret);

    if loaded_level.sectors.len() != source_level.sectors.len() {
        return fail("consistency.encode.source", "sector count changed");
    }
    for (i, (a, b)) in loaded_level
        .sectors
        .iter()
        .zip(source_level.sectors.iter())
        .enumerate()
    {
        chk!("sector.floor_height", a.floor_height, b.floor_height);
        chk!("sector.ceiling_height", a.ceiling_height, b.ceiling_height);
        chk!("sector.light_level", a.light_level, b.light_level);
        chk!("sector.special", a.special, b.special);
        chk!("sector.tag", a.tag, b.tag);
        chk!("sector.floor_pic", a.floor_pic, b.floor_pic);
        chk!("sector.ceiling_pic", a.ceiling_pic, b.ceiling_pic);
        chk!("sector.ceiling_is_sky", a.ceiling_is_sky, b.ceiling_is_sky);
        chk!("sector.has_special_data", a.has_special_data, b.has_special_data);
        chk!("sector.soundtraversed", a.soundtraversed, b.soundtraversed);
        chk!("sector.soundtarget", a.soundtarget, b.soundtarget);
        chk!("sector.thinglist", a.thinglist, b.thinglist);
        if source_level.compat.contains(CompatFlags::BOOM_BASE) {
            chk!("sector.oldspecial", a.oldspecial, b.oldspecial);
            chk!("sector.stairlock", a.stairlock, b.stairlock);
            chk!("sector.prev_sec", a.prev_sec, b.prev_sec);
            chk!("sector.next_sec", a.next_sec, b.next_sec);
            chk!("sector.heightsec", a.heightsec, b.heightsec);
            chk!("sector.floor_xoffs", a.floor_xoffs, b.floor_xoffs);
            chk!("sector.floor_yoffs", a.floor_yoffs, b.floor_yoffs);
            chk!("sector.ceiling_xoffs", a.ceiling_xoffs, b.ceiling_xoffs);
            chk!("sector.ceiling_yoffs", a.ceiling_yoffs, b.ceiling_yoffs);
            chk!("sector.floorlightsec", a.floorlightsec, b.floorlightsec);
            chk!("sector.ceilinglightsec", a.ceilinglightsec, b.ceilinglightsec);
            chk!("sector.bottommap", a.bottommap, b.bottommap);
            chk!("sector.midmap", a.midmap, b.midmap);
            chk!("sector.topmap", a.topmap, b.topmap);
        }
        let _ = i;
    }
    if loaded_level.sides.len() != source_level.sides.len() {
        return fail("consistency.encode.source", "side count changed");
    }
    for (a, b) in loaded_level.sides.iter().zip(source_level.sides.iter()) {
        chk!("side.texture_offset", a.texture_offset, b.texture_offset);
        chk!("side.row_offset", a.row_offset, b.row_offset);
        chk!("side.top_tex", a.top_tex, b.top_tex);
        chk!("side.bottom_tex", a.bottom_tex, b.bottom_tex);
        chk!("side.mid_tex", a.mid_tex, b.mid_tex);
        if source_level.compat.contains(CompatFlags::BOOM_BASE) {
            chk!("side.special", a.special, b.special);
        }
    }
    if loaded_level.lines.len() != source_level.lines.len() {
        return fail("consistency.encode.source", "line count changed");
    }
    for (a, b) in loaded_level.lines.iter().zip(source_level.lines.iter()) {
        chk!("line.flags", a.flags, b.flags);
        chk!("line.special", a.special, b.special);
        chk!("line.tag", a.tag, b.tag);
        chk!("line.front_top_tex", a.front_top_tex, b.front_top_tex);
        chk!("line.front_mid_tex", a.front_mid_tex, b.front_mid_tex);
        chk!("line.front_bot_tex", a.front_bot_tex, b.front_bot_tex);
        chk!("line.back_top_tex", a.back_top_tex, b.back_top_tex);
        chk!("line.back_mid_tex", a.back_mid_tex, b.back_mid_tex);
        chk!("line.back_bot_tex", a.back_bot_tex, b.back_bot_tex);
        if source_level.compat.contains(CompatFlags::BOOM_BASE) {
            chk!("line.tranlump", a.tranlump, b.tranlump);
        }
    }

    // Runtime actors, links, specials, queues, hybrids.
    chk!("things", loaded_level.things, source_level.things);
    chk!("blocklinks", loaded_level.blocklinks, source_level.blocklinks);
    chk!("player_bprev", loaded_level.player_bprev, source_level.player_bprev);
    chk!("player_bnext", loaded_level.player_bnext, source_level.player_bnext);
    chk!("player_bidx", loaded_level.player_bidx, source_level.player_bidx);
    chk!("thinker_order", loaded_level.thinker_order, source_level.thinker_order);
    chk!("doors", loaded_level.doors, source_level.doors);
    chk!("floors", loaded_level.floors, source_level.floors);
    chk!("plats", loaded_level.plats, source_level.plats);
    chk!("ceilings", loaded_level.ceilings, source_level.ceilings);
    chk!("lights", loaded_level.lights, source_level.lights);
    chk!("buttons", loaded_level.buttons, source_level.buttons);
    chk!(
        "brain_targets",
        loaded_level.brain_targets,
        source_level.brain_targets
    );
    chk!(
        "brain_target_on",
        loaded_level.brain_target_on,
        source_level.brain_target_on
    );
    chk!("brain_easy", loaded_level.brain_easy, source_level.brain_easy);
    chk!("bodyque", loaded_level.bodyque, source_level.bodyque);
    chk!(
        "bodyqueslot",
        loaded_level.bodyqueslot,
        source_level.bodyqueslot
    );
    chk!(
        "itemrespawnque",
        loaded_level.itemrespawnque,
        source_level.itemrespawnque
    );
    chk!("iquehead", loaded_level.iquehead, source_level.iquehead);
    chk!("iquetail", loaded_level.iquetail, source_level.iquetail);
    chk!(
        "level_timer_tics",
        loaded_level.level_timer_tics,
        source_level.level_timer_tics
    );
    chk!(
        "next_synthetic_origin_id",
        loaded_level.next_synthetic_origin_id,
        source_level.next_synthetic_origin_id
    );
    chk!("missiles", loaded_level.missiles, source_level.missiles);
    chk!("puffs", loaded_level.puffs, source_level.puffs);
    chk!(
        "teleport_fogs",
        loaded_level.teleport_fogs,
        source_level.teleport_fogs
    );
    if source_level.compat.contains(CompatFlags::BOOM_BASE) {
        chk!("boom.state", loaded_level.boom, source_level.boom);
        chk!("boom_onground", loaded_level.boom_onground, source_level.boom_onground);
        chk!(
            "boom_level_frag_limit",
            loaded_level.boom_level_frag_limit,
            source_level.boom_level_frag_limit
        );
        chk!("elevators", loaded_level.elevators, source_level.elevators);
        chk!(
            "friction_thinkers",
            loaded_level.friction_thinkers,
            source_level.friction_thinkers
        );
        chk!("scrollers", loaded_level.scrollers, source_level.scrollers);
        chk!("pushers", loaded_level.pushers, source_level.pushers);
        chk!("boom_touch", loaded_level.boom_touch, source_level.boom_touch);
    }
    chk!(
        "teleport_dests",
        loaded_level.teleport_dests,
        source_level.teleport_dests
    );
    chk!(
        "playerstarts",
        loaded_level.playerstarts,
        source_level.playerstarts
    );
    chk!(
        "deathmatchstarts",
        loaded_level.deathmatchstarts,
        source_level.deathmatchstarts
    );
    chk!("pbodies", loaded_level.pbodies, source_level.pbodies);
    chk!(
        "player_mobj",
        loaded_level.player_mobj,
        source_level.player_mobj
    );

    if loaded_body != source_body {
        return fail(
            "consistency.encode.source",
            "loaded PlayerBody differs from save source",
        );
    }
    if loaded_rng.rnd_index() != source_rng.rnd_index()
        || loaded_rng.prnd_index() != source_rng.prnd_index()
    {
        return fail(
            "consistency.encode.source",
            format!(
                "loaded RNG differs from save source: expected ({}, {}), got ({}, {})",
                source_rng.rnd_index(),
                source_rng.prnd_index(),
                loaded_rng.rnd_index(),
                loaded_rng.prnd_index()
            ),
        );
    }
    Ok(())
}
/// Self-check invoked by `encode_native_save`: decode the just-encoded bytes
/// and apply them to a clone of the base geometry, then prove the rebuilt
/// extension/state matches the source state field-for-field.
fn verify_encoded_native_save(
    data: &[u8],
    wad: &VanillaWadTables,
    base: &Level,
    body: &PlayerBody,
    rng: &DoomRng,
    expected: &NativeExtension,
    didsecret: bool,
) -> SaveResult<()> {
    let save = decode_native_save(data, wad, base)?;
    let Some(decoded_ext) = &save.extension else {
        return fail(
            "consistency.encode",
            "encoded native save has no extension when decoded",
        );
    };
    verify_native_extensions_equal(expected, decoded_ext)?;
    if save.header.skill != expected.session.skill
        || save.header.episode != expected.session.episode
        || save.header.map != expected.session.map
        || save.header.level_time
            != (((expected.session.level_time as u32) & 0x00ff_ffff) as i32)
    {
        return fail("consistency.encode", "encoded core header disagrees with native session");
    }
    if save.core.player.didsecret != didsecret {
        return fail("consistency.encode", "encoded core didsecret disagrees with app value");
    }
    let mut staging_level = base.clone();
    reset_mutable_for_self_check(&mut staging_level);
    let mut staging_body = *body;
    let mut staging_rng = DoomRng::new();
    let base_fp = base_derived_fingerprint(&staging_level);
    apply_native_staging(&mut staging_level, &mut staging_body, &mut staging_rng, wad, &save)?;
    if base_derived_fingerprint(&staging_level) != base_fp {
        return fail(
            "consistency.encode.base",
            "immutable base map data changed during encoded-save apply",
        );
    }
    verify_transient_reset(&staging_level)?;
    verify_loaded_matches_source(
        base,
        body,
        rng,
        &staging_level,
        &staging_body,
        &staging_rng,
    )?;
    let rebuilt = build_native_extension(
        &staging_level,
        &staging_body,
        &staging_rng,
        wad,
        didsecret,
    )?;
    verify_native_extensions_equal(expected, &rebuilt)?;
    if staging_rng.rnd_index() != rng.rnd_index()
        || staging_rng.prnd_index() != rng.prnd_index()
    {
        return fail(
            "consistency.encode.rng",
            format!(
                "RNG indices changed across encode/decode: expected ({}, {}), got ({}, {})",
                rng.rnd_index(),
                rng.prnd_index(),
                staging_rng.rnd_index(),
                staging_rng.prnd_index()
            ),
        );
    }
    Ok(())
}

/// Convenience: decode + apply a native (or Vanilla-only) save to staging.
///
/// Includes always-on round-trip verification: the applied state must match
/// the decoded save (native extension field-for-field and canonical wire
/// bytes; Vanilla core record-by-record), immutable base-map data and WAD
/// derived fields must be preserved, and transient scratch fields must reset.
pub fn load_native_into_staging(
    data: &[u8],
    wad: &VanillaWadTables,
    level: &mut Level,
    body: &mut PlayerBody,
    rng: &mut DoomRng,
) -> SaveResult<NativeLoadInfo> {
    let base_fp = base_derived_fingerprint(level);
    let save = decode_native_save(data, wad, level)?;
    let info = NativeLoadInfo {
        header: save.header.clone(),
        didsecret: save.didsecret(),
        has_extension: save.has_extension(),
    };
    apply_native_staging(level, body, rng, wad, &save)?;
    if base_derived_fingerprint(level) != base_fp {
        return fail(
            "consistency.load.base",
            "immutable base map/WAD-derived data changed during load apply",
        );
    }
    verify_transient_reset(level)?;
    match &save.extension {
        Some(expected) => {
            let rebuilt = build_native_extension(level, body, rng, wad, info.didsecret)?;
            verify_native_extensions_equal(expected, &rebuilt)?;
        }
        None => verify_vanilla_core_loaded(&save.core, level, body, rng, info.didsecret)?,
    }
    Ok(info)
}

/// Post-build consistency pass run on a staging level/body/RNG before the app
/// commits a load. Builds a non-mutating snapshot of the staging state and
/// validates it with the same structural checks as a native extension; any
/// dangling index, link mismatch, missing active thinker, invalid player
/// weapon/psprite, or single-player invariant violation is rejected before
/// live state is touched.
pub fn validate_loaded_state(
    level: &Level,
    body: &PlayerBody,
    rng: &DoomRng,
    wad: &VanillaWadTables,
    didsecret: bool,
) -> SaveResult<()> {
    let ext = build_native_extension(level, body, rng, wad, didsecret)?;
    validate_native_extension(&ext, level, wad, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::{Path, PathBuf};

    use doom_wad::map::MapLumps;
    use doom_wad::stack::WadStack;

    use crate::compat::CompatLevel;
    use crate::demo::VanillaDemo;
    use crate::intermission::GameMode;
    use crate::player::NetGameConfig;

    const TEST_ANG45: u32 = 0x2000_0000;

    fn workspace_path(rel: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rel)
    }

    fn load_stack(wad_name: &str) -> WadStack {
        let path = workspace_path(wad_name);
        let mut stack = WadStack::new();
        stack
            .add_file_bytes(wad_name, fs::read(&path).unwrap())
            .unwrap();
        stack
    }

    fn format_map_name(mode: GameMode, episode: u8, map: u8) -> String {
        match mode {
            GameMode::Commercial => format!("MAP{:02}", map),
            GameMode::Doom1 => format!("E{}M{}", episode, map),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn make_state_with(
        stack: &WadStack,
        mode: GameMode,
        episode: u8,
        map: u8,
        skill: u8,
        nomonsters: bool,
        fast: bool,
        respawn: bool,
        compat: CompatFlags,
    ) -> (Level, PlayerBody, DoomRng) {
        let map_name = format_map_name(mode, episode, map);
        let lumps = MapLumps::load(stack, &map_name).expect("map lumps");
        let mut rng = DoomRng::new();
        let mut level = Level::from_map_lumps_with_netgame(
            &lumps,
            skill,
            nomonsters,
            NetGameConfig::default(),
            compat,
            &mut rng,
        )
        .expect("base level");
        level.episode = episode;
        level.map = map;
        level.is_commercial = mode == GameMode::Commercial;
        level.fastparm = fast || skill == 4;
        level.respawnmonsters = respawn || skill == 4;
        level.load_texture_heights(stack);

        let start = lumps
            .things
            .iter()
            .rfind(|t| t.thing_type == 1)
            .expect("player 1 start");
        let x = Fixed::from_int(start.x as i32);
        let y = Fixed::from_int(start.y as i32);
        let deg = start.angle.rem_euclid(360) as u32;
        let angle = if deg % 45 == 0 {
            TEST_ANG45.wrapping_mul(deg / 45)
        } else {
            ((deg as f64) * (4_294_967_296.0 / 360.0)).round() as u32
        };
        let ss_idx = level.point_in_subsector(x, y);
        let sec_idx = level
            .subsectors
            .get(ss_idx)
            .map(|s| s.sector)
            .unwrap_or(0);
        let sec = &level.sectors[sec_idx];
        let mut body = PlayerBody::spawn_with_tables(
            &level.tables,
            x,
            y,
            sec.floor_height,
            sec.ceiling_height,
            angle,
        );
        body.player_index = 0;
        level.player_link(&body);
        (level, body, rng)
    }

    fn make_doom1_state(stack: &WadStack) -> (Level, PlayerBody, DoomRng) {
        make_state_with(
            stack,
            GameMode::Doom1,
            1,
            1,
            3,
            false,
            false,
            false,
            CompatLevel::UltimateDoom.flags(),
        )
    }

    fn encode_test_save(
        stack: &WadStack,
        level: &Level,
        body: &PlayerBody,
        rng: &DoomRng,
        description: &str,
    ) -> Vec<u8> {
        let wad = VanillaWadTables::from_stack(stack).unwrap();
        encode_native_save(level, body, rng, &wad, description, false).unwrap()
    }

    fn u32_at(data: &[u8], off: usize) -> u32 {
        u32::from_le_bytes(data[off..off + 4].try_into().unwrap())
    }

    fn extension_offset(data: &[u8]) -> usize {
        let positions: Vec<usize> = data
            .windows(NATIVE_MAGIC.len())
            .enumerate()
            .filter_map(|(i, w)| (w == NATIVE_MAGIC).then_some(i))
            .collect();
        assert_eq!(positions.len(), 1, "expected exactly one native extension magic");
        positions[0]
    }

    fn sections_of(data: &[u8]) -> (usize, Vec<([u8; 4], Vec<u8>)>) {
        let ext = extension_offset(data);
        let payload_len = u32_at(data, ext + 12) as usize;
        assert_eq!(ext + NATIVE_HEADER_SIZE + payload_len, data.len());
        let mut pos = ext + NATIVE_HEADER_SIZE;
        let mut sections = Vec::new();
        while pos < data.len() {
            assert!(pos + 8 <= data.len());
            let mut tag = [0u8; 4];
            tag.copy_from_slice(&data[pos..pos + 4]);
            let len = u32_at(data, pos + 4) as usize;
            let body = pos + 8;
            assert!(body + len <= data.len());
            sections.push((tag, data[body..body + len].to_vec()));
            pos = body + len;
        }
        (ext, sections)
    }

    fn section_bounds(data: &[u8], tag: [u8; 4]) -> (usize, usize) {
        let (ext, _) = sections_of(data);
        let mut pos = ext + NATIVE_HEADER_SIZE;
        while pos < data.len() {
            let mut cur = [0u8; 4];
            cur.copy_from_slice(&data[pos..pos + 4]);
            let len = u32_at(data, pos + 4) as usize;
            if cur == tag {
                return (pos + 8, len);
            }
            pos += 8 + len;
        }
        panic!("section {:?} not found", tag);
    }

    fn build_with_sections(data: &[u8], sections: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
        build_with_sections_version(data, sections, NATIVE_VERSION)
    }

    fn build_with_sections_version(
        data: &[u8],
        sections: &[([u8; 4], Vec<u8>)],
        version: u16,
    ) -> Vec<u8> {
        let ext = extension_offset(data);
        let mut body = Writer::new(MAX_NATIVE_SAVE_SIZE);
        for (tag, payload) in sections {
            body.write_bytes(tag).unwrap();
            body.write_u32(payload.len() as u32).unwrap();
            body.write_bytes(payload).unwrap();
        }
        let payload = body.into_bytes();
        let mut out = Writer::new(MAX_NATIVE_SAVE_SIZE);
        out.write_bytes(&data[..ext]).unwrap();
        out.write_bytes(&NATIVE_MAGIC).unwrap();
        out.write_u16(version).unwrap();
        out.write_u16(NATIVE_FLAGS_NONE).unwrap();
        out.write_u32(payload.len() as u32).unwrap();
        out.write_u32(crc32_ieee(&payload)).unwrap();
        out.write_bytes(&payload).unwrap();
        out.into_bytes()
    }

    fn replace_section(data: &[u8], tag: [u8; 4], payload: Vec<u8>) -> Vec<u8> {
        let (_ext, mut sections) = sections_of(data);
        let mut found = false;
        for (t, p) in &mut sections {
            if *t == tag {
                *p = payload.clone();
                found = true;
            }
        }
        assert!(found, "section {:?} not found", tag);
        build_with_sections(data, &sections)
    }

    fn recompute_crc(mut data: Vec<u8>) -> Vec<u8> {
        let ext = extension_offset(&data);
        let len = u32_at(&data, ext + 12) as usize;
        assert_eq!(ext + NATIVE_HEADER_SIZE + len, data.len());
        let crc = crc32_ieee(&data[ext + NATIVE_HEADER_SIZE..]);
        data[ext + 16..ext + 20].copy_from_slice(&crc.to_le_bytes());
        data
    }

    fn mutate_section(data: &[u8], tag: [u8; 4], offset: usize, value: &[u8]) -> Vec<u8> {
        let (body, len) = section_bounds(data, tag);
        assert!(offset + value.len() <= len);
        let mut out = data.to_vec();
        out[body + offset..body + offset + value.len()].copy_from_slice(value);
        recompute_crc(out)
    }

    fn assert_decode_err(data: &[u8], wad: &VanillaWadTables, base: &Level, context: &str) {
        let err = match decode_native_save(data, wad, base) {
            Ok(_) => panic!("decode accepted malformed save (expected context {})", context),
            Err(err) => err,
        };
        assert_eq!(err.context, context, "unexpected error: {}", err);
    }

    fn tick_demo_range(
        demo: &VanillaDemo,
        level: &mut Level,
        body: &mut PlayerBody,
        rng: &mut DoomRng,
        start: usize,
        end: usize,
    ) {
        for tic_idx in start..end {
            let mut cmd = demo
                .cmds_for_tic(tic_idx)
                .expect("demo tic exists")[0]
                .expect("single-player ticcmd");
            if (cmd.buttons & 0x80) != 0 {
                cmd.buttons = 0;
            }
            level.game_time = tic_idx as i32;
            body.tick_movement_in_level(&cmd, level, rng);
        }
    }

    fn verify_demo_determinism(wad_name: &str, demo_rel: &str, compat: CompatFlags, mode: GameMode) {
        let stack = load_stack(wad_name);
        let demo_bytes = fs::read(workspace_path(demo_rel)).expect("demo file");
        let demo = VanillaDemo::parse(&demo_bytes).expect("parse demo");
        assert!(!demo.header.is_netgame(), "determinism demo must be single-player");

        let (mut level, mut body, mut rng) = make_state_with(
            &stack,
            mode,
            demo.header.episode.max(1),
            demo.header.map.max(1),
            demo.header.skill,
            demo.header.nomonsters,
            demo.header.fast,
            demo.header.respawn,
            compat,
        );

        let save_tic = 64usize;
        let run_tic = 128usize;
        assert!(
            demo.num_game_tics() >= save_tic + run_tic,
            "demo {} too short ({} tics)",
            demo_rel,
            demo.num_game_tics()
        );
        tick_demo_range(&demo, &mut level, &mut body, &mut rng, 0, save_tic);

        let wad = VanillaWadTables::from_stack(&stack).unwrap();
        let saved = encode_native_save(&level, &body, &rng, &wad, "DEMO DETERMINISM", false)
            .expect("encode demo save");

        let (mut loaded_level, mut loaded_body, mut loaded_rng) = make_state_with(
            &stack,
            mode,
            demo.header.episode.max(1),
            demo.header.map.max(1),
            demo.header.skill,
            demo.header.nomonsters,
            demo.header.fast,
            demo.header.respawn,
            compat,
        );
        let info = load_native_into_staging(
            &saved,
            &wad,
            &mut loaded_level,
            &mut loaded_body,
            &mut loaded_rng,
        )
        .expect("load demo save");
        assert!(info.has_extension);
        validate_loaded_state(
            &loaded_level,
            &loaded_body,
            &loaded_rng,
            &wad,
            info.didsecret,
        )
        .expect("valid loaded demo state");

        tick_demo_range(
            &demo,
            &mut level,
            &mut body,
            &mut rng,
            save_tic,
            save_tic + run_tic,
        );
        tick_demo_range(
            &demo,
            &mut loaded_level,
            &mut loaded_body,
            &mut loaded_rng,
            save_tic,
            save_tic + run_tic,
        );

        let original = encode_native_save(&level, &body, &rng, &wad, "DEMO AFTER", false)
            .expect("encode original continuation");
        let restored = encode_native_save(
            &loaded_level,
            &loaded_body,
            &loaded_rng,
            &wad,
            "DEMO AFTER",
            false,
        )
        .expect("encode loaded continuation");
        assert_eq!(
            original, restored,
            "save/load changed demo continuation determinism for {}",
            demo_rel
        );
        assert_eq!(level.level_time, loaded_level.level_time);
        assert_eq!(level.killcount, loaded_level.killcount);
        assert_eq!(body.x, loaded_body.x);
        assert_eq!(body.y, loaded_body.y);
        assert_eq!(body.health, loaded_body.health);
    }

    fn valid_header_bytes() -> Vec<u8> {
        let mut b = vec![0u8; 50];
        b[..9].copy_from_slice(b"TEST SAVE");
        b[24..36].copy_from_slice(b"version 110\0");
        b[40] = 2; // skill
        b[41] = 1; // episode
        b[42] = 1; // map
        b[43] = 1; // playeringame[0]
        b[47] = 0x01;
        b[48] = 0x02;
        b[49] = 0x03; // leveltime = 0x010203
        b
    }

    #[test]
    fn cheat_messages_roundtrip_through_wire_table() {
        let keys = [
            (MessageKey::CheatMusic, "Music Change", 43u16),
            (MessageKey::CheatNoMusic, "IMPOSSIBLE SELECTION", 44),
            (MessageKey::CheatGodOn, "Degreelessness Mode On", 45),
            (MessageKey::CheatGodOff, "Degreelessness Mode Off", 46),
            (MessageKey::CheatAmmoNoKey, "Ammo (no keys) Added", 47),
            (MessageKey::CheatAmmoKeys, "Very Happy Ammo Added", 48),
            (MessageKey::CheatNoClipOn, "No Clipping Mode ON", 49),
            (MessageKey::CheatNoClipOff, "No Clipping Mode OFF", 50),
            (
                MessageKey::CheatBehold,
                "inVuln, Str, Inviso, Rad, Allmap, or Lite-amp",
                51,
            ),
            (MessageKey::CheatBeholdX, "Power-up Toggled", 52),
            (MessageKey::CheatChoppers, "... doesn't suck - GM", 53),
            (MessageKey::CheatClev, "Changing Level...", 54),
        ];
        for (key, text, wire) in keys {
            assert_eq!(key.default_text(), text);
            assert_eq!(key.wire_id(), wire);
            let id = message_to_wire(Some(key)).expect("cheat message must be whitelisted");
            assert_eq!(id, wire);
            assert_eq!(message_from_wire(id).unwrap(), Some(key));
        }
        for id in 0..MessageKey::COUNT {
            let key = MessageKey::from_wire(id).unwrap();
            assert_eq!(message_from_wire(message_to_wire(Some(key)).unwrap()).unwrap(), Some(key));
        }
        assert_eq!(message_from_wire(u16::MAX).unwrap(), None);
        assert!(message_from_wire(MessageKey::COUNT).is_err());
    }

    #[test]
    fn description_roundtrip_zero_pads_and_rejects_invalid() {
        let raw = encode_description("TEST SAVE").unwrap();
        assert_eq!(&raw[..9], b"TEST SAVE");
        assert!(raw[9..].iter().all(|&b| b == 0));
        assert_eq!(decode_description(&raw), "TEST SAVE");

        let max = "A".repeat(SAVESTRINGSIZE - 1);
        let raw = encode_description(&max).unwrap();
        assert_eq!(&raw[..23], max.as_bytes());
        assert_eq!(raw[23], 0);

        let too_long = "A".repeat(SAVESTRINGSIZE);
        assert_eq!(encode_description(&too_long).unwrap_err().context, "description");
        assert_eq!(encode_description("bad\n").unwrap_err().context, "description");
        assert_eq!(encode_description("bad\u{7f}").unwrap_err().context, "description");
        assert_eq!(encode_description("caf\u{e9}").unwrap_err().context, "description");
    }

    #[test]
    fn decode_description_stops_at_nul_and_sanitizes() {
        let mut raw = [0u8; SAVESTRINGSIZE];
        raw[0] = b'A';
        raw[1] = 0x01;
        raw[2] = b'B';
        raw[3] = 0;
        raw[4] = b'C';
        assert_eq!(decode_description(&raw), "A?B");
    }

    #[test]
    fn parse_header_accepts_valid_vanilla_header() {
        let header = parse_header(&valid_header_bytes()).unwrap();
        assert_eq!(header.description_string(), "TEST SAVE");
        assert_eq!(header.skill, 2);
        assert_eq!(header.episode, 1);
        assert_eq!(header.map, 1);
        assert_eq!(header.playeringame, [true, false, false, false]);
        assert_eq!(header.level_time, 0x010203);
        assert_eq!(header.description[23], 0);
    }

    #[test]
    fn parse_header_rejects_truncated_and_invalid_fields() {
        let valid = valid_header_bytes();
        for len in [0usize, 1, 23, 24, 49] {
            assert_eq!(parse_header(&valid[..len]).unwrap_err().context, "header");
        }

        let mut bad = valid.clone();
        bad[24..36].copy_from_slice(b"version 111\0");
        assert_eq!(parse_header(&bad).unwrap_err().context, "header.version");

        let mut bad = valid.clone();
        bad[40] = 5;
        assert_eq!(parse_header(&bad).unwrap_err().context, "header.skill");

        let mut bad = valid.clone();
        bad[41] = 0;
        assert_eq!(parse_header(&bad).unwrap_err().context, "header.episode_map");

        let mut bad = valid.clone();
        bad[42] = 0;
        assert_eq!(parse_header(&bad).unwrap_err().context, "header.episode_map");

        let mut bad = valid.clone();
        bad[43] = 2;
        assert_eq!(parse_header(&bad).unwrap_err().context, "header.playeringame");

        let mut bad = valid;
        bad[43..47].fill(0);
        assert_eq!(parse_header(&bad).unwrap_err().context, "header.playeringame");
    }

    #[test]
    fn primitives_writer_reader_roundtrip_and_bounds() {
        let mut w = Writer::new(128);
        w.write_i8(-7).unwrap();
        w.write_u8(0xAB).unwrap();
        w.write_i16(-1234).unwrap();
        w.write_u16(0xBEEF).unwrap();
        w.write_i32(-0x0123_4567).unwrap();
        w.write_u32(0xDEAD_BEEF).unwrap();
        w.write_u64(0x0123_4567_89AB_CDEF).unwrap();
        w.write_name8(b"FLOOR1\0\0").unwrap();
        w.write_bytes(&[1, 2, 3]).unwrap();
        w.align4().unwrap();
        assert_eq!(w.len() % 4, 0);
        write_leveltime24(&mut w, 0x0134_5678).unwrap();
        let bytes = w.into_bytes();
        assert_eq!(&bytes[bytes.len() - 3..], &[0x34, 0x56, 0x78]);

        let mut r = Reader::new(&bytes);
        assert_eq!(r.read_i8("i8").unwrap(), -7);
        assert_eq!(r.read_u8("u8").unwrap(), 0xAB);
        assert_eq!(r.read_i16("i16").unwrap(), -1234);
        assert_eq!(r.read_u16("u16").unwrap(), 0xBEEF);
        assert_eq!(r.read_i32("i32").unwrap(), -0x0123_4567);
        assert_eq!(r.read_u32("u32").unwrap(), 0xDEAD_BEEF);
        assert_eq!(r.read_u64("u64").unwrap(), 0x0123_4567_89AB_CDEF);
        assert_eq!(r.read_name8("name").unwrap(), *b"FLOOR1\0\0");
        assert_eq!(r.read_bytes(3, "bytes").unwrap(), &[1, 2, 3]);
        r.align4("align").unwrap();
        assert_eq!(r.read_leveltime24("leveltime").unwrap(), 0x0034_5678);
        r.expect_eof("eof").unwrap();

        let mut lw = Writer::new(8);
        write_leveltime24(&mut lw, -1).unwrap();
        assert_eq!(lw.as_slice(), &[0, 0, 0]);

        assert_eq!(
            Reader::new(&[1, 2, 3]).read_u32("trunc").unwrap_err().context,
            "trunc"
        );
        assert_eq!(
            Reader::new(&[]).read_u8("empty").unwrap_err().context,
            "empty"
        );
        assert_eq!(
            Reader::new(&[1, 2, 3, 4, 5]).skip(6, "skip").unwrap_err().context,
            "skip"
        );

        let mut tiny = Writer::new(3);
        assert_eq!(tiny.write_u32(1).unwrap_err().context, "write");
        assert_eq!(tiny.len(), 0);
        tiny.write_bytes(&[1, 2, 3]).unwrap();
        assert_eq!(tiny.write_u8(4).unwrap_err().context, "write");
        assert_eq!(tiny.align4().unwrap_err().context, "write");
    }

    #[test]
    fn vanilla_core_roundtrip_truncates_time_and_clears_rng() {
        let stack = load_stack("doom.wad");
        let (mut level, mut body, mut rng) = make_doom1_state(&stack);
        let wad = VanillaWadTables::from_stack(&stack).unwrap();
        let _ = rng.p_random();
        let _ = rng.m_random();
        body.health = 61;
        body.armortype = 2;
        level.level_time = 0x0123_4567;
        level.game_time = 0x0123_4567;

        let bytes = encode_vanilla_core(&level, &body, &wad, "VANILLA CORE")
            .expect("encode Vanilla core");
        let header = parse_header(&bytes).unwrap();
        assert_eq!(header.level_time, 0x0023_4567);
        assert_eq!(header.description_string(), "VANILLA CORE");

        let decoded = decode_vanilla_core(&bytes, &wad, &level).unwrap();
        assert_eq!(decoded.header.level_time, 0x0023_4567);
        assert_eq!(decoded.player.health, 61);

        let mut trailing = bytes.clone();
        trailing.push(0);
        assert_eq!(
            decode_vanilla_core(&trailing, &wad, &level)
                .unwrap_err()
                .context,
            "save.trailing"
        );

        let (mut fresh_level, mut fresh_body, mut fresh_rng) = make_doom1_state(&stack);
        let _ = fresh_rng.p_random();
        let _ = fresh_rng.m_random();
        let loaded_header =
            load_vanilla_into_staging(&bytes, &wad, &mut fresh_level, &mut fresh_body, &mut fresh_rng)
                .unwrap();
        assert_eq!(loaded_header.level_time, 0x0023_4567);
        assert_eq!(fresh_level.level_time, 0x0023_4567);
        assert_eq!(fresh_level.game_time, 0x0023_4567);
        assert_eq!(fresh_rng.rnd_index(), 0);
        assert_eq!(fresh_rng.prnd_index(), 0);
        assert_eq!(fresh_body.health, body.health);
        assert_eq!(fresh_body.armortype, body.armortype);
    }

    #[test]
    fn native_roundtrip_preserves_extension_and_core_only_loads_vanilla() {
        let stack = load_stack("doom.wad");
        let (mut level, mut body, mut rng) = make_doom1_state(&stack);
        let wad = VanillaWadTables::from_stack(&stack).unwrap();
        let _ = rng.p_random();
        let _ = rng.m_random();
        body.health = 42;
        body.armorpoints = 77;
        body.armortype = 2;
        body.allmap_tics = 123;
        body.cheats = 3;
        body.cards[1] = true;
        level.level_time = 77;
        level.game_time = 91;

        let saved = encode_native_save(&level, &body, &rng, &wad, "NATIVE ROUNDTRIP", true)
            .expect("encode native save");
        let decoded = decode_native_save(&saved, &wad, &level).unwrap();
        assert!(decoded.has_extension());
        assert!(decoded.didsecret());
        assert_eq!(decoded.header.description_string(), "NATIVE ROUNDTRIP");
        let ext = decoded.extension.as_ref().unwrap();
        assert_eq!(ext.session.level_time, 77);
        assert_eq!(ext.session.game_time, 91);
        assert!(!ext.session.deh_active);
        assert_eq!(ext.session.deh_fingerprint, 0);

        let (mut loaded_level, mut loaded_body, mut loaded_rng) = make_doom1_state(&stack);
        let info = load_native_into_staging(
            &saved,
            &wad,
            &mut loaded_level,
            &mut loaded_body,
            &mut loaded_rng,
        )
        .unwrap();
        assert!(info.has_extension);
        assert!(info.didsecret);
        validate_loaded_state(&loaded_level, &loaded_body, &loaded_rng, &wad, info.didsecret)
            .unwrap();
        assert_eq!(loaded_level.level_time, 77);
        assert_eq!(loaded_level.game_time, 91);
        assert_eq!(loaded_body.health, 42);
        assert!(loaded_body.cards[1]);
        assert_eq!(
            (loaded_rng.rnd_index(), loaded_rng.prnd_index()),
            (rng.rnd_index(), rng.prnd_index())
        );
        let reencoded =
            encode_native_save(&loaded_level, &loaded_body, &loaded_rng, &wad, "NATIVE ROUNDTRIP", true)
                .unwrap();
        assert_eq!(reencoded, saved);

        let core_end = extension_offset(&saved);
        assert_eq!(saved[core_end - 1], CONSISTENCY_BYTE);
        let core = &saved[..core_end];
        let decoded_core = decode_native_save(core, &wad, &level).unwrap();
        assert!(!decoded_core.has_extension());

        let (mut core_level, mut core_body, mut core_rng) = make_doom1_state(&stack);
        let core_info =
            load_native_into_staging(core, &wad, &mut core_level, &mut core_body, &mut core_rng)
                .unwrap();
        assert!(!core_info.has_extension);
        assert_eq!(core_level.level_time, 77);
        assert_eq!(core_level.game_time, 77);
        assert_eq!(core_rng.rnd_index(), 0);
        assert_eq!(core_rng.prnd_index(), 0);
    }

    #[test]
    fn malformed_core_and_extension_reject_without_panicking() {
        let stack = load_stack("doom.wad");
        let (level, body, rng) = make_doom1_state(&stack);
        let wad = VanillaWadTables::from_stack(&stack).unwrap();
        let saved = encode_test_save(&stack, &level, &body, &rng, "MALFORMED");
        let ext = extension_offset(&saved);
        let payload_len = u32_at(&saved, ext + 12);
        assert_eq!(saved[ext - 1], CONSISTENCY_BYTE);

        let mut bad = saved.clone();
        bad[ext] = b'X';
        assert_decode_err(&bad, &wad, &level, "native.magic");

        let mut bad = saved.clone();
        bad[ext + 8..ext + 10].copy_from_slice(&(NATIVE_VERSION + 1).to_le_bytes());
        assert_decode_err(&bad, &wad, &level, "native.version");

        let mut bad = saved.clone();
        bad[ext + 10..ext + 12].copy_from_slice(&1u16.to_le_bytes());
        assert_decode_err(&bad, &wad, &level, "native.flags");

        let mut bad = saved.clone();
        bad[ext + 12..ext + 16].copy_from_slice(&(payload_len + 1).to_le_bytes());
        assert_decode_err(&bad, &wad, &level, "native.length");

        let mut bad = saved.clone();
        bad[ext + 16] ^= 1;
        assert_decode_err(&bad, &wad, &level, "native.checksum");

        assert_decode_err(&saved[..saved.len() - 1], &wad, &level, "native.length");

        let mut short_trailing = saved[..ext].to_vec();
        short_trailing.extend_from_slice(&[1, 2, 3, 4, 5]);
        assert_decode_err(&short_trailing, &wad, &level, "native.header");

        let mut garbage_trailing = saved[..ext].to_vec();
        garbage_trailing.extend_from_slice(&[0xAA; 24]);
        assert_decode_err(&garbage_trailing, &wad, &level, "native.magic");

        let mut bad_consistency = saved.clone();
        bad_consistency[ext - 1] = 0x1c;
        assert_decode_err(&bad_consistency, &wad, &level, "consistency");

        let mut unknown_tag = saved.clone();
        unknown_tag[ext + NATIVE_HEADER_SIZE..ext + NATIVE_HEADER_SIZE + 4]
            .copy_from_slice(b"XXXX");
        let unknown_tag = recompute_crc(unknown_tag);
        assert_decode_err(&unknown_tag, &wad, &level, "native.section.tag");

        let (_ext, sections) = sections_of(&saved);
        let mut duplicate_sections = sections.clone();
        duplicate_sections[1].0 = duplicate_sections[0].0;
        let duplicate = build_with_sections(&saved, &duplicate_sections);
        assert_decode_err(&duplicate, &wad, &level, "native.section.duplicate");

        let missing_sections: Vec<_> = sections
            .iter()
            .filter(|(tag, _)| *tag != NATIVE_TAG_HYBRIDS)
            .cloned()
            .collect();
        let missing = build_with_sections(&saved, &missing_sections);
        assert_decode_err(&missing, &wad, &level, "native.sections");

        let mut bad_section_len = saved.clone();
        let len_off = ext + NATIVE_HEADER_SIZE + 4;
        bad_section_len[len_off..len_off + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        let bad_section_len = recompute_crc(bad_section_len);
        assert_decode_err(&bad_section_len, &wad, &level, "native.section.len");

        let (player_body, player_len) = section_bounds(&saved, NATIVE_TAG_PLAYER);
        let mut trailing_section = saved[player_body..player_body + player_len].to_vec();
        trailing_section.push(0);
        let trailing_section = replace_section(&saved, NATIVE_TAG_PLAYER, trailing_section);
        assert_decode_err(&trailing_section, &wad, &level, "native.section.trailing");

        let truncated_section = saved[player_body..player_body + 10].to_vec();
        let truncated_section = replace_section(&saved, NATIVE_TAG_PLAYER, truncated_section);
        assert_decode_err(&truncated_section, &wad, &level, "player.z");

        for &len in &[0usize, 1, 24, 49, 50, 55, 100, ext / 2, ext - 1] {
            if len < ext {
                assert!(
                    decode_native_save(&saved[..len], &wad, &level).is_err(),
                    "truncated prefix {} accepted",
                    len
                );
            }
        }

        let oversized = vec![0u8; MAX_NATIVE_SAVE_SIZE + 1];
        let err = decode_native_save(&oversized, &wad, &level).unwrap_err();
        assert_eq!(err.context, "save");
    }

    #[test]
    fn invalid_native_indices_and_enums_are_rejected() {
        let stack = load_stack("doom.wad");
        let (level, body, rng) = make_doom1_state(&stack);
        let wad = VanillaWadTables::from_stack(&stack).unwrap();
        let saved = encode_test_save(&stack, &level, &body, &rng, "ENUMS");

        // Session identity, compat, timing, and single-player invariants.
        let (sess, _) = section_bounds(&saved, NATIVE_TAG_SESSION);
        let mut compat = saved[sess + 34..sess + 38].to_vec();
        compat[0] ^= 1;
        assert_decode_err(
            &mutate_section(&saved, NATIVE_TAG_SESSION, 20, &[9]),
            &wad,
            &level,
            "native.session",
        );
        assert_decode_err(
            &mutate_section(&saved, NATIVE_TAG_SESSION, 26, &[1]),
            &wad,
            &level,
            "native.session",
        );
        assert_decode_err(
            &mutate_section(&saved, NATIVE_TAG_SESSION, 33, &[1]),
            &wad,
            &level,
            "native.session.didsecret",
        );
        assert_decode_err(
            &mutate_section(&saved, NATIVE_TAG_SESSION, 34, &compat),
            &wad,
            &level,
            "native.session.compat",
        );
        assert_decode_err(
            &mutate_section(
                &saved,
                NATIVE_TAG_SESSION,
                38,
                &(level.level_time + 1).to_le_bytes(),
            ),
            &wad,
            &level,
            "native.session.time",
        );
        let mut wad_fp = saved.clone();
        wad_fp[sess + 4] ^= 1;
        let wad_fp = recompute_crc(wad_fp);
        assert_decode_err(&wad_fp, &wad, &level, "native.session.wad");
        let mut map_fp = saved.clone();
        map_fp[sess + 12] ^= 1;
        let map_fp = recompute_crc(map_fp);
        assert_decode_err(&map_fp, &wad, &level, "native.session.map");

        // World overlay enum/ref checks.
        let (world, _) = section_bounds(&saved, NATIVE_TAG_WORLD);
        let sky = saved[world + 4 + 30] ^ 1;
        assert_decode_err(
            &mutate_section(&saved, NATIVE_TAG_WORLD, 4 + 30, &[sky]),
            &wad,
            &level,
            "native.world.sector",
        );
        assert_decode_err(
            &mutate_section(&saved, NATIVE_TAG_WORLD, 4 + 36, &[9]),
            &wad,
            &level,
            "world.sector.soundtarget",
        );

        // Player fields, weapon indices, psprite/flash tables.
        let (_, player_len) = section_bounds(&saved, NATIVE_TAG_PLAYER);
        assert_eq!(player_len, 283);
        assert_decode_err(
            &mutate_section(&saved, NATIVE_TAG_PLAYER, 100, &(-1i32).to_le_bytes()),
            &wad,
            &level,
            "native.player.health",
        );
        assert_decode_err(
            &mutate_section(&saved, NATIVE_TAG_PLAYER, 108, &3i32.to_le_bytes()),
            &wad,
            &level,
            "native.player.armortype",
        );
        assert_decode_err(
            &mutate_section(&saved, NATIVE_TAG_PLAYER, 112, &[0x7f]),
            &wad,
            &level,
            "player.playerstate",
        );
        assert_decode_err(
            &mutate_section(&saved, NATIVE_TAG_PLAYER, 113, &33i32.to_le_bytes()),
            &wad,
            &level,
            "native.player.extralight",
        );
        assert_decode_err(
            &mutate_section(&saved, NATIVE_TAG_PLAYER, 125, &4i32.to_le_bytes()),
            &wad,
            &level,
            "native.player.colormap",
        );
        assert_decode_err(
            &mutate_section(&saved, NATIVE_TAG_PLAYER, 197, &[9]),
            &wad,
            &level,
            "player.readyweapon",
        );
        assert_decode_err(
            &mutate_section(&saved, NATIVE_TAG_PLAYER, 198, &[10]),
            &wad,
            &level,
            "player.pendingweapon",
        );
        assert_decode_err(
            &mutate_section(&saved, NATIVE_TAG_PLAYER, 245, &[0xff]),
            &wad,
            &level,
            "player.psprite.state",
        );
        assert_decode_err(
            &mutate_section(&saved, NATIVE_TAG_PLAYER, 266, &[0xff]),
            &wad,
            &level,
            "player.flash.state",
        );

        // Unified thinker order tag/index validation.
        let (thinkers, _) = section_bounds(&saved, NATIVE_TAG_THINKERS);
        let thinker_count = u32_at(&saved, thinkers) as usize;
        assert!(thinker_count > 0);
        let mut player_entry = None;
        for i in 0..thinker_count {
            if saved[thinkers + 4 + i * 5] == 0 {
                player_entry = Some(i);
                break;
            }
        }
        let player_i = player_entry.expect("Player(0) thinker present");
        assert_decode_err(
            &mutate_section(&saved, NATIVE_TAG_THINKERS, 4, &[0xff]),
            &wad,
            &level,
            "thinkers.tag",
        );
        assert_decode_err(
            &mutate_section(
                &saved,
                NATIVE_TAG_THINKERS,
                4 + player_i * 5 + 1,
                &1u32.to_le_bytes(),
            ),
            &wad,
            &level,
            "native.thinkers",
        );

        // Mobj tables and indices (record 0 starts after the section count).
        let (mobjs, _) = section_bounds(&saved, NATIVE_TAG_MOBJS);
        assert!(u32_at(&saved, mobjs) > 0);
        assert_decode_err(
            &mutate_section(&saved, NATIVE_TAG_MOBJS, 4 + 2, &u32::MAX.to_le_bytes()),
            &wad,
            &level,
            "mobj.type",
        );
        assert_decode_err(
            &mutate_section(&saved, NATIVE_TAG_MOBJS, 4 + 6, &u32::MAX.to_le_bytes()),
            &wad,
            &level,
            "mobj.state",
        );
        assert_decode_err(
            &mutate_section(&saved, NATIVE_TAG_MOBJS, 4 + 10, &u32::MAX.to_le_bytes()),
            &wad,
            &level,
            "mobj.sprite",
        );
        assert_decode_err(
            &mutate_section(&saved, NATIVE_TAG_MOBJS, 4 + 58, &u32::MAX.to_le_bytes()),
            &wad,
            &level,
            "native.mobj.subsector",
        );
        assert_decode_err(
            &mutate_section(&saved, NATIVE_TAG_MOBJS, 4 + 78, &[9]),
            &wad,
            &level,
            "mobj.movedir",
        );
        assert_decode_err(
            &mutate_section(&saved, NATIVE_TAG_MOBJS, 4 + 92, &[9]),
            &wad,
            &level,
            "mobj.target",
        );

        // Crafted SPEC payloads exercise every special enum wire table.
        let mut door = Writer::new(4096);
        door.write_u32(1).unwrap(); // one door
        door.write_u32(0).unwrap(); // sector
        door.write_u32(99).unwrap(); // invalid door type
        door.write_zeros(12).unwrap();
        assert_decode_err(
            &replace_section(&saved, NATIVE_TAG_SPECIALS, door.into_bytes()),
            &wad,
            &level,
            "special.door.type",
        );

        let mut floor = Writer::new(4096);
        floor.write_u32(0).unwrap(); // doors
        floor.write_u32(1).unwrap(); // one floor
        floor.write_u32(0).unwrap(); // sector
        floor.write_u32(99).unwrap(); // invalid floor type
        floor.write_zeros(12).unwrap();
        assert_decode_err(
            &replace_section(&saved, NATIVE_TAG_SPECIALS, floor.into_bytes()),
            &wad,
            &level,
            "special.floor.type",
        );

        let mut floor_crush = Writer::new(4096);
        floor_crush.write_u32(0).unwrap();
        floor_crush.write_u32(1).unwrap();
        floor_crush.write_u32(0).unwrap(); // sector
        floor_crush.write_u32(0).unwrap(); // valid floor type
        floor_crush.write_u8(3).unwrap(); // invalid crush mode
        floor_crush.write_zeros(11).unwrap();
        assert_decode_err(
            &replace_section(&saved, NATIVE_TAG_SPECIALS, floor_crush.into_bytes()),
            &wad,
            &level,
            "floor.crush",
        );

        let mut plat = Writer::new(4096);
        plat.write_u32(0).unwrap(); // doors
        plat.write_u32(0).unwrap(); // floors
        plat.write_u32(1).unwrap(); // one plat
        plat.write_u32(0).unwrap(); // sector
        plat.write_u32(99).unwrap(); // invalid plat type
        plat.write_zeros(12).unwrap();
        assert_decode_err(
            &replace_section(&saved, NATIVE_TAG_SPECIALS, plat.into_bytes()),
            &wad,
            &level,
            "special.plat.type",
        );

        let mut plat_status = Writer::new(4096);
        plat_status.write_u32(0).unwrap();
        plat_status.write_u32(0).unwrap();
        plat_status.write_u32(1).unwrap();
        plat_status.write_u32(0).unwrap(); // sector
        plat_status.write_u32(0).unwrap(); // plat type
        plat_status.write_u32(99).unwrap(); // invalid status
        plat_status.write_zeros(8).unwrap();
        assert_decode_err(
            &replace_section(&saved, NATIVE_TAG_SPECIALS, plat_status.into_bytes()),
            &wad,
            &level,
            "plat.status",
        );

        let mut ceiling = Writer::new(4096);
        ceiling.write_u32(0).unwrap(); // doors
        ceiling.write_u32(0).unwrap(); // floors
        ceiling.write_u32(0).unwrap(); // plats
        ceiling.write_u32(1).unwrap(); // one ceiling
        ceiling.write_u32(0).unwrap(); // sector
        ceiling.write_u32(99).unwrap(); // invalid ceiling type
        ceiling.write_zeros(12).unwrap();
        assert_decode_err(
            &replace_section(&saved, NATIVE_TAG_SPECIALS, ceiling.into_bytes()),
            &wad,
            &level,
            "special.ceiling.type",
        );

        let mut light = Writer::new(4096);
        light.write_u32(0).unwrap(); // doors
        light.write_u32(0).unwrap(); // floors
        light.write_u32(0).unwrap(); // plats
        light.write_u32(0).unwrap(); // ceilings
        light.write_u32(1).unwrap(); // one light
        light.write_u8(9).unwrap(); // invalid tag
        assert_decode_err(
            &replace_section(&saved, NATIVE_TAG_SPECIALS, light.into_bytes()),
            &wad,
            &level,
            "light.tag",
        );

        // Buttons: invalid switch enum, out-of-range line, and count cap.
        let mut button = Writer::new(4096);
        button.write_u32(1).unwrap();
        button.write_u32(0).unwrap();
        button.write_u8(9).unwrap(); // invalid where
        button.write_zeros(12).unwrap();
        assert_decode_err(
            &replace_section(&saved, NATIVE_TAG_BUTTONS, button.into_bytes()),
            &wad,
            &level,
            "button.where",
        );

        let mut button_line = Writer::new(4096);
        button_line.write_u32(1).unwrap();
        button_line.write_u32(99_999).unwrap();
        button_line.write_u8(0).unwrap();
        button_line.write_name8(&[0u8; 8]).unwrap();
        button_line.write_i32(0).unwrap();
        assert_decode_err(
            &replace_section(&saved, NATIVE_TAG_BUTTONS, button_line.into_bytes()),
            &wad,
            &level,
            "native.button",
        );

        let mut too_many_buttons = vec![0u8; 4 + (MAXBUTTONS + 1) * 17];
        too_many_buttons[..4].copy_from_slice(&((MAXBUTTONS + 1) as u32).to_le_bytes());
        let too_many_buttons = replace_section(&saved, NATIVE_TAG_BUTTONS, too_many_buttons);
        let err = decode_native_save(&too_many_buttons, &wad, &level).unwrap_err();
        assert_eq!(err.context, "buttons.count");
        assert!(err.detail.contains("MAXBUTTONS"));

        // Hybrids: invalid missile kind and teleport-fog step enum.
        let mut missile = Writer::new(4096);
        missile.write_u32(1).unwrap();
        missile.write_u8(9).unwrap(); // invalid kind
        missile.write_zeros(31).unwrap();
        assert_decode_err(
            &replace_section(&saved, NATIVE_TAG_HYBRIDS, missile.into_bytes()),
            &wad,
            &level,
            "missile.kind",
        );

        let mut fog = Writer::new(4096);
        fog.write_u32(0).unwrap(); // missiles
        fog.write_u32(0).unwrap(); // puffs
        fog.write_u32(1).unwrap(); // one fog
        fog.write_i32(0).unwrap();
        fog.write_i32(0).unwrap();
        fog.write_i32(0).unwrap();
        fog.write_u8(12).unwrap(); // invalid step
        fog.write_i16(0).unwrap();
        fog.write_u8(0).unwrap();
        fog.write_u32(0).unwrap();
        assert_decode_err(
            &replace_section(&saved, NATIVE_TAG_HYBRIDS, fog.into_bytes()),
            &wad,
            &level,
            "native.fog.step",
        );
    }

    #[test]
    fn native_deh_identity_roundtrip_migration_and_mismatch() {
        let stack = load_stack("doom.wad");
        let (level, mut body, rng) = make_doom1_state(&stack);
        let wad = VanillaWadTables::from_stack(&stack).unwrap();
        body.message = Some(crate::player::MessageKey::CheatGodOn);

        // Vanilla v2 save stores inactive/zero identity.
        let vanilla_saved = encode_native_save(&level, &body, &rng, &wad, "DEH IDENTITY", false)
            .expect("encode vanilla save");
        let ext = extension_offset(&vanilla_saved);
        assert_eq!(
            u16::from_le_bytes(vanilla_saved[ext + 8..ext + 10].try_into().unwrap()),
            NATIVE_VERSION
        );
        let vanilla_decoded = decode_native_save(&vanilla_saved, &wad, &level).unwrap();
        let vanilla_ext = vanilla_decoded.extension.as_ref().unwrap();
        assert!(!vanilla_ext.session.deh_active);
        assert_eq!(vanilla_ext.session.deh_fingerprint, 0);
        assert_eq!(
            vanilla_ext.player.message,
            Some(crate::player::MessageKey::CheatGodOn)
        );

        // Legacy v1 save: strip v2 DeH fields from SESS and set version 1.
        let (_ext, mut legacy_sections) = sections_of(&vanilla_saved);
        for (tag, payload) in &mut legacy_sections {
            if *tag == NATIVE_TAG_SESSION {
                assert_eq!(payload.len(), 88 + 1 + 8);
                payload.truncate(88);
            }
        }
        let legacy =
            build_with_sections_version(&vanilla_saved, &legacy_sections, NATIVE_VERSION_V1);
        let legacy_decoded = decode_native_save(&legacy, &wad, &level).unwrap();
        let legacy_ext = legacy_decoded.extension.as_ref().unwrap();
        assert!(!legacy_ext.session.deh_active);
        assert_eq!(legacy_ext.session.deh_fingerprint, 0);
        let (mut legacy_level, mut legacy_body, mut legacy_rng) = make_doom1_state(&stack);
        load_native_into_staging(
            &legacy,
            &wad,
            &mut legacy_level,
            &mut legacy_body,
            &mut legacy_rng,
        )
        .expect("legacy v1 no-DeH save migrates");

        // Active v2 save roundtrip and identity-preserving staging.
        let mut active_level = level.clone();
        active_level.tables.deh_active = true;
        active_level.tables.deh_fingerprint = 0x1122_3344_5566_7788;
        let active_saved =
            encode_native_save(&active_level, &body, &rng, &wad, "ACTIVE DEH", false)
                .expect("encode active DeH save");
        let active_decoded = decode_native_save(&active_saved, &wad, &active_level).unwrap();
        let active_ext = active_decoded.extension.as_ref().unwrap();
        assert!(active_ext.session.deh_active);
        assert_eq!(active_ext.session.deh_fingerprint, 0x1122_3344_5566_7788);
        assert_eq!(
            active_ext.player.message,
            Some(crate::player::MessageKey::CheatGodOn)
        );

        let (mut active_loaded_level, mut active_loaded_body, mut active_loaded_rng) =
            make_doom1_state(&stack);
        active_loaded_level.tables = active_level.tables.clone();
        load_native_into_staging(
            &active_saved,
            &wad,
            &mut active_loaded_level,
            &mut active_loaded_body,
            &mut active_loaded_rng,
        )
        .expect("active DeH save loads with matching tables");
        assert!(active_loaded_level.tables.deh_active);
        assert_eq!(
            active_loaded_level.tables.deh_fingerprint,
            0x1122_3344_5566_7788
        );

        // Mismatches are refused with the visible `native.session.deh` context.
        let err = decode_native_save(&active_saved, &wad, &level).unwrap_err();
        assert_eq!(err.context, "native.session.deh");
        let mut other_level = active_level.clone();
        other_level.tables.deh_fingerprint ^= 1;
        let err = decode_native_save(&active_saved, &wad, &other_level).unwrap_err();
        assert_eq!(err.context, "native.session.deh");
        let mut active_base = level.clone();
        active_base.tables = active_level.tables.clone();
        let err = decode_native_save(&vanilla_saved, &wad, &active_base).unwrap_err();
        assert_eq!(err.context, "native.session.deh");
        let err = decode_native_save(&legacy, &wad, &active_base).unwrap_err();
        assert_eq!(err.context, "native.session.deh");

        // Malformed identity combinations are rejected too (SESS offset 88 =
        // deh_active bool, 89..97 = fingerprint u64).
        assert_decode_err(
            &mutate_section(&vanilla_saved, NATIVE_TAG_SESSION, 88, &[1]),
            &wad,
            &level,
            "native.session.deh",
        );
        let one = 1u64.to_le_bytes();
        assert_decode_err(
            &mutate_section(&vanilla_saved, NATIVE_TAG_SESSION, 89, &one),
            &wad,
            &level,
            "native.session.deh",
        );
        assert_decode_err(
            &mutate_section(&vanilla_saved, NATIVE_TAG_SESSION, 88, &[2]),
            &wad,
            &level,
            "session.deh_active",
        );
    }

    #[test]
    fn wrong_wad_and_map_identity_extensions_reject() {
        let stack = load_stack("doom.wad");
        let (level, body, rng) = make_doom1_state(&stack);
        let wad = VanillaWadTables::from_stack(&stack).unwrap();
        let saved = encode_test_save(&stack, &level, &body, &rng, "IDENTITY");

        let mut wrong_map = level.clone();
        wrong_map.vertexes[0].x.0 ^= 1;
        let err = decode_native_save(&saved, &wad, &wrong_map).unwrap_err();
        assert_eq!(err.context, "native.session.map");

        let mut wrong_stack = stack.clone();
        wrong_stack.add_single_lump("ZZTESTLUMP", vec![1, 2, 3]);
        let wrong_wad = VanillaWadTables::from_stack(&wrong_stack).unwrap();
        let err = decode_native_save(&saved, &wrong_wad, &level).unwrap_err();
        assert_eq!(err.context, "native.session.wad");
    }

    #[test]
    fn save_load_determinism_across_known_wads_and_demos() {
        verify_demo_determinism(
            "doom.wad",
            "ud_dem_new/00udUVMAXe1m1 41.lmp",
            CompatLevel::UltimateDoom.flags(),
            GameMode::Doom1,
        );
        verify_demo_determinism(
            "doom2.wad",
            "cl2/00doom2-01.lmp",
            CompatLevel::Doom2.flags(),
            GameMode::Commercial,
        );
        verify_demo_determinism(
            "plutonia.wad",
            "plut_dem_all/01ps1726.lmp",
            CompatLevel::FinalDoom.flags(),
            GameMode::Commercial,
        );
        verify_demo_determinism(
            "tnt.wad",
            "tnt_dem_all/1256ev01.lmp",
            CompatLevel::FinalDoom.flags(),
            GameMode::Commercial,
        );
    }
}
