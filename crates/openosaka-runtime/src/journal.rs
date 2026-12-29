//! The session journal: what a play session did, recorded so that a developer can reproduce it bit for bit.
//!
//! A session directory (`<state>/sessions/<unix seconds>-<pid>/`) holds:
//!
//! | file | content |
//! |---|---|
//! | `header.json` | [`Header`]: build, settings, content, mods, profile, seed, warnings |
//! | `start.osaka` | the native save the world started from (absent for a fresh start) |
//! | `start.routine` | resolved start state when the session runs a modern routine |
//! | `journal.jsonl` | one [`Entry`] per line, in the order they happened |
//! | `marks/mark-<n>.png` | the screenshot of each in-game bug mark (`controls.report_key`) |
//! | `crash.json` | the panic that ended the session ([`install_crash_hook`]) |
//! | `journal.lock` | locked while the session runs ([`is_running`]) |
//!
//! The journal only observes: it reads the world and never feeds anything back, so recording cannot change a run.
//! Every write failure stops the journal with one `warning:` line and the game goes on. A replay (`openosaka debug
//! replay`) feeds the recorded [`PointerInput`]s and [`MenuEntry`]s back at the update they were taken at and
//! compares the recorded [`EntryKind::Check`] digests.
use std::{
    backtrace::Backtrace,
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Write},
    panic::{self, PanicHookInfo},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use openosaka_config::{Settings, keys};
use openosaka_scene::camera::CameraInput;
use openosaka_sim::Date;
use serde::{Deserialize, Serialize};

use crate::{BuildInfo, world::MenuCommand};

/// The version of the journal's files; a replay refuses a session with another one.
pub const JOURNAL_FORMAT: u32 = 3;
/// The directory under the state directory that holds the sessions.
pub const SESSIONS_DIR: &str = "sessions";
/// The session's header file.
pub const HEADER_FILE: &str = "header.json";
/// The session's entries, one JSON object per line.
pub const JOURNAL_FILE: &str = "journal.jsonl";
/// The native save the session's world started from.
pub const START_IMAGE_FILE: &str = "start.osaka";
/// The resolved routine the modern session started from, independent of the native profile.
pub const START_ROUTINE_FILE: &str = "start.routine";
/// The panic that ended the session.
pub const CRASH_FILE: &str = "crash.json";
/// The lock file the running session holds.
pub const LOCK_FILE: &str = "journal.lock";
/// The directory of the in-game bug marks' screenshots, relative to the session directory.
pub const MARKS_DIR: &str = "marks";
/// The value of a setting that has none in [`Header::settings`].
pub const UNSET: &str = "unset";
/// The directory of the imported content that holds its manifest.
const CONTENT_BASE: &str = "base";

/// The session directory of this process under the state directory `state`: `<state>/sessions/<unix>-<pid>`.
pub fn session_dir(state: &Path) -> PathBuf {
    state.join(SESSIONS_DIR).join(format!("{}-{}", unix_now(), std::process::id()))
}

/// Seconds since the Unix epoch; 0 when the clock is before it.
pub fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs())
}

/// The BLAKE3 digest (lowercase hex) of the content manifest `base/content.toml`: it identifies the imported content.
pub fn content_fingerprint(content: &Path) -> io::Result<String> {
    let manifest = content.join(CONTENT_BASE).join(openosaka_content::CONTENT_MANIFEST_FILE);
    let bytes = fs::read(&manifest)
        .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", manifest.display())))?;
    Ok(blake3::hash(&bytes).to_hex().to_string())
}

/// Which content a session ran on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentInfo {
    /// The content directory.
    pub path: String,
    /// BLAKE3 hex of its manifest ([`content_fingerprint`]); `None` when it could not be read.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub fingerprint: Option<String>,
}

/// One mod layer that was applied.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModEntry {
    /// Layer identifier.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Version string.
    pub version: String,
}

/// The profile a session ran with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileInfo {
    /// The profile directory; `None` for a stateless run.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub dir: Option<String>,
    /// The file in the session directory that holds the save the world started from; `None` for a fresh start (a
    /// stateless run, an empty profile or `game.initialize`).
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub start_image: Option<String>,
    /// `game.initialize` was on.
    pub initialize: bool,
}

