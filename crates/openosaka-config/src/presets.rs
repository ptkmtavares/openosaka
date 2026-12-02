//! Presets: named groups of settings applied together.
//!
//! A preset is a partial settings file: the same TOML sections and keys as `settings.toml`, listing only the keys it
//! sets, each checked by the registry (`keys`). Two presets are built in: `original` (the original game's pacing and
//! presentation) and `default` (every key of `original` back to its shipped default, so it undoes it). The user's
//! presets are the files `presets/NAME.toml` next to the settings file; their names may not be the built-in ones.
//!
//! A preset reaches a run in two ways: `--preset NAME` applies it over the file and under `--set`
//! ([`Settings::with_overrides`]), and `openosaka config preset apply NAME` writes its keys into the settings file in one
//! publication ([`Preset::write`]). A relative path in a preset resolves against the settings file's directory in both.
//!
//! The user's presets are made from a snapshot of settings ([`Preset::from_changed`], [`Preset::from_keys`]) or a copy
//! of another preset ([`Preset::copied_as`]), written by [`create_file`] and removed by [`delete_file`].

use std::ffi::OsStr;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use toml::Value;

use crate::error::SettingsError;
use crate::keys::{self, Key};
use crate::names;
use crate::settings::keyed_values;
use crate::write::{self, Change, Publication, SettingsWriteError};
use crate::{Address, Mode, Settings};

/// The directory of the user's presets, inside the settings file's directory.
pub const DIR: &str = "presets";
/// Extension of a preset file.
const EXTENSION: &str = "toml";
/// The built-in preset that puts every key of [`ORIGINAL`] back to its default.
const DEFAULT: &str = "default";
/// The built-in preset with the original game's pacing and presentation.
const ORIGINAL: &str = "original";
/// Built-in presets, in listing order.
const BUILT_IN: [&str; 2] = [DEFAULT, ORIGINAL];
/// The section of the settings that [`from_changed`](Preset::from_changed) never captures: every path is relative to
/// the settings file of the computer it was written on. Source: the registry documentation of `paths.content`,
/// `paths.mods` and `paths.saves`.
const MACHINE_SECTION: &str = "paths";
/// The other settings that [`from_changed`](Preset::from_changed) never captures: `game.seed` repeats one run,
/// `game.initialize` reverts itself after one start, `game.save` names the one save the player plays, `app.mode`
/// picks the frontend of one run and `wallpaper.output` names an output of one computer. Source: the registry
/// documentation of `game.seed`, `game.initialize`, `game.save`, `app.mode` and `wallpaper.output`.
const MACHINE_KEYS: [&str; 5] = ["game.seed", "game.initialize", "game.save", "app.mode", "wallpaper.output"];
/// The key of the startup image, whose value is a path.
const SPLASH_KEY: &str = "window.splash";
/// The two keys of the window size, which are set together or not at all.
const WIDTH_KEY: &str = "window.width";
const HEIGHT_KEY: &str = "window.height";

/// The keys of the `original` preset. It sets only what changes how the game is paced and drawn; machine settings
/// (paths, backend, window, audio, controls) and the original's own menu choices stay the player's. Original pacing
/// binds the game speed to the frame rate, so the frame rate must be the original's 60 updates per second on any display:
/// `frame.max_fps` is 60 and `frame.present_mode` is `immediate`, because a window that waits for the display follows
/// its refresh rate (50 Hz would run the game slow) and only the internal limiter holds a fixed 60. The game refuses to
/// start with a speed other than 1, so `game.speed` is set too. `game.autobuy` and `modern.interpolation` are off
/// because the original had neither, and `game.hidden_content` because the original never used the content it stores;
/// interpolation only matters under modern pacing, and the preset leaves every `modern.*` key off together. The
/// brightness, grading, upscale-filter, sharpen, antialiasing and post-process anti-aliasing keys return the picture to
/// the original's unadjusted frames. `drag.window_move` is on because the original moved the window with a drag outside
/// the camera's circle.
/// Source: `VisualOptions::original`, the `Pacing::Original` speed check of `simulate`, and the registry documentation
/// of `game.pacing`, `frame.max_fps`, `display.fit`, `display.ui_scale`, `graphics.render_scale`, `graphics.mipmaps`,
/// `graphics.texture_compression`, `graphics.antialiasing`, `graphics.post_aa`, `graphics.upscale_filter`,
/// `graphics.sharpen`, `color.brightness`, `color.gamma`, `color.contrast`, `color.saturation`, `window.splash`,
/// `window.startup_hud_ms` and `drag.window_move` (`00459bf0`, as `cursor.rs` of the app transcribes it).
const ORIGINAL_TEXT: &str = r#"
[game]
pacing = "original"
speed = 1.0
autobuy = false
hidden_content = false

[display]
fit = "letterbox"
ui_scale = "original"

[graphics]
mipmaps = false
texture_compression = "off"
antialiasing = "off"
post_aa = "off"
render_scale = 1.0
upscale_filter = "linear"
sharpen = 0

