//! Simulation contracts mirroring the original's logic, independent of rendering and platform APIs.
//!
//! Modules: `action`, `controller`, `scheduler` (selection and lifecycle), `actor`, `walk`, `root` (actors),
//! `callbacks`, `registry` (callback and entry tables), `world`, `date`, `simulation` (state), `shop`, `items`, `ending`,
//! `predicate`, `supplier`, `sound`, `audio_event`, `events` (what sounds and reactions wait for), `layer` (the original
//! and OpenOsaka layers, from `openosaka-rules`),
//! `declared` (the loaded rules and their declarations, from `openosaka-rules`), plus the clothing helpers and `Rng`.
//! Depends only on `openosaka-content`, `openosaka-core` and `openosaka-rules` (`openosaka-scene` is a dev-dependency for tests); must not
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
pub mod choice;
mod clothing;
pub mod controller;
pub mod counters;
pub mod date;
pub use date::Date;
pub mod ending;
pub mod events;
pub mod items;
pub use openosaka_rules::{declared, layer};
pub mod options;
pub use options::{ModOptions, OptionValue};
pub mod original;
pub mod predicate;
pub mod registry;
pub mod root;
pub mod scheduler;
mod script;
pub use script::Scalar as FactValue;
pub mod shop;
pub mod simulation;
pub mod sound;
pub mod supplier;
mod tables;
pub use tables::Tables;
pub mod walk;
pub mod world;
pub use clothing::{AppearanceNodeGate, AppearanceState, AppearanceTexture, choose_startup_clothing};
pub use original::{Money, Rng};

/// Original callback-ms to animation units, using literal word `3d75c28f`.
/// This conversion does not select a scheduler rate.
pub fn animation_delta(dt_ms: f32) -> f32 {
    dt_ms * crate::original::ANIMATION_DELTA_SCALE
}

/// Number of leading simulation callbacks whose incoming interval is replaced.
const STARTUP_CALLBACKS: u8 = 10;
/// Replacement interval for those callbacks: binary32 0x418547ae, about 16.66 ms.
const STARTUP_INTERVAL_MS: f32 = 16.66;
/// Milliseconds-to-seconds scale for the day clock: binary32 0x3a83126f, about 1.0e-3.
const DAY_CLOCK_MS_SCALE: f32 = 0.001;

/// Day-clock arithmetic for sampled original `007f` (24-bit, nearest) timing.
/// Verified against copied-source wrap cases and natural callback intervals.
/// Wider x87 precision, pause policy and scheduling are not supplied by this API.
pub fn advance_day_seconds_pc24(seconds: f32, ratio: f32, dt_ms: f32) -> f32 {
    let increment = (dt_ms * ratio) * DAY_CLOCK_MS_SCALE;
    let remainder = (seconds + increment) % crate::original::DAY_SECONDS;
    if remainder < 0.0 { remainder + crate::original::DAY_SECONDS } else { remainder }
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

    pub(crate) const fn from_routine(updates: u8) -> Option<Self> {
        if updates <= STARTUP_CALLBACKS { Some(Self { updates }) } else { None }
    }
}
