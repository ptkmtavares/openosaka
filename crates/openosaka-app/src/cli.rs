//! The whole `openosaka-app` command tree (clap derive). Every command is always present; a build that left the feature
//! out answers with the `compiled_out` warning (see `main`). Help texts are written for the people who play the game;
//! the developer commands live under `openosaka debug`.
#![expect(
    dead_code,
    reason = "the tree is complete in every build: the arguments of a command whose feature is compiled out, or whose handler is not written yet, are never read"
)]

use std::{ffi::OsString, path::PathBuf, sync::LazyLock};

use clap::{ArgAction, Args, CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};
use openosaka_config::cli::{PersistenceArgs, SettingsArgs};

/// Seconds in a day: the exclusive upper bound of `--world-seconds`.
const SECONDS_PER_DAY: f32 = 86400.0;

/// The `--version` text, built once at startup (clap keeps `&'static str`).
static LONG_VERSION: LazyLock<String> = LazyLock::new(|| crate::build_info().long_version());

/// OpenOsaka: play the game, configure it and diagnose problems. Without a command it plays the game.
#[derive(Parser, Debug)]
#[command(
    name = "openosaka",
    about = "OpenOsaka: play the game, change its settings and find out what is wrong",
    after_help = "Without a command the game starts (the same as `openosaka play`).\n\
                  The first run asks for the original game folder and converts it (`openosaka import`).\n\
                  Settings live in a TOML file: `openosaka config explain` lists every setting, `openosaka config set KEY VALUE` changes one."
)]
pub(crate) struct Cli {
    #[command(flatten)]
    pub settings: SettingsArgs,
    #[command(subcommand)]
    pub command: Option<Command>,
}

/// Parses the process arguments; a usage error, `--help` and `--version` print and exit here.
pub(crate) fn parse() -> Cli {
    let matches = Cli::command().version(env!("CARGO_PKG_VERSION")).long_version(LONG_VERSION.as_str()).get_matches();
    match Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(error) => error.exit(),
    }
}

/// Ends the process with `message` as a usage error (status 2), in the format of clap's own errors.
pub(crate) fn usage_error(message: impl std::fmt::Display) -> ! {
    Cli::command().error(clap::error::ErrorKind::ValueValidation, message).exit()
}

/// What `openosaka-app` can do.
#[derive(Subcommand, Debug)]
pub(crate) enum Command {
    /// Play the game (the default)
    Play(PlayArgs),
    /// Convert the original game into the content this game reads (needed once)
    Import(ImportArgs),
    /// Show and change the settings file
    #[command(subcommand)]
    Config(ConfigCommand),
    /// Install, rebuild and list mods
    #[command(name = "mod", subcommand)]
    Mod(ModCommand),
    /// Check this installation: build, settings, content, mods, save, graphics, audio
    Doctor(DoctorArgs),
    /// Package a recorded session into a zip to attach to a bug report
    Report(ReportArgs),
    /// Print a shell completion script
    Completions {
        /// The shell to complete for
        shell: clap_complete::Shell,
    },
    /// Developer tools: replay a recorded session, capture, trace, compare, benchmark, MCP server
    Debug {
        #[command(subcommand)]
        command: Option<DebugCommand>,
    },
}

/// `openosaka play`.
#[derive(Args, Clone, Debug, Default)]
pub(crate) struct PlayArgs {
    /// Seed of the game's random numbers: the same seed repeats a run (default: a new random seed, printed at start)
    #[arg(long, value_name = "N")]
    pub seed: Option<u32>,
    /// Start the world at this time of day, in seconds from midnight (0 up to 86400)
    #[arg(long, value_name = "S", value_parser = parse_world_seconds)]
    pub world_seconds: Option<f32>,
    #[command(flatten)]
    pub persistence: PersistenceArgs,
    #[command(flatten)]
    pub developer: DeveloperArgs,
}

/// A time of day in seconds: finite and within one day.
fn parse_world_seconds(text: &str) -> Result<f32, String> {
    let seconds: f32 = text.parse().map_err(|_| format!("`{text}` is not a number"))?;
    if (0.0..SECONDS_PER_DAY).contains(&seconds) { Ok(seconds) } else { Err("expected 0 up to 86400".to_owned()) }
}

/// Window-less and scripted runs, for tests and bug reproduction.
#[derive(Args, Clone, Debug, Default)]
#[command(next_help_heading = "Developer options")]
pub(crate) struct DeveloperArgs {
    /// Run UPDATES updates without a window, print the final state and exit
    #[arg(long, value_name = "UPDATES", conflicts_with = "capture")]
    pub headless: Option<u64>,
    /// Run the window for UPDATES updates, save the presented frame to FILE (a PPM image) and exit
    #[arg(long, num_args = 2, value_names = ["UPDATES", "FILE"], action = ArgAction::Set)]
    pub capture: Option<Vec<OsString>>,
    /// Left click at window pixel (X, Y) once UPDATE updates have run; repeatable
    #[arg(long, num_args = 3, value_names = ["UPDATE", "X", "Y"], allow_negative_numbers = true)]
    pub click: Vec<i64>,
}

impl DeveloperArgs {
    /// `--capture UPDATES FILE`.
    pub(crate) fn capture(&self) -> Result<Option<(u64, PathBuf)>, String> {
        let Some(values) = &self.capture else { return Ok(None) };
        let [updates, file] = values.as_slice() else { return Err("--capture takes UPDATES and FILE".to_owned()) };
        let updates = updates
            .to_str()
            .and_then(|text| text.parse().ok())
            .ok_or_else(|| format!("invalid --capture UPDATES {updates:?}"))?;
        Ok(Some((updates, PathBuf::from(file))))
    }

