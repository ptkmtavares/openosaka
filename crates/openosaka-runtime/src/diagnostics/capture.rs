//! The opt-in local capture: one JSON line per event of the game's own parts, kept in a few files of the `logs` folder.
//!
//! Only events of the targets in [`wants`] that carry an `event` name are recorded. A `detail` text is redacted
//! ([`super::redact`]); every other field is a plain value chosen at its call site. Events that happen before the
//! settings say whether to capture wait in memory, up to [`PENDING_MAX`] bytes, with their `detail` as it was emitted:
//! the folders to hide are only known once the settings are, so the redaction happens when the capture opens.

use std::{
    fmt, fs,
    io::{self, Read as _, Write as _},
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

use serde_json::{Map, Value};
use tracing::{
    Event, Metadata, Subscriber,
    field::{Field, Visit},
};
use tracing_subscriber::{Layer, layer::Context, registry::LookupSpan};

use super::redact::redact;

/// Parallel runs get separate files. Prefer empty slots, then replace the oldest inactive capture.
const SLOTS: usize = 8;
/// Limits each capture to 2 MiB, including its last complete record.
const MAX_BYTES: usize = 2 * 1024 * 1024;
/// Records kept in memory until the settings decide whether to capture.
const PENDING_MAX: usize = 64 * 1024;
/// The folder of the captures inside the state directory.
const DIRECTORY: &str = "logs";

/// Where the capture of this process stands.
enum State {
    /// The settings have not said yet: records wait here.
    Undecided(Vec<u8>),
    /// Records go to the file.
    Open(Capture),
    /// No capture: the settings refused it, it failed, or it reached its limit.
    Off,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| Mutex::new(State::Undecided(Vec::new())));

/// The events of the game's own parts (`openosaka::PART`, see [`super::PARTS`]) contain only fields suitable for a
/// shared capture.
pub(super) fn wants(metadata: &Metadata<'_>) -> bool {
    metadata.target().strip_prefix("openosaka::").is_some_and(super::is_part)
}

/// A capture file as `openosaka report --list-logs` shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureInfo {
    /// The file name in the logs folder, which `--include-log` takes.
    pub name: String,
    /// The size in bytes.
    pub bytes: u64,
    /// When the capture started, in Unix seconds.
    pub started_unix: u64,
}

/// Opens the capture after the settings asked for one; the records that waited are written first. Failure leaves stderr
/// as the only output.
pub fn start_capture() {
    let Ok(mut state) = STATE.lock() else { return };
    if matches!(*state, State::Open(_)) {
        return;
    }
    let pending = match std::mem::replace(&mut *state, State::Off) {
        State::Undecided(pending) => pending,
        _ => Vec::new(),
    };
    match host_directory().and_then(|dir| activate(&dir, &pending)) {
        Ok((capture, path)) => {
            *state = State::Open(capture);
            drop(writeln!(io::stderr().lock(), "diagnostic log: {}", path.display()));
        }
        Err(error) => super::warn(format_args!("cannot open diagnostic log: {error}")),
    }
}

/// Drops the records that waited: the settings did not ask for a capture.
pub fn discard_capture() {
    if let Ok(mut state) = STATE.lock()
        && matches!(*state, State::Undecided(_))
    {
        *state = State::Off;
    }
}

fn activate(dir: &Path, pending: &[u8]) -> io::Result<(Capture, PathBuf)> {
    let (mut capture, path) = Capture::open(dir)?;
    capture.append(&redact_pending(pending))?;
    Ok((capture, path))
}

/// The records that waited, with their `detail` redacted now that every folder to hide is registered.
fn redact_pending(pending: &[u8]) -> Vec<u8> {
    let mut redacted = Vec::with_capacity(pending.len());
    for line in pending.split(|&byte| byte == b'\n').filter(|line| !line.is_empty()) {
        let Ok(mut record) = serde_json::from_slice::<Value>(line) else { continue };
        if let Some(Value::String(detail)) = record.pointer_mut("/fields/detail") {
            *detail = redact(detail);
        }
        if let Ok(mut bytes) = serde_json::to_vec(&record) {
            bytes.push(b'\n');
            redacted.extend(bytes);
        }
    }
    redacted
}

