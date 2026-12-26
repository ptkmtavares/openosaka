//! The command line of `openosaka debug`: the developer commands, kept apart from the commands the people who play the
//! game use. They are part of the one command tree (`crate::cli::Cli`).
#![expect(dead_code, reason = "the argument tree is present even when a handler is compiled out")]
use std::{ffi::OsString, path::PathBuf};

use clap::{ArgGroup, Args, Subcommand, ValueEnum};

/// The text of `openosaka debug mcp --help`.
const MCP_ABOUT: &str = "Run the MCP debug server over stdio (JSON-RPC on stdin/stdout; diagnostics go to stderr).\n\n\
Register it in an MCP client as a stdio server with command `openosaka` and args [\"debug\", \"mcp\", \"--content\", \"/path/to/content\"], for example\n\n\
    {\"mcpServers\": {\"openosaka\": {\"command\": \"/path/to/openosaka\", \"args\": [\"debug\", \"mcp\", \"--content\", \"/path/to/content\"]}}}\n\n\
Run `openosaka debug tools` to list the tools and their parameters. Start a world with world_start or world_replay; \
time advances only in world_step.\n\n\
--content: the imported content directory (openosaka import); default paths.content of the settings file. It is read when \
world_start runs, so the server starts without it. --config FILE: the settings file (created with defaults when missing). \
The settings give the mods directory, the visual options a world starts with, the GPU backend and mipmaps for frame_capture.";

/// The text of `openosaka debug record --help`.
const RECORD_ABOUT: &str = "Film a script, an action or a scenario with its sound.\n\n\
One picture for every update of the game (60 a second), drawn offscreen with the graphics settings and `display.fit`, \
and the game's own sound mixed to the same length at 48 kHz, however long the drawing takes.\n\n\
With `ffmpeg` on PATH, --out names a .mp4, .mkv (H.264, AAC) or .webm (VP9, Opus) film. Without it, or when --out names \
a folder, the folder gets frame-000001.png onwards and sound.wav. Nothing that exists is overwritten.";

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
    /// Draw a contact sheet of one action, script or item, or of her faces, with the installed mods
    Preview(PreviewArgs),
    /// Run a scenario file (one tool call per line)
    #[command(
        long_about = "Run a scenario file (one tool call per line).\n\nWhen a settings path is available, creates a missing settings file with defaults; if creation fails, warns and uses defaults."
    )]
    Run(RunArgs),
    /// Rebuild a recorded session (a session folder or a report zip) and replay it
    Replay(ReplayArgs),
    /// Write the state of a seeded run, update by update, as JSON lines
    Trace(TraceArgs),
    /// Capture frames of a seeded run at given updates, with optional setting variants
    Capture(CaptureArgs),
    /// Film a script, an action or a scenario with its sound, one picture an update
    #[command(long_about = RECORD_ABOUT)]
    Record(RecordArgs),
    /// Compare two files or two folders of captures and traces
    Compare(CompareArgs),
    /// Check that the original layer still plays what a recorded baseline played (the standard equivalence guard)
    Guard(GuardArgs),
    /// Measure the speed of the simulation
    Bench(BenchArgs),
    /// Measure the energy, wakeups and memory of a running or spawned window or wallpaper
    Power(PowerArgs),
    /// Run the transition, dress and fit audits
    #[command(subcommand)]
    Audit(AuditCommand),
    /// Show the rules a session plays and what the mods' rule files change
    #[command(subcommand)]
    Rules(RulesCommand),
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

/// The part of her `debug preview --close` cuts each cell to.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CloseUp {
    /// The head, hair and worn pieces, down to the chin.
    Head,
    /// Both feet.
    Feet,
}

