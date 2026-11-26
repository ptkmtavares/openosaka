//! Helpers shared by the tests of the workspace; a dev-dependency only, nothing ships it.
//!
//! `scratch` owns the disposable directories under the system temp directory. `fixtures` reads the four directories
//! that tier-2 tests need (`OPENOSAKA_CONTENT`, `_ORIGINAL`, `_RUNTIME`, `_REVERSE`) and fails naming the variable
//! when one is missing. `ulps` compares results with the words the original produced. Depends on no other
//! `openosaka-*` crate.
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test support: a missing fixture or scratch directory fails the test"
)]

mod fixtures;
mod scratch;
mod ulps;

pub use fixtures::{content, fixture_root, original, reverse, runtime};
pub use scratch::{FixtureScratch, Scratch};
pub use ulps::{
    ORIGINAL_ULPS, UNIT_SCALE_ULPS, assert_words_close_at_unit_scale, assert_words_close_to_original, close_at_scale,
    close_at_unit_scale, close_to_original, ulps_apart, words_close_at_unit_scale, words_close_to_original,
};
