//! Platform-independent startup of the wallpaper frontends: CLI + settings (same discovery and
//! precedence as `openosaka play`), world loading, presentation pacing and the periodic
//! observability line. Frontends supply only the surface, the event wait and the present call.
use std::{
    error::Error,
    fmt, io,
    path::PathBuf,
    sync::LazyLock,
    time::{Duration, Instant},
};

use clap::{CommandFactory, FromArgMatches, Parser};
use openosaka_config::{
    Binding, ControlSettings, Overrides, Pacing, Persistence, Settings,
    cli::{PersistenceArgs, SettingsArgs},
};
use openosaka_content::ContentStore;
use openosaka_runtime::{
    CameraPointer, Console, WorldInput, WorldSpec, journal::JournalSpec, pacer::interval, power::frame_cap,
    with_world_recovering,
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
    after_help = "Wallpaper keys come from settings.toml: wallpaper.output = \"all\"|\"<name>[,<name>...]\", wallpaper.idle_pause_s = <seconds> (300 default, 0 = off; after that long without input, stop drawing and release the GPU context, rebuilt on the next input; a software renderer keeps its context; the simulation keeps running), wallpaper.pause_on_battery, wallpaper.pause_on_power_saver, wallpaper.pause_on_fullscreen (each true by default: stop drawing, as for idleness, on battery and in the power-saving mode (both also release the GPU context, except a software renderer's), and under a full-screen application or, on Linux, a window that covers the output; Linux reads /sys/class/power_supply and /sys/firmware/acpi/platform_profile), frame.max_fps = <n> (60 default, 0 = display rate: the frame cap), frame.battery_fps = <n> (30 default, 0 = no cap; the frame rate, never above frame.max_fps, while on battery or in the power-saving mode and the pause for that condition is turned off), audio.enabled, audio.volume, audio.mute_when_hidden (true default: silent while the wallpaper is paused).\n\
The wallpaper also reads display.fit (see `openosaka config explain display.fit`).\n\
The mouse over the visible desktop does what controls.camera_key, controls.zoom_key and controls.shop_key bind (a drag turns the camera, unless drag.camera_rotation is false; the wheel zooms, a click on the TV shop offer buys); with all three off the desktop is left to the system.\n\
A setting that both frontends read (scope `shared` in `openosaka config explain`) can have a value of the wallpaper's own in a table named after it, e.g. [wallpaper.controls] camera_key = \"off\", or --set wallpaper.controls.camera_key=off.\n\
Audio follows audio.enabled (on by default, as in the window) and is silent while the wallpaper is paused (audio.mute_when_hidden).\n\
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

/// The wallpaper's frame cap: `frame.max_fps` (unset = the display rate), lowered to `frame.battery_fps` while power is
/// being saved (on battery or in the power-saving mode). A wallpaper whose pause for that condition is on does not
/// draw then, so the lowered rate is only ever seen with the pause turned off.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FrameCap {
    user: Option<u32>,
    battery: u32,
}

impl FrameCap {
    pub(crate) fn from_settings(settings: &Settings) -> Self {
        Self { user: settings.frame.max_fps, battery: settings.frame.battery_fps }
    }

    /// Whether the cap ever differs from `frame.max_fps`, which is when the power state has to be read (Linux polls it;
    /// Windows is told by the power notices).
    #[cfg(target_os = "linux")]
    pub(crate) fn adapts(self) -> bool {
        self.battery != 0
    }

    /// The time between two presents while `saving` power or not; `None` presents at the display rate.
    pub(crate) fn interval(self, saving: bool) -> Option<Duration> {
        interval(frame_cap(self.user, self.battery, saving).unwrap_or(0))
    }
}

/// Whether `name` is selected by `wallpaper.output` (`None` = all, else one name or several separated by commas).
#[cfg(target_os = "linux")]
pub(crate) fn output_selected(filter: Option<&str>, name: &str) -> bool {
    filter.is_none_or(|wanted| openosaka_config::output_names(wanted).iter().any(|wanted| wanted == name))
}

