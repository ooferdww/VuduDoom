//! Deterministic timing helpers for the uncapped-framerate presentation loop.
//!
//! The simulation always runs at a fixed 35 Hz. Time is accumulated in exact
//! integer units of `nanoseconds * 35`: one tic is `1_000_000_000` units, so
//! one real second is exactly 35 tics without per-frame nanosecond truncation
//! drift. Wall-clock debt is never silently discarded during overload; the
//! renderer is skipped first while due simulation tics are caught up.

use std::time::{Duration, Instant};

/// Fixed Doom simulation rate (tics per real second).
pub const TIC_HZ: u128 = 35;
/// One simulation tic in accumulator units (`nanoseconds * 35`).
pub const TIC_UNIT: u128 = 1_000_000_000;
/// Approximate duration of one tic for UI/sleep scheduling only.
#[cfg(test)]
pub const TIC_DURATION_NS: u128 = 1_000_000_000 / TIC_HZ;

/// Maximum simulation tics executed in one loop pass before polling events
/// again. This bounds event-loop latency without discarding any wall-clock
/// debt: any remaining due tics stay in the accumulator and are processed on
/// the immediate next pass with rendering skipped.
pub const MAX_CATCHUP_BATCH: usize = 8;

/// Supported writable FPS Limit range.
pub const FPS_LIMIT_MIN: i32 = 35;
pub const FPS_LIMIT_MAX: i32 = 720;
pub const FPS_LIMIT_DEFAULT: i32 = 120;

/// Length of the presented-frame measurement window (monotonic nanoseconds).
pub const FPS_WINDOW_NS: u128 = 1_000_000_000;
/// Upper bound on the displayed FPS integer (layout/overflow guard).
pub const FPS_DISPLAY_MAX: u32 = 9999;

/// Clamp a runtime FPS limit into the supported range.
pub fn clamp_fps_limit(fps: i32) -> i32 {
    fps.clamp(FPS_LIMIT_MIN, FPS_LIMIT_MAX)
}

/// Effective presentation cadence when the window is unfocused: the user
/// decision keeps the game running at full simulation speed, but lowers
/// presentation to 35 FPS to reduce background CPU/GPU load.
pub fn effective_fps_limit(configured_fps: i32, focused: bool) -> i32 {
    let configured = clamp_fps_limit(configured_fps);
    if focused {
        configured
    } else {
        FPS_LIMIT_MIN
    }
}

/// Fixed non-overlapping 1-second window measuring completed presentation calls.
///
/// The first present establishes the window origin and is excluded from the
/// count; every subsequent present increments the frame count. When elapsed
/// monotonic time reaches `FPS_WINDOW_NS`, a rounded-nearest integer rate is
/// published and the current timestamp becomes the next window's origin. This
/// is presentation telemetry only: it never touches simulation state, RNG, or
/// the frame pacer decisions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PresentFpsWindow {
    window_start_ns: Option<u128>,
    frames: u32,
    displayed_fps: Option<u32>,
}

impl PresentFpsWindow {
    pub const fn new() -> Self {
        Self {
            window_start_ns: None,
            frames: 0,
            displayed_fps: None,
        }
    }

    /// Record one completed presentation at monotonic timestamp `now_ns`.
    pub fn record_present(&mut self, now_ns: u128) {
        let Some(start) = self.window_start_ns else {
            // First present establishes the window origin and is not counted.
            self.window_start_ns = Some(now_ns);
            self.frames = 0;
            return;
        };
        self.frames = self.frames.saturating_add(1);
        let elapsed = now_ns.saturating_sub(start);
        if elapsed >= FPS_WINDOW_NS {
            self.displayed_fps = Some(rounded_fps(self.frames, elapsed));
            self.window_start_ns = Some(now_ns);
            self.frames = 0;
        }
    }

    /// Last published integer presented-frame rate, or `None` before the first
    /// complete 1-second window.
    pub fn fps(&self) -> Option<u32> {
        self.displayed_fps
    }
}

/// Rounded-nearest presented frames/second, with zero-elapsed and display
/// clamps. `u128` arithmetic cannot overflow for any `u32` frame count.
fn rounded_fps(frames: u32, elapsed_ns: u128) -> u32 {
    if elapsed_ns == 0 {
        return 0;
    }
    let numerator = (frames as u128)
        .saturating_mul(FPS_WINDOW_NS)
        .saturating_add(elapsed_ns / 2);
    let value = numerator / elapsed_ns;
    value.min(FPS_DISPLAY_MAX as u128) as u32
}

