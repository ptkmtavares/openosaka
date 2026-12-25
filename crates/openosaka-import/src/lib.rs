//! One-time importer converting the original game's packs into open formats (GLB, KTX2, Ogg Opus). The only crate
//! that reads the original game (`source`: pack catalogs, `SourcePacks`, sound packs).
//! Depends only on `openosaka-core`, `openosaka-content` and, for the legacy save conversion, `openosaka-sim` (the item
//! registry); never on render, runtime, scene or any GPU/window code. The parsers of the original formats are its own
//! (`original`).
//!
//! KTX2 containers are written here around the UASTC blocks emitted by `basis-universal`; `ktx2` reads the
//! containers and `basisu` transcodes them. Opus uses the bundled libopus, `ogg` pages and `rubato` resampling.
//! Mod inputs use the PNG decoder and a strict WAV parser. Opus input is validated by `openosaka-content` and copied.
mod anim;
mod error;
mod game;
mod game_source;
pub use error::{ImportError, Result};
pub mod legacy_save;
mod manifest;
mod model;
#[cfg(feature = "mods")]
pub mod modpack;
/// Checked parsers for the original game's file formats (HGM, HGA, TGA, packs, PE resources, the legacy save).
pub mod original;
mod progress;
mod sound;
pub mod source;
mod texture;
mod ui;
mod vertex;
mod wav;
mod write;
pub use anim::group_to_glb;
pub use game::{ImportOutcome, import_game, is_within, model_names};
pub use game_source::GameSource;
pub use manifest::{ContentManifest, CursorEntry, Resource, SourceFile};
pub use model::model_to_glb;
pub use progress::Progress;
pub use sound::encode_opus;
pub use texture::{
    encode_lossless_r8, encode_lossless_r8_no_mips, encode_lossless_rgba, encode_lossless_rgba_no_mips, encode_texture,
};
pub use ui::import_ui;
pub use write::ContentWriter;
