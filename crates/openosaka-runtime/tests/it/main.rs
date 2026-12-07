//! Integration tests of the runtime: the `Session` driver and the content-cutover parity.
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    reason = "test helpers assert by panicking and report measurements; clippy.toml exempts only #[test] bodies"
)]
mod canvas;
mod content;
mod fidelity;
#[cfg(unix)]
mod persistence;
mod pointer;
mod session_names;
mod support;
