//! Mod pipeline behind `openosaka mod add|build|list`: a mod (folder or `.zip` with a `mod.toml`) is installed under
//! `mods/`, converted into the layer `mods/.built/<id>` the runtime reads, and listed in `mods/order.txt`.
//!
//! The game never converts a mod: it applies a layer only when `build.toml` says the source is unchanged. This module
//! is the only writer of that state. A mod's files are either already in a format the runtime reads (`models/*.glb`
//! written by `openosaka-import`, `anims/*.glb` carrying `OPENOSAKA_scalar_tracks`, `textures/*.ktx2`, `ui/*.ktx2`,
//! `sounds/*.opus`, and the model patches `models/<M>.rig.toml`, `models/<M>.meshes.glb` and
//! `models/<M>.materials.toml`) or an input
//! format converted here: images (PNG; [`convert_texture`]), sounds (WAV; [`convert_sound`]), glTF animations with
//! standard TRS channels ([`convert_animation`]) and models (glTF/GLB, whole or as a mesh patch; [`convert_model`]; the
//! `.bin` and images beside them are read by the model, not converted on their own). Room decorations use
//! `decor/<slug>.toml`; models written as text (`models/<NAME>.shapes.toml`) and particles
//! (`decor/<slug>.particles.toml`, `models/<NAME>.particles.toml`) are generated; rule files `rules/<name>.luau` run
//! with the game's rules and the layers before the mod. [`dump_clip`] and [`compile_clip`] turn a clip into an editable
//! JSON file and back; `anims/<Clip>.json` is compiled by [`build`] itself.
//! [`build`]'s dispatch table registers input formats. Documentation at the mod root (`README*`, `LICENSE*`,
//! `CREDITS*`, `*.md`, `*.txt`, `*.clip.json`) is ignored: part of the source hash, never converted or listed.

mod anim_in;
mod author;
mod build;
mod clip;
mod decor_in;
mod export;
mod generated;
mod install;
mod levels;
mod lint;
mod list;
mod merged;
mod model_in;
mod order;
mod particles;
mod places_in;
mod profile;
mod rules_in;
mod shader_in;
mod sound_in;
mod targets;
mod templates;
mod texture_in;
mod transaction;
mod wav_in;
mod wav_out;

pub use anim_in::convert_animation;
pub use author::{check, init, init_decor, init_rules, init_sound_event};
pub use build::{BuildOutcome, BuildReport, build};
pub use clip::{CompiledClip, DumpedClip, compile_clip, dump_clip};
pub use export::{Exported, export};
pub use install::{AddReport, RemovalReport, UpdateReport, add, archive_id, remove, update};
pub use list::{Conflict, ListReport, ListedMod, ListedResource, ModState, changed_sources, list};
pub use model_in::convert_model;
pub use order::{RelativeOrder, move_mod, set_enabled};
pub use profile::{apply_profile, export_profile};
pub use sound_in::convert_sound;
pub use targets::targets;
pub use templates::{init_behavior, init_item};
pub use texture_in::convert_texture;

use crate::ImportError;

/// A mod rejection: the message names the file and says why.
fn reject(message: impl Into<String>) -> ImportError {
    ImportError::Mod(message.into())
}