[color]
brightness = 100
ui_brightness = 100
gamma = 1.0
contrast = 100
saturation = 100

[frame]
max_fps = 60
present_mode = "immediate"

[window]
splash = "original"
startup_hud_ms = 5000

[drag]
window_move = true

[modern]
smooth_transitions = false
smooth_lighting = false
secondary_physics = false
interpolation = false
"#;

/// How an entry reaches the settings file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Assignment {
    /// The key gets the value: an uncommented `key = value` line.
    Set,
    /// The key goes back to its default: its line is commented out again.
    Reset,
}

#[derive(Debug, Clone)]
struct Entry {
    key: &'static Key,
    /// The frontend whose table holds the value (`[wallpaper.controls]`); `None` is the shared table.
    mode: Option<Mode>,
    /// The value the key takes in a run; for a [`Assignment::Reset`] its default.
    value: Value,
    assignment: Assignment,
}

impl Entry {
    fn address(&self) -> Address {
        Address { mode: self.mode, key: self.key }
    }
}

/// A named group of settings; [`load`] makes one.
#[derive(Debug, Clone)]
pub struct Preset {
    name: String,
    entries: Vec<Entry>,
}

impl Preset {
    /// The preset's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The settings the preset states with their values, in file order (the shared ones, then those of each frontend's
    /// tables); for a built-in `default`, their defaults.
    pub fn entries(&self) -> impl Iterator<Item = (Address, &Value)> {
        self.entries.iter().map(|entry| (entry.address(), &entry.value))
    }

    /// Sets the preset's values in `settings`, the shared ones first and then those of the tables of the frontend of
    /// `settings`; relative paths resolve against `base`. The cross-key rules are checked by the caller once every
    /// override is in.
    pub(crate) fn apply(&self, settings: &mut Settings, base: &Path) -> Result<(), SettingsError> {
        settings.apply_layer(self.entries.iter().map(|entry| (entry.address(), &entry.value)), base)
    }

    /// Writes the preset into the settings file of `settings` in one publication, so a rejected key leaves the file
    /// as it was ([`Settings::update`]): the keys are set, and a built-in `default` comments them out again.
    pub fn write(&self, settings: &Settings, protected: &[PathBuf]) -> Result<Settings, SettingsWriteError> {
        let names: Vec<String> = self.entries.iter().map(|entry| entry.address().name()).collect();
        let texts: Vec<String> = self.entries.iter().map(|entry| command_line_text(&entry.value)).collect();
        let changes: Vec<Change<'_>> = self
            .entries
            .iter()
            .zip(names.iter().zip(&texts))
            .map(|(entry, (name, text))| match entry.assignment {
                Assignment::Set => Change::Set(name, text),
                Assignment::Reset => Change::Reset(name),
            })
            .collect();
        settings.update(&changes, protected)
    }

    /// A preset named `name` with exactly `keys`, each at its value in `settings`. Naming a key that has no value
    /// (`game.seed` unset) is an error; naming one twice counts once.
    pub fn from_keys(name: &str, settings: &Settings, keys: &[&'static Key]) -> Result<Preset, SettingsError> {
        let mut entries: Vec<Entry> = Vec::new();
        for &key in keys {
            if entries.iter().any(|entry| std::ptr::eq(entry.key, key)) {
                continue;
            }
            let value = key.get(settings).ok_or(SettingsError::PresetKeyUnset { key: key.name })?;
            let value = relative_to_settings(key, value, settings);
            entries.push(Entry { key, mode: None, value, assignment: Assignment::Set });
        }
        user_preset(name, entries)
    }

    /// A preset named `name` with the `changed` keys of `settings` that do not belong to the machine, and the keys that
    /// were left out for that.
    pub fn from_changed(
        name: &str,
        settings: &Settings,
        changed: &[&'static Key],
    ) -> Result<(Preset, Vec<&'static Key>), SettingsError> {
        let (left_out, kept): (Vec<&'static Key>, Vec<&'static Key>) =
            changed.iter().copied().partition(|key| is_machine_key(key));
        Ok((Self::from_keys(name, settings, &kept)?, left_out))
    }

    /// A user preset named `name` with the keys and values of this one; a built-in `default` copies as its default
    /// values.
    pub fn copied_as(&self, name: &str) -> Result<Preset, SettingsError> {
        let entries = self.entries.iter().map(|entry| Entry { assignment: Assignment::Set, ..entry.clone() }).collect();
        user_preset(name, entries)
    }

    /// The text of the preset file: sections and keys of the settings file, in its order.
    pub fn to_toml(&self) -> String {
        let name = &self.name;
        let mut text = format!(
            "# Preset `{name}`, made by `openosaka config preset create`.\n# Use it with `--preset {name}` or `openosaka config preset apply {name}`.\n"
        );
        let mut table = String::new();
        for entry in &self.entries {
            let address = entry.address();
            if address.table() != table {
                table = address.table();
                text.push_str(&format!("\n[{table}]\n"));
            }
            text.push_str(&format!("{} = {}\n", entry.key.short_name(), entry.value));
        }
        text
    }
}

/// A value as `--set` and the writer take it: a string unquoted, anything else as its TOML text.
fn command_line_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// Whether `name` is a built-in preset.
pub fn is_built_in(name: &str) -> bool {
    BUILT_IN.contains(&name)
}

/// Whether `name` can name a preset: lowercase ASCII letters, digits, `-` and `_`, starting with a letter or digit, and
/// not a Windows device name. It is then a file stem on every platform and never a path or an option.
pub(crate) fn check_name(name: &str) -> Result<(), SettingsError> {
    if names::is_name(name) { Ok(()) } else { Err(SettingsError::BadPresetName { name: name.to_owned() }) }
}

/// The preset `name`: a built-in one, else the file `name.toml` of `dir` (the settings' presets directory).
pub fn load(name: &str, dir: &Path) -> Result<Preset, SettingsError> {
    check_name(name)?;
    if let Some(preset) = built_in(name) {
        return Ok(preset);
    }
    let path = file_path(dir, name);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(SettingsError::UnknownPreset { name: name.to_owned(), available: available(dir) });
        }
        Err(source) => return Err(SettingsError::PresetUnreadable { path, source }),
    };
    parse(name, &text).map_err(|source| SettingsError::PresetFile { path, source: Box::new(source) })
}

