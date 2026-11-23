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

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};

use toml::Value;

use crate::Settings;
use crate::error::SettingsError;
use crate::keys::{self, Key};
use crate::settings::keyed_values;
use crate::write::{Change, SettingsWriteError};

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
/// Names that Windows opens as devices whatever their extension: a preset file of that name could block a read.
const WINDOWS_DEVICES: [&str; 4] = ["con", "prn", "aux", "nul"];
/// Windows devices named with a number: `com1`..`com9` and `lpt1`..`lpt9`.
const WINDOWS_NUMBERED_DEVICES: [&str; 2] = ["com", "lpt"];

/// The keys of the `original` preset. It sets only what changes how the game is paced and drawn; machine settings
/// (paths, backend, window, audio, controls) and the original's own menu choices stay the player's. Original pacing
/// binds the game speed to the frame rate, so the frame rate must be the original's 60 updates per second on any display:
/// `display.max_fps` is 60 and vsync is off, because a vsync'd window follows the display's refresh rate (50 Hz would
/// run the game slow) and only the internal limiter holds a fixed 60. The game refuses to start with a speed other than
/// 1, so `game.speed` is set too. `game.autobuy` and `modern.interpolation` are off because the original had neither;
/// interpolation only matters under modern pacing, and the preset leaves every `modern.*` key off together. The
/// brightness keys return the picture to the original's unadjusted colours.
/// Source: `VisualOptions::original`, the `Pacing::Original` speed check of `simulate`, and the registry documentation
/// of `game.pacing`, `display.max_fps`, `display.fit`, `display.ui_scale`, `display.render_scale`, `display.mipmaps`,
/// `display.texture_compression`, `display.brightness` and `window.splash`.
const ORIGINAL_TEXT: &str = r#"
[game]
pacing = "original"
speed = 1.0
autobuy = false

[display]
fit = "letterbox"
ui_scale = "original"
mipmaps = false
texture_compression = "off"
render_scale = 1.0
brightness = 100
ui_brightness = 100
max_fps = 60
vsync = false

[window]
splash = "original"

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
    /// The value the key takes in a run; for a [`Assignment::Reset`] its default.
    value: Value,
    assignment: Assignment,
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

    /// The keys the preset sets with their values, in registry order; for a built-in `default`, their defaults.
    pub fn entries(&self) -> impl Iterator<Item = (&'static Key, &Value)> {
        self.entries.iter().map(|entry| (entry.key, &entry.value))
    }

    /// Sets the preset's keys in `settings`; relative paths resolve against `base`. The cross-key rules are checked by
    /// the caller once every override is in.
    pub(crate) fn apply(&self, settings: &mut Settings, base: &Path) -> Result<(), SettingsError> {
        for entry in &self.entries {
            entry.key.apply(settings, &entry.value, base)?;
        }
        Ok(())
    }

    /// Writes the preset into the settings file of `settings` in one publication, so a rejected key leaves the file
    /// as it was ([`Settings::update`]): the keys are set, and a built-in `default` comments them out again.
    pub fn write(&self, settings: &Settings, protected: &[PathBuf]) -> Result<Settings, SettingsWriteError> {
        let texts: Vec<String> = self.entries.iter().map(|entry| command_line_text(&entry.value)).collect();
        let changes: Vec<Change<'_>> = self
            .entries
            .iter()
            .zip(&texts)
            .map(|(entry, text)| match entry.assignment {
                Assignment::Set => Change::Set(entry.key.name, text),
                Assignment::Reset => Change::Reset(entry.key.name),
            })
            .collect();
        settings.update(&changes, protected)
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
    let valid = name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        && !is_windows_device(name);
    if valid { Ok(()) } else { Err(SettingsError::BadPresetName { name: name.to_owned() }) }
}

/// `con`, `prn`, `aux`, `nul`, `com1`..`com9` and `lpt1`..`lpt9`.
fn is_windows_device(name: &str) -> bool {
    WINDOWS_DEVICES.contains(&name)
        || WINDOWS_NUMBERED_DEVICES
            .iter()
            .any(|prefix| name.strip_prefix(prefix).is_some_and(|digit| matches!(digit.as_bytes(), [b'1'..=b'9'])))
}

