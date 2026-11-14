//! Integration tests of the `openosaka` binary and of the simulation driven by the original game's save, in one test
//! binary. The command-line modules run the installed binary in an isolated environment (`support`); `sim_original`
//! is tier 2 and reads the original game's save (`OPENOSAKA_ORIGINAL`). Each module carries its own feature gates.
mod cli;
mod compiled_out;
mod ending_click;
mod mcp;
mod mods_end_to_end;
mod replay;
mod sim_original;
mod support;