/// Everything about a session that is not an input: enough to rebuild the same world.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Header {
    /// [`JOURNAL_FORMAT`].
    pub format: u32,
    /// The build that wrote the session.
    pub build: BuildInfo,
    /// Seconds since the Unix epoch when the session started.
    pub started_unix: u64,
    /// `std::env::consts::OS`.
    pub os: String,
    /// `std::env::consts::ARCH`.
    pub arch: String,
    /// `window`, `headless`, `capture`, `wallpaper` or `crash-test`.
    pub frontend: String,
    /// The seed of the simulation (the resolved one when it was drawn at random).
    pub seed: u32,
    /// `--world-seconds`.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub world_seconds: Option<f32>,
    /// The session started from a resolved routine stored in `start.routine`.
    pub start_routine: bool,
    /// The calendar date the rules read at the start; [`EntryKind::Date`] records each change of it.
    #[serde(with = "date_text")]
    pub date: Date,
    /// Every registry key with its effective value as a TOML literal, or [`UNSET`].
    pub settings: BTreeMap<String, String>,
    /// The settings file the values came from.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub settings_file: Option<String>,
    /// The command-line overrides (`--set key=value`, `--content dir`) that were applied over the file.
    pub overrides: Vec<String>,
    /// The content the session ran on.
    pub content: ContentInfo,
    /// The mod layers that were applied.
    pub mods: Vec<ModEntry>,
    /// The digest of the rule files of the applied mods (`ContentStore::rules_fingerprint`); `None` when no applied mod
    /// has rules. A replay runs the same rules only when it matches.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub rules: Option<String>,
    /// Why the world ran on the base content alone: the mods' layers and the error that made the world fail to build.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub fallback: Option<String>,
    /// The profile.
    pub profile: ProfileInfo,
    /// The `warning:` lines the start printed.
    pub warnings: Vec<String>,
}

impl Header {
    /// The header of a session of `frontend` that runs `settings` on `build`. The caller fills what only it knows
    /// (`overrides`, `world_seconds`, `profile.dir`); the world fills the seed, the mods, their rules, the
    /// fallback and the start state when it is built.
    pub fn new(frontend: &str, build: BuildInfo, settings: &Settings) -> Self {
        let content = settings.content_path();
        Self {
            format: JOURNAL_FORMAT,
            build,
            started_unix: unix_now(),
            os: std::env::consts::OS.to_owned(),
            arch: std::env::consts::ARCH.to_owned(),
            frontend: frontend.to_owned(),
            seed: 0,
            world_seconds: None,
            start_routine: false,
            date: Date::FIXED,
            settings: settings_map(settings),
            settings_file: settings.source.as_ref().map(|path| path.display().to_string()),
            overrides: Vec::new(),
            content: ContentInfo {
                fingerprint: content_fingerprint(&content).ok(),
                path: content.display().to_string(),
            },
            mods: Vec::new(),
            rules: None,
            fallback: None,
            profile: ProfileInfo { dir: None, start_image: None, initialize: settings.game.initialize },
            warnings: Vec::new(),
        }
    }
}

/// A [`Date`] in the journal's files: `YYYY-MM-DD`.
mod date_text {
    use openosaka_sim::Date;
    use serde::{Deserialize, Deserializer, Serializer, de};