/// `openosaka debug preview`.
#[derive(Args, Clone, Debug)]
#[command(group(ArgGroup::new("subject").required(true).args(["action", "script", "item", "face"])))]
pub(crate) struct PreviewArgs {
    /// A registry action or clip, as `list_actions` names it (a mod's is `<mod>:<slug>`)
    #[arg(long, value_name = "NAME")]
    pub action: Option<String>,
    /// A script of the rules, by key, as `force_script` takes it
    #[arg(long, value_name = "KEY")]
    pub script: Option<String>,
    /// An item: an accessory or clothes are put on her and seen from four sides; a room object is cut out of the frame
    #[arg(long, value_name = "KEY")]
    pub item: Option<String>,
    /// Faces to hold on her one after the other, by number or rules name (comma separated), or `all` for every face the
    /// rules declare; each cell is numbered with its face and, without `--whole` or `--close`, cut to her head
    #[arg(long, value_name = "LIST", value_delimiter = ',', conflicts_with_all = ["count", "frames", "duration"])]
    pub face: Vec<String>,
    /// Give her this item first, so that what an action or script uses is in the room or in her hand; repeatable
    #[arg(long, value_name = "KEY")]
    pub grant: Vec<String>,
    /// Directory for `sheet.png`, `sheet.json` and the whole frames
    #[arg(long, value_name = "DIR")]
    pub out: PathBuf,
    /// Seed of the world
    #[arg(long, value_name = "N", default_value_t = 1)]
    pub seed: u32,
    /// Run the action for this long (the command token `<MS>t`); without it the action decides
    #[arg(long, value_name = "MS", requires = "action")]
    pub duration: Option<u32>,
    /// How many frames of an action or script to draw, evenly spread over the time it takes
    #[arg(long, value_name = "N", default_value_t = 8, value_parser = clap::value_parser!(u32).range(1..=64))]
    pub count: u32,
    /// Draw these updates after the start instead (comma separated), for an action or script
    #[arg(long, value_name = "U1,U2,...", value_delimiter = ',', conflicts_with_all = ["count", "item"])]
    pub frames: Vec<u64>,
    /// Turn her this many degrees away from facing the camera
    #[arg(long, value_name = "DEG", default_value_t = 0.0, allow_negative_numbers = true)]
    pub turn: f32,
    /// Where she stands, world `X,Z`
    #[arg(long, value_name = "X,Z", default_value = "0,0", value_parser = parse_floor, allow_hyphen_values = true)]
    pub at: [f32; 2],
    /// Cut each cell to her head or her feet, following her, and enlarge it
    #[arg(long, value_enum, value_name = "PART", conflicts_with = "whole")]
    pub close: Option<CloseUp>,
    /// Keep the whole frame in each cell instead of cutting to what the preview is of
    #[arg(long)]
    pub whole: bool,
    #[command(flatten)]
    pub world: WorldOptions,
}

/// `X,Z` of `--at`.
fn parse_floor(text: &str) -> Result<[f32; 2], String> {
    let invalid = || format!("`{text}` is not X,Z");
    let (x, z) = text.split_once(',').ok_or_else(invalid)?;
    let number = |part: &str| part.trim().parse::<f32>().ok().filter(|value| value.is_finite()).ok_or_else(invalid);
    Ok([number(x)?, number(z)?])
}

/// `openosaka debug record`.
#[derive(Args, Clone, Debug)]
#[command(group(ArgGroup::new("filmed").required(true).args(["script", "action", "scenario"])))]
pub(crate) struct RecordArgs {
    /// A script of the rules, by key, filmed until she is idle again
    #[arg(long, value_name = "KEY")]
    pub script: Option<String>,
    /// A registry action or clip, filmed until she is idle again
    #[arg(long, value_name = "NAME")]
    pub action: Option<String>,
    /// A `debug run` scenario that starts with world_start: every update its world_step calls run is filmed
    #[arg(long, value_name = "FILE")]
    pub scenario: Option<PathBuf>,
    /// The film (.mp4, .mkv or .webm), or a folder for the pictures and sound.wav
    #[arg(long, value_name = "PATH")]
    pub out: PathBuf,
    /// Size of the pictures in pixels; a film needs even sides
    #[arg(long, value_name = "WxH", default_value = "1920x1080", value_parser = parse_size)]
    pub size: (u32, u32),
    /// Leave the first UPDATES updates out of the film; the world and the sound still run through them
    #[arg(long, value_name = "UPDATES", default_value_t = 0)]
    pub skip: u64,
    /// Film this many updates, stepping on after the script, action or scenario ends
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..))]
    pub updates: Option<u64>,
    /// Seed of the world
    #[arg(long, value_name = "N", default_value_t = 1, conflicts_with = "scenario")]
    pub seed: u32,
    /// Give her this item first, so that what the script or action uses is there; repeatable
    #[arg(long, value_name = "KEY", conflicts_with = "scenario")]
    pub grant: Vec<String>,
    /// The canvas the world simulates at [default: display.resolution]
    #[arg(long, value_enum, conflicts_with = "scenario")]
    pub canvas: Option<Canvas>,
    /// A `config_set` option applied right after the world starts, e.g. `--option automatic_camera=false`; repeatable
    #[arg(long = "option", value_name = "KEY=VALUE", value_parser = parse_key_value)]
    pub options: Vec<(String, String)>,
}

