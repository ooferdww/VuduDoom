//! WAD texture (`PNAMES` + `TEXTURE1`/`TEXTURE2`), flat (`64x64`), `COLORMAP`, and weapon sprite loader.

use std::collections::HashMap;

use doom_wad::stack::WadStack;

/// Column-major 8-bit palettized wall texture (`columns[x * height + y]`).
#[derive(Clone)]
pub struct WallTexture {
    pub width: usize,
    pub height: usize,
    pub columns: Vec<u8>,
    pub opaque: Vec<bool>,
}

impl WallTexture {
    #[inline]
    pub fn sample(&self, u: i32, v: i32) -> u8 {
        if self.width == 0 || self.height == 0 {
            return 0;
        }
        let x = u.rem_euclid(self.width as i32) as usize;
        let y = v.rem_euclid(self.height as i32) as usize;
        self.columns[x * self.height + y]
    }

    /// Vanilla masked mid-texture sample (`R_DrawMaskedColumn`): wraps horizontally,
    /// does NOT tile vertically, and returns `None` for transparent pixels.
    #[inline]
    pub fn sample_masked(&self, u: i32, v: i32) -> Option<u8> {
        if self.width == 0 || self.height == 0 || v < 0 || v >= self.height as i32 {
            return None;
        }
        let x = u.rem_euclid(self.width as i32) as usize;
        let idx = x * self.height + (v as usize);
        if self.opaque[idx] {
            Some(self.columns[idx])
        } else {
            None
        }
    }
}

struct PicAnim {
    basepic: usize,
    numpics: usize,
    speed: usize,
}

/// Vanilla `animdefs[]` (`doom_og/p_spec.c:101-132`): `(is_texture, end_name, start_name, speed)`.
const ANIMDEFS: &[(bool, &str, &str, usize)] = &[
    // Flats
    (false, "NUKAGE3", "NUKAGE1", 8),
    (false, "FWATER4", "FWATER1", 8),
    (false, "SWATER4", "SWATER1", 8),
    (false, "LAVA4", "LAVA1", 8),
    (false, "BLOOD3", "BLOOD1", 8),
    // Doom II flats
    (false, "RROCK08", "RROCK05", 8),
    (false, "SLIME04", "SLIME01", 8),
    (false, "SLIME08", "SLIME05", 8),
    (false, "SLIME12", "SLIME09", 8),
    // Wall textures
    (true, "BLODGR4", "BLODGR1", 8),
    (true, "SLADRIP3", "SLADRIP1", 8),
    (true, "BLODRIP4", "BLODRIP1", 8),
    (true, "FIREWALL", "FIREWALA", 8),
    (true, "GSTFONT3", "GSTFONT1", 8),
    (true, "FIRELAVA", "FIRELAV3", 8),
    (true, "FIREMAG3", "FIREMAG1", 8),
    (true, "FIREBLU2", "FIREBLU1", 8),
    (true, "ROCKRED3", "ROCKRED1", 8),
    (true, "BFALL4", "BFALL1", 8),
    (true, "SFALL4", "SFALL1", 8),
    (true, "WFALL4", "WFALL1", 8),
    (true, "DBRAIN4", "DBRAIN1", 8),
];

/// One animation frame of a sprite with up to 8 directional rotations (`doom_og/r_defs.h:spriteframe_t`).
#[derive(Clone, Default)]
struct SpriteFrame {
    rotate: bool,
    lump: [Option<usize>; 8],
    flip: [bool; 8],
}

pub struct TextureAtlas {
    textures: HashMap<[u8; 8], WallTexture>,
    texture_names: Vec<[u8; 8]>,
    texture_index: HashMap<[u8; 8], usize>,
    texture_anim: Vec<Option<usize>>,
    flats: HashMap<[u8; 8], [u8; 4096]>,
    flat_names: Vec<[u8; 8]>,
    flat_index: HashMap<[u8; 8], usize>,
    flat_anim: Vec<Option<usize>>,
    anims: Vec<PicAnim>,
    colormap: Vec<u8>,
    psprite_patches: HashMap<([u8; 4], u8), Vec<u8>>,
    fx_sprites: HashMap<([u8; 4], u8), Vec<u8>>,
    sprite_lumps: Vec<Vec<u8>>,
    sprites: HashMap<(usize, u8), SpriteFrame>,
}

