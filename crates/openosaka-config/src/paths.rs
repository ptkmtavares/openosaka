//! Where things live: the default settings file and state directory, the saves directory, the name of the save that
//! plays, and the persistence options (`--persistence`, `--saves-dir`, `--recover-backup`) resolved into a profile.

use crate::{Settings, SettingsError, names};
use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;

/// Folder of the saves inside the default state directory.
const SAVES_DIR: &str = "saves";

/// Default settings file location; `env` looks up an environment variable.
pub fn default_path(env: impl Fn(&str) -> Option<OsString>, windows: bool) -> Option<PathBuf> {
    let set = |key: &str| env(key).filter(|value| !value.is_empty());
    if windows {
        return set("APPDATA").map(|dir| PathBuf::from(dir).join("OpenOsaka").join("settings.toml"));
    }
    let base = match set("XDG_CONFIG_HOME").map(PathBuf::from).filter(|dir| dir.is_absolute()) {
        Some(dir) => dir,
        None => PathBuf::from(set("HOME")?).join(".config"),
    };
    Some(base.join("openosaka").join("settings.toml"))
}

/// Default state directory: absolute nonempty `$XDG_STATE_HOME/openosaka`, else
/// `$HOME/.local/state/openosaka` (relative or empty `XDG_STATE_HOME` is ignored per the XDG
/// rules); Windows `%LOCALAPPDATA%/OpenOsaka`. `None` when no base is available: the caller must
/// then require an explicit `saves` directory, never fall back to the current directory.
pub fn default_state_dir(env: impl Fn(&str) -> Option<OsString>, windows: bool) -> Option<PathBuf> {
    let set = |key: &str| env(key).filter(|value| !value.is_empty());
    if windows {
        return set("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("OpenOsaka"));
    }
    let base = match set("XDG_STATE_HOME").map(PathBuf::from).filter(|dir| dir.is_absolute()) {
        Some(dir) => dir,
        None => PathBuf::from(set("HOME")?).join(".local").join("state"),
    };
    Some(base.join("openosaka"))
}

/// Folder of the bug-report zips (`openosaka report`) inside the state directory.
pub const REPORTS_DIR: &str = "reports";

/// Default folder of the bug-report zips: [`REPORTS_DIR`] in the [`default_state_dir`]; `None` without one.
pub fn default_reports_dir(env: impl Fn(&str) -> Option<OsString>, windows: bool) -> Option<PathBuf> {
    default_state_dir(env, windows).map(|state| state.join(REPORTS_DIR))
}

/// The folders a menu offers to open: where the saves are and where the bug reports go.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserFolders {
    /// The folder that holds the saves; `None` when persistence is off.
    pub saves: Option<PathBuf>,
    /// The folder of the bug-report zips ([`default_reports_dir`]); `None` without a state directory.
    pub reports: Option<PathBuf>,
}

impl UserFolders {
    /// The folders of `persistence` (`None` is persistence off) in the environment of this process.
    pub fn of(persistence: Option<&Persistence>) -> Self {
        Self {
            saves: persistence.map(|persistence| persistence.saves.root.clone()),
            reports: default_reports_dir(|key| std::env::var_os(key), cfg!(windows)),
        }
    }
}

/// The name of a save: the folder of the saves directory that holds it. The same rule as a preset name (lowercase
/// letters, digits, `-` and `_`, starting with a letter or digit, not a Windows device name), so it is never a path or an
/// option.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SaveName(String);

impl SaveName {
    /// The save that exists from the first run and plays while `game.save` is not set.
    pub const DEFAULT: &'static str = "default";

    /// `name` as a save name, or [`SettingsError::BadSaveName`].
    pub fn new(name: &str) -> Result<Self, SettingsError> {
        if names::is_name(name) {
            Ok(Self(name.to_owned()))
        } else {
            Err(SettingsError::BadSaveName { name: name.to_owned() })
        }
    }

    /// The name as text, which is also the save's folder name.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for SaveName {
    fn default() -> Self {
        Self(Self::DEFAULT.to_owned())
    }
}

impl fmt::Display for SaveName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::str::FromStr for SaveName {
    type Err = SettingsError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::new(text)
    }
}

/// Persistence options of the command line (`--persistence on|off`, `--saves-dir PATH`,
/// `--recover-backup`), shared by every frontend.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PersistenceCli {
    /// `--persistence` value; `None` when not given.
    pub mode: Option<bool>,
    /// `--saves-dir` value.
    pub saves_dir: Option<PathBuf>,
    /// `--recover-backup` was given.
    pub recover: bool,
}

/// The directory that holds the saves, one folder per save, and the folder where a single profile may sit directly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavesDir {
    /// The directory of the saves.
    pub root: PathBuf,
    /// The default state directory when `root` is the default saves directory: a profile sitting directly in it is
    /// adopted as the `default` save. `None` for a directory the user chose.
    pub legacy: Option<PathBuf>,
}

/// A resolved, enabled profile: the save of this run and the one-shot startup action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Persistence {
    /// Where the saves live.
    pub saves: SavesDir,
    /// The save that this run reads and writes.
    pub save: SaveName,
    /// Explicitly restore the backup over a malformed or missing primary.
    pub recover: bool,
}

impl Persistence {
    /// The save `save` of the directory `root`, with nothing to adopt and no recovery.
    pub fn new(root: PathBuf, save: SaveName) -> Self {
        Self { saves: SavesDir { root, legacy: None }, save, recover: false }
    }

    /// The directory of the save of this run: the files of its profile live here.
    pub fn dir(&self) -> PathBuf {
        self.saves.root.join(self.save.as_str())
    }
}

impl Settings {
    /// The saves directory: `--saves-dir`, else `paths.saves`, else `saves` in the default state directory.
    pub fn saves_dir(
        &self,
        cli: Option<PathBuf>,
        env: impl Fn(&str) -> Option<OsString>,
        windows: bool,
    ) -> Result<SavesDir, SettingsError> {
        if let Some(root) = cli.or_else(|| self.saves.clone()) {
            return Ok(SavesDir { root, legacy: None });
        }
        let state = default_state_dir(env, windows).ok_or(SettingsError::NoStateDir)?;
        Ok(SavesDir { root: state.join(SAVES_DIR), legacy: Some(state) })
    }

    /// Resolves the effective profile. Ordinary (windowed/wallpaper) runs default to on; `stateless`
    /// (headless or capture) runs default to off and reach a profile only through an explicit CLI
    /// `--persistence on` together with an explicit CLI `--saves-dir`: a file `persistence=on` alone is an
    /// error, never a silent skip or a user-profile access. `--recover-backup` needs an enabled profile.
    pub fn persistence(
        &self,
        cli: PersistenceCli,
        stateless: bool,
        env: impl Fn(&str) -> Option<OsString>,
        windows: bool,
    ) -> Result<Option<Persistence>, SettingsError> {
        let on = cli.mode.or(self.persistence).unwrap_or(!stateless);
        if !on {
            if cli.recover {
                return Err(SettingsError::RecoverNeedsProfile);
            }
            return Ok(None);
        }
        if stateless && (cli.mode != Some(true) || cli.saves_dir.is_none()) {
            return Err(SettingsError::StatelessProfile);
        }
        let saves = self.saves_dir(cli.saves_dir, env, windows)?;
        Ok(Some(Persistence { saves, save: self.save.clone(), recover: cli.recover }))
    }
}