/// Exact fixed-step accumulator in `nanoseconds * 35` units.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SimAccumulator {
    units: u128,
}

impl SimAccumulator {
    pub const fn new() -> Self {
        Self { units: 0 }
    }

    pub fn clear(&mut self) {
        self.units = 0;
    }

    /// Credit elapsed real time without any clamp/discard. `saturating_add`
    /// is only an overflow guard for pathological uptime.
    pub fn add_elapsed_ns(&mut self, elapsed_ns: u128) {
        self.units = self
            .units
            .saturating_add(elapsed_ns.saturating_mul(TIC_HZ));
    }

    /// Number of whole simulation tics currently due.
    pub fn tics_due(&self) -> u64 {
        let due = self.units / TIC_UNIT;
        due.min(u64::MAX as u128) as u64
    }

    /// Consume one due simulation tic. Returns `false` when none is due.
    pub fn consume_tic(&mut self) -> bool {
        if self.units >= TIC_UNIT {
            self.units -= TIC_UNIT;
            true
        } else {
            false
        }
    }

    /// Interpolation fraction of the next not-yet-due tic, in `[0, 1)`.
    pub fn frac(&self) -> f64 {
        ((self.units % TIC_UNIT) as f64) / (TIC_UNIT as f64)
    }

    /// Raw accumulator units (for tests/diagnostics).
    #[cfg(test)]
    pub fn units(&self) -> u128 {
        self.units
    }

    /// Projected accumulator units after `additional_ns` more wall time,
    /// without mutating the accumulator.
    #[cfg(test)]
    pub fn projected_after_ns(&self, additional_ns: u128) -> u128 {
        self.units
            .saturating_add(additional_ns.saturating_mul(TIC_HZ))
    }

    /// Real nanoseconds until the next simulation tic becomes due (0 if one is
    /// already due). Uses ceiling division so rounding never wakes early.
    pub fn ns_until_next_tic(&self) -> u128 {
        if self.units >= TIC_UNIT {
            return 0;
        }
        let remaining = TIC_UNIT - self.units;
        (remaining + TIC_HZ - 1) / TIC_HZ
    }
}

/// Pure monotonic presentation-deadline scheduler. The caller supplies
/// nanosecond timestamps from a monotonic origin; the app-side wrapper maps
/// them to `std::time::Instant` and performs the hybrid sleep+spin wait.
#[derive(Debug, Clone)]
pub struct FramePacer {
    limit_fps: i32,
    period_ns: u128,
    next_deadline_ns: Option<u128>,
}

impl FramePacer {
    pub fn new(limit_fps: i32) -> Self {
        let limit_fps = clamp_fps_limit(limit_fps);
        Self {
            limit_fps,
            period_ns: fps_period_ns(limit_fps),
            next_deadline_ns: None,
        }
    }

    pub fn limit_fps(&self) -> i32 {
        self.limit_fps
    }

    #[cfg(test)]
    pub fn period_ns(&self) -> u128 {
        self.period_ns
    }

    /// Update the target limit. Resets the deadline schedule when the value
    /// actually changes so the next frame is timed against the new cadence.
    pub fn set_limit(&mut self, limit_fps: i32) -> bool {
        let limit_fps = clamp_fps_limit(limit_fps);
        if limit_fps == self.limit_fps {
            return false;
        }
        self.limit_fps = limit_fps;
        self.period_ns = fps_period_ns(limit_fps);
        self.next_deadline_ns = None;
        true
    }

    /// Re-anchor after pause/resume or a settings change.
    pub fn reset(&mut self) {
        self.next_deadline_ns = None;
    }

    /// Plan the wait for one presentation frame at monotonic time `now_ns`.
    /// Returns the absolute deadline (in the same origin) to wait for, or
    /// `now_ns` when the frame should be presented immediately. Missed render
    /// slots are dropped by re-anchoring to `now_ns + period`; simulation debt
    /// is handled separately and is never affected by this.
    pub fn plan_wait(&mut self, now_ns: u128) -> u128 {
        let period = self.period_ns.max(1);
        let Some(deadline) = self.next_deadline_ns else {
            // First frame presents immediately and schedules the next slot.
            self.next_deadline_ns = Some(now_ns.saturating_add(period));
            return now_ns;
        };
        if now_ns < deadline {
            self.next_deadline_ns = Some(deadline.saturating_add(period));
            deadline
        } else if now_ns.saturating_sub(deadline) >= period {
            // Behind by at least one full render slot: skip missed render
            // frames, present this state now, and anchor the next slot ahead.
            self.next_deadline_ns = Some(now_ns.saturating_add(period));
            now_ns
        } else {
            // Slightly late but inside the current slot: present now and keep
            // the original phase for the next deadline.
            self.next_deadline_ns = Some(deadline.saturating_add(period));
            now_ns
        }
    }
}

