//! Integration tests of the content store, layers and patches.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "test helpers assert by panicking; clippy.toml exempts only #[test] bodies"
)]
mod common;
mod layers;
mod native_save;
mod patch;
mod store;
mod support;