/// The capture files, oldest first.
pub fn list_captures() -> io::Result<Vec<CaptureInfo>> {
    list_from(&host_directory()?)
}

fn list_from(dir: &Path) -> io::Result<Vec<CaptureInfo>> {
    match fs::symlink_metadata(dir) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
        Ok(_) => require_real_dir(dir)?,
    }
    let mut found = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some((_, nanos, _)) = capture_id(&name) else { continue };
        // A capture that starts meanwhile can replace the file between the listing and this call.
        let metadata = match fs::symlink_metadata(entry.path()) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        if metadata.is_file() {
            found.push((
                nanos,
                CaptureInfo { name, bytes: metadata.len(), started_unix: (nanos / 1_000_000_000) as u64 },
            ));
        }
    }
    found.sort_by_key(|(nanos, _)| *nanos);
    Ok(found.into_iter().map(|(_, info)| info).collect())
}

/// Reads the complete records of a capture for an explicitly requested bug report attachment: a file name from
/// [`list_captures`], or `latest`.
pub fn read_capture(name: &str) -> io::Result<Vec<u8>> {
    let dir = host_directory()?;
    if name != "latest" {
        return read_from(&dir, name);
    }
    let none = || {
        io::Error::new(
            io::ErrorKind::NotFound,
            "no diagnostic logs recorded (set debug.capture_log = true and start the game)",
        )
    };
    if fs::symlink_metadata(&dir).is_err() {
        return Err(none());
    }
    require_real_dir(&dir)?;
    // Held so that a capture that starts meanwhile cannot replace the newest file between the choice and the read.
    let rotation = private_write().create(true).open(dir.join("rotation.lock"))?;
    rotation.lock()?;
    let newest = list_from(&dir)?.pop().ok_or_else(none)?;
    read_from(&dir, &newest.name)
}

fn host_directory() -> io::Result<PathBuf> {
    openosaka_config::default_state_dir(openosaka_config::host_env, openosaka_config::IS_WINDOWS)
        .map(|state| state.join(DIRECTORY))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no user state directory"))
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

/// The logs folder itself must be a real directory, not a link into another place such as a session folder.
fn require_real_dir(dir: &Path) -> io::Result<()> {
    if fs::symlink_metadata(dir)?.is_dir() { Ok(()) } else { Err(invalid("the logs folder is not a real directory")) }
}

fn read_from(dir: &Path, name: &str) -> io::Result<Vec<u8>> {
    if capture_id(name).is_none() {
        return Err(invalid("expected a diagnostic log file name from the logs folder"));
    }
    require_real_dir(dir)?;
    let path = dir.join(name);
    // A named pipe or a link is refused before the open, which would block on the pipe.
    if !fs::symlink_metadata(&path)?.is_file() {
        return Err(invalid("the diagnostic log is not a regular file"));
    }
    let file = fs::File::open(&path)?;
    // The opened file must be what the name designates now: a link swapped in after the check fails here.
    let named = fs::symlink_metadata(&path)?;
    if !named.is_file() || !same_file(&named, &file.metadata()?) {
        return Err(invalid("the diagnostic log is not a regular file"));
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "diagnostic log exceeds the capture limit"));
    }
    bytes.truncate(bytes.iter().rposition(|&byte| byte == b'\n').map_or(0, |end| end + 1));
    let record = |line: &[u8]| serde_json::from_slice::<Value>(line).is_ok_and(|value| value["event"].is_string());
    if !bytes.split(|&byte| byte == b'\n').filter(|line| !line.is_empty()).all(record) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "the file holds lines that are not diagnostic records"));
    }
    Ok(bytes)
}

