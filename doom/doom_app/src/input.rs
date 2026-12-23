//! Legal mouse-turn carryover (`UNCAPPED_AUDIT.md` §5.2).
//!
//! Input requests are kept in fractional `i16` turn units and quantized to
//! the legal command grid for the current mode before a tic executes. Any
//! residue (fractional or overflow past the signed `i16` / shorttics range)
//! stays in the persistent carry and is emitted on later tics instead of
//! being silently dropped. `encode_short_tic` and demo formats are untouched:
//! recorded commands are already exact multiples of 256 `i16` units in the
//! legal read-back range, so Vanilla's writer round-trips them unchanged.

/// Legal turn quantum for ordinary interactive play (full signed `i16`).
pub const UNIT_QUANTUM: i32 = 1;
/// Legal turn quantum for shorttics recording (one stored high-byte step).
pub const SHORTTIC_QUANTUM: i32 = 256;

/// Legal emitted shorttics range: byte values `0x80..=0xFF` decode to
/// negative (`-32768..=-256`); `0x00..=0x7F` decode to `0..=32512`.
pub const SHORTTIC_MIN_TURN: i32 = i16::MIN as i32; // -32768
pub const SHORTTIC_MAX_TURN: i32 = 32512; // 127 << 8

/// Vanilla `G_BuildTiccmd` run/walk selection with the Vudu Always Run
/// gameplay option. With Always Run off, holding the Speed key runs (Vanilla);
/// with Always Run on, holding the Speed key walks (inverted).
#[inline]
pub const fn effective_run(always_run: bool, speed_key_held: bool) -> bool {
    always_run ^ speed_key_held
}
pub const UNIT_MIN_TURN: i32 = i16::MIN as i32;
pub const UNIT_MAX_TURN: i32 = i16::MAX as i32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnQuantum {
    /// Non-recorded interactive play / longtics: single `i16` unit.
    Unit,
    /// Vanilla shorttics recording: 256 `i16` units per stored byte step.
    ShortTic,
}

impl TurnQuantum {
    fn params(self) -> (i32, i32, i32) {
        match self {
            Self::Unit => (UNIT_QUANTUM, UNIT_MIN_TURN, UNIT_MAX_TURN),
            Self::ShortTic => (SHORTTIC_QUANTUM, SHORTTIC_MIN_TURN, SHORTTIC_MAX_TURN),
        }
    }
}

/// Persistent fractional/overflow turn carry shared by mouse (and, by total
///-turn legalization, keyboard) input across simulation tics.
#[derive(Debug, Clone, Default)]
pub struct TurnCarry {
    carry: f64,
    last_quantum: Option<TurnQuantum>,
}