/// Why a `.toml` file of the presets directory is not a preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IgnoredReason {
    /// Its name is a built-in preset, which always wins.
    BuiltIn,
    /// Its name cannot name a preset: lowercase ASCII letters, digits, `-` and `_` only, starting with a letter or digit,
    /// and not a Windows device name.
    InvalidName,
}

/// A `.toml` file of the presets directory that no preset name can reach.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ignored {
    /// The file.
    pub path: PathBuf,
    /// Why it is not read.
    pub reason: IgnoredReason,
}

/// What a presets directory holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    /// The presets that exist: the built-in ones, then the files of the directory by name.
    pub names: Vec<String>,
    /// The `.toml` files that are not presets, by path.
    pub ignored: Vec<Ignored>,
}

/// The presets of `dir`: the built-in ones, then its `.toml` files by name, and the `.toml` files whose name cannot
/// reach a preset. A directory that does not exist holds none; a directory entry named like a file is not listed.
pub fn list(dir: &Path) -> Result<Listing, SettingsError> {
    let mut names: Vec<String> = BUILT_IN.iter().map(|name| (*name).to_owned()).collect();
    let unreadable = |path: &Path, source| SettingsError::PresetUnreadable { path: path.to_owned(), source };
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Listing { names, ignored: Vec::new() }),
        Err(source) => return Err(unreadable(dir, source)),
    };
    let (mut user, mut ignored) = (Vec::new(), Vec::new());
    for entry in entries {
        let path = entry.map_err(|source| unreadable(dir, source))?.path();
        let Some(stem) = path.file_stem().and_then(OsStr::to_str) else { continue };
        if path.extension() != Some(OsStr::new(EXTENSION)) || !path.is_file() {
            continue;
        }
        if is_built_in(stem) {
            ignored.push(Ignored { path, reason: IgnoredReason::BuiltIn });
        } else if check_name(stem).is_err() {
            ignored.push(Ignored { path, reason: IgnoredReason::InvalidName });
        } else {
            user.push(stem.to_owned());
        }
    }
    user.sort();
    ignored.sort_by(|a, b| a.path.cmp(&b.path));
    names.extend(user);
    Ok(Listing { names, ignored })
}

/// The preset a file holds: every key checked by the registry, in registry order.
fn parse(name: &str, text: &str) -> Result<Preset, SettingsError> {
    let table = text.parse::<toml::Table>().map_err(SettingsError::Syntax)?;
    let mut entries = Vec::new();
    for (address, value) in keyed_values(&table)? {
        address.key.check(value)?;
        entries.push(Entry { key: address.key, mode: address.mode, value: value.clone(), assignment: Assignment::Set });
    }
    registry_order(&mut entries);
    Ok(Preset { name: name.to_owned(), entries })
}

/// The file of the user preset `name` in `dir`.
fn file_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.{EXTENSION}"))
}

/// Entries in the order of the registry, which is the order of the settings file.
fn registry_order(entries: &mut [Entry]) {
    entries.sort_by_key(|entry| {
        let frontend = entry.mode.and_then(|mode| Mode::ALL.iter().position(|candidate| *candidate == mode));
        (frontend, keys::keys().position(|key| std::ptr::eq(key, entry.key)))
    });
}

/// The names an "unknown preset" message lists. A directory that cannot be read only shortens the list; `list`
/// reports it.
fn available(dir: &Path) -> Vec<String> {
    list(dir).map_or_else(|_| BUILT_IN.iter().map(|name| (*name).to_owned()).collect(), |listing| listing.names)
}