    pub(super) fn serialize<S: Serializer>(date: &Date, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(date)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Date, D::Error> {
        String::deserialize(deserializer)?.parse().map_err(de::Error::custom)
    }
}

/// Every registry key with its effective value in `settings`, as a TOML literal, or [`UNSET`].
pub fn settings_map(settings: &Settings) -> BTreeMap<String, String> {
    keys::keys()
        .map(|key| (key.name.to_owned(), key.get(settings).map_or_else(|| UNSET.to_owned(), |value| value.to_string())))
        .chain(settings.mod_options.iter().map(|(name, word)| (format!("{MOD_OPTION}{name}"), word.clone())))
        .collect()
}

/// The prefix of the header's settings that are choices for options of mods, which hold the word chosen.
pub const MOD_OPTION: &str = "mod_options.";

/// Where and how a world journals; the frontend builds it, the world fills the rest of the [`Header`] and creates the
/// session directory once the world is ready to run.
#[derive(Clone, Debug)]
pub struct JournalSpec {
    /// The session directory ([`session_dir`]).
    pub dir: PathBuf,
    /// How many session directories to keep under its parent, this one included ([`prune`]).
    pub keep: usize,
    /// The world fills the seed, applied mods and rules, fallback, and start state.
    pub header: Header,
}

impl JournalSpec {
    /// The journal of a play session of `frontend` running `settings` on `build`: a new session directory under the
    /// user state directory, keeping `debug.journal_keep` sessions. `overrides` are the command-line values applied
    /// over the file. `None` when `debug.journal` is off, or (with a `warning:` line) when there is no state directory.
    pub fn for_play(
        frontend: &str,
        build: BuildInfo,
        settings: &Settings,
        overrides: &openosaka_config::Overrides,
    ) -> Option<Self> {
        if !settings.debug.journal {
            return None;
        }
        let Some(state) = openosaka_config::default_state_dir(openosaka_config::host_env, openosaka_config::IS_WINDOWS)
        else {
            crate::warning!("startup", "no state directory; the session journal is off");
            return None;
        };
        let mut header = Header::new(frontend, build, settings);
        header.overrides = overrides
            .set
            .iter()
            .map(|(key, value)| format!("--set {key}={value}"))
            .chain(overrides.content.iter().map(|content| format!("--content {}", content.display())))
            .collect();
        Some(Self { dir: session_dir(&state), keep: settings.debug.journal_keep as usize, header })
    }
}

/// The camera input one update took, and the shop click it carried.
///
/// `click_ui` is in UI-viewport pixels (what the simulation's shop reads, after autobuy). The camera fields are what
/// `CameraPointer::take` returned; an update that did not read the camera (a frozen one) has `flag` false and the
/// rest zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointerInput {
    /// The shop click taken by the update, in UI-viewport pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub click_ui: Option<(i32, i32)>,
    /// The camera update's wrapper flag: `true` whenever the camera was read.
    #[serde(default, skip_serializing_if = "is_false")]
    pub flag: bool,
    /// Left mouse button held.
    #[serde(default, skip_serializing_if = "is_false")]
    pub left: bool,
    /// Shift held.
    #[serde(default, skip_serializing_if = "is_false")]
    pub shift: bool,
    /// Horizontal motion in whole device units.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dx: i32,
    /// Vertical motion in whole device units.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dy: i32,
    /// Wheel units (120 per notch).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub wheel: i32,
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_zero(value: &i32) -> bool {
    *value == 0
}

impl PointerInput {
    /// The input of one update: its shop `click_ui` and the camera input it read (`None` when it read none).
    pub(crate) fn new(click_ui: Option<(i32, i32)>, camera: Option<CameraInput>) -> Self {
        let mut input = Self { click_ui, ..Self::default() };
        if let Some(camera) = camera {
            input.flag = camera.flag;
            input.left = camera.left_button;
            input.shift = camera.shift;
            input.dx = camera.mouse_dx;
            input.dy = camera.mouse_dy;
            input.wheel = camera.wheel;
        }
        input
    }

    /// Whether the camera did anything: the left button or Shift held, or any motion or wheel.
    pub(crate) fn moves_camera(&self) -> bool {
        self.left || self.shift || self.dx != 0 || self.dy != 0 || self.wheel != 0
    }

    /// The camera input to feed back; `None` when the update read none.
    pub fn camera(&self) -> Option<CameraInput> {
        self.flag.then_some(CameraInput {
            flag: true,
            left_button: self.left,
            shift: self.shift,
            mouse_dx: self.dx,
            mouse_dy: self.dy,
            wheel: self.wheel,
        })
    }
}

/// What a click without a drag fell on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum PokeTarget {
    /// The actor.
    Actor,
    /// A scene node a rule waits for a click on, by the name the rule gives it.
    Node(String),
}

/// A menu row that changed the world. The menu's sound cues are not journaled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MenuEntry {
    /// Automatic camera.
    Camera(bool),
    /// Hirahira.
    Hirahira(bool),
    /// Sound.
    Sound(bool),
    /// `WindowConfig` (0 small, 1 medium, 2 big).
    Resolution(u8),
    /// `Window&Clip`.
    Clip(bool),
}