/// Largest side of a picture `--size` takes.
const MAX_SIDE: u32 = 8192;

/// `WxH` of `--size`.
fn parse_size(text: &str) -> Result<(u32, u32), String> {
    let side = |part: &str| part.parse::<u32>().ok().filter(|side| (16..=MAX_SIDE).contains(side));
    text.split_once('x')
        .and_then(|(width, height)| Some((side(width)?, side(height)?)))
        .ok_or_else(|| format!("`{text}` is not WIDTHxHEIGHT with sides from 16 to {MAX_SIDE}"))
}

/// `openosaka debug run`.
#[derive(Args, Clone, Debug)]
pub(crate) struct RunArgs {
    /// The scenario: JSON lines `{"tool": NAME, "args": {..}, "save": PATH, "repeat": N, "expect": {..},
    /// "expect_event": {..}}`; a call that is refused or does not meet its expectations fails the run
    pub scenario: PathBuf,
    /// Directory for the results and saved files (default: a new directory under the system temp directory, printed
    /// when the run ends)
    #[arg(long, value_name = "DIR")]
    pub out: Option<PathBuf>,
    /// Go on after a failed call
    #[arg(long)]
    pub keep_going: bool,
    #[command(flatten)]
    pub tune: TuneArgs,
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
    /// Directory for the results (default: a new directory under the system temp directory, named in the summary)
    #[arg(long, value_name = "DIR")]
    pub out: Option<PathBuf>,
    /// Print JSON
    #[arg(long)]
    pub json: bool,
    #[command(flatten)]
    pub tune: TuneArgs,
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

/// `--tune`, for the commands that draw frames.
#[derive(Args, Clone, Debug, Default)]
pub(crate) struct TuneArgs {
    /// Change a shader constant of the offscreen renderer for this run, e.g. `--tune FILTER_REACH=2`; repeatable.
    /// `debug capture` also takes it in a variant as `tune.NAME=VALUE`. The `render_tune` tool lists the constants with
    /// their defaults and ranges; the window never sees a tuning
    #[arg(long = "tune", value_name = "NAME=VALUE", value_parser = parse_key_value)]
    pub tune: Vec<(String, String)>,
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
    /// Each pick of the rules since the previous line: what every stage and record answered
    Choices,
}

/// `openosaka debug trace`.
#[derive(Args, Clone, Debug)]
pub(crate) struct TraceArgs {
    /// Seed of the world
    #[arg(long, value_name = "N")]
    pub seed: u32,
    /// Trace up to this update; the scenario must not advance beyond it
    #[arg(long, value_name = "U")]
    pub updates: u64,
    /// First update to write
    #[arg(long, value_name = "U0", default_value_t = 0)]
    pub from: u64,
    /// Write a line every K updates
    #[arg(long, value_name = "K", default_value_t = 1, value_parser = clap::value_parser!(u64).range(1..))]
    pub every: u64,
    /// Add to each line: `physics`, `events`, `choices` (comma separated)
    #[arg(long = "with", value_name = "WHAT", value_delimiter = ',', value_enum)]
    pub with: Vec<TraceWith>,
    /// Output file (default `trace-<seed>.jsonl`)
    #[arg(long, value_name = "FILE")]
    pub out: Option<PathBuf>,
    /// A scenario file to run inside the world before tracing; its saves must not name the trace output in its directory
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
    if name.is_empty() || matches!(name, "." | "..") || name.contains(['/', '\\']) {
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
    /// Draw the OpenOsaka menu, open on this page, over every frame. The saves and mods come from the settings'
    /// directories, read only; the menu's theme and sizes follow the variant's keys like any setting
    #[arg(long, value_name = "PAGE")]
    pub menu: Option<MenuPage>,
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
    #[command(flatten)]
    pub tune: TuneArgs,
}

/// A page of the OpenOsaka menu `debug capture --menu` draws: `settings`, `saves`, `mods`, `shelf`, or a page with
/// one item selected: `setting:KEY`, `save:NAME`, `mod:ID`. `shelf:NAME` shows what the save NAME holds on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MenuPage {
    Settings,
    Setting(String),
    Saves,
    Save(String),
    Mods,
    Mod(String),
    Shelf,
    ShelfOf(String),
    Sheet,
    Busy,
    Peek,
    Presets,
    Preset(String),
    DeleteSaveDialog,
    NewSaveDialog,
    Toast,
}

impl std::str::FromStr for MenuPage {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let (page, subject) = match text.split_once(':') {
            Some((page, subject)) => (page, Some(subject.to_owned())),
            None => (text, None),
        };
        match (page, subject) {
            ("settings", None) => Ok(Self::Settings),
            ("setting", Some(key)) => Ok(Self::Setting(key)),
            ("saves", None) => Ok(Self::Saves),
            ("save", Some(name)) => Ok(Self::Save(name)),
            ("mods", None) => Ok(Self::Mods),
            ("mod", Some(id)) => Ok(Self::Mod(id)),
            ("shelf", None) => Ok(Self::Shelf),
            ("shelf", Some(name)) => Ok(Self::ShelfOf(name)),
            ("sheet", None) => Ok(Self::Sheet),
            ("busy", None) => Ok(Self::Busy),
            ("peek", None) => Ok(Self::Peek),
            ("presets", None) => Ok(Self::Presets),
            ("preset", Some(name)) => Ok(Self::Preset(name)),
            ("dialog", Some(kind)) if kind == "delete-save" => Ok(Self::DeleteSaveDialog),
            ("dialog", Some(kind)) if kind == "new-save" => Ok(Self::NewSaveDialog),
            ("toast", None) => Ok(Self::Toast),
            _ => Err("expected settings, presets, saves, mods, shelf, sheet, toast, busy, peek, dialog:delete-save, dialog:new-save, setting:KEY, preset:NAME, save:NAME, shelf:NAME or mod:ID".to_owned()),
        }
    }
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
    /// Compare only this rectangle of each PNG pair; a bounding box in the report stays in whole-image coordinates
    #[arg(long, value_name = "X,Y,W,H", value_parser = parse_crop)]
    pub crop: Option<Crop>,
    /// Also write `<name>.strip.png` to --out: the compared part of A, of B and their difference side by side, enlarged
    /// by --zoom
    #[arg(long, requires = "out")]
    pub strip: bool,
    /// How many times the strip enlarges each pixel (nearest neighbour)
    #[arg(long, value_name = "N", default_value_t = 4, value_parser = clap::value_parser!(u32).range(1..=16))]
    pub zoom: u32,
    /// Print JSON
    #[arg(long)]
    pub json: bool,
}

