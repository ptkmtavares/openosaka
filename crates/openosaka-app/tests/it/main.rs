//! Integration tests of the `openosaka` binary and of the simulation driven the way the app drives it, in one test binary.
//! The flat modules are tier 1: the command-line ones run the installed binary in an isolated environment (`support`).
//! `content` is tier 2 on the imported content (`OPENOSAKA_CONTENT`); `fidelity` compares with the original's captured
//! behavior. Each module carries its own feature gates.
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test helpers assert by panicking; clippy.toml exempts only #[test] bodies"
)]
mod assets;
mod cli;
mod compiled_out;
mod content;
mod diagnostics;
mod fidelity;
mod mcp;
mod mod_authoring;
mod mod_management;
mod native_save;
mod play;
mod replay;
mod saves;
mod support;