impl MenuEntry {
    /// The entry of an applied menu command; `None` for a cue.
    pub(crate) fn of(command: MenuCommand) -> Option<Self> {
        match command {
            MenuCommand::Camera(on) => Some(Self::Camera(on)),
            MenuCommand::Hirahira(on) => Some(Self::Hirahira(on)),
            MenuCommand::Sound(on) => Some(Self::Sound(on)),
            MenuCommand::Resolution(value) => Some(Self::Resolution(value)),
            MenuCommand::Clip(on) => Some(Self::Clip(on)),
            MenuCommand::Cue(_) | MenuCommand::InterfaceCue(_) => None,
        }
    }

    /// The menu command that applies the entry again.
    pub fn command(self) -> MenuCommand {
        match self {
            Self::Camera(on) => MenuCommand::Camera(on),
            Self::Hirahira(on) => MenuCommand::Hirahira(on),
            Self::Sound(on) => MenuCommand::Sound(on),
            Self::Resolution(value) => MenuCommand::Resolution(value),
            Self::Clip(on) => MenuCommand::Clip(on),
        }
    }
}

/// What one journal line says.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    /// Input of the update that starts at `u`.
    Pointer(PointerInput),
    /// A menu row applied between updates `u - 1` and `u`.
    Menu(MenuEntry),
    /// A poke the update that starts at `u` took.
    Poke(PokeTarget),
    /// The simulation state after update `u`: the RNG word (8 hex digits) and the pose digest (16 hex digits).
    Check {
        /// The simulation's RNG state word.
        rng: String,
        /// FNV-1a digest of the actor's pose and placement.
        pose: String,
    },
    /// The calendar date changed between updates `u - 1` and `u`.
    Date(#[serde(with = "date_text")] Date),
    /// The game speed multiplier changed (window and wallpaper runs).
    Speed(f32),
    /// The game paused (`true`) or resumed.
    Paused(bool),
    /// An in-game bug mark.
    Mark {
        /// 1-based number of the mark in this session.
        index: u32,
        /// The screenshot, relative to the session directory.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        screenshot: Option<String>,
    },
    /// The graphics adapter the window drew with.
    Gpu {
        /// The backend (`Vulkan`, `Gl`, ...).
        backend: String,
        /// The adapter's device name.
        adapter: String,
    },
    /// The session ended.
    End {
        /// `quit` or `error`.
        reason: String,
        /// The error, for `error`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
}

/// One line of `journal.jsonl`: `{"u": <update>, "<kind>": {...}}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// The simulation update the entry belongs to ([`EntryKind`] says how).
    pub u: u64,
    /// What happened.
    #[serde(flatten)]
    pub kind: EntryKind,
}

/// A session being recorded. Shared by the pass thread and the window; every method takes `&self`.
#[derive(Debug)]
pub struct Journal {
    dir: PathBuf,
    /// The open `journal.jsonl`; `None` after a write error.
    file: Mutex<Option<File>>,
    /// The highest update recorded so far.
    last: AtomicU64,
    /// Held while the session runs; [`is_running`] and [`prune`] look at it.
    _lock: File,
}

impl Journal {
    /// Creates the session directory `dir` with its header and, for a world that started from a native save, that
    /// image. The directory is locked until the journal drops.
    pub fn create(dir: &Path, header: &Header, start_image: Option<&[u8]>) -> io::Result<Arc<Self>> {
        fs::create_dir_all(dir)?;
        let lock = File::options().create(true).truncate(false).write(true).open(dir.join(LOCK_FILE))?;
        lock.try_lock().map_err(io::Error::from)?;
        fs::write(dir.join(HEADER_FILE), serde_json::to_vec_pretty(header).map_err(io::Error::other)?)?;
        if let Some(image) = start_image {
            fs::write(dir.join(START_IMAGE_FILE), image)?;
        }
        let file = File::create(dir.join(JOURNAL_FILE))?;
        Ok(Arc::new(Self {
            dir: dir.to_path_buf(),
            file: Mutex::new(Some(file)),
            last: AtomicU64::new(0),
            _lock: lock,
        }))
    }

    /// Writes the resolved modern start routine before the session runs, without changing the profile.
    /// A temporary file keeps incomplete bytes out of the replay member.
    pub fn write_start_routine(&self, bytes: &[u8]) -> io::Result<()> {
        openosaka_core::fs::replace_file(&self.dir.join(START_ROUTINE_FILE), bytes)
    }

