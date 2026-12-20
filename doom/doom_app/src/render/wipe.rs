use crate::render::{Framebuffer, VIRTUAL_WIDTH};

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

/// Vanilla's 160 two-pixel virtual columns; scaled to native column spans at melt time.
const WIPE_COLS: usize = VIRTUAL_WIDTH / 2;

/// Vanilla Doom melt screen wipe (`doom_og/f_wipe.c`: `wipe_initMelt` / `wipe_doMelt`),
/// scaled to the runtime native framebuffer.
pub struct ScreenWipe {
    m_rnd_index: u8,
    width: usize,
    height: usize,
    start_pixels: Vec<u32>,
    end_pixels: Vec<u32>,
    y: Vec<i32>,
}

impl ScreenWipe {
    pub fn new() -> Self {
        Self {
            m_rnd_index: 0,
            width: 0,
            height: 0,
            start_pixels: Vec::new(),
            end_pixels: Vec::new(),
            y: vec![0i32; WIPE_COLS],
        }
    }

    #[inline]
    fn m_random(&mut self) -> i32 {
        self.m_rnd_index = self.m_rnd_index.wrapping_add(1);
        RNDTABLE[self.m_rnd_index as usize] as i32
    }

    /// Initialize a melt wipe from `start` to `end` (`f_wipe.c`: `wipe_initMelt`).
    pub fn init_melt(&mut self, width: usize, height: usize, start: &[u32], end: &[u32]) {
        self.width = width;
        self.height = height;
        let total = width * height;
        self.start_pixels.resize(total, 0);
        self.end_pixels.resize(total, 0);
        let len = total.min(start.len()).min(end.len());
        self.start_pixels[..len].copy_from_slice(&start[..len]);
        self.end_pixels[..len].copy_from_slice(&end[..len]);

        // Initial column delays (negative = waiting before scrolling down).
        // Vanilla allocates `width` entries and initializes `0..width`, then
        // `wipe_doMelt` uses `0..width/2`. We advance `m_random()` for all 320
        // virtual entries to match `M_Random()` consumption 1:1.
        self.y.fill(0);
        let mut prev = -(self.m_random() % 16);
        self.y[0] = prev;
        for i in 1..VIRTUAL_WIDTH {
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
        if self.width != fb.width || self.height != fb.height || self.width == 0 {
            return true;
        }
        let mut done = true;
        let height = self.height as i32;
        let height_usize = self.height;
        // Vanilla 8px/tick at 200 rows; DSDA-style scaling to keep melt duration.
        let max_step = (self.height as i32 / 25).max(1);

        for i in 0..WIPE_COLS {
            if self.y[i] < 0 {
                self.y[i] += 1;
                done = false;
            } else if self.y[i] < height {
                let mut dy = if self.y[i] < 16 {
                    self.y[i] + 1
                } else {
                    max_step
                };
                if self.y[i] + dy >= height {
                    dy = height - self.y[i];
                }
                self.y[i] += dy;
                done = false;
            }

            // Composite this column's scaled native span into `fb`.
            let split = self.y[i].clamp(0, height) as usize;
            let x0 = i * self.width / WIPE_COLS;
            let x1 = (i + 1) * self.width / WIPE_COLS;
            if x1 <= x0 {
                continue;
            }
            let span = x1 - x0;

            // Top part: revealed `end_pixels` [0..split]
            for row in 0..split {
                let idx = row * self.width + x0;
                fb.pixels[idx..idx + span].copy_from_slice(&self.end_pixels[idx..idx + span]);
            }
            // Bottom part: `start_pixels` shifted down by `split`
            for row in split..height_usize {
                let src_row = row - split;
                let dst_idx = row * self.width + x0;
                let src_idx = src_row * self.width + x0;
                fb.pixels[dst_idx..dst_idx + span]
                    .copy_from_slice(&self.start_pixels[src_idx..src_idx + span]);
            }
        }

        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_to_completion(wipe: &mut ScreenWipe, fb: &mut Framebuffer) -> usize {
        let mut steps = 0usize;
        while !wipe.step_melt(fb) {
            steps += 1;
            assert!(steps < 1000, "melt wipe did not finish");
        }
        steps + 1
    }

    #[test]
    fn native_column_spans_cover_every_width_without_gaps() {
        for width in [320usize, 321, 640, 1024, 1440] {
            let mut covered = vec![0u32; width];
            for i in 0..WIPE_COLS {
                let x0 = i * width / WIPE_COLS;
                let x1 = (i + 1) * width / WIPE_COLS;
                if x1 > x0 {
                    for c in covered.iter_mut().take(x1).skip(x0) {
                        *c += 1;
                    }
                }
            }
            assert!(covered.iter().all(|&c| c == 1), "width {width}");
        }
    }

    #[test]
    fn melt_covers_right_edge_and_completes_to_end_image() {
        for (w, h) in [(320usize, 200usize), (640, 400), (1024, 768), (1440, 1080)] {
            let start = vec![1u32; w * h];
            let end = vec![2u32; w * h];
            let mut fb = Framebuffer::new(w, h);
            fb.clear_u32(0);
            let mut wipe = ScreenWipe::new();
            wipe.init_melt(w, h, &start, &end);
            let steps = run_to_completion(&mut wipe, &mut fb);
            assert!(steps > 1);
            assert!(fb.pixels.iter().all(|&p| p == 2), "end image at {w}x{h}");
            // Rightmost native column is part of the last wipe span.
            assert_eq!(fb.pixels[h / 2 * w + (w - 1)], 2);
        }
    }

    #[test]
    fn melt_column_delays_do_not_depend_on_native_resolution() {
        let start = vec![0u32; 320 * 200];
        let end = vec![0u32; 320 * 200];

        // Initial delays use the same fixed M_Random stream and 160 virtual
        // columns regardless of runtime framebuffer dimensions.
        let start2 = vec![0u32; 640 * 400];
        let end2 = vec![0u32; 640 * 400];
        let mut w1 = ScreenWipe::new();
        let mut w2 = ScreenWipe::new();
        w1.init_melt(320, 200, &start, &end);
        w2.init_melt(640, 400, &start2, &end2);
        assert_eq!(w1.y, w2.y);
        assert_eq!(w1.y.len(), WIPE_COLS);
        assert!(w1.y.iter().any(|&v| v != 0));
    }

    #[test]
    fn step_melt_ignores_mismatched_framebuffer() {
        let start = vec![1u32; 320 * 200];
        let end = vec![2u32; 320 * 200];
        let mut wipe = ScreenWipe::new();
        wipe.init_melt(320, 200, &start, &end);
        let mut wrong = Framebuffer::new(640, 400);
        wrong.clear_u32(7);
        assert!(wipe.step_melt(&mut wrong));
        assert!(wrong.pixels.iter().all(|&p| p == 7));
    }
}