impl TurnCarry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Clear all pending turn input (capture loss, pause/menu, level/demo
    /// transitions).
    pub fn clear(&mut self) {
        self.carry = 0.0;
        self.last_quantum = None;
    }

    /// Pending requested turn not yet emitted, in `i16` units.
    pub fn pending(&self) -> f64 {
        self.carry
    }

    /// Add a fresh requested turn contribution (in `i16` units) to the carry.
    pub fn add(&mut self, units: f64) {
        if units.is_finite() {
            self.carry += units;
        }
    }

    /// Add fresh keyboard turn for this tic and extract the largest legal
    /// command for `mode`, retaining any fractional/overflow residue.
    ///
    /// Quantization uses nearest legal step with ties toward +infinity,
    /// matching Vanilla's `(angle_turn + 128) >> 8` shorttics rounding while
    /// clamping to the legal range so positive overflow never wraps across
    /// the signed/shorttics boundary. Switching modes discards the old-mode
    /// carry as required for input-mode transitions.
    pub fn take(&mut self, mode: TurnQuantum, keyboard_turn: i16) -> i16 {
        if self.last_quantum.is_some() && self.last_quantum != Some(mode) {
            self.carry = 0.0;
        }
        self.last_quantum = Some(mode);

        let (quantum, min_turn, max_turn) = mode.params();
        let requested = self.carry + f64::from(keyboard_turn);
        let q = f64::from(quantum);
        // floor((requested + q/2) / q) gives nearest step with exact ties
        // rounded toward +infinity, matching `(angle + 128) >> 8`.
        let raw_step = ((requested + q * 0.5) / q).floor();
        let min_step = f64::from(min_turn / quantum);
        let max_step = f64::from(max_turn / quantum);
        if !raw_step.is_finite() {
            self.carry = requested;
            return 0;
        }
        let step = raw_step.clamp(min_step, max_step) as i32;
        let emitted = step * quantum;
        self.carry = requested - f64::from(emitted);
        emitted as i16
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doom_sim::demo::{
        DemoHeader, DemoRecorder, TicCmd, VanillaDemo, DEFAULT_MAX_DEMO_SIZE,
    };

    fn test_header() -> DemoHeader {
        DemoHeader {
            version: 109,
            skill: 2,
            episode: 1,
            map: 1,
            deathmatch: 0,
            respawn: false,
            fast: false,
            nomonsters: false,
            console_player: 0,
            player_in_game: [true, false, false, false],
            longtics: false,
        }
    }

    fn is_legal_shorttic(value: i16) -> bool {
        let v = i32::from(value);
        v % 256 == 0 && (SHORTTIC_MIN_TURN..=SHORTTIC_MAX_TURN).contains(&v)
    }

    #[test]
    fn always_run_inverts_vanilla_speed_key() {
        // Always Run off: Vanilla behavior, Speed key held runs.
        assert!(!effective_run(false, false));
        assert!(effective_run(false, true));
        // Always Run on: default runs, holding Speed key walks.
        assert!(effective_run(true, false));
        assert!(!effective_run(true, true));
    }

    #[test]
    fn shorttic_ties_and_signs_match_vanilla_rounding() {
        let cases = [
            (127.0, 0),
            (128.0, 256),
            (-128.0, 0),
            (-129.0, -256),
            (640.0, 768),
            (-640.0, -512),
            (32512.0, 32512),
        ];
        for (requested, expected) in cases {
            let mut carry = TurnCarry::new();
            carry.add(requested);
            let emitted = carry.take(TurnQuantum::ShortTic, 0);
            assert_eq!(emitted, expected, "requested {requested}");
            assert!(is_legal_shorttic(emitted));
        }
    }

    #[test]
    fn repeated_small_deltas_cross_a_legal_shorttic_step_without_loss() {
        let mut carry = TurnCarry::new();
        let mut total_requested = 0.0;
        let mut total_emitted = 0i32;
        for _ in 0..10 {
            carry.add(100.0);
            total_requested += 100.0;
            let emitted = carry.take(TurnQuantum::ShortTic, 0);
            assert!(is_legal_shorttic(emitted));
            total_emitted += i32::from(emitted);
        }
        assert_eq!(total_emitted + carry.pending() as i32, total_requested as i32);
        // One legal step is 256 units; rounding must stay within half a step.
        assert!((f64::from(total_emitted) - total_requested).abs() <= 128.0);
        assert!(total_emitted >= 768, "small deltas must accumulate: {total_emitted}");
    }

    #[test]
    fn overflow_above_shorttic_positive_max_never_wraps_or_drops() {
        let mut carry = TurnCarry::new();
        carry.add(100_000.0);
        let mut total = 0i32;
        let mut tics = 0;
        loop {
            let emitted = carry.take(TurnQuantum::ShortTic, 0);
            assert!(emitted >= 0, "positive overflow wrapped to {emitted}");
            assert!(is_legal_shorttic(emitted));
            total += i32::from(emitted);
            tics += 1;
            if carry.pending().abs() <= 128.0 {
                break;
            }
        }
        assert_eq!(total + carry.pending().round() as i32, 100_000);
        assert!((total - 100_000).abs() <= 128);
        assert!(tics >= 4);
        assert!(total <= tics * SHORTTIC_MAX_TURN);
    }

    #[test]
    fn overflow_below_shorttic_negative_min_never_wraps_or_drops() {
        let mut carry = TurnCarry::new();
        carry.add(-100_000.0);
        let mut total = 0i32;
        loop {
            let emitted = carry.take(TurnQuantum::ShortTic, 0);
            assert!(emitted <= 0, "negative overflow wrapped to {emitted}");
            assert!(is_legal_shorttic(emitted));
            total += i32::from(emitted);
            if carry.pending().abs() <= 128.0 {
                break;
            }
        }
        assert_eq!(total + carry.pending().round() as i32, -100_000);
        assert!((total + 100_000).abs() <= 128);
    }

    #[test]
    fn ordinary_play_keeps_full_i16_precision_and_retains_overflow() {
        let mut carry = TurnCarry::new();
        assert_eq!(carry.take(TurnQuantum::Unit, 1), 1);
        assert_eq!(carry.take(TurnQuantum::Unit, -32768), -32768);

        // Huge requested unit turn emits i16::MAX and retains the excess.
        let mut huge = TurnCarry::new();
        huge.add(100_000.0);
        let first = huge.take(TurnQuantum::Unit, 0);
        assert_eq!(first, i16::MAX);
        assert_eq!(f64::from(first) + huge.pending(), 100_000.0);
        let mut total = i32::from(first);
        while huge.pending() >= 1.0 {
            total += i32::from(huge.take(TurnQuantum::Unit, 0));
        }
        assert_eq!(total, 100_000);
        assert!(huge.pending().abs() < 1e-9);

        // Fractional carry survives across tics.
        let mut frac = TurnCarry::new();
        frac.add(0.4);
        assert_eq!(frac.take(TurnQuantum::Unit, 0), 0);
        frac.add(0.4);
        assert_eq!(frac.take(TurnQuantum::Unit, 0), 1);
    }

    #[test]
    fn recorded_shorttics_roundtrip_is_legal_and_preserves_cumulative_turn() {
        let mut recorder = DemoRecorder::new(test_header(), DEFAULT_MAX_DEMO_SIZE).unwrap();
        let mut carry = TurnCarry::new();
        let deltas = [100.0, 100.0, 100.0, 90.0, -300.0, 50.0, 700.0, 25.0];
        let mut requested = 0.0;
        for delta in deltas {
            carry.add(delta);
            requested += delta;
            let angle = carry.take(TurnQuantum::ShortTic, 0);
            assert!(is_legal_shorttic(angle));
            let mut cmd = TicCmd {
                angle_turn: angle,
                ..TicCmd::default()
            };
            assert!(recorder.write_tic(&mut cmd));
            // `encode_short_tic` must leave our legal multiple unchanged.
            assert_eq!(cmd.angle_turn, angle);
        }
        let bytes = recorder.finish().to_vec();
        let demo = VanillaDemo::parse(&bytes).expect("legal shorttics demo");
        assert_eq!(demo.tics.len(), deltas.len());
        let total: i32 = demo.tics.iter().map(|t| i32::from(t.angle_turn)).sum();
        assert!(demo.tics.iter().all(|t| is_legal_shorttic(t.angle_turn)));
        assert_eq!(
            f64::from(total) + carry.pending(),
            requested,
            "cumulative turn plus residual must equal requested input"
        );
    }
}
