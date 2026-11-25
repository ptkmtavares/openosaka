//! Which frontend reads a setting ([`Scope`]) and where a setting's value is stated ([`Address`]).

use crate::Mode;
use crate::error::SettingsError;
use crate::keys::{self, Key};

impl Mode {
    /// Both frontends, in the order the file lists their tables.
    pub const ALL: [Mode; 2] = [Mode::Window, Mode::Wallpaper];

    /// The name of the frontend: the table of the settings file that overrides the shared settings for it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Mode::Window => "window",
            Mode::Wallpaper => "wallpaper",
        }
    }
}

/// Who reads a setting. Every key of the registry has one, and it is what the user sees in `config explain`, in the
/// generated settings file and in the settings documentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Both frontends read it from the same table (`[controls]`); each one may state its own value in the table named
    /// after it (`[wallpaper.controls]`).
    Shared,
    /// Only the window reads it.
    Window,
    /// Only the wallpaper reads it.
    Wallpaper,
    /// One value for the whole installation, read by whichever frontend needs it: where things live and which
    /// frontend starts. It cannot differ by frontend.
    Install,
}

impl Scope {
    /// Whether the frontend `mode` reads a setting of this scope.
    pub const fn reads(self, mode: Mode) -> bool {
        match self {
            Scope::Shared | Scope::Install => true,
            Scope::Window => matches!(mode, Mode::Window),
            Scope::Wallpaper => matches!(mode, Mode::Wallpaper),
        }
    }

    /// Whether a frontend's own table may hold a setting of this scope.
    pub const fn overridable(self) -> bool {
        matches!(self, Scope::Shared)
    }

    /// The word the listings print: `shared`, `window`, `wallpaper` or `install`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Scope::Shared => "shared",
            Scope::Window => "window",
            Scope::Wallpaper => "wallpaper",
            Scope::Install => "install",
        }
    }

    /// One line that says who reads a setting of this scope and whether a frontend may differ.
    pub const fn describe(self) -> &'static str {
        match self {
            Scope::Shared => "window and wallpaper; each may state its own value",
            Scope::Window => "window only",
            Scope::Wallpaper => "wallpaper only",
            Scope::Install => "window and wallpaper, one value",
        }
    }
}

/// Where the value of a setting is stated: its key, and the frontend whose own table holds it. `[controls]` holds the
/// shared value; `[wallpaper.controls]` holds the one the wallpaper reads instead.
#[derive(Debug, Clone, Copy)]
pub struct Address {
    /// The frontend whose table holds the value; `None` is the shared table.
    pub mode: Option<Mode>,
    /// The key.
    pub key: &'static Key,
}

impl Address {
    /// The shared value of `key`.
    pub const fn shared(key: &'static Key) -> Self {
        Self { mode: None, key }
    }

    /// The value of `key` that only `mode` reads; an error when the key is not [`Scope::Shared`].
    pub fn of(mode: Mode, key: &'static Key) -> Result<Self, SettingsError> {
        if key.scope.overridable() {
            Ok(Self { mode: Some(mode), key })
        } else {
            Err(SettingsError::NotPerFrontend { mode, key: key.name, scope: key.scope })
        }
    }

    /// The table of the settings file that holds the value: `controls` or `wallpaper.controls`.
    pub fn table(&self) -> String {
        match self.mode {
            Some(mode) => format!("{}.{}", mode.as_str(), self.key.section()),
            None => self.key.section().to_owned(),
        }
    }

    /// The name that `--set` takes: `controls.camera_key` or `wallpaper.controls.camera_key`.
    pub fn name(&self) -> String {
        match self.mode {
            Some(mode) => format!("{}.{}", mode.as_str(), self.key.name),
            None => self.key.name.to_owned(),
        }
    }
}

/// The setting a `--set` or `config` name stands for: `section.key` is the shared value and `window.section.key` or
/// `wallpaper.section.key` the value of that frontend. A name of another shape, a key that does not exist and a key
/// that the frontends do not share (see [`Scope::overridable`]) are errors.
pub fn locate(name: &str) -> Result<Address, SettingsError> {
    for mode in Mode::ALL {
        if let Some(key_name) = name.strip_prefix(mode.as_str()).and_then(|rest| rest.strip_prefix('.'))
            && key_name.contains('.')
        {
            let key = keys::key(key_name).ok_or_else(|| keys::unknown_key(name))?;
            return Address::of(mode, key);
        }
    }
    keys::key(name).map(Address::shared).ok_or_else(|| keys::unknown_key(name))
}
