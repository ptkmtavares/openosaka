//! The autonomous world: simulation, scene and the engine pass they share, plus the pass thread.

use std::sync::{Mutex, MutexGuard};

pub(crate) mod audit;
mod autonomous;
mod build;
mod canvas;
mod console;
mod diagnostics;
mod dress_audit;
mod error;
mod input;
mod lighting;
mod passes;
mod physics;
mod presentation;
mod profile;
pub mod session;
mod shared;
#[cfg(test)]
mod tests;
mod transition;
mod transition_audit;
mod visual;

pub use autonomous::Autonomous;
#[cfg(feature = "audio")]
pub use build::AudioSetup;
pub use build::{WorldInput, WorldSpec, with_world};
pub use canvas::{CanvasError, clip_mask, window_size, window_size_for};
pub use console::Console;
pub use diagnostics::{headless, report};
pub use error::WorldError;
pub use input::CameraPointer;
pub use openosaka_content::ClipMask;
pub use passes::{Interaction, PASS_THREAD, modern_passes, snapshot};
pub use profile::{ProfileError, install_profile_image};
pub use shared::{CommandQueueError, FinishOnUnwind, Frame, MenuCommand, MenuValues, Shared, Wake, end_passes};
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
