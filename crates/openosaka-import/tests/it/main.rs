//! Integration tests of the importer: models, animations, sounds, textures, mod packs, the game reader and the
//! original-format parsers.
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test helpers assert by panicking; clippy.toml exempts only #[test] bodies"
)]
mod anim;
mod common;
mod content_anim;
mod content_model;
mod content_sound;
mod content_texture;
mod game;
#[cfg(feature = "mods")]
mod hostile;
mod legacy_save;
mod manifest;
#[cfg(feature = "mods")]
mod mod_anim;
#[cfg(feature = "mods")]
mod mod_inputs;
#[cfg(feature = "mods")]
mod mod_models;
mod model;
#[cfg(feature = "mods")]
mod modpack;
mod original;
mod sound;
mod sound_pack;
mod texture;
mod ui;
