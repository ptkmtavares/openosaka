//! Arithmetic shared by the original simulation routines.

/// Converts callback milliseconds into animation time. Source: `00505300`.
pub const ANIMATION_DELTA_SCALE: f32 = 0.06;
/// Normalizes a 15-bit RNG draw. Source: original selection reciprocal word `38000100`.
pub const RNG_SCALE: f32 = 0.00003051851;
/// Normalizes one already-consumed 15-bit draw without changing the RNG state.
pub(crate) fn normalized(draw: u16) -> f32 {
    f32::from(draw) * RNG_SCALE
}

/// Day-clock wrap period in seconds. Source: `0045b5f0`–`0045b630`.
pub const DAY_SECONDS: f32 = 86_400.0;
/// Half turn used by the angular blend, not the nearest binary32 π. Source: `004e3628`.
#[expect(clippy::approx_constant, reason = "the original angular blend uses a distinct binary32 word")]
pub const PI: f32 = 3.141592;
/// Full turn used by the angular blend, not the nearest binary32 2π. Source: `004e3624`.
pub const TAU: f32 = 6.283184;
/// Multiplier of the original linear congruential generator (214013).
const LCG_MULTIPLIER: u32 = 0x343fd;
/// Increment of the original linear congruential generator (2531011).
const LCG_INCREMENT: u32 = 0x269ec3;
/// Owned original LCG state; seeding is an explicit simulation input, not host TLS.
#[derive(Debug)]
pub struct Rng {
    state: u32,
}

impl Rng {
    /// Starts the sequence at the supplied state, before the first draw.
    pub const fn new(seed: u32) -> Self {
        Self { state: seed }
    }

    /// Advances once, preserving the original modulo-2^32 arithmetic.
    pub fn next_u15(&mut self) -> u16 {
        self.state = self.state.wrapping_mul(LCG_MULTIPLIER).wrapping_add(LCG_INCREMENT);
        ((self.state >> 16) & 0x7fff) as u16
    }

    /// Returns the current state without consuming a draw.
    pub const fn state(&self) -> u32 {
        self.state
    }
}

/// Player balance with the original unsigned 32-bit wraparound.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Money(u32);

impl Money {
    /// Constructs a balance from its unsigned save or session value.
    pub const fn new(value: u32) -> Self {
        Self(value)
    }

    /// Returns the unsigned value for save and session boundaries.
    pub const fn get(self) -> u32 {
        self.0
    }

    /// Credits an amount modulo 2³².
    #[must_use]
    pub const fn wrapping_add(self, amount: u32) -> Self {
        Self(self.0.wrapping_add(amount))
    }

    /// Debits an amount modulo 2³².
    #[must_use]
    pub const fn wrapping_sub(self, amount: u32) -> Self {
        Self(self.0.wrapping_sub(amount))
    }
}

impl std::fmt::Display for Money {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}
