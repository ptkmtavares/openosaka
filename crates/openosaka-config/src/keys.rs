//! The settings registry: the single source of truth for every key of `settings.toml`.
//!
//! A [`Key`] names one `section.key`, documents it, validates a TOML value for it and moves the value between the
//! file and [`Settings`]. The parser (`parse`), the writer (`Settings::update`), the generated default file
//! ([`default_settings_text`]), `--set KEY=VALUE` and the `config` commands all go through this table; adding a
//! setting means adding one entry here and its [`Settings`] field.
use std::collections::HashMap;
use std::path::Path;
use std::sync::LazyLock;

use toml::Value;

use crate::defaults::MILLI;
use crate::error::{Expectation, SettingsError};
use crate::reload::{Group, Live, WorldSetting};
use crate::{Binding, Scope, Settings};

/// The largest value of a `u32` setting, as the registry limits are `u64`.
const U32_MAX: u64 = u32::MAX as u64;

/// Width of the comment lines of the generated default file.
const WRAP_COLUMNS: usize = 100;

/// What a key accepts.
#[derive(Debug, Clone, Copy)]
enum Kind {
    /// `true` or `false`.
    Bool,
    /// A number within the inclusive limits, in thousandths (resolution 0.001).
    Scale { min_milli: u32, max_milli: u32 },
    /// A number within the inclusive limits that may be negative, in thousandths (resolution 0.001).
    SignedScale { min_milli: i32, max_milli: i32 },
    /// An integer within the inclusive limits.
    UInt { min: u64, max: u64 },
    /// A number > 0 (a speed multiplier, resolution 0.001).
    Float,
    /// A non-empty array of numbers > 0.
    FloatList,
    /// One of the listed strings.
    Enum(&'static [&'static str]),
    /// A non-empty path string.
    Path,
    /// A non-empty string.
    Text,
    /// A binding (`F9`, `mouse:left`, `shift+wheel`, ...; see `binding`) or `off`.
    Binding,
}

/// The widget a key's value is edited with, for a settings panel that must not parse [`Key::values`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Control {
    /// An on/off switch.
    Bool,
    /// A number within the inclusive limits.
    Scale {
        /// Lowest value.
        min: f32,
        /// Highest value.
        max: f32,
    },
    /// A number within the inclusive limits that may be negative.
    SignedScale {
        /// Lowest value.
        min: f32,
        /// Highest value.
        max: f32,
    },
    /// A whole number within the inclusive limits.
    UInt {
        /// Lowest value.
        min: u64,
        /// Highest value.
        max: u64,
    },
    /// A number above 0, such as a speed multiplier.
    Float,
    /// A non-empty list of numbers above 0.
    FloatList,
    /// One of these words.
    Choice(&'static [&'static str]),
    /// A path.
    Path,
    /// A non-empty text.
    Text,
    /// A key, a mouse button or the wheel with optional modifiers, or `off`.
    Binding,
}

/// One setting of `settings.toml`.
#[derive(Debug)]
pub struct Key {
    /// `"section.key"`.
    pub name: &'static str,
    /// The accepted values in human words, e.g. `"auto" | "vulkan" | "opengl"`.
    pub values: &'static str,
    /// The default as a TOML literal; empty when the key is unset by default.
    pub default: &'static str,
    /// Who reads the key: the window, the wallpaper, both (with an optional value of their own) or the installation.
    pub scope: Scope,
    /// What the key does.
    pub doc: &'static str,
    live: Option<Live>,
    kind: Kind,
    get: fn(&Settings) -> Option<Value>,
    set: fn(&mut Settings, &Value, &Path) -> Result<(), SettingsError>,
}

#[expect(
    clippy::too_many_arguments,
    reason = "one entry is one flat row of the registry; a builder would hide the table the macros expand to"
)]
const fn entry(
    name: &'static str,
    scope: Scope,
    kind: Kind,
    values: &'static str,
    default: &'static str,
    doc: &'static str,
    get: fn(&Settings) -> Option<Value>,
    set: fn(&mut Settings, &Value, &Path) -> Result<(), SettingsError>,
) -> Key {
    Key { name, scope, values, default, doc, live: None, kind, get, set }
}

impl Key {
    /// Declares that a running world applies a new value of this key.
    const fn world(mut self, setting: WorldSetting) -> Self {
        self.live = Some(Live::World(setting));
        self
    }