fn fps_period_ns(limit_fps: i32) -> u128 {
    let fps = clamp_fps_limit(limit_fps).max(1) as u128;
    // Rounded integer nanoseconds; the residual is far below any practical
    // display timing precision.
    (1_000_000_000u128 + fps / 2) / fps
}

/// Busy-wait margin before a presentation deadline. The pacer sleeps for the
/// bulk of the wait and spins only this final interval for stable cadence.
///
/// Windows' `timeBeginPeriod(1)` timer has 1 ms sleep granularity and rounds
/// sleep requests up to that granularity, so a 1 ms margin often left no spin
/// window at 240 FPS and produced alternating short/long frame intervals.
/// 1.5 ms covers the round-up plus scheduler slack while still sleeping most
/// of a 120/240 Hz frame.
pub const SPIN_MARGIN: Duration = Duration::from_micros(1_500);

/// Hybrid sleep+spin wait until `target_ns` on the monotonic `origin` clock.
pub fn wait_until(origin: Instant, target_ns: u128) {
    let target_ns = target_ns.min(u64::MAX as u128) as u64;
    let target = origin
        .checked_add(Duration::from_nanos(target_ns))
        .unwrap_or(origin);
    loop {
        let now = Instant::now();
        if now >= target {
            break;
        }
        let remaining = target.saturating_duration_since(now);
        if remaining > SPIN_MARGIN {
            std::thread::sleep(remaining - SPIN_MARGIN);
        } else {
            std::hint::spin_loop();
        }
    }
}