/// The built-in preset `name`.
#[expect(clippy::expect_used, reason = "ORIGINAL_TEXT is a constant that the unit tests parse")]
fn built_in(name: &str) -> Option<Preset> {
    let original = || parse(ORIGINAL, ORIGINAL_TEXT).expect("the built-in original preset is valid");
    match name {
        ORIGINAL => Some(original()),
        DEFAULT => {
            let entries = original()
                .entries
                .into_iter()
                .filter_map(|entry| {
                    let value = entry.key.default_value()?;
                    Some(Entry { value, assignment: Assignment::Reset, ..entry })
                })
                .collect();
            Some(Preset { name: DEFAULT.to_owned(), entries })
        }
        _ => None,
    }
}

/// Whether `key` belongs to the machine and not to a way of playing.
fn is_machine_key(key: &Key) -> bool {
    key.section() == MACHINE_SECTION || MACHINE_KEYS.contains(&key.name)
}

/// The value of a path setting as the user wrote it: the settings parser joins a relative path with the settings file's
/// directory, and a preset is joined again when it is used, so the directory is taken off. A path outside it stays as
/// it is.
fn relative_to_settings(key: &Key, value: Value, settings: &Settings) -> Value {
    let is_path = key.section() == MACHINE_SECTION || key.name == SPLASH_KEY;
    let relative = match (&value, settings.config_dir()) {
        (Value::String(text), Some(dir)) if is_path => Path::new(text).strip_prefix(dir).ok().map(Path::to_owned),
        _ => None,
    };
    relative.map_or(value, |path| Value::String(path.to_string_lossy().into_owned()))
}

/// A user preset: a name that can be one, and at least one setting.
fn user_preset(name: &str, mut entries: Vec<Entry>) -> Result<Preset, SettingsError> {
    check_name(name)?;
    if is_built_in(name) {
        return Err(SettingsError::BuiltInPreset { name: name.to_owned() });
    }
    if entries.is_empty() {
        return Err(SettingsError::EmptyPreset);
    }
    // The size is one setting in two keys: half of it would stop every run that uses the preset.
    let sets = |wanted: &str| entries.iter().any(|entry| entry.key.name == wanted);
    if sets(WIDTH_KEY) != sets(HEIGHT_KEY) {
        return Err(SettingsError::SizeNotPaired);
    }
    registry_order(&mut entries);
    Ok(Preset { name: name.to_owned(), entries })
}

/// Why a preset file could not be made or removed.
#[derive(Debug)]
pub enum PresetFileError {
    /// The name, the content or the preset asked for is not acceptable.
    Preset(SettingsError),
    /// The preset file exists and the request did not ask to replace it.
    Exists {
        /// The file.
        path: PathBuf,
    },
    /// The path was refused or an I/O step failed; nothing half-written is left.
    Write(SettingsWriteError),
}

impl fmt::Display for PresetFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Preset(error) => error.fmt(f),
            Self::Exists { path } => {
                write!(f, "preset file {} already exists; --force replaces it", path.display())
            }
            Self::Write(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for PresetFileError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Preset(error) => Some(error),
            Self::Write(error) => Some(error),
            Self::Exists { .. } => None,
        }
    }
}

impl From<SettingsError> for PresetFileError {
    fn from(error: SettingsError) -> Self {
        Self::Preset(error)
    }
}

impl From<SettingsWriteError> for PresetFileError {
    fn from(error: SettingsWriteError) -> Self {
        Self::Write(error)
    }
}

fn io_failure(path: &Path, operation: &'static str, error: io::Error) -> SettingsWriteError {
    SettingsWriteError::Io { path: path.to_owned(), operation, error, publication: Publication::NotPublished }
}

/// Writes `preset` as `NAME.toml` in `dir`, creating the directory, and returns the file. An existing file is an error
/// unless `replace`, which swaps it in whole. `protected` are the roots (content, original game) the file may not be
/// inside, as for the settings file.
pub fn create_file(
    preset: &Preset,
    dir: &Path,
    replace: bool,
    protected: &[PathBuf],
) -> Result<PathBuf, PresetFileError> {
    let path = file_path(dir, preset.name());
    let text = preset.to_toml();
    // What is written has to load back; a file that does not is never left behind.
    parse(preset.name(), &text)
        .map_err(|source| SettingsError::PresetFile { path: path.clone(), source: Box::new(source) })?;
    let dest = write::resolve(&path, protected)?;
    let parent = dest.parent().unwrap_or(Path::new(""));
    fs::create_dir_all(parent).map_err(|error| io_failure(parent, "create directory", error))?;
    let existing = fs::symlink_metadata(&dest).is_ok();
    if existing && !replace {
        return Err(PresetFileError::Exists { path: dest });
    }
    // The settings writer's own stage and publication: a unique staged file, fully written and synced, then swapped in or
    // linked in without replacing, so a reader never sees half a preset and a file that appeared meanwhile is kept.
    let file_name = dest.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let staged = write::stage(parent, &file_name, text.as_bytes(), &dest, existing)?;
    match write::publish(&staged, &dest, existing) {
        Ok(()) => Ok(dest),
        Err(SettingsWriteError::Conflict { path }) => Err(PresetFileError::Exists { path }),
        Err(error) => Err(error.into()),
    }
}