fn normalize_name(raw: &[u8]) -> [u8; 8] {
    let mut out = [0u8; 8];
    for (i, &b) in raw.iter().take(8).enumerate() {
        if b == 0 {
            break;
        }
        out[i] = b.to_ascii_uppercase();
    }
    out
}

fn name_to_str(name: &[u8; 8]) -> &str {
    let len = name.iter().position(|&b| b == 0).unwrap_or(8);
    std::str::from_utf8(&name[..len]).unwrap_or("")
}

/// Blit a Doom patch column-by-column into a column-major `WallTexture`.
///
/// Vanilla `R_GenerateLookup` (`doom_og/r_data.c:166-175, 310-375`) points single-patch columns
/// directly into the patch lump (ignoring `origin_y`), while multi-patch columns are composited
/// with `origin_y` via `R_DrawColumnInCache` (which fixes textures like `BIGDOOR7` that declare
/// `origin_y = -4` on single-patch columns).
fn blit_patch_into_texture(
    tex: &mut WallTexture,
    origin_x: i32,
    origin_y: i32,
    patch: &[u8],
    col_patch_count: &[u16],
) {
    if patch.len() < 8 {
        return;
    }
    let width = i16::from_le_bytes([patch[0], patch[1]]) as i32;
    if width <= 0 {
        return;
    }
    for col in 0..width {
        let tx = origin_x + col;
        if tx < 0 || tx >= tex.width as i32 {
            continue;
        }
        let eff_origin_y = if col_patch_count[tx as usize] <= 1 {
            0
        } else {
            origin_y
        };
        let ofs_pos = 8 + (col as usize) * 4;
        if ofs_pos + 4 > patch.len() {
            break;
        }
        let mut pos = u32::from_le_bytes([
            patch[ofs_pos],
            patch[ofs_pos + 1],
            patch[ofs_pos + 2],
            patch[ofs_pos + 3],
        ]) as usize;

        while pos < patch.len() {
            let topdelta = patch[pos];
            if topdelta == 0xff {
                break;
            }
            if pos + 3 >= patch.len() {
                break;
            }
            let length = patch[pos + 1] as usize;
            let data_start = pos + 3;
            let data_end = data_start + length;
            if data_end > patch.len() {
                break;
            }
            for row in 0..length {
                let ty = eff_origin_y + (topdelta as i32) + (row as i32);
                if ty >= 0 && ty < tex.height as i32 {
                    let idx = (tx as usize) * tex.height + (ty as usize);
                    tex.columns[idx] = patch[data_start + row];
                    tex.opaque[idx] = true;
                }
            }
            pos = data_end + 1;
        }
    }
}

