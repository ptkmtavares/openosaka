//! Engine pass `00466250` (bounded callback catch-up) and frame limiter `00465df0`.
//! Timing constants were measured against a live run of the original.

/// Interval table `4e6148[0]` (selector `engine+dc` = 0 at `00465240`): 16.666666f.
pub const INTERVAL_MS: f32 = f32::from_bits(0x4185_5555);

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

/// Frame limiter `00465df0` on a millisecond timer (`timeGetTime`, `004e3560`). The mark is
/// stored as f32 (`00475340`: `FILD`, `FSTP` single) and elapsed is `f32(now − mark)`
/// (`00475370`).
#[derive(Debug, Clone)]
pub struct Limiter {
    mark: f32,
}

impl Limiter {
    /// Timer reset (`00475340`) at engine start.
    pub fn new(now_ms: u32) -> Self {
        Self { mark: now_ms as f32 }
    }

    fn elapsed(&self, now_ms: u32) -> f32 {
        (f64::from(now_ms) - f64::from(self.mark)) as f32
    }

    /// Before a pass: `t1 = elapsed`; if `interval > t1` (`00465e65..00465e75`) and the limiter
    /// is enabled (`engine+0x18`, i.e. `WindowMode != 2`), the pass first sleeps
    /// `ftol(interval − t1)` milliseconds (`00465e7e..00465e8f`). Returns that sleep.
    pub fn sleep_ms(&self, now_ms: u32, interval: f32, enabled: bool) -> Option<u32> {
        let t1 = self.elapsed(now_ms);
        // `_ftol` truncates to i64; the source pushes only low EAX to Sleep.
        (enabled && interval > t1).then_some((interval - t1) as i64 as u32)
    }

    /// After the optional sleep: `+12c = elapsed` (`00465e97..00465e9c`), then the timer reset
    /// (`00465ea4`). The pass always runs with this elapsed, even when it is below the interval.
    pub fn finish(&mut self, now_ms: u32) -> f32 {
        let elapsed = self.elapsed(now_ms);
        self.mark = now_ms as f32;
        elapsed
    }
}

/// Modern-only pacing, a deliberate deviation from the original: integer milliseconds from the app's
/// monotonic `Instant` epoch. Original pacing continues to use [`Limiter`].
#[derive(Debug, Clone)]
pub struct ModernLimiter {
    mark: u128,
}

impl ModernLimiter {
    /// Samples and marks must come from the same monotonic epoch, without narrowing.
    pub fn new(now_ms: u128) -> Self {
        Self { mark: now_ms }
    }

    /// One whole-ms truncated remainder; modern pacing always enables the limiter.
    pub fn sleep_ms(&self, now_ms: u128, interval: f32) -> Option<u32> {
        let elapsed = (now_ms - self.mark) as f32;
        (interval > elapsed).then_some((interval - elapsed) as u32)
    }

    /// Subtract integer timestamps before converting only the elapsed interval for [`EnginePass`].
    pub fn finish(&mut self, now_ms: u128) -> f32 {
        let elapsed = now_ms - self.mark;
        self.mark = now_ms;
        elapsed as f32
    }
}