    /// Declares that a running frontend applies a new value of this key, together with the others of `group`.
    const fn frontend(mut self, group: Group) -> Self {
        self.live = Some(Live::Frontend(group));
        self
    }

    /// Whether editing the setting can change a running game or wallpaper.
    pub const fn reloadable(&self) -> bool {
        self.live.is_some()
    }

    /// The widget this key's value is edited with.
    pub fn control(&self) -> Control {
        let milli = |value: i64| value as f32 / MILLI as f32;
        match self.kind {
            Kind::Bool => Control::Bool,
            Kind::Scale { min_milli, max_milli } => {
                Control::Scale { min: milli(min_milli.into()), max: milli(max_milli.into()) }
            }
            Kind::SignedScale { min_milli, max_milli } => {
                Control::SignedScale { min: milli(min_milli.into()), max: milli(max_milli.into()) }
            }
            Kind::UInt { min, max } => Control::UInt { min, max },
            Kind::Float => Control::Float,
            Kind::FloatList => Control::FloatList,
            Kind::Enum(words) => Control::Choice(words),
            Kind::Path => Control::Path,
            Kind::Text => Control::Text,
            Kind::Binding => Control::Binding,
        }
    }

    /// Who applies a new value of the key to a running game or wallpaper; `None` when it needs a restart.
    pub const fn live(&self) -> Option<Live> {
        self.live
    }

    /// The section of [`Key::name`].
    pub fn section(&self) -> &'static str {
        self.name.split_once('.').map_or(self.name, |(section, _)| section)
    }

    /// The key within its section.
    pub fn short_name(&self) -> &'static str {
        self.name.split_once('.').map_or(self.name, |(_, short)| short)
    }

    /// The current value of the key in `settings`; `None` when it is unset.
    pub fn get(&self, settings: &Settings) -> Option<Value> {
        (self.get)(settings)
    }

    /// The default as a TOML value; `None` when the key is unset by default.
    pub fn default_value(&self) -> Option<Value> {
        if self.default.is_empty() {
            return None;
        }
        // A bare TOML value is not a document: wrap it in one assignment.
        format!("value = {}", self.default).parse::<toml::Table>().ok()?.remove("value")
    }

    /// Whether `value` is acceptable for this key; the error names the key and the allowed values.
    pub fn check(&self, value: &Value) -> Result<(), SettingsError> {
        self.kind.check(self.name, value)
    }

    /// Validates `value` and stores it into `settings`; relative paths resolve against `base`.
    pub fn apply(&self, settings: &mut Settings, value: &Value, base: &Path) -> Result<(), SettingsError> {
        self.check(value)?;
        (self.set)(settings, value, base)
    }

    /// Turns command-line text (`--set KEY=VALUE`, `config set KEY VALUE`) into a validated TOML value. Booleans
    /// take `on|off|true|false`, numbers and lists their plain text, strings and paths the text unquoted.
    pub fn parse_cli(&self, text: &str) -> Result<Value, SettingsError> {
        let typed = match self.kind {
            Kind::Bool => match text {
                "on" | "true" => Some(Value::Boolean(true)),
                "off" | "false" => Some(Value::Boolean(false)),
                _ => None,
            },
            Kind::UInt { .. } => text.parse::<i64>().ok().map(Value::Integer),
            Kind::Float | Kind::Scale { .. } | Kind::SignedScale { .. } => text.parse::<f64>().ok().map(Value::Float),
            Kind::FloatList => parse_list(text),
            Kind::Enum(_) | Kind::Path | Kind::Text | Kind::Binding => None,
        };
        // Text that does not have the key's type stays a string, so `check` reports the type error.
        let value = typed.unwrap_or_else(|| Value::String(text.to_owned()));
        self.check(&value)?;
        Ok(value)
    }
}

