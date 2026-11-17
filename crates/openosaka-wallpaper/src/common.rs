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
    Pacing, Persistence, Settings,
    cli::{PersistenceArgs, SettingsArgs},
    default_path, old_format_warning,
};
use openosaka_content::ContentStore;
use openosaka_runtime::{
    CameraPointer, Console, WorldInput, WorldSpec, journal::JournalSpec, power::frame_cap, with_world,
};

/// The `--version` text, built once at startup (clap keeps `&'static str`).
static LONG_VERSION: LazyLock<String> = LazyLock::new(|| openosaka_runtime::build_info(&[]).long_version());

/// Prints one console line of the world on stdout: the world never prints, this binary owns stdout.
fn print_line(line: std::fmt::Arguments<'_>) {
    println!("{line}");
}

/// The command line of `openosaka-wallpaper`; `openosaka` starts it with the same settings and profile options when
/// `display.mode = "wallpaper"`.
#[derive(Parser, Debug)]
#[command(
    name = "openosaka-wallpaper",
    about = "OpenOsaka as the desktop wallpaper (optional plugin of openosaka)",
    after_help = "Wallpaper keys come from settings.toml: wallpaper.output = \"all\"|\"<output name>\", wallpaper.fps = <n> (60 default, 0 = display rate), wallpaper.idle_pause_s = <seconds> (300 default, 0 = off; after that long without input, stop drawing and release the GPU context, rebuilt on the next input; the simulation keeps running), wallpaper.pause_on_battery, wallpaper.pause_on_power_saver, wallpaper.pause_on_fullscreen (each true by default: stop drawing, as for idleness, on battery and in the power-saving mode (both also release the GPU context), and under a full-screen application or, on Linux, a window that covers the output; Linux reads /sys/class/power_supply and /sys/firmware/acpi/platform_profile), display.battery_fps = <n> (30 default, 0 = no cap; the frame rate, never above wallpaper.fps, while on battery or in the power-saving mode and the pause for that condition is turned off), audio.enabled, audio.volume, audio.mute_when_hidden (true default: silent while the wallpaper is paused), display.fit = \"bars\"|\"expand\" (expand fills an output wider than the canvas, e.g. 16:9: the 3D view widens at the same vertical FOV, camera and overlays keep the original canvas, centred).\n\
Audio is off in wallpaper mode unless settings.toml says audio.enabled = true.\n\
Progress persists in the shared native profile by default (settings game.persistence and paths.save_dir); one session owns it, so a second exits busy: use --persistence off or another --save-dir. A handled SIGINT/SIGTERM saves before exiting."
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
    let matches =
        WallpaperCli::command().version(env!("CARGO_PKG_VERSION")).long_version(LONG_VERSION.as_str()).get_matches();
    match WallpaperCli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(error) => error.exit(),
    }
}

/// Parsed command line merged over the settings file (defaults < file < CLI).
pub(crate) struct Run {
    pub settings: Settings,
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
}

impl Run {
    /// Minimum time between presents; `None` presents at the display rate.
    pub(crate) fn min_interval(&self) -> Option<Duration> {
        min_interval(self.settings.wallpaper_fps)
    }

