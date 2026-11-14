//! Tier-2 simulation tests that read the original game's save (`OPENOSAKA_ORIGINAL`). They live in `openosaka-app` so
//! that `openosaka-sim`'s dev graph carries no importer or legacy-save codec.
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test helpers assert by panicking; clippy.toml exempts only #[test] bodies"
)]
mod appearance;
mod audio_events;
mod common;
mod controller;
mod ending;
mod ending_tv;
mod persistence;
mod shopping;
mod simulation;
mod sound_cues;