fn parse_texture_lump(
    lump: &[u8],
    pnames: &[[u8; 8]],
    stack: &WadStack,
    out: &mut HashMap<[u8; 8], WallTexture>,
    texture_names: &mut Vec<[u8; 8]>,
    texture_index: &mut HashMap<[u8; 8], usize>,
) {
    if lump.len() < 4 {
        return;
    }
    let num_textures = u32::from_le_bytes([lump[0], lump[1], lump[2], lump[3]]) as usize;
    for i in 0..num_textures {
        let ofs_pos = 4 + i * 4;
        if ofs_pos + 4 > lump.len() {
            break;
        }
        let ofs = u32::from_le_bytes([
            lump[ofs_pos],
            lump[ofs_pos + 1],
            lump[ofs_pos + 2],
            lump[ofs_pos + 3],
        ]) as usize;
        if ofs + 22 > lump.len() {
            continue;
        }
        let name = normalize_name(&lump[ofs..ofs + 8]);
        let width = u16::from_le_bytes([lump[ofs + 12], lump[ofs + 13]]) as usize;
        let height = u16::from_le_bytes([lump[ofs + 14], lump[ofs + 15]]) as usize;
        let patch_count = u16::from_le_bytes([lump[ofs + 20], lump[ofs + 21]]) as usize;
        if width == 0 || height == 0 || width > 2048 || height > 1024 {
            continue;
        }
        let mut tex = WallTexture {
            width,
            height,
            columns: vec![0u8; width * height],
            opaque: vec![false; width * height],
        };
        let mut col_patch_count = vec![0u16; width];
        let mut resolved_patches: Vec<(i32, i32, &[u8])> = Vec::with_capacity(patch_count);
        for p in 0..patch_count {
            let p_ofs = ofs + 22 + p * 10;
            if p_ofs + 10 > lump.len() {
                break;
            }
            let origin_x = i16::from_le_bytes([lump[p_ofs], lump[p_ofs + 1]]) as i32;
            let origin_y = i16::from_le_bytes([lump[p_ofs + 2], lump[p_ofs + 3]]) as i32;
            let patch_idx = u16::from_le_bytes([lump[p_ofs + 4], lump[p_ofs + 5]]) as usize;
            if let Some(pname) = pnames.get(patch_idx) {
                let pname_str = name_to_str(pname);
                if let Some(patch_bytes) = stack.lump_data_by_name(pname_str) {
                    if patch_bytes.len() >= 8 {
                        let pw = i16::from_le_bytes([patch_bytes[0], patch_bytes[1]]) as i32;
                        let x0 = origin_x.max(0);
                        let x1 = (origin_x + pw).min(width as i32);
                        for x in x0..x1 {
                            col_patch_count[x as usize] = col_patch_count[x as usize].saturating_add(1);
                        }
                    }
                    resolved_patches.push((origin_x, origin_y, patch_bytes));
                }
            }
        }
        for (origin_x, origin_y, patch_bytes) in resolved_patches {
            blit_patch_into_texture(&mut tex, origin_x, origin_y, patch_bytes, &col_patch_count);
        }
        out.entry(name).or_insert(tex);
        let idx = texture_names.len();
        texture_names.push(name);
        texture_index.entry(name).or_insert(idx);
    }
}