    /// Loads the content like `openosaka play` and calls `run` with the world input. The
    /// input's `pointer` is the (never written) default pointer, clicks are empty, pacing is
    /// modern, and audio is off unless `settings.audio` is explicit.
    pub(crate) fn with_world<R>(
        &self,
        pointer: &CameraPointer,
        run: impl FnOnce(WorldInput<'_>) -> Result<R, Box<dyn Error>>,
    ) -> Result<R, Box<dyn Error>> {
        let content = ContentStore::open_with_mods(&self.content, &self.settings.mods_dir())
            .map_err(|error| format!("content at {}: {error}", self.content.display()))?;
        let spec = WorldSpec {
            content: &content,
            seed: self.seed,
            world_seconds: None,
            pacing: Pacing::Modern,
            visual: self.settings.visual,
            // Gameplay settings apply; the wallpaper has no menu, no startup pause and resolves no menu members.
            resolution: self.settings.resolution,
            camera_auto: self.settings.camera_auto,
            hirahira: self.settings.hirahira,
            menu: false,
            initialize: false,
            clip: false,
            audio: Some(self.settings.audio.unwrap_or(false)),
            volume: self.settings.volume,
            mute_when_hidden: self.settings.mute_when_hidden,
            headless: false,
            clicks: Vec::new(),
            pointer,
            persistence: self.persistence.clone(),
            autobuy_ms: self.settings.autobuy.then_some(self.settings.autobuy_windup_ms),
            console: Console::to(&print_line),
            journal: self.journal.clone(),
        };
        with_world(spec, run)
    }
}

impl WallpaperCli {
    /// The run these arguments describe: the settings file with the command-line overrides, the imported content
    /// directory and the resolved profile (ordinary runs default on).
    pub(crate) fn into_run(self) -> Result<Run, io::Error> {
        let old_format = default_path(|key| std::env::var_os(key), cfg!(windows))
            .filter(|_| self.settings.config.is_none())
            .and_then(|path| old_format_warning(&path));
        let settings = self.settings.load()?;
        let warnings: Vec<String> = old_format.into_iter().collect();
        let persistence = settings
            .persistence(self.persistence.into_cli(), false, |key| std::env::var_os(key), cfg!(windows))
            .map_err(invalid)?;
        let journal = JournalSpec::for_play(
            "wallpaper",
            openosaka_runtime::build_info(&[]),
            &settings,
            &self.settings.overrides(),
            warnings,
        );
        Ok(Run {
            content: settings.content_dir().map_err(invalid)?,
            seed: self.seed,
            persistence,
            journal,
            #[cfg(target_os = "linux")]
            sysfs_root: self.sysfs_root,
            settings,
        })
    }
}

/// Invalid-input error carrying `error`.
fn invalid(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, error)
}

/// Rejects settings the wallpaper frontend cannot honour. `mode` is not checked: openosaka
/// launches this executable for `display.mode = "wallpaper"`, and starting it directly is equally valid.
pub(crate) fn check_mode(settings: &Settings) -> Result<(), io::Error> {
    if settings.pacing != Pacing::Modern {
        return Err(invalid("wallpaper mode requires game.pacing = \"modern\""));
    }
    Ok(())
}

pub(crate) fn min_interval(fps: u32) -> Option<Duration> {
    (fps != 0).then(|| Duration::from_secs_f64(1.0 / f64::from(fps)))
}

/// The wallpaper's frame cap: `wallpaper.fps` (0 = the display rate), lowered to `display.battery_fps` while power is
/// being saved (on battery or in the power-saving mode). A wallpaper whose pause for that condition is on does not
/// draw then, so the lowered rate is only ever seen with the pause turned off.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FrameCap {
    user: Option<u32>,
    battery: u32,
}

impl FrameCap {
    pub(crate) fn from_settings(settings: &Settings) -> Self {
        Self { user: (settings.wallpaper_fps != 0).then_some(settings.wallpaper_fps), battery: settings.battery_fps }
    }

    /// Whether the cap ever differs from `wallpaper.fps`, which is when the power state has to be read (Linux polls it;
    /// Windows is told by the power notices).
    #[cfg(any(target_os = "linux", test))]
    pub(crate) fn adapts(self) -> bool {
        self.battery != 0
    }

    /// The time between two presents while `saving` power or not; `None` presents at the display rate.
    pub(crate) fn interval(self, saving: bool) -> Option<Duration> {
        min_interval(frame_cap(self.user, self.battery, saving).unwrap_or(0))
    }
}

/// Whether `name` is selected by `wallpaper_output` (`None` = all).
#[cfg(target_os = "linux")]
pub(crate) fn output_selected(filter: Option<&str>, name: &str) -> bool {
    filter.is_none_or(|wanted| wanted == name)
}

/// Early-arrival tolerance: a callback this close before the deadline presents now, so jitter
/// does not push a 30 FPS cap on a 60 Hz output to 20 FPS.
const SLACK: Duration = Duration::from_millis(2);

/// Presentation cap on a nominal time grid (`due` advances by the interval, not by the actual
/// present time, so frame-callback or timer jitter does not accumulate). Both frontends use it: the Linux one per
/// output, the Windows one for all its windows together.
pub(crate) struct Pacer {
    interval: Option<Duration>,
    due: Option<Instant>,
}

impl Pacer {
    pub(crate) fn new(interval: Option<Duration>) -> Self {
        Self { interval, due: None }
    }

    /// `None`: present now. `Some(t)`: not before `t` (use as the wait deadline).
    pub(crate) fn wait_until(&self, now: Instant) -> Option<Instant> {
        let due = self.due?;
        (now + SLACK < due).then(|| due - SLACK)
    }

    /// Changes the cap. Lifting it forgets the grid: it is the rate of the cap that was left.
    pub(crate) fn set_interval(&mut self, interval: Option<Duration>) {
        self.interval = interval;
        if interval.is_none() {
            self.due = None;
        }
    }

