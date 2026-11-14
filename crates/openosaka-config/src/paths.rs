//! Where things live: the default settings file and profile directories, and the persistence options
//! (`--persistence`, `--save-dir`, `--recover-backup`) resolved into a profile.

use crate::{Settings, SettingsError};
use std::ffi::OsString;
use std::path::PathBuf;

/// Default settings file location; `env` looks up an environment variable.
pub fn default_path(env: impl Fn(&str) -> Option<OsString>, windows: bool) -> Option<PathBuf> {
    let set = |key: &str| env(key).filter(|value| !value.is_empty());
    if windows {
        return set("APPDATA").map(|dir| PathBuf::from(dir).join("OpenOsaka").join("settings.toml"));
    }
    let base = match set("XDG_CONFIG_HOME") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(set("HOME")?).join(".config"),
    };
    Some(base.join("openosaka").join("settings.toml"))
}

/// Default profile directory: absolute nonempty `$XDG_STATE_HOME/openosaka`, else
/// `$HOME/.local/state/openosaka` (relative or empty `XDG_STATE_HOME` is ignored per the XDG
/// rules); Windows `%LOCALAPPDATA%/OpenOsaka`. `None` when no base is available: the caller must
/// then require an explicit `save_dir`, never fall back to the current directory.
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

/// Persistence options of the command line (`--persistence on|off`, `--save-dir PATH`,
/// `--recover-backup`), shared by every frontend.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PersistenceCli {
    /// `--persistence` value; `None` when not given.
    pub mode: Option<bool>,
    /// `--save-dir` value.
    pub save_dir: Option<PathBuf>,
    /// `--recover-backup` was given.
    pub recover: bool,
}

/// A resolved, enabled profile: where it lives and the one-shot startup action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Persistence {
    /// Directory that holds the save files.
    pub dir: PathBuf,
    /// Explicitly restore the backup over a malformed or missing primary.
    pub recover: bool,
}

impl Settings {
    /// Resolves the effective profile. Ordinary (windowed/wallpaper) runs default to on; `stateless`
    /// (headless or capture) runs default to off and reach a profile only through an explicit CLI
    /// `--persistence on` together with an explicit CLI `--save-dir`: a file `persistence=on` alone is an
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
        if stateless && (cli.mode != Some(true) || cli.save_dir.is_none()) {
            return Err(SettingsError::StatelessProfile);
        }
        let dir = cli
            .save_dir
            .or_else(|| self.save_dir.clone())
            .or_else(|| default_state_dir(env, windows))
            .ok_or(SettingsError::NoStateDir)?;
        Ok(Some(Persistence { dir, recover: cli.recover }))
    }
}