impl TextureAtlas {
    pub fn load(stack: &WadStack) -> Self {
        let mut pnames = Vec::new();
        if let Some(raw) = stack.lump_data_by_name("PNAMES") {
            if raw.len() >= 4 {
                let count = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as usize;
                for i in 0..count {
                    let pos = 4 + i * 8;
                    if pos + 8 > raw.len() {
                        break;
                    }
                    pnames.push(normalize_name(&raw[pos..pos + 8]));
                }
            }
        }

        let mut textures = HashMap::new();
        let mut texture_names = Vec::new();
        let mut texture_index = HashMap::new();
        for lump_name in ["TEXTURE1", "TEXTURE2"] {
            if let Some(raw) = stack.lump_data_by_name(lump_name) {
                parse_texture_lump(
                    raw,
                    &pnames,
                    stack,
                    &mut textures,
                    &mut texture_names,
                    &mut texture_index,
                );
            }
        }

        // Vanilla `R_InitFlats` (`r_data.c`) + PWAD `FF_START`/`FF_END` support:
        // scan all `F_START`/`FF_START` .. `F_END`/`FF_END` ranges across the WAD stack.
        let mut flat_names = Vec::new();
        let mut flat_index = HashMap::new();
        let mut in_flats = false;
        for lump_idx in 0..stack.num_lumps() {
            let Some(lname) = stack.lump_name(lump_idx) else {
                continue;
            };
            if lname.eq_ignore_ascii_case("F_START") || lname.eq_ignore_ascii_case("FF_START") {
                in_flats = true;
                continue;
            }
            if lname.eq_ignore_ascii_case("F_END") || lname.eq_ignore_ascii_case("FF_END") {
                in_flats = false;
                continue;
            }
            if !in_flats {
                continue;
            }
            // Skip nested sub-markers like F1_START/F1_END/F2_START/F2_END (0-byte lumps).
            let Some(data) = stack.lump_data(lump_idx) else {
                continue;
            };
            if data.len() < 4096 {
                continue;
            }
            let name = normalize_name(lname.as_bytes());
            let idx = flat_names.len();
            flat_names.push(name);
            if name[0] != 0 {
                flat_index.insert(name, idx);
            }
        }

        // Vanilla `P_InitPicAnims` (`doom_og/p_spec.c:148-187`)
        let mut anims = Vec::new();
        let mut texture_anim = vec![None; texture_names.len()];
        let mut flat_anim = vec![None; flat_names.len()];
        let mut flats = HashMap::new();
        for &(is_texture, end_str, start_str, speed) in ANIMDEFS {
            let start_key = normalize_name(start_str.as_bytes());
            let end_key = normalize_name(end_str.as_bytes());
            let (basepic, picnum) = if is_texture {
                match (texture_index.get(&start_key), texture_index.get(&end_key)) {
                    (Some(&s), Some(&e)) if e > s => (s, e),
                    _ => continue,
                }
            } else {
                match (flat_index.get(&start_key), flat_index.get(&end_key)) {
                    (Some(&s), Some(&e)) if e > s => (s, e),
                    _ => continue,
                }
            };
            let numpics = picnum - basepic + 1;
            let anim_idx = anims.len();
            anims.push(PicAnim {
                basepic,
                numpics,
                speed,
            });
            for i in basepic..(basepic + numpics) {
                if is_texture {
                    texture_anim[i] = Some(anim_idx);
                } else {
                    flat_anim[i] = Some(anim_idx);
                    // Pre-load all frames of active flat animations so intermediate frames
                    // are always available even if a map only places the first frame.
                    let fname = flat_names[i];
                    if !flats.contains_key(&fname) {
                        let s = name_to_str(&fname);
                        if let Some(raw) = stack.lump_data_by_name(s) {
                            if raw.len() >= 4096 {
                                let mut arr = [0u8; 4096];
                                arr.copy_from_slice(&raw[..4096]);
                                flats.insert(fname, arr);
                            }
                        }
                    }
                }
            }
        }

        let colormap = stack
            .lump_data_by_name("COLORMAP")
            .map(|b| b.to_vec())
            .unwrap_or_else(|| (0..=255u8).collect());

        const PSPRITE_PREFIXES: [[u8; 4]; 15] = [
            *b"PUNG", *b"PISG", *b"PISF", *b"SHTG", *b"SHTF", *b"SHT2", *b"CHGG", *b"CHGF",
            *b"MISG", *b"MISF", *b"SAWG", *b"PLSG", *b"PLSF", *b"BFGG", *b"BFGF",
        ];
        let mut psprite_patches = HashMap::new();
        for prefix in PSPRITE_PREFIXES {
            let pstr = std::str::from_utf8(&prefix).unwrap_or("");
            for frame in 0u8..10 {
                let letter = (b'A' + frame) as char;
                let lump_name = format!("{}{}0", pstr, letter);
                if let Some(bytes) = stack.lump_data_by_name(&lump_name) {
                    psprite_patches.insert((prefix, frame), bytes.to_vec());
                }
            }
        }

        let mut fx_sprites = HashMap::new();
        // Bullet puffs (`PUFFA0..PUFFD0`), plasma (`PLSSA..B`, `PLSEA..E`), BFG (`BFS1A..B`, `BFE1A..F`),
        // and rocket explosion (`MISLB0..MISLD0`).
        const FX_TABLE: &[([u8; 4], u8)] = &[
            (*b"PUFF", 4),
            (*b"MISL", 4),
            (*b"PLSS", 2),
            (*b"PLSE", 5),
            (*b"BFS1", 2),
            (*b"BFE1", 6),
            (*b"TFOG", 10),
            (*b"IFOG", 5),
        ];
        for &(prefix, frames) in FX_TABLE {
            let pstr = std::str::from_utf8(&prefix).unwrap_or("");
            for f in 0..frames {
                let letter = (b'A' + f) as char;
                let bytes = stack
                    .lump_data_by_name(&format!("{}{}0", pstr, letter))
                    .or_else(|| stack.lump_data_by_name(&format!("{}{}5", pstr, letter)))
                    .or_else(|| stack.lump_data_by_name(&format!("{}{}1", pstr, letter)));
                if let Some(b) = bytes {
                    fx_sprites.insert((prefix, f), b.to_vec());
                }
            }
        }

        // Vanilla `R_InitSpriteDefs` (`doom_og/r_things.c:120-250`):
        // load all 8-way sprite rotation lumps (including mirrored pairs like `TROOA2A8`
        // and Arch-Vile `[`, `\`, `]` frames). Later WADs override earlier ones.
        let mut spr_prefix_map: HashMap<[u8; 4], usize> = HashMap::new();
        for (idx, &prefix) in doom_sim::info::SPRNAMES.iter().enumerate() {
            spr_prefix_map.insert(prefix, idx);
        }
        let mut sprite_lumps: Vec<Vec<u8>> = Vec::new();
        let mut sprites: HashMap<(usize, u8), SpriteFrame> = HashMap::new();
        let mut in_sprites = false;
        for lump_idx in 0..stack.num_lumps() {
            let Some(name_str) = stack.lump_name(lump_idx) else {
                continue;
            };
            if name_str.eq_ignore_ascii_case("S_START") || name_str.eq_ignore_ascii_case("SS_START") {
                in_sprites = true;
                continue;
            }
            if name_str.eq_ignore_ascii_case("S_END") || name_str.eq_ignore_ascii_case("SS_END") {
                in_sprites = false;
                continue;
            }
            if !in_sprites {
                continue;
            }
            let bytes = name_str.as_bytes();
            if bytes.len() != 6 && bytes.len() != 8 {
                continue;
            }
            let prefix = [
                bytes[0].to_ascii_uppercase(),
                bytes[1].to_ascii_uppercase(),
                bytes[2].to_ascii_uppercase(),
                bytes[3].to_ascii_uppercase(),
            ];
            let Some(&spr_idx) = spr_prefix_map.get(&prefix) else {
                continue;
            };
            let Some(raw) = stack.lump_data(lump_idx) else {
                continue;
            };
            if raw.len() < 8 {
                continue;
            }
            let data_id = sprite_lumps.len();
            sprite_lumps.push(raw.to_vec());

            let install = |sprites: &mut HashMap<(usize, u8), SpriteFrame>,
                           frame_ch: u8,
                           rot_ch: u8,
                           flipped: bool| {
                let f_up = frame_ch.to_ascii_uppercase();
                if !(b'A'..=b']').contains(&f_up) {
                    return;
                }
                let frame = f_up - b'A';
                let entry = sprites.entry((spr_idx, frame)).or_default();
                if rot_ch == b'0' {
                    entry.rotate = false;
                    for r in 0..8 {
                        entry.lump[r] = Some(data_id);
                        entry.flip[r] = flipped;
                    }
                } else if (b'1'..=b'8').contains(&rot_ch) {
                    let rot = (rot_ch - b'1') as usize;
                    entry.rotate = true;
                    entry.lump[rot] = Some(data_id);
                    entry.flip[rot] = flipped;
                }
            };

            install(&mut sprites, bytes[4], bytes[5], false);
            if bytes.len() == 8 {
                install(&mut sprites, bytes[6], bytes[7], true);
            }
        }

        Self {
            textures,
            texture_names,
            texture_index,
            texture_anim,
            flats,
            flat_names,
            flat_index,
            flat_anim,
            anims,
            colormap,
            psprite_patches,
            fx_sprites,
            sprite_lumps,
            sprites,
        }
    }