/// `openosaka debug guard`.
#[derive(Args, Clone, Debug)]
pub(crate) struct GuardArgs {
    /// The folder of the baseline: the traces of seeds 1, 7 and 42 and their frames, from the build to protect
    #[arg(long, value_name = "DIR")]
    pub baseline: PathBuf,
    /// Write the baseline from this build instead of checking against it; refused when the folder already holds files
    #[arg(long)]
    pub record: bool,
}

/// An overlay `debug bench` keeps open while it times frames.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Overlay {
    /// The TV shop, opened on an item with `--offer` and opened again when it closes
    Shop,
    /// The ending scene, started again when it ends (the actor's own choices are off, so no TV shop opens meanwhile)
    Ending,
    /// The original settings panel, prepared for a view that changes at every update
    OriginalMenu,
    /// The OpenOsaka menu, open on the Settings page, drawn over each frame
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
    /// Draw each frame offscreen as the window does (implies --blend). Report draw time and allocations separately
    /// from the wait for GPU completion and readback. Also time the first draw and wait together.
    #[arg(long)]
    pub render: bool,
    /// Time the passes of every frame on the GPU with timestamp queries (shadow maps, scene, presentation, interface).
    /// The draw then waits for the GPU, so `render` and `render wait` include that wait; compare them only with runs
    /// that also use this flag. An adapter without timestamp queries is reported and the run goes on without them
    #[arg(long, requires = "render")]
    pub gpu_passes: bool,
    /// Compare two builds of the binary instead: run `A debug bench` and `B debug bench` by turns (the builds swap
    /// places every round) with this command's options and report each timing's median over the rounds, its range, and
    /// whether the two builds' ranges are apart. The report prints microseconds per update (or per frame)
    #[arg(
        long,
        num_args = 2,
        value_names = ["A", "B"],
        conflicts_with_all = ["power", "memory", "overlay", "offer", "release_cycles"]
    )]
    pub compare: Option<Vec<PathBuf>>,
    /// With --compare: how many rounds to run, each a full bench of both builds
    #[arg(long, value_name = "N", default_value_t = 5, value_parser = clap::value_parser!(u32).range(1..=1000), requires = "compare")]
    pub rounds: u32,
    /// Do not count allocations (they are counted per update, and per frame with --frame, unless this is given)
    #[arg(long)]
    pub no_allocations: bool,
    /// Also measure the whole run: CPU package energy, GPU power, CPU time, wakeups and memory (see `debug power`). Allocation
    /// counting is process-wide and the sampler allocates, so this turns it off
    #[arg(long)]
    pub power: bool,
    /// Also report where memory goes, phase by phase: the heap the run adds, the resident set split by what backs it, what the
    /// scene holds and, with --render, the GPU allocator and the time to drop the offscreen renderer and build it again (what
    /// the wallpaper does when it frees its GPU memory). Counts the heap from the start of the run
    #[arg(long)]
    pub memory: bool,
    /// With --memory and --render: drop the offscreen renderer and build it again this many times in all, and report the
    /// resident set after each, to see whether releasing the GPU repeatedly makes the process grow
    #[arg(long, value_name = "N", default_value_t = 1, requires_all = ["memory", "render"], value_parser = clap::value_parser!(u32).range(1..=10_000))]
    pub release_cycles: u32,
    /// Print JSON
    #[arg(long)]
    pub json: bool,
    #[command(flatten)]
    pub world: WorldOptions,
    #[command(flatten)]
    pub tune: TuneArgs,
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