impl Kind {
    fn check(self, name: &'static str, value: &Value) -> Result<(), SettingsError> {
        let fail = |expected: Expectation| Err(SettingsError::invalid(name, expected, value));
        match self {
            Kind::Bool => {
                if value.is_bool() {
                    Ok(())
                } else {
                    fail(Expectation::Bool)
                }
            }
            Kind::UInt { min, max } => match value.as_integer().and_then(|n| u64::try_from(n).ok()) {
                Some(n) if (min..=max).contains(&n) => Ok(()),
                _ => fail(Expectation::UInt { min, max }),
            },
            Kind::Float => {
                if as_float(value).ok().and_then(speed_milli).is_some() {
                    Ok(())
                } else {
                    fail(Expectation::Number)
                }
            }
            Kind::Scale { min_milli, max_milli } => {
                if as_float(value)
                    .ok()
                    .and_then(speed_milli)
                    .is_some_and(|milli| (min_milli..=max_milli).contains(&milli))
                {
                    Ok(())
                } else {
                    fail(Expectation::Scale { min_milli, max_milli })
                }
            }
            Kind::SignedScale { min_milli, max_milli } => {
                if as_float(value)
                    .ok()
                    .and_then(signed_milli)
                    .is_some_and(|milli| (min_milli..=max_milli).contains(&milli))
                {
                    Ok(())
                } else {
                    fail(Expectation::SignedScale { min_milli, max_milli })
                }
            }
            Kind::FloatList => match value.as_array() {
                Some(items)
                    if !items.is_empty()
                        && items.iter().all(|item| as_float(item).ok().and_then(speed_milli).is_some()) =>
                {
                    Ok(())
                }
                _ => fail(Expectation::NumberList),
            },
            Kind::Enum(values) => match value.as_str() {
                Some(text) if values.contains(&text) => Ok(()),
                _ => fail(Expectation::OneOf(values)),
            },
            Kind::Path | Kind::Text => match value.as_str() {
                Some(text) if !text.is_empty() => Ok(()),
                _ => fail(Expectation::NonEmptyString),
            },
            Kind::Binding => match value.as_str() {
                Some(text) if Binding::parse(text).is_ok() => Ok(()),
                _ => fail(Expectation::Binding),
            },
        }
    }
}

/// `0.5,1,2` or `[0.5, 1, 2]` as an array of floats.
fn parse_list(text: &str) -> Option<Value> {
    if text.trim_start().starts_with('[') {
        let mut table: toml::Table = format!("v = {text}").parse().ok()?;
        let array = table.remove("v")?.try_into::<Vec<Value>>().ok()?;
        return array
            .into_iter()
            .map(|item| as_float(&item).ok().map(Value::Float))
            .collect::<Option<Vec<_>>>()
            .map(Value::Array);
    }
    text.split(',')
        .map(|part| part.trim().parse::<f64>().ok().map(Value::Float))
        .collect::<Option<Vec<_>>>()
        .map(Value::Array)
}

/// A number that may be negative in thousandths (resolution 0.001); `None` when it does not fit.
pub(crate) fn signed_milli(value: f64) -> Option<i32> {
    let milli = (value * f64::from(MILLI)).round();
    (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&milli).then_some(milli as i32)
}

/// A multiplier > 0 in thousandths (resolution 0.001).
pub(crate) fn speed_milli(value: f64) -> Option<u32> {
    let milli = (value * f64::from(MILLI)).round();
    (1.0..=f64::from(u32::MAX)).contains(&milli).then_some(milli as u32)
}

/// The binding a `Binding` setting holds; `None` is `off`.
fn binding_of(value: &Value) -> Result<Option<Binding>, SettingsError> {
    Binding::parse(as_text(value)?).map_err(|_| mismatch(value))
}

fn mismatch(value: &Value) -> SettingsError {
    SettingsError::unexpected(value)
}

fn as_bool(value: &Value) -> Result<bool, SettingsError> {
    value.as_bool().ok_or_else(|| mismatch(value))
}

fn as_uint(value: &Value) -> Result<u64, SettingsError> {
    value.as_integer().and_then(|n| u64::try_from(n).ok()).ok_or_else(|| mismatch(value))
}

fn as_u32(value: &Value) -> Result<u32, SettingsError> {
    u32::try_from(as_uint(value)?).map_err(|_| mismatch(value))
}

fn as_text(value: &Value) -> Result<&str, SettingsError> {
    value.as_str().ok_or_else(|| mismatch(value))
}

fn as_float(value: &Value) -> Result<f64, SettingsError> {
    match value {
        Value::Float(number) => Ok(*number),
        Value::Integer(number) => Ok(*number as f64),
        _ => Err(mismatch(value)),
    }
}

fn milli_of(value: &Value) -> Result<u32, SettingsError> {
    speed_milli(as_float(value)?).ok_or_else(|| mismatch(value))
}