    /// Every `--click UPDATE X Y` as `(update, x, y)`.
    pub(crate) fn clicks(&self) -> Result<Vec<(u64, i32, i32)>, String> {
        self.click
            .chunks(3)
            .map(|values| {
                let &[update, x, y] = values else { return Err("--click takes UPDATE X Y".to_owned()) };
                Ok((
                    u64::try_from(update).map_err(|_| format!("invalid --click UPDATE {update}"))?,
                    i32::try_from(x).map_err(|_| format!("invalid --click X {x}"))?,
                    i32::try_from(y).map_err(|_| format!("invalid --click Y {y}"))?,
                ))
            })
            .collect()
    }

    /// Whether any developer option was given.
    pub(crate) fn any(&self) -> bool {
        self.headless.is_some() || self.capture.is_some() || !self.click.is_empty()
    }
}

/// `openosaka import`.
#[derive(Args, Clone, Debug, Default)]
pub(crate) struct ImportArgs {
    /// Folder of the original game to convert (it is only read)
    #[arg(long, value_name = "DIR")]
    pub game: Option<PathBuf>,
    /// A legacy `tsu_han.dat` save to import instead of the one in the game folder; without --game only the save is imported
    #[arg(long, value_name = "FILE")]
    pub save: Option<PathBuf>,
    /// Directory of the profile that receives the save (default `paths.save_dir`, else the user state directory)
    #[arg(long, value_name = "DIR")]
    pub save_dir: Option<PathBuf>,
}

/// `openosaka config`.
#[derive(Subcommand, Debug)]
pub(crate) enum ConfigCommand {
    /// Show the settings that differ from the defaults and where each comes from
    Show {
        /// Show every setting
        #[arg(long)]
        all: bool,
        /// Print JSON
        #[arg(long)]
        json: bool,
    },
    /// Print the value of one setting
    Get {
        /// The setting, as `section.key`
        key: String,
    },
    /// Change one setting in the settings file
    Set {
        /// The setting, as `section.key`
        key: String,
        /// The new value
        value: String,
    },
    /// Put one setting, or all of them, back to the default
    Reset(ResetArgs),
    /// Explain one setting, or list them all
    Explain {
        /// The setting, as `section.key` (default: all)
        key: Option<String>,
    },
    /// Print the path of the settings file
    Path,
    /// Open the settings file in your editor ($VISUAL, else $EDITOR)
    Edit,
}

/// `openosaka config reset`.
#[derive(Args, Clone, Debug)]
pub(crate) struct ResetArgs {
    /// The setting to reset, as `section.key`
    #[arg(required_unless_present = "all", conflicts_with = "all")]
    pub key: Option<String>,
    /// Reset every setting: the file is replaced by the documented defaults
    #[arg(long)]
    pub all: bool,
    /// Do not ask for confirmation
    #[arg(long, conflicts_with = "key")]
    pub yes: bool,
}

/// `openosaka mod`.
#[derive(Subcommand, Debug)]
#[command(long_about = "Install, rebuild and list mods.\n\n\
Mods live in the mods directory (`paths.mods`; default `mods` next to the content directory).\n\n\
add:   copies a mod folder or .zip (it needs a mod.toml with api = 1, id, name, version) to mods/<id>[.zip], converts it \
to mods/.built/<id> and appends the id to mods/order.txt. Nothing is left behind when the mod is refused.\n\
build: converts again after editing the files in mods/ (every mod when no id is given; the game skips a mod whose source \
changed until it is rebuilt).\n\
list:  load order (the last mod wins), what each mod replaces, whether the game applies it, and conflicts.")]
pub(crate) enum ModCommand {
    /// Install a mod from a folder or a .zip
    Add {
        /// The mod folder or zip
        path: PathBuf,
    },
    /// Convert installed mods again after editing them
    Build {
        /// The mod id (default: every mod)
        id: Option<String>,
    },
    /// List the installed mods
    List,
}

/// `openosaka doctor`.
#[derive(Args, Clone, Debug, Default)]
pub(crate) struct DoctorArgs {
    /// Print JSON
    #[arg(long)]
    pub json: bool,
    /// Skip the graphics check
    #[arg(long, hide = true)]
    pub no_gpu: bool,
}

/// `openosaka report`.
#[derive(Args, Clone, Debug)]
pub(crate) struct ReportArgs {
    /// The recorded session to package: its id, or `latest`
    #[arg(long, value_name = "ID|latest", default_value = "latest")]
    pub session: String,
    /// List the recorded sessions instead
    #[arg(long)]
    pub list: bool,
    /// Where to write the zip (default: the `reports` folder of the user state directory)
    #[arg(long, value_name = "FILE")]
    pub out: Option<PathBuf>,
}

/// The text of `openosaka debug mcp --help`.
const MCP_ABOUT: &str = "Run the MCP debug server over stdio (JSON-RPC on stdin/stdout; diagnostics go to stderr).\n\n\
Register it in an MCP client as a stdio server with command `openosaka` and args [\"debug\", \"mcp\", \"--content\", \"/path/to/content\"], for example\n\n\
    {\"mcpServers\": {\"openosaka\": {\"command\": \"/path/to/openosaka\", \"args\": [\"debug\", \"mcp\", \"--content\", \"/path/to/content\"]}}}\n\n\
Tools: world_start (seed), world_step, world_state, events_drain, force_action, play_animation, walk_to, set_autonomy, \
set_actor, set_time, set_simulation, item_grant, item_revoke, shop_offer, shop_expire, shop_buy, shop_click, \
trigger_ending, config_get, config_set, list_actions, list_animations, list_items, frame_capture (PNG; needs the window \
feature), world_stop. Call world_start first; time advances only in world_step.\n\n\
--content: the imported content directory (openosaka import); default paths.content of the settings file. It is read when \
world_start runs, so the server starts without it. --config FILE: the settings file (created with defaults when missing). \
The settings give the mods directory, the visual options a world starts with, the GPU backend and mipmaps for frame_capture.";