/// `openosaka debug rules`.
#[derive(Subcommand, Debug)]
pub(crate) enum RulesCommand {
    /// Print the reference page of the rule types, the facts and the actor, as Markdown
    Reference,
    /// Print the Luau definitions of the globals of a rule file, for a language server
    Types,
    /// Print the rules the session plays, one JSON object per prototype
    Dump,
    /// List what the mods' rule files add, remove and change against the built-in rules
    Diff,
}

/// `openosaka debug audit`.
#[derive(Subcommand, Debug)]
pub(crate) enum AuditCommand {
    /// The animation transition audit: discontinuities of the presented pose at every animation boundary
    Transitions(Box<TransitionsArgs>),
    /// The dress audit: what the eye sees of the dress on the presented pose, measured against the body
    Dress(Box<DressArgs>),
    /// The fit audit: how well the installed body fits the rig (soles on the floor, hair in the body, accessories on the
    /// head), beside the same measures of the base body
    Fit(FitArgs),
    /// The jumps audit: the updates of a scene where the picture jumps, and faces that flash by
    Jumps(Box<JumpsArgs>),
}

/// The text of `openosaka debug audit jumps --help`.
const JUMPS_ABOUT: &str = "Run a scene without a window, one update at a time at the small canvas, and report where it \
glitches.\n\n\
A jump is an update whose picture differs from the one before far more than the updates around it do. A face is \
reported when she shows it for fewer than 3 updates. A jump with a known reason (the game cuts there, or a speech \
balloon, screen effect, room light, shop, ending, item or clothes changes there) is listed as `cut` and does not fail \
the audit.\n\n\
--out receives jumps-audit.md, jumps-audit.json, the frame before and the frame of each line (u<update>-before.png and \
u<update>-after.png) and, for --script and --action, scene.jsonl, which `openosaka play --scenario` shows in the \
window. The command exits with status 1 when it finds a jump or a flashing face.\n\n\
--action and --script run with her own choices off, from standing, until she is idle again. A --scenario is one \
`play --scenario` takes, and it names its own seed.";

