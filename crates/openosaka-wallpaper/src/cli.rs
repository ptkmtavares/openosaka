//! The command line of `openosaka-wallpaper` over the settings file (same discovery and precedence as
//! `openosaka play`), and the run it describes: the world's inputs and what the tray offers.
use std::{error::Error, io, path::PathBuf, sync::LazyLock, time::Duration};

use clap::{CommandFactory, FromArgMatches, Parser};
use openosaka_config::{
    Overrides, Pacing, Persistence, Settings,
    cli::{PersistenceArgs, SettingsArgs},
};
use openosaka_content::ContentStore;
use openosaka_runtime::{
    CameraPointer, Console, WorldInput, WorldSpec, journal::JournalSpec, pacer::interval, with_world_recovering,
};

/// The `--version` text, built once at startup (clap keeps `&'static str`).
static LONG_VERSION: LazyLock<String> = LazyLock::new(|| openosaka_runtime::build_info(&[]).long_version());

/// Prints one console line of the world on stdout: the world never prints, this binary owns stdout.
fn print_line(line: std::fmt::Arguments<'_>) {
    println!("{line}");
}

/// The command line of `openosaka-wallpaper`; `openosaka` starts it with the same settings and profile options when
/// `app.mode = "wallpaper"`.
#[derive(Parser, Debug)]
#[command(
    name = "openosaka-wallpaper",
    about = "OpenOsaka as the desktop wallpaper (optional plugin of openosaka)",
    after_help = "Wallpaper keys come from settings.toml: wallpaper.output = \"all\"|\"<name>[,<name>...]\", wallpaper.on_focused, on_maximized, on_fullscreen, on_audio, on_battery and on_power_saver = keep|mute|pause|stop (what happens while another window is focused, maximized or full screen, another application plays sound, on battery or in the power-saving mode; defaults keep, pause, pause, mute, stop, stop; pause freezes the picture, stop also releases the GPU context; the simulation keeps running under all of them), wallpaper.per_monitor = true|false (a window pauses only its own output), wallpaper.idle_pause_s = <seconds> (300 default, 0 = off; stop after that long without input), frame.max_fps = <n> (60 default, 0 = display rate: the frame cap), frame.battery_fps = <n> (30 default, 0 = no cap; the frame rate, never above frame.max_fps, while on battery or in the power-saving mode and the wallpaper keeps drawing), audio.enabled, audio.volume, audio.mute_when_hidden (true default: silent while no output is drawn). The tray's Pause Wallpaper freezes and silences it until cleared.\n\
The wallpaper also reads display.fit (see `openosaka config explain display.fit`).\n\
The mouse over the visible desktop does what controls.camera_key, controls.zoom_key and controls.shop_key bind (a drag turns the camera, unless drag.camera_rotation is false; the wheel zooms, a click on the TV shop offer buys); with all three off the desktop is left to the system.\n\
A setting that both frontends read (scope `shared` in `openosaka config explain`) can have a value of the wallpaper's own in a table named after it, e.g. [wallpaper.controls] camera_key = \"off\", or --set wallpaper.controls.camera_key=off.\n\
Audio follows audio.enabled (on by default, as in the window) and is silent while no output is drawn (audio.mute_when_hidden) or a wallpaper.on_* action mutes it.\n\
Progress persists in the shared native save (settings game.persistence, game.save and paths.saves); one session owns a save, so a second one on the same save exits busy: use --persistence off or another save (--set game.save=NAME). On Linux, a handled SIGINT/SIGTERM saves before exiting."
)]
pub(crate) struct WallpaperCli {
    #[command(flatten)]
    pub settings: SettingsArgs,
    /// Seed of the game's random numbers (default: a new random seed)
    #[arg(long, value_name = "N")]
    pub seed: Option<u32>,
    #[command(flatten)]
    pub persistence: PersistenceArgs,
    /// Read the power state (battery, platform profile) from this directory instead of `/`: a fixture tree for the
    /// tests and for `openosaka debug power`, never the user's `/sys`
    #[cfg(target_os = "linux")]
    #[arg(long, value_name = "DIR", hide = true)]
    pub sysfs_root: Option<PathBuf>,
    /// Start the GPU once on a hidden window and exit with the answer: the wallpaper starts itself so to find out
    /// whether the graphics driver crashes. Nobody types it.
    #[cfg(windows)]
    #[arg(long, hide = true)]
    pub check_gpu: bool,
}

/// Parses the process arguments; a usage error, `--help` and `--version` print and exit here.
pub(crate) fn parse_cli() -> WallpaperCli {
    let matches = WallpaperCli::command()
        .version(env!("CARGO_PKG_VERSION"))
        .long_version(LONG_VERSION.as_str())
        .try_get_matches()
        .unwrap_or_else(|error| exit_cli_error(error));
    match WallpaperCli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(error) => exit_cli_error(error),
    }
}