/// `openosaka debug`.
#[derive(Subcommand, Debug)]
pub(crate) enum DebugCommand {
    /// Run the MCP debug server over stdio, for an AI agent or MCP client to drive a world
    #[command(long_about = MCP_ABOUT)]
    Mcp,
    /// Replay the original reference captures through the GPU renderer
    Reference(ReferenceArgs),
    /// List the debug tools with their parameters
    Tools(ToolsArgs),
    /// Run a scenario file (one tool call per line)
    Run(RunArgs),
    /// Rebuild a recorded session (a session folder or a report zip) and replay it
    Replay(ReplayArgs),
    /// Write the state of a seeded run, update by update, as JSON lines
    Trace(TraceArgs),
    /// Capture frames of a seeded run at given updates, with optional setting variants
    Capture(CaptureArgs),
    /// Compare two files or two folders of captures and traces
    Compare(CompareArgs),
    /// Measure the speed of the simulation
    Bench(BenchArgs),
    /// Measure the energy, wakeups and memory of a running or spawned window or wallpaper
    Power(PowerArgs),
    /// Run the transition and dress audits
    #[command(subcommand)]
    Audit(AuditCommand),
    /// Panic on purpose to test the crash report
    CrashTest,
}

/// `openosaka debug reference`.
#[derive(Args, Clone, Debug)]
pub(crate) struct ReferenceArgs {
    /// The reference sample: queue-v34 (640x480 marker then reference), queue-v34-reference-800 (800x600 native
    /// viewport exercise) or queue-v35-reference (same-case original 800x600 reference candidate; parity pending);
    /// the source fixtures are read from the directory named by $OPENOSAKA_RUNTIME
    #[arg(long, value_name = "SAMPLE")]
    pub sample: String,
    /// The directory that receives the captures; it must not exist yet
    #[arg(long, value_name = "DIR")]
    pub capture_dir: PathBuf,
}

/// `openosaka debug tools`.
#[derive(Args, Clone, Debug)]
pub(crate) struct ToolsArgs {
    /// Print JSON with the parameter schemas
    #[arg(long)]
    pub json: bool,
}

/// `openosaka debug run`.
#[derive(Args, Clone, Debug)]
pub(crate) struct RunArgs {
    /// The scenario: JSON lines `{"tool": NAME, "args": {..}, "save": PATH, "repeat": N}`
    pub scenario: PathBuf,
    /// Directory for the results and saved files (default `openosaka-run-<unix time>`)
    #[arg(long, value_name = "DIR")]
    pub out: Option<PathBuf>,
    /// Go on after a failed call
    #[arg(long)]
    pub keep_going: bool,
}

/// `openosaka debug replay`.
#[derive(Args, Clone, Debug)]
pub(crate) struct ReplayArgs {
    /// A recorded session folder or a report zip
    pub bundle: PathBuf,
    /// Replay up to this update (default: the end of the recording)
    #[arg(long, value_name = "U")]
    pub until: Option<u64>,
    /// Capture a frame at every bug mark the player made
    #[arg(long)]
    pub capture_marks: bool,
    /// Capture a frame at these updates (comma separated)
    #[arg(long, value_name = "U,...", value_delimiter = ',')]
    pub capture_at: Vec<u64>,
    /// Write the state every K updates to trace.jsonl
    #[arg(long, value_name = "K", value_parser = clap::value_parser!(u64).range(1..))]
    pub trace_every: Option<u64>,
    /// Directory for the results (default `openosaka-replay-<id>`)
    #[arg(long, value_name = "DIR")]
    pub out: Option<PathBuf>,
    /// Print JSON
    #[arg(long)]
    pub json: bool,
}

/// The canvas size of a debug world.
#[derive(ValueEnum, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Canvas {
    /// 640x480
    Small,
    /// 800x600
    #[default]
    Medium,
    /// 1280x1024
    Big,
}

/// Options shared by the debug commands that start a world of their own.
#[derive(Args, Clone, Debug, Default)]
pub(crate) struct WorldOptions {
    /// A `config_set` option applied right after the world starts, e.g. `--option secondary_physics=true`; repeatable
    #[arg(long = "option", value_name = "KEY=VALUE", value_parser = parse_key_value)]
    pub options: Vec<(String, String)>,
    /// The canvas size of the world
    #[arg(long, value_enum, default_value_t)]
    pub canvas: Canvas,
}

/// `KEY=VALUE`, split at the first `=`.
fn parse_key_value(text: &str) -> Result<(String, String), String> {
    let (key, value) = text.split_once('=').ok_or_else(|| format!("`{text}` is not KEY=VALUE"))?;
    if key.is_empty() {
        return Err(format!("`{text}` has no key"));
    }
    Ok((key.to_owned(), value.to_owned()))
}

/// What `debug trace` adds to each line besides the state.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TraceWith {
    /// The physics summary
    Physics,
    /// The events since the previous line
    Events,
}

