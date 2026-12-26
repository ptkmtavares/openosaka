//! Tier 2: tests that read the imported content (`OPENOSAKA_CONTENT`), some also a GPU adapter. The simulation tests start
//! from progressions built in code (`support::sim`), never from the original game's save.
mod cli;
mod jumps;
mod mcp;
#[cfg(feature = "mods")]
mod modding;
mod mods;
mod play;
mod replay;
mod sim;
