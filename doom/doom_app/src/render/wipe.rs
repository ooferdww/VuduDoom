use crate::render::{simd, Framebuffer, VIRTUAL_WIDTH};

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
    /// Previous 35 Hz melt state; presentation interpolates `prev_y -> y`
    /// across the current melt interval for smooth sub-tic wipe motion while
    /// preserving Vanilla's discrete state/RNG cadence.
    prev_y: Vec<i32>,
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
            prev_y: vec![0i32; WIPE_COLS],
        }
    }

    #[inline]
    fn m_random(&mut self) -> i32 {
        self.m_rnd_index = self.m_rnd_index.wrapping_add(1);
        RNDTABLE[self.m_rnd_index as usize] as i32
    }

    /// Initialize a melt wipe from `start` to `end` (`f_wipe.c`: `wipe_initMelt`).
    /// Snapshots are always full-target dimensions; mismatched/short slices are
    /// zero-filled so a previous wipe can never leak stale pixels into this one.
    pub fn init_melt(&mut self, width: usize, height: usize, start: &[u32], end: &[u32]) {
        let Some(total) = width.checked_mul(height) else {
            self.width = 0;
            self.height = 0;
            self.start_pixels.clear();
            self.end_pixels.clear();
            self.y.fill(0);
            self.prev_y.fill(0);
            return;
        };
        self.width = width;
        self.height = height;
        self.start_pixels.resize(total, 0);
        self.end_pixels.resize(total, 0);
        self.start_pixels.fill(0);
        self.end_pixels.fill(0);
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
        self.prev_y.copy_from_slice(&self.y);
    }

    /// Advance the melt state by one 35 Hz step (`f_wipe.c`: `wipe_doMelt`)
    /// without drawing. Returns `true` when all columns have finished melting.
    pub fn advance_tick(&mut self) -> bool {
        if self.width == 0 || self.height == 0 {
            return true;
        }
        self.prev_y.copy_from_slice(&self.y);
        let mut done = true;
        let height = self.height as i32;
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
        }
        done
    }

    /// Composite the melt at fractional progress `frac` between `prev_y`
    /// (state at the start of the current 1/35 s interval) and `y` (the next
    /// state). `0.0` draws `prev_y`, `1.0` draws `y`; intermediate values
    /// interpolate each column's split row for smooth uncapped wipe motion
    /// without changing the melt state machine, duration, or `M_Random` use.
    pub fn composite_melt(&self, fb: &mut Framebuffer, frac: f64) {
        if self.width != fb.width || self.height != fb.height || self.width == 0 {
            return;
        }
        let frac = if frac.is_finite() {
            frac.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let height = self.height as i32;
        let height_usize = self.height;
        let width = self.width;

        // Coalesce consecutive columns with equal split rows upfront so early
        // and late melt frames copy wide contiguous spans per row.
        let mut runs = [(0usize, 0usize, 0usize); WIPE_COLS];
        let mut run_count = 0usize;
        for i in 0..WIPE_COLS {
            let x0 = i * width / WIPE_COLS;
            let x1 = (i + 1) * width / WIPE_COLS;
            if x1 <= x0 {
                continue;
            }
            let from = self.prev_y[i];
            let to = self.y[i];
            let split = if frac <= 0.0 {
                from
            } else if frac >= 1.0 {
                to
            } else {
                (from as f64 + (to - from) as f64 * frac).round() as i32
            }
            .clamp(0, height) as usize;
            if run_count > 0 && runs[run_count - 1].2 == split && runs[run_count - 1].1 == x0 {
                runs[run_count - 1].1 = x1;
            } else {
                runs[run_count] = (x0, x1, split);
                run_count += 1;
            }
        }

        // Row-major composition streams framebuffer rows in order instead of
        // walking the full target one virtual column at a time. Adjacent runs
        // that all sample `end_pixels` on the current row (`row < split`) are
        // also merged into one slice copy.
        let pixels = &mut fb.pixels;
        let copy_pixels = simd::dispatch().copy_pixels;
        let active_runs = &runs[..run_count];
        for row in 0..height_usize {
            let dst_row_base = row * width;
            let mut r = 0usize;
            while r < active_runs.len() {
                let (x0, mut x1, split) = active_runs[r];
                r += 1;
                if row < split {
                    while r < active_runs.len()
                        && row < active_runs[r].2
                        && active_runs[r].0 == x1
                    {
                        x1 = active_runs[r].1;
                        r += 1;
                    }
                    let dst_idx = dst_row_base + x0;
                    let span = x1 - x0;
                    // SAFETY: non-overlapping source/destination spans of
                    // identical length.
                    unsafe {
                        copy_pixels(
                            &mut pixels[dst_idx..dst_idx + span],
                            &self.end_pixels[dst_idx..dst_idx + span],
                        );
                    }
                } else {
                    let dst_idx = dst_row_base + x0;
                    let src_idx = (row - split) * width + x0;
                    let span = x1 - x0;
                    // SAFETY: non-overlapping source/destination spans of
                    // identical length.
                    unsafe {
                        copy_pixels(
                            &mut pixels[dst_idx..dst_idx + span],
                            &self.start_pixels[src_idx..src_idx + span],
                        );
                    }
                }
            }
        }
    }

    /// Advance the melt wipe by 1 tic (35Hz) and composite into `fb` (`f_wipe.c`: `wipe_doMelt`).
    /// Returns `true` when all columns have finished melting.
    #[cfg(test)]
    pub fn step_melt(&mut self, fb: &mut Framebuffer) -> bool {
        if self.width != fb.width || self.height != fb.height || self.width == 0 {
            return true;
        }
        let done = self.advance_tick();
        self.composite_melt(fb, 1.0);
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::FrameLayout;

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
        for width in [320usize, 321, 640, 1024, 1440, 1920, 2560, 3440, 3840] {
            let mut covered = vec![0u32; width];
            for i in 0..WIPE_COLS {
                let x0 = i * width / WIPE_COLS;
                let x1 = (i + 1) * width / WIPE_COLS;
                if i == 0 {
                    assert_eq!(x0, 0, "first span at width {width}");
                }
                if i + 1 == WIPE_COLS {
                    assert_eq!(x1, width, "last span at width {width}");
                }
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
    fn full_target_melt_completes_at_widescreen_and_4k_sizes() {
        for (w, h) in [(1920usize, 1080usize), (2560, 1080), (3440, 1440), (3840, 2160)] {
            let start = vec![1u32; w * h];
            let end = vec![2u32; w * h];
            let mut fb = Framebuffer::new(w, h);
            fb.clear_u32(0);
            let mut wipe = ScreenWipe::new();
            wipe.init_melt(w, h, &start, &end);
            let steps = run_to_completion(&mut wipe, &mut fb);
            assert!(steps > 1);
            assert!(fb.pixels.iter().all(|&p| p == 2), "end image at {w}x{h}");
            assert_eq!(fb.pixels[0], 2, "left edge at {w}x{h}");
            assert_eq!(fb.pixels[(h - 1) * w + (w - 1)], 2, "right/bottom edge at {w}x{h}");
        }
    }

    #[test]
    fn melt_between_gameplay_and_4x3_screen_covers_bars_and_content() {
        for (w, h) in [(1920usize, 1080usize), (1280, 1024)] {
            let layout = FrameLayout::new(w, h);
            let mut gameplay = Framebuffer::new(w, h);
            gameplay.clear_u32(0x0011_1111);
            let mut screen = Framebuffer::new(w, h);
            screen.clear_u32(0);
            for y in layout.content.y..layout.content.bottom() {
                let row = y * w;
                screen.pixels[row + layout.content.x..row + layout.content.right()]
                    .fill(0x0022_2222);
            }

            // Widescreen gameplay -> 4:3 screen: side/letterbox bars resolve
            // from gameplay to black in the same full-target melt.
            let mut wipe = ScreenWipe::new();
            wipe.init_melt(w, h, &gameplay.pixels, &screen.pixels);
            let mut out = Framebuffer::new(w, h);
            out.clear_u32(0);
            let content_x = layout.content.x + layout.content.width / 2;
            let content_y = layout.content.y + layout.content.height / 2;
            let mut saw_bar_split = false;
            let mut saw_content_split = false;
            let mut steps = 0usize;
            loop {
                let done = wipe.step_melt(&mut out);
                if !done {
                    // (0,0) and (0,h-1) are outside content for both 16:9 and
                    // 5:4 targets, so they exercise pillarbox/letterbox bars.
                    if out.pixels[0] == 0 && out.pixels[(h - 1) * w] == 0x0011_1111 {
                        saw_bar_split = true;
                    }
                    if out.pixels[content_y * w + content_x] == 0x0022_2222
                        && out.pixels[(h - 1) * w + content_x] == 0x0011_1111
                    {
                        saw_content_split = true;
                    }
                    steps += 1;
                    assert!(steps < 1000, "melt did not finish at {w}x{h}");
                }
                if done {
                    break;
                }
            }
            assert!(saw_bar_split, "bars must participate at {w}x{h}");
            assert!(saw_content_split, "content must participate at {w}x{h}");
            assert_eq!(out.pixels, screen.pixels, "end screen snapshot at {w}x{h}");

            // 4:3 screen -> widescreen gameplay: bars melt from black into the
            // incoming full-width gameplay image.
            wipe.init_melt(w, h, &screen.pixels, &gameplay.pixels);
            out.clear_u32(0);
            let mut saw_bar_reveal = false;
            let mut steps = 0usize;
            loop {
                let done = wipe.step_melt(&mut out);
                if !done {
                    if out.pixels[0] == 0x0011_1111 && out.pixels[(h - 1) * w] == 0 {
                        saw_bar_reveal = true;
                    }
                    steps += 1;
                    assert!(steps < 1000, "reverse melt did not finish at {w}x{h}");
                }
                if done {
                    break;
                }
            }
            assert!(saw_bar_reveal, "bars must melt into gameplay at {w}x{h}");
            assert_eq!(out.pixels, gameplay.pixels);
        }
    }

    #[test]
    fn melt_column_delays_do_not_depend_on_native_resolution() {
        // Initial delays use the same fixed M_Random stream and 160 virtual
        // columns regardless of runtime framebuffer dimensions.
        let mut reference: Option<Vec<i32>> = None;
        for (w, h) in [
            (320usize, 200usize),
            (640, 400),
            (1920, 1080),
            (2560, 1080),
            (3840, 2160),
        ] {
            let start = vec![0u32; w * h];
            let end = vec![0u32; w * h];
            let mut wipe = ScreenWipe::new();
            wipe.init_melt(w, h, &start, &end);
            assert_eq!(wipe.y.len(), WIPE_COLS);
            assert_eq!(wipe.m_rnd_index, (VIRTUAL_WIDTH % 256) as u8);
            assert!(wipe.y.iter().any(|&v| v != 0));
            match &reference {
                Some(expected) => assert_eq!(&wipe.y, expected, "delays at {w}x{h}"),
                None => reference = Some(wipe.y.clone()),
            }
        }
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

    #[test]
    fn init_melt_clears_stale_snapshots_on_mismatched_or_resized_inputs() {
        let mut wipe = ScreenWipe::new();
        wipe.init_melt(640, 400, &vec![9u32; 640 * 400], &vec![10u32; 640 * 400]);
        // Same target size but short/mismatched snapshots: the suffix must be
        // zeroed, not retain the previous wipe's pixels.
        wipe.init_melt(640, 400, &vec![1u32; 100], &vec![2u32; 100]);
        assert!(wipe.start_pixels[..100].iter().all(|&p| p == 1));
        assert!(wipe.start_pixels[100..].iter().all(|&p| p == 0));
        assert!(wipe.end_pixels[..100].iter().all(|&p| p == 2));
        assert!(wipe.end_pixels[100..].iter().all(|&p| p == 0));

        // Shrinking and growing resets all prior frame memory.
        wipe.init_melt(320, 200, &vec![3u32; 320 * 200], &vec![4u32; 320 * 200]);
        assert!(wipe.start_pixels.iter().all(|&p| p == 3));
        wipe.init_melt(1920, 1080, &vec![5u32; 50], &vec![6u32; 50]);
        assert_eq!(wipe.start_pixels.len(), 1920 * 1080);
        assert!(wipe.start_pixels[..50].iter().all(|&p| p == 5));
        assert!(wipe.start_pixels[50..].iter().all(|&p| p == 0));
        assert!(wipe.end_pixels[50..].iter().all(|&p| p == 0));

        // Overflowing dimensions are rejected without panicking or allocating.
        wipe.init_melt(usize::MAX, 2, &[], &[]);
        assert_eq!((wipe.width, wipe.height), (0, 0));
        assert!(wipe.start_pixels.is_empty() && wipe.end_pixels.is_empty());
        let mut fb = Framebuffer::new(4, 4);
        assert!(wipe.step_melt(&mut fb));
    }

    #[test]
    fn composite_interpolates_between_adjacent_melt_states() {
        let (w, h) = (640usize, 200usize);
        let start = vec![1u32; w * h];
        let end = vec![2u32; w * h];
        let mut wipe = ScreenWipe::new();
        wipe.init_melt(w, h, &start, &end);
        // Advance into the active scrolling portion where column deltas are
        // large enough that a half-step lies strictly between two melt states.
        for _ in 0..24 {
            assert!(!wipe.advance_tick());
        }
        let mut prev = Framebuffer::new(w, h);
        let mut mid = Framebuffer::new(w, h);
        let mut curr = Framebuffer::new(w, h);
        wipe.composite_melt(&mut prev, 0.0);
        wipe.composite_melt(&mut mid, 0.5);
        wipe.composite_melt(&mut curr, 1.0);
        assert_ne!(prev.pixels, curr.pixels, "adjacent melt states differ");
        assert_ne!(mid.pixels, prev.pixels, "half step ahead of previous state");
        assert_ne!(mid.pixels, curr.pixels, "half step behind target state");
        assert!(mid.pixels.iter().all(|&p| p == 1 || p == 2));

        // Fractional compositing does not mutate the melt state machine or
        // its isolated M_Random index.
        let rnd = wipe.m_rnd_index;
        let y = wipe.y.clone();
        wipe.composite_melt(&mut mid, 0.25);
        assert_eq!(wipe.m_rnd_index, rnd);
        assert_eq!(wipe.y, y);
    }

    #[test]
    fn row_major_melt_matches_reference_column_major_mapping() {
        for &(w, h) in &[(320usize, 200usize), (321, 199), (640, 400), (1765, 993)] {
            let start: Vec<u32> = (0..w * h)
                .map(|i| (i as u32).wrapping_mul(2_654_435_761) ^ 0x1111_2222)
                .collect();
            let end: Vec<u32> = (0..w * h)
                .map(|i| (i as u32).wrapping_mul(2_246_822_519) ^ 0x3333_4444)
                .collect();
            let mut wipe = ScreenWipe::new();
            wipe.init_melt(w, h, &start, &end);
            for i in 0..WIPE_COLS {
                let i = i as i32;
                let span = h as i32 + 20;
                wipe.prev_y[i as usize] = ((i * 37) % span) - 10;
                wipe.y[i as usize] = ((i * 53 + 7) % span) - 10;
            }
            for &frac in &[0.0_f64, 0.25, 0.5, 0.73, 1.0] {
                let mut fb = Framebuffer::new(w, h);
                fb.pixels.fill(0xDEAD_BEEF);
                wipe.composite_melt(&mut fb, frac);

                let mut expected = vec![0u32; w * h];
                let height = h as i32;
                for i in 0..WIPE_COLS {
                    let from = wipe.prev_y[i];
                    let to = wipe.y[i];
                    let split = if frac <= 0.0 {
                        from
                    } else if frac >= 1.0 {
                        to
                    } else {
                        (from as f64 + (to - from) as f64 * frac).round() as i32
                    }
                    .clamp(0, height) as usize;
                    let x0 = i * w / WIPE_COLS;
                    let x1 = (i + 1) * w / WIPE_COLS;
                    if x1 <= x0 {
                        continue;
                    }
                    let span = x1 - x0;
                    for row in 0..split {
                        let idx = row * w + x0;
                        expected[idx..idx + span]
                            .copy_from_slice(&end[idx..idx + span]);
                    }
                    for row in split..h {
                        let src_row = row - split;
                        let dst_idx = row * w + x0;
                        let src_idx = src_row * w + x0;
                        expected[dst_idx..dst_idx + span]
                            .copy_from_slice(&start[src_idx..src_idx + span]);
                    }
                }
                assert_eq!(
                    fb.pixels, expected,
                    "melt mismatch at {w}x{h} frac={frac}"
                );
            }
        }
    }

    #[test]
    fn composite_melt_matches_every_simd_tier() {
        use crate::render::simd;
        let (w, h) = (641usize, 401usize);
        let start: Vec<u32> = (0..w * h)
            .map(|i| 0x0001_0000 | (i as u32 & 0xFFFF))
            .collect();
        let end: Vec<u32> = (0..w * h)
            .map(|i| 0x0002_0000 | ((i as u32 * 7) & 0xFFFF))
            .collect();
        let mut expected: Option<Vec<u32>> = None;
        for level in simd::supported_levels() {
            let mut wipe = ScreenWipe::new();
            wipe.init_melt(w, h, &start, &end);
            for i in 0..WIPE_COLS {
                let span = h as i32 + 20;
                let i = i as i32;
                wipe.prev_y[i as usize] = ((i * 37) % span) - 10;
                wipe.y[i as usize] = ((i * 53 + 7) % span) - 10;
            }
            let mut fb = Framebuffer::new(w, h);
            let _guard = simd::set_test_level(level);
            wipe.composite_melt(&mut fb, 0.37);
            match &expected {
                None => expected = Some(fb.pixels),
                Some(want) => assert_eq!(
                    fb.pixels, *want,
                    "melt tier mismatch level={}",
                    level.name()
                ),
            }
        }
    }
}
