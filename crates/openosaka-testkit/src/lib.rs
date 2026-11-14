//! Helpers shared by the tests of the workspace; a dev-dependency only, nothing ships it.
//!
//! `scratch` owns the disposable directories under the system temp directory. `fixtures` reads the four directories
//! that tier-2 tests need (`OPENOSAKA_CONTENT`, `_ORIGINAL`, `_RUNTIME`, `_REVERSE`) and fails naming the variable
//! when one is missing. Depends on no other `openosaka-*` crate.
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test support: a missing fixture or scratch directory fails the test"
)]

mod fixtures;
mod scratch;

pub use fixtures::{content, fixture_root, original, reverse, runtime};
pub use scratch::Scratch;
