//! Pure dynamic-resolution controller adapted from Nugget's `I_DynamicResolution`.
//!
//! The controller is deliberately free of platform/rendering/simulation state:
//! the app passes render-only frame timing and the current/base internal pixel
//! heights, and receives a new internal height when the rolling average crosses
//! a hysteresis threshold. Presentation time, simulation tics, wipes, menus,
//! and reallocated frames are excluded by the caller.

/// Nugget `DRS_FRAME_HISTORY`: maximum rolling-average window.
pub const DRS_FRAME_HISTORY: usize = 60;
/// Minimum internal render height for dynamic resolution (`DRS_MIN_HEIGHT`).
pub const DRS_MIN_HEIGHT: usize = 400;
/// Virtual vertical resolution (the Vanilla 4:3 canvas height). The adaptive
/// height step is half of this, matching Nugget's `screenheight / 2`.
pub const DRS_STEP: usize = super::VIRTUAL_HEIGHT / 2;
/// Presentation reserve subtracted from the frame budget (Nugget: 1.25 ms).
pub const DRS_PRESENT_RESERVE_SECS: f64 = 0.00125;
pub const DRS_DOWNSCALE_T1: f64 = 1.08;
pub const DRS_DOWNSCALE_T2: f64 = 1.20;
pub const DRS_DOWNSCALE_T3: f64 = 1.50;
pub const DRS_UPSCALE_T1: f64 = 0.60;
pub const DRS_UPSCALE_T2: f64 = 0.40;

/// Result of a controller evaluation, in internal framebuffer pixel height.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrsAdjustment {
    pub new_height: usize,
    pub downscale: bool,
    pub step_multiplier: usize,
}

#[derive(Debug, Clone)]
pub struct DynamicResolution {
    history: [f64; DRS_FRAME_HISTORY],
    history_index: usize,
    history_frames: usize,
    cooldown_counter: usize,
    cooldown_frames: usize,
    /// True after the controller previously downscaled below the configured
    /// base height. Upscaling is only allowed in this state.
    needs_upscale: bool,
    /// Consume one eligible frame after a reset or a resolution change so the
    /// reallocation/compositor hitch is never sampled.
    skip_frame: bool,
}

impl Default for DynamicResolution {
    fn default() -> Self {
        Self::new()
    }
}

impl DynamicResolution {
    pub fn new() -> Self {
        Self {
            history: [0.0; DRS_FRAME_HISTORY],
            history_index: 0,
            history_frames: DRS_FRAME_HISTORY / 2,
            cooldown_counter: 0,
            cooldown_frames: DRS_FRAME_HISTORY / 2,
            needs_upscale: false,
            skip_frame: true,
        }
    }

    /// Nugget `I_ResetDRS`: clear the rolling history and cooldown, size the
    /// history window from half the target refresh rate, and skip the next
    /// eligible frame. The current internal scale/needs-upscale state is kept
    /// by the caller (or preserved here) so a reset mid-downscale can recover.
    pub fn reset(&mut self, target_refresh_hz: f64) {
        self.history.fill(0.0);
        self.history_index = 0;
        self.history_frames = history_frames_for_refresh(target_refresh_hz);
        self.cooldown_counter = 0;
        self.cooldown_frames = self.history_frames;
        self.skip_frame = true;
    }

    /// Request that the next eligible frame be skipped (for example after a
    /// renderer reallocation). Cooldown/history are left untouched.
    pub fn skip_next_frame(&mut self) {
        self.skip_frame = true;
    }

    /// Return to the configured base height immediately, discarding any
    /// adaptive downscale state (used when the user changes resolution/scale
    /// or disables dynamic resolution).
    pub fn restore_base(&mut self) {
        self.needs_upscale = false;
        self.skip_frame = true;
    }

    #[inline]
    pub fn history_frames(&self) -> usize {
        self.history_frames
    }

    #[inline]
    pub fn cooldown_frames(&self) -> usize {
        self.cooldown_frames
    }

    #[inline]
    pub fn needs_upscale(&self) -> bool {
        self.needs_upscale
    }

