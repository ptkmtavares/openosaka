//! Tests that import or parse the original game (`OPENOSAKA_ORIGINAL`): the format parsers, the converters checked
//! against every original member, and the mod pipeline built on the imported base content.
mod anim;
mod content_anim;
mod content_model;
mod content_sound;
mod content_texture;
mod game;
mod hga_tga_boundaries;
mod hgm_boundaries;
mod legacy_save;
#[cfg(feature = "mods")]
mod mod_anim;
#[cfg(feature = "mods")]
mod mod_inputs;
#[cfg(feature = "mods")]
mod mod_models;
mod model;
#[cfg(feature = "mods")]
mod modpack;
mod save_item_boundaries;
mod selected_assets;
mod sound;
mod sound_pack;
mod texture;
mod ui;
