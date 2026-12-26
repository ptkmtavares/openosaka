//! Integration tests of the content store, layers and patches.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "test helpers assert by panicking; clippy.toml exempts only #[test] bodies"
)]
mod content;
mod layers;
mod manifest;
mod model_contract;
mod native_save;
mod rig;
mod store;
mod support;
mod triangles;