/// `openosaka debug trace`.
#[derive(Args, Clone, Debug)]
pub(crate) struct TraceArgs {
    /// Seed of the world
    #[arg(long, value_name = "N")]
    pub seed: u32,
    /// Trace up to this update
    #[arg(long, value_name = "U")]
    pub updates: u64,
    /// First update to write
    #[arg(long, value_name = "U0", default_value_t = 0)]
    pub from: u64,
    /// Write a line every K updates
    #[arg(long, value_name = "K", default_value_t = 1, value_parser = clap::value_parser!(u64).range(1..))]
    pub every: u64,
    /// Add to each line: `physics`, `events` (comma separated)
    #[arg(long = "with", value_name = "WHAT", value_delimiter = ',', value_enum)]
    pub with: Vec<TraceWith>,
    /// Output file (default `trace-<seed>.jsonl`)
    #[arg(long, value_name = "FILE")]
    pub out: Option<PathBuf>,
    /// A scenario file to run inside the world before tracing
    #[arg(long, value_name = "FILE")]
    pub scenario: Option<PathBuf>,
    #[command(flatten)]
    pub world: WorldOptions,
}

/// A named set of `config_set` options for `debug capture`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Variant {
    /// The folder and sheet row name.
    pub name: String,
    /// The options applied for this variant.
    pub options: Vec<(String, String)>,
}

/// `NAME:KEY=VALUE[,KEY=VALUE...]`; the options may be empty (`NAME` or `NAME:`).
fn parse_variant(text: &str) -> Result<Variant, String> {
    let (name, rest) = text.split_once(':').unwrap_or((text, ""));
    if name.is_empty() || name.contains(['/', '\\']) {
        return Err(format!("`{text}` needs a plain NAME before the colon"));
    }
    let options = rest.split(',').filter(|part| !part.is_empty()).map(parse_key_value).collect::<Result<_, _>>()?;
    Ok(Variant { name: name.to_owned(), options })
}

/// A crop rectangle in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Crop {
    /// Left edge.
    pub x: u32,
    /// Top edge.
    pub y: u32,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
}

/// `X,Y,W,H`.
fn parse_crop(text: &str) -> Result<Crop, String> {
    let numbers: Vec<u32> = text
        .split(',')
        .map(|part| part.trim().parse().map_err(|_| format!("`{part}` is not a number")))
        .collect::<Result<_, _>>()?;
    match numbers.as_slice() {
        &[x, y, width, height] if width > 0 && height > 0 => Ok(Crop { x, y, width, height }),
        _ => Err("expected X,Y,W,H with a width and height above 0".to_owned()),
    }
}

/// `openosaka debug capture`.
#[derive(Args, Clone, Debug)]
pub(crate) struct CaptureArgs {
    /// Seed of the world
    #[arg(long, value_name = "N")]
    pub seed: u32,
    /// Updates to capture at (comma separated)
    #[arg(long, value_name = "U1,U2,...", value_delimiter = ',', required = true)]
    pub at: Vec<u64>,
    /// A variant `NAME:KEY=VALUE[,KEY=VALUE...]` of `config_set` options, captured in its own folder; repeatable
    #[arg(long, value_name = "NAME:KEY=VALUE,...", value_parser = parse_variant)]
    pub variant: Vec<Variant>,
    /// Crop every frame to X,Y,W,H
    #[arg(long, value_name = "X,Y,W,H", value_parser = parse_crop)]
    pub crop: Option<Crop>,
    /// Also write a contact sheet: a row per variant, a column per update
    #[arg(long)]
    pub sheet: bool,
    /// Output directory
    #[arg(long, value_name = "DIR")]
    pub out: PathBuf,
    /// A scenario file to run inside each world before capturing
    #[arg(long, value_name = "FILE")]
    pub scenario: Option<PathBuf>,
    #[command(flatten)]
    pub world: WorldOptions,
}

/// `openosaka debug compare`.
#[derive(Args, Clone, Debug)]
pub(crate) struct CompareArgs {
    /// First file or folder
    pub a: PathBuf,
    /// Second file or folder
    pub b: PathBuf,
    /// A pixel differs only when a color channel differs by more than this (0 to 255)
    #[arg(long, value_name = "T", default_value_t = 0)]
    pub tolerance: u8,
    /// Directory for difference images
    #[arg(long, value_name = "DIR")]
    pub out: Option<PathBuf>,
    /// Print JSON
    #[arg(long)]
    pub json: bool,
}

/// An overlay `debug bench` keeps open while it times frames.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Overlay {
    /// The TV shop, opened on an item with `--offer` and opened again when it closes
    Shop,
    /// The ending scene, started again when it ends (the actor's own choices are off, so no TV shop opens meanwhile)
    Ending,
    /// The in-game menu, prepared for a view that changes at every update
    Menu,
}

/// `openosaka debug bench`.
#[derive(Args, Clone, Debug)]
pub(crate) struct BenchArgs {
    /// Seed of the world
    #[arg(long, value_name = "N", default_value_t = 1)]
    pub seed: u32,
    /// Updates to time per repeat
    #[arg(long, value_name = "N", default_value_t = 30000)]
    pub updates: u64,
    /// Updates to run before timing
    #[arg(long, value_name = "N", default_value_t = 600)]
    pub warmup: u64,
    /// How many times to measure
    #[arg(long, value_name = "N", default_value_t = 3, value_parser = clap::value_parser!(u32).range(1..))]
    pub repeat: u32,
    /// Also time the rendering of a frame
    #[arg(long)]
    pub frame: bool,
    /// Keep an overlay open while timing the frames (implies --frame): a frame is timed only while it is up
    #[arg(long, value_enum, value_name = "OVERLAY")]
    pub overlay: Option<Overlay>,
    /// The receiver `--overlay shop` offers, as `list_items` names it (default bodyBlade, an item with a skinned part)
    #[arg(long, value_name = "KEY", requires = "overlay")]
    pub offer: Option<String>,
    /// Also time what the window's presenter does with each frame: plan the blend from the previous frame and write the
    /// state half way between (implies --frame)
    #[arg(long)]
    pub blend: bool,
    /// Also draw each frame as the window does, on an offscreen GPU renderer, and time and count the draw call alone: the
    /// blended scene (and with `--overlay menu` the panel) goes through `GpuContext::draw` (implies --blend)
    #[arg(long)]
    pub render: bool,
    /// Do not count allocations (they are counted per update, and per frame with --frame, unless this is given)
    #[arg(long)]
    pub no_allocations: bool,
    /// Also measure the whole run: CPU package energy, GPU power, CPU time, wakeups and memory (see `debug power`). Allocation
    /// counting is process-wide and the sampler allocates, so this turns it off
    #[arg(long)]
    pub power: bool,
    /// Print JSON
    #[arg(long)]
    pub json: bool,
    #[command(flatten)]
    pub world: WorldOptions,
}

