//! Command-line arguments shared by the frontends (`openosaka-app`, `openosaka-wallpaper`): where the settings come from
//! ([`SettingsArgs`]) and the profile options ([`PersistenceArgs`]).
use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use clap::Args;

use crate::{Backend, Gpu, Mode, Overrides, Persistence, Settings, SettingsError, locate, presets};

/// The settings every frontend reads: the file, the content directory, a preset and `--set` overrides.
/// Precedence: defaults < file < the tables of the running frontend in the file < `--preset` < `--set` < `--content`.
#[derive(Args, Clone, Debug, Default)]
pub struct SettingsArgs {
    /// Settings file (TOML); default: the user config directory (`openosaka config path` prints it). Some commands create
    /// a missing file with defaults; others require an explicitly selected file to exist.
    #[arg(long, global = true, value_name = "FILE")]
    pub config: Option<PathBuf>,
    /// Imported game content directory (made by `openosaka import`); wins over `paths.content` and `--set paths.content=`
    #[arg(long, global = true, value_name = "DIR")]
    pub content: Option<PathBuf>,
    /// Apply a preset for this run: `default`, `original`, or one of your own in the `presets` folder next to the
    /// settings file; wins over the file, loses to `--set` (`openosaka config preset list` shows them)
    #[arg(long, global = true, value_name = "NAME", value_parser = parse_preset_name)]
    pub preset: Option<String>,
    /// Override one setting for this run, e.g. `--set frame.present_mode=immediate` or, for one frontend,
    /// `--set wallpaper.controls.camera_key=off`; repeatable (`openosaka config explain` lists the keys)
    #[arg(short = 's', long = "set", global = true, value_name = "KEY=VALUE", value_parser = parse_set, long_help = set_help())]
    pub set: Vec<(String, String)>,
}

/// The registry supplies the same accepted values to both frontends' extended help.
fn set_help() -> &'static str {
    static HELP: LazyLock<String> = LazyLock::new(|| {
        let mut help = String::from(
            "Override a setting for this run; repeat --set for more than one. \
             Shared settings may also be prefixed with window. or wallpaper.\n\
             Example: --set audio.enabled=off\n\nSettings and accepted values:",
        );
        for key in crate::keys::keys() {
            help.push_str("\n  ");
            help.push_str(key.name);
            help.push_str(" = ");
            help.push_str(key.values);
        }
        help.push_str("\n\nFor descriptions and defaults, use `openosaka config explain [KEY]`.");
        help
    });
    HELP.as_str()
}

/// A preset name; whether the preset exists is checked when it is applied.
fn parse_preset_name(text: &str) -> Result<String, SettingsError> {
    presets::check_name(text)?;
    Ok(text.to_owned())
}

/// `KEY=VALUE`, split at the first `=`; KEY must name a setting (`section.key`, or `window.section.key` /
/// `wallpaper.section.key` for the value of one frontend).
fn parse_set(text: &str) -> Result<(String, String), SettingsError> {
    let (name, value) = text.split_once('=').ok_or_else(|| SettingsError::NotKeyValue { text: text.to_owned() })?;
    locate(name)?;
    Ok((name.to_owned(), value.to_owned()))
}

impl SettingsArgs {
    /// The command-line values that win over the file.
    pub fn overrides(&self) -> Overrides {
        Overrides { content: self.content.clone(), preset: self.preset.clone(), set: self.set.clone() }
    }

    /// The settings of a run of the frontend `surface` (`None` for a tool that runs neither): the file, created with
    /// the defaults when it does not exist, with the overrides applied.
    pub fn load(&self, surface: Option<Mode>) -> io::Result<Settings> {
        self.with_overrides(Settings::load_or_create(self.config.as_deref(), surface)?)
    }

    /// Like [`SettingsArgs::load`], but never creates a file: a missing default file means the defaults.
    pub fn load_existing(&self, surface: Option<Mode>) -> io::Result<Settings> {
        self.with_overrides(Settings::load(self.config.as_deref(), surface)?)
    }