fn milli_value(milli: u32) -> Value {
    Value::Float(f64::from(milli) / f64::from(MILLI))
}

fn signed_milli_value(milli: i32) -> Value {
    Value::Float(f64::from(milli) / f64::from(MILLI))
}

fn text_value(text: &str) -> Value {
    Value::String(text.to_owned())
}

fn path_value(path: Option<&Path>) -> Option<Value> {
    path.map(|path| Value::String(path.to_string_lossy().into_owned()))
}

fn binding_value(binding: Option<Binding>) -> Option<Value> {
    Some(text_value(&binding.map_or_else(|| "off".to_owned(), |binding| binding.to_string())))
}

macro_rules! bool_key {
    ($name:literal, $scope:expr, $default:literal, $doc:literal, |$s:ident| $place:expr) => {
        $crate::keys::entry(
            $name,
            $scope,
            $crate::keys::Kind::Bool,
            "true | false",
            $default,
            $doc,
            |$s| Some(toml::Value::Boolean($place)),
            |$s, value, _| {
                $place = $crate::keys::as_bool(value)?;
                Ok(())
            },
        )
    };
}

/// A `Binding` key: `$place` is an `Option<Binding>` of the settings, `off` is `None`.
macro_rules! binding_key {
    ($name:literal, $scope:expr, $default:literal, $doc:literal, |$s:ident| $place:expr) => {
        $crate::keys::entry(
            $name,
            $scope,
            $crate::keys::Kind::Binding,
            "a key (F9, Escape, Q), mouse:left|right|middle or wheel, with ctrl+, alt+, shift+; or off",
            $default,
            $doc,
            |$s| $crate::keys::binding_value($place),
            |$s, value, _| {
                $place = $crate::keys::binding_of(value)?;
                Ok(())
            },
        )
    };
}

/// A boolean stored as `Option<bool>` (unset keeps the original's shipped default).
macro_rules! optional_bool_key {
    ($name:literal, $scope:expr, $default:literal, $doc:literal, |$s:ident| $place:expr) => {
        $crate::keys::entry(
            $name,
            $scope,
            $crate::keys::Kind::Bool,
            "true | false",
            $default,
            $doc,
            |$s| $place.map(toml::Value::Boolean),
            |$s, value, _| {
                $place = Some($crate::keys::as_bool(value)?);
                Ok(())
            },
        )
    };
}

macro_rules! uint_key {
    ($name:literal, $scope:expr, $min:expr, $max:expr, $values:literal, $default:literal, $doc:literal, $ty:ty, |$s:ident| $place:expr) => {
        $crate::keys::entry(
            $name,
            $scope,
            $crate::keys::Kind::UInt { min: $min, max: $max as u64 },
            $values,
            $default,
            $doc,
            |$s| Some(toml::Value::Integer(i64::from($place))),
            |$s, value, _| {
                $place = <$ty>::try_from($crate::keys::as_uint(value)?).map_err(|_| $crate::keys::mismatch(value))?;
                Ok(())
            },
        )
    };
}

/// A string choice mapped to values of the field (`Option` fields list `Some(..)` variants).
macro_rules! enum_key {
    ($name:literal, $scope:expr, $values:literal, $default:literal, $doc:literal, |$s:ident| $place:expr, $($text:literal => $variant:expr),+ $(,)?) => {
        $crate::keys::entry(
            $name,
            $scope,
            $crate::keys::Kind::Enum(&[$($text),+]),
            $values,
            $default,
            $doc,
            |$s| {
                $(
                    if $place == $variant {
                        return Some($crate::keys::text_value($text));
                    }
                )+
                None
            },
            |$s, value, _| {
                $place = match $crate::keys::as_text(value)? {
                    $($text => $variant,)+
                    _ => return Err($crate::keys::mismatch(value)),
                };
                Ok(())
            },
        )
    };
}

mod app;
mod audio;
mod color;
mod controls;
mod debug;
mod display;
mod drag;
mod frame;
mod game;
mod graphics;
mod interface;
mod modern;
mod paths;
mod wallpaper;
mod window;

/// The sections of `settings.toml` in file order, each with its keys.
static SECTIONS: &[&[Key]] = &[
    paths::KEYS,
    app::KEYS,
    game::KEYS,
    window::KEYS,
    display::KEYS,
    interface::KEYS,
    graphics::KEYS,
    color::KEYS,
    frame::KEYS,
    audio::KEYS,
    modern::KEYS,
    wallpaper::KEYS,
    controls::KEYS,
    drag::KEYS,
    debug::KEYS,
];

