//! Why a settings value, a settings file or a command-line option is rejected.
use std::fmt;
use std::path::PathBuf;

use toml::Value;

use crate::defaults::MILLI;
use crate::{Mode, Scope, keys};

/// What a settings key accepts, for the message of a value that does not fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expectation {
    /// `true` or `false`.
    Bool,
    /// An integer within the inclusive limits.
    UInt {
        /// Lowest accepted value.
        min: u64,
        /// Highest accepted value.
        max: u64,
    },
    /// A number > 0.
    Number,
    /// A number within the inclusive limits, in thousandths (resolution 0.001).
    Scale {
        /// Lowest accepted value, in thousandths.
        min_milli: u32,
        /// Highest accepted value, in thousandths.
        max_milli: u32,
    },
    /// A number within the inclusive limits that may be negative, in thousandths (resolution 0.001).
    SignedScale {
        /// Lowest accepted value, in thousandths.
        min_milli: i32,
        /// Highest accepted value, in thousandths.
        max_milli: i32,
    },
    /// A non-empty array of numbers > 0.
    NumberList,
    /// One of the listed strings.
    OneOf(&'static [&'static str]),
    /// A non-empty string.
    NonEmptyString,
    /// A binding: a key, `mouse:left|right|middle` or `wheel`, with modifiers, or `off`.
    Binding,
}

impl fmt::Display for Expectation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bool => f.write_str("true or false"),
            Self::UInt { min, max } => write!(f, "an integer {min}..={max}"),
            Self::Number => f.write_str("a number > 0"),
            Self::Scale { min_milli, max_milli } => milli_range(f, f64::from(*min_milli), f64::from(*max_milli)),
            Self::SignedScale { min_milli, max_milli } => {
                milli_range(f, f64::from(*min_milli), f64::from(*max_milli))
            }
            Self::NumberList => f.write_str("a non-empty array of numbers > 0"),
            Self::OneOf(values) => {
                let quoted: Vec<String> = values.iter().map(|value| format!("\"{value}\"")).collect();
                match quoted.split_last() {
                    Some((last, rest)) if !rest.is_empty() => write!(f, "{} or {last}", rest.join(", ")),
                    _ => f.write_str(&quoted.join("")),
                }
            }
            Self::NonEmptyString => f.write_str("a non-empty string"),
            Self::Binding => f.write_str(
                "a key (\"F9\", \"Escape\", \"Q\", \"5\"), \"mouse:left\", \"mouse:right\", \"mouse:middle\" or \"wheel\", optionally after \"ctrl+\", \"alt+\" or \"shift+\", or \"off\"",
            ),
        }
    }
}

fn milli_range(f: &mut fmt::Formatter<'_>, min: f64, max: f64) -> fmt::Result {
    write!(f, "a number {}..={}", min / f64::from(MILLI), max / f64::from(MILLI))
}