    /// The session directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The highest update recorded so far.
    pub fn last_update(&self) -> u64 {
        self.last.load(Ordering::Relaxed)
    }

    /// Appends one entry. On the first I/O error it prints `warning: session journal stopped: <error>` once and
    /// stops recording; it never fails the game.
    pub fn record(&self, u: u64, kind: EntryKind) {
        self.last.fetch_max(u, Ordering::Relaxed);
        let mut slot = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(file) = slot.as_mut() else { return };
        let written = serde_json::to_vec(&Entry { u, kind }).map_err(io::Error::from).and_then(|mut line| {
            line.push(b'\n');
            file.write_all(&line)
        });
        if let Err(error) = written {
            *slot = None;
            crate::warning!("startup", "session journal stopped: {error}");
        }
    }

    /// Records that the session ended with an error, at the last update recorded.
    pub fn fail(&self, message: &str) {
        self.record(
            self.last_update(),
            EntryKind::End { reason: "error".to_owned(), message: Some(message.to_owned()) },
        );
    }
}

/// Whether the session is running or its lock cannot be checked safely.
///
/// A missing lock denotes an unlocked session. Other I/O errors are reported and treated as running.
pub fn is_running(dir: &Path) -> bool {
    is_running_with(dir, File::try_lock_shared)
}

fn is_running_with(dir: &Path, try_lock: impl FnOnce(&File) -> Result<(), fs::TryLockError>) -> bool {
    let path = dir.join(LOCK_FILE);
    let file = match File::open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return false,
        Err(error) => {
            crate::warning!("startup", "cannot open session lock {}: {error}; keeping session", path.display());
            return true;
        }
    };
    match try_lock(&file) {
        Ok(()) => false,
        Err(fs::TryLockError::WouldBlock) => true,
        Err(fs::TryLockError::Error(error)) => {
            crate::warning!("startup", "cannot check session lock {}: {error}; keeping session", path.display());
            true
        }
    }
}

/// `(unix seconds, pid)` of a session directory name `<unix>-<pid>`.
pub fn session_id(name: &str) -> Option<(u64, u64)> {
    let (unix, pid) = name.split_once('-')?;
    Some((unix.parse().ok()?, pid.parse().ok()?))
}

/// The session directories under `root`, oldest first.
pub fn sessions(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(root) else { return Vec::new() };
    let mut found: Vec<((u64, u64), PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            let id = session_id(&entry.file_name().to_string_lossy())?;
            path.is_dir().then_some((id, path))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, dir)| dir).collect()
}

/// Removes the oldest session directories under `root` beyond the newest `keep`; running sessions stay.
/// Best effort: a directory whose lock cannot be checked or which cannot be removed stays too.
pub fn prune(root: &Path, keep: usize) {
    let all = sessions(root);
    let excess = all.len().saturating_sub(keep);
    for dir in all.into_iter().take(excess) {
        if !is_running(&dir) {
            drop(fs::remove_dir_all(dir));
        }
    }
}

/// Wraps the panic hook: when `slot` holds a session directory that exists, writes `crash.json` (`message`,
/// `location`, `thread`, `backtrace`, `unix`) into it and calls `after` with the directory, then runs the previous
/// hook.
pub fn install_crash_hook(slot: &'static OnceLock<PathBuf>, after: Option<fn(&Path)>) {
    let previous = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        if let Some(dir) = slot.get().filter(|dir| dir.is_dir())
            && write_crash(dir, info).is_ok()
            && let Some(after) = after
        {
            after(dir);
        }
        previous(info);
    }));
}

/// Writes `crash.json` for `info` into `dir`.
fn write_crash(dir: &Path, info: &PanicHookInfo<'_>) -> io::Result<()> {
    let thread = std::thread::current();
    let crash = serde_json::json!({
        "message": info.payload_as_str().unwrap_or("(non-text panic payload)"),
        "location": info.location().map(ToString::to_string),
        "thread": thread.name(),
        "backtrace": Backtrace::force_capture().to_string(),
        "unix": unix_now(),
    });
    fs::write(dir.join(CRASH_FILE), serde_json::to_vec_pretty(&crash).map_err(io::Error::other)?)
}