    /// The cap in force, as the time between two presents.
    #[cfg(any(windows, test))]
    pub(crate) fn interval(&self) -> Option<Duration> {
        self.interval
    }

    /// The nominal time of the next present (`None` before the first, or without a cap).
    pub(crate) fn due(&self) -> Option<Instant> {
        self.due
    }

    pub(crate) fn presented(&mut self, now: Instant) {
        let Some(interval) = self.interval else { return };
        let next = self.due.map_or(now + interval, |due| due + interval);
        self.due = Some(if next + interval <= now { now + interval } else { next });
    }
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

    #[test]
    fn interval_cap() {
        assert_eq!(min_interval(0), None);
        assert_eq!(min_interval(30), Some(Duration::from_secs_f64(1.0 / 30.0)));
        let mut pacer = Pacer::new(min_interval(30));
        let t = Instant::now();
        assert_eq!(pacer.wait_until(t), None);
        pacer.presented(t);
        // Callbacks at 60 Hz: the 2nd (16.7 ms) is skipped, the 3rd (33.2 ms, jittered early) presents.
        assert!(pacer.wait_until(t + Duration::from_micros(16_700)).is_some());
        assert_eq!(pacer.wait_until(t + Duration::from_micros(33_200)), None);
        pacer.presented(t + Duration::from_micros(33_200));
        // The grid stays nominal: next due is t + 66.7 ms, not 33.2 + 33.3.
        assert_eq!(pacer.wait_until(t + Duration::from_micros(66_700)), None);
        assert!(pacer.wait_until(t + Duration::from_micros(50_000)).is_some());
        // Far behind: resumes from now, no catch-up burst.
        let late = t + Duration::from_secs(5);
        pacer.presented(late);
        assert!(pacer.wait_until(late + Duration::from_millis(5)).is_some());
        assert_eq!(Pacer::new(None).wait_until(t), None);
    }

    #[test]
    fn the_wallpaper_cap_is_wallpaper_fps_lowered_to_the_battery_cap_only_while_saving() {
        let cap = |fps: u32, battery: u32| {
            FrameCap::from_settings(&Settings { wallpaper_fps: fps, battery_fps: battery, ..Settings::default() })
        };
        let fps = |interval: Option<Duration>| interval.map(|interval| (1.0 / interval.as_secs_f64()).round() as u32);
        let shipped = cap(60, 30);
        assert!(shipped.adapts());
        assert_eq!((fps(shipped.interval(false)), fps(shipped.interval(true))), (Some(60), Some(30)));
        assert_eq!(fps(cap(0, 30).interval(false)), None, "the display rate on mains");
        assert_eq!(fps(cap(0, 30).interval(true)), Some(30), "capped on battery");
        assert_eq!(fps(cap(24, 30).interval(true)), Some(24), "a lower wallpaper.fps stays");
        let off = cap(60, 0);
        assert!(!off.adapts());
        assert_eq!(fps(off.interval(true)), Some(60), "battery_fps 0 never lowers it");
    }

    #[test]
    fn a_pacer_follows_a_cap_that_changes_and_forgets_the_grid_when_it_is_lifted() {
        let t = Instant::now();
        let mut pacer = Pacer::new(min_interval(60));
        pacer.presented(t);
        pacer.set_interval(min_interval(30));
        assert_eq!(pacer.interval(), min_interval(30));
        pacer.presented(t + Duration::from_micros(16_700));
        assert!(pacer.wait_until(t + Duration::from_micros(30_000)).is_some(), "30 fps from here on");
        pacer.set_interval(None);
        assert_eq!((pacer.interval(), pacer.due()), (None, None), "lifted: nothing is due");
        assert_eq!(pacer.wait_until(t + Duration::from_micros(30_000)), None, "present now");
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn output_filter() {
        assert!(output_selected(None, "DP-1"));
        assert!(output_selected(Some("DP-1"), "DP-1"));
        assert!(!output_selected(Some("DP-1"), "eDP-1"));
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
        let cli = parse(&["--seed", "3", "--set", "display.vsync=off", "--persistence", "off"]).unwrap();
        assert_eq!((cli.seed, cli.persistence.persistence), (Some(3), Some(false)));
        assert!(parse(&["--bogus"]).is_err());
        assert!(parse(&["--seed", "x"]).is_err());
        assert!(parse(&["--headless", "1"]).is_err(), "window-only options belong to openosaka");
    }
}
