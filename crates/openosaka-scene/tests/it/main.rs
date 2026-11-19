//! Integration tests of the scene: assets, camera, autonomous scene and reference inputs.
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test helpers assert by panicking; clippy.toml exempts only #[test] bodies"
)]
mod content;
mod fidelity;
mod item_models;
mod sdk_sincos;
mod support;