    /// Evaluate one rendered frame. `current_height` is the internal
    /// framebuffer height that produced this sample and `base_height` is the
    /// configured (ceiling) internal height at the user's Resolution Scale.
    ///
    /// Returns `None` when disabled, when the configured `base_height` is
    /// at/below the minimum height (Nugget checks `current_video_height`
    /// here), for a zero-length sample or invalid target, while
    /// skipping/cooldown, or when the rolling performance ratio stays inside
    /// the hysteresis band.
    pub fn observe(
        &mut self,
        render_time_ns: u64,
        current_height: usize,
        base_height: usize,
        target_refresh_hz: f64,
        enabled: bool,
    ) -> Option<DrsAdjustment> {
        if !enabled
            || base_height <= DRS_MIN_HEIGHT
            || render_time_ns == 0
            || !target_refresh_hz.is_finite()
            || target_refresh_hz <= 0.0
        {
            return None;
        }
        if self.skip_frame {
            self.skip_frame = false;
            return None;
        }
        if self.cooldown_counter > 0 {
            self.cooldown_counter -= 1;
            return None;
        }
        let target = (1.0 / target_refresh_hz) - DRS_PRESENT_RESERVE_SECS;
        if target <= 0.0 {
            return None;
        }
        let actual = render_time_ns as f64 / 1_000_000_000.0;
        let frames = self.history_frames.max(1).min(DRS_FRAME_HISTORY);
        self.history_frames = frames;
        self.history[self.history_index] = actual;
        self.history_index = (self.history_index + 1) % frames;
        let total: f64 = self.history[..frames].iter().sum();
        let avg_frame_time = total / frames as f64;
        let performance_ratio = avg_frame_time / target;

        let old_height = current_height;
        let mut step_multiplier = 1usize;
        let mut new_height;
        if performance_ratio > DRS_DOWNSCALE_T1 {
            if performance_ratio > DRS_DOWNSCALE_T3 {
                step_multiplier = 3;
            } else if performance_ratio > DRS_DOWNSCALE_T2 {
                step_multiplier = 2;
            }
            new_height = old_height
                .saturating_sub(DRS_STEP * step_multiplier)
                .max(DRS_MIN_HEIGHT);
        } else if performance_ratio < DRS_UPSCALE_T1 && self.needs_upscale {
            if performance_ratio < DRS_UPSCALE_T2 {
                step_multiplier = 2;
            }
            new_height = old_height
                .saturating_add(DRS_STEP * step_multiplier)
                .min(base_height);
        } else {
            return None;
        }

        // Quantize adaptive (still-downscaled) heights up to a multiple of the
        // step, mirroring Nugget; the configured base height itself is exact.
        if new_height < base_height {
            let multiple = (new_height + DRS_STEP - 1) / DRS_STEP;
            new_height = multiple * DRS_STEP;
        }
        if new_height == old_height {
            return None;
        }
        let downscale = new_height < old_height;
        self.needs_upscale = new_height < base_height;
        self.cooldown_counter = self.cooldown_frames;
        // Reallocation frame is skipped (Nugget `drs_skip_frame = true`).
        self.skip_frame = true;
        Some(DrsAdjustment {
            new_height,
            downscale,
            step_multiplier,
        })
    }
}

/// Nugget `drs.history_frames = MIN(60, (int)(targetrefresh / 2.0f))`.
pub fn history_frames_for_refresh(target_refresh_hz: f64) -> usize {
    if !target_refresh_hz.is_finite() || target_refresh_hz <= 0.0 {
        return 1;
    }
    let frames = (target_refresh_hz / 2.0).floor() as usize;
    frames.clamp(1, DRS_FRAME_HISTORY)
}

