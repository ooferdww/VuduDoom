pub mod am_map;
pub mod finale;
pub mod hud;
pub mod intermission;
pub mod menu;
pub mod statusbar;
pub mod textures;
pub mod viewport;
pub mod wipe;

use std::collections::HashMap;

use textures::{clip_patch_post_length, next_patch_post_top};

/// Virtual 2D layout canvas (`320x200`) used by menus, HUD, intermission and finale.
/// The runtime framebuffer is larger and square-pixel 4:3; these helpers map the
/// virtual canvas onto it with nearest-neighbor scaling.
pub const VIRTUAL_WIDTH: usize = 320;
pub const VIRTUAL_HEIGHT: usize = 200;
pub const SBAR_HEIGHT: usize = 32;
pub const VIRTUAL_VIEW_HEIGHT: usize = VIRTUAL_HEIGHT - SBAR_HEIGHT; // 168

/// Largest exact 4:3 framebuffer (`width = height * 4 / 3`) that fits within
/// the available client area, with a `320x200` minimum fallback.
pub fn fit_4x3_framebuffer(avail_width: usize, avail_height: usize) -> (usize, usize) {
    let max_h = avail_height.min(avail_width.saturating_mul(3) / 4);
    // Keep exact 4:3 integer dimensions (height a multiple of 3, width of 4).
    let h = (max_h / 3) * 3;
    let w = (h / 3) * 4;
    if w < VIRTUAL_WIDTH || h < VIRTUAL_HEIGHT {
        (VIRTUAL_WIDTH, VIRTUAL_HEIGHT)
    } else {
        (w, h)
    }
}

pub const NUM_PALETTES: usize = 14;
pub const NUM_GAMMA_LEVELS: usize = 5;

/// Exact Vanilla `gammatable[5][256]` (`doom_og/v_video.c:51-133`).
pub const GAMMATABLE: [[u8; 256]; NUM_GAMMA_LEVELS] = [
    [
        1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16,
        17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32,
        33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48,
        49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64,
        65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80,
        81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 94, 95, 96,
        97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112,
        113, 114, 115, 116, 117, 118, 119, 120, 121, 122, 123, 124, 125, 126, 127, 128,
        128, 129, 130, 131, 132, 133, 134, 135, 136, 137, 138, 139, 140, 141, 142, 143,
        144, 145, 146, 147, 148, 149, 150, 151, 152, 153, 154, 155, 156, 157, 158, 159,
        160, 161, 162, 163, 164, 165, 166, 167, 168, 169, 170, 171, 172, 173, 174, 175,
        176, 177, 178, 179, 180, 181, 182, 183, 184, 185, 186, 187, 188, 189, 190, 191,
        192, 193, 194, 195, 196, 197, 198, 199, 200, 201, 202, 203, 204, 205, 206, 207,
        208, 209, 210, 211, 212, 213, 214, 215, 216, 217, 218, 219, 220, 221, 222, 223,
        224, 225, 226, 227, 228, 229, 230, 231, 232, 233, 234, 235, 236, 237, 238, 239,
        240, 241, 242, 243, 244, 245, 246, 247, 248, 249, 250, 251, 252, 253, 254, 255,
    ],
    [
        2, 4, 5, 7, 8, 10, 11, 12, 14, 15, 16, 18, 19, 20, 21, 23, 24, 25, 26, 27, 29, 30, 31,
        32, 33, 34, 36, 37, 38, 39, 40, 41, 42, 44, 45, 46, 47, 48, 49, 50, 51, 52, 54, 55,
        56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 69, 70, 71, 72, 73, 74, 75, 76, 77,
        78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 94, 95, 96, 97, 98,
        99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114,
        115, 116, 117, 118, 119, 120, 121, 122, 123, 124, 125, 126, 127, 128, 129, 129,
        130, 131, 132, 133, 134, 135, 136, 137, 138, 139, 140, 141, 142, 143, 144, 145,
        146, 147, 148, 148, 149, 150, 151, 152, 153, 154, 155, 156, 157, 158, 159, 160,
        161, 162, 163, 163, 164, 165, 166, 167, 168, 169, 170, 171, 172, 173, 174, 175,
        175, 176, 177, 178, 179, 180, 181, 182, 183, 184, 185, 186, 186, 187, 188, 189,
        190, 191, 192, 193, 194, 195, 196, 196, 197, 198, 199, 200, 201, 202, 203, 204,
        205, 205, 206, 207, 208, 209, 210, 211, 212, 213, 214, 214, 215, 216, 217, 218,
        219, 220, 221, 222, 222, 223, 224, 225, 226, 227, 228, 229, 230, 230, 231, 232,
        233, 234, 235, 236, 237, 237, 238, 239, 240, 241, 242, 243, 244, 245, 245, 246,
        247, 248, 249, 250, 251, 252, 252, 253, 254, 255,
    ],
    [
        4, 7, 9, 11, 13, 15, 17, 19, 21, 22, 24, 26, 27, 29, 30, 32, 33, 35, 36, 38, 39, 40, 42,
        43, 45, 46, 47, 48, 50, 51, 52, 54, 55, 56, 57, 59, 60, 61, 62, 63, 65, 66, 67, 68, 69,
        70, 72, 73, 74, 75, 76, 77, 78, 79, 80, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93,
        94, 95, 96, 97, 98, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112,
        113, 114, 114, 115, 116, 117, 118, 119, 120, 121, 122, 123, 124, 125, 126, 127, 128,
        129, 130, 131, 132, 133, 133, 134, 135, 136, 137, 138, 139, 140, 141, 142, 143, 144,
        144, 145, 146, 147, 148, 149, 150, 151, 152, 153, 153, 154, 155, 156, 157, 158, 159,
        160, 160, 161, 162, 163, 164, 165, 166, 166, 167, 168, 169, 170, 171, 172, 172, 173,
        174, 175, 176, 177, 178, 178, 179, 180, 181, 182, 183, 183, 184, 185, 186, 187, 188,
        188, 189, 190, 191, 192, 193, 193, 194, 195, 196, 197, 197, 198, 199, 200, 201, 201,
        202, 203, 204, 205, 206, 206, 207, 208, 209, 210, 210, 211, 212, 213, 213, 214, 215,
        216, 217, 217, 218, 219, 220, 221, 221, 222, 223, 224, 224, 225, 226, 227, 228, 228,
        229, 230, 231, 231, 232, 233, 234, 235, 235, 236, 237, 238, 238, 239, 240, 241, 241,
        242, 243, 244, 244, 245, 246, 247, 247, 248, 249, 250, 251, 251, 252, 253, 254, 254,
        255,
    ],
    [
        8, 12, 16, 19, 22, 24, 27, 29, 31, 34, 36, 38, 40, 41, 43, 45, 47, 49, 50, 52, 53, 55,
        57, 58, 60, 61, 63, 64, 65, 67, 68, 70, 71, 72, 74, 75, 76, 77, 79, 80, 81, 82, 84, 85,
        86, 87, 88, 90, 91, 92, 93, 94, 95, 96, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107,
        108, 109, 110, 111, 112, 113, 114, 115, 116, 117, 118, 119, 120, 121, 122, 123, 124,
        125, 126, 127, 128, 129, 130, 131, 132, 133, 134, 135, 135, 136, 137, 138, 139, 140,
        141, 142, 143, 143, 144, 145, 146, 147, 148, 149, 150, 150, 151, 152, 153, 154, 155,
        155, 156, 157, 158, 159, 160, 160, 161, 162, 163, 164, 165, 165, 166, 167, 168, 169,
        169, 170, 171, 172, 173, 173, 174, 175, 176, 176, 177, 178, 179, 180, 180, 181, 182,
        183, 183, 184, 185, 186, 186, 187, 188, 189, 189, 190, 191, 192, 192, 193, 194, 195,
        195, 196, 197, 197, 198, 199, 200, 200, 201, 202, 202, 203, 204, 205, 205, 206, 207,
        207, 208, 209, 210, 210, 211, 212, 212, 213, 214, 214, 215, 216, 216, 217, 218, 219,
        219, 220, 221, 221, 222, 223, 223, 224, 225, 225, 226, 227, 227, 228, 229, 229, 230,
        231, 231, 232, 233, 233, 234, 235, 235, 236, 237, 237, 238, 238, 239, 240, 240, 241,
        242, 242, 243, 244, 244, 245, 246, 246, 247, 247, 248, 249, 249, 250, 251, 251, 252,
        253, 253, 254, 254, 255,
    ],
    [
        16, 23, 28, 32, 36, 39, 42, 45, 48, 50, 53, 55, 57, 60, 62, 64, 66, 68, 69, 71, 73, 75, 76,
        78, 80, 81, 83, 84, 86, 87, 89, 90, 92, 93, 94, 96, 97, 98, 100, 101, 102, 103, 105, 106,
        107, 108, 109, 110, 112, 113, 114, 115, 116, 117, 118, 119, 120, 121, 122, 123, 124,
        125, 126, 128, 128, 129, 130, 131, 132, 133, 134, 135, 136, 137, 138, 139, 140, 141,
        142, 143, 143, 144, 145, 146, 147, 148, 149, 150, 150, 151, 152, 153, 154, 155, 155,
        156, 157, 158, 159, 159, 160, 161, 162, 163, 163, 164, 165, 166, 166, 167, 168, 169,
        169, 170, 171, 172, 172, 173, 174, 175, 175, 176, 177, 177, 178, 179, 180, 180, 181,
        182, 182, 183, 184, 184, 185, 186, 187, 187, 188, 189, 189, 190, 191, 191, 192, 193,
        193, 194, 195, 195, 196, 196, 197, 198, 198, 199, 200, 200, 201, 202, 202, 203, 203,
        204, 205, 205, 206, 207, 207, 208, 208, 209, 210, 210, 211, 211, 212, 213, 213, 214,
        214, 215, 216, 216, 217, 217, 218, 219, 219, 220, 220, 221, 221, 222, 223, 223, 224,
        224, 225, 225, 226, 227, 227, 228, 228, 229, 229, 230, 230, 231, 232, 232, 233, 233,
        234, 234, 235, 235, 236, 236, 237, 237, 238, 239, 239, 240, 240, 241, 241, 242, 242,
        243, 243, 244, 244, 245, 245, 246, 246, 247, 247, 248, 248, 249, 249, 250, 250, 251,
        251, 252, 252, 253, 254, 254, 255, 255,
    ],
];