/// `openosaka debug audit jumps`.
#[derive(Args, Clone, Debug)]
#[command(long_about = JUMPS_ABOUT, group(ArgGroup::new("subject").required(true).args(["action", "script", "scenario"])))]
pub(crate) struct JumpsArgs {
    /// A registry action or clip, as `list_actions` names it (a mod's is `<mod>:<slug>`)
    #[arg(long, value_name = "NAME")]
    pub action: Option<String>,
    /// A script of the rules, by key, as `force_script` takes it
    #[arg(long, value_name = "KEY")]
    pub script: Option<String>,
    /// A scenario file whose first call is `world_start`
    #[arg(long, value_name = "FILE", conflicts_with_all = ["seed", "grant", "option"])]
    pub scenario: Option<PathBuf>,
    /// Directory for the report and the frames
    #[arg(long, value_name = "DIR")]
    pub out: PathBuf,
    /// Run the action for this long (the command token `<MS>t`); without it the action decides
    #[arg(long, value_name = "MS", requires = "action")]
    pub duration: Option<u32>,
    /// Give her this item first, so that what the action or script uses is in the room or in her hand; repeatable
    #[arg(long, value_name = "KEY")]
    pub grant: Vec<String>,
    /// Seed of the world
    #[arg(long, value_name = "N", default_value_t = 1)]
    pub seed: u32,
    /// A `config_set` option applied right after the world starts, e.g. `--option smooth_transitions=false`; repeatable
    #[arg(long = "option", value_name = "KEY=VALUE", value_parser = parse_key_value)]
    pub option: Vec<(String, String)>,
}

/// `openosaka debug audit fit`.
#[derive(Args, Clone, Debug)]
pub(crate) struct FitArgs {
    /// Directory that receives `fit-audit.json` and `fit-audit.md`
    #[arg(long, value_name = "DIR")]
    pub out: PathBuf,
    /// Seed of the worlds
    #[arg(long, value_name = "N", default_value_t = 1)]
    pub seed: u32,
}

/// A `0`/`1` (or `on`/`off`, `true`/`false`) switch value.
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

/// `openosaka debug audit transitions`.
#[derive(Args, Clone, Debug)]
pub(crate) struct TransitionsArgs {
    /// Directory that receives `transition-audit.json` and `transition-audit.md`
    #[arg(long, value_name = "DIR")]
    pub out: PathBuf,
    /// Smooth-transition modes to run, a comma list of on and off; run both, the off run supplies the references (default: off,on)
    #[arg(long, value_name = "LIST", help_heading = "Corpus")]
    pub modes: Option<String>,
    /// Natural seeds stepped (default: 20)
    #[arg(long, value_name = "N", help_heading = "Corpus")]
    pub seeds: Option<u32>,
    /// Updates stepped per natural seed (default: 36000)
    #[arg(long, value_name = "N", help_heading = "Corpus")]
    pub updates: Option<u64>,
    /// Run the forced matrix of every ordered pair of clips, 0 or 1 (default: 1)
    #[arg(long, value_name = "0|1", value_parser = parse_switch, help_heading = "Corpus")]
    pub forced: Option<bool>,
    /// Keep one in this many forced pairs (default: 1)
    #[arg(long, value_name = "K", help_heading = "Corpus")]
    pub forced_stride: Option<usize>,
    /// Run the natural-sequence group, 0 or 1 (default: 1)
    #[arg(long, value_name = "0|1", value_parser = parse_switch, help_heading = "Corpus")]
    pub sequence: Option<bool>,
    #[command(flatten)]
    pub group: AuditGroupArgs,
    /// A transition fails above this many times the p99.9 of ordinary motion (default: 1.5)
    #[arg(long, value_name = "X", help_heading = "Verdict")]
    pub threshold: Option<f32>,
    /// A presentation popping at most this share of the source pop counts as reduced (default: 0.5)
    #[arg(long, value_name = "X", help_heading = "Verdict")]
    pub reduction: Option<f32>,
    /// Instance step per frame, in units, above which a transition is a teleport (default: 8)
    #[arg(long, value_name = "UNITS", help_heading = "Verdict")]
    pub teleport: Option<f32>,
    /// Floors of rot_step,pos_step,rot_acc,pos_acc (radians, units; default 0.04,1.5,0.04,1.5)
    #[arg(long, value_name = "LIST", help_heading = "Verdict")]
    pub floors: Option<String>,
    /// Garment reach above which a transition is a stretched garment (default: 80)
    #[arg(long, value_name = "UNITS", help_heading = "Verdict")]
    pub cloth_limit: Option<f32>,
    /// Modes that must have no failed gate, a comma list of on and off, or none (default: on)
    #[arg(long, value_name = "LIST", help_heading = "Verdict")]
    pub enforce: Option<String>,
    /// Put the full per-pair table in the JSON, 0 or 1 (default: 1)
    #[arg(long, value_name = "0|1", value_parser = parse_switch, help_heading = "Verdict")]
    pub table: Option<bool>,
    /// Worker threads (default: the cores, at most 8)
    #[arg(long, value_name = "N")]
    pub threads: Option<usize>,
    /// Judge every frame against the plain series instead of the scoped series
    #[arg(long, help_heading = "Diagnosis")]
    pub plain: bool,
    /// Judge positions using the loose thresholds
    #[arg(long, help_heading = "Diagnosis")]
    pub loose: bool,
    /// Print the per-frame metrics of pairs: `from,to[:bone][;from,to[:bone]...]`
    #[arg(long, value_name = "PAIRS", help_heading = "Diagnosis")]
    pub dump: Option<String>,
    /// With --dump: only the cluster that starts at this frame
    #[arg(long, value_name = "N", help_heading = "Diagnosis")]
    pub dump_frame: Option<usize>,
    /// With --dump: the bone index to dump when the pair names none (default: the largest position acceleration)
    #[arg(long, value_name = "INDEX", help_heading = "Diagnosis")]
    pub dump_bone: Option<usize>,
    /// Print the reference behind the worst ratio of pairs: `from,to[;from,to...]`
    #[arg(long, value_name = "PAIRS", help_heading = "Diagnosis")]
    pub explain: Option<String>,
    /// Print the index, name and parent of every bone
    #[arg(long, help_heading = "Diagnosis")]
    pub list_bones: bool,
    /// Replay the forced cycles up to the pair from,to alone; with three or more clips, that sequence alone
    #[arg(long, value_name = "CLIPS", help_heading = "Diagnosis")]
    pub pair: Option<String>,
}