/// Every key of `settings.toml`, grouped by section in file order.
pub fn keys() -> impl Iterator<Item = &'static Key> + Clone {
    SECTIONS.iter().flat_map(|keys| keys.iter())
}

/// The key `section.key`, if it exists.
pub fn key(name: &str) -> Option<&'static Key> {
    static INDEX: LazyLock<HashMap<&'static str, &'static Key>> =
        LazyLock::new(|| keys().map(|key| (key.name, key)).collect());
    INDEX.get(name).copied()
}

/// The sections of the file, in order.
pub(crate) fn sections() -> &'static [&'static str] {
    static NAMES: LazyLock<Vec<&'static str>> =
        LazyLock::new(|| SECTIONS.iter().filter_map(|keys| keys.first()).map(Key::section).collect());
    &NAMES
}

/// The keys of one section, without the section prefix, in order.
#[cfg(test)]
pub(crate) fn section_keys(section: &str) -> Vec<&'static str> {
    keys().filter(|key| key.section() == section).map(Key::short_name).collect()
}

/// The error for an unknown `section.key`; its message lists the keys of the section, or the sections when that is
/// unknown.
pub(crate) fn unknown_key(name: &str) -> SettingsError {
    SettingsError::UnknownKey { name: name.to_owned() }
}

/// The settings file written on first run: every key commented out with its default, grouped in sections.
pub fn default_settings_text() -> String {
    let mut text = String::from(
        "# OpenOsaka settings (TOML), written on first run. Every key below is commented out and shows its\n\
         # default: uncomment a line and change the value to override it. Unknown sections, unknown keys and invalid\n\
         # values are errors. Command-line options (--set KEY=VALUE, --content DIR) override this file.\n\
         # `openosaka config explain` describes every key.\n\
         #\n\
         # Scope: `window` and `wallpaper` keys are read by that frontend only. A `shared` key is read by both, and a\n\
         # table named after a frontend, e.g. [wallpaper.controls], gives it a value of that frontend's own. An\n\
         # `install` key is one value for both. Edits apply on save unless marked (restart required).\n",
    );
    let mut section = "";
    for key in keys() {
        if key.section() != section {
            section = key.section();
            text.push_str(&format!("\n[{section}]\n"));
        }
        text.push('\n');
        for line in wrap(key.doc, WRAP_COLUMNS - 2) {
            text.push_str(&format!("# {line}\n"));
        }
        let restart = if key.reloadable() { "" } else { " (restart required)" };
        text.push_str(&format!("# Values: {}\n# Scope: {}{restart}\n", key.values, key.scope.as_str()));
        text.push_str(&commented_default(key));
        text.push('\n');
    }
    text
}