/// 14 Vanilla `PLAYPAL` 256-color RGB palettes precomputed across all 5 gamma levels:
/// - `0`: Normal
/// - `1..=8`: Red pain / berserk (`STARTREDPALS`, `NUMREDPALS = 8`)
/// - `9..=12`: Gold pickup flash (`STARTBONUSPALS`, `NUMBONUSPALS = 4`)
/// - `13`: Green radiation suit (`RADIATIONPAL`)
pub struct Palette {
    pub palettes: [[[u32; 256]; NUM_PALETTES]; NUM_GAMMA_LEVELS],
    pub gamma: usize,
}

impl Palette {
    pub fn from_playpal(data: &[u8]) -> Self {
        let mut palettes = [[[0u32; 256]; NUM_PALETTES]; NUM_GAMMA_LEVELS];
        for g in 0..NUM_GAMMA_LEVELS {
            let gt = &GAMMATABLE[g];
            for p in 0..NUM_PALETTES {
                let pal_ofs = p * 768;
                if pal_ofs + 768 <= data.len() {
                    for i in 0..256 {
                        let base = pal_ofs + i * 3;
                        let r = gt[data[base] as usize] as u32;
                        let g_ch = gt[data[base + 1] as usize] as u32;
                        let b = gt[data[base + 2] as usize] as u32;
                        palettes[g][p][i] = (r << 16) | (g_ch << 8) | b;
                    }
                } else if p > 0 {
                    palettes[g][p] = palettes[g][0];
                }
            }
        }
        Self { palettes, gamma: 0 }
    }

    pub fn set_gamma(&mut self, gamma: usize) {
        self.gamma = gamma.min(NUM_GAMMA_LEVELS - 1);
    }
}

/// Selector for a resolved 256-entry lighting row. Keeping special rows in
/// separate variants prevents invulnerability/fuzz/infrared/fullbright from
/// accidentally passing through the interpolated smooth ramp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShadeRow {
    /// Interpolated lighting level (`0` brightest ..= `255` darkest).
    Smooth(u8),
    /// Exact `COLORMAP` source row (`0..=31`).
    Fixed(u8),
    /// Exact `COLORMAP` row 32 (`INVERSECOLORMAP`).
    Invulnerable,
}

impl ShadeRow {
    /// Convert the pre-Phase-4 integer light index (`0..=31` exact rows, `32`
    /// invulnerability, larger values clamped like the old `shade()`).
    #[inline]
    pub fn exact_row(index: usize) -> Self {
        if index >= 32 {
            Self::Invulnerable
        } else {
            Self::Fixed(index as u8)
        }
    }
}

/// Per-channel affine tint derived from one gamma-baked `PLAYPAL` flash
/// palette relative to `PLAYPAL[0]`. Coefficients use Q8.8 fixed point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlashTint {
    gain: [i32; 3],
    bias: [i32; 3],
    identity: bool,
}

impl FlashTint {
    pub const IDENTITY: Self = Self {
        gain: [256; 3],
        bias: [0; 3],
        identity: true,
    };

    /// Fit `flash_channel ≈ gain * base_channel + bias` per channel using
    /// least squares over all 256 palette entries.
    fn fit(base: &[u32; 256], flash: &[u32; 256]) -> Self {
        if base == flash {
            return Self::IDENTITY;
        }
        let mut gain = [0i32; 3];
        let mut bias = [0i32; 3];
        for (c, (gain_slot, bias_slot)) in gain.iter_mut().zip(bias.iter_mut()).enumerate() {
            let shift = (2 - c) as u32 * 8;
            let (a, b) = fit_affine_channel(base, flash, shift);
            *gain_slot = (a * 256.0).round().clamp(-4096.0, 4096.0) as i32;
            *bias_slot = (b * 256.0).round().clamp(-1_000_000.0, 1_000_000.0) as i32;
        }
        let identity = gain == [256; 3] && bias == [0; 3];
        Self {
            gain,
            bias,
            identity,
        }
    }