/// The shortest and longest `debug power --interval`, in seconds. A sample reads `/proc` and sysfs and drains
/// `nvidia-smi`'s output, so a tenth of a second is already more disturbance than information; an hour is a sample
/// per run.
const INTERVAL_RANGE: std::ops::RangeInclusive<f64> = 0.1..=3600.0;

/// A sampling interval in seconds.
fn parse_interval(text: &str) -> Result<f64, String> {
    let seconds: f64 = text.parse().map_err(|_| format!("`{text}` is not a number of seconds"))?;
    if INTERVAL_RANGE.contains(&seconds) {
        Ok(seconds)
    } else {
        Err(format!("the interval must be from {} to {} seconds", INTERVAL_RANGE.start(), INTERVAL_RANGE.end()))
    }
}

/// The text of `openosaka debug power --help`.
const POWER_ABOUT: &str = "Measure a running or spawned process (the window or the wallpaper) for N seconds: CPU package energy (RAPL), GPU power, \
the process's CPU time, wakeups (context switches per second) and memory (RSS), averaged over the run; --threads adds the same per thread.\n\n\
    openosaka debug power --pid 1234 --seconds 60\n\
    openosaka debug power --spawn --seconds 60 --settle 5 --baseline 30 --json -- openosaka-wallpaper --content DIR --persistence off\n\n\
The package and GPU figures are system-wide: they include everything else running. --baseline measures the idle system first \
(with --pid the process is already running, so use --spawn for a clean baseline). A source that cannot be read is reported as \
unavailable and never fails the run. Spawn the program itself, not a wrapper script: only that process is measured and stopped.\n\n\
Which hardware gives which numbers:\n\
  cpu package W   Intel and AMD CPUs through RAPL (Linux, /sys/class/powercap); the counters are root-only on most distributions: \
the report says how to grant read access\n\
  gpu W           AMD cards (hwmon power1_average / power1_input), Intel discrete cards (hwmon energy1_input), NVIDIA (nvidia-smi, \
when it is installed); read in that order, and every one that answers is listed\n\
  integrated GPU  an Intel iGPU or an AMD APU draws inside the cpu package W (RAPL package, with its uncore and psys zones where the \
machine has them): the GPU row says n/a, with the adapter the renderer picks (shown when the build has the window feature)\n\
  software GPU    llvmpipe, lavapipe: n/a, the cost is in the CPU figures\n\
  cpu %, wakeups, RSS   Linux (/proc). On Windows and macOS every source is reported unavailable and the run still succeeds.";

/// `openosaka debug power`.
#[derive(Args, Clone, Debug)]
#[command(long_about = POWER_ABOUT)]
pub(crate) struct PowerArgs {
    /// Measure the running process with this id
    #[arg(long, value_name = "PID", conflicts_with = "spawn", required_unless_present = "spawn")]
    pub pid: Option<u32>,
    /// Start the command given after `--` and measure it; it is stopped when the measurement ends
    #[arg(long, requires = "command")]
    pub spawn: bool,
    /// The command to spawn and its arguments
    #[arg(last = true, value_name = "COMMAND", conflicts_with = "pid")]
    pub command: Vec<OsString>,
    /// Seconds to measure
    #[arg(long, value_name = "N", default_value_t = 10, value_parser = clap::value_parser!(u64).range(1..))]
    pub seconds: u64,
    /// Seconds between samples
    #[arg(long, value_name = "S", default_value_t = 1.0, value_parser = parse_interval)]
    pub interval: f64,
    /// Seconds to measure the idle system first (before the process starts with --spawn)
    #[arg(long, value_name = "N", default_value_t = 0)]
    pub baseline: u64,
    /// Seconds to wait after spawning before the measurement starts (the content loads and the first frames draw)
    #[arg(long, value_name = "N", default_value_t = 0)]
    pub settle: u64,
    /// Also list the wakeups and CPU time of every thread of the process (which of its threads wake it)
    #[arg(long)]
    pub threads: bool,
    /// Print JSON
    #[arg(long)]
    pub json: bool,
}

/// `openosaka debug audit`.
#[derive(Subcommand, Debug)]
pub(crate) enum AuditCommand {
    /// The animation transition audit: discontinuities of the presented pose at every animation boundary
    Transitions(Box<TransitionsArgs>),
    /// The dress audit: what the eye sees of the dress on the presented pose, measured against the body
    Dress(Box<DressArgs>),
}

/// A `0`/`1` (or `on`/`off`, `true`/`false`) switch value, as the audit knobs always took them.
fn parse_switch(text: &str) -> Result<bool, String> {
    match text {
        "1" | "on" | "true" => Ok(true),
        "0" | "off" | "false" => Ok(false),
        other => Err(format!("`{other}` is not 0, 1, on or off")),
    }
}