/// `# key = default` (`# key =` for a key that is unset by default), without a line ending.
pub(crate) fn commented_default(key: &Key) -> String {
    format!("# {} = {}", key.short_name(), key.default).trim_end().to_owned()
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if line.chars().count() + 1 + word.chars().count() <= width => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::defaults::{DEFAULT_JOURNAL_KEEP, RESOLUTION_BIG};
    use crate::{AudioSettings, GameSettings, WindowSettings};

    /// One or two sentences per key keep the settings file readable.
    const MAX_DOC_CHARS: usize = 160;

    fn base() -> &'static Path {
        Path::new("/cfg dir")
    }

    #[test]
    fn names_are_unique_grouped_by_section_and_documented() {
        let mut seen = std::collections::HashSet::new();
        let mut closed: Vec<&str> = Vec::new();
        let mut open = "";
        for key in keys() {
            assert!(seen.insert(key.name), "{} is listed twice", key.name);
            assert!(key.name.contains('.') && !key.doc.is_empty() && !key.values.is_empty(), "{}", key.name);
            assert!(!key.doc.contains(" = "), "{}: a doc line could look like a setting", key.name);
            if key.section() != open {
                assert!(!closed.contains(&key.section()), "{} is split across sections", key.name);
                closed.push(open);
                open = key.section();
            }
        }
        assert_eq!(
            sections(),
            [
                "paths",
                "app",
                "game",
                "window",
                "display",
                "interface",
                "graphics",
                "color",
                "frame",
                "audio",
                "modern",
                "wallpaper",
                "controls",
                "drag",
                "debug"
            ]
        );
    }

    /// Every default is a valid value of its key, every enum value round-trips through the field, and the human
    /// `values` text names every enum choice.
    #[test]
    fn defaults_enum_values_and_getters_are_consistent() {
        for key in keys() {
            if !key.default.is_empty() {
                let parsed: toml::Table =
                    format!("v = {}", key.default).parse().unwrap_or_else(|e| panic!("{}: {e}", key.name));
                key.check(&parsed["v"]).unwrap_or_else(|e| panic!("default of {}: {e}", key.name));
            }
            if let Kind::Enum(values) = key.kind {
                for value in values {
                    assert!(key.values.contains(&format!("\"{value}\"")), "{} does not list {value}", key.name);
                    let mut settings = Settings::default();
                    let parsed = key.parse_cli(value).unwrap();
                    key.apply(&mut settings, &parsed, base()).unwrap();
                    assert_eq!(key.get(&settings), Some(Value::String((*value).to_owned())), "{}", key.name);
                }
            }
            match key.kind {
                Kind::UInt { min, max } if key.values.starts_with("integer ") && key.values.contains("..=") => {
                    assert_eq!(key.values, format!("integer {min}..={max}"), "{}", key.name);
                }
                Kind::Bool => assert_eq!(key.values, "true | false", "{}", key.name),
                _ => {}
            }
        }
    }

    /// A panel that picks widgets from [`Key::control`] sees the same choices, limits and kinds as the file accepts.
    #[test]
    fn control_matches_what_the_key_accepts() {
        for key in keys() {
            match (key.control(), key.kind) {
                (Control::Choice(words), Kind::Enum(values)) => {
                    assert_eq!(words, values, "{}", key.name);
                    for word in words {
                        assert!(key.values.contains(&format!("\"{word}\"")), "{} does not list {word}", key.name);
                    }
                }
                (Control::Scale { min, max }, Kind::Scale { min_milli, max_milli }) => {
                    assert_eq!((min, max), (min_milli as f32 / 1000.0, max_milli as f32 / 1000.0), "{}", key.name);
                }
                (Control::SignedScale { min, max }, Kind::SignedScale { min_milli, max_milli }) => {
                    assert_eq!((min, max), (min_milli as f32 / 1000.0, max_milli as f32 / 1000.0), "{}", key.name);
                }
                (Control::UInt { min, max }, Kind::UInt { min: kind_min, max: kind_max }) => {
                    assert_eq!((min, max), (kind_min, kind_max), "{}", key.name);
                }
                (Control::Bool, Kind::Bool)
                | (Control::Float, Kind::Float)
                | (Control::FloatList, Kind::FloatList)
                | (Control::Path, Kind::Path)
                | (Control::Text, Kind::Text)
                | (Control::Binding, Kind::Binding) => {}
                (control, kind) => panic!("{}: {control:?} for {kind:?}", key.name),
            }
        }
        assert_eq!(key("graphics.mipmap_bias").map(Key::control), Some(Control::SignedScale { min: -2.0, max: 2.0 }));
        assert_eq!(key("audio.volume").map(Key::control), Some(Control::UInt { min: 0, max: 100 }));
    }

    #[test]
    fn menu_keys_take_their_values_and_refuse_the_rest() {
        let mut settings = Settings::default();
        let apply = |settings: &mut Settings, name: &str, text: &str| {
            let key = key(name).unwrap();
            key.apply(settings, &key.parse_cli(text)?, base())
        };
        apply(&mut settings, "window.menu", "original").unwrap();
        apply(&mut settings, "interface.text_size", "130").unwrap();
        apply(&mut settings, "interface.menu_theme", "dark").unwrap();
        assert_eq!(settings.window.menu, crate::MenuKind::Original);
        assert_eq!((settings.interface.text_size, settings.interface.menu_theme), (130, crate::MenuTheme::Dark));
        assert_eq!(
            apply(&mut settings, "interface.text_size", "131").unwrap_err().to_string(),
            "`interface.text_size` must be an integer 55..=130 (found 131)"
        );
        assert!(apply(&mut settings, "interface.text_size", "54").is_err());
        assert!(apply(&mut settings, "interface.menu_dim", "61").is_err());
        assert!(apply(&mut settings, "window.menu", "both").is_err());
    }

    /// The documented defaults, set explicitly, equal [`Settings::default`] except where a default stays `None`
    /// (resolved at use): the same values the `Option` fields take when the file states them.
    #[test]
    fn every_documented_default_set_explicitly_matches_the_default_settings() {
        let mut text = String::new();
        let mut section = "";
        for key in keys().filter(|key| !key.default.is_empty()) {
            if key.section() != section {
                section = key.section();
                text.push_str(&format!("[{section}]\n"));
            }
            text.push_str(&format!("{} = {}\n", key.short_name(), key.default));
        }
        let explicit = crate::parse(&text, base(), None).unwrap();
        let expected = Settings {
            content: Some(base().join("content")),
            mods: Some(base().join("mods")),
            window: WindowSettings {
                size: Some((800, 600)),
                fix_position: Some(false),
                topmost: Some(false),
                ..WindowSettings::default()
            },
            resolution: Some(RESOLUTION_BIG),
            game: GameSettings {
                camera_auto: Some(true),
                hirahira: Some(true),
                persistence: Some(true),
                ..GameSettings::default()
            },
            audio: AudioSettings { enabled: Some(true), ..AudioSettings::default() },
            ..Settings::default()
        };
        assert_eq!(explicit, expected);
        for key in keys().filter(|key| !key.default.is_empty() && !matches!(key.kind, Kind::Path)) {
            let documented: toml::Table = format!("v = {}", key.default).parse().unwrap();
            assert_eq!(key.get(&explicit).as_ref(), documented.get("v"), "{}", key.name);
        }
        assert_eq!(Settings::default().debug.journal_keep, DEFAULT_JOURNAL_KEEP);
    }

    #[test]
    fn the_generated_default_file_parses_to_the_default_settings_and_documents_every_key() {
        let text = default_settings_text();
        assert_eq!(crate::parse(&text, base(), None).unwrap(), Settings::default());
        for key in keys() {
            assert!(text.contains(&commented_default(key)), "{} missing from the default file", key.name);
        }
        assert!(
            text.contains("\n[graphics]\n")
                && text.contains("# Values: \"auto\" | \"vulkan\" | \"dx12\" | \"opengl\"\n")
        );
        for key in keys() {
            for line in wrap(key.doc, WRAP_COLUMNS - 2) {
                assert!(line.chars().count() <= WRAP_COLUMNS - 2 || !line.contains(' '), "{}: {line}", key.name);
            }
        }
    }

    #[test]
    fn every_key_doc_stays_short() {
        let long: Vec<_> = keys().filter(|key| key.doc.chars().count() > MAX_DOC_CHARS).map(|key| key.name).collect();
        assert!(long.is_empty(), "docs over {MAX_DOC_CHARS} characters: {long:?}");
    }

    #[test]
    fn parse_cli_takes_the_plain_text_of_every_kind() {
        let value = |name: &str, text: &str| key(name).unwrap().parse_cli(text);
        assert_eq!(value("frame.present_mode", "mailbox").unwrap(), Value::String("mailbox".into()));
        assert_eq!(value("frame.present_mode", "fifo-relaxed").unwrap(), Value::String("fifo-relaxed".into()));
        assert_eq!(value("frame.latency", "3").unwrap(), Value::Integer(3));
        assert_eq!(value("audio.volume", "40").unwrap(), Value::Integer(40));
        assert_eq!(value("game.speed", "2").unwrap(), Value::Float(2.0));
        assert_eq!(value("graphics.backend", "vulkan").unwrap(), Value::String("vulkan".into()));
        assert_eq!(value("paths.content", "my content/pack#1").unwrap(), Value::String("my content/pack#1".into()));
        assert_eq!(
            value("game.speed_presets", "0.5, 3,10000").unwrap(),
            Value::Array(vec![Value::Float(0.5), Value::Float(3.0), Value::Float(10000.0)])
        );
        assert_eq!(
            value("game.speed_presets", "[1, 2.5]").unwrap(),
            Value::Array(vec![Value::Float(1.0), Value::Float(2.5)])
        );
        assert_eq!(value("controls.speed_key", "q").unwrap(), Value::String("q".into()));
        assert_eq!(value("graphics.mipmap_bias", "-1.5").unwrap(), Value::Float(-1.5));
        assert_eq!(value("graphics.upscale_filter", "bicubic").unwrap(), Value::String("bicubic".into()));
        assert_eq!(value("graphics.antialiasing", "msaa4").unwrap(), Value::String("msaa4".into()));
        assert_eq!(
            value("graphics.antialiasing", "msaa16").unwrap_err().to_string(),
            "`graphics.antialiasing` must be \"off\", \"msaa2\", \"msaa4\" or \"msaa8\" (found \"msaa16\")"
        );
        assert_eq!(value("graphics.post_aa", "fxaa").unwrap(), Value::String("fxaa".into()));
        assert_eq!(value("graphics.post_aa", "smaa").unwrap(), Value::String("smaa".into()));
        assert_eq!(value("graphics.post_aa", "off").unwrap(), Value::String("off".into()));
        assert_eq!(
            value("graphics.post_aa", "taa").unwrap_err().to_string(),
            "`graphics.post_aa` must be \"off\", \"fxaa\" or \"smaa\" (found \"taa\")"
        );
        assert_eq!(value("graphics.sharpen", "100").unwrap(), Value::Integer(100));
        assert_eq!(value("color.gamma", "0.2").unwrap(), Value::Float(0.2));
        assert_eq!(value("color.gamma", "3").unwrap(), Value::Float(3.0));
        assert_eq!(value("color.contrast", "200").unwrap(), Value::Integer(200));
        assert_eq!(value("color.saturation", "0").unwrap(), Value::Integer(0));
        assert_eq!(
            value("graphics.mipmap_bias", "2.5").unwrap_err().to_string(),
            "`graphics.mipmap_bias` must be a number -2..=2 (found 2.5)"
        );
        assert_eq!(
            value("frame.present_mode", "vsync").unwrap_err().to_string(),
            "`frame.present_mode` must be \"fifo\", \"fifo-relaxed\", \"mailbox\" or \"immediate\" (found \"vsync\")"
        );
        assert_eq!(
            value("frame.latency", "4").unwrap_err().to_string(),
            "`frame.latency` must be an integer 1..=3 (found 4)"
        );
        assert!(value("frame.latency", "0").is_err());
        assert_eq!(
            value("audio.volume", "101").unwrap_err().to_string(),
            "`audio.volume` must be an integer 0..=100 (found 101)"
        );
        assert_eq!(
            value("graphics.backend", "metal").unwrap_err().to_string(),
            "`graphics.backend` must be \"auto\", \"vulkan\", \"dx12\" or \"opengl\" (found \"metal\")"
        );
        for (name, text) in [
            ("audio.volume", "-1"),
            ("audio.volume", "x"),
            ("game.speed", "0"),
            ("game.speed", "-1"),
            ("game.speed", "inf"),
            ("game.speed", "0.0001"),
            ("game.speed_presets", "1,,2"),
            ("game.speed_presets", ""),
            ("controls.speed_key", "F13"),
            ("controls.speed_key", "F0"),
            ("controls.speed_key", "F+1"),
            ("controls.speed_key", "ab"),
            ("game.seed", "4294967296"),
            ("game.seed", "-1"),
            ("paths.content", ""),
            ("wallpaper.output", ""),
            ("graphics.mipmap_bias", "-2.001"),
            ("graphics.mipmap_bias", "nan"),
            ("graphics.anisotropy", "0"),
            ("graphics.anisotropy", "17"),
            ("graphics.sharpen", "101"),
            ("graphics.sharpen", "-1"),
            ("graphics.upscale_filter", "lanczos"),
            ("color.gamma", "0.199"),
            ("color.gamma", "3.001"),
            ("color.contrast", "201"),
            ("color.saturation", "201"),
            ("color.saturation", "-1"),
        ] {
            assert!(value(name, text).is_err(), "{name}={text}");
        }
    }

    #[test]
    fn unknown_keys_list_their_section() {
        assert_eq!(
            unknown_key("display.x").to_string(),
            format!("unknown key `display.x`; keys of [display]: {}", section_keys("display").join(", "))
        );
        assert!(unknown_key("nope").to_string().contains("sections: paths, app"));
        assert!(unknown_key("nope.key").to_string().contains("sections: paths, app"));
        assert!(section_keys("graphics").contains(&"backend") && !section_keys("display").contains(&"backend"));
        assert_eq!(key("graphics.backend").map(Key::short_name), Some("backend"));
        assert!(key("display.nope").is_none());
    }
}