    #[inline]
    pub fn is_identity(&self) -> bool {
        self.identity
    }

    /// Apply the tint to a packed `0x00RRGGBB` pixel with isolated channels
    /// and independent saturation to `0..=255`.
    #[inline]
    pub fn apply(&self, pixel: u32) -> u32 {
        if self.identity {
            return pixel;
        }
        let [gr, gg, gb] = self.gain;
        let [br, bg, bb] = self.bias;
        #[inline]
        fn channel(x: u32, gain: i32, bias: i32) -> u32 {
            let v = ((x as i32) * gain + bias + 128) >> 8;
            v.clamp(0, 255) as u32
        }
        let r = channel((pixel >> 16) & 0xFF, gr, br);
        let g = channel((pixel >> 8) & 0xFF, gg, bg);
        let b = channel(pixel & 0xFF, gb, bb);
        (r << 16) | (g << 8) | b
    }
}

/// Least-squares fit of a single channel: `y ≈ a * x + b`.
fn fit_affine_channel(base: &[u32; 256], flash: &[u32; 256], shift: u32) -> (f64, f64) {
    let n = base.len() as f64;
    let mut sx = 0.0;
    let mut sy = 0.0;
    let mut sxx = 0.0;
    let mut sxy = 0.0;
    for i in 0..base.len() {
        let x = ((base[i] >> shift) & 0xFF) as f64;
        let y = ((flash[i] >> shift) & 0xFF) as f64;
        sx += x;
        sy += y;
        sxx += x * x;
        sxy += x * y;
    }
    let denom = n * sxx - sx * sx;
    if denom.abs() < 1e-9 {
        (0.0, sy / n)
    } else {
        let a = (n * sxy - sx * sy) / denom;
        let b = (sy - a * sx) / n;
        (a, b)
    }
}

/// True-color palette/lighting tables built from the loaded `PLAYPAL` and
/// `COLORMAP` lumps. Assets stay 8-bit indexed; these tables resolve an index
/// to a gamma-baked `0x00RRGGBB` pixel.
pub struct ColorTables {
    /// Active gamma level these tables were built for.
    pub gamma: usize,
    /// Gamma-baked `PLAYPAL[0]` (base palette, flash index 0).
    pub pal_u32: [u32; 256],
    /// Exact gamma-baked `COLORMAP` rows 0..=31.
    pub source_rows: [[u32; 256]; 32],
    /// RGB-interpolated 256-row lighting LUT (0 = brightest, 255 = darkest).
    pub smooth_rows: Box<[[u32; 256]; 256]>,
    /// Exact gamma-baked `COLORMAP` row 32 (`INVERSECOLORMAP`).
    pub invuln_row: [u32; 256],
    /// Exact gamma-baked `COLORMAP` row 6 (Vanilla fuzz row).
    pub fuzz_row: [u32; 256],
    /// Gamma-aware affine tints for `PLAYPAL` flash palettes 1..14.
    pub flash_tints: [FlashTint; NUM_PALETTES],
    /// Deterministic `pal_u32` -> lowest source index map, used by parity fuzz.
    reverse_pal: HashMap<u32, u8>,
}

impl ColorTables {
    /// Build all tables for `gamma` from `PLAYPAL` (through `pal`) and the raw
    /// loaded `COLORMAP` lump. Missing/short colormap entries fall back to the
    /// identity mapping (`c -> pal_u32[c]`), matching the old `shade()` safety.
    pub fn build(pal: &Palette, colormap: &[u8], gamma: usize) -> Self {
        let gamma = gamma.min(NUM_GAMMA_LEVELS - 1);
        let pal_u32 = pal.palettes[gamma][0];

        let exact_row = |row: usize| -> [u32; 256] {
            let mut out = [0u32; 256];
            let base = row.saturating_mul(256);
            for (c, slot) in out.iter_mut().enumerate() {
                let mapped = colormap
                    .get(base + c)
                    .copied()
                    .unwrap_or(c as u8);
                *slot = pal_u32[mapped as usize];
            }
            out
        };

        let mut source_rows = [[0u32; 256]; 32];
        for (row, slot) in source_rows.iter_mut().enumerate() {
            *slot = exact_row(row);
        }
        let invuln_row = exact_row(32);
        let fuzz_row = source_rows[6];

        // 256-row RGB-interpolated LUT from the exact 32 lighting rows.
        // Level 0 -> source row 0, level 255 -> source row 31.
        let mut smooth_vec = vec![[0u32; 256]; 256];
        for (lvl, out_row) in smooth_vec.iter_mut().enumerate() {
            let t = lvl as f64 * 31.0 / 255.0;
            let r0 = t.floor() as usize;
            let r1 = (r0 + 1).min(31);
            let f = t - r0 as f64;
            let w = ((f * 256.0).round() as u32).min(256);
            let a_row = &source_rows[r0];
            let b_row = &source_rows[r1];
            for c in 0..256 {
                out_row[c] = lerp_rgb_u32(a_row[c], b_row[c], w);
            }
        }
        let smooth_rows: Box<[[u32; 256]; 256]> = smooth_vec
            .into_boxed_slice()
            .try_into()
            .expect("smooth lighting table must have 256 rows");

        // Lowest source index wins when gamma/PLAYPAL produce duplicate RGB
        // values (deterministic parity fallback; see COLOR32_AUDIT.md §6).
        let mut reverse_pal = HashMap::with_capacity(256);
        for (index, &color) in pal_u32.iter().enumerate() {
            reverse_pal.entry(color).or_insert(index as u8);
        }

        let mut flash_tints = [FlashTint::IDENTITY; NUM_PALETTES];
        for (p, slot) in flash_tints.iter_mut().enumerate().skip(1) {
            *slot = FlashTint::fit(&pal.palettes[gamma][0], &pal.palettes[gamma][p]);
        }

        Self {
            gamma,
            pal_u32,
            source_rows,
            smooth_rows,
            invuln_row,
            fuzz_row,
            flash_tints,
            reverse_pal,
        }
    }

    /// Rebuild the tables only when the gamma level actually changed.
    /// Returns `true` when a rebuild happened.
    pub fn sync_gamma(&mut self, pal: &Palette, colormap: &[u8], gamma: usize) -> bool {
        let gamma = gamma.min(NUM_GAMMA_LEVELS - 1);
        if self.gamma == gamma {
            return false;
        }
        *self = Self::build(pal, colormap, gamma);
        true
    }

    #[inline]
    #[allow(dead_code)] // Used by focused tests; callers index `pal_u32` directly.
    pub fn pal_color(&self, index: u8) -> u32 {
        self.pal_u32[index as usize]
    }

    #[inline]
    #[allow(dead_code)] // Used by focused tests; callers select via `row()`.
    pub fn smooth_row(&self, level: u8) -> &[u32; 256] {
        &self.smooth_rows[level as usize]
    }

    /// Select the resolved lighting row for a draw call. Only normal lighting
    /// may use `Smooth`; special rows stay exact.
    #[inline]
    pub fn row(&self, shade: ShadeRow) -> &[u32; 256] {
        match shade {
            ShadeRow::Smooth(level) => &self.smooth_rows[level as usize],
            ShadeRow::Fixed(row) => &self.source_rows[(row as usize).min(31)],
            ShadeRow::Invulnerable => &self.invuln_row,
        }
    }

