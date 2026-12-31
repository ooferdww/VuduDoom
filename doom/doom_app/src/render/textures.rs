//! WAD texture (`PNAMES` + `TEXTURE1`/`TEXTURE2`), flat (`64x64`), `COLORMAP`, and weapon sprite loader.

use std::collections::HashMap;

use doom_sim::boom::{BoomLumpIndex, BOOM_TRANMAP_NAME};
use doom_sim::compat::CompatFlags;
use doom_sim::game_tables::GameTables;
use doom_wad::stack::WadStack;

use crate::render::simd;

/// Half-open vertical run of opaque texels within one texture column.
#[derive(Clone, Copy, Debug)]
pub struct OpaqueSpan {
    pub start: u16,
    pub end: u16,
}

/// Column-major 8-bit palettized wall texture (`columns[x * height + y]`).
#[derive(Clone)]
pub struct WallTexture {
    pub width: usize,
    pub height: usize,
    pub columns: Vec<u8>,
    pub opaque: Vec<bool>,
    /// Flattened per-column opaque texel spans (for skipping transparent
    /// masked-mid pixels without per-pixel mask tests in the renderer).
    pub opaque_spans: Vec<OpaqueSpan>,
    /// Offsets into `opaque_spans` for each column, length `width + 1`.
    pub column_span_offsets: Vec<u32>,
}

impl WallTexture {
    #[inline]
    #[allow(dead_code)] // Reference sampler retained for texture tests.
    pub fn sample(&self, u: i32, v: i32) -> u8 {
        if self.width == 0 || self.height == 0 {
            return 0;
        }
        let x = u.rem_euclid(self.width as i32) as usize;
        let y = wrap_texture_v(v, self.height);
        self.columns[x * self.height + y]
    }

    /// Vanilla masked mid-texture sample (`R_DrawMaskedColumn`): wraps horizontally,
    /// does NOT tile vertically, and returns `None` for transparent pixels.
    #[inline]
    #[allow(dead_code)] // Reference sampler retained for texture tests.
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

    /// Rebuild flattened per-column opaque spans from `opaque`.
    pub fn rebuild_opaque_spans(&mut self) {
        let mut spans = Vec::new();
        let mut offsets = Vec::with_capacity(self.width + 1);
        offsets.push(0u32);
        for x in 0..self.width {
            let base = x * self.height;
            let mut y = 0usize;
            while y < self.height {
                if self.opaque[base + y] {
                    let start = y;
                    y += 1;
                    while y < self.height && self.opaque[base + y] {
                        y += 1;
                    }
                    spans.push(OpaqueSpan {
                        start: start as u16,
                        end: y as u16,
                    });
                } else {
                    y += 1;
                }
            }
            offsets.push(spans.len() as u32);
        }
        self.opaque_spans = spans;
        self.column_span_offsets = offsets;
    }

    /// Wrap a signed column coordinate horizontally into `0..width`.
    /// Power-of-two widths use the same exact two's-complement mask as
    /// `wrap_texture_v`; other widths keep `rem_euclid`.
    #[inline]
    pub(crate) fn wrap_u(&self, u: i32) -> usize {
        let width = self.width;
        if width.is_power_of_two() {
            ((u as u32) as usize) & (width - 1)
        } else {
            u.rem_euclid(width as i32) as usize
        }
    }
}