fn exit_cli_error(error: clap::Error) -> ! {
    #[cfg(windows)]
    if error.use_stderr() {
        openosaka_desktop::windows_error::show_if_unavailable(&error.to_string());
    }
    error.exit()
}

/// Parsed command line merged over the settings file (defaults < file < CLI).
pub(crate) struct Run {
    /// The command line's settings options, which a check of the graphics driver repeats.
    #[cfg(windows)]
    pub arguments: SettingsArgs,
    pub settings: Settings,
    pub overrides: Overrides,
    /// Imported content directory (`Settings::content_dir`).
    pub content: PathBuf,
    pub seed: Option<u32>,
    /// Resolved profile (ordinary runs default on); `None` is stateless.
    pub persistence: Option<Persistence>,
    /// Where this session is journaled (`debug.journal`); `None` records nothing.
    pub journal: Option<JournalSpec>,
    /// Where the power state is read from; `None` is the system's sysfs.
    #[cfg(target_os = "linux")]
    pub sysfs_root: Option<PathBuf>,
    /// The sibling game launch, when the current settings can be used in a window.
    #[cfg(any(target_os = "linux", windows))]
    pub window: Option<std::process::Command>,
}

impl Run {
    /// Minimum time between presents; `None` presents at the display rate.
    pub(crate) fn min_interval(&self) -> Option<Duration> {
        interval(self.settings.frame.max_fps.unwrap_or(0))
    }

    /// What the tray of a wallpaper frontend offers; `enabled` follows `app.tray`. The switch needs the sibling launch.
    #[cfg(any(target_os = "linux", windows))]
    pub(crate) fn tray_options(&self, frontend: openosaka_desktop::tray::Frontend) -> openosaka_desktop::tray::Options {
        let folders = openosaka_config::UserFolders::of(self.persistence.as_ref());
        openosaka_desktop::tray::Options {
            enabled: self.settings.tray,
            frontend,
            settings: self.settings.source.clone(),
            saves_dir: folders.saves,
            reports_dir: folders.reports,
            mods_dir: Some(self.settings.mods_dir()),
            switch_available: self.window.is_some(),
            speed: Some(openosaka_desktop::tray::SpeedMenu {
                presets: self.settings.game.speed_presets.clone(),
                current: self.settings.game.speed_milli,
            }),
        }
    }

    /// Loads the content like `openosaka play` and calls `run` with the world input. `pointer` is
    /// the camera pointer written by the frontend's mouse, if enabled; clicks are empty, pacing is
    /// modern, and audio follows `audio.enabled`.
    pub(crate) fn with_world<R>(
        &self,
        pointer: &CameraPointer,
        run: impl FnMut(WorldInput<'_>) -> Result<R, Box<dyn Error>>,
    ) -> Result<R, Box<dyn Error>> {
        let content = ContentStore::open_with_mods(&self.content, &self.settings.mods_dir())
            .map_err(|error| format!("content at {}: {error}", self.content.display()))?;
        let spec = WorldSpec {
            content: &content,
            seed: self.seed,
            world_seconds: None,
            date: None,
            pacing: Pacing::Modern,
            visual: self.settings.visual,
            // Gameplay settings apply; the wallpaper has no menu, no startup pause and resolves no menu members.
            resolution: self.settings.resolution,
            camera_auto: self.settings.game.camera_auto,
            hirahira: self.settings.game.hirahira,
            hidden_content: self.settings.game.hidden_content,
            mod_options: self.settings.mod_options.clone(),
            menu: false,
            initialize: false,
            clip: false,
            audio: self.settings.audio.enabled,
            volume: self.settings.audio.volume,
            mute_when_hidden: self.settings.audio.mute_when_hidden,
            audio_device: self.settings.audio.device.clone(),
            headless: false,
            clicks: Vec::new(),
            pointer,
            persistence: self.persistence.clone(),
            autobuy_ms: self.settings.game.autobuy.then_some(self.settings.game.autobuy_windup_ms),
            console: Console::to(&print_line),
            journal: self.journal.clone(),
        };
        with_world_recovering(spec, run)
    }
}

impl WallpaperCli {
    /// The run these arguments describe: the settings file with the command-line overrides, the imported content
    /// directory and the resolved profile (ordinary runs default on).
    pub(crate) fn into_run(self) -> Result<Run, io::Error> {
        let settings = self.settings.load(Some(openosaka_config::Mode::Wallpaper))?;
        openosaka_runtime::diagnostics::configure(&settings);
        tracing::debug!(target: "openosaka::startup", event = "startup.settings", mode = "wallpaper", "Settings loaded");
        let persistence = settings
            .persistence(&self.persistence, false, openosaka_config::host_env, openosaka_config::IS_WINDOWS)
            .map_err(invalid)?;
        let journal = JournalSpec::for_play(
            "wallpaper",
            openosaka_runtime::build_info(&[]),
            &settings,
            &self.settings.overrides(),
        );
        let content = settings.content_dir().map_err(invalid)?;
        #[cfg(target_os = "linux")]
        let sysfs_root = self.sysfs_root.as_deref();
        #[cfg(windows)]
        let sysfs_root = None;
        #[cfg(any(target_os = "linux", windows))]
        let window = if settings.tray
            && !(settings.window.clip
                && (cfg!(target_os = "linux")
                    || settings.window.fullscreen == openosaka_config::Fullscreen::Borderless))
        {
            openosaka_desktop::handoff::companion("openosaka").map(|mut command| {
                command.arg("play").args(openosaka_config::cli::switch_args(
                    &self.settings,
                    &content,
                    self.seed,
                    persistence.as_ref(),
                    sysfs_root,
                    openosaka_config::Mode::Window,
                ));
                command
            })
        } else {
            None
        };
        Ok(Run {
            content,
            overrides: self.settings.overrides(),
            seed: self.seed,
            persistence,
            journal,
            #[cfg(target_os = "linux")]
            sysfs_root: self.sysfs_root,
            #[cfg(any(target_os = "linux", windows))]
            window,
            settings,
            #[cfg(windows)]
            arguments: self.settings,
        })
    }
}

/// Invalid-input error carrying `error`.
fn invalid(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, error)
}