    fn with_overrides(&self, settings: Settings) -> io::Result<Settings> {
        settings.with_overrides(&self.overrides()).map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))
    }
}

/// The profile options of a run.
#[derive(Args, Clone, Debug, Default)]
pub struct PersistenceArgs {
    /// Keep progress in the profile (`on`, the default for ordinary runs) or play without saving (`off`)
    #[arg(long, value_name = "on|off", value_parser = parse_on_off)]
    pub persistence: Option<bool>,
    /// Directory that holds the saves; default `paths.saves`, else `saves` in the user state directory
    #[arg(long, value_name = "DIR")]
    pub saves_dir: Option<PathBuf>,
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

/// Arguments shared by a normal game launch and the wallpaper plugin.
pub fn frontend_args(
    settings: &SettingsArgs,
    seed: Option<u32>,
    persistence: &PersistenceArgs,
    sysfs_root: Option<&Path>,
) -> Vec<OsString> {
    let mut args = shared_frontend_args(
        settings,
        settings.content.as_deref(),
        seed,
        persistence.persistence,
        persistence.saves_dir.as_deref(),
        sysfs_root,
        Handover::Start,
    );
    if persistence.recover_backup {
        args.push("--recover-backup".into());
    }
    args
}

#[derive(Clone, Copy)]
enum Handover {
    Start,
    Switch,
    Restart,
}

fn shared_frontend_args(
    settings: &SettingsArgs,
    content: Option<&Path>,
    seed: Option<u32>,
    persistence: Option<bool>,
    saves_dir: Option<&Path>,
    sysfs_root: Option<&Path>,
    handover: Handover,
) -> Vec<OsString> {
    let mut args = Vec::new();
    if let Some(config) = &settings.config {
        args.extend([OsString::from("--config"), config.into()]);
    }
    if let Some(content) = content {
        args.extend(["--content".into(), content.into()]);
    }
    if let Some(preset) = &settings.preset {
        args.extend(["--preset".into(), preset.into()]);
    }
    for (key, value) in &settings.set {
        let dropped = match handover {
            Handover::Start => false,
            Handover::Switch => matches!(key.as_str(), "app.mode" | "game.initialize"),
            Handover::Restart => key == "game.initialize",
        };
        if dropped {
            continue;
        }
        args.extend(["--set".into(), format!("{key}={value}").into()]);
    }
    if let Some(seed) = seed {
        args.extend(["--seed".into(), seed.to_string().into()]);
    }
    if let Some(on) = persistence {
        args.extend(["--persistence".into(), if on { "on" } else { "off" }.into()]);
    }
    if let Some(dir) = saves_dir {
        args.extend(["--saves-dir".into(), dir.into()]);
    }
    if cfg!(target_os = "linux")
        && let Some(root) = sysfs_root
    {
        args.extend(["--sysfs-root".into(), root.into()]);
    }
    args
}

/// The arguments with which the frontend `mode` checks one choice of backend and adapter: the settings of this run
/// with `backend` and `gpu` over them, and `--check-gpu`.
pub fn gpu_check_args(settings: &SettingsArgs, mode: Mode, backend: Backend, gpu: &Gpu) -> Vec<OsString> {
    let mut settings = settings.clone();
    // The frontend's own keys, given last, win over every other way to set the two.
    settings.set.extend([
        (format!("{}.graphics.backend", mode.as_str()), backend.as_str().to_owned()),
        (format!("{}.graphics.gpu", mode.as_str()), gpu.as_str().to_owned()),
    ]);
    let mut args = frontend_args(&settings, None, &PersistenceArgs::default(), None);
    args.push("--check-gpu".into());
    args
}

/// Preserve the resolved content and profile across a frontend switch, without repeating backup recovery or initialization.
pub fn switch_args(
    settings: &SettingsArgs,
    content: &Path,
    seed: Option<u32>,
    persistence: Option<&Persistence>,
    sysfs_root: Option<&Path>,
    mode: Mode,
) -> Vec<OsString> {
    let mut args = shared_frontend_args(
        settings,
        Some(content),
        seed,
        Some(persistence.is_some()),
        persistence.map(|p| p.saves.as_path()),
        sysfs_root,
        Handover::Switch,
    );
    let mode = match mode {
        Mode::Window => "app.mode=window",
        Mode::Wallpaper => "app.mode=wallpaper",
    };
    args.extend(["--set".into(), mode.into(), "--set".into(), "game.initialize=false".into()]);
    if let Some(persistence) = persistence {
        args.extend(["--set".into(), format!("game.save={}", persistence.save).into()]);
    }
    args
}

/// The arguments of the run that replaces this one after the menu's Restart now: what the command line gave, again,
/// without `game.initialize` (the first run already started the save over) and without `--recover-backup`. Content
/// directory, saves directory and persistence that came from the settings file are read from it again, so a change of
/// them made in the menu applies.
pub fn restart_args(
    settings: &SettingsArgs,
    persistence: &PersistenceArgs,
    seed: Option<u32>,
    sysfs_root: Option<&Path>,
) -> Vec<OsString> {
    shared_frontend_args(
        settings,
        settings.content.as_deref(),
        seed,
        persistence.persistence,
        persistence.saves_dir.as_deref(),
        sysfs_root,
        Handover::Restart,
    )
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;
    use crate::{Persistence, SaveName};

    #[derive(Parser)]
    struct Probe {
        #[command(flatten)]
        settings: SettingsArgs,
        #[command(flatten)]
        persistence: PersistenceArgs,
        #[arg(long)]
        seed: Option<u32>,
        #[arg(long)]
        sysfs_root: Option<PathBuf>,
    }

    fn parse(args: &[&str]) -> Result<Probe, clap::Error> {
        Probe::try_parse_from(["probe"].into_iter().chain(args.iter().copied()))
    }

    #[test]
    fn set_pairs_split_at_the_first_equals_and_check_the_key() {
        let probe = parse(&["--set", "paths.content=/a=b", "-s", "frame.present_mode=immediate"]).unwrap();
        assert_eq!(
            probe.settings.overrides().set,
            vec![
                ("paths.content".to_owned(), "/a=b".to_owned()),
                ("frame.present_mode".to_owned(), "immediate".to_owned())
            ]
        );
        let unknown = parse(&["--set", "display.nope=1"]).err().unwrap().to_string();
        assert!(unknown.contains("unknown key `display.nope`"), "{unknown}");
        assert!(parse(&["--set", "frame.present_mode"]).is_err());
    }

    /// The wallpaper and the window start each other with the command line of the run, so the preset must survive it.
    #[test]
    fn the_preset_is_carried_to_the_frontend_that_takes_over() {
        let probe = parse(&["--preset", "original", "--set", "audio.volume=5"]).unwrap();
        assert_eq!(probe.settings.overrides().preset.as_deref(), Some("original"));
        let text = |args: Vec<OsString>| args.iter().map(|arg| arg.to_string_lossy().into_owned()).collect::<Vec<_>>();
        let start = text(frontend_args(&probe.settings, None, &probe.persistence, None));
        assert_eq!(start, ["--preset", "original", "--set", "audio.volume=5"]);
        let switch = text(switch_args(&probe.settings, Path::new("c"), None, None, None, crate::Mode::Window));
        assert!(switch.windows(2).any(|pair| pair == ["--preset", "original"]), "{switch:?}");
        assert!(parse(&["--preset", "Original"]).is_err() && parse(&["--preset", "a/b"]).is_err());
    }

    #[test]
    fn frontend_arguments_preserve_seed_and_platform_power_root() {
        let probe = parse(&["--preset", "original"]).unwrap();
        let args = frontend_args(&probe.settings, Some(42), &probe.persistence, Some(Path::new("sys")));
        let parsed = Probe::try_parse_from(std::iter::once(OsString::from("probe")).chain(args)).unwrap();
        assert_eq!(parsed.settings.preset.as_deref(), Some("original"));
        assert_eq!(parsed.seed, Some(42));
        assert_eq!(parsed.sysfs_root.as_deref(), cfg!(target_os = "linux").then_some(Path::new("sys")));
    }

    /// The check must run the choice it is asked for, whatever the command line of the run sets.
    #[test]
    fn a_gpu_check_overrides_the_backend_and_the_adapter_of_the_run() {
        let probe = parse(&["--set", "wallpaper.graphics.backend=vulkan", "--set", "graphics.gpu=low-power"]).unwrap();
        for (backend, gpu) in [
            (Backend::Auto, Gpu::Auto),
            (Backend::Vulkan, Gpu::HighPerformance),
            (Backend::Dx12, Gpu::Named("Some = Adapter".into())),
            (Backend::OpenGl, Gpu::LowPower),
        ] {
            let mut args = gpu_check_args(&probe.settings, Mode::Wallpaper, backend, &gpu);
            assert_eq!(args.pop(), Some("--check-gpu".into()));
            let parsed = Probe::try_parse_from(std::iter::once(OsString::from("probe")).chain(args)).unwrap();
            let settings = crate::parse("", Path::new(""), Some(Mode::Wallpaper)).unwrap();
            let settings = settings.with_overrides(&parsed.settings.overrides()).unwrap();
            assert_eq!((settings.graphics.backend, settings.graphics.gpu), (backend, gpu));
        }
    }

    #[test]
    fn persistence_flags_parse_to_their_values() {
        let cli = parse(&["--persistence", "off", "--saves-dir", "d", "--recover-backup"]).unwrap().persistence;
        assert_eq!((cli.persistence, cli.saves_dir, cli.recover_backup), (Some(false), Some("d".into()), true));
        assert!(parse(&["--persistence", "maybe"]).is_err());
        let none = parse(&[]).unwrap().persistence;
        assert_eq!((none.persistence, none.saves_dir, none.recover_backup), (None, None, false));
    }

    /// A restart keeps the command line's overrides and the saves directory, but must not start the save over again.
    #[test]
    fn a_restart_keeps_the_command_line_and_does_not_start_over() {
        let probe = parse(&[
            "--set",
            "game.initialize=true",
            "--set",
            "game.save=x",
            "--set",
            "app.mode=window",
            "--saves-dir",
            "D",
        ])
        .unwrap();
        let args = restart_args(&probe.settings, &probe.persistence, Some(7), None);
        let text = args.iter().map(|arg| arg.to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert!(!text.iter().any(|arg| arg.contains("game.initialize")), "{text:?}");
        assert!(text.windows(2).any(|pair| pair == ["--set", "game.save=x"]), "{text:?}");
        assert!(text.windows(2).any(|pair| pair == ["--set", "app.mode=window"]), "{text:?}");
        assert!(text.windows(2).any(|pair| pair == ["--saves-dir", "D"]), "{text:?}");
        assert!(text.windows(2).any(|pair| pair == ["--seed", "7"]), "{text:?}");
        assert!(!text.iter().any(|arg| arg == "--recover-backup"), "{text:?}");
        // What the settings file chose is not pinned: the menu may have changed it.
        let plain = parse(&[]).unwrap();
        let args = restart_args(&plain.settings, &plain.persistence, None, None);
        assert!(args.is_empty(), "{args:?}");
    }

    /// The frontend that takes over must play the save the first one played, wherever the settings say it is.
    #[test]
    fn the_save_is_carried_to_the_frontend_that_takes_over() {
        let probe = parse(&["--set", "game.save=other"]).unwrap();
        let persistence = Persistence::new("saves".into(), SaveName::new("mine").unwrap());
        let args = switch_args(&probe.settings, Path::new("c"), None, Some(&persistence), None, crate::Mode::Wallpaper);
        let text = args.iter().map(|arg| arg.to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert!(text.windows(2).any(|pair| pair == ["--saves-dir", "saves"]), "{text:?}");
        let last_save = text.iter().rev().find(|arg| arg.starts_with("game.save=")).unwrap();
        assert_eq!(last_save, "game.save=mine", "the last --set wins: {text:?}");
    }
}