/// Why a session journal could not be read.
#[derive(Debug)]
pub enum JournalError {
    /// `header.json` is not a header.
    Header(serde_json::Error),
    /// The session uses a journal format other than [`JOURNAL_FORMAT`].
    Format(u32),
    /// A complete line of `journal.jsonl` is not an entry.
    Entry {
        /// The 1-based line of the file.
        line: usize,
        /// What the parser rejected.
        source: serde_json::Error,
    },
    /// A file of the session directory could not be read.
    Read {
        /// The file.
        path: PathBuf,
        /// Why it failed.
        source: io::Error,
    },
    /// `journal.jsonl` is not UTF-8.
    NotUtf8,
}

impl std::fmt::Display for JournalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Header(error) => write!(f, "{HEADER_FILE}: {error}"),
            Self::Format(format) => {
                write!(f, "journal format {format} is not supported by this build (expects {JOURNAL_FORMAT})")
            }
            Self::Entry { line, source } => write!(f, "{JOURNAL_FILE}: line {line}: {source}"),
            Self::Read { path, source } => write!(f, "{}: {source}", path.display()),
            Self::NotUtf8 => write!(f, "{JOURNAL_FILE}: not valid UTF-8"),
        }
    }
}

impl std::error::Error for JournalError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Header(source) | Self::Entry { source, .. } => Some(source),
            Self::Read { source, .. } => Some(source),
            Self::Format(_) | Self::NotUtf8 => None,
        }
    }
}

/// Parses a `header.json` of the current journal format.
pub fn parse_header(bytes: &[u8]) -> Result<Header, JournalError> {
    #[derive(Deserialize)]
    struct Format {
        format: u32,
    }
    let Format { format } = serde_json::from_slice(bytes).map_err(JournalError::Header)?;
    if format != JOURNAL_FORMAT {
        return Err(JournalError::Format(format));
    }
    serde_json::from_slice(bytes).map_err(JournalError::Header)
}

/// Parses the bytes of a `journal.jsonl`. Blank lines are skipped. A last line that does not parse and has no line
/// break after it is the write the process died in: it is dropped, including an incomplete UTF-8 character; any other
/// bad line is an error naming it.
pub fn parse_entries(text: impl AsRef<[u8]>) -> Result<Vec<Entry>, JournalError> {
    let mut entries = Vec::new();
    for (index, bytes) in text.as_ref().split_inclusive(|&byte| byte == b'\n').enumerate() {
        let line = match std::str::from_utf8(bytes) {
            Ok(line) => line,
            Err(error) if error.error_len().is_none() && !bytes.ends_with(b"\n") => break,
            Err(_) => return Err(JournalError::NotUtf8),
        };
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str(line) {
            Ok(entry) => entries.push(entry),
            Err(_) if !line.ends_with('\n') => {}
            Err(source) => return Err(JournalError::Entry { line: index + 1, source }),
        }
    }
    Ok(entries)
}