#[cfg(unix)]
fn same_file(left: &fs::Metadata, right: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    (left.dev(), left.ino()) == (right.dev(), right.ino())
}

/// Without inode numbers the regular-file check above is all there is.
#[cfg(not(unix))]
fn same_file(_: &fs::Metadata, _: &fs::Metadata) -> bool {
    true
}

/// `(slot, start in nanoseconds, process id)` of a name `SLOT-NANOS-PID.jsonl`.
fn capture_id(name: &str) -> Option<(usize, u128, u32)> {
    let stem = name.strip_suffix(".jsonl")?;
    let (slot, rest) = stem.split_once('-')?;
    let (time, pid) = rest.split_once('-')?;
    let parsed = (slot.parse().ok()?, time.parse().ok()?, pid.parse().ok()?);
    if parsed.0 >= SLOTS || ![slot, time, pid].iter().all(|part| part.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    Some(parsed)
}

#[derive(Debug)]
struct Capture {
    file: fs::File,
    bytes: usize,
    // Keep the slot locked until the capture closes, without locking readers out of the log itself.
    _lock: fs::File,
}

impl Capture {
    fn open(dir: &Path) -> io::Result<(Self, PathBuf)> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            builder.mode(0o700);
        }
        builder.create(dir)?;
        require_real_dir(dir)?;
        // One process at a time picks and replaces the oldest slot, so a log written meanwhile is never taken for old.
        let rotation = private_write().create(true).open(dir.join("rotation.lock"))?;
        rotation.lock()?;
        let mut latest = [None; SLOTS];
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            if let Some((slot, time, _)) = entry.file_name().to_str().and_then(capture_id) {
                latest[slot] = latest[slot].max(Some(time));
            }
        }
        let mut order = std::array::from_fn::<_, SLOTS, _>(|slot| slot);
        order.sort_unstable_by_key(|&slot| (latest[slot], slot));
        for slot in order {
            let lock = private_write().create(true).open(dir.join(format!("{slot}.lock")))?;
            match lock.try_lock() {
                Ok(()) => {}
                Err(fs::TryLockError::WouldBlock) => continue,
                Err(fs::TryLockError::Error(error)) => return Err(error),
            }
            for entry in fs::read_dir(dir)? {
                let entry = entry?;
                if entry.file_name().to_str().and_then(capture_id).is_some_and(|id| id.0 == slot) {
                    fs::remove_file(entry.path())?;
                }
            }
            let time = now().as_nanos();
            let path = dir.join(format!("{slot}-{time}-{}.jsonl", std::process::id()));
            let file = private_write().create_new(true).open(&path)?;
            return Ok((Self { file, bytes: 0, _lock: lock }, path));
        }
        Err(io::Error::new(io::ErrorKind::WouldBlock, "all diagnostic log slots are in use"))
    }

    /// Writes whole records; `false` when they would pass the size limit, in which case nothing is written.
    fn append(&mut self, lines: &[u8]) -> io::Result<bool> {
        if lines.len() > MAX_BYTES - self.bytes {
            return Ok(false);
        }
        self.file.write_all(lines)?;
        self.bytes += lines.len();
        Ok(true)
    }
}

fn now() -> std::time::Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
}

fn private_write() -> fs::OpenOptions {
    let mut options = fs::OpenOptions::new();
    options.write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options
}

/// One JSON line for `event`, or `None` for an event without a stable name.
fn record_line<S>(event: &Event<'_>, context: &Context<'_, S>, redact_now: bool) -> Option<Vec<u8>>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    let mut fields = Fields(Map::new());
    event.record(&mut fields);
    let name = fields.0.remove("event")?;
    if redact_now && let Some(Value::String(detail)) = fields.0.get_mut("detail") {
        *detail = redact(detail);
    }
    let metadata = event.metadata();
    let mut record = serde_json::json!({
        "timestamp_unix_ms": u64::try_from(now().as_millis()).unwrap_or(u64::MAX),
        "level": metadata.level().as_str(),
        "target": metadata.target(),
        "event": name,
        "fields": fields.0,
    });
    let spans: Vec<&str> =
        context.event_scope(event).map(|scope| scope.from_root().map(|span| span.name()).collect()).unwrap_or_default();
    if !spans.is_empty() {
        record["spans"] = spans.into();
    }
    let mut line = serde_json::to_vec(&record).ok()?;
    line.push(b'\n');
    Some(line)
}