/// The knobs of the forced and natural-sequence groups that both audits read.
#[derive(Args, Clone, Debug, Default)]
pub(crate) struct AuditGroupArgs {
    /// Milliseconds each forced clip plays before the next is queued; 0 lets each clip play to its end (default 600)
    #[arg(long, value_name = "MS", help_heading = "Forced and sequence groups")]
    pub play_ms: Option<f32>,
    /// Frames of the blend marker between two forced clips (default 30)
    #[arg(long, value_name = "FRAMES", help_heading = "Forced and sequence groups")]
    pub blend: Option<f32>,
    /// Frames after a transition that are judged (default 30)
    #[arg(long, value_name = "FRAMES", help_heading = "Forced and sequence groups")]
    pub window: Option<usize>,
    /// Script keys of the natural-sequence group, comma separated (default: all)
    #[arg(long, value_name = "KEYS", help_heading = "Forced and sequence groups")]
    pub scripts: Option<String>,
}

/// `openosaka debug audit transitions`. The values in brackets are the defaults.
#[derive(Args, Clone, Debug)]
pub(crate) struct TransitionsArgs {
    /// Directory that receives `transition-audit.json` and `transition-audit.md`
    #[arg(long, value_name = "DIR")]
    pub out: PathBuf,
    /// Smooth-transition modes to run, a comma list of on and off; run both, the off run supplies the references [off,on]
    #[arg(long, value_name = "LIST", help_heading = "Corpus")]
    pub modes: Option<String>,
    /// Natural seeds stepped [20]
    #[arg(long, value_name = "N", help_heading = "Corpus")]
    pub seeds: Option<u32>,
    /// Updates stepped per natural seed [36000]
    #[arg(long, value_name = "N", help_heading = "Corpus")]
    pub updates: Option<u64>,
    /// Run the forced matrix of every ordered pair of clips, 0 or 1 [1]
    #[arg(long, value_name = "0|1", value_parser = parse_switch, help_heading = "Corpus")]
    pub forced: Option<bool>,
    /// Keep one in this many forced pairs [1]
    #[arg(long, value_name = "K", help_heading = "Corpus")]
    pub forced_stride: Option<usize>,
    /// Run the natural-sequence group, 0 or 1 [1]
    #[arg(long, value_name = "0|1", value_parser = parse_switch, help_heading = "Corpus")]
    pub sequence: Option<bool>,
    #[command(flatten)]
    pub group: AuditGroupArgs,
    /// A transition fails above this many times the p99.9 of ordinary motion [1.5]
    #[arg(long, value_name = "X", help_heading = "Verdict")]
    pub threshold: Option<f32>,
    /// A presentation popping at most this share of the source pop counts as reduced [0.5]
    #[arg(long, value_name = "X", help_heading = "Verdict")]
    pub reduction: Option<f32>,
    /// Instance step per frame, in units, above which a transition is a teleport [8]
    #[arg(long, value_name = "UNITS", help_heading = "Verdict")]
    pub teleport: Option<f32>,
    /// Floors of rot_step,pos_step,rot_acc,pos_acc (radians, units; default 0.04,1.5,0.04,1.5)
    #[arg(long, value_name = "LIST", help_heading = "Verdict")]
    pub floors: Option<String>,
    /// Garment reach above which a transition is a stretched garment [80]
    #[arg(long, value_name = "UNITS", help_heading = "Verdict")]
    pub cloth_limit: Option<f32>,
    /// Modes that must have no failed gate, a comma list of on and off, or none [on]
    #[arg(long, value_name = "LIST", help_heading = "Verdict")]
    pub enforce: Option<String>,
    /// Put the full per-pair table in the JSON, 0 or 1 [1]
    #[arg(long, value_name = "0|1", value_parser = parse_switch, help_heading = "Verdict")]
    pub table: Option<bool>,
    /// Worker threads (default: the cores, at most 8)
    #[arg(long, value_name = "N")]
    pub threads: Option<usize>,
    /// Judge every frame on the plain series (the pre-scope verdict)
    #[arg(long, help_heading = "Diagnosis")]
    pub legacy: bool,
    /// Use the earlier position rules, to compare numbers across the tightening
    #[arg(long, help_heading = "Diagnosis")]
    pub loose: bool,
    /// Print the per-frame metrics of pairs: from,to[:bone][;from,to[:bone]...]
    #[arg(long, value_name = "PAIRS", help_heading = "Diagnosis")]
    pub dump: Option<String>,
    /// With --dump: only the cluster that starts at this frame
    #[arg(long, value_name = "N", help_heading = "Diagnosis")]
    pub dump_frame: Option<usize>,
    /// With --dump: the bone index to dump when the pair names none (default: the largest position acceleration)
    #[arg(long, value_name = "INDEX", help_heading = "Diagnosis")]
    pub dump_bone: Option<usize>,
    /// Print the reference behind the worst ratio of pairs: from,to[;from,to...]
    #[arg(long, value_name = "PAIRS", help_heading = "Diagnosis")]
    pub explain: Option<String>,
    /// Print the index, name and parent of every bone
    #[arg(long, help_heading = "Diagnosis")]
    pub list_bones: bool,
    /// Replay the forced cycles up to the pair from,to alone; with three or more clips, that sequence alone
    #[arg(long, value_name = "CLIPS", help_heading = "Diagnosis")]
    pub pair: Option<String>,
}

