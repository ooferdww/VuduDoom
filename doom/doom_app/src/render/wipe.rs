use crate::render::{Framebuffer, SCREEN_HEIGHT, SCREEN_WIDTH};

/// Vanilla Doom `rndtable[256]` (`doom_og/m_random.c`), used exclusively by
/// `M_Random()` for visual effects like the melt screen wipe.
/// Kept completely isolated from `doom_sim::rng::DoomRng` (`P_Random()` / `prndindex`)
/// so visual wipes can never affect gameplay/demo determinism.
const RNDTABLE: [u8; 256] = [
    0,   8, 109, 220, 222, 241, 149, 107,  75, 248, 254, 140,  16,  66,
    74,  21, 211,  47,  80, 242, 154,  27, 205, 128, 161,  89,  77,  36,
    95, 110,  85,  48, 212, 140, 211, 249,  22,  79, 200,  50,  28, 188,
    52, 140, 202, 120,  68, 145,  62,  70, 184, 190,  91, 197, 152, 224,
    149, 104,  25, 178, 252, 182, 202, 182, 141, 197,   4,  81, 181, 242,
    145,  42,  39, 227, 156, 198, 225, 193, 219,  93, 122, 175, 249,   0,
    175, 143,  70, 239,  46, 246, 163,  53, 163, 109, 168, 135,   2, 235,
    25,  92,  20, 145, 138,  77,  69, 166,  78, 176, 173, 212, 166, 113,
    94, 161,  41,  50, 239,  49, 111, 164,  70,  60,   2,  37, 171,  75,
    136, 156,  11,  56,  42, 146, 138, 229,  73, 146,  77,  61,  98, 196,
    135, 106,  63, 197, 195,  86,  96, 203, 113, 101, 170, 247, 181, 113,
    80, 250, 108,   7, 255, 237, 129, 226,  79, 107, 112, 166, 103, 241,
    24, 223, 239, 120, 198,  58,  60,  82, 128,   3, 184,  66, 143, 224,
    145, 224,  81, 206, 163,  45,  63,  90, 168, 114,  59,  33, 159,  95,
    28, 139, 123,  98, 125, 196,  15,  70, 194, 253,  54,  14, 109, 226,
    71,  17, 161,  93, 186,  87, 244, 138,  20,  52, 123, 251,  26,  36,
    17,  46,  52, 231, 232,  76,  31, 221,  84,  37, 216, 165, 212, 106,
    197, 242,  98,  43,  39, 175, 254, 145, 190,  84, 118, 222, 187, 136,
    120, 163, 236, 249,
];

const WIPE_COLS: usize = SCREEN_WIDTH / 2; // 160 two-pixel columns (`f_wipe.c`)

/// Vanilla Doom melt screen wipe (`doom_og/f_wipe.c`: `wipe_initMelt` / `wipe_doMelt`).
pub struct ScreenWipe {
    m_rnd_index: u8,
    start_pixels: Vec<u8>,
    end_pixels: Vec<u8>,
    y: [i32; WIPE_COLS],
}

impl ScreenWipe {
    pub fn new() -> Self {
        Self {
            m_rnd_index: 0,
            start_pixels: vec![0u8; SCREEN_WIDTH * SCREEN_HEIGHT],
            end_pixels: vec![0u8; SCREEN_WIDTH * SCREEN_HEIGHT],
            y: [0i32; WIPE_COLS],
        }
    }

    #[inline]
    fn m_random(&mut self) -> i32 {
        self.m_rnd_index = self.m_rnd_index.wrapping_add(1);
        RNDTABLE[self.m_rnd_index as usize] as i32
    }

    /// Initialize a melt wipe from `start` to `end` (`f_wipe.c`: `wipe_initMelt`).
    pub fn init_melt(&mut self, start: &[u8], end: &[u8]) {
        let len = (SCREEN_WIDTH * SCREEN_HEIGHT).min(start.len()).min(end.len());
        self.start_pixels[..len].copy_from_slice(&start[..len]);
        self.end_pixels[..len].copy_from_slice(&end[..len]);

        // Initial column delays (negative = waiting before scrolling down).
        // Vanilla allocates `width` entries and initializes `0..width`, then
        // `wipe_doMelt` uses `0..width/2`. We advance `m_random()` for all
        // `SCREEN_WIDTH` entries to match `M_Random()` consumption 1:1.
        let mut prev = -(self.m_random() % 16);
        self.y[0] = prev;
        for i in 1..SCREEN_WIDTH {
            let r = (self.m_random() % 3) - 1;
            let mut v = prev + r;
            if v > 0 {
                v = 0;
            } else if v == -16 {
                v = -15;
            }
            if i < WIPE_COLS {
                self.y[i] = v;
            }
            prev = v;
        }
    }

    /// Advance the melt wipe by 1 tic (35Hz) and composite into `fb` (`f_wipe.c`: `wipe_doMelt`).
    /// Returns `true` when all columns have finished melting.
    pub fn step_melt(&mut self, fb: &mut Framebuffer) -> bool {
        let mut done = true;
        let height = SCREEN_HEIGHT as i32;

        for i in 0..WIPE_COLS {
            if self.y[i] < 0 {
                self.y[i] += 1;
                done = false;
            } else if self.y[i] < height {
                let mut dy = if self.y[i] < 16 { self.y[i] + 1 } else { 8 };
                if self.y[i] + dy >= height {
                    dy = height - self.y[i];
                }
                self.y[i] += dy;
                done = false;
            }

            // Composite this 2-pixel column into `fb`.
            let split = self.y[i].clamp(0, height) as usize;
            let x0 = i * 2;
            let x1 = x0 + 1;

            // Top part: revealed `end_pixels` [0..split]
            for row in 0..split {
                let idx = row * SCREEN_WIDTH + x0;
                fb.pixels[idx] = self.end_pixels[idx];
                fb.pixels[idx + 1] = self.end_pixels[idx + 1];
            }
            // Bottom part: `start_pixels` shifted down by `split`
            for row in split..SCREEN_HEIGHT {
                let src_row = row - split;
                let dst_idx = row * SCREEN_WIDTH + x0;
                let src_idx = src_row * SCREEN_WIDTH + x0;
                fb.pixels[dst_idx] = self.start_pixels[src_idx];
                fb.pixels[dst_idx + 1] = self.start_pixels[src_idx + 1];
                let _ = x1;
            }
        }

        done
    }
}
