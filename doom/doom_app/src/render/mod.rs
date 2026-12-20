pub mod am_map;
pub mod finale;
pub mod hud;
pub mod intermission;
pub mod menu;
pub mod statusbar;
pub mod textures;
pub mod viewport;
pub mod wipe;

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

/// 8-bit indexed software framebuffer at the runtime native 4:3 resolution.
pub struct Framebuffer {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

impl Framebuffer {
    pub fn new(width: usize, height: usize) -> Self {
        Self::with_size(width, height)
    }

    pub fn with_size(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            pixels: vec![0u8; width * height],
        }
    }

    pub fn clear(&mut self, color: u8) {
        self.pixels.fill(color);
    }

    #[inline]
    #[allow(dead_code)]
    pub fn set_pixel(&mut self, x: usize, y: usize, color: u8) {
        if x < self.width && y < self.height {
            self.pixels[y * self.width + x] = color;
        }
    }

    /// Convert 8-bit indexed framebuffer to 32-bit `0x00RRGGBB` using palette `0`.
    pub fn to_rgb_buffer(&self, pal: &Palette, out: &mut [u32]) {
        self.to_rgb_buffer_with_palette(pal, 0, out);
    }

    /// Convert 8-bit indexed framebuffer to 32-bit `0x00RRGGBB` using `PLAYPAL` index `pal_idx`.
    pub fn to_rgb_buffer_with_palette(&self, pal: &Palette, pal_idx: usize, out: &mut [u32]) {
        let table = &pal.palettes[pal.gamma.min(NUM_GAMMA_LEVELS - 1)][pal_idx.min(NUM_PALETTES - 1)];
        for (dst, &idx) in out.iter_mut().zip(self.pixels.iter()) {
            *dst = table[idx as usize];
        }
    }

    /// Fill the whole framebuffer with a 64x64 flat tiled in the virtual
    /// `320x200` coordinate space and scaled to the native framebuffer.
    pub fn fill_flat_64(&mut self, flat: &[u8; 4096]) {
        let w = self.width;
        let h = self.height;
        for dy in 0..h {
            let vy = sample_virtual(dy, h, VIRTUAL_HEIGHT) & 63;
            let src_row = &flat[(vy << 6)..(vy << 6) + 64];
            let dst_row = &mut self.pixels[dy * w..(dy + 1) * w];
            for dx in 0..w {
                let vx = sample_virtual(dx, w, VIRTUAL_WIDTH) & 63;
                dst_row[dx] = src_row[vx];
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
                            let color = patch[data_start + src_row as usize];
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
    pub fn draw_patch(&mut self, x: i32, y: i32, patch: &[u8]) {
        self.blit_patch(x, y, patch, false, true);
    }

    /// Virtual `V_DrawPatchFlipped` (`v_video.c:270-328`), horizontally mirrored
    /// and scaled to the native framebuffer.
    pub fn draw_patch_flipped(&mut self, x: i32, y: i32, patch: &[u8]) {
        self.blit_patch(x, y, patch, true, true);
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

    #[test]
    fn patch_scaling_matches_virtual_boundaries() {
        let fb_w = 1440;
        let fb_h = 1080;
        let mut fb = Framebuffer::new(fb_w, fb_h);
        let patch = test_solid_patch(3, 4, 0, 0, 9);
        fb.draw_patch(10, 20, &patch);
        let x0 = virtual_to_native_boundary(10, fb_w, VIRTUAL_WIDTH);
        let x1 = virtual_to_native_boundary(13, fb_w, VIRTUAL_WIDTH);
        let y0 = virtual_to_native_boundary(20, fb_h, VIRTUAL_HEIGHT);
        let y1 = virtual_to_native_boundary(24, fb_h, VIRTUAL_HEIGHT);
        for y in 0..fb_h {
            for x in 0..fb_w {
                let expected = if x >= x0 && x < x1 && y >= y0 && y < y1 { 9 } else { 0 };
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

        let mut fb = Framebuffer::new(VIRTUAL_WIDTH, VIRTUAL_HEIGHT);
        fb.draw_patch(0, -100, &patch);
        for y in 0..VIRTUAL_HEIGHT {
            let expected = if (100..104).contains(&y) {
                3
            } else if (150..200).contains(&y) {
                5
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

        let mut fb = Framebuffer::new(VIRTUAL_WIDTH, VIRTUAL_HEIGHT);
        fb.draw_patch(0, 0, &patch);
        for y in 0..VIRTUAL_HEIGHT {
            let expected = if (140..150).contains(&y) { 4 } else { 0 };
            assert_eq!(fb.pixels[y * VIRTUAL_WIDTH], expected, "row {y}");
        }
    }
}