/// Why settings text, a settings file, a `--set` option or the profile options are rejected.
#[derive(Debug)]
pub enum SettingsError {
    /// The settings text is not valid TOML.
    Syntax(toml::de::Error),
    /// A key outside any section.
    TopLevelKey {
        /// The key.
        key: String,
    },
    /// A `[section]` that does not exist.
    UnknownSection {
        /// The section name.
        section: String,
    },
    /// A line of `[mod_options]` that is not the choice of an option.
    ModOption {
        /// The key.
        name: String,
    },
    /// A `section.key` that is not in the registry; the message lists what is.
    UnknownKey {
        /// The name as written.
        name: String,
    },
    /// A value in the table of one frontend (`[wallpaper.controls]`) for a key that the frontends do not share.
    NotPerFrontend {
        /// The frontend whose table holds it.
        mode: Mode,
        /// The key.
        key: &'static str,
        /// Who reads the key.
        scope: Scope,
    },
    /// The settings are invalid once the tables of one frontend are applied.
    ForFrontend {
        /// The frontend.
        mode: Mode,
        /// What is wrong.
        source: Box<SettingsError>,
    },
    /// A value of the wrong type or outside the accepted range.
    Invalid {
        /// The key.
        key: &'static str,
        /// What the key accepts.
        expected: Expectation,
        /// The value found.
        found: Value,
    },
    /// A value the key's setter cannot use.
    Unexpected {
        /// The value found.
        found: Value,
    },
    /// A `--set` argument without `=`.
    NotKeyValue {
        /// The argument as written.
        text: String,
    },
    /// A value that is neither `on` nor `off`.
    NotOnOff,
    /// Only one of `window.width` and `window.height` is set.
    SizeNotPaired,
    /// Two bindings of `[controls]` that act together name the same trigger.
    BindingsCollide {
        /// The key of the first binding.
        first: &'static str,
        /// The key of the second binding.
        second: &'static str,
    },
    /// `controls.zoom_key` names something other than the wheel.
    ZoomNotWheel,
    /// A `controls.*` key other than the zoom names the wheel.
    WheelNotZoom {
        /// The key that cannot take the wheel.
        key: &'static str,
    },
    /// A `controls.*` key names a key the menu panel uses (Tab, Enter, Space, an arrow; for its own keys also 1, 2, 3 and
    /// Backspace).
    OnMenuKey {
        /// The key that cannot take it.
        key: &'static str,
    },
    /// A key of the menu panel (`controls.back_key`, `controls.peek_key`, `controls.search_key`) names a mouse button or
    /// the wheel.
    PanelNeedsKey {
        /// The key that needs a keyboard key.
        key: &'static str,
    },
    /// `--recover-backup` without a profile.
    RecoverNeedsProfile,
    /// A headless or capture run asked for a profile without both explicit command-line options.
    StatelessProfile,
    /// No saves directory is configured and none can be derived.
    NoStateDir,
    /// The content directory holds no imported content.
    ContentMissing {
        /// The directory that was checked.
        path: PathBuf,
    },
    /// The settings file could not be read.
    Read {
        /// The settings file.
        path: PathBuf,
        /// The underlying failure.
        source: std::io::Error,
    },
    /// The settings file is not UTF-8.
    NotUtf8 {
        /// The settings file.
        path: PathBuf,
    },
    /// The settings file is invalid; `source` says why.
    File {
        /// The settings file.
        path: PathBuf,
        /// What is wrong with it.
        source: Box<SettingsError>,
    },
    /// A preset name that does not meet the shared save and preset naming rules.
    BadPresetName {
        /// The name as written.
        name: String,
    },
    /// A save name that does not meet the shared save and preset naming rules.
    BadSaveName {
        /// The name as written.
        name: String,
    },
    /// A preset that is neither built in nor a file of the presets directory.
    UnknownPreset {
        /// The name as written.
        name: String,
        /// The presets that exist: the built-in ones, then the user's.
        available: Vec<String>,
    },
    /// A preset file or the presets directory could not be read.
    PresetUnreadable {
        /// The preset file or directory.
        path: PathBuf,
        /// The underlying failure.
        source: std::io::Error,
    },
    /// A preset file is invalid; `source` says why.
    PresetFile {
        /// The preset file.
        path: PathBuf,
        /// What is wrong with it.
        source: Box<SettingsError>,
    },
    /// A built-in preset name where a user preset is made, replaced, edited or deleted.
    BuiltInPreset {
        /// The name.
        name: String,
    },
    /// A preset to make with no setting in it.
    EmptyPreset,
    /// A setting named for a preset that has no value to put there.
    PresetKeyUnset {
        /// The key.
        key: &'static str,
    },
}

impl SettingsError {
    /// A value of the wrong type or range for `key`.
    pub(crate) fn invalid(key: &'static str, expected: Expectation, found: &Value) -> Self {
        Self::Invalid { key, expected, found: found.clone() }
    }