    /// Look up a sprite patch and horizontal flip flag by `SpriteNum`, frame (`0 = 'A'`), and rotation (`0..8`).
    pub fn get_sprite(
        &self,
        sprite: doom_sim::info::SpriteNum,
        frame: u8,
        rotation: usize,
    ) -> Option<(&[u8], bool)> {
        let sf = self.sprites.get(&(sprite as usize, frame))?;
        let rot = if sf.rotate { rotation & 7 } else { 0 };
        let id = sf.lump[rot]?;
        Some((self.sprite_lumps[id].as_slice(), sf.flip[rot]))
    }

    pub fn get_psprite(&self, sprite: [u8; 4], frame: u8) -> Option<&[u8]> {
        self.psprite_patches.get(&(sprite, frame)).map(|v| v.as_slice())
    }

    pub fn get_fx_sprite(&self, sprite: [u8; 4], frame: u8) -> Option<&[u8]> {
        self.fx_sprites.get(&(sprite, frame)).map(|v| v.as_slice())
    }

    pub fn get_texture(&self, raw_name: &[u8; 8]) -> Option<&WallTexture> {
        if raw_name[0] == 0 || raw_name[0] == b'-' {
            return None;
        }
        let key = normalize_name(raw_name);
        self.textures.get(&key)
    }

