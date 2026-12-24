//! Engine pass `00466250` (bounded callback catch-up).
//! Timing constants were measured against a live run of the original.

/// Interval table `4e6148[0]` (selector `engine+dc` = 0 at `00465240`): 16.666666f.
pub const INTERVAL_MS: f32 = 16.666666;

/// Most update callbacks one pass may run; the original engine drops any remaining backlog after the fourth.
const MAX_CALLBACKS_PER_RUN: u32 = 4;

/// Callback accumulator `engine+130`.
#[derive(Debug, Clone, Default)]
pub struct EnginePass {
    accumulator: f32,
}

impl EnginePass {
    /// One pass with `elapsed_ms` (`+12c`, measured after the limiter). Returns how many update
    /// callbacks run (1–4); each receives `interval`. Callback 1 is unconditional
    /// (`00466281`); after each callback `acc -= interval`; the loop repeats while fewer than
    /// four ran and `interval < acc` (strict, `004662d5..004662e9`); after the fourth the
    /// backlog is dropped (`004662eb`); a negative remainder is clamped to zero (`004662f1`).
    #[expect(clippy::neg_cmp_op_on_partial_ord, reason = "NaN must take the negated branch, as in the source")]
    pub fn run(&mut self, elapsed_ms: f32, interval: f32) -> u32 {
        self.accumulator += elapsed_ms;
        let mut callbacks = 0;
        loop {
            callbacks += 1;
            self.accumulator -= interval;
            if callbacks >= MAX_CALLBACKS_PER_RUN {
                self.accumulator = 0.0;
                break;
            }
            if !(interval < self.accumulator) {
                break;
            }
        }
        if self.accumulator < 0.0 {
            self.accumulator = 0.0;
        }
        callbacks
    }

    /// Callback accumulator in milliseconds after the last pass.
    pub fn accumulator(&self) -> f32 {
        self.accumulator
    }
}
