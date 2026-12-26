//! Integration tests of the importer: models, animations, sounds, textures, mod packs, the game reader and the
//! original-format parsers. Tests that need the original game live in `original/`.
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test helpers assert by panicking; clippy.toml exempts only #[test] bodies"
)]
mod anim;
mod content_model;
mod game;
mod game_source;
mod hga_tga_boundaries;
mod hgm_boundaries;
#[cfg(feature = "mods")]
mod hostile;
mod legacy_save;
mod manifest;
#[cfg(feature = "mods")]
mod mod_anim;
#[cfg(feature = "mods")]
mod mod_generated;
#[cfg(feature = "mods")]
mod mod_input_pipeline;
#[cfg(feature = "mods")]
mod mod_inputs;
#[cfg(feature = "mods")]
mod mod_management;
#[cfg(feature = "mods")]
mod mod_models;
#[cfg(feature = "mods")]
mod mod_profile;
#[cfg(feature = "mods")]
mod mod_rules;
#[cfg(feature = "mods")]
mod mod_shaders;
#[cfg(feature = "mods")]
mod modpack;
mod original;
mod save_item_boundaries;
mod selected_assets;
mod sound;
mod support;
mod texture;
mod ui;