/// Determine the target refresh rate for dynamic-resolution budgeting from
/// the actual presentation policy. Uncapped uses the configured FPS limit when
/// it is at least the tic rate (otherwise display refresh, then 60 Hz);
/// uncapped-off presents at the 35 Hz tic cadence.
pub fn target_refresh_hz(
    uncapped_fps: bool,
    fps_limit: i32,
    display_refresh_hz: Option<u32>,
) -> f64 {
    if uncapped_fps {
        let limit = fps_limit.max(0) as f64;
        if limit >= crate::timing::TIC_HZ as f64 {
            limit
        } else {
            display_refresh_hz
                .filter(|&hz| hz > 0)
                .map(|hz| hz as f64)
                .unwrap_or(60.0)
        }
    } else {
        crate::timing::TIC_HZ as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reset, consume the mandatory skipped frame, then feed exactly one
    /// sample into an otherwise-zero history. With the 30-frame window at
    /// 60 Hz the rolling average is `sample / 30`.
    fn after_one_sample(
        old_height: usize,
        base_height: usize,
        sample_ns: u64,
    ) -> (DynamicResolution, Option<DrsAdjustment>) {
        let mut drs = DynamicResolution::new();
        drs.reset(60.0);
        assert!(drs
            .observe(sample_ns, old_height, base_height, 60.0, true)
            .is_none());
        let adjustment = drs.observe(sample_ns, old_height, base_height, 60.0, true);
        (drs, adjustment)
    }

    /// Fill the rolling history with a fast sample while `needs_upscale` is
    /// still false, then enable the flag and evaluate one more unchanged
    /// sample. This isolates the upscale hysteresis thresholds from the
    /// retained slow sample that normally precedes an upscale.
    fn upscale_after_fast_history(
        old_height: usize,
        base_height: usize,
        sample_ns: u64,
    ) -> (DynamicResolution, Option<DrsAdjustment>) {
        let mut drs = DynamicResolution::new();
        drs.reset(60.0);
        assert!(drs
            .observe(sample_ns, old_height, base_height, 60.0, true)
            .is_none());
        for _ in 0..drs.history_frames() {
            assert!(drs
                .observe(sample_ns, old_height, base_height, 60.0, true)
                .is_none());
        }
        assert!(!drs.needs_upscale());
        drs.needs_upscale = true;
        let adjustment = drs.observe(sample_ns, old_height, base_height, 60.0, true);
        (drs, adjustment)
    }

    #[test]
    fn reset_sizes_history_from_target_refresh_and_skips_first_frame() {
        let mut drs = DynamicResolution::new();
        drs.reset(60.0);
        assert_eq!(drs.history_frames(), 30);
        assert_eq!(drs.cooldown_frames(), 30);
        assert!(drs.skip_frame);
        assert!(drs.observe(100_000_000, 1080, 1080, 60.0, true).is_none());
        assert!(!drs.skip_frame);
        // The skipped frame never entered the rolling history.
        assert_eq!(drs.history_index, 0);

        drs.reset(35.0);
        assert_eq!(drs.history_frames(), 17);
        assert_eq!(drs.cooldown_frames(), 17);
        assert!(drs.skip_frame);
        drs.reset(120.0);
        assert_eq!(drs.history_frames(), 60);
        drs.reset(240.0);
        assert_eq!(drs.history_frames(), 60);
        assert_eq!(history_frames_for_refresh(0.0), 1);
    }

    #[test]
    fn early_outs_cover_disabled_min_height_and_zero_sample() {
        let mut drs = DynamicResolution::new();
        drs.reset(60.0);

        // All early-outs return before the skip-frame/cooldown state changes.
        assert!(drs.observe(100_000_000, 1080, 1080, 60.0, false).is_none());
        assert!(drs.skip_frame);
        assert!(drs.observe(100_000_000, 1080, 400, 60.0, true).is_none());
        assert!(drs.skip_frame);
        assert!(drs.observe(100_000_000, 1080, 399, 60.0, true).is_none());
        assert!(drs.skip_frame);
        assert!(drs.observe(0, 1080, 1080, 60.0, true).is_none());
        assert!(drs.skip_frame);
        assert!(drs.observe(100_000_000, 1080, 1080, 0.0, true).is_none());
        assert!(drs.observe(100_000_000, 1080, 1080, f64::NAN, true).is_none());
        assert!(drs.skip_frame);
        assert_eq!(drs.history_index, 0);
        assert_eq!(drs.cooldown_counter, 0);

        // The first valid sample still consumes the pending skip.
        assert!(drs.observe(520_000_000, 1080, 1080, 60.0, true).is_none());
        assert!(!drs.skip_frame);
        assert_eq!(drs.history_index, 0);
        assert!(!drs.needs_upscale());
    }

    #[test]
    fn downscale_thresholds_select_step_multipliers_and_quantize() {
        // At 60 Hz, target = 1/60 - 0.00125 = 0.01541667s; the 30-frame
        // history denominator is 30 * target = 0.4625s. One post-skip sample
        // of 490ms is ratio ~1.059 (no change); 520ms ~1.124 (1 step);
        // 600ms ~1.297 (2 steps); 800ms ~1.730 (3 steps).
        let (_, below) = after_one_sample(1080, 1080, 490_000_000);
        assert!(below.is_none());

        let (mut drs, one) = after_one_sample(1080, 1080, 520_000_000);
        let one = one.expect("ratio 1.124 should downscale one step");
        assert_eq!(one.step_multiplier, 1);
        assert_eq!(one.new_height, 1000);
        assert!(one.downscale);
        assert!(drs.needs_upscale());
        assert_eq!(drs.cooldown_counter, 30);
        assert!(drs.skip_frame);

        let (_, two) = after_one_sample(1080, 1080, 600_000_000);
        let two = two.expect("ratio 1.297 should downscale two steps");
        assert_eq!(two.step_multiplier, 2);
        assert_eq!(two.new_height, 900);

        let (_, three) = after_one_sample(1080, 1080, 800_000_000);
        let three = three.expect("ratio 1.730 should downscale three steps");
        assert_eq!(three.step_multiplier, 3);
        assert_eq!(three.new_height, 800);

        // 1120 - 100 = 1020 is quantized up to 1100 (multiple of DRS_STEP).
        let (_, quantized) = after_one_sample(1120, 1120, 520_000_000);
        let quantized = quantized.expect("one-step downscale");
        assert_eq!(quantized.new_height, 1100);

        // A three-step downscale from 500 clamps at DRS_MIN_HEIGHT (400).
        let (_, floored) = after_one_sample(500, 1080, 800_000_000);
        let floored = floored.expect("downscale to minimum");
        assert_eq!(floored.new_height, 400);

        // Reset preserves the adaptive downscale flag; returning to base clears it.
        drs.reset(60.0);
        assert!(drs.needs_upscale());
        drs.restore_base();
        assert!(!drs.needs_upscale());
        assert!(drs.skip_frame);
    }

    #[test]
    fn downscale_respects_minimum_height_and_cooldown() {
        let (mut drs, adj) = after_one_sample(1080, 1080, 800_000_000);
        let adj = adj.expect("three-step downscale");
        assert_eq!(adj.step_multiplier, 3);
        assert_eq!(adj.new_height, 800);
        assert_eq!(drs.cooldown_counter, 30);
        assert!(drs.skip_frame);

        // Skip frame after the change does not decrement cooldown.
        assert!(drs.observe(60_000_000, 800, 1080, 60.0, true).is_none());
        assert!(!drs.skip_frame);
        assert_eq!(drs.cooldown_counter, 30);

        // Cooldown frames decrement without sampling or adjusting.
        for _ in 0..drs.cooldown_frames() {
            assert!(drs.observe(60_000_000, 800, 1080, 60.0, true).is_none());
        }
        assert_eq!(drs.cooldown_counter, 0);

        // Even an absurdly slow sample uses at most the 3-step multiplier:
        // 800 - 3*100 = 500, not the 400 floor.
        let next = drs
            .observe(1_000_000_000, 800, 1080, 60.0, true)
            .expect("post-cooldown downscale");
        assert_eq!(next.step_multiplier, 3);
        assert_eq!(next.new_height, 500);

        // At the 400 floor a further step is a no-op: no cooldown is armed.
        let (mut floor, adj) = after_one_sample(500, 1080, 800_000_000);
        assert_eq!(adj.expect("downscale to floor").new_height, 400);
        assert!(floor.observe(60_000_000, 400, 1080, 60.0, true).is_none());
        for _ in 0..floor.cooldown_frames() {
            assert!(floor
                .observe(60_000_000, 400, 1080, 60.0, true)
                .is_none());
        }
        assert!(floor
            .observe(1_000_000_000, 400, 1080, 60.0, true)
            .is_none());
        assert_eq!(floor.cooldown_counter, 0);
        assert!(!floor.skip_frame);
    }

    #[test]
    fn upscale_requires_prior_downscale_and_stops_at_base() {
        // Fast frames without a prior downscale never upscale, even below base.
        let mut drs = DynamicResolution::new();
        drs.reset(60.0);
        assert!(drs.observe(5_000_000, 800, 1080, 60.0, true).is_none());
        for _ in 0..60 {
            assert!(drs
                .observe(5_000_000, 800, 1080, 60.0, true)
                .is_none());
        }
        assert!(!drs.needs_upscale());

        // 10ms / 15.4167ms = 0.649 is above the 0.6 upscale threshold.
        let (_, none) = upscale_after_fast_history(800, 1080, 10_000_000);
        assert!(none.is_none());

        // 7ms / 15.4167ms = 0.454 selects one step.
        let (mut one, adj) = upscale_after_fast_history(800, 1080, 7_000_000);
        let adj = adj.expect("ratio 0.454 should upscale one step");
        assert_eq!(adj.step_multiplier, 1);
        assert_eq!(adj.new_height, 900);
        assert!(!adj.downscale);
        assert!(one.needs_upscale());
        assert_eq!(one.cooldown_counter, 30);
        assert!(one.skip_frame);

        // 5ms / 15.4167ms = 0.324 is below 0.4 and selects two steps.
        let (two, adj) = upscale_after_fast_history(800, 1080, 5_000_000);
        let adj = adj.expect("ratio 0.324 should upscale two steps");
        assert_eq!(adj.step_multiplier, 2);
        assert_eq!(adj.new_height, 1000);
        assert!(!adj.downscale);
        // Quantized 1000 is still below base 1080, so further upscale is allowed.
        assert!(two.needs_upscale());

        // Clamp to the configured base; reaching it clears needs_upscale.
        let (at_base, adj) = upscale_after_fast_history(900, 1080, 5_000_000);
        let adj = adj.expect("two-step upscale clamps to base");
        assert_eq!(adj.step_multiplier, 2);
        assert_eq!(adj.new_height, 1080);
        assert!(!adj.downscale);
        assert!(!at_base.needs_upscale());
    }

    #[test]
    fn target_refresh_follows_uncapped_policy() {
        assert_eq!(target_refresh_hz(false, 120, Some(60)), 35.0);
        assert_eq!(target_refresh_hz(true, 120, Some(60)), 120.0);
        assert_eq!(target_refresh_hz(true, 34, Some(60)), 60.0);
        assert_eq!(target_refresh_hz(true, 0, Some(75)), 75.0);
        assert_eq!(target_refresh_hz(true, 0, None), 60.0);
    }
}