/// `openosaka debug audit dress`.
#[derive(Args, Clone, Debug)]
pub(crate) struct DressArgs {
    /// Directory that receives `dress-audit.json` and `dress-audit.md` (or the file of --spots, --pairs or --facts)
    #[arg(long, value_name = "DIR")]
    pub out: PathBuf,
    /// Natural seeds stepped (default: 12)
    #[arg(long, value_name = "N", help_heading = "Corpus")]
    pub seeds: Option<u32>,
    /// Updates stepped per natural seed (default: 36000)
    #[arg(long, value_name = "N", help_heading = "Corpus")]
    pub updates: Option<u32>,
    /// Sample every this many updates (default: 4)
    #[arg(long, value_name = "N", help_heading = "Corpus")]
    pub every: Option<u32>,
    /// Run the natural-sequence group, 0 or 1 (default: 1)
    #[arg(long, value_name = "0|1", value_parser = parse_switch, help_heading = "Corpus")]
    pub sequence: Option<bool>,
    /// Run the forced pairs of the blend class, 0 or 1 (default: 0)
    #[arg(long, value_name = "0|1", value_parser = parse_switch, help_heading = "Corpus")]
    pub forced: Option<bool>,
    /// Keep one in this many forced pairs (default: 8)
    #[arg(long, value_name = "K", help_heading = "Corpus")]
    pub forced_stride: Option<usize>,
    /// Dress modes to run, a comma list of modern, modern-nosmooth and original (default: modern,modern-nosmooth,original)
    #[arg(long, value_name = "LIST", help_heading = "Corpus")]
    pub modes: Option<String>,
    #[command(flatten)]
    pub group: AuditGroupArgs,
    /// Worker threads (default: the cores, at most 8)
    #[arg(long, value_name = "N")]
    pub threads: Option<usize>,
    /// Rows of the worst-instant tables (default: 30)
    #[arg(long, value_name = "N")]
    pub list: Option<usize>,
    /// Write only the facts of the dress and the body (`dress-facts.md`), no audit
    #[arg(long, help_heading = "Pictures and comparison")]
    pub facts: bool,
    /// Write `dress-spots.json` instead of the audit: seed:update[,seed:update...], the screen box of the dress at each instant
    #[arg(long, value_name = "LIST", help_heading = "Pictures and comparison")]
    pub spots: Option<String>,
    /// Canvas of --spots and --pairs: small, medium or big (default: big)
    #[arg(long, value_enum, value_name = "SIZE", help_heading = "Pictures and comparison")]
    pub canvas: Option<Canvas>,
    /// Write `dress-pairs.json` instead of the audit: from>to[,from>to...], each forced pair replayed for 220 ticks
    #[arg(long, value_name = "LIST", help_heading = "Pictures and comparison")]
    pub pairs: Option<String>,
    /// Also write the natural samples as `NAME.<mode>.tsv` files, for comparing two audits
    #[arg(long, value_name = "NAME", help_heading = "Pictures and comparison")]
    pub dump: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variants_crops_and_key_values_parse() {
        assert_eq!(
            parse_variant("on:a=1,b=2").unwrap(),
            Variant { name: "on".into(), options: vec![("a".into(), "1".into()), ("b".into(), "2".into())] }
        );
        assert!(parse_variant("plain").unwrap().options.is_empty());
        assert!(parse_variant(":a=1").is_err() && parse_variant("x:a").is_err());
        assert!(parse_variant(".").is_err() && parse_variant("..:a=1").is_err());
        assert_eq!(parse_crop("1,2,3,4").unwrap(), Crop { x: 1, y: 2, width: 3, height: 4 });
        assert!(parse_crop("1,2,3").is_err() && parse_crop("1,2,0,4").is_err());
    }