/// The file of the user preset `name` in `dir`: the name must be one a user preset can have and the file must exist.
pub fn user_path(name: &str, dir: &Path) -> Result<PathBuf, SettingsError> {
    check_name(name)?;
    if is_built_in(name) {
        return Err(SettingsError::BuiltInPreset { name: name.to_owned() });
    }
    let path = file_path(dir, name);
    match fs::symlink_metadata(&path) {
        Ok(_) => Ok(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Err(SettingsError::UnknownPreset { name: name.to_owned(), available: available(dir) })
        }
        Err(source) => Err(SettingsError::PresetUnreadable { path, source }),
    }
}

/// Removes the user preset `name` of `dir` and returns its file; the settings file is not touched.
pub fn delete_file(name: &str, dir: &Path, protected: &[PathBuf]) -> Result<PathBuf, PresetFileError> {
    let dest = write::resolve(&user_path(name, dir)?, protected)?;
    fs::remove_file(&dest).map_err(|error| io_failure(&dest, "delete", error))?;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Fit, Overrides, Pacing, PresentMode, SplashSource, UiScale, default_settings_text, defined_keys};

    fn applied(preset: &str, dir: &Path) -> Settings {
        let mut settings = Settings::default();
        load(preset, dir).unwrap().apply(&mut settings, Path::new("/cfg")).unwrap();
        settings
    }

    /// `original` sets the original pacing and presentation; `default` sets the same keys back, so applying both
    /// leaves the shipped configuration.
    #[test]
    fn original_sets_the_original_game_and_default_undoes_it() {
        let none = Path::new("/no/presets");
        let original = applied(ORIGINAL, none);
        assert_eq!(
            (
                original.pacing,
                original.visual.ui_scale,
                original.fit,
                original.window.splash.clone(),
                original.interpolation
            ),
            (Pacing::Original, UiScale::Original, Fit::Letterbox, SplashSource::Original, false)
        );
        assert!(
            !original.visual.smooth_transitions && !original.visual.secondary_physics && !original.graphics.mipmaps
        );
        assert!(!original.hidden_content, "the original never used the content it stores");
        assert!(original.drag.window_move && !Settings::default().drag.window_move, "the original moved the window");
        assert_eq!(
            (original.frame.max_fps, original.frame.present_mode),
            (Some(60), PresentMode::Immediate),
            "original pacing needs the 60 fps limiter, not the display's refresh rate"
        );
        assert_ne!(original, Settings::default());

        let mut back = original;
        load(DEFAULT, none).unwrap().apply(&mut back, Path::new("/cfg")).unwrap();
        assert_eq!(back, Settings::default());

        let keys_of = |name: &str| -> Vec<&str> {
            load(name, none).unwrap().entries().map(|(address, _)| address.key.name).collect()
        };
        assert_eq!(keys_of(DEFAULT), keys_of(ORIGINAL));
    }

    #[test]
    fn names_are_lowercase_words_that_cannot_be_a_path_or_an_option() {
        for ok in ["original", "my-preset_2", "9lives", "a", "console", "com10", "lpt0"] {
            assert!(check_name(ok).is_ok(), "{ok}");
        }
        for bad in
            ["", "Original", "-x", "_x", "a b", "a/b", "../x", "a.toml", "é", "a\\b", "con", "nul", "com1", "lpt9"]
        {
            assert!(matches!(check_name(bad), Err(SettingsError::BadPresetName { .. })), "{bad:?} should be refused");
        }
    }

    #[test]
    fn user_presets_are_files_next_to_the_settings_and_built_ins_cannot_be_shadowed() {
        let scratch = openosaka_testkit::Scratch::new("presets-files");
        let dir = scratch.join("presets");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("quiet.toml"), "[audio]\nvolume = 30\nenabled = true\n").unwrap();
        std::fs::write(dir.join("loud.toml"), "[audio]\nvolume = 100\n").unwrap();
        std::fs::write(dir.join("original.toml"), "[audio]\nvolume = 1\n").unwrap();
        std::fs::write(dir.join("Bad Name.toml"), "").unwrap();
        std::fs::write(dir.join("notes.txt"), "").unwrap();
        std::fs::create_dir(dir.join("folder.toml")).unwrap();

        let listing = list(&dir).unwrap();
        assert_eq!(listing.names, ["default", "original", "loud", "quiet"]);
        assert_eq!(
            listing.ignored,
            [
                Ignored { path: dir.join("Bad Name.toml"), reason: IgnoredReason::InvalidName },
                Ignored { path: dir.join("original.toml"), reason: IgnoredReason::BuiltIn },
            ]
        );
        let absent = list(&scratch.join("absent")).unwrap();
        assert_eq!((absent.names, absent.ignored), (vec!["default".to_owned(), "original".to_owned()], vec![]));
        assert_eq!(applied("quiet", &dir).volume, 30);
        assert_eq!(applied(ORIGINAL, &dir).volume, Settings::default().volume, "the built-in preset wins");
        assert!(is_built_in("original") && !is_built_in("quiet"));
    }

    #[test]
    fn a_preset_that_does_not_exist_or_does_not_parse_says_what_is_wrong() {
        let scratch = openosaka_testkit::Scratch::new("presets-errors");
        let dir = scratch.join("presets");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("mine.toml"), "").unwrap();
        let refused = |name: &str| load(name, &dir).unwrap_err().to_string();
        assert_eq!(refused("nope"), "unknown preset `nope`; presets: default, original, mine");
        assert!(refused("../x").contains("is not a preset name"));
        for (text, message) in [
            ("[graphics]\nbackend = \"metal\"\n", "`graphics.backend` must be"),
            ("[display]\nnope = 1\n", "unknown key `display.nope`"),
            ("[nowhere]\nx = 1\n", "unknown section [nowhere]"),
            ("volume = 1\n", "top-level key `volume`"),
            ("[audio\n", ""),
        ] {
            std::fs::write(dir.join("bad.toml"), text).unwrap();
            let error = refused("bad");
            assert!(
                error.starts_with(&format!("preset file {}", dir.join("bad.toml").display()))
                    && error.contains(message),
                "{text:?}: {error}"
            );
        }
    }

    /// Defaults < file < preset < `--set` < `--content`; relative paths of a preset resolve against the settings file.
    #[test]
    fn a_preset_wins_over_the_file_and_loses_to_set() {
        let scratch = openosaka_testkit::Scratch::new("presets-precedence");
        let config = scratch.join("settings.toml");
        std::fs::write(
            &config,
            "[display]\nui_scale = \"proportional\"\nfit = \"letterbox\"\n[frame]\npresent_mode = \"mailbox\"\n[audio]\nvolume = 20\n[game]\nspeed = 2\n",
        )
        .unwrap();
        std::fs::create_dir(scratch.join("presets")).unwrap();
        std::fs::write(scratch.join("presets/art.toml"), "[window]\nsplash = \"art/s.png\"\n").unwrap();
        let file = Settings::load(Some(&config), None).unwrap();
        let with = |preset: &str, set: &[(&str, &str)]| {
            file.clone()
                .with_overrides(&Overrides {
                    preset: Some(preset.to_owned()),
                    set: set.iter().map(|(key, text)| ((*key).to_owned(), (*text).to_owned())).collect(),
                    ..Overrides::default()
                })
                .unwrap()
        };

        let original = with(ORIGINAL, &[("game.pacing", "modern")]);
        assert_eq!(original.visual.ui_scale, UiScale::Original, "the preset wins over the file");
        assert_eq!(original.pacing, Pacing::Modern, "--set wins over the preset");
        assert_eq!(
            (original.volume, original.frame.present_mode),
            (20, PresentMode::Immediate),
            "keys the preset does not name stay the file's"
        );
        assert_eq!(original.speed_milli, 1000, "a speed other than 1 would stop the original pacing from starting");
        assert_eq!(with(DEFAULT, &[]).fit, Fit::ExpandBoth, "default wins over the file like any preset");
        assert_eq!(with("art", &[]).window.splash, SplashSource::Image(scratch.join("art/s.png")));
    }

    /// `config preset apply`: the keys land in the file, `default` takes them out again, and a preset the registry
    /// rejects writes nothing.
    #[test]
    fn writing_a_preset_sets_then_resets_the_keys_of_the_file() {
        let scratch = openosaka_testkit::Scratch::new("presets-write");
        let config = scratch.join("settings.toml");
        std::fs::write(&config, default_settings_text()).unwrap();
        let settings = Settings::load(Some(&config), None).unwrap();
        let none = Path::new("/no/presets");

        let written = load(ORIGINAL, none).unwrap().write(&settings, &[]).unwrap();
        assert_eq!(written.pacing, Pacing::Original);
        assert_eq!(Settings::load(Some(&config), None).unwrap(), written);
        let text = std::fs::read_to_string(&config).unwrap();
        assert!(text.contains("\npacing = \"original\"\n") && text.contains("\nsplash = \"original\"\n"), "{text}");
        assert_eq!(defined_keys(&text).unwrap().len(), load(ORIGINAL, none).unwrap().entries().count());

        let reset = load(DEFAULT, none).unwrap().write(&written, &[]).unwrap();
        assert_eq!(reset, Settings { source: Some(config.clone()), ..Settings::default() });
        assert_eq!(std::fs::read_to_string(&config).unwrap(), default_settings_text());

        let dir = scratch.join("presets");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("split.toml"), "[window]\nwidth = 640\n").unwrap();
        assert!(load("split", &dir).unwrap().write(&reset, &[]).is_err(), "width without height");
        assert_eq!(std::fs::read_to_string(&config).unwrap(), default_settings_text());
    }

    fn key(name: &str) -> &'static Key {
        keys::key(name).unwrap()
    }

    fn settings(text: &str) -> Settings {
        crate::parse(text, Path::new("/cfg"), None).unwrap()
    }

    fn names(preset: &Preset) -> Vec<&str> {
        preset.entries().map(|(address, _)| address.key.name).collect()
    }

    /// The snapshot keeps what changes how the game plays, leaves the machine's settings out and says which, and its
    /// file loads back to the same values.
    #[test]
    fn a_snapshot_leaves_machine_keys_out_and_loads_back_to_the_same_settings() {
        let current = settings(
            "[paths]\ncontent = \"c\"\n[game]\nseed = 5\nsave = \"second\"\npacing = \"original\"\n[frame]\npresent_mode = \"immediate\"\n[app]\nmode = \"window\"\n[audio]\nvolume = 30\n",
        );
        let changed: Vec<&Key> = [
            "audio.volume",
            "paths.content",
            "game.pacing",
            "game.seed",
            "game.save",
            "frame.present_mode",
            "app.mode",
        ]
        .into_iter()
        .map(key)
        .collect();
        let (preset, left_out) = Preset::from_changed("mine", &current, &changed).unwrap();
        assert_eq!(
            left_out.iter().map(|key| key.name).collect::<Vec<_>>(),
            ["paths.content", "game.seed", "game.save", "app.mode"]
        );
        assert_eq!(names(&preset), ["game.pacing", "frame.present_mode", "audio.volume"], "in the order of the file");

        let mut back = Settings::default();
        parse("mine", &preset.to_toml()).unwrap().apply(&mut back, Path::new("/cfg")).unwrap();
        assert_eq!((back.pacing, back.frame.present_mode, back.volume), (Pacing::Original, PresentMode::Immediate, 30));
        assert_eq!(back.seed, None, "the machine's keys did not travel");
    }

    /// Every kind of value survives `create` and a load beside the settings file: the keys read the same afterwards.
    #[test]
    fn what_a_preset_file_holds_reads_back_as_the_settings_it_was_made_from() {
        for (text, named) in [
            (
                "[game]\nspeed = 1.5\nspeed_presets = [0.5, 3, 10]\nautobuy = true\n",
                vec!["game.speed", "game.speed_presets", "game.autobuy"],
            ),
            (
                "[controls]\nspeed_key = \"q\"\nreport_key = \"off\"\n",
                vec!["controls.speed_key", "controls.report_key"],
            ),
            (
                "[frame]\nmax_fps = 0\n[display]\nfit = \"letterbox\"\n[graphics]\nrender_scale = 0.5\n",
                vec!["frame.max_fps", "display.fit", "graphics.render_scale"],
            ),
            ("[audio]\nenabled = false\n[wallpaper]\noutput = \"DP-1\"\n", vec!["audio.enabled", "wallpaper.output"]),
            ("[window]\nwidth = 640\nheight = 480\n", vec!["window.width", "window.height"]),
            ("[window]\nsplash = \"art/s.png\"\n", vec!["window.splash"]),
            ("[window]\nsplash = \"original\"\n[paths]\nsaves = \"saves\"\n", vec!["window.splash", "paths.saves"]),
        ] {
            let current = Settings { source: Some(PathBuf::from("/cfg/settings.toml")), ..settings(text) };
            let chosen: Vec<&Key> = named.iter().copied().map(key).collect();
            let preset = Preset::from_keys("mine", &current, &chosen).unwrap();
            let mut back = Settings::default();
            parse("mine", &preset.to_toml()).unwrap().apply(&mut back, Path::new("/cfg")).unwrap();
            for name in named {
                assert_eq!(key(name).get(&back), key(name).get(&current), "{name} in {text}\n{}", preset.to_toml());
            }
        }
    }

    /// A path is written as the user wrote it, so the preset works from the settings file's folder on any computer; a
    /// path outside that folder stays as it is.
    #[test]
    fn paths_are_taken_relative_to_the_settings_file() {
        let toml = |text: &str, dir: &str| {
            let current = Settings { source: Some(PathBuf::from(dir).join("settings.toml")), ..settings(text) };
            Preset::from_keys("mine", &current, &[key("window.splash")]).unwrap().to_toml()
        };
        assert!(toml("[window]\nsplash = \"art/s.png\"\n", "/cfg").contains("\nsplash = \"art/s.png\"\n"));
        assert!(
            toml("[window]\nsplash = \"/elsewhere/s.png\"\n", "/cfg").contains("\nsplash = \"/elsewhere/s.png\"\n")
        );
        // Outside the folder the path is kept whole, so it reads back the same from any folder. Compared as paths: the
        // separator the settings parser put in the joined path is the platform's, not a `/`.
        let outside = toml("[window]\nsplash = \"art/s.png\"\n", "/other");
        let mut back = Settings::default();
        parse("mine", &outside).unwrap().apply(&mut back, Path::new("/third")).unwrap();
        assert_eq!(back.window.splash, SplashSource::Image(Path::new("/cfg").join("art/s.png")));
    }

    #[test]
    fn a_preset_is_refused_when_it_cannot_be_one() {
        let current = settings("[paths]\ncontent = \"c\"\n[window]\nwidth = 640\nheight = 480\n[audio]\nvolume = 30\n");
        let volume = [key("audio.volume")];
        let named =
            Preset::from_keys("mine", &current, &[key("paths.content"), key("audio.volume"), key("paths.content")]);
        assert_eq!(
            names(&named.unwrap()),
            ["paths.content", "audio.volume"],
            "machine keys can be named; twice counts once"
        );
        assert!(Preset::from_keys("mine", &current, &[key("window.width"), key("window.height")]).is_ok());

        let refused = |name: &str, keys: &[&'static Key]| Preset::from_keys(name, &current, keys).unwrap_err();
        assert!(matches!(refused("mine", &[key("game.seed")]), SettingsError::PresetKeyUnset { key: "game.seed" }));
        assert!(matches!(refused("mine", &[]), SettingsError::EmptyPreset));
        assert!(matches!(refused("original", &volume), SettingsError::BuiltInPreset { .. }));
        assert!(matches!(refused("default", &volume), SettingsError::BuiltInPreset { .. }));
        assert!(matches!(refused("Mine", &volume), SettingsError::BadPresetName { .. }));
        assert!(matches!(refused("mine", &[key("window.width")]), SettingsError::SizeNotPaired));
        assert!(
            matches!(
                Preset::from_changed("mine", &current, &[key("paths.content")]).unwrap_err(),
                SettingsError::EmptyPreset
            ),
            "only machine keys changed"
        );
    }

    #[test]
    fn a_copy_of_a_preset_is_a_user_preset_with_its_keys_and_values() {
        let none = Path::new("/no/presets");
        let copy = load("original", none).unwrap().copied_as("mine").unwrap();
        assert_eq!(copy.name(), "mine");
        assert_eq!(names(&copy), names(&load("original", none).unwrap()));
        let reset = load("default", none).unwrap().copied_as("plain").unwrap();
        assert!(
            reset.to_toml().contains("\npacing = \"modern\"\n"),
            "a copied `default` holds the values: {}",
            reset.to_toml()
        );
        assert!(matches!(
            load("original", none).unwrap().copied_as("original").unwrap_err(),
            SettingsError::BuiltInPreset { .. }
        ));
    }

    /// Create, refuse to overwrite, replace, list, delete: the files of one presets directory.
    #[test]
    fn a_preset_file_is_created_replaced_listed_and_deleted() {
        let scratch = openosaka_testkit::Scratch::new("presets-create");
        let dir = scratch.join("config/presets");
        let first = Preset::from_keys("mine", &settings("[audio]\nvolume = 30\n"), &[key("audio.volume")]).unwrap();
        let second = Preset::from_keys("mine", &settings("[audio]\nvolume = 70\n"), &[key("audio.volume")]).unwrap();

        let path = create_file(&first, &dir, false, &[]).unwrap();
        assert!(path.ends_with("presets/mine.toml"), "{}", path.display());
        assert_eq!(list(&dir).unwrap().names, ["default", "original", "mine"]);
        let exists = create_file(&second, &dir, false, &[]).unwrap_err();
        assert!(matches!(exists, PresetFileError::Exists { .. }), "{exists}");
        assert_eq!(load("mine", &dir).unwrap().to_toml(), first.to_toml(), "the file is untouched");

        create_file(&second, &dir, true, &[]).unwrap();
        let mut volume = Settings::default();
        load("mine", &dir).unwrap().apply(&mut volume, Path::new("/cfg")).unwrap();
        assert_eq!(volume.volume, 70);
        let files: Vec<_> = fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        assert_eq!(files, ["mine.toml"], "no staged file is left");

        assert_eq!(delete_file("mine", &dir, &[]).unwrap(), path);
        assert!(!path.exists());
        for name in ["mine", "original", "A b"] {
            let error = delete_file(name, &dir, &[]).unwrap_err();
            let expected = match name {
                "mine" => matches!(error, PresetFileError::Preset(SettingsError::UnknownPreset { .. })),
                "original" => matches!(error, PresetFileError::Preset(SettingsError::BuiltInPreset { .. })),
                _ => matches!(error, PresetFileError::Preset(SettingsError::BadPresetName { .. })),
            };
            assert!(expected, "{name}: {error}");
        }
    }

    #[test]
    fn a_preset_is_never_written_inside_a_protected_root() {
        let scratch = openosaka_testkit::Scratch::new("presets-protected");
        let content = scratch.join("content");
        fs::create_dir(&content).unwrap();
        let preset = Preset::from_keys("mine", &settings("[audio]\nvolume = 30\n"), &[key("audio.volume")]).unwrap();
        let dir = content.join("presets");
        let refused = create_file(&preset, &dir, false, std::slice::from_ref(&content)).unwrap_err();
        assert!(matches!(refused, PresetFileError::Write(SettingsWriteError::UnsafePath { .. })), "{refused}");
        assert!(!dir.exists());
    }
}
