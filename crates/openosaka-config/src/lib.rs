//! Project settings file, CLI primitives and the shared `Backend`/`Fit`/`Mode`/`Pacing` enums, used by every frontend.
//! Modules: `defaults` (the shipped constants), `options` (the shared enums), `settings` (the resolved settings and the
//! parser), `paths` (default locations and persistence), `keys` (the settings registry), `cli` (argument helpers),
//! `write` (settings writer). Depends on no other
//! `osaka-*` crate. Modern project settings. Not the original
//! 11-integer `tsu_han.cfg`; never written. `Settings::update` (see `write`) is the only writer of the modern file.
//!
//! The file is TOML in sections (`[paths]`, `[game]`, `[display]`, `[window]`, `[audio]`, `[modern]`, `[wallpaper]`,
//! `[controls]`, `[debug]`). Every setting is one [`keys::Key`] of the registry in `keys`: its name (`display.vsync`),
//! accepted values, default, documentation and the code that validates a value and moves
//! it between the file and [`Settings`]. The parser, the writer, `--set KEY=VALUE`, the generated default file
//! ([`default_settings_text`]) and the `config` commands all read that one table. Unknown sections, unknown keys,
//! duplicate keys and values of the wrong type are errors that name the key.
//!
//! `display.width` and `display.height` are set together or not at all. Relative `paths.*` values
//! resolve against the settings file's parent directory. `openosaka import` writes the original `tsu_han.cfg` values
//! into the keys; unset keys use the shipped `tsu_han.cfg` defaults.
//!
//! Precedence: defaults < file < `--set` < `--content` ([`Overrides`]). Default file:
//! `$XDG_CONFIG_HOME/openosaka/settings.toml`, else `$HOME/.config/openosaka/settings.toml` (Windows:
//! `%APPDATA%/OpenOsaka/settings.toml`); an absent default file means defaults, an explicit `--config` file must
//! exist for [`Settings::load`]. [`Settings::load_or_create`] (the game and the wallpaper) first writes
//! [`default_settings_text`], every key commented out with its default, to a file that does not exist yet, and never
//! overwrites one. A `settings.conf` of the old flat format is not read: it only produces a warning.

mod defaults;
mod error;
pub mod keys;
mod options;
mod paths;
mod settings;
mod write;

pub mod cli;
pub use defaults::{
    DEFAULT_AUDIO, DEFAULT_CAMERA_AUTO, DEFAULT_FIX_POSITION, DEFAULT_HIRAHIRA, DEFAULT_TOPMOST, DEFAULT_WINDOW_CONFIG,
    LOGICAL_VIEWPORT_HEIGHT, RENDER_SCALE_UNIT, window_mode_pairs,
};
pub use error::{Expectation, SettingsError};
pub use keys::default_settings_text;
pub use options::{Backend, Fit, Fullscreen, Mode, Pacing, TextureCompression, UiScale, VisualOptions};
pub use paths::{Persistence, PersistenceCli, default_path, default_state_dir};
pub use settings::{Overrides, Settings, defined_keys, old_format_warning, parse};
pub use write::{Change, Publication, SettingsWriteError};

#[cfg(test)]
mod tests;
