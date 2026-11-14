//! Command-line arguments shared by the frontends (`openosaka-app`, `openosaka-wallpaper`): where the settings come from
//! ([`SettingsArgs`]) and the profile options ([`PersistenceArgs`]).
use std::{io, path::PathBuf};

use clap::Args;

use crate::{Overrides, PersistenceCli, Settings, SettingsError, keys};

/// The settings every frontend reads: the file, the content directory and `--set` overrides.
/// Precedence: defaults < file < `--set` < `--content`.
#[derive(Args, Clone, Debug, Default)]
pub struct SettingsArgs {
    /// Settings file (TOML). Created with documented defaults when it does not exist; default: the user config
    /// directory (`openosaka config path` prints it)
    #[arg(long, global = true, value_name = "FILE")]
    pub config: Option<PathBuf>,
    /// Imported game content directory (made by `openosaka import`); wins over `paths.content` and `--set paths.content=`
    #[arg(long, global = true, value_name = "DIR")]
    pub content: Option<PathBuf>,
    /// Override one setting for this run, e.g. `--set display.vsync=off`; repeatable (`openosaka config explain` lists the keys)
    #[arg(short = 's', long = "set", global = true, value_name = "KEY=VALUE", value_parser = parse_set)]
    pub set: Vec<(String, String)>,
}

/// `KEY=VALUE`, split at the first `=`; KEY must be a settings key.
fn parse_set(text: &str) -> Result<(String, String), SettingsError> {
    let (name, value) = text.split_once('=').ok_or_else(|| SettingsError::NotKeyValue { text: text.to_owned() })?;
    if keys::key(name).is_none() {
        return Err(keys::unknown_key(name));
    }
    Ok((name.to_owned(), value.to_owned()))
}

impl SettingsArgs {
    /// The command-line values that win over the file.
    pub fn overrides(&self) -> Overrides {
        Overrides { content: self.content.clone(), set: self.set.clone() }
    }

    /// The settings of a run: the file (created with the defaults when it does not exist) with the overrides applied.
    pub fn load(&self) -> io::Result<Settings> {
        self.with_overrides(Settings::load_or_create(self.config.as_deref())?)
    }

    /// Like [`SettingsArgs::load`], but never creates a file: a missing default file means the defaults.
    pub fn load_existing(&self) -> io::Result<Settings> {
        self.with_overrides(Settings::load(self.config.as_deref())?)
    }

    fn with_overrides(&self, settings: Settings) -> io::Result<Settings> {
        settings
            .with_overrides(&self.overrides())
            .map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))
    }
}

/// The profile options of a run.
#[derive(Args, Clone, Debug, Default)]
pub struct PersistenceArgs {
    /// Keep progress in the profile (`on`, the default for ordinary runs) or play without saving (`off`)
    #[arg(long, value_name = "on|off", value_parser = parse_on_off)]
    pub persistence: Option<bool>,
    /// Directory of the profile; default `paths.save_dir`, else the user state directory
    #[arg(long, value_name = "DIR")]
    pub save_dir: Option<PathBuf>,
    /// Restore the backup save over a malformed or missing primary save
    #[arg(long)]
    pub recover_backup: bool,
}

fn parse_on_off(text: &str) -> Result<bool, SettingsError> {
    match text {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err(SettingsError::NotOnOff),
    }
}

impl PersistenceArgs {
    /// The options as [`Settings::persistence`] takes them.
    pub fn into_cli(self) -> PersistenceCli {
        PersistenceCli { mode: self.persistence, save_dir: self.save_dir, recover: self.recover_backup }
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    #[derive(Parser)]
    struct Probe {
        #[command(flatten)]
        settings: SettingsArgs,
        #[command(flatten)]
        persistence: PersistenceArgs,
    }

    fn parse(args: &[&str]) -> Result<Probe, clap::Error> {
        Probe::try_parse_from(["probe"].into_iter().chain(args.iter().copied()))
    }

    #[test]
    fn set_pairs_split_at_the_first_equals_and_check_the_key() {
        let probe = parse(&["--set", "paths.content=/a=b", "-s", "display.vsync=off"]).unwrap();
        assert_eq!(
            probe.settings.overrides().set,
            vec![("paths.content".to_owned(), "/a=b".to_owned()), ("display.vsync".to_owned(), "off".to_owned())]
        );
        let unknown = parse(&["--set", "display.nope=1"]).err().unwrap().to_string();
        assert!(unknown.contains("unknown key `display.nope`"), "{unknown}");
        assert!(parse(&["--set", "display.vsync"]).is_err());
    }

    #[test]
    fn persistence_flags_become_the_cli_values() {
        let cli =
            parse(&["--persistence", "off", "--save-dir", "d", "--recover-backup"]).unwrap().persistence.into_cli();
        assert_eq!(cli, PersistenceCli { mode: Some(false), save_dir: Some("d".into()), recover: true });
        assert!(parse(&["--persistence", "maybe"]).is_err());
        assert_eq!(parse(&[]).unwrap().persistence.into_cli(), PersistenceCli::default());
    }
}