    #[test]
    fn value_parsers_reject_invalid_switches_keys_and_crops() {
        for input in ["1", "on", "true"] {
            assert_eq!(parse_switch(input), Ok(true), "{input}");
        }
        for input in ["0", "off", "false"] {
            assert_eq!(parse_switch(input), Ok(false), "{input}");
        }
        assert!(parse_switch("yes").is_err());
        assert_eq!(parse_key_value("a=b=c").unwrap(), ("a".into(), "b=c".into()));
        assert!(parse_key_value("=x").is_err());
        assert!(parse_key_value("a").is_err());
        assert_eq!(parse_crop(" 1, 2, 3, 4 ").unwrap(), Crop { x: 1, y: 2, width: 3, height: 4 });
        assert!(parse_crop("-1,2,3,4").is_err());
    }

    #[test]
    fn interval_rejects_out_of_range_and_non_finite_values() {
        for (input, valid) in [
            ("0.1", true),
            ("1e-1", true),
            ("3600", true),
            ("0.09", false),
            ("3601", false),
            ("NaN", false),
            ("inf", false),
            ("abc", false),
        ] {
            assert_eq!(parse_interval(input).is_ok(), valid, "{input}");
        }
    }

    #[test]
    fn preview_takes_faces_and_a_close_up_as_its_subject_and_crop() {
        use crate::cli::{Cli, Command};
        use clap::Parser;

        let parse = |args: &[&str]| {
            let line = ["openosaka", "debug", "preview", "--out", "out"].into_iter().chain(args.iter().copied());
            Cli::try_parse_from(line).map(|cli| match cli.command {
                Some(Command::Debug { command: Some(DebugCommand::Preview(preview)) }) => preview,
                _ => panic!("not a preview"),
            })
        };
        let faces = parse(&["--face", "3,face_4,mymod:smug"]).unwrap();
        assert_eq!((faces.face, faces.close), (vec!["3".into(), "face_4".into(), "mymod:smug".into()], None));
        let feet = parse(&["--action", "walk", "--close", "feet"]).unwrap();
        assert_eq!((feet.action.as_deref(), feet.close), (Some("walk"), Some(CloseUp::Feet)));
        for refused in [
            &["--face", "all", "--action", "walk"][..],
            &["--face", "all", "--count", "4"],
            &["--face", "all", "--frames", "1,2"],
            &["--face", "all", "--close", "head", "--whole"],
            &["--action", "walk", "--close", "hands"],
            &[],
        ] {
            assert!(parse(refused).is_err(), "{refused:?}");
        }
    }

    #[test]
    fn dress_canvas_is_validated_by_the_command_line() {
        use crate::cli::{Cli, Command};
        use clap::Parser;

        for (name, expected) in [("small", Canvas::Small), ("medium", Canvas::Medium), ("big", Canvas::Big)] {
            let cli = Cli::try_parse_from(["openosaka", "debug", "audit", "dress", "--out", "out", "--canvas", name])
                .unwrap();
            let Some(Command::Debug { command: Some(DebugCommand::Audit(AuditCommand::Dress(args))) }) = cli.command
            else {
                panic!("not a dress audit");
            };
            assert_eq!(args.canvas, Some(expected));
        }
        let error = Cli::try_parse_from(["openosaka", "debug", "audit", "dress", "--out", "out", "--canvas", "huge"])
            .unwrap_err();
        assert_eq!(error.kind(), clap::error::ErrorKind::InvalidValue);
    }
}
