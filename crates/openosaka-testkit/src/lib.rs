//! Helpers shared by the tests of the workspace; a dev-dependency only, nothing ships it.
//!
//! `scratch` owns the disposable directories under the system temp directory and the fixtures built once for every
//! test process of a run. `fixtures` reads the four directories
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
pub use scratch::{FixtureScratch, Scratch, cached, current_exe_key};
pub use ulps::{
    Layout, ORIGINAL_ULPS, assert_words_close_at_unit_scale, assert_words_close_to_original, close_at_scale,
    close_at_unit_scale, close_to_original, words_close_at_unit_scale, words_close_to_original,
};

/// Bitwise CRC-32/ISO-HDLC oracle for testing encoded envelopes and PNG chunks.
pub fn crc32_reference(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}