/// Convert `Instant::now()` into nanoseconds since a monotonic origin.
#[inline]
pub fn now_ns(origin: Instant) -> u128 {
    Instant::now().saturating_duration_since(origin).as_nanos()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_one_second_is_exactly_35_tics_with_no_remainder() {
        let mut acc = SimAccumulator::new();
        acc.add_elapsed_ns(1_000_000_000);
        assert_eq!(acc.tics_due(), 35);
        for _ in 0..35 {
            assert!(acc.consume_tic());
        }
        assert!(!acc.consume_tic());
        assert_eq!(acc.units(), 0);
        assert_eq!(acc.frac(), 0.0);
    }

    #[test]
    fn accumulator_never_truncates_fractional_tics() {
        // 1 ns per call for 1 second: the accumulator uses nanosecond*35
        // units, so all 700,000,000 fractional tics sum exactly to 35 tics.
        let mut acc = SimAccumulator::new();
        for _ in 0..1_000_000 {
            acc.add_elapsed_ns(1_000);
        }
        assert_eq!(acc.tics_due(), 35);
        assert_eq!(acc.units() % TIC_UNIT, 0);
        // 1/35 s rounded down to whole nanoseconds used to lose ~0.57 ns per
        // tic; the exact accumulator still owes the missing fraction.
        let mut rounded = SimAccumulator::new();
        for _ in 0..35 {
            rounded.add_elapsed_ns(TIC_DURATION_NS);
        }
        assert_eq!(rounded.tics_due(), 34);
        assert!(rounded.frac() > 0.99);
        rounded.add_elapsed_ns(20);
        assert_eq!(rounded.tics_due(), 35);
    }

    #[test]
    fn twenty_and_fifty_fps_catch_up_to_real_time_35hz() {
        for frame_ms in [50u128, 20u128] {
            let mut acc = SimAccumulator::new();
            let mut executed = 0u64;
            let frames = 1000 / frame_ms;
            for _ in 0..frames {
                acc.add_elapsed_ns(frame_ms * 1_000_000);
                let mut batch = 0usize;
                while acc.consume_tic() {
                    executed += 1;
                    batch += 1;
                    if batch == MAX_CATCHUP_BATCH {
                        break;
                    }
                }
            }
            // One second of wall time must execute exactly 35 tics regardless
            // of render cadence (plus at most a pending fraction).
            assert_eq!(executed, 35, "frame {}ms", frame_ms);
            assert!(acc.units() < TIC_UNIT);
        }
    }

    #[test]
    fn long_stall_is_not_discarded_and_batches_preserve_debt() {
        // A 300 ms stall is 10.5 tics. A single batch handles 8; the remaining
        // debt stays credited and is consumed on immediate follow-up passes.
        let mut acc = SimAccumulator::new();
        acc.add_elapsed_ns(300_000_000);
        assert_eq!(acc.tics_due(), 10);
        let mut executed = 0u64;
        for _ in 0..MAX_CATCHUP_BATCH {
            assert!(acc.consume_tic());
            executed += 1;
        }
        assert_eq!(executed, 8);
        assert_eq!(acc.tics_due(), 2);
        while acc.consume_tic() {
            executed += 1;
        }
        assert_eq!(executed, 10);
        assert_eq!(acc.frac(), 0.5);

        // The old Neon clamp would have discarded wall time. After enough
        // short frames to complete the remaining half tic, the 11th tic runs.
        acc.add_elapsed_ns(15_000_000);
        assert_eq!(acc.tics_due(), 1);
        // Total executed tics corresponds to 315 ms / (1/35 s) = 11.025 tics.
        assert!(acc.consume_tic());
        assert!(acc.units() < TIC_UNIT);
    }

    #[test]
    fn frac_tracks_remainder_and_projection_does_not_mutate() {
        let mut acc = SimAccumulator::new();
        acc.add_elapsed_ns(14_285_714); // ~half a tic
        assert_eq!(acc.tics_due(), 0);
        assert!((acc.frac() - 0.49999999).abs() < 1e-6);
        let before = acc.units();
        assert_eq!(acc.projected_after_ns(14_285_715), before + 14_285_715 * TIC_HZ);
        assert_eq!(acc.units(), before);
        let wait_ns = acc.ns_until_next_tic();
        assert_eq!(wait_ns, 14_285_715);
        // Waiting exactly `ns_until_next_tic` from the current sample always
        // makes a tic due (used by the Uncapped Off boundary presentation).
        assert!(acc.projected_after_ns(wait_ns) >= TIC_UNIT);
    }

    #[test]
    fn pacer_keeps_phase_and_skips_missed_slots() {
        // 100 FPS -> 10,000,000 ns period.
        let mut pacer = FramePacer::new(100);
        assert_eq!(pacer.period_ns(), 10_000_000);
        // First frame presents immediately, schedules next at +period.
        assert_eq!(pacer.plan_wait(0), 0);
        // Slightly late (deadline 10ms, planning at 13ms): present now and
        // keep the original phase so the next slot stays at 20ms.
        assert_eq!(pacer.plan_wait(13_000_000), 13_000_000);
        // On time for the 20ms slot: wait until 20ms; next slot at 30ms.
        assert_eq!(pacer.plan_wait(19_000_000), 20_000_000);
        // Behind by a full period or more: drop missed render slots and
        // re-anchor rather than rendering a burst.
        assert_eq!(pacer.plan_wait(40_000_000), 40_000_000);
        assert_eq!(pacer.plan_wait(40_000_000), 50_000_000);
    }

    #[test]
    fn pacer_limit_clamps_and_resets_schedule() {
        assert_eq!(clamp_fps_limit(0), FPS_LIMIT_MIN);
        assert_eq!(clamp_fps_limit(34), FPS_LIMIT_MIN);
        assert_eq!(clamp_fps_limit(721), FPS_LIMIT_MAX);
        assert_eq!(clamp_fps_limit(144), 144);
        assert_eq!(effective_fps_limit(144, true), 144);
        assert_eq!(effective_fps_limit(144, false), FPS_LIMIT_MIN);

        let mut pacer = FramePacer::new(120);
        assert_eq!(pacer.plan_wait(1_000_000), 1_000_000);
        assert!(pacer.set_limit(144));
        assert!(!pacer.set_limit(144));
        // Reset schedule: next presentation is immediate again.
        assert_eq!(pacer.plan_wait(2_000_000), 2_000_000);
    }

    /// Feed `hz + 1` evenly spaced presents over exactly one second (including
    /// the window-origin frame at t=0) and return the published rate.
    fn run_periodic_window(hz: u128) -> Option<u32> {
        let mut window = PresentFpsWindow::new();
        for i in 0..=hz {
            let now_ns = i * FPS_WINDOW_NS / hz;
            window.record_present(now_ns);
        }
        window.fps()
    }

    #[test]
    fn present_fps_window_reports_none_before_first_complete_window() {
        let mut window = PresentFpsWindow::new();
        assert_eq!(window.fps(), None);
        window.record_present(0);
        assert_eq!(window.fps(), None);
        // Sub-second presents keep the display at None.
        for i in 1..35 {
            window.record_present(i * 28_000_000);
        }
        assert_eq!(window.fps(), None);
    }

    #[test]
    fn present_fps_window_exact_35_120_and_240_hz() {
        // Boundary rule: the window-origin frame is excluded from the count,
        // so a clean periodic schedule reports the exact rate, not rate + 1.
        assert_eq!(run_periodic_window(35), Some(35));
        assert_eq!(run_periodic_window(120), Some(120));
        assert_eq!(run_periodic_window(240), Some(240));
    }

    #[test]
    fn present_fps_window_rounds_nearest_without_false_34_at_35hz() {
        // 35 counted frames over 1.000001 s is 34.999965 fps -> rounds to 35.
        let mut window = PresentFpsWindow::new();
        window.record_present(0);
        for i in 1..=34u128 {
            window.record_present(i * 1_000_000);
        }
        window.record_present(1_000_001_000);
        assert_eq!(window.fps(), Some(35));

        // 34 counted frames over 1.000001 s is 33.999966 fps -> rounds to 34
        // (a genuine sustained drop still shows).
        let mut slow = PresentFpsWindow::new();
        slow.record_present(0);
        for i in 1..=33u128 {
            slow.record_present(i * 1_000_000);
        }
        slow.record_present(1_000_001_000);
        assert_eq!(slow.fps(), Some(34));
    }

    #[test]
    fn present_fps_window_handles_stalls_and_resets_boundary() {
        // A 5-second stall with one counted present reports 0 fps and resets
        // the window at the stall-ending present.
        let mut window = PresentFpsWindow::new();
        window.record_present(0);
        window.record_present(5_000_000_000);
        assert_eq!(window.fps(), Some(0));

        // The stall-ending present became the next window origin (excluded);
        // one further present exactly 1 second later counts that 1 frame.
        window.record_present(6_000_000_000);
        assert_eq!(window.fps(), Some(1));

        // 1 frame over 2 s = 0.5 fps, rounded nearest (half up) to 1.
        let mut half = PresentFpsWindow::new();
        half.record_present(0);
        half.record_present(2_000_000_000);
        assert_eq!(half.fps(), Some(1));
    }

    #[test]
    fn present_fps_window_updates_only_at_one_second_boundary() {
        let mut window = PresentFpsWindow::new();
        window.record_present(0);
        for i in 1..=120u128 {
            window.record_present(i * 1_000_000_000 / 120);
            if i < 120 {
                assert_eq!(window.fps(), None, "no publish before 1s (i={i})");
            }
        }
        assert_eq!(window.fps(), Some(120));
        // Next sub-second presents do not change the published value.
        window.record_present(1_000_000_000 + 100_000_000);
        window.record_present(1_000_000_000 + 900_000_000);
        assert_eq!(window.fps(), Some(120));
        // Crossing the next boundary publishes the new window.
        window.record_present(2_000_000_000);
        assert_eq!(window.fps(), Some(3));
    }

    #[test]
    fn present_fps_window_clamps_display_and_guards_overflow() {
        // 20,000 frames in one second clamps to the layout bound.
        let mut fast = PresentFpsWindow::new();
        fast.record_present(0);
        for _ in 0..19_999 {
            fast.record_present(500_000_000);
        }
        fast.record_present(FPS_WINDOW_NS);
        assert_eq!(fast.fps(), Some(FPS_DISPLAY_MAX));

        // Huge elapsed durations saturate safely and report 0.
        let mut huge = PresentFpsWindow::new();
        huge.record_present(0);
        huge.record_present(u128::MAX);
        assert_eq!(huge.fps(), Some(0));

        // Non-monotonic timestamps saturate elapsed to 0 and never publish.
        let mut backwards = PresentFpsWindow::new();
        backwards.record_present(1_000_000_000);
        backwards.record_present(0);
        assert_eq!(backwards.fps(), None);

        // Zero-elapsed guard in the rate calculation.
        assert_eq!(rounded_fps(35, 0), 0);
        assert_eq!(rounded_fps(u32::MAX, 1), FPS_DISPLAY_MAX);
    }
}
