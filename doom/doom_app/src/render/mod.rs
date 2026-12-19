pub mod am_map;
pub mod finale;
pub mod hud;
pub mod intermission;
pub mod menu;
pub mod statusbar;
pub mod textures;
pub mod viewport;
pub mod wipe;

pub const SCREEN_WIDTH: usize = 320;
pub const SCREEN_HEIGHT: usize = 200;
pub const SBAR_HEIGHT: usize = 32;
pub const VIEW_HEIGHT: usize = SCREEN_HEIGHT - SBAR_HEIGHT; // 168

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

/// 8-bit indexed software framebuffer (matching Vanilla `screens[0]`, default 320x200).
pub struct Framebuffer {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

impl Framebuffer {
    pub fn new() -> Self {
        Self::with_size(SCREEN_WIDTH, SCREEN_HEIGHT)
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

    /// Vanilla `V_DrawPatch` (`v_video.c`), with full bounds checking on both patch data and screen.
    pub fn draw_patch(&mut self, x: i32, y: i32, patch: &[u8]) {
        if patch.len() < 8 {
            return;
        }
        let width = i16::from_le_bytes([patch[0], patch[1]]) as i32;
        let _height = i16::from_le_bytes([patch[2], patch[3]]) as i32;
        let left_offset = i16::from_le_bytes([patch[4], patch[5]]) as i32;
        let top_offset = i16::from_le_bytes([patch[6], patch[7]]) as i32;

        if width <= 0 {
            return;
        }

        let origin_x = x - left_offset;
        let origin_y = y - top_offset;

        for col in 0..width {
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

            let sx = origin_x + col;
            if sx < 0 || sx >= self.width as i32 {
                continue;
            }

            // Walk column posts until 0xFF terminator (with DeePsea tall-patch support)
            let mut abs_top: i32 = -1;
            while pos < patch.len() {
                let topdelta = patch[pos];
                if topdelta == 0xff {
                    break;
                }
                if (topdelta as i32) <= abs_top {
                    abs_top += topdelta as i32;
                } else {
                    abs_top = topdelta as i32;
                }
                if pos + 3 >= patch.len() {
                    break;
                }
                let length = patch[pos + 1] as usize;
                let data_start = pos + 3;
                if data_start + length + 1 > patch.len() {
                    break;
                }

                for i in 0..length {
                    let sy = origin_y + abs_top + (i as i32);
                    if sy >= 0 && sy < self.height as i32 {
                        let color = patch[data_start + i];
                        self.pixels[(sy as usize) * self.width + (sx as usize)] = color;
                    }
                }
                pos = data_start + length + 1;
            }
        }
    }

    /// Vanilla `V_DrawPatchFlipped` (`v_video.c:270-328`), horizontally mirrored.
    pub fn draw_patch_flipped(&mut self, x: i32, y: i32, patch: &[u8]) {
        if patch.len() < 8 {
            return;
        }
        let width = i16::from_le_bytes([patch[0], patch[1]]) as i32;
        let _height = i16::from_le_bytes([patch[2], patch[3]]) as i32;
        let left_offset = i16::from_le_bytes([patch[4], patch[5]]) as i32;
        let top_offset = i16::from_le_bytes([patch[6], patch[7]]) as i32;

        if width <= 0 {
            return;
        }

        let origin_x = x - left_offset;
        let origin_y = y - top_offset;

        for col in 0..width {
            let src_col = (width - 1 - col) as usize;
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

            let sx = origin_x + col;
            if sx < 0 || sx >= self.width as i32 {
                continue;
            }

            let mut abs_top: i32 = -1;
            while pos < patch.len() {
                let topdelta = patch[pos];
                if topdelta == 0xff {
                    break;
                }
                if (topdelta as i32) <= abs_top {
                    abs_top += topdelta as i32;
                } else {
                    abs_top = topdelta as i32;
                }
                if pos + 3 >= patch.len() {
                    break;
                }
                let length = patch[pos + 1] as usize;
                let data_start = pos + 3;
                if data_start + length + 1 > patch.len() {
                    break;
                }

                for i in 0..length {
                    let sy = origin_y + abs_top + (i as i32);
                    if sy >= 0 && sy < self.height as i32 {
                        let color = patch[data_start + i];
                        self.pixels[(sy as usize) * self.width + (sx as usize)] = color;
                    }
                }
                pos = data_start + length + 1;
            }
        }
    }
}