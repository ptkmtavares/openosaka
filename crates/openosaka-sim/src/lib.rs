//! Verified simulation contracts, independent of rendering and platform APIs; bit-exact with the original.
//!
//! Modules: `action`, `controller`, `scheduler` (selection and lifecycle), `actor`, `walk`, `root` (actors),
//! `callbacks`, `registry` (callback and entry tables), `world`, `simulation` (state), `shop`, `items`, `ending`,
//! `predicate`, `supplier`, `sound`, `audio_event`, plus the clothing helpers and `Rng`.
//! Depends only on `openosaka-content` and `openosaka-core` (`openosaka-scene` is a dev-dependency for tests); must not
//! depend on `openosaka-render`, `openosaka-runtime`, `openosaka-audio`, `openosaka-config` or any platform crate.
//!
//! RNG sequence and startup values were checked against a live run of the original.
//! The startup clock override was checked against the original's clock boundary.
//! Selection/expansion (`action`), controller lifecycle (`controller`), actor state and clip/walk
//! objects (`actor`, `walk`, `root`) follow the original's controller lifecycle.
//! The TV shop and receiver side effects follow the original's shopping scene.
pub mod action;
pub mod audio_event;
pub use audio_event::AudioEvent;
pub mod actor;
pub mod callbacks;
mod clothing;
pub mod controller;
pub mod ending;
pub mod items;
pub mod predicate;
pub mod registry;
pub mod root;
pub mod scheduler;
/// Shop: TV shop state machine and dial.
pub mod shop;
pub mod simulation;
pub mod sound;
pub mod supplier;
pub mod walk;
pub mod world;
pub use clothing::{AppearanceNodeGate, AppearanceState, AppearanceTexture, choose_startup_clothing};

/// Original callback-ms to animation units, using literal word `3d75c28f`.
/// This conversion does not select a scheduler rate.
pub fn animation_delta(dt_ms: f32) -> f32 {
    dt_ms * ANIMATION_DELTA_SCALE
}

/// Seconds in the 24-hour day clock; the day clock wraps at this value.
const DAY_SECONDS: f32 = 86400.0;
/// Multiplier of the original linear congruential generator (214013).
const LCG_MULTIPLIER: u32 = 0x343fd;
/// Increment of the original linear congruential generator (2531011).
const LCG_INCREMENT: u32 = 0x269ec3;
/// Number of leading simulation callbacks whose incoming interval is replaced.
const STARTUP_CALLBACKS: u8 = 10;
/// Replacement interval for those callbacks: binary32 0x418547ae, about 16.66 ms.
const STARTUP_INTERVAL_MS: f32 = f32::from_bits(0x4185_47ae);
/// Milliseconds-to-seconds scale for the day clock: binary32 0x3a83126f, about 1.0e-3.
const DAY_CLOCK_MS_SCALE: f32 = f32::from_bits(0x3a83_126f);
/// Scale from callback `dt` to animation time: binary32 0x3d75c28f, about 0.06.
const ANIMATION_DELTA_SCALE: f32 = f32::from_bits(0x3d75_c28f);

/// Day-clock arithmetic for sampled original `007f` (24-bit, nearest) timing.
/// Verified against copied-source wrap cases and natural callback intervals.
/// Wider x87 precision, pause policy and scheduling are not supplied by this API.
pub fn advance_day_seconds_pc24(seconds: f32, ratio: f32, dt_ms: f32) -> f32 {
    let increment = (dt_ms * ratio) * DAY_CLOCK_MS_SCALE;
    let remainder = (seconds + increment) % DAY_SECONDS;
    if remainder < 0.0 { remainder + DAY_SECONDS } else { remainder }
}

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

/// Original first-ten-callback override, before downstream pause/zero-dt gates.
/// Call once per simulation callback, never per presentation request.
#[derive(Debug, Default)]
pub struct StartupTiming {
    updates: u8,
}

impl StartupTiming {
    /// Starts before the first simulation callback.
    pub const fn new() -> Self {
        Self { updates: 0 }
    }

    /// Replaces the first ten incoming intervals with the original binary32 literal.
    /// This is not a scheduler or a complete effective-dt/pause policy.
    pub fn effective_dt_ms(&mut self, incoming_ms: f32) -> f32 {
        if self.updates < STARTUP_CALLBACKS {
            self.updates += 1;
            STARTUP_INTERVAL_MS
        } else {
            incoming_ms
        }
    }

    /// Counts startup overrides, saturating at ten.
    pub const fn updates(&self) -> u8 {
        self.updates
    }
}