/// Euclidean vertical wrap into `0..height`. Power-of-two heights use a
/// two's-complement bit mask, which is exact for all `v`; other heights retain
/// `rem_euclid` so non-power-of-two and tall patches stay bit-identical.
#[inline]
pub(crate) fn wrap_texture_v(v: i32, height: usize) -> usize {
    if height.is_power_of_two() {
        ((v as u32) as usize) & (height - 1)
    } else if (v as u32) < height as u32 {
        // Fast path for non-negative in-range rows avoids the integer
        // division in `rem_euclid` on the common unwrapped span.
        v as usize
    } else {
        v.rem_euclid(height as i32) as usize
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

/// Parse Boom's byte-packed `ANIMATED` lump (`P_InitPicAnims`,
/// `P_SPEC.C:121-172`): 23-byte records `{ istexture, endname[9],
/// startname[9], speed:i32 LE }`, terminated by `istexture == -1`.
fn parse_boom_animated(raw: &[u8]) -> Vec<(bool, [u8; 8], [u8; 8], usize)> {
    let mut out = Vec::new();
    let mut off = 0usize;
    while off + 23 <= raw.len() {
        let rec = &raw[off..off + 23];
        if rec[0] == 0xFF {
            break;
        }
        let is_texture = rec[0] != 0;
        let end_key = normalize_name(&rec[1..10]);
        let start_key = normalize_name(&rec[10..19]);
        let speed = i32::from_le_bytes([rec[19], rec[20], rec[21], rec[22]]);
        out.push((is_texture, end_key, start_key, speed.max(1) as usize));
        off += 23;
    }
    out
}

pub(crate) type SynthesizeTranmapFn = unsafe fn(&[u8], &mut [u8]);

/// Boom `R_InitTranMap` default 66% translucency map synthesis
/// (`R_DATA.C:680-775`), computed from raw `PLAYPAL` palette 0.
fn synthesize_boom_tranmap(playpal: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; 256 * 256];
    // SAFETY: pure palette-table synthesis into the 65536-byte output map.
    unsafe {
        (simd::dispatch().synthesize_tranmap)(playpal, &mut out);
    }
    out
}

/// Shared 66% blend coefficient setup for the SIMD `TRANMAP` kernels.
/// Every intermediate is proven to fit signed `i32`:
/// `w1 + w2 = 4096`, `r,g,b <= 255 * 4096`, `tot <= 399_513_600`, and
/// each error stays in `[-799_027_200, +399_513_600]`.
fn prepare_tranmap_i32(playpal: &[u8]) -> ([[i32; 256]; 3], [[i32; 256]; 3], [i32; 256]) {
    const TSC: i32 = 12;
    let w1 = (66i32 << TSC) / 100;
    let mut pal = [[0i32; 256]; 3];
    let mut pal_w1 = [[0i32; 256]; 3];
    let mut tot = [0i32; 256];
    for i in 0..256 {
        let base = i * 3;
        let r = playpal.get(base).copied().unwrap_or(0) as i32;
        let g = playpal.get(base + 1).copied().unwrap_or(0) as i32;
        let b = playpal.get(base + 2).copied().unwrap_or(0) as i32;
        pal[0][i] = r;
        pal[1][i] = g;
        pal[2][i] = b;
        pal_w1[0][i] = r * w1;
        pal_w1[1][i] = g * w1;
        pal_w1[2][i] = b * w1;
        tot[i] = (r * r + g * g + b * b) << (TSC - 1);
    }
    (pal, pal_w1, tot)
}

pub(crate) unsafe fn synthesize_boom_tranmap_scalar(playpal: &[u8], out: &mut [u8]) {
    const TSC: i64 = 12;
    debug_assert_eq!(out.len(), 256 * 256);
    let mut pal = [[0i64; 256]; 3];
    let mut pal_w1 = [[0i64; 256]; 3];
    let mut tot = [0i64; 256];
    let w1 = (66i64 << TSC) / 100;
    let w2 = (1i64 << TSC) - w1;
    for i in 0..256 {
        let base = i * 3;
        let r = playpal.get(base).copied().unwrap_or(0) as i64;
        let g = playpal.get(base + 1).copied().unwrap_or(0) as i64;
        let b = playpal.get(base + 2).copied().unwrap_or(0) as i64;
        pal[0][i] = r;
        pal[1][i] = g;
        pal[2][i] = b;
        pal_w1[0][i] = r * w1;
        pal_w1[1][i] = g * w1;
        pal_w1[2][i] = b * w1;
        tot[i] = (r * r + g * g + b * b) << (TSC - 1);
    }
    let mut tp = 0usize;
    for i in 0..256 {
        let r1 = pal[0][i] * w2;
        let g1 = pal[1][i] * w2;
        let b1 = pal[2][i] * w2;
        for j in 0..256 {
            let r = pal_w1[0][j] + r1;
            let g = pal_w1[1][j] + g1;
            let b = pal_w1[2][j] + b1;
            let mut best = i64::MAX;
            let mut color = 255i32;
            while color >= 0 {
                let c = color as usize;
                let err = tot[c] - pal[0][c] * r - pal[1][c] * g - pal[2][c] * b;
                if err < best {
                    best = err;
                    out[tp] = color as u8;
                }
                color -= 1;
            }
            tp += 1;
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse4.1")]
pub(crate) unsafe fn synthesize_boom_tranmap_sse41(playpal: &[u8], out: &mut [u8]) {
    use std::arch::x86_64::*;
    debug_assert_eq!(out.len(), 256 * 256);
    let (pal, pal_w1, tot) = prepare_tranmap_i32(playpal);
    let w2 = 4096 - (66 * 4096) / 100;
    // Reverse the scan arrays so ascending vector lanes hold descending
    // palette indices (255, 254, ...), preserving highest-index tie breaks.
    let mut scan_r = [0i32; 256];
    let mut scan_g = [0i32; 256];
    let mut scan_b = [0i32; 256];
    let mut scan_tot = [0i32; 256];
    for c in 0..256usize {
        let k = 255 - c;
        scan_r[k] = pal[0][c];
        scan_g[k] = pal[1][c];
        scan_b[k] = pal[2][c];
        scan_tot[k] = tot[c];
    }
    let rr = scan_r.as_ptr() as *const __m128i;
    let gg = scan_g.as_ptr() as *const __m128i;
    let bb = scan_b.as_ptr() as *const __m128i;
    let tt = scan_tot.as_ptr() as *const __m128i;
    let mut tp = 0usize;
    for i in 0..256usize {
        let r1 = pal[0][i] * w2;
        let g1 = pal[1][i] * w2;
        let b1 = pal[2][i] * w2;
        for j in 0..256usize {
            let r = pal_w1[0][j] + r1;
            let g = pal_w1[1][j] + g1;
            let b = pal_w1[2][j] + b1;
            let vr = _mm_set1_epi32(r);
            let vg = _mm_set1_epi32(g);
            let vb = _mm_set1_epi32(b);
            let mut best_err = _mm_set1_epi32(i32::MAX);
            let mut best_col = _mm_set1_epi32(-1);
            let mut cols = _mm_setr_epi32(255, 254, 253, 252);
            let step = _mm_set1_epi32(4);
            for chunk in 0..64usize {
                let pr = _mm_loadu_si128(rr.add(chunk));
                let pg = _mm_loadu_si128(gg.add(chunk));
                let pb = _mm_loadu_si128(bb.add(chunk));
                let tv = _mm_loadu_si128(tt.add(chunk));
                let err = _mm_sub_epi32(
                    _mm_sub_epi32(
                        _mm_sub_epi32(tv, _mm_mullo_epi32(pr, vr)),
                        _mm_mullo_epi32(pg, vg),
                    ),
                    _mm_mullo_epi32(pb, vb),
                );
                let mask = _mm_cmpgt_epi32(best_err, err);
                best_err = _mm_blendv_epi8(best_err, err, mask);
                best_col = _mm_blendv_epi8(best_col, cols, mask);
                cols = _mm_sub_epi32(cols, step);
            }
            let mut errs = [0i32; 4];
            let mut colors = [0i32; 4];
            _mm_storeu_si128(errs.as_mut_ptr() as *mut __m128i, best_err);
            _mm_storeu_si128(colors.as_mut_ptr() as *mut __m128i, best_col);
            let mut best = i32::MAX;
            let mut color = -1i32;
            for lane in 0..4 {
                let e = errs[lane];
                let c = colors[lane];
                if e < best || (e == best && c > color) {
                    best = e;
                    color = c;
                }
            }
            out[tp] = color as u8;
            tp += 1;
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
pub(crate) unsafe fn synthesize_boom_tranmap_avx2(playpal: &[u8], out: &mut [u8]) {
    use std::arch::x86_64::*;
    debug_assert_eq!(out.len(), 256 * 256);
    let (pal, pal_w1, tot) = prepare_tranmap_i32(playpal);
    let w2 = 4096 - (66 * 4096) / 100;
    let mut scan_r = [0i32; 256];
    let mut scan_g = [0i32; 256];
    let mut scan_b = [0i32; 256];
    let mut scan_tot = [0i32; 256];
    for c in 0..256usize {
        let k = 255 - c;
        scan_r[k] = pal[0][c];
        scan_g[k] = pal[1][c];
        scan_b[k] = pal[2][c];
        scan_tot[k] = tot[c];
    }
    let rr = scan_r.as_ptr() as *const __m256i;
    let gg = scan_g.as_ptr() as *const __m256i;
    let bb = scan_b.as_ptr() as *const __m256i;
    let tt = scan_tot.as_ptr() as *const __m256i;
    let mut tp = 0usize;
    for i in 0..256usize {
        let r1 = pal[0][i] * w2;
        let g1 = pal[1][i] * w2;
        let b1 = pal[2][i] * w2;
        for j in 0..256usize {
            let r = pal_w1[0][j] + r1;
            let g = pal_w1[1][j] + g1;
            let b = pal_w1[2][j] + b1;
            let vr = _mm256_set1_epi32(r);
            let vg = _mm256_set1_epi32(g);
            let vb = _mm256_set1_epi32(b);
            let mut best_err = _mm256_set1_epi32(i32::MAX);
            let mut best_col = _mm256_set1_epi32(-1);
            let mut cols = _mm256_setr_epi32(255, 254, 253, 252, 251, 250, 249, 248);
            let step = _mm256_set1_epi32(8);
            for chunk in 0..32usize {
                let pr = _mm256_loadu_si256(rr.add(chunk));
                let pg = _mm256_loadu_si256(gg.add(chunk));
                let pb = _mm256_loadu_si256(bb.add(chunk));
                let tv = _mm256_loadu_si256(tt.add(chunk));
                let err = _mm256_sub_epi32(
                    _mm256_sub_epi32(
                        _mm256_sub_epi32(tv, _mm256_mullo_epi32(pr, vr)),
                        _mm256_mullo_epi32(pg, vg),
                    ),
                    _mm256_mullo_epi32(pb, vb),
                );
                let mask = _mm256_cmpgt_epi32(best_err, err);
                best_err = _mm256_blendv_epi8(best_err, err, mask);
                best_col = _mm256_blendv_epi8(best_col, cols, mask);
                cols = _mm256_sub_epi32(cols, step);
            }
            let mut errs = [0i32; 8];
            let mut colors = [0i32; 8];
            _mm256_storeu_si256(errs.as_mut_ptr() as *mut __m256i, best_err);
            _mm256_storeu_si256(colors.as_mut_ptr() as *mut __m256i, best_col);
            let mut best = i32::MAX;
            let mut color = -1i32;
            for lane in 0..8 {
                let e = errs[lane];
                let c = colors[lane];
                if e < best || (e == best && c > color) {
                    best = e;
                    color = c;
                }
            }
            out[tp] = color as u8;
            tp += 1;
        }
    }
}

/// One animation frame of a sprite with up to 8 directional rotations (`doom_og/r_defs.h:spriteframe_t`).
#[derive(Clone, Default)]
struct SpriteFrame {
    rotate: bool,
    lump: [Option<usize>; 8],
    flip: [bool; 8],
}

pub struct TextureAtlas {
    textures: Vec<WallTexture>,
    /// Normalized texture name -> dense texture id.
    texture_ids: FastNameMap,
    /// Normalized texture name -> first TEXTURE record index (animation base).
    texture_index: FastNameMap,
    /// Resolved name per TEXTURE record index (`pic`), used by animated
    /// texture lookups (brightmap selection keys on the active frame name).
    texture_names: Vec<[u8; 8]>,
    /// TEXTURE record index -> dense texture id (preserves duplicate-name
    /// `or_insert` semantics of the old `textures` map).
    texture_rec_to_id: Vec<u32>,
    texture_anim: Vec<Option<usize>>,
    flat_data: Vec<[u8; 4096]>,
    flat_ids: FastNameMap,
    flat_names: Vec<[u8; 8]>,
    flat_index: FastNameMap,
    flat_anim: Vec<Option<usize>>,
    anims: Vec<PicAnim>,
    colormap: Vec<u8>,
    /// Boom custom colormaps (`C_START`..`C_END`, colormap indices `1..`).
    boom_extra_colormaps: Vec<Vec<u8>>,
    /// Boom `R_InitTranMap` main 256x256 translucency map (`TRANMAP` lump or
    /// exact synthesized 66% map). Empty for cl2-4.
    boom_main_tranmap: Vec<u8>,
    /// Boom custom 65536-byte translucency lumps keyed by stack index.
    boom_custom_tranmaps: HashMap<usize, Vec<u8>>,
    psprite_patches: HashMap<([u8; 4], u8), StoredPatch>,
    fx_sprites: HashMap<([u8; 4], u8), StoredPatch>,
    sprite_lumps: Vec<StoredPatch>,
    /// Dense sprite table: `[sprite as usize][frame as usize]`.
    sprites: Vec<Vec<SpriteFrame>>,
}

pub(crate) fn normalize_name(raw: &[u8]) -> [u8; 8] {
    let mut out = [0u8; 8];
    for (i, &b) in raw.iter().take(8).enumerate() {
        if b == 0 {
            break;
        }
        out[i] = b.to_ascii_uppercase();
    }
    out
}

/// Open-addressed map from a normalized 8-byte WAD name to a dense integer
/// id. Replaces hot per-seg/per-sprite `HashMap<[u8; 8], _>` SipHash lookups.
/// Zero packed keys are treated as empty; callers never look up the empty
/// name (raw names beginning with NUL are rejected before lookup).
#[derive(Clone)]
struct FastNameMap {
    keys: Vec<u64>,
    vals: Vec<u32>,
    len: usize,
}

impl FastNameMap {
    fn new() -> Self {
        Self::with_capacity(16)
    }

    fn with_capacity(expected: usize) -> Self {
        let mut cap = 16usize;
        while cap < expected.saturating_mul(2) {
            cap <<= 1;
        }
        Self {
            keys: vec![0; cap],
            vals: vec![0; cap],
            len: 0,
        }
    }

    #[inline]
    fn packed(name: &[u8; 8]) -> u64 {
        u64::from_le_bytes(*name)
    }

    #[inline]
    fn slot(key: u64, mask: usize) -> usize {
        let mut x = key;
        x ^= x >> 33;
        x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
        x ^= x >> 33;
        (x as usize) & mask
    }

    fn grow(&mut self) {
        let new_cap = (self.keys.len() * 2).max(16);
        let old_keys = std::mem::replace(&mut self.keys, vec![0; new_cap]);
        let old_vals = std::mem::replace(&mut self.vals, vec![0; new_cap]);
        self.len = 0;
        for (key, val) in old_keys.into_iter().zip(old_vals) {
            if key != 0 {
                self.insert_key(key, val);
            }
        }
    }

    fn insert_key(&mut self, key: u64, val: u32) -> u32 {
        if key == 0 {
            return val;
        }
        if (self.len + 1) * 10 >= self.keys.len() * 7 {
            self.grow();
        }
        let mask = self.keys.len() - 1;
        let mut slot = Self::slot(key, mask);
        loop {
            let cur = self.keys[slot];
            if cur == 0 {
                self.keys[slot] = key;
                self.vals[slot] = val;
                self.len += 1;
                return val;
            }
            if cur == key {
                let old = self.vals[slot];
                self.vals[slot] = val;
                return old;
            }
            slot = (slot + 1) & mask;
        }
    }

    fn insert(&mut self, name: &[u8; 8], val: u32) {
        self.insert_key(Self::packed(name), val);
    }

    fn insert_if_absent(&mut self, name: &[u8; 8], val: u32) -> u32 {
        let key = Self::packed(name);
        if key == 0 {
            return val;
        }
        if let Some(existing) = self.get_key(key) {
            return existing;
        }
        self.insert_key(key, val)
    }

    #[inline]
    fn get_key(&self, key: u64) -> Option<u32> {
        if key == 0 {
            return None;
        }
        let mask = self.keys.len() - 1;
        let mut slot = Self::slot(key, mask);
        loop {
            let cur = self.keys[slot];
            if cur == 0 {
                return None;
            }
            if cur == key {
                return Some(self.vals[slot]);
            }
            slot = (slot + 1) & mask;
        }
    }

    #[inline]
    fn get(&self, name: &[u8; 8]) -> Option<u32> {
        self.get_key(Self::packed(name))
    }
}

fn name_to_str(name: &[u8; 8]) -> &str {
    let len = name.iter().position(|&b| b == 0).unwrap_or(8);
    std::str::from_utf8(&name[..len]).unwrap_or("")
}

/// DeePsea true tall-patch cumulative `topdelta` rule
/// (`prboom2/src/r_patch.c:500-508` / `r_patch.c:711-719`):
/// when a post's `topdelta` does not exceed the previous post's top, it is a
/// cumulative delta from that top; otherwise it is an absolute top (standard
/// Doom patches have strictly increasing absolute topdeltas, so are unchanged).
#[inline]
pub(crate) fn next_patch_post_top(prev_top: &mut i32, topdelta: u8) -> i32 {
    let delta = topdelta as i32;
    if delta <= *prev_top {
        *prev_top += delta;
    } else {
        *prev_top = delta;
    }
    *prev_top
}

/// Clip a patch post to the patch's declared height, mirroring PrBoom's
/// `rpatch` column construction (`prboom2/src/r_patch.c:510-515`).
#[inline]
pub(crate) fn clip_patch_post_length(patch_height: i32, top: i32, length: usize) -> usize {
    if top < 0 {
        return 0;
    }
    if patch_height <= 0 {
        return length;
    }
    if top >= patch_height {
        return 0;
    }
    length.min((patch_height - top) as usize)
}

/// One validated, height-clipped patch post. `data_start` is an offset into
/// the original patch lump and `len` bytes are drawn from there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PatchPost {
    pub top: i32,
    pub len: usize,
    pub data_start: usize,
}

/// Column span into `DecodedPatch::posts`. `valid` mirrors the raw patch's
/// column-offset check so callers can keep the original `break`/`continue`
/// behavior on malformed columns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DecodedPatchColumn {
    pub start: u32,
    pub len: u32,
    pub valid: bool,
}

/// Pre-parsed Doom patch headers (posts, DeePsea cumulative topdeltas, and
/// declared-height clipping). Pixel bytes remain in the raw patch lump.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DecodedPatch {
    pub width: i32,
    pub height: i32,
    pub left_offset: i32,
    pub top_offset: i32,
    pub columns: Vec<DecodedPatchColumn>,
    pub posts: Vec<PatchPost>,
}

impl DecodedPatch {
    /// Parse the raw patch exactly like the renderer's old hot loop did once
    /// per column per frame. Malformed reads stop at the same boundaries.
    pub(crate) fn decode(raw: &[u8]) -> Self {
        if raw.len() < 8 {
            return Self::default();
        }
        let width = i16::from_le_bytes([raw[0], raw[1]]) as i32;
        let patch_height = i16::from_le_bytes([raw[2], raw[3]]) as i32;
        let left_offset = i16::from_le_bytes([raw[4], raw[5]]) as i32;
        let top_offset = i16::from_le_bytes([raw[6], raw[7]]) as i32;
        let mut columns = Vec::new();
        let mut posts = Vec::new();
        if width > 0 {
            columns.reserve(width as usize);
        }
        for col in 0..width.max(0) {
            let ofs_pos = 8 + (col as usize) * 4;
            if ofs_pos + 4 > raw.len() {
                columns.push(DecodedPatchColumn::default());
                continue;
            }
            let start = posts.len() as u32;
            let mut pos = u32::from_le_bytes([
                raw[ofs_pos],
                raw[ofs_pos + 1],
                raw[ofs_pos + 2],
                raw[ofs_pos + 3],
            ]) as usize;
            let mut prev_top = -1i32;
            while pos < raw.len() {
                let topdelta = raw[pos];
                if topdelta == 0xff {
                    break;
                }
                if pos + 3 >= raw.len() {
                    break;
                }
                let raw_length = raw[pos + 1] as usize;
                let data_start = pos + 3;
                let data_end = data_start + raw_length;
                if data_end > raw.len() {
                    break;
                }
                let abs_top = next_patch_post_top(&mut prev_top, topdelta);
                let length = clip_patch_post_length(patch_height, abs_top, raw_length);
                if length > 0 {
                    posts.push(PatchPost {
                        top: abs_top,
                        len: length,
                        data_start,
                    });
                }
                pos = data_end + 1;
            }
            let len = (posts.len() as u32).saturating_sub(start);
            columns.push(DecodedPatchColumn {
                start,
                len,
                valid: true,
            });
        }
        Self {
            width,
            height: patch_height,
            left_offset,
            top_offset,
            columns,
            posts,
        }
    }

    #[inline]
    pub fn column_posts(&self, col: usize) -> Option<&[PatchPost]> {
        let col = self.columns.get(col)?;
        if !col.valid {
            return None;
        }
        let start = col.start as usize;
        let end = start.checked_add(col.len as usize)?;
        self.posts.get(start..end)
    }
}

/// Raw patch lump plus its decoded post/column metadata. Keeping the raw bytes
/// preserves public patch consumers (`get_sprite`/`get_psprite`) while hot
/// sprite/masked loops avoid re-parsing headers every frame.
struct StoredPatch {
    raw: Vec<u8>,
    decoded: DecodedPatch,
}

impl StoredPatch {
    fn new(raw: Vec<u8>) -> Self {
        let decoded = DecodedPatch::decode(&raw);
        Self { raw, decoded }
    }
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
    let patch_height = i16::from_le_bytes([patch[2], patch[3]]) as i32;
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
        let mut prev_top = -1i32;

        while pos < patch.len() {
            let topdelta = patch[pos];
            if topdelta == 0xff {
                break;
            }
            if pos + 3 >= patch.len() {
                break;
            }
            let raw_length = patch[pos + 1] as usize;
            let data_start = pos + 3;
            let data_end = data_start + raw_length;
            if data_end > patch.len() {
                break;
            }
            let abs_top = next_patch_post_top(&mut prev_top, topdelta);
            let length = clip_patch_post_length(patch_height, abs_top, raw_length);
            for row in 0..length {
                let ty = eff_origin_y + abs_top + (row as i32);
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
    textures: &mut Vec<WallTexture>,
    texture_ids: &mut FastNameMap,
    texture_names: &mut Vec<[u8; 8]>,
    texture_rec_to_id: &mut Vec<u32>,
    texture_index: &mut FastNameMap,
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
            opaque_spans: Vec::new(),
            column_span_offsets: Vec::new(),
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
        tex.rebuild_opaque_spans();
        let id = match texture_ids.get(&name) {
            Some(id) => id,
            None => {
                let id = textures.len() as u32;
                textures.push(tex);
                texture_ids.insert(&name, id);
                id
            }
        };
        let idx = texture_names.len() as u32;
        texture_names.push(name);
        texture_rec_to_id.push(id);
        texture_index.insert_if_absent(&name, idx);
    }
}

impl TextureAtlas {
    pub fn load_with_tables(stack: &WadStack, tables: &GameTables) -> Self {
        Self::load_with_tables_compat(stack, tables, CompatFlags::EMPTY)
    }

    /// Compat-aware loader: cl9 enables Boom's `ANIMATED`, `C_START`/`C_END`
    /// colormaps and `TRANMAP` synthesis without altering cl2-4 behavior.
    pub fn load_with_tables_compat(
        stack: &WadStack,
        tables: &GameTables,
        compat: CompatFlags,
    ) -> Self {
        let is_boom = compat.contains(CompatFlags::BOOM_BASE);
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

        let mut textures = Vec::new();
        let mut texture_ids = FastNameMap::with_capacity(1024);
        let mut texture_names = Vec::new();
        let mut texture_rec_to_id = Vec::new();
        let mut texture_index = FastNameMap::with_capacity(1024);
        for lump_name in ["TEXTURE1", "TEXTURE2"] {
            if let Some(raw) = stack.lump_data_by_name(lump_name) {
                parse_texture_lump(
                    raw,
                    &pnames,
                    stack,
                    &mut textures,
                    &mut texture_ids,
                    &mut texture_names,
                    &mut texture_rec_to_id,
                    &mut texture_index,
                );
            }
        }

        // Vanilla `R_InitFlats` (`r_data.c`) + PWAD `FF_START`/`FF_END` support:
        // scan all `F_START`/`FF_START` .. `F_END`/`FF_END` ranges across the WAD stack.
        let mut flat_names = Vec::new();
        let mut flat_index = FastNameMap::with_capacity(1024);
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
            let idx = flat_names.len() as u32;
            flat_names.push(name);
            if name[0] != 0 {
                flat_index.insert(&name, idx);
            }
        }

        // Vanilla `P_InitPicAnims` (`doom_og/p_spec.c:148-187`) or Boom's
        // `ANIMATED` lump (with the built-in Boom table as fallback).
        let anim_records: Vec<(bool, [u8; 8], [u8; 8], usize)> = if is_boom {
            match stack.lump_data_by_name("ANIMATED") {
                Some(raw) => parse_boom_animated(raw),
                None => ANIMDEFS
                    .iter()
                    .map(|&(is_texture, end_str, start_str, speed)| {
                        (
                            is_texture,
                            normalize_name(end_str.as_bytes()),
                            normalize_name(start_str.as_bytes()),
                            speed,
                        )
                    })
                    .collect(),
            }
        } else {
            ANIMDEFS
                .iter()
                .map(|&(is_texture, end_str, start_str, speed)| {
                    (
                        is_texture,
                        normalize_name(end_str.as_bytes()),
                        normalize_name(start_str.as_bytes()),
                        speed,
                    )
                })
                .collect()
        };
        let mut anims = Vec::new();
        let mut texture_anim = vec![None; texture_names.len()];
        let mut flat_anim = vec![None; flat_names.len()];
        let mut flat_data: Vec<[u8; 4096]> = Vec::new();
        let mut flat_ids = FastNameMap::with_capacity(1024);
        for (is_texture, end_key, start_key, speed) in anim_records {
            let (basepic, picnum) = if is_texture {
                match (texture_index.get(&start_key), texture_index.get(&end_key)) {
                    (Some(s), Some(e)) if e > s => (s as usize, e as usize),
                    _ => continue,
                }
            } else {
                match (flat_index.get(&start_key), flat_index.get(&end_key)) {
                    (Some(s), Some(e)) if e > s => (s as usize, e as usize),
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
                    if flat_ids.get(&fname).is_none() {
                        let s = name_to_str(&fname);
                        if let Some(raw) = stack.lump_data_by_name(s) {
                            if raw.len() >= 4096 {
                                let mut arr = [0u8; 4096];
                                arr.copy_from_slice(&raw[..4096]);
                                let id = flat_data.len() as u32;
                                flat_data.push(arr);
                                flat_ids.insert(&fname, id);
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

        let mut boom_extra_colormaps = Vec::new();
        let mut boom_main_tranmap = Vec::new();
        let mut boom_custom_tranmaps = HashMap::new();
        if is_boom {
            let lumps = BoomLumpIndex::new(stack);
            for stack_idx in lumps.colormap_stack_indices() {
                if let Some(raw) = stack.lump_data(stack_idx) {
                    boom_extra_colormaps.push(raw.to_vec());
                }
            }
            // `R_InitTranMap`: use global TRANMAP if present, else synthesize
            // the exact 66% map from PLAYPAL palette 0.
            let tranmap = lumps
                .global_lump(&BOOM_TRANMAP_NAME)
                .and_then(|l| l.stack_index)
                .and_then(|idx| stack.lump_data(idx))
                .filter(|raw| raw.len() >= 65536)
                .map(|raw| raw[..65536].to_vec());
            boom_main_tranmap = tranmap.unwrap_or_else(|| {
                let playpal = stack.lump_data_by_name("PLAYPAL").unwrap_or(&[]);
                synthesize_boom_tranmap(playpal)
            });
            // Custom 2s translucency lumps are addressed by `tranlump - 1`
            // (WadStack index); cache the valid 64K lumps once.
            for idx in 0..stack.num_lumps() {
                if let Some(raw) = stack.lump_data(idx) {
                    if raw.len() == 65536 {
                        boom_custom_tranmaps.insert(idx, raw.to_vec());
                    }
                }
            }
        }

        // Resolve a vanilla sprite prefix through the active `GameTables`
        // sprite-name table so `[SPRITES]`/`Text` renames affect psprite and
        // FX lump lookups (which are not keyed by a `SpriteNum`).
        let resolved_sprite = |logical: [u8; 4]| -> [u8; 4] {
            doom_sim::info::SPRNAMES
                .iter()
                .position(|&name| name == logical)
                .and_then(|idx| tables.sprnames.get(idx).copied())
                .unwrap_or(logical)
        };

        const PSPRITE_PREFIXES: [[u8; 4]; 15] = [
            *b"PUNG", *b"PISG", *b"PISF", *b"SHTG", *b"SHTF", *b"SHT2", *b"CHGG", *b"CHGF",
            *b"MISG", *b"MISF", *b"SAWG", *b"PLSG", *b"PLSF", *b"BFGG", *b"BFGF",
        ];
        let mut psprite_patches = HashMap::new();
        for logical in PSPRITE_PREFIXES {
            let prefix = resolved_sprite(logical);
            let pstr = std::str::from_utf8(&prefix).unwrap_or("");
            for frame in 0u8..10 {
                let letter = (b'A' + frame) as char;
                let lump_name = format!("{}{}0", pstr, letter);
                if let Some(bytes) = stack.lump_data_by_name(&lump_name) {
                    psprite_patches.insert((prefix, frame), StoredPatch::new(bytes.to_vec()));
                }
            }
        }

        let mut fx_sprites = HashMap::new();
        // Bullet puffs (`PUFFA0..PUFFD0`), plasma (`PLSSA..B`, `PLSEA..E`), BFG (`BFS1A..B`, `BFE1A..F`),
        // and rocket explosion (`MISLB0..MISLD0`). Keyed by the vanilla logical
        // prefix used by the sim/app sprite selectors, loaded from the current
        // renamed lump prefix.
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
        for &(logical, frames) in FX_TABLE {
            let prefix = resolved_sprite(logical);
            let pstr = std::str::from_utf8(&prefix).unwrap_or("");
            for f in 0..frames {
                let letter = (b'A' + f) as char;
                let bytes = stack
                    .lump_data_by_name(&format!("{}{}0", pstr, letter))
                    .or_else(|| stack.lump_data_by_name(&format!("{}{}5", pstr, letter)))
                    .or_else(|| stack.lump_data_by_name(&format!("{}{}1", pstr, letter)));
                if let Some(b) = bytes {
                    fx_sprites.insert((logical, f), StoredPatch::new(b.to_vec()));
                }
            }
        }

        // Vanilla `R_InitSpriteDefs` (`doom_og/r_things.c:120-250`):
        // load all 8-way sprite rotation lumps (including mirrored pairs like `TROOA2A8`
        // and Arch-Vile `[`, `\`, `]` frames). Later WADs override earlier ones.
        let mut spr_prefix_map: HashMap<[u8; 4], usize> = HashMap::new();
        for (idx, &prefix) in tables.sprnames.iter().enumerate() {
            let upper = [
                prefix[0].to_ascii_uppercase(),
                prefix[1].to_ascii_uppercase(),
                prefix[2].to_ascii_uppercase(),
                prefix[3].to_ascii_uppercase(),
            ];
            spr_prefix_map.insert(upper, idx);
        }
        let mut sprite_lumps: Vec<StoredPatch> = Vec::new();
        let mut sprites: Vec<Vec<SpriteFrame>> = vec![Vec::new(); tables.sprnames.len()];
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
            sprite_lumps.push(StoredPatch::new(raw.to_vec()));

            let install = |sprites: &mut Vec<Vec<SpriteFrame>>,
                           frame_ch: u8,
                           rot_ch: u8,
                           flipped: bool| {
                let f_up = frame_ch.to_ascii_uppercase();
                if !(b'A'..=b']').contains(&f_up) {
                    return;
                }
                let frame = (f_up - b'A') as usize;
                let table = &mut sprites[spr_idx];
                if table.len() <= frame {
                    table.resize_with(frame + 1, SpriteFrame::default);
                }
                let entry = &mut table[frame];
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
            texture_ids,
            texture_names,
            texture_index,
            texture_rec_to_id,
            texture_anim,
            flat_data,
            flat_ids,
            flat_names,
            flat_index,
            flat_anim,
            anims,
            colormap,
            boom_extra_colormaps,
            boom_main_tranmap,
            boom_custom_tranmaps,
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
        let sf = self
            .sprites
            .get(sprite as usize)?
            .get(frame as usize)?;
        let rot = if sf.rotate { rotation & 7 } else { 0 };
        let id = sf.lump[rot]?;
        Some((self.sprite_lumps[id].raw.as_slice(), sf.flip[rot]))
    }

    /// Decoded sprite patch for the renderer hot path, alongside the raw lump
    /// bytes (pixel data) and horizontal flip flag.
    pub fn get_sprite_decoded(
        &self,
        sprite: doom_sim::info::SpriteNum,
        frame: u8,
        rotation: usize,
    ) -> Option<(&[u8], &DecodedPatch, bool)> {
        let sf = self
            .sprites
            .get(sprite as usize)?
            .get(frame as usize)?;
        let rot = if sf.rotate { rotation & 7 } else { 0 };
        let id = sf.lump[rot]?;
        let stored = &self.sprite_lumps[id];
        Some((stored.raw.as_slice(), &stored.decoded, sf.flip[rot]))
    }

    #[allow(dead_code)] // Raw patch accessor retained for callers/tests.
    pub fn get_psprite(&self, sprite: [u8; 4], frame: u8) -> Option<&[u8]> {
        self.psprite_patches
            .get(&(sprite, frame))
            .map(|v| v.raw.as_slice())
    }

    pub fn get_psprite_decoded(
        &self,
        sprite: [u8; 4],
        frame: u8,
    ) -> Option<(&[u8], &DecodedPatch)> {
        self.psprite_patches
            .get(&(sprite, frame))
            .map(|v| (v.raw.as_slice(), &v.decoded))
    }

    #[allow(dead_code)] // Raw patch accessor retained for callers/tests.
    pub fn get_fx_sprite(&self, sprite: [u8; 4], frame: u8) -> Option<&[u8]> {
        self.fx_sprites
            .get(&(sprite, frame))
            .map(|v| v.raw.as_slice())
    }

    pub fn get_fx_sprite_decoded(
        &self,
        sprite: [u8; 4],
        frame: u8,
    ) -> Option<(&[u8], &DecodedPatch)> {
        self.fx_sprites
            .get(&(sprite, frame))
            .map(|v| (v.raw.as_slice(), &v.decoded))
    }

    /// Raw `COLORMAP` lump loaded from the WAD stack (authoritative source for
    /// the gamma-baked `ColorTables` lighting rows).
    pub fn colormap_lump(&self) -> &[u8] {
        &self.colormap
    }

    /// Boom custom colormaps in `C_START`..`C_END` order (indices `1..`).
    pub fn boom_extra_colormaps(&self) -> &[Vec<u8>] {
        &self.boom_extra_colormaps
    }

    /// Boom translucent 2s/sprite filter map: `-1` opaque (None), `0` main
    /// `TRANMAP` (or synthesized), `>0` custom stack lump encoded as index+1.
    pub fn boom_tranmap(&self, tranlump: i32) -> Option<&[u8]> {
        if tranlump < 0 {
            return None;
        }
        if tranlump == 0 {
            return (!self.boom_main_tranmap.is_empty()).then_some(self.boom_main_tranmap.as_slice());
        }
        self.boom_custom_tranmaps
            .get(&((tranlump - 1) as usize))
            .map(|v| v.as_slice())
    }

    #[inline]
    pub fn get_texture(&self, raw_name: &[u8; 8]) -> Option<&WallTexture> {
        if raw_name[0] == 0 || raw_name[0] == b'-' {
            return None;
        }
        let key = normalize_name(raw_name);
        let id = self.texture_ids.get(&key)? as usize;
        self.textures.get(id)
    }

    /// Vanilla `texturetranslation[pic]` (`P_UpdateSpecials` in `doom_og/p_spec.c:1100-1110`).
    #[inline]
    pub fn get_texture_animated(&self, raw_name: &[u8; 8], level_time: i32) -> Option<&WallTexture> {
        self.get_texture_animated_resolved(raw_name, level_time)
            .map(|(_, tex)| tex)
    }

    /// Like [`Self::get_texture_animated`], also returning the resolved
    /// (normalized) frame name so brightmaps follow animated textures.
    #[inline]
    pub fn get_texture_animated_resolved(
        &self,
        raw_name: &[u8; 8],
        level_time: i32,
    ) -> Option<([u8; 8], &WallTexture)> {
        if raw_name[0] == 0 || raw_name[0] == b'-' {
            return None;
        }
        let key = normalize_name(raw_name);
        let idx = self.texture_index.get(&key)? as usize;
        if let Some(anim_idx) = self.texture_anim.get(idx).copied().flatten() {
            let anim = &self.anims[anim_idx];
            let step = (level_time.max(0) as usize) / anim.speed;
            let pic = anim.basepic + ((step + idx) % anim.numpics);
            if let Some(&id) = self.texture_rec_to_id.get(pic) {
                if let Some(tex) = self.textures.get(id as usize) {
                    if let Some(&resolved) = self.texture_names.get(pic) {
                        return Some((resolved, tex));
                    }
                }
            }
        }
        // `texture_index` and `texture_rec_to_id` are parallel record arrays,
        // so the non-animated path needs no second name lookup in `texture_ids`.
        let id = *self.texture_rec_to_id.get(idx)? as usize;
        self.textures.get(id).map(|tex| (key, tex))
    }

    /// Vanilla `flattranslation[pic]` (`P_UpdateSpecials` in `doom_og/p_spec.c:1100-1110`).
    /// Returns the resolved, normalized flat name too so render-side caches
    /// (mip chains) key on the actual animated frame rather than the base flat.
    #[inline]
    pub fn get_flat_animated(
        &self,
        raw_name: &[u8; 8],
        level_time: i32,
    ) -> Option<([u8; 8], &[u8; 4096])> {
        let key = normalize_name(raw_name);
        if let Some(idx) = self.flat_index.get(&key) {
            let idx = idx as usize;
            if let Some(anim_idx) = self.flat_anim.get(idx).copied().flatten() {
                let anim = &self.anims[anim_idx];
                let step = (level_time.max(0) as usize) / anim.speed;
                let pic = anim.basepic + ((step + idx) % anim.numpics);
                if let Some(&anim_name) = self.flat_names.get(pic) {
                    if let Some(id) = self.flat_ids.get(&anim_name) {
                        return self
                            .flat_data
                            .get(id as usize)
                            .map(|flat| (anim_name, flat));
                    }
                }
            }
        }
        self.flat_ids
            .get(&key)
            .and_then(|id| self.flat_data.get(id as usize))
            .map(|flat| (key, flat))
    }

    pub fn get_or_load_flat(&mut self, stack: &WadStack, raw_name: &[u8; 8]) -> Option<&[u8; 4096]> {
        let key = normalize_name(raw_name);
        if let Some(id) = self.flat_ids.get(&key) {
            return self.flat_data.get(id as usize);
        }
        let s = name_to_str(&key);
        if let Some(raw) = stack.lump_data_by_name(s) {
            if raw.len() >= 4096 {
                let mut arr = [0u8; 4096];
                arr.copy_from_slice(&raw[..4096]);
                let id = self.flat_data.len() as u32;
                self.flat_data.push(arr);
                self.flat_ids.insert(&key, id);
                return self.flat_data.get(id as usize);
            }
        }
        None
    }

    /// Map a palette index through Vanilla `COLORMAP` in index space (kept for
    /// texture/index-space callers and tests). The 32-bit renderer resolves
    /// pixels through `ColorTables` instead.
    #[inline]
    #[allow(dead_code)]
    pub fn shade(&self, color: u8, light_index: usize) -> u8 {
        let idx = light_index.min(32) * 256 + (color as usize);
        self.colormap.get(idx).copied().unwrap_or(color)
    }
}

#[cfg(test)]
impl TextureAtlas {
    /// Minimal empty atlas for renderer unit tests (optional test colormap).
    pub(crate) fn test_atlas(colormap: Vec<u8>) -> Self {
        Self {
            textures: Vec::new(),
            texture_ids: FastNameMap::new(),
            texture_names: Vec::new(),
            texture_index: FastNameMap::new(),
            texture_rec_to_id: Vec::new(),
            texture_anim: Vec::new(),
            flat_data: Vec::new(),
            flat_ids: FastNameMap::new(),
            flat_names: Vec::new(),
            flat_index: FastNameMap::new(),
            flat_anim: Vec::new(),
            anims: Vec::new(),
            colormap,
            boom_extra_colormaps: Vec::new(),
            boom_main_tranmap: Vec::new(),
            boom_custom_tranmaps: HashMap::new(),
            psprite_patches: HashMap::new(),
            fx_sprites: HashMap::new(),
            sprite_lumps: Vec::new(),
            sprites: Vec::new(),
        }
    }

    pub(crate) fn insert_psprite_for_test(
        &mut self,
        sprite: [u8; 4],
        frame: u8,
        patch: Vec<u8>,
    ) {
        self.psprite_patches
            .insert((sprite, frame), StoredPatch::new(patch));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_patch(width: i16, height: i16, cols: &[&[(u8, u8, u8)]]) -> Vec<u8> {
        let mut patch = vec![0u8; 8 + width as usize * 4];
        patch[0..2].copy_from_slice(&width.to_le_bytes());
        patch[2..4].copy_from_slice(&height.to_le_bytes());
        for (ci, posts) in cols.iter().enumerate() {
            let ofs = patch.len() as u32;
            patch[8 + ci * 4..8 + ci * 4 + 4].copy_from_slice(&ofs.to_le_bytes());
            for &(topdelta, length, color) in posts.iter() {
                patch.push(topdelta);
                patch.push(length);
                patch.push(0);
                patch.extend(std::iter::repeat(color).take(length as usize));
                patch.push(0);
            }
            patch.push(0xff);
        }
        patch
    }

    #[test]
    fn wall_texture_composition_clips_posts_to_patch_height() {
        let patch = make_patch(1, 20, &[&[(5, 30, 7)]]);
        let mut tex = WallTexture {
            width: 1,
            height: 64,
            columns: vec![0; 64],
            opaque: vec![false; 64],
            opaque_spans: Vec::new(),
            column_span_offsets: Vec::new(),
        };
        blit_patch_into_texture(&mut tex, 0, 0, &patch, &[1]);
        assert!(!tex.opaque[4]);
        assert!(tex.opaque[5..20].iter().all(|&o| o));
        assert!(tex.opaque[20..].iter().all(|&o| !o));
        assert!(tex.columns[5..20].iter().all(|&c| c == 7));
    }

    #[test]
    fn multi_patch_masked_columns_composite_without_medusa_gaps() {
        let patch_a = make_patch(2, 8, &[&[(2, 2, 10)], &[(0, 1, 20)]]);
        let patch_b = make_patch(2, 8, &[&[(6, 2, 30)], &[(4, 2, 40)]]);
        let mut tex = WallTexture {
            width: 2,
            height: 8,
            columns: vec![0; 16],
            opaque: vec![false; 16],
            opaque_spans: Vec::new(),
            column_span_offsets: Vec::new(),
        };
        blit_patch_into_texture(&mut tex, 0, 0, &patch_a, &[2, 2]);
        blit_patch_into_texture(&mut tex, 0, 0, &patch_b, &[2, 2]);

        // Both patches composite per column; gaps remain transparent and
        // sample_masked wraps horizontally without tiling vertically.
        assert_eq!(tex.sample_masked(0, 2), Some(10));
        assert_eq!(tex.sample_masked(0, 6), Some(30));
        assert_eq!(tex.sample_masked(0, 4), None);
        assert_eq!(tex.sample_masked(3, 0), Some(20));
        assert_eq!(tex.sample_masked(-1, 0), Some(20));
        assert_eq!(tex.sample_masked(1, 4), Some(40));
        assert_eq!(tex.sample_masked(0, 8), None);
        assert_eq!(tex.sample_masked(0, -1), None);
    }

    #[test]
    fn patch_post_tops_handle_absolute_and_deepsea_cumulative() {
        let mut prev = -1;
        assert_eq!(next_patch_post_top(&mut prev, 10), 10);
        assert_eq!(next_patch_post_top(&mut prev, 40), 40);
        // Standard increasing topdeltas remain absolute.
        assert_eq!(next_patch_post_top(&mut prev, 80), 80);

        // Once a post would exceed 254 px, DeePsea uses a cumulative delta.
        let mut prev = 250;
        assert_eq!(next_patch_post_top(&mut prev, 5), 255);
        assert_eq!(next_patch_post_top(&mut prev, 10), 265);
        assert_eq!(next_patch_post_top(&mut prev, 20), 285);
    }

    #[test]
    fn patch_post_clipping_bounds_declared_height() {
        assert_eq!(clip_patch_post_length(300, 250, 60), 50);
        assert_eq!(clip_patch_post_length(300, 300, 10), 0);
        assert_eq!(clip_patch_post_length(300, 310, 10), 0);
        assert_eq!(clip_patch_post_length(300, -1, 10), 0);
        assert_eq!(clip_patch_post_length(0, 10, 60), 60);
    }

    #[test]
    fn wall_texture_composition_handles_deepsea_tall_patch() {
        // One-column 300px patch: post at top 200 len 4, then cumulative
        // topdelta 50 -> absolute top 250 len 50. Column has one patch, so
        // single-patch origin_y stays 0 (Vanilla R_GenerateLookup behavior).
        let mut patch = vec![0u8; 12];
        patch[0..2].copy_from_slice(&1i16.to_le_bytes());
        patch[2..4].copy_from_slice(&300i16.to_le_bytes());
        patch[8..12].copy_from_slice(&12u32.to_le_bytes());
        patch.push(200);
        patch.push(4);
        patch.push(0);
        patch.extend([3u8; 4]);
        patch.push(0);
        patch.push(50);
        patch.push(50);
        patch.push(0);
        patch.extend([5u8; 50]);
        patch.push(0);
        patch.push(0xff);

        let mut tex = WallTexture {
            width: 1,
            height: 300,
            columns: vec![0; 300],
            opaque: vec![false; 300],
            opaque_spans: Vec::new(),
            column_span_offsets: Vec::new(),
        };
        blit_patch_into_texture(&mut tex, 0, 0, &patch, &[1]);
        assert!(tex.opaque[199..200].iter().all(|&o| !o));
        assert!(tex.opaque[200..204].iter().all(|&o| o));
        assert!(tex.opaque[204..250].iter().all(|&o| !o));
        assert!(tex.opaque[250..300].iter().all(|&o| o));
        assert_eq!(tex.columns[200], 3);
        assert_eq!(tex.columns[203], 3);
        assert_eq!(tex.columns[250], 5);
        assert_eq!(tex.columns[299], 5);
    }

    #[test]
    fn wall_texture_samples_tile_non_power_of_two_and_mask_vertical() {
        let tex = WallTexture {
            width: 3,
            height: 5,
            columns: (0..15).map(|i| i as u8).collect(),
            opaque: vec![true; 15],
            opaque_spans: Vec::new(),
            column_span_offsets: Vec::new(),
        };
        assert_eq!(tex.sample(3, 0), tex.sample(0, 0));
        assert_eq!(tex.sample(-1, 0), tex.sample(2, 0));
        assert_eq!(tex.sample(0, 5), tex.sample(0, 0));
        assert_eq!(tex.sample(0, -1), tex.sample(0, 4));
        // Masked mids do not tile vertically and return None outside height.
        assert_eq!(tex.sample_masked(0, 5), None);
        assert_eq!(tex.sample_masked(-1, 4), Some(14));
        assert!(tex.sample_masked(3, 1).is_some());
    }

    #[test]
    fn texture_v_wrap_matches_euclidean_modulo_for_all_heights() {
        for height in [1usize, 2, 3, 4, 5, 16, 31, 64, 127, 128, 300, 1024] {
            for v in [
                i32::MIN,
                -4097,
                -1025,
                -300,
                -129,
                -128,
                -65,
                -64,
                -1,
                0,
                1,
                63,
                64,
                65,
                127,
                128,
                129,
                300,
                4097,
                i32::MAX,
            ] {
                let expected = v.rem_euclid(height as i32) as usize;
                assert_eq!(
                    wrap_texture_v(v, height),
                    expected,
                    "height={height} v={v}"
                );
            }
        }
    }

    #[derive(Debug, PartialEq, Eq)]
    struct RefDecoded {
        width: i32,
        height: i32,
        left: i32,
        top: i32,
        columns: Vec<(bool, Vec<(i32, usize, usize)>)>,
    }

    /// Old renderer-style raw patch parser used as the parity oracle.
    fn reference_decode(raw: &[u8]) -> RefDecoded {
        if raw.len() < 8 {
            return RefDecoded {
                width: 0,
                height: 0,
                left: 0,
                top: 0,
                columns: Vec::new(),
            };
        }
        let width = i16::from_le_bytes([raw[0], raw[1]]) as i32;
        let patch_height = i16::from_le_bytes([raw[2], raw[3]]) as i32;
        let left = i16::from_le_bytes([raw[4], raw[5]]) as i32;
        let top = i16::from_le_bytes([raw[6], raw[7]]) as i32;
        let mut columns = Vec::new();
        for col in 0..width.max(0) {
            let ofs_pos = 8 + (col as usize) * 4;
            if ofs_pos + 4 > raw.len() {
                columns.push((false, Vec::new()));
                continue;
            }
            let mut pos = u32::from_le_bytes([
                raw[ofs_pos],
                raw[ofs_pos + 1],
                raw[ofs_pos + 2],
                raw[ofs_pos + 3],
            ]) as usize;
            let mut prev_top = -1i32;
            let mut posts = Vec::new();
            while pos < raw.len() {
                let topdelta = raw[pos];
                if topdelta == 0xff {
                    break;
                }
                if pos + 3 >= raw.len() {
                    break;
                }
                let raw_length = raw[pos + 1] as usize;
                let data_start = pos + 3;
                let data_end = data_start + raw_length;
                if data_end > raw.len() {
                    break;
                }
                let abs_top = next_patch_post_top(&mut prev_top, topdelta);
                let length = clip_patch_post_length(patch_height, abs_top, raw_length);
                if length > 0 {
                    posts.push((abs_top, length, data_start));
                }
                pos = data_end + 1;
            }
            columns.push((true, posts));
        }
        RefDecoded {
            width,
            height: patch_height,
            left,
            top,
            columns,
        }
    }

    #[test]
    fn decoded_patch_matches_reference_parser_exactly() {
        let normal = make_patch(
            4,
            32,
            &[
                &[(4, 3, 10), (10, 5, 20)],
                &[],
                &[(0, 8, 30)],
                &[(20, 8, 40), (31, 12, 50)],
            ],
        );
        // DeePsea tall patch: cumulative topdeltas after a > 254px top.
        let mut tall = vec![0u8; 12];
        tall[0..2].copy_from_slice(&1i16.to_le_bytes());
        tall[2..4].copy_from_slice(&300i16.to_le_bytes());
        tall[8..12].copy_from_slice(&12u32.to_le_bytes());
        tall.extend([200, 4, 0]);
        tall.extend([3u8; 4]);
        tall.push(0);
        tall.extend([50, 50, 0]);
        tall.extend([5u8; 50]);
        tall.push(0);
        tall.push(0xff);
        // Truncated offset table: later columns are invalid, first remains valid.
        let malformed = vec![3, 0, 40, 0, 0, 0, 0, 0, 8, 0, 0, 0];

        for raw in [normal.as_slice(), tall.as_slice(), malformed.as_slice()] {
            let got = DecodedPatch::decode(raw);
            let expected = reference_decode(raw);
            assert_eq!(got.width, expected.width);
            assert_eq!(got.height, expected.height);
            assert_eq!(got.left_offset, expected.left);
            assert_eq!(got.top_offset, expected.top);
            assert_eq!(got.columns.len(), expected.columns.len());
            for (ci, (exp_valid, exp_posts)) in expected.columns.iter().enumerate() {
                let col = got.columns[ci];
                assert_eq!(col.valid, *exp_valid, "column {ci} validity");
                let start = col.start as usize;
                let end = start + col.len as usize;
                let got_posts: Vec<(i32, usize, usize)> = got.posts[start..end]
                    .iter()
                    .map(|p| (p.top, p.len, p.data_start))
                    .collect();
                assert_eq!(&got_posts, exp_posts, "column {ci} posts");
            }
            assert_eq!(got.column_posts(0).is_some(), expected.columns.first().map(|c| c.0).unwrap_or(false));
        }
        // Short lump: both decoders yield zero width and no drawable posts.
        let short = DecodedPatch::decode(&[1, 0, 2, 0]);
        assert_eq!(short.width, 0);
        assert!(short.columns.is_empty());
    }

    #[test]
    fn tranmap_synthesis_tier_parity_matches_scalar() {
        use crate::render::simd::{self, SimdDispatch};
        let mut playpal = vec![0u8; 256 * 3];
        for i in 0..256usize {
            playpal[i * 3] = ((i * 37 + 11) & 0xFF) as u8;
            playpal[i * 3 + 1] = ((i * 73 + 29) & 0xFF) as u8;
            playpal[i * 3 + 2] = ((i * 151 + 7) & 0xFF) as u8;
        }
        // Duplicate colors force descending-color tie breaks in the scan.
        playpal[255 * 3] = playpal[0];
        playpal[255 * 3 + 1] = playpal[1];
        playpal[255 * 3 + 2] = playpal[2];
        let mut want = vec![0u8; 65536];
        // SAFETY: output length matches the 256x256 TRANMAP.
        unsafe { synthesize_boom_tranmap_scalar(&playpal, &mut want) };
        for level in simd::supported_levels() {
            let d = SimdDispatch::for_level(level);
            let mut got = vec![0u8; 65536];
            // SAFETY: output length matches the 256x256 TRANMAP.
            unsafe { (d.synthesize_tranmap)(&playpal, &mut got) };
            assert_eq!(got, want, "tranmap level={}", level.name());
        }
    }
}