/// The names `wallpaper.output` lists that no monitor answers to (`same` compares a listed name with a monitor's), in the
/// order listed. With others listed that do answer, the wallpaper runs on those and says what is missing.
#[cfg(any(target_os = "linux", windows))]
pub(crate) fn unplugged_outputs(
    wanted: Option<&str>,
    monitors: &[&str],
    same: impl Fn(&str, &str) -> bool,
) -> Vec<String> {
    let listed = wanted.map(openosaka_config::output_names).unwrap_or_default();
    listed.into_iter().filter(|name| !monitors.iter().any(|monitor| same(name, monitor))).collect()
}

/// Says once that listed outputs are missing, and again only when the missing ones change: a laptop undocked does not
/// repeat itself at every rescan.
#[cfg(any(target_os = "linux", windows))]
#[derive(Debug, Default)]
pub(crate) struct UnpluggedNotice {
    said: Vec<String>,
}

#[cfg(any(target_os = "linux", windows))]
impl UnpluggedNotice {
    /// The warning to print for `missing`, or `None` when it is empty or was already said.
    pub(crate) fn update(&mut self, missing: Vec<String>) -> Option<String> {
        if self.said == missing {
            return None;
        }
        let line = (!missing.is_empty()).then(|| {
            format!(
                "wallpaper.output lists {} with no monitor of that name; the others are covered",
                missing.join(", ")
            )
        });
        self.said = missing;
        line
    }
}

/// The line that says the wallpaper's mouse is on and what the control bindings make of it.
#[cfg(any(target_os = "linux", windows))]
pub(crate) fn mouse_banner(controls: &ControlSettings) -> String {
    let named = |binding: Option<Binding>| binding.map_or_else(|| "off".to_owned(), |binding| binding.to_string());
    format!(
        "wallpaper mouse: on (camera drag {}, zoom {}, TV shop click {})",
        named(controls.camera),
        named(controls.zoom),
        named(controls.shop)
    )
}

/// Interval between `Stats` lines.
pub(crate) const STATS_PERIOD: Duration = Duration::from_secs(10);

/// Counts presents and simulation updates; yields a line about every 10 s.
pub(crate) struct Stats {
    started: Instant,
    presents: u64,
    updates: u64,
    window_start: Instant,
    window_presents: u64,
    window_updates: u64,
}

impl Stats {
    pub(crate) fn new() -> Self {
        let now = Instant::now();
        Self { started: now, presents: 0, updates: 0, window_start: now, window_presents: 0, window_updates: 0 }
    }