/// The preset `name`: a built-in one, else the file `name.toml` of `dir` (the settings' presets directory).
pub fn load(name: &str, dir: &Path) -> Result<Preset, SettingsError> {
    check_name(name)?;
    if let Some(preset) = built_in(name) {
        return Ok(preset);
    }
    let path = dir.join(format!("{name}.{EXTENSION}"));
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            // The list only decorates the message; a directory that cannot be read is reported by `list`.
            let available =
                list(dir).map_or_else(|_| BUILT_IN.iter().map(|name| (*name).to_owned()).collect(), |l| l.names);
            return Err(SettingsError::UnknownPreset { name: name.to_owned(), available });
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
    /// Its name is not a valid preset name ([`check_name`]).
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
    for (key, value) in keyed_values(&table)? {
        key.check(value)?;
        entries.push(Entry { key, value: value.clone(), assignment: Assignment::Set });
    }
    entries.sort_by_key(|entry| keys::keys().iter().position(|key| std::ptr::eq(key, entry.key)));
    Ok(Preset { name: name.to_owned(), entries })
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Fit, Overrides, Pacing, SplashSource, UiScale, default_settings_text, defined_keys};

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
            (original.pacing, original.visual.ui_scale, original.fit, original.splash.clone(), original.interpolation),
            (Pacing::Original, UiScale::Original, Fit::Letterbox, SplashSource::Original, false)
        );
        assert!(!original.visual.smooth_transitions && !original.visual.secondary_physics && !original.mipmaps);
        assert_eq!(
            (original.max_fps, original.vsync),
            (Some(60), false),
            "original pacing needs the 60 fps limiter, not the display's refresh rate"
        );
        assert_ne!(original, Settings::default());

        let mut back = original;
        load(DEFAULT, none).unwrap().apply(&mut back, Path::new("/cfg")).unwrap();
        assert_eq!(back, Settings::default());

        let keys_of =
            |name: &str| -> Vec<&str> { load(name, none).unwrap().entries().map(|(key, _)| key.name).collect() };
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
            ("[display]\nbackend = \"metal\"\n", "`display.backend` must be"),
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
            "[display]\nui_scale = \"proportional\"\nfit = \"letterbox\"\nvsync = false\n[audio]\nvolume = 20\n[game]\nspeed = 2\n",
        )
        .unwrap();
        std::fs::create_dir(scratch.join("presets")).unwrap();
        std::fs::write(scratch.join("presets/art.toml"), "[window]\nsplash = \"art/s.png\"\n").unwrap();
        let file = Settings::load(Some(&config)).unwrap();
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
        assert_eq!((original.volume, original.vsync), (20, false), "keys the preset does not name stay the file's");
        assert_eq!(original.speed_milli, 1000, "a speed other than 1 would stop the original pacing from starting");
        assert_eq!(with(DEFAULT, &[]).fit, Fit::ExpandBoth, "default wins over the file like any preset");
        assert_eq!(with("art", &[]).splash, SplashSource::Image(scratch.join("art/s.png")));
    }

    /// `config preset apply`: the keys land in the file, `default` takes them out again, and a preset the registry
    /// rejects writes nothing.
    #[test]
    fn writing_a_preset_sets_then_resets_the_keys_of_the_file() {
        let scratch = openosaka_testkit::Scratch::new("presets-write");
        let config = scratch.join("settings.toml");
        std::fs::write(&config, default_settings_text()).unwrap();
        let settings = Settings::load(Some(&config)).unwrap();
        let none = Path::new("/no/presets");

        let written = load(ORIGINAL, none).unwrap().write(&settings, &[]).unwrap();
        assert_eq!(written.pacing, Pacing::Original);
        assert_eq!(Settings::load(Some(&config)).unwrap(), written);
        let text = std::fs::read_to_string(&config).unwrap();
        assert!(text.contains("\npacing = \"original\"\n") && text.contains("\nsplash = \"original\"\n"), "{text}");
        assert_eq!(defined_keys(&text).unwrap().len(), load(ORIGINAL, none).unwrap().entries().count());

        let reset = load(DEFAULT, none).unwrap().write(&written, &[]).unwrap();
        assert_eq!(reset, Settings { source: Some(config.clone()), ..Settings::default() });
        assert_eq!(std::fs::read_to_string(&config).unwrap(), default_settings_text());

        let dir = scratch.join("presets");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("split.toml"), "[display]\nwidth = 640\n").unwrap();
        assert!(load("split", &dir).unwrap().write(&reset, &[]).is_err(), "width without height");
        assert_eq!(std::fs::read_to_string(&config).unwrap(), default_settings_text());
    }
}
