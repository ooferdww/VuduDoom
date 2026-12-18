use crate::video::{IndexedFramebuffer, Palette};

/// Contract for any deterministic game running on VuduEngine.
/// `tick` mutates simulation state; `render` only reads `&self`.
pub trait Simulation {
    type Input;

    fn tick(&mut self, input: &Self::Input);
    fn render(&self, fb: &mut IndexedFramebuffer, palette: &mut Palette);
}

/// Integer-nanosecond fixed-timestep accumulator (e.g., 35 Hz for Doom).
#[derive(Debug, Clone)]
pub struct FixedStepLoop {
    step_ns: u64,
    accum_ns: u64,
    max_steps_per_update: u32,
}

impl FixedStepLoop {
    /// Create a fixed-step loop for `hz` ticks per second (must be > 0).
    pub fn from_hz(hz: u32, max_steps_per_update: u32) -> Option<Self> {
        if hz == 0 || max_steps_per_update == 0 {
            return None;
        }
        Some(Self {
            step_ns: 1_000_000_000 / (hz as u64),
            accum_ns: 0,
            max_steps_per_update,
        })
    }

    #[inline]
    pub fn step_ns(&self) -> u64 {
        self.step_ns
    }

    /// Feed elapsed nanoseconds and return how many fixed simulation tics should run.
    pub fn advance(&mut self, elapsed_ns: u64) -> u32 {
        self.accum_ns = self.accum_ns.saturating_add(elapsed_ns);
        let mut steps = 0;

        while self.accum_ns >= self.step_ns && steps < self.max_steps_per_update {
            self.accum_ns -= self.step_ns;
            steps += 1;
        }

        // Drop excess backlog if we hit the clamp to avoid spiral-of-death.
        if steps == self.max_steps_per_update && self.accum_ns >= self.step_ns {
            self.accum_ns %= self.step_ns;
        }

        steps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_step_accumulates_at_35hz() {
        let mut clock = FixedStepLoop::from_hz(35, 5).unwrap();
        let step = clock.step_ns();

        assert_eq!(clock.advance(step / 2), 0);
        assert_eq!(clock.advance(step / 2 + 1), 1);
        assert_eq!(clock.advance(step * 3), 3);
    }

    #[test]
    fn fixed_step_clamps_spiral_of_death() {
        let mut clock = FixedStepLoop::from_hz(35, 4).unwrap();
        assert_eq!(clock.advance(5_000_000_000), 4);
        assert_eq!(clock.advance(0), 0);
    }
}