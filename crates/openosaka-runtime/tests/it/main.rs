//! Integration tests of the runtime: the `Session` driver and the content-cutover parity.
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    reason = "test helpers assert by panicking and report measurements; clippy.toml exempts only #[test] bodies"
)]
mod common;
mod content_cutover_parity;
mod presented_frames;
mod session;
// The secondary physics (hair and dress) are the modern physics.
mod secondary_physics;
mod session_debug;
mod visual_physics;