/// `openosaka debug audit dress`. The values in brackets are the defaults.
#[derive(Args, Clone, Debug)]
pub(crate) struct DressArgs {
    /// Directory that receives `dress-audit.json` and `dress-audit.md` (or the file of --spots, --pairs or --facts)
    #[arg(long, value_name = "DIR")]
    pub out: PathBuf,
    /// Natural seeds stepped [12]
    #[arg(long, value_name = "N", help_heading = "Corpus")]
    pub seeds: Option<u32>,
    /// Updates stepped per natural seed [36000]
    #[arg(long, value_name = "N", help_heading = "Corpus")]
    pub updates: Option<u32>,
    /// Sample every this many updates [4]
    #[arg(long, value_name = "N", help_heading = "Corpus")]
    pub every: Option<u32>,
    /// Run the natural-sequence group, 0 or 1 [1]
    #[arg(long, value_name = "0|1", value_parser = parse_switch, help_heading = "Corpus")]
    pub sequence: Option<bool>,
    /// Run the forced pairs of the blend class, 0 or 1 [0]
    #[arg(long, value_name = "0|1", value_parser = parse_switch, help_heading = "Corpus")]
    pub forced: Option<bool>,
    /// Keep one in this many forced pairs [8]
    #[arg(long, value_name = "K", help_heading = "Corpus")]
    pub forced_stride: Option<usize>,
    /// Dress modes to run, a comma list of modern, modern-nosmooth and original [modern,modern-nosmooth,original]
    #[arg(long, value_name = "LIST", help_heading = "Corpus")]
    pub modes: Option<String>,
    #[command(flatten)]
    pub group: AuditGroupArgs,
    /// Worker threads (default: the cores, at most 8)
    #[arg(long, value_name = "N")]
    pub threads: Option<usize>,
    /// Rows of the worst-instant tables [30]
    #[arg(long, value_name = "N")]
    pub list: Option<usize>,
    /// Write only the facts of the dress and the body (`dress-facts.md`), no audit
    #[arg(long, help_heading = "Pictures and comparison")]
    pub facts: bool,
    /// Write `dress-spots.json` instead of the audit: seed:update[,seed:update...], the screen box of the dress at each instant
    #[arg(long, value_name = "LIST", help_heading = "Pictures and comparison")]
    pub spots: Option<String>,
    /// Canvas of --spots and --pairs: small, medium or big [big]
    #[arg(long, value_name = "SIZE", help_heading = "Pictures and comparison")]
    pub canvas: Option<String>,
    /// Write `dress-pairs.json` instead of the audit: from>to[,from>to...], each forced pair replayed for 220 ticks
    #[arg(long, value_name = "LIST", help_heading = "Pictures and comparison")]
    pub pairs: Option<String>,
    /// Also write the natural samples as NAME.<mode>.tsv files, for comparing two audits
    #[arg(long, value_name = "NAME", help_heading = "Pictures and comparison")]
    pub dump: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_from(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(["openosaka"].into_iter().chain(args.iter().copied()))
    }

    #[test]
    fn the_command_tree_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn no_command_plays_and_global_options_work_after_a_subcommand() {
        let cli = parse_from(&[]).unwrap();
        assert!(cli.command.is_none());
        let cli = parse_from(&["play", "--set", "display.vsync=off", "--content", "c", "--seed", "7"]).unwrap();
        assert_eq!(cli.settings.set, vec![("display.vsync".to_owned(), "off".to_owned())]);
        assert_eq!(cli.settings.content, Some(PathBuf::from("c")));
        assert!(matches!(cli.command, Some(Command::Play(PlayArgs { seed: Some(7), .. }))));
    }

    #[test]
    fn developer_options_parse_and_conflict() {
        let cli =
            parse_from(&["play", "--headless", "5", "--click", "1", "-2", "3", "--click", "4", "5", "6"]).unwrap();
        let Some(Command::Play(play)) = cli.command else { panic!("not play") };
        assert_eq!(play.developer.headless, Some(5));
        assert_eq!(play.developer.clicks().unwrap(), vec![(1, -2, 3), (4, 5, 6)]);
        let capture = parse_from(&["play", "--capture", "9", "out.ppm"]).unwrap();
        let Some(Command::Play(play)) = capture.command else { panic!("not play") };
        assert_eq!(play.developer.capture().unwrap(), Some((9, PathBuf::from("out.ppm"))));
        assert!(parse_from(&["play", "--headless", "1", "--capture", "1", "a"]).is_err());
        assert!(parse_from(&["play", "--world-seconds", "86400"]).is_err());
        assert!(parse_from(&["play", "--backend", "vulkan"]).is_err(), "--backend became --set display.backend");
    }