/// Records the events of [`wants`] into the process capture.
pub(super) struct CaptureLayer;

impl<S> Layer<S> for CaptureLayer
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_event(&self, event: &Event<'_>, context: Context<'_, S>) {
        let Ok(mut state) = STATE.lock() else { return };
        if matches!(*state, State::Off) {
            return;
        }
        let waiting = matches!(*state, State::Undecided(_));
        let Some(line) = record_line(event, &context, !waiting) else { return };
        let outcome = match &mut *state {
            State::Undecided(pending) => {
                if pending.len() + line.len() <= PENDING_MAX {
                    pending.extend_from_slice(&line);
                }
                return;
            }
            State::Open(capture) => capture.append(&line),
            State::Off => return,
        };
        match outcome {
            Ok(true) => {}
            Ok(false) => {
                *state = State::Off;
                super::warn(format_args!("diagnostic log reached its size limit; capture stopped"));
            }
            Err(error) => {
                *state = State::Off;
                super::warn(format_args!("cannot write diagnostic log: {error}; capture stopped"));
            }
        }
    }
}

struct Fields(Map<String, Value>);

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.record_str(field, &format!("{value:?}"));
    }
    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field.name().into(), value.into());
    }
    fn record_bool(&mut self, field: &Field, value: bool) {
        self.0.insert(field.name().into(), value.into());
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        self.0.insert(field.name().into(), value.into());
    }
    fn record_i64(&mut self, field: &Field, value: i64) {
        self.0.insert(field.name().into(), value.into());
    }
}

#[cfg(test)]
mod tests {
    use tracing_subscriber::{
        filter::{LevelFilter, filter_fn},
        layer::SubscriberExt as _,
    };

    use super::*;

    fn lines(path: &Path) -> Vec<Value> {
        fs::read_to_string(path).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }

    fn subscriber() -> impl Subscriber + for<'a> LookupSpan<'a> {
        tracing_subscriber::registry()
            .with(CaptureLayer.with_filter(filter_fn(wants).with_max_level_hint(LevelFilter::DEBUG)))
    }

    #[test]
    fn records_wait_for_the_settings_then_reach_the_file_redacted_and_stop_whole_at_the_limit() {
        let scratch = openosaka_testkit::Scratch::new("diagnostic-capture");
        let detail = format!("mod broken in {}/mods/a.zip", scratch.join("content").display());
        tracing::subscriber::with_default(subscriber(), || {
            // The settings refuse the capture: what waited is dropped and nothing more is kept.
            tracing::debug!(target: "openosaka::startup", event = "startup.early", "Early");
            discard_capture();
            assert!(matches!(*STATE.lock().unwrap(), State::Off));
            *STATE.lock().unwrap() = State::Undecided(Vec::new());

            let span = tracing::info_span!(target: "openosaka::startup", "startup");
            {
                let _inside = span.enter();
                tracing::warn!(target: "openosaka::mods", event = "mods.warning", detail = %detail, "ignored");
                tracing::debug!(target: "openosaka::graphics", "No event name, not recorded");
                tracing::debug!(target: "wgpu", event = "dependency.test", "Foreign target");
            }
            let pending = match std::mem::replace(&mut *STATE.lock().unwrap(), State::Off) {
                State::Undecided(pending) => pending,
                _ => unreachable!("the capture was undecided"),
            };
            // The folder is registered after the records were written, as a settings file in a custom place is.
            super::super::remember_root(&scratch.join("content"), "<content>");
            let (capture, path) = activate(&scratch.join("logs"), &pending).unwrap();
            *STATE.lock().unwrap() = State::Open(capture);
            tracing::debug!(target: "openosaka::graphics", event = "graphics.test", selected = "vulkan", "Selected");
            let filler = "x".repeat(512 * 1024);
            for _ in 0..8 {
                tracing::debug!(target: "openosaka::mods", event = "mods.fill", filler = filler.as_str(), "Fill");
            }

            assert!(matches!(*STATE.lock().unwrap(), State::Off), "reaching the limit stops the capture");
            let bytes = fs::read(&path).unwrap();
            assert!(bytes.len() <= MAX_BYTES && bytes.ends_with(b"\n"));
            let records = lines(&path);
            assert_eq!(records[0]["event"], "mods.warning");
            assert_eq!(records[0]["fields"]["detail"], "mod broken in <content>/mods/a.zip");
            assert_eq!(records[0]["spans"][0], "startup");
            assert_eq!(records[1]["event"], "graphics.test");
            assert!(records.iter().all(|record| record["event"] != "startup.early" && record["target"] != "wgpu"));
            assert!(records.len() < 10, "an oversized record is dropped whole, never cut");
        });
    }

