//! The autonomous world: simulation, scene and the engine pass they share, plus the pass thread.

use std::sync::{Mutex, MutexGuard};

#[cfg(any(test, feature = "audit"))]
#[cfg(feature = "modern-visuals")]
pub(crate) mod audit;
mod autonomous;
mod build;
mod canvas;
mod diagnostics;
#[cfg(any(test, feature = "audit"))]
#[cfg(feature = "modern-physics")]
#[cfg(feature = "modern-visuals")]
mod dress_audit;
#[cfg(not(feature = "modern-visuals"))]
mod identity;
mod input;
#[cfg(feature = "modern-visuals")]
mod lighting;
mod passes;
mod physics;
mod presentation;
mod profile;
pub mod session;
mod shared;
#[cfg(test)]
mod tests;
#[cfg(feature = "modern-visuals")]
mod transition;
#[cfg(any(test, feature = "audit"))]
#[cfg(feature = "modern-visuals")]
mod transition_audit;
#[cfg(feature = "modern-visuals")]
mod visual;

pub use autonomous::Autonomous;
#[cfg(feature = "audio")]
pub use build::AudioSetup;
pub use build::{WorldInput, WorldSpec, with_world};
pub use canvas::{clip_mask, window_size, window_size_for};
pub use diagnostics::{headless, report};
pub use input::CameraPointer;
pub use openosaka_content::ClipMask;
pub use passes::{Interaction, modern_passes, snapshot};
pub use profile::install_profile_image;
pub use shared::{FinishOnUnwind, Frame, MenuCommand, MenuValues, Shared, Wake, end_passes};
#[cfg(feature = "modern-visuals")]
pub use shared::{MAX_BLEND_TICKS, PreviousFrame};

/// Index of the heading (rotation about the vertical axis) in a nine-word transform
/// `[translation x3, rotation x3, scale x3]`, as `Simulation::actor().instance` and pose scalars lay it out.
const HEADING: usize = 4;

/// Locks `mutex`, which guards `what`. A poisoned lock means another thread panicked while holding it; this thread
/// then panics too, so the original panic propagates (through [`end_passes`]) instead of continuing on half-updated state.
#[expect(clippy::expect_used, reason = "a poisoned lock means another thread already panicked; propagate that panic")]
fn lock<'a, T>(mutex: &'a Mutex<T>, what: &str) -> MutexGuard<'a, T> {
    mutex.lock().expect(what)
}