    #[test]
    fn variants_crops_and_key_values_parse() {
        assert_eq!(
            parse_variant("on:a=1,b=2").unwrap(),
            Variant { name: "on".into(), options: vec![("a".into(), "1".into()), ("b".into(), "2".into())] }
        );
        assert!(parse_variant("plain").unwrap().options.is_empty());
        assert!(parse_variant(":a=1").is_err() && parse_variant("x:a").is_err());
        assert_eq!(parse_crop("1,2,3,4").unwrap(), Crop { x: 1, y: 2, width: 3, height: 4 });
        assert!(parse_crop("1,2,3").is_err() && parse_crop("1,2,0,4").is_err());
    }
    #[test]
    fn every_debug_command_parses_its_arguments() {
        let debug = |args: &[&str]| {
            let cli = parse_from(&[&["debug"], args].concat()).unwrap();
            match cli.command {
                Some(Command::Debug { command: Some(command) }) => command,
                other => panic!("not a debug command: {other:?}"),
            }
        };
        assert!(matches!(debug(&["tools", "--json"]), DebugCommand::Tools(ToolsArgs { json: true })));
        let DebugCommand::Run(run) = debug(&["run", "s.jsonl", "--out", "o", "--keep-going"]) else { panic!("run") };
        assert_eq!((run.out, run.keep_going), (Some(PathBuf::from("o")), true));
        let DebugCommand::Replay(replay) = debug(&[
            "replay",
            "b.zip",
            "--until",
            "9",
            "--capture-marks",
            "--capture-at",
            "1,2",
            "--trace-every",
            "5",
            "--json",
        ]) else {
            panic!("replay")
        };
        assert_eq!((replay.until, replay.capture_at, replay.trace_every), (Some(9), vec![1, 2], Some(5)));
        let DebugCommand::Trace(trace) = debug(&[
            "trace",
            "--seed",
            "7",
            "--updates",
            "100",
            "--every",
            "10",
            "--with",
            "physics,events",
            "--option",
            "a=b",
            "--canvas",
            "big",
        ]) else {
            panic!("trace")
        };
        assert_eq!(
            (trace.every, trace.with, trace.world.options.len()),
            (10, vec![TraceWith::Physics, TraceWith::Events], 1)
        );
        assert_eq!(trace.world.canvas, Canvas::Big);
        let DebugCommand::Compare(compare) = debug(&["compare", "a", "b", "--tolerance", "3"]) else {
            panic!("compare")
        };
        assert_eq!(compare.tolerance, 3);
        let DebugCommand::Bench(bench) = debug(&["bench", "--frame", "--repeat", "2"]) else { panic!("bench") };
        assert_eq!((bench.seed, bench.updates, bench.warmup, bench.repeat, bench.frame), (1, 30000, 600, 2, true));
        assert!(matches!(debug(&["audit", "dress", "--out", "d"]), DebugCommand::Audit(AuditCommand::Dress(_))));
        assert!(matches!(debug(&["crash-test"]), DebugCommand::CrashTest));
        let DebugCommand::Capture(capture) =
            debug(&["capture", "--seed", "1", "--at", "5", "--crop", "1,2,3,4", "--out", "c"])
        else {
            panic!("capture")
        };
        assert_eq!(capture.crop, Some(Crop { x: 1, y: 2, width: 3, height: 4 }));
    }

    #[test]
    fn debug_power_measures_a_pid_or_a_spawned_command() {
        let power = |args: &[&str]| match parse_from(&[&["debug", "power"], args].concat()) {
            Ok(Cli { command: Some(Command::Debug { command: Some(DebugCommand::Power(power)) }), .. }) => Ok(power),
            Ok(other) => panic!("not power: {other:?}"),
            Err(error) => Err(error),
        };
        let pid = power(&["--pid", "12", "--seconds", "5", "--interval", "0.5", "--baseline", "3", "--json"]).unwrap();
        assert_eq!((pid.pid, pid.seconds, pid.interval, pid.baseline, pid.json), (Some(12), 5, 0.5, 3, true));
        let spawn =
            power(&["--spawn", "--seconds", "60", "--settle", "5", "--", "openosaka-wallpaper", "--content", "c"])
                .unwrap();
        assert_eq!((spawn.spawn, spawn.settle, spawn.seconds), (true, 5, 60));
        assert_eq!(spawn.command, ["openosaka-wallpaper", "--content", "c"].map(OsString::from));
        assert_eq!(power(&["--pid", "1"]).unwrap().seconds, 10, "the default is a short run");
        for refused in [
            &[][..],
            &["--pid", "1", "--spawn", "--", "x"],
            &["--spawn"],
            &["--pid", "1", "--", "x"],
            &["--pid", "1", "--interval", "0.01"],
            &["--pid", "1", "--seconds", "0"],
        ] {
            assert!(power(refused).is_err(), "{refused:?}");
        }
    }

    #[test]
    fn mod_and_debug_commands_take_their_arguments() {
        assert!(matches!(
            parse_from(&["mod", "add", "pack.zip"]).unwrap().command,
            Some(Command::Mod(ModCommand::Add { path })) if path.as_path() == std::path::Path::new("pack.zip")
        ));
        assert!(matches!(
            parse_from(&["mod", "build", "x"]).unwrap().command,
            Some(Command::Mod(ModCommand::Build { id: Some(id) })) if id == "x"
        ));
        assert!(matches!(
            parse_from(&["mod", "build"]).unwrap().command,
            Some(Command::Mod(ModCommand::Build { id: None }))
        ));
        assert!(parse_from(&["mod", "list", "extra"]).is_err() && parse_from(&["mod", "add"]).is_err());
        assert!(matches!(
            parse_from(&["debug", "reference", "--sample", "s", "--capture-dir", "d"]).unwrap().command,
            Some(Command::Debug { command: Some(DebugCommand::Reference(_)) })
        ));
        assert!(matches!(parse_from(&["debug"]).unwrap().command, Some(Command::Debug { command: None })));
        let capture = parse_from(&[
            "debug",
            "capture",
            "--seed",
            "7",
            "--at",
            "600,1200",
            "--variant",
            "on:secondary_physics=true",
            "--variant",
            "off:secondary_physics=false",
            "--sheet",
            "--out",
            "c",
        ])
        .unwrap();
        let Some(Command::Debug { command: Some(DebugCommand::Capture(capture)) }) = capture.command else {
            panic!("not capture")
        };
        assert_eq!((capture.at, capture.variant.len(), capture.sheet), (vec![600, 1200], 2, true));
    }

    #[test]
    fn reset_needs_a_key_or_all() {
        assert!(parse_from(&["config", "reset"]).is_err());
        assert!(parse_from(&["config", "reset", "display.vsync", "--all"]).is_err());
        assert!(parse_from(&["config", "reset", "--all", "--yes"]).is_ok());
        assert!(parse_from(&["config", "reset", "display.vsync", "--yes"]).is_err());
    }
}