    /// Vanilla `texturetranslation[pic]` (`P_UpdateSpecials` in `doom_og/p_spec.c:1100-1110`).
    pub fn get_texture_animated(&self, raw_name: &[u8; 8], level_time: i32) -> Option<&WallTexture> {
        if raw_name[0] == 0 || raw_name[0] == b'-' {
            return None;
        }
        let key = normalize_name(raw_name);
        if let Some(&idx) = self.texture_index.get(&key) {
            if let Some(anim_idx) = self.texture_anim.get(idx).copied().flatten() {
                let anim = &self.anims[anim_idx];
                let step = (level_time.max(0) as usize) / anim.speed;
                let pic = anim.basepic + ((step + idx) % anim.numpics);
                if let Some(anim_name) = self.texture_names.get(pic) {
                    return self.textures.get(anim_name);
                }
            }
        }
        self.textures.get(&key)
    }

    /// Vanilla `flattranslation[pic]` (`P_UpdateSpecials` in `doom_og/p_spec.c:1100-1110`).
    pub fn get_flat_animated(&self, raw_name: &[u8; 8], level_time: i32) -> Option<&[u8; 4096]> {
        let key = normalize_name(raw_name);
        if let Some(&idx) = self.flat_index.get(&key) {
            if let Some(anim_idx) = self.flat_anim.get(idx).copied().flatten() {
                let anim = &self.anims[anim_idx];
                let step = (level_time.max(0) as usize) / anim.speed;
                let pic = anim.basepic + ((step + idx) % anim.numpics);
                if let Some(anim_name) = self.flat_names.get(pic) {
                    return self.flats.get(anim_name);
                }
            }
        }
        self.flats.get(&key)
    }

    pub fn get_or_load_flat(&mut self, stack: &WadStack, raw_name: &[u8; 8]) -> Option<&[u8; 4096]> {
        let key = normalize_name(raw_name);
        if !self.flats.contains_key(&key) {
            let s = name_to_str(&key);
            if let Some(raw) = stack.lump_data_by_name(s) {
                if raw.len() >= 4096 {
                    let mut arr = [0u8; 4096];
                    arr.copy_from_slice(&raw[..4096]);
                    self.flats.insert(key, arr);
                }
            }
        }
        self.flats.get(&key)
    }

    /// Map a palette index through Vanilla `COLORMAP`:
    /// `0` (brightest) .. `31` (darkest), and `32` (`INVERSECOLORMAP` for invulnerability).
    #[inline]
    pub fn shade(&self, color: u8, light_index: usize) -> u8 {
        let idx = light_index.min(32) * 256 + (color as usize);
        self.colormap.get(idx).copied().unwrap_or(color)
    }
}