/// Rejects settings the wallpaper frontend cannot honour. `mode` is not checked: openosaka
/// launches this executable for `app.mode = "wallpaper"`, and starting it directly is equally valid.
pub(crate) fn check_mode(settings: &Settings) -> Result<(), io::Error> {
    if settings.game.pacing != Pacing::Modern {
        return Err(invalid("wallpaper mode requires game.pacing = \"modern\""));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_handover_arguments_are_accepted_by_the_real_wallpaper_parser() {
        let settings = SettingsArgs {
            config: Some("settings file.toml".into()),
            content: Some("content folder".into()),
            preset: Some("original".into()),
            set: vec![
                ("app.mode".into(), "window".into()),
                ("game.initialize".into(), "true".into()),
                ("game.save".into(), "old".into()),
            ],
        };
        let sysfs = std::path::Path::new("sysfs root");
        let parse = |args: Vec<std::ffi::OsString>| {
            WallpaperCli::try_parse_from(std::iter::once(std::ffi::OsString::from("openosaka-wallpaper")).chain(args))
                .unwrap()
        };
        let original =
            PersistenceArgs { persistence: Some(true), saves_dir: Some("save folder".into()), recover_backup: true };
        let start = parse(openosaka_config::cli::frontend_args(&settings, Some(42), &original, Some(sysfs)));
        assert_eq!(start.settings.config, settings.config);
        assert_eq!(start.settings.content, settings.content);
        assert_eq!(start.settings.preset, settings.preset);
        assert_eq!(start.seed, Some(42));
        assert_eq!(start.persistence.persistence, Some(true));
        assert_eq!(start.persistence.saves_dir.as_deref(), Some(std::path::Path::new("save folder")));
        assert!(start.persistence.recover_backup);
        #[cfg(target_os = "linux")]
        assert_eq!(start.sysfs_root.as_deref(), Some(sysfs));

        let profile = Persistence::new("save folder".into(), openosaka_config::SaveName::new("chosen").unwrap());
        for persistence in [Some(&profile), None] {
            let args = openosaka_config::cli::switch_args(
                &settings,
                std::path::Path::new("resolved content"),
                Some(42),
                persistence,
                Some(sysfs),
                openosaka_config::Mode::Wallpaper,
            );
            let cli = parse(args);
            assert_eq!(cli.settings.content.as_deref(), Some(std::path::Path::new("resolved content")));
            assert_eq!(cli.seed, Some(42));
            assert_eq!(cli.persistence.persistence, Some(persistence.is_some()));
            assert_eq!(cli.persistence.saves_dir.as_deref(), persistence.map(|_| std::path::Path::new("save folder")));
            assert!(!cli.persistence.recover_backup);
            #[cfg(target_os = "linux")]
            assert_eq!(cli.sysfs_root.as_deref(), Some(sysfs));
            let effective = Settings::default().with_overrides(&cli.settings.overrides()).unwrap();
            assert_eq!(effective.mode, openosaka_config::Mode::Wallpaper);
            assert!(!effective.game.initialize);
            assert_eq!(effective.game.save.as_str(), if persistence.is_some() { "chosen" } else { "old" });
        }
    }

    #[test]
    fn arguments_are_settings_seed_and_persistence_only() {
        let parse = |args: &[&str]| {
            WallpaperCli::try_parse_from(["openosaka-wallpaper"].into_iter().chain(args.iter().copied()))
        };
        let cli = parse(&["--seed", "3", "--set", "frame.latency=2", "--persistence", "off"]).unwrap();
        assert_eq!((cli.seed, cli.persistence.persistence), (Some(3), Some(false)));
        assert!(parse(&["--bogus"]).is_err());
        assert!(parse(&["--seed", "x"]).is_err());
        assert!(parse(&["--headless", "1"]).is_err(), "window-only options belong to openosaka");
    }
}
