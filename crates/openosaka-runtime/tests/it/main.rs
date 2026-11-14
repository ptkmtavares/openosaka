//! Integration tests of the runtime: the `Session` driver and the content-cutover parity.
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    reason = "test helpers assert by panicking and report measurements; clippy.toml exempts only #[test] bodies"
)]
mod common;
mod content_cutover_parity;
#[cfg(feature = "modern-physics")]
mod counting_allocator;
mod session;
// Digests of the presented frames and their blends (the interpolation is a modern visual).
#[cfg(feature = "modern-visuals")]
mod presentation_digests;
// The secondary physics (hair and dress) are the modern physics.
#[cfg(feature = "modern-physics")]
mod secondary_physics;
mod session_debug;
// The presentation physics and transitions need the modern features.
#[cfg(any(feature = "modern-physics", feature = "modern-visuals"))]
mod visual_physics;

#[cfg(feature = "modern-physics")]
#[global_allocator]
static ALLOCATOR: counting_allocator::Counting = counting_allocator::Counting;