    #[test]
    fn capture_slots_are_private_to_live_processes_and_replace_the_oldest_log() {
        let scratch = openosaka_testkit::Scratch::new("diagnostic-slots");
        let dir = scratch.join("logs");
        let mut open = Vec::new();
        for _ in 0..SLOTS {
            open.push(Capture::open(&dir).unwrap());
        }
        let all = open.iter().map(|(_, path)| path.clone()).collect::<Vec<_>>();
        assert_eq!(Capture::open(&dir).unwrap_err().kind(), io::ErrorKind::WouldBlock);
        let (released, replaced) = open.remove(0);
        drop(released);
        let (_next, path) = Capture::open(&dir).unwrap();
        assert!(!replaced.exists(), "the freed slot's old log is replaced");
        assert!(all.iter().skip(1).all(|path| path.exists()), "logs of running captures stay");
        assert!(path.exists());
        let listed = list_from(&dir).unwrap();
        assert_eq!(listed.len(), SLOTS, "the listing names every capture file and no lock file");
        assert!(listed.windows(2).all(|pair| pair[0].started_unix <= pair[1].started_unix), "oldest first");
    }

    #[test]
    fn attaching_a_capture_accepts_only_a_logs_folder_name_of_complete_records() {
        let scratch = openosaka_testkit::Scratch::new("diagnostic-read");
        let dir = scratch.join("logs");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("0-1-2.jsonl"), b"{\"event\":\"a\"}\n{\"event\":").unwrap();
        fs::write(scratch.join("secret.jsonl"), b"secret\n").unwrap();
        assert_eq!(read_from(&dir, "0-1-2.jsonl").unwrap(), b"{\"event\":\"a\"}\n");
        for name in ["../secret.jsonl", "0-1-2.jsonl/", "secret.jsonl", "9-1-2.jsonl", "../../etc/passwd"] {
            assert!(read_from(&dir, name).is_err(), "{name}");
        }
        fs::write(dir.join("0-1-3.jsonl"), b"private notes\n").unwrap();
        assert!(read_from(&dir, "0-1-3.jsonl").is_err(), "a file whose lines are not records");
        #[cfg(unix)]
        {
            let linked = scratch.join("linked");
            std::os::unix::fs::symlink(&dir, &linked).unwrap();
            assert!(read_from(&linked, "0-1-2.jsonl").is_err(), "a logs folder that is a link");
            assert!(Capture::open(&linked).is_err(), "no capture is created through a linked logs folder");
            std::os::unix::fs::symlink(scratch.join("secret.jsonl"), dir.join("1-1-2.jsonl")).unwrap();
            assert!(read_from(&dir, "1-1-2.jsonl").is_err(), "a link in the logs folder");
        }
    }
}