    /// A value the setter of its key cannot use.
    pub(crate) fn unexpected(found: &Value) -> Self {
        Self::Unexpected { found: found.clone() }
    }
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax(error) => f.write_str(error.to_string().trim_end()),
            Self::TopLevelKey { key } => {
                write!(f, "top-level key `{key}`: settings live in sections, e.g. [display]")
            }
            Self::UnknownSection { section } => {
                write!(f, "unknown section [{section}]; sections: {}", keys::sections().join(", "))
            }
            Self::ModOption { name } => write!(
                f,
                "[mod_options] `{name}`: a line is \"<mod>:<option>\" = true, false or one of the option's words"
            ),
            Self::UnknownKey { name } => {
                // `wallpaper.controls.nope` is the key `controls.nope` of the wallpaper's table.
                let own = Mode::ALL.iter().find_map(|mode| {
                    let key = name.strip_prefix(mode.as_str())?.strip_prefix('.')?;
                    key.contains('.').then_some((mode.as_str(), key))
                });
                let (prefix, key) = own.unwrap_or(("", name.as_str()));
                let (section, _) = key.split_once('.').unwrap_or((key, ""));
                let sections = keys::sections();
                if sections.contains(&section) && key.contains('.') {
                    let table = if prefix.is_empty() { section.to_owned() } else { format!("{prefix}.{section}") };
                    // A frontend's table accepts only the keys the frontends share.
                    let listed: Vec<&str> = keys::keys()
                        .filter(|key| key.section() == section && (prefix.is_empty() || key.scope.overridable()))
                        .map(keys::Key::short_name)
                        .collect();
                    write!(f, "unknown key `{name}`; keys of [{table}]: {}", listed.join(", "))
                } else {
                    write!(
                        f,
                        "unknown key `{name}`; keys look like `section.key`, sections: {}",
                        sections.join(", ")
                    )
                }
            }
            Self::NotPerFrontend { mode, key, scope } => {
                let section = key.split_once('.').map_or(*key, |(section, _)| section);
                match scope {
                    Scope::Install => write!(
                        f,
                        "`{mode}.{key}`: `{key}` is one value for the whole installation; set it in [{section}]",
                        mode = mode.as_str()
                    ),
                    _ => write!(
                        f,
                        "`{mode}.{key}`: `{key}` is read by the {scope} only, so it has no value of its own per frontend; set it in [{section}]",
                        mode = mode.as_str(),
                        scope = scope.as_str()
                    ),
                }
            }
            Self::ForFrontend { mode, source } => {
                write!(f, "with the [{}] tables applied: {source}", mode.as_str())
            }
            Self::Invalid { key, expected, found } => write!(f, "`{key}` must be {expected} (found {found})"),
            Self::Unexpected { found } => write!(f, "unexpected value {found}"),
            Self::NotKeyValue { text } => match crate::locate(text) {
                Ok(address) => write!(
                    f,
                    "`--set {text}` needs a value; use `--set {text}=VALUE` (accepted: {})",
                    address.key.values
                ),
                Err(error) => error.fmt(f),
            },
            Self::NotOnOff => f.write_str("expected on or off"),
            Self::SizeNotPaired => f.write_str("window.width and window.height must be set together"),
            Self::BindingsCollide { first, second } => write!(f, "{first} and {second} must differ"),
            Self::ZoomNotWheel => {
                f.write_str("controls.zoom_key must be the wheel (optionally with ctrl+, alt+ or shift+) or off")
            }
            Self::WheelNotZoom { key } => write!(f, "{key} cannot be the wheel: only controls.zoom_key takes it"),
            Self::OnMenuKey { key } => {
                write!(
                    f,
                    "{key} cannot be Tab, Enter, Space or an arrow key, nor, for a key of the menu panel, 1, 2, 3 or Backspace: the menu panel uses them"
                )
            }
            Self::PanelNeedsKey { key } => write!(f, "{key} must be a keyboard key: the menu panel reads no other input for it"),
            Self::RecoverNeedsProfile => f.write_str("--recover-backup requires persistence on"),
            Self::StatelessProfile => f.write_str(
                "headless and capture runs write a profile only with an explicit `--persistence on` and `--saves-dir PATH` on the command line",
            ),
            Self::NoStateDir => f.write_str(
                "no default state directory (XDG_STATE_HOME/HOME, LOCALAPPDATA); pass --saves-dir PATH or set paths.saves",
            ),
            Self::ContentMissing { path } => write!(
                f,
                "content not found at {}; run: openosaka import --game <original-dir> --content {}",
                path.display(),
                path.display()
            ),
            Self::Read { path, source } => write!(f, "reading settings file {}: {source}", path.display()),
            Self::NotUtf8 { path } => write!(f, "settings file {}: not valid UTF-8", path.display()),
            Self::File { path, source } => write!(f, "settings file {}: {source}", path.display()),
            Self::BadPresetName { name } => write!(
                f,
                "`{name}` is not a preset name: use at most 64 lowercase letters, digits, `-` and `_`, starting with a letter or digit, and not a Windows device name such as `con`"
            ),
            Self::BadSaveName { name } => write!(
                f,
                "`{name}` is not a save name: use at most 64 lowercase letters, digits, `-` and `_`, starting with a letter or digit, and not a Windows device name such as `con`"
            ),
            Self::UnknownPreset { name, available } => {
                write!(f, "unknown preset `{name}`; presets: {}", available.join(", "))
            }
            Self::PresetUnreadable { path, source } => write!(f, "reading preset {}: {source}", path.display()),
            Self::PresetFile { path, source } => write!(f, "preset file {}: {source}", path.display()),
            Self::BuiltInPreset { name } => {
                write!(f, "`{name}` is a built-in preset: it cannot be created, replaced, edited or deleted")
            }
            Self::EmptyPreset => f.write_str(
                "a preset needs at least one setting: none of the settings in use differs from its default (name the settings to include), or the preset to copy has none",
            ),
            Self::PresetKeyUnset { key } => write!(f, "`{key}` has no value to put in a preset"),
        }
    }
}

impl std::error::Error for SettingsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Syntax(error) => Some(error),
            Self::Read { source, .. } | Self::PresetUnreadable { source, .. } => Some(source),
            Self::File { source, .. } | Self::PresetFile { source, .. } | Self::ForFrontend { source, .. } => {
                Some(source.as_ref())
            }
            _ => None,
        }
    }
}