    /// Vanilla parity fuzz through exact `COLORMAP[6]`. Base-palette RGB
    /// pixels recover their already-lightened palette index via `reverse_pal`;
    /// interpolated smooth-row and other 24-bit colors deterministically snap
    /// to the nearest base palette color before indexing `fuzz_row` (the
    /// sampled framebuffer already represents the darkened scene pixel, not
    /// the unlit source index). Colors with nonzero high bits are returned
    /// unchanged.
    #[inline]
    pub fn fuzz_shade(&self, color: u32) -> u32 {
        if let Some(&index) = self.reverse_pal.get(&color) {
            return self.fuzz_row[index as usize];
        }
        if color & 0xFF00_0000 != 0 {
            return color;
        }
        let mut best = 0usize;
        let mut best_dist = u32::MAX;
        for (idx, &candidate) in self.pal_u32.iter().enumerate() {
            let dr = ((color >> 16) & 0xFF) as i32 - ((candidate >> 16) & 0xFF) as i32;
            let dg = ((color >> 8) & 0xFF) as i32 - ((candidate >> 8) & 0xFF) as i32;
            let db = (color & 0xFF) as i32 - (candidate & 0xFF) as i32;
            let dist = (dr * dr + dg * dg + db * db) as u32;
            if dist < best_dist {
                best_dist = dist;
                best = idx;
                if dist == 0 {
                    break;
                }
            }
        }
        self.fuzz_row[best]
    }

    /// Apply the gamma-aware affine flash tint for `pal_idx` into `out`.
    /// Returns `false` (and leaves `out` untouched) for palette 0, out-of-range
    /// palettes, or identity/missing flash palettes.
    pub fn apply_flash(&self, pal_idx: usize, src: &[u32], out: &mut [u32]) -> bool {
        if pal_idx == 0 {
            return false;
        }
        let Some(tint) = self.flash_tints.get(pal_idx) else {
            return false;
        };
        if tint.is_identity() {
            return false;
        }
        for (dst, &px) in out.iter_mut().zip(src.iter()) {
            *dst = tint.apply(px);
        }
        true
    }
}

/// Interpolate two packed `0x00RRGGBB` colors component-wise with an 8-bit
/// weight (`w = 0` -> `a`, `w = 256` -> `b`), rounding to nearest.
#[inline]
fn lerp_rgb_u32(a: u32, b: u32, w: u32) -> u32 {
    let inv = 256 - w;
    let r = ((((a >> 16) & 0xFF) * inv + ((b >> 16) & 0xFF) * w + 128) >> 8) & 0xFF;
    let g = ((((a >> 8) & 0xFF) * inv + ((b >> 8) & 0xFF) * w + 128) >> 8) & 0xFF;
    let bl = (((a & 0xFF) * inv + (b & 0xFF) * w + 128) >> 8) & 0xFF;
    (r << 16) | (g << 8) | bl
}

/// Ceiling division for a positive divisor (`ceil(n / d)`).
#[inline]
fn div_ceil_i64(n: i64, d: i64) -> i64 {
    -((-n).div_euclid(d))
}

/// First destination pixel whose center samples virtual coordinate `>= v`.
#[inline]
fn scaled_virtual_start(v: i64, dst_len: usize, virtual_len: usize) -> i64 {
    div_ceil_i64(
        2 * v * dst_len as i64 - virtual_len as i64,
        2 * virtual_len as i64,
    )
}

/// Virtual coordinate sampled by destination pixel `dst` (nearest neighbor, pixel center).
#[inline]
fn sample_virtual(dst: usize, dst_len: usize, virtual_len: usize) -> usize {
    (((2 * dst as i64 + 1) * virtual_len as i64) / (2 * dst_len as i64)) as usize
}

/// Native pixel boundary corresponding to a virtual coordinate edge (clamped
/// to the destination length). Shared by UI patch scaling and native viewport
/// rectangles so their pixel boundaries line up exactly.
#[inline]
pub(crate) fn virtual_to_native_boundary(
    virtual_pos: i32,
    dst_len: usize,
    virtual_len: usize,
) -> usize {
    scaled_virtual_start(virtual_pos as i64, dst_len, virtual_len)
        .clamp(0, dst_len as i64) as usize
}

/// 32-bit `0x00RRGGBB` software framebuffer at the runtime native 4:3 resolution.
pub struct Framebuffer {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
}

impl Framebuffer {
    pub fn new(width: usize, height: usize) -> Self {
        Self::with_size(width, height)
    }