/// Reads a session directory: its header and its entries.
pub fn read_dir(dir: &Path) -> Result<(Header, Vec<Entry>), JournalError> {
    let read = |name: &str| {
        let path = dir.join(name);
        fs::read(&path).map_err(|source| JournalError::Read { path, source })
    };
    let header = parse_header(&read(HEADER_FILE)?)?;
    Ok((header, parse_entries(read(JOURNAL_FILE)?)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_testkit::Scratch;

    fn header() -> Header {
        Header::new("headless", crate::build_info(&[]), &Settings::default())
    }

    #[test]
    fn replay_metadata_requires_explicit_null_for_absent_state() {
        let header = header();
        let intact = serde_json::to_value(&header).unwrap();
        assert_eq!(parse_header(&serde_json::to_vec(&intact).unwrap()).unwrap(), header);
        for (section, field) in [("", "rules"), ("", "world_seconds"), ("/profile", "start_image")] {
            let mut incomplete = intact.clone();
            let object = incomplete.pointer_mut(section).unwrap().as_object_mut().unwrap();
            assert!(object.remove(field).unwrap().is_null());
            let error = parse_header(&serde_json::to_vec(&incomplete).unwrap()).unwrap_err();
            assert!(error.to_string().contains(field), "{error}");
        }
    }

    fn every_kind() -> Vec<EntryKind> {
        vec![
            EntryKind::Pointer(PointerInput { click_ui: Some((400, 300)), ..PointerInput::default() }),
            EntryKind::Pointer(PointerInput {
                click_ui: None,
                flag: true,
                left: true,
                shift: true,
                dx: -3,
                dy: 7,
                wheel: -120,
            }),
            EntryKind::Pointer(PointerInput::default()),
            EntryKind::Menu(MenuEntry::Camera(true)),
            EntryKind::Menu(MenuEntry::Hirahira(false)),
            EntryKind::Menu(MenuEntry::Sound(true)),
            EntryKind::Menu(MenuEntry::Resolution(2)),
            EntryKind::Menu(MenuEntry::Clip(false)),
            EntryKind::Poke(PokeTarget::Actor),
            EntryKind::Poke(PokeTarget::Node("tvRoot".to_owned())),
            EntryKind::Check { rng: "0000beef".to_owned(), pose: "0123456789abcdef".to_owned() },
            EntryKind::Speed(2.5),
            EntryKind::Paused(true),
            EntryKind::Date(Date::FIXED),
            EntryKind::Mark { index: 3, screenshot: Some("marks/mark-3.png".to_owned()) },
            EntryKind::Mark { index: 4, screenshot: None },
            EntryKind::Gpu { backend: "Vulkan".to_owned(), adapter: "Some GPU".to_owned() },
            EntryKind::End { reason: "error".to_owned(), message: Some("boom".to_owned()) },
            EntryKind::End { reason: "quit".to_owned(), message: None },
        ]
    }

    #[test]
    fn every_entry_kind_is_one_line_and_reads_back_equal() {
        for (index, kind) in every_kind().into_iter().enumerate() {
            let entry = Entry { u: 600 * index as u64, kind };
            let line = serde_json::to_string(&entry).expect("serializes");
            assert!(!line.contains('\n'), "{line}");
            assert!(line.starts_with(&format!("{{\"u\":{}", entry.u)), "{line}");
            let back: Entry = serde_json::from_str(&line).expect("parses");
            assert_eq!(back, entry, "{line}");
        }
    }

    #[test]
    fn the_layout_is_the_documented_one() {
        let check = Entry { u: 600, kind: EntryKind::Check { rng: "0000beef".to_owned(), pose: "ab".to_owned() } };
        assert_eq!(
            serde_json::to_string(&check).expect("serializes"),
            r#"{"u":600,"check":{"rng":"0000beef","pose":"ab"}}"#
        );
        let click = Entry {
            u: 1200,
            kind: EntryKind::Pointer(PointerInput { click_ui: Some((1, 2)), ..PointerInput::default() }),
        };
        assert_eq!(serde_json::to_string(&click).expect("serializes"), r#"{"u":1200,"pointer":{"click_ui":[1,2]}}"#);
        let menu = Entry { u: 5, kind: EntryKind::Menu(MenuEntry::Resolution(1)) };
        assert_eq!(serde_json::to_string(&menu).expect("serializes"), r#"{"u":5,"menu":{"resolution":1}}"#);
        let date = Entry { u: 9, kind: EntryKind::Date(Date::FIXED) };
        assert_eq!(serde_json::to_string(&date).expect("serializes"), r#"{"u":9,"date":"2001-06-04"}"#);
    }

    #[test]
    fn a_created_journal_reads_back_and_drops_a_torn_last_line() {
        let scratch = Scratch::new("create");
        let dir = scratch.join("1-2");
        let journal = Journal::create(&dir, &header(), Some(b"image")).expect("create");
        assert!(is_running(&dir));
        let kinds = every_kind();
        for (index, kind) in kinds.iter().cloned().enumerate() {
            journal.record(index as u64, kind);
        }
        assert_eq!(journal.last_update(), kinds.len() as u64 - 1);
        assert_eq!(fs::read(dir.join(START_IMAGE_FILE)).expect("image"), b"image");
        let mut text = fs::read_to_string(dir.join(JOURNAL_FILE)).expect("journal");
        text.push_str("{\"u\":99,\"che");
        fs::write(dir.join(JOURNAL_FILE), text).expect("tear the last line");
        let (read_header, entries) = read_dir(&dir).expect("read");
        assert_eq!((read_header.format, read_header.frontend.as_str()), (JOURNAL_FORMAT, "headless"));
        assert_eq!(entries.len(), kinds.len());
        drop(journal);
        assert!(!is_running(&dir));
    }

    #[test]
    fn a_bad_line_in_the_middle_is_an_error() {
        let error =
            parse_entries("{\"u\":1,\"paused\":true}\nnot json\n{\"u\":2,\"paused\":false}\n").expect_err("bad line");
        assert!(error.to_string().contains("line 2"), "{error}");
    }

    #[test]
    fn line_numbers_count_blank_lines_and_only_an_unterminated_last_line_is_forgiven() {
        let error = parse_entries("{\"u\":1,\"paused\":true}\n\n\nnot json\n{\"u\":2,\"paused\":false}\n").unwrap_err();
        assert!(error.to_string().contains("line 4"), "{error}");
        let terminated = parse_entries("{\"u\":1,\"paused\":true}\nnot json\n").unwrap_err();
        assert!(terminated.to_string().contains("line 2"), "{terminated}");
        let followed_by_blank_tail = parse_entries("{\"u\":1,\"paused\":true}\nnot json\n  ").unwrap_err();
        assert!(followed_by_blank_tail.to_string().contains("line 2"), "{followed_by_blank_tail}");
        assert_eq!(parse_entries("{\"u\":1,\"paused\":true}\nnot js").unwrap().len(), 1);
    }

    #[test]
    fn a_torn_utf8_character_does_not_hide_previous_entries() {
        let scratch = Scratch::new("torn-utf8");
        let dir = scratch.join("1-2");
        let journal = Journal::create(&dir, &header(), None).expect("create");
        journal.record(1, EntryKind::Paused(true));
        journal.record(2, EntryKind::Gpu { backend: "Vulkan".into(), adapter: "大阪".into() });
        drop(journal);
        let path = dir.join(JOURNAL_FILE);
        let mut bytes = fs::read(&path).expect("read");
        bytes.extend_from_slice(b"{\"u\":2,\"end\":{\"reason\":\"error\",\"message\":\"\xe3\x81");
        fs::write(&path, &bytes).expect("write torn entry");
        let (_, entries) = read_dir(&dir).expect("the previous entry survives");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].kind, EntryKind::Paused(true));
        assert!(matches!(&entries[1].kind, EntryKind::Gpu { adapter, .. } if adapter == "大阪"));

        bytes.extend_from_slice(b"\xff");
        fs::write(&path, &bytes).expect("write invalid UTF-8");
        assert!(matches!(read_dir(&dir), Err(JournalError::NotUtf8)));
    }

    #[test]
    fn lock_errors_keep_sessions() {
        let scratch = Scratch::new("lock-error");
        let dir = scratch.join("10-1");
        fs::create_dir_all(&dir).expect("session");
        fs::write(dir.join(LOCK_FILE), b"").expect("lock");
        assert!(is_running_with(&dir, |_| Err(fs::TryLockError::Error(io::Error::other("lock failed")))));
    }

    #[cfg(unix)]
    #[test]
    fn prune_keeps_sessions_with_inaccessible_locks() {
        let scratch = Scratch::new("prune-lock-error");
        let dir = scratch.join("10-1");
        fs::create_dir_all(&dir).expect("session");
        std::os::unix::fs::symlink(LOCK_FILE, dir.join(LOCK_FILE)).expect("looping lock symlink");
        fs::write(dir.join("evidence"), b"keep").expect("evidence");
        prune(&scratch, 0);
        assert_eq!(fs::read(dir.join("evidence")).expect("session preserved"), b"keep");
    }

    #[test]
    fn prune_removes_the_oldest_unlocked_sessions_beyond_keep() {
        let scratch = Scratch::new("prune");
        for name in ["10-1", "20-1", "30-1", "40-1"] {
            fs::create_dir_all(scratch.join(name)).expect("session");
        }
        fs::create_dir_all(scratch.join("not-a-session")).expect("stray");
        let running = Journal::create(&scratch.join("10-1"), &header(), None).expect("running session");
        prune(&scratch, 2);
        let mut left: Vec<String> = fs::read_dir(&*scratch)
            .expect("list")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, ["10-1", "30-1", "40-1", "not-a-session"], "the running session and the newest two stay");
        drop(running);
    }
}
