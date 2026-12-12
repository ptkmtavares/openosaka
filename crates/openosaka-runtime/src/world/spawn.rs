//! The engine pass thread's entry point.

use std::io;
use std::thread::{Builder, Scope, ScopedJoinHandle};
use std::time::Instant;

use crate::background::{Background, Level};

use super::{PASS_THREAD, Shared, Wake, WorldError, WorldInput, modern_passes};

/// Starts the engine pass on its named thread, setting the thread's background policy (`level`) before building the
/// world. The thread runs [`modern_passes`] for `input` against `shared`: `wake` is how it tells the frontend the world
/// needs a redraw, `clock` is the instant the game clock starts from, and `capture_after` is the update after which
/// frames are captured (`None` captures none). The frontend must signal its result with [`super::end_passes`] before the
/// scope joins the thread.
pub fn spawn_passes<'scope, 'env, 'source: 'scope>(
    scope: &'scope Scope<'scope, 'env>,
    input: WorldInput<'source>,
    shared: &'scope Shared<'source>,
    wake: impl Fn(Wake) -> bool + Send + Sync + 'scope,
    clock: Instant,
    capture_after: Option<u64>,
    level: Level,
) -> io::Result<ScopedJoinHandle<'scope, Result<(), WorldError>>> {
    // The thread's events belong to the step that started it (`startup`, `replay`), so it enters that span.
    let span = tracing::Span::current();
    Builder::new().name(PASS_THREAD.into()).spawn_scoped(scope, move || {
        let _entered = span.entered();
        modern_passes(input, shared, &wake, clock, capture_after, Background::os(level))
    })
}