    pub fn with_size(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            pixels: vec![0u32; width * height],
        }
    }

    /// Clear the framebuffer to `pal_u32[color]` (2D colors use the base
    /// palette, never a lighting row).
    pub fn clear(&mut self, pal_u32: &[u32; 256], color: u8) {
        self.pixels.fill(pal_u32[color as usize]);
    }

    /// Clear the framebuffer to an already-resolved `0x00RRGGBB` color.
    #[allow(dead_code)] // Used by wipe/fuzz tests; production clears use pal_u32.
    pub fn clear_u32(&mut self, color: u32) {
        self.pixels.fill(color);
    }

    #[inline]
    #[allow(dead_code)]
    pub fn set_pixel(&mut self, x: usize, y: usize, color: u32) {
        if x < self.width && y < self.height {
            self.pixels[y * self.width + x] = color;
        }
    }

    /// Fill the whole framebuffer with a 64x64 flat tiled in the virtual
    /// `320x200` coordinate space and scaled to the native framebuffer.
    pub fn fill_flat_64(&mut self, pal_u32: &[u32; 256], flat: &[u8; 4096]) {
        let w = self.width;
        let h = self.height;
        for dy in 0..h {
            let vy = sample_virtual(dy, h, VIRTUAL_HEIGHT) & 63;
            let src_row = &flat[(vy << 6)..(vy << 6) + 64];
            let dst_row = &mut self.pixels[dy * w..(dy + 1) * w];
            for dx in 0..w {
                let vx = sample_virtual(dx, w, VIRTUAL_WIDTH) & 63;
                dst_row[dx] = pal_u32[src_row[vx] as usize];
            }
        }
    }

    #[inline]
    fn patch_x_span(&self, virtual_x: i64, scaled: bool) -> Option<(usize, usize)> {
        if scaled {
            let start = scaled_virtual_start(virtual_x, self.width, VIRTUAL_WIDTH).max(0);
            let end = scaled_virtual_start(virtual_x + 1, self.width, VIRTUAL_WIDTH)
                .min(self.width as i64);
            if end > start {
                Some((start as usize, end as usize))
            } else {
                None
            }
        } else if virtual_x >= 0 && virtual_x < self.width as i64 {
            let x = virtual_x as usize;
            Some((x, x + 1))
        } else {
            None
        }
    }

    #[inline]
    fn patch_y_span(&self, virtual_y: i64, virtual_h: usize, scaled: bool) -> Option<(usize, usize)> {
        if scaled {
            let start = scaled_virtual_start(virtual_y, self.height, VIRTUAL_HEIGHT).max(0);
            let end = scaled_virtual_start(virtual_y + virtual_h as i64, self.height, VIRTUAL_HEIGHT)
                .min(self.height as i64);
            if end > start {
                Some((start as usize, end as usize))
            } else {
                None
            }
        } else {
            let start = virtual_y.max(0);
            let end = (virtual_y + virtual_h as i64).min(self.height as i64);
            if end > start {
                Some((start as usize, end as usize))
            } else {
                None
            }
        }
    }

    fn blit_patch(
        &mut self,
        pal_u32: &[u32; 256],
        x: i32,
        y: i32,
        patch: &[u8],
        flipped: bool,
        scale_to_screen: bool,
    ) {
        if patch.len() < 8 {
            return;
        }
        let width = i16::from_le_bytes([patch[0], patch[1]]) as i32;
        let patch_height = i16::from_le_bytes([patch[2], patch[3]]) as i32;
        let left_offset = i16::from_le_bytes([patch[4], patch[5]]) as i32;
        let top_offset = i16::from_le_bytes([patch[6], patch[7]]) as i32;

        if width <= 0 {
            return;
        }

        let origin_x = x - left_offset;
        let origin_y = y - top_offset;
        let fb_w = self.width;

        for col in 0..width {
            let src_col = if flipped {
                (width - 1 - col) as usize
            } else {
                col as usize
            };
            let ofs_pos = 8 + src_col * 4;
            if ofs_pos + 4 > patch.len() {
                break;
            }
            let mut pos = u32::from_le_bytes([
                patch[ofs_pos],
                patch[ofs_pos + 1],
                patch[ofs_pos + 2],
                patch[ofs_pos + 3],
            ]) as usize;

            let sx_v = (origin_x + col) as i64;
            let Some((dst_x0, dst_x1)) = self.patch_x_span(sx_v, scale_to_screen) else {
                continue;
            };

            // Walk column posts until 0xFF terminator (with DeePsea tall-patch support).
            let mut prev_top: i32 = -1;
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
                if data_start + raw_length + 1 > patch.len() {
                    break;
                }
                let abs_top = next_patch_post_top(&mut prev_top, topdelta);
                let length = clip_patch_post_length(patch_height, abs_top, raw_length);

                if length > 0 {
                    let top_v = (origin_y + abs_top) as i64;
                    if let Some((dst_y0, dst_y1)) =
                        self.patch_y_span(top_v, length, scale_to_screen)
                    {
                        for dy in dst_y0..dst_y1 {
                            let src_row = if scale_to_screen {
                                sample_virtual(dy, self.height, VIRTUAL_HEIGHT) as i64 - top_v
                            } else {
                                dy as i64 - top_v
                            };
                            if src_row < 0 || src_row >= length as i64 {
                                continue;
                            }
                            let color = pal_u32[patch[data_start + src_row as usize] as usize];
                            let row_start = dy * fb_w;
                            self.pixels[row_start + dst_x0..row_start + dst_x1].fill(color);
                        }
                    }
                }
                pos = data_start + raw_length + 1;
            }
        }
    }

    /// Virtual `V_DrawPatch` (`v_video.c`): draws a patch at virtual `320x200`
    /// coordinates, nearest-neighbor scaled to the native framebuffer.
    pub fn draw_patch(&mut self, pal_u32: &[u32; 256], x: i32, y: i32, patch: &[u8]) {
        self.blit_patch(pal_u32, x, y, patch, false, true);
    }

    /// Virtual `V_DrawPatchFlipped` (`v_video.c:270-328`), horizontally mirrored
    /// and scaled to the native framebuffer.
    pub fn draw_patch_flipped(&mut self, pal_u32: &[u32; 256], x: i32, y: i32, patch: &[u8]) {
        self.blit_patch(pal_u32, x, y, patch, true, true);
    }

}

