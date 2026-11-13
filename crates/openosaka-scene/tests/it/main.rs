//! Integration tests of the scene: assets, camera, autonomous scene and reference inputs.
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test helpers assert by panicking; clippy.toml exempts only #[test] bodies"
)]
mod autonomous_scene;
mod camera_manual;
mod camera_oracle;
mod common;
mod content_assets;
mod item_models;
#[cfg(feature = "reference")]
mod reference_inputs;
mod sdk_sincos;