    pub(crate) fn present(&mut self) {
        self.presents += 1;
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn presents(&self) -> u64 {
        self.presents
    }

    /// Latest simulation update count seen in a published frame.
    pub(crate) fn updates(&mut self, updates: u64) {
        self.updates = self.updates.max(updates);
    }

    /// `Some(line)` once at least 10 s passed since the previous line.
    pub(crate) fn line(&mut self, now: Instant) -> Option<StatsLine> {
        let seconds = now.duration_since(self.window_start).as_secs_f64();
        if seconds < STATS_PERIOD.as_secs_f64() {
            return None;
        }
        let line = StatsLine {
            elapsed: now.duration_since(self.started).as_secs_f64(),
            presents_per_second: (self.presents - self.window_presents) as f64 / seconds,
            updates_per_second: (self.updates - self.window_updates) as f64 / seconds,
            presents: self.presents,
            updates: self.updates,
        };
        self.window_start = now;
        self.window_presents = self.presents;
        self.window_updates = self.updates;
        Some(line)
    }
}

/// One line of [`Stats`], written straight to the output: formatting it builds no `String`.
pub(crate) struct StatsLine {
    elapsed: f64,
    presents_per_second: f64,
    updates_per_second: f64,
    presents: u64,
    updates: u64,
}

impl fmt::Display for StatsLine {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "stats t={:.0}s: {:.2} presents/s, {:.2} updates/s ({} presents, {} updates total)",
            self.elapsed, self.presents_per_second, self.updates_per_second, self.presents, self.updates,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_config::FrameSettings;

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
    fn the_wallpaper_cap_is_frame_max_fps_lowered_to_the_battery_cap_only_while_saving() {
        let cap = |fps: u32, battery: u32| {
            FrameCap::from_settings(&Settings {
                frame: FrameSettings {
                    max_fps: Some(fps).filter(|fps| *fps > 0),
                    battery_fps: battery,
                    ..FrameSettings::default()
                },
                ..Settings::default()
            })
        };
        let fps = |interval: Option<Duration>| interval.map(|interval| (1.0 / interval.as_secs_f64()).round() as u32);
        let shipped = cap(60, 30);
        #[cfg(target_os = "linux")]
        assert!(shipped.adapts());
        assert_eq!((fps(shipped.interval(false)), fps(shipped.interval(true))), (Some(60), Some(30)));
        assert_eq!(fps(cap(0, 30).interval(false)), None, "the display rate on mains");
        assert_eq!(fps(cap(0, 30).interval(true)), Some(30), "capped on battery");
        assert_eq!(fps(cap(24, 30).interval(true)), Some(24), "a lower frame.max_fps stays");
        let off = cap(60, 0);
        #[cfg(target_os = "linux")]
        assert!(!off.adapts());
        assert_eq!(fps(off.interval(true)), Some(60), "battery_fps 0 never lowers it");
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn output_filter() {
        assert!(output_selected(None, "DP-1"));
        assert!(output_selected(Some("DP-1"), "DP-1"));
        assert!(!output_selected(Some("DP-1"), "eDP-1"));
        assert!(output_selected(Some("DP-1, HDMI-A-1"), "HDMI-A-1"), "a list selects each name in it");
        assert!(!output_selected(Some("DP-1,HDMI-A-1"), "DP-2"));
    }

    #[test]
    #[cfg(any(target_os = "linux", windows))]
    fn an_unplugged_output_in_a_list_is_said_once_until_the_missing_ones_change() {
        let same = |wanted: &str, name: &str| wanted == name;
        let missing = |wanted: Option<&str>, monitors: &[&str]| unplugged_outputs(wanted, monitors, same);
        assert!(missing(None, &["DP-1"]).is_empty(), "all outputs name nothing");
        assert!(missing(Some("DP-1,HDMI-A-1"), &["DP-1", "HDMI-A-1"]).is_empty());
        assert_eq!(missing(Some("DP-1, DP-9"), &["DP-1"]), ["DP-9"]);

        let mut notice = UnpluggedNotice::default();
        let line = notice.update(vec!["DP-9".to_owned()]).expect("a new missing output is said");
        assert!(line.contains("DP-9"), "{line}");
        assert_eq!(notice.update(vec!["DP-9".to_owned()]), None, "not again at the next rescan");
        assert!(notice.update(vec!["DP-9".to_owned(), "DP-8".to_owned()]).is_some(), "a change is said");
        assert_eq!(notice.update(Vec::new()), None, "plugging it in is silent");
        assert!(notice.update(vec!["DP-9".to_owned()]).is_some(), "and unplugging it again is said again");
    }

    #[test]
    fn stats_line_every_10s() {
        let mut stats = Stats::new();
        let t0 = stats.window_start;
        for _ in 0..300 {
            stats.present();
        }
        stats.updates(620);
        assert!(stats.line(t0 + Duration::from_secs(5)).is_none());
        let line = stats.line(t0 + Duration::from_secs(10)).unwrap().to_string();
        assert!(line.contains("30.00 presents/s") && line.contains("62.00 updates/s"), "{line}");
        assert!(stats.line(t0 + Duration::from_secs(11)).is_none());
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
