//! One-time importer converting the original game's packs into open formats (GLB, KTX2, Ogg Opus). The only crate
//! that reads the original game (`source`: pack catalogs, `SourcePacks`, sound packs).
//! Depends only on `openosaka-core`, `openosaka-content` and, for the legacy save conversion, `openosaka-sim` (the item
//! registry); never on render, runtime, scene or any GPU/window code. The parsers of the original formats are its own
//! (`original`).
//!
//!
//! Media dependency decisions (validated by `tests/it/spike.rs`):
//! - KTX2 is written by this crate's own container code (Task 3). `basis-universal` 0.3 only emits `.basis` files
//!   (its C++ wrapper does not expose the KTX2 writer), so the raw 16-byte UASTC LDR 4x4 blocks are read from the
//!   `.basis` slices and wrapped in a KTX2 container (VK_FORMAT_UNDEFINED, UASTC DFD, linear, Zstd levels).
//!   UASTC is feasible: PSNR 47.9 dB on a corpus texture.
//! - `ktx2` 0.5 reads the container; `basisu` 0.1 (pure Rust) transcodes it to RGBA8 correctly, so the tests use
//!   `basisu` and the `basis-universal` transcoder is not needed.
//! - Opus: `opus` 0.4 (`opusic-sys` builds and statically links the bundled libopus with cmake). Ogg pages via `ogg`;
//!   48 kHz resampling via `rubato` 5 (`Fft`).
//! - Mod inputs (`modpack`, feature `mods`, decoders only): `png` 0.18 (the PNG decoder; no default features). `.wav` has an own strict
//!   parser. There is no Opus input decoder: a `.opus` mod sound is validated by `openosaka-content` and copied.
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
pub use sound::encode_opus;
pub use texture::{
    encode_lossless_r8, encode_lossless_r8_no_mips, encode_lossless_rgba, encode_lossless_rgba_no_mips, encode_texture,
};
pub use ui::import_ui;
pub use write::ContentWriter;