#[cfg(test)]
pub(crate) fn test_solid_patch(
    width: i32,
    height: i32,
    left_offset: i32,
    top_offset: i32,
    color: u8,
) -> Vec<u8> {
    assert!(width > 0 && (1..=255).contains(&height));
    let mut patch = vec![0u8; 8 + width as usize * 4];
    patch[0..2].copy_from_slice(&(width as i16).to_le_bytes());
    patch[2..4].copy_from_slice(&(height as i16).to_le_bytes());
    patch[4..6].copy_from_slice(&(left_offset as i16).to_le_bytes());
    patch[6..8].copy_from_slice(&(top_offset as i16).to_le_bytes());
    for col in 0..width as usize {
        let ofs = patch.len() as u32;
        patch[8 + col * 4..8 + col * 4 + 4].copy_from_slice(&ofs.to_le_bytes());
        patch.push(0); // topdelta
        patch.push(height as u8);
        patch.push(0); // pad
        patch.extend(std::iter::repeat(color).take(height as usize));
        patch.push(0); // pad
        patch.push(0xff);
    }
    patch
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_4x3_picks_largest_compatible_resolution() {
        assert_eq!(fit_4x3_framebuffer(1920, 1080), (1440, 1080));
        assert_eq!(fit_4x3_framebuffer(2560, 1440), (1920, 1440));
        assert_eq!(fit_4x3_framebuffer(1366, 768), (1024, 768));
        assert_eq!(fit_4x3_framebuffer(800, 600), (800, 600));
        assert_eq!(fit_4x3_framebuffer(100, 100), (VIRTUAL_WIDTH, VIRTUAL_HEIGHT));
    }

    #[test]
    fn virtual_span_partitions_destination_pixels() {
        for (dst, src) in [(320usize, 320usize), (640, 320), (1440, 320), (1024, 320)] {
            let mut covered = 0usize;
            for v in 0..src as i64 {
                let a = scaled_virtual_start(v, dst, src).max(0);
                let b = scaled_virtual_start(v + 1, dst, src).min(dst as i64);
                if b > a {
                    for x in a as usize..b as usize {
                        assert_eq!(sample_virtual(x, dst, src), v as usize);
                    }
                    covered += (b - a) as usize;
                }
            }
            assert_eq!(covered, dst);
        }
    }

    #[test]
    fn virtual_boundaries_are_monotonic_and_cover_native_edges() {
        for (w, h) in [
            (VIRTUAL_WIDTH, VIRTUAL_HEIGHT),
            (640, 400),
            (1024, 768),
            (1320, 990),
            (1440, 1080),
            (1920, 1440),
        ] {
            assert_eq!(virtual_to_native_boundary(0, w, VIRTUAL_WIDTH), 0);
            assert_eq!(virtual_to_native_boundary(VIRTUAL_WIDTH as i32, w, VIRTUAL_WIDTH), w);
            assert_eq!(virtual_to_native_boundary(0, h, VIRTUAL_HEIGHT), 0);
            assert_eq!(virtual_to_native_boundary(VIRTUAL_HEIGHT as i32, h, VIRTUAL_HEIGHT), h);
            let mut prev = 0;
            for v in 0..=VIRTUAL_WIDTH as i32 {
                let b = virtual_to_native_boundary(v, w, VIRTUAL_WIDTH);
                assert!(b >= prev && b <= w);
                prev = b;
            }
            assert_eq!(virtual_to_native_boundary(VIRTUAL_VIEW_HEIGHT as i32, h, VIRTUAL_HEIGHT), scaled_virtual_start(VIRTUAL_VIEW_HEIGHT as i64, h, VIRTUAL_HEIGHT) as usize);
        }
    }

    fn test_pal_u32() -> [u32; 256] {
        std::array::from_fn(|i| 0x0001_0000 | ((i as u32) << 8) | (255 - i as u32))
    }

    #[test]
    fn patch_scaling_matches_virtual_boundaries() {
        let pal_u32 = test_pal_u32();
        let fb_w = 1440;
        let fb_h = 1080;
        let mut fb = Framebuffer::new(fb_w, fb_h);
        let patch = test_solid_patch(3, 4, 0, 0, 9);
        fb.draw_patch(&pal_u32, 10, 20, &patch);
        let x0 = virtual_to_native_boundary(10, fb_w, VIRTUAL_WIDTH);
        let x1 = virtual_to_native_boundary(13, fb_w, VIRTUAL_WIDTH);
        let y0 = virtual_to_native_boundary(20, fb_h, VIRTUAL_HEIGHT);
        let y1 = virtual_to_native_boundary(24, fb_h, VIRTUAL_HEIGHT);
        for y in 0..fb_h {
            for x in 0..fb_w {
                let expected = if x >= x0 && x < x1 && y >= y0 && y < y1 {
                    pal_u32[9]
                } else {
                    0
                };
                assert_eq!(fb.pixels[y * fb_w + x], expected, "pixel ({x},{y})");
            }
        }
    }

    #[test]
    fn patch_posts_use_deepsea_cumulative_tops_and_clip_to_height() {
        // Tall 300px patch drawn with a negative virtual y so rows > 254 land
        // inside the 320x200 canvas. Second post has topdelta 50 <= 200, so
        // DeePsea cumulative semantics place it at absolute top 250.
        let mut patch = vec![0u8; 8 + 4];
        patch[0..2].copy_from_slice(&1i16.to_le_bytes());
        patch[2..4].copy_from_slice(&300i16.to_le_bytes());
        patch[8..12].copy_from_slice(&12u32.to_le_bytes());
        patch.push(200); // first post top
        patch.push(4); // length
        patch.push(0);
        patch.extend([3u8; 4]);
        patch.push(0);
        patch.push(50); // cumulative delta -> absolute top 250
        patch.push(50); // length clipped to declared height 300
        patch.push(0);
        patch.extend([5u8; 50]);
        patch.push(0);
        patch.push(0xff);

        let pal_u32 = test_pal_u32();
        let mut fb = Framebuffer::new(VIRTUAL_WIDTH, VIRTUAL_HEIGHT);
        fb.draw_patch(&pal_u32, 0, -100, &patch);
        for y in 0..VIRTUAL_HEIGHT {
            let expected = if (100..104).contains(&y) {
                pal_u32[3]
            } else if (150..200).contains(&y) {
                pal_u32[5]
            } else {
                0
            };
            assert_eq!(fb.pixels[y * VIRTUAL_WIDTH], expected, "row {y}");
        }
    }

    #[test]
    fn patch_posts_clip_to_declared_patch_height() {
        // Header declares 150px, but the post asks for 140..180. Only rows
        // inside the declared patch height may draw.
        let mut patch = vec![0u8; 12];
        patch[0..2].copy_from_slice(&1i16.to_le_bytes());
        patch[2..4].copy_from_slice(&150i16.to_le_bytes());
        patch[8..12].copy_from_slice(&12u32.to_le_bytes());
        patch.push(140);
        patch.push(40);
        patch.push(0);
        patch.extend([4u8; 40]);
        patch.push(0);
        patch.push(0xff);

        let pal_u32 = test_pal_u32();
        let mut fb = Framebuffer::new(VIRTUAL_WIDTH, VIRTUAL_HEIGHT);
        fb.draw_patch(&pal_u32, 0, 0, &patch);
        for y in 0..VIRTUAL_HEIGHT {
            let expected = if (140..150).contains(&y) {
                pal_u32[4]
            } else {
                0
            };
            assert_eq!(fb.pixels[y * VIRTUAL_WIDTH], expected, "row {y}");
        }
    }

    #[test]
    fn framebuffer_2d_helpers_resolve_palette_colors() {
        let pal_u32 = test_pal_u32();
        let mut fb = Framebuffer::new(VIRTUAL_WIDTH, VIRTUAL_HEIGHT);
        fb.clear(&pal_u32, 17);
        assert!(fb.pixels.iter().all(|&p| p == pal_u32[17]));

        let mut flat = [0u8; 4096];
        flat.fill(42);
        let mut flat_fb = Framebuffer::new(VIRTUAL_WIDTH, VIRTUAL_HEIGHT);
        flat_fb.fill_flat_64(&pal_u32, &flat);
        assert!(flat_fb.pixels.iter().all(|&p| p == pal_u32[42]));

        let patch = test_solid_patch(2, 2, 0, 0, 7);
        fb.clear_u32(0);
        fb.draw_patch(&pal_u32, 0, 0, &patch);
        assert!(fb.pixels[..VIRTUAL_WIDTH].iter().take(2).all(|&p| p == pal_u32[7]));
    }

    #[test]
    fn framebuffer_preserves_true_color_32bit_output() {
        let playpal = test_playpal(|i| {
            [
                ((i * 37 + 11) & 0xff) as u8,
                ((i * 91 + 23) & 0xff) as u8,
                ((i * 53 + 47) & 0xff) as u8,
            ]
        });
        let pal = Palette::from_playpal(&playpal);
        let mut colormap = vec![0u8; 34 * 256];
        for row in 0..34 {
            for c in 0..256 {
                colormap[row * 256 + c] = if row < 16 {
                    c as u8
                } else {
                    (c + 128) as u8
                };
            }
        }
        let tables = ColorTables::build(&pal, &colormap, 0);

        let mut unique = std::collections::HashSet::new();
        let mut true_color = None;
        for row in tables.smooth_rows.iter() {
            for &color in row.iter() {
                assert_eq!(
                    color & 0xFF00_0000,
                    0,
                    "framebuffer pixel contract must remain 0x00RRGGBB"
                );
                unique.insert(color);
                if !tables.pal_u32.contains(&color) {
                    true_color.get_or_insert(color);
                }
            }
        }
        let true_color =
            true_color.expect("smooth lighting must produce colors outside the 256-entry palette");
        assert!(
            unique.len() > 256,
            "smooth LUT must produce more than 256 distinct colors, got {}",
            unique.len()
        );

        let mut fb = Framebuffer::new(4, 4);
        fb.set_pixel(1, 2, true_color);
        assert_eq!(fb.pixels[2 * 4 + 1], true_color);
        assert_eq!(fb.pixels.iter().filter(|&&p| p == true_color).count(), 1);
        assert_eq!(true_color >> 24, 0);
        assert_ne!(true_color & 0x00FF_FFFF, 0);

        // The palette-0 present path passes `fb.pixels` directly without an
        // indexed 8-bit remap; apply_flash(0, ...) intentionally does nothing.
        let mut out = vec![0u32; fb.pixels.len()];
        assert!(!tables.apply_flash(0, &fb.pixels, &mut out));
        assert_eq!(fb.pixels[2 * 4 + 1], true_color);
        assert_eq!(out[2 * 4 + 1], 0);
    }

    fn test_playpal(base: impl Fn(usize) -> [u8; 3]) -> Vec<u8> {
        let mut data = vec![0u8; NUM_PALETTES * 768];
        for p in 0..NUM_PALETTES {
            for i in 0..256 {
                let [r, g, b] = base(i);
                let ofs = p * 768 + i * 3;
                data[ofs] = r;
                data[ofs + 1] = g;
                data[ofs + 2] = b;
            }
        }
        data
    }

    #[test]
    fn color_tables_exact_rows_fuzz_and_invuln_follow_colormap() {
        let playpal = test_playpal(|i| [i as u8, 255 - i as u8, (i * 3 % 256) as u8]);
        let mut colormap = vec![0u8; 34 * 256];
        for row in 0..34 {
            for c in 0..256 {
                colormap[row * 256 + c] = ((c * 7 + row * 13) % 256) as u8;
            }
        }
        let pal = Palette::from_playpal(&playpal);
        let tables = ColorTables::build(&pal, &colormap, 0);
        assert_eq!(tables.pal_u32, pal.palettes[0][0]);
        for row in 0..32 {
            for c in 0..256 {
                let expected = pal.palettes[0][0][colormap[row * 256 + c] as usize];
                assert_eq!(tables.source_rows[row][c], expected, "row {row} col {c}");
            }
        }
        assert_eq!(tables.fuzz_row, tables.source_rows[6]);
        for c in 0..256 {
            let expected = pal.palettes[0][0][colormap[32 * 256 + c] as usize];
            assert_eq!(tables.invuln_row[c], expected, "invuln col {c}");
        }
        // Smooth endpoints reproduce the exact first/last source rows.
        assert_eq!(tables.smooth_rows[0], tables.source_rows[0]);
        assert_eq!(tables.smooth_rows[255], tables.source_rows[31]);
        assert_eq!(tables.smooth_row(0), &tables.source_rows[0]);
        assert_eq!(tables.pal_color(42), tables.pal_u32[42]);

        // Selector preserves special rows and exact fixed rows.
        assert_eq!(tables.row(ShadeRow::Fixed(6)), &tables.source_rows[6]);
        assert_eq!(tables.row(ShadeRow::Invulnerable), &tables.invuln_row);
        assert_eq!(tables.row(ShadeRow::Smooth(0)), &tables.smooth_rows[0]);
        assert_eq!(ShadeRow::exact_row(32), ShadeRow::Invulnerable);
        assert_eq!(ShadeRow::exact_row(1), ShadeRow::Fixed(1));

        // Reverse palette lookup is deterministic (lowest index on duplicate
        // RGB) and safe for colors outside `pal_u32`.
        let color = tables.pal_u32[17];
        let idx = tables
            .pal_u32
            .iter()
            .position(|&c| c == color)
            .unwrap();
        assert_eq!(tables.fuzz_shade(color), tables.fuzz_row[idx]);
        assert_eq!(tables.fuzz_shade(0xFFDEADFF), 0xFFDEADFF);
    }

    #[test]
    fn color_tables_smooth_rows_interpolate_rgb_with_rounding() {
        let playpal = test_playpal(|i| [i as u8, 255 - i as u8, (i * 3 % 256) as u8]);
        let mut colormap = vec![0u8; 34 * 256];
        for row in 0..32 {
            for c in 0..256 {
                // Linear in row (0..=255) for every source palette column.
                colormap[row * 256 + c] = (row * 8 + (c % 8)) as u8;
            }
        }
        let pal = Palette::from_playpal(&playpal);
        let tables = ColorTables::build(&pal, &colormap, 0);
        for lvl in 0..=255usize {
            let t = lvl as f64 * 31.0 / 255.0;
            let r0 = t.floor() as usize;
            let r1 = (r0 + 1).min(31);
            let f = t - r0 as f64;
            let w = ((f * 256.0).round() as u32).min(256);
            for c in [0usize, 1, 7, 42, 255] {
                let a = tables.source_rows[r0][c];
                let b = tables.source_rows[r1][c];
                let expect_ch = |shift: u32| {
                    let ac = (a >> shift) & 0xFF;
                    let bc = (b >> shift) & 0xFF;
                    (((ac * (256 - w) + bc * w + 128) >> 8) & 0xFF) << shift
                };
                let expected = expect_ch(16) | expect_ch(8) | expect_ch(0);
                assert_eq!(tables.smooth_rows[lvl][c], expected, "lvl {lvl} col {c}");
            }
        }
        // A specific non-trivial rounding case: level 1 is near source row 0,
        // and source rows 0/1 differ, so the interpolated value must have
        // moved partway by a rounded fixed-point weight.
        let t1: f64 = 31.0 / 255.0;
        let w1 = ((t1 - t1.floor()) * 256.0).round() as u32;
        assert!(w1 > 0 && w1 < 128);
    }

    #[test]
    fn fuzz_shade_covers_smooth_colors_and_nearest_fallback() {
        let playpal = test_playpal(|i| [i as u8, 255 - i as u8, (i * 3 % 256) as u8]);
        let pal = Palette::from_playpal(&playpal);
        let mut colormap = vec![0u8; 34 * 256];
        for row in 0..34 {
            for c in 0..256 {
                colormap[row * 256 + c] = ((c + row * 11) % 256) as u8;
            }
        }
        let tables = ColorTables::build(&pal, &colormap, 0);

        let nearest_index = |color: u32| {
            let mut best = 0usize;
            let mut best_dist = u32::MAX;
            for (idx, &candidate) in tables.pal_u32.iter().enumerate() {
                let dr = ((color >> 16) & 0xFF) as i32 - ((candidate >> 16) & 0xFF) as i32;
                let dg = ((color >> 8) & 0xFF) as i32 - ((candidate >> 8) & 0xFF) as i32;
                let db = (color & 0xFF) as i32 - (candidate & 0xFF) as i32;
                let dist = (dr * dr + dg * dg + db * db) as u32;
                if dist < best_dist {
                    best_dist = dist;
                    best = idx;
                }
            }
            best
        };

        let mut checked = false;
        for lvl in [1usize, 64, 128, 200, 254] {
            for c in 0..256 {
                let color = tables.smooth_rows[lvl][c];
                if tables.pal_u32.contains(&color) {
                    continue;
                }
                // Smooth pixels represent already-lightened scene colors;
                // fuzz snaps them to the nearest palette color, not the
                // original unlit texture index c.
                assert_eq!(
                    tables.fuzz_shade(color),
                    tables.fuzz_row[nearest_index(color)],
                    "lvl {lvl} col {c}"
                );
                checked = true;
                break;
            }
            if checked {
                break;
            }
        }
        assert!(checked, "expected at least one non-base smooth color");

        // Unknown 24-bit colors snap to a deterministic nearest-palette fuzz
        // output; colors with nonzero high bits pass through unchanged.
        let fallback = tables.fuzz_shade(0x00AB_CDEF);
        assert!(tables.fuzz_row.contains(&fallback));
        assert_eq!(tables.fuzz_shade(0xFFDEADFF), 0xFFDEADFF);
    }

    #[test]
    fn flash_tints_cover_pain_bonus_radiation_and_identity() {
        let mut pal = Palette::from_playpal(&vec![0u8; NUM_PALETTES * 768]);
        let mut base = [0u32; 256];
        for i in 0..256usize {
            let r = i as u32;
            let g = 255 - i as u32;
            let b = (i * 7 % 256) as u32;
            base[i] = (r << 16) | (g << 8) | b;
        }
        pal.palettes[0][0] = base;
        // Synthetic affine flash palettes: red pain, gold bonus, green rad.
        let mut pain = [0u32; 256];
        let mut bonus = [0u32; 256];
        let mut rad = [0u32; 256];
        for i in 0..256usize {
            let r = (base[i] >> 16) & 0xFF;
            let g = (base[i] >> 8) & 0xFF;
            let b = base[i] & 0xFF;
            pain[i] = (r << 16) | ((g / 2) << 8) | (b / 4);
            bonus[i] = (r << 16) | (((g * 3) / 4) << 8) | (b / 2);
            rad[i] = ((r / 4) << 16) | (g << 8) | (b / 4);
        }
        pal.palettes[0][1] = pain;
        pal.palettes[0][9] = bonus;
        pal.palettes[0][13] = rad;
        pal.palettes[0][5] = base;
        let tables = ColorTables::build(&pal, &[], 0);

        let pixel = 0x00C8_6432; // (200, 100, 50)
        let mut out = [0u32; 1];
        assert!(tables.apply_flash(1, &[pixel], &mut out));
        let (r, g, b) = ((out[0] >> 16) & 0xFF, (out[0] >> 8) & 0xFF, out[0] & 0xFF);
        assert!(r.abs_diff(200) <= 1 && g.abs_diff(50) <= 2 && b.abs_diff(13) <= 2);
        assert!(tables.apply_flash(9, &[pixel], &mut out));
        let (r, g, b) = ((out[0] >> 16) & 0xFF, (out[0] >> 8) & 0xFF, out[0] & 0xFF);
        assert!(r.abs_diff(200) <= 1 && g.abs_diff(75) <= 2 && b.abs_diff(25) <= 2);
        assert!(tables.apply_flash(13, &[pixel], &mut out));
        let (r, g, b) = ((out[0] >> 16) & 0xFF, (out[0] >> 8) & 0xFF, out[0] & 0xFF);
        assert!(r.abs_diff(50) <= 2 && g.abs_diff(100) <= 1 && b.abs_diff(13) <= 2);
        // Identity flash and palette 0 skip the post-process.
        assert!(tables.flash_tints[5].is_identity());
        out[0] = 0x00123456;
        assert!(!tables.apply_flash(5, &[pixel], &mut out));
        assert_eq!(out[0], 0x00123456);
        assert!(!tables.apply_flash(0, &[pixel], &mut out));
        assert_eq!(out[0], 0x00123456);
    }

    #[test]
    fn flash_tint_isolates_channels_and_saturates_independently() {
        let saturate = FlashTint {
            gain: [1024, 512, 256],
            bias: [0, 0, 0],
            identity: false,
        };
        assert_eq!(saturate.apply(0x00FF_8040), 0x00FF_FF40);

        let darken = FlashTint {
            gain: [0, 0, 0],
            bias: [-512, -512, -512],
            identity: false,
        };
        assert_eq!(darken.apply(0x0010_2030), 0);

        // Scaling only red must not bleed into green or blue lanes.
        let red_only = FlashTint {
            gain: [512, 256, 256],
            bias: [0, 0, 0],
            identity: false,
        };
        assert_eq!(red_only.apply(0x0010_2030), 0x0020_2030);
    }

    #[test]
    fn color_tables_gamma_is_baked_into_palette_and_rows() {
        let mut playpal = vec![0u8; NUM_PALETTES * 768];
        playpal[0] = 10;
        playpal[1] = 80;
        playpal[2] = 200;
        let pal = Palette::from_playpal(&playpal);
        let colormap: Vec<u8> = (0..34 * 256).map(|i| (i % 256) as u8).collect();
        for g in 0..NUM_GAMMA_LEVELS {
            let tables = ColorTables::build(&pal, &colormap, g);
            let expected = (GAMMATABLE[g][10] as u32) << 16
                | (GAMMATABLE[g][80] as u32) << 8
                | GAMMATABLE[g][200] as u32;
            assert_eq!(tables.pal_u32[0], expected, "gamma {g}");
            assert_eq!(tables.source_rows[0][0], expected, "gamma {g} row 0");
            assert_eq!(tables.invuln_row[0], expected, "gamma {g} invuln");
        }
    }

    #[test]
    fn color_tables_malformed_or_short_colormap_falls_back_to_identity() {
        let playpal = test_playpal(|i| [i as u8, 255 - i as u8, (i * 3 % 256) as u8]);
        let pal = Palette::from_playpal(&playpal);

        // Missing/empty COLORMAP: every row behaves like the old shade() fallback.
        let empty = ColorTables::build(&pal, &[], 0);
        for c in 0..256 {
            assert_eq!(empty.source_rows[0][c], empty.pal_u32[c]);
            assert_eq!(empty.source_rows[31][c], empty.pal_u32[c]);
            assert_eq!(empty.fuzz_row[c], empty.pal_u32[c]);
            assert_eq!(empty.invuln_row[c], empty.pal_u32[c]);
            assert_eq!(empty.smooth_rows[0][c], empty.pal_u32[c]);
            assert_eq!(empty.smooth_rows[255][c], empty.pal_u32[c]);
        }

        // Only part of row 1 is present and row 32 is missing entirely.
        let mut short = vec![0u8; 256 + 5];
        for c in 0..256 {
            short[c] = ((c + 1) % 256) as u8;
        }
        for c in 0..5 {
            short[256 + c] = (c * 17) as u8;
        }
        let partial = ColorTables::build(&pal, &short, 0);
        for c in 0..256 {
            assert_eq!(
                partial.source_rows[0][c],
                partial.pal_u32[((c + 1) % 256) as usize]
            );
        }
        for c in 0..5 {
            assert_eq!(partial.source_rows[1][c], partial.pal_u32[(c * 17) as usize]);
        }
        for c in 5..256 {
            assert_eq!(partial.source_rows[1][c], partial.pal_u32[c]);
        }
        assert_eq!(partial.invuln_row, partial.pal_u32);
        assert_eq!(partial.fuzz_row, partial.pal_u32);
    }

    #[test]
    fn color_tables_sync_gamma_rebuilds_only_on_change() {
        let playpal = test_playpal(|i| [i as u8, 255 - i as u8, (i * 3 % 256) as u8]);
        let pal = Palette::from_playpal(&playpal);
        let colormap: Vec<u8> = (0..34 * 256).map(|i| (i % 256) as u8).collect();
        let mut tables = ColorTables::build(&pal, &colormap, 1);
        assert_eq!(tables.gamma, 1);
        assert!(!tables.sync_gamma(&pal, &colormap, 1));
        assert!(tables.sync_gamma(&pal, &colormap, 3));
        assert_eq!(tables.gamma, 3);
        assert_eq!(tables.pal_u32, pal.palettes[3][0]);
    }
}