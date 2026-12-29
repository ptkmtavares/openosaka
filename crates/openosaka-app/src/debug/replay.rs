//! Replay: rebuilding the world a user recorded and feeding its inputs back.
//!
//! [`Cursor`] runs on the world thread. It steps the replayed session to each journal entry's update and applies the
//! entry there (a pointer input, a menu row) or compares it (the RNG and pose digests), so a replay that agrees with
//! the recording reports every checkpoint as matched. [`run`] is the `debug replay` command: it drives a cursor through
//! the blocking client, captures frames at the marks the player made, and writes `replay.json`.
use std::{
    collections::BTreeMap,
    error::Error,
    fs,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

use openosaka_config::{DEFAULT_WINDOW_CONFIG, Persistence, SaveName, cli::SettingsArgs};
use openosaka_content::ContentStore;
use openosaka_runtime::{
    journal::{self, EntryKind, MenuEntry},
    session::{Canvas, Command, Profile, Session, SessionConfig, SessionError},
};
use serde_json::{Value, json};

use super::{
    bundle::Bundle,
    client::Client,
    engine::{Output, ReplayStart, Request, Setup, StartRequest},
    trace, view,
    world::json_of,
};
use crate::debug_args::ReplayArgs;

/// The temporary profile folder a replay starts from when the recording started from a native save; removed on drop.
pub(super) struct TempProfile(PathBuf);

impl Drop for TempProfile {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

impl TempProfile {
    fn create() -> Result<Self, String> {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        loop {
            let dir = std::env::temp_dir().join(format!(
                "openosaka-replay-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            #[cfg(unix)]
            let builder = {
                use std::os::unix::fs::DirBuilderExt;
                let mut builder = fs::DirBuilder::new();
                builder.mode(0o700);
                builder
            };
            #[cfg(not(unix))]
            let builder = fs::DirBuilder::new();
            match builder.create(&dir) {
                Ok(()) => return Ok(Self(dir)),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(format!("{}: {error}", dir.display())),
            }
        }
    }
}

/// Why a replay request did not complete.
pub(super) enum Stop {
    /// The request is not possible in the world's current state; the world is as it was.
    Refused(String),
    /// The session failed and has ended.
    Failed(SessionError),
}

impl From<SessionError> for Stop {
    fn from(error: SessionError) -> Self {
        Self::Failed(error)
    }
}

/// The session configuration the recording's header describes, and the profile folder it starts from.
///
/// The header's registry map gives the settings the session ran with. `game.initialize` and `window.clip` only apply
/// to a window run (a headless or wallpaper run ignores them), as in the frontends. A recording that started from a
/// native save (`start.osaka`) is replayed from a copy of it.
pub(super) fn config(bundle: &Bundle) -> Result<(SessionConfig, Option<TempProfile>), String> {
    let header = &bundle.header;
    if header.frontend == "crash-test" {
        return Err("this session is a crash test: it has no world to replay".into());
    }
    let settings = bundle.settings()?;
    let windowed = header.frontend == "window";
    let mut config = SessionConfig::new(header.seed);
    config.world_seconds = header.world_seconds;
    config.date = header.date;
    config.start_routine = bundle.start_routine.clone();
    config.canvas = match settings.resolution.unwrap_or(DEFAULT_WINDOW_CONFIG) {
        0 => Canvas::Small,
        1 => Canvas::Medium,
        _ => Canvas::Big,
    };
    config.clip = windowed && settings.window.clip;
    config.hirahira = settings.game.hirahira;
    config.hidden_content = settings.game.hidden_content;
    config.mod_options.clone_from(&settings.mod_options);
    config.camera_auto = settings.game.camera_auto;
    config.visual = settings.visual;
    let mut temp = None;
    if let Some(image) = &bundle.start_image {
        let guard = TempProfile::create()?;
        let persistence = Persistence::new(guard.0.clone(), SaveName::default());
        let profile = persistence.dir();
        fs::create_dir_all(&profile).map_err(|error| format!("{}: {error}", profile.display()))?;
        let save = profile.join(openosaka_runtime::persistence::PRIMARY);
        fs::write(&save, image).map_err(|error| format!("{}: {error}", save.display()))?;
        config.profile = Profile::Directory(persistence);
        temp = Some(guard);
    }
    Ok((config, temp))
}

/// The replay of one recording on the world thread.
pub(super) struct Cursor {
    bundle: Box<Bundle>,
    /// The next entry of `bundle.entries` to apply.
    next: usize,
    compared: u32,
    matched: u32,
    first_divergence: Option<Value>,
}

impl Cursor {
    pub(super) fn new(bundle: Box<Bundle>) -> Self {
        Self { bundle, next: 0, compared: 0, matched: 0, first_divergence: None }
    }

    /// What the start of the replay answers with: the recording's header and marks, whether this build, content and
    /// mods are the recording's, and the warnings about what a replay cannot reproduce.
    pub(super) fn describe(&self, setup: &Setup, content: &ContentStore) -> Value {
        let header = &self.bundle.header;
        let fingerprint = setup.content.as_ref().ok().and_then(|path| journal::content_fingerprint(path).ok());
        // What a play of this content applies: the mods whose rules do not load are left out, as at play.
        let resolved = openosaka_rules::resolve(content).ok();
        let applied = resolved.as_ref().map_or(content, |resolution| resolution.content(content));
        let mods_match = header.mods.len() == applied.mods().len()
            && header
                .mods
                .iter()
                .zip(applied.mods())
                .all(|(recorded, now)| recorded.id == now.id && recorded.version == now.version);
        let rules_match = header.rules == applied.rules_fingerprint();
        let build_match = header.build.commit == setup.build.commit
            && header.build.commit != "unknown"
            && header.build.dirty == Some(false)
            && setup.build.dirty == Some(false);
        let content_match = fingerprint.is_some() && fingerprint == header.content.fingerprint;
        let mut warnings = Vec::new();
        if !build_match {
            warnings.push(format!(
                "the recording build (commit {}, dirty {:?}) and this build (commit {}, dirty {:?}) do not have a confirmed clean matching commit",
                header.build.commit, header.build.dirty, setup.build.commit, setup.build.dirty
            ));
        }
        if !content_match {
            warnings.push("the imported content is not the recording's (its manifest differs)".to_owned());
        }
        if !mods_match {
            let recorded: Vec<&str> = header.mods.iter().map(|recorded| recorded.id.as_str()).collect();
            warnings.push(format!("the mods are not the recording's (it ran with: {})", recorded.join(", ")));
        } else if !rules_match {
            warnings.push("the rules of the mods are not the recording's (a rule file changed)".to_owned());
        }
        let missing: Vec<&String> =
            header.build.features.iter().filter(|name| !setup.build.features.contains(name)).collect();
        if !missing.is_empty() {
            warnings.push(format!(
                "the recording's build had features this build lacks: {}",
                missing.iter().map(|name| name.as_str()).collect::<Vec<_>>().join(", ")
            ));
        }
        if header.settings.get("game.pacing").is_some_and(|pacing| {
            super::bundle::literal_value(pacing).is_ok_and(|value| value.as_str() == Some("original"))
        }) {
            warnings
                .push("the recording ran with game.pacing = \"original\"; the replay runs the modern pacing".into());
        }
        if header.fallback.is_some() {
            warnings.push("the recording fell back to the base content because its mods failed to load".into());
        }
        json!({
            "name": self.bundle.name,
            "header": header,
            "marks": self.bundle.marks.iter().map(|mark| json!({
                "index": mark.index,
                "update": mark.update,
                "screenshot": mark.screenshot.is_some(),
            })).collect::<Vec<_>>(),
            "end_update": self.bundle.end_update(),
            "end": self.bundle.end().map(|entry| end_json(entry.u, &entry.kind)),
            "crash": self.bundle.crash,
            "build_match": build_match,
            "content_match": content_match,
            "mods_match": mods_match && rules_match,
            "warnings": warnings,
        })
    }

    /// The checkpoint comparison so far.
    pub(super) fn checkpoints(&self) -> Value {
        json!({ "compared": self.compared, "matched": self.matched, "first_divergence": self.first_divergence })
    }

    /// Replays up to `target` (`None`: the recording's last entry): steps to each entry, applies or compares it, then
    /// steps on to `target`. Returns the update the session is at. An entry the session has already passed (it was
    /// stepped by hand) refuses, since feeding it late would not be the recording.
    pub(super) fn replay_to(&mut self, session: &mut Session<'_>, target: Option<u64>) -> Result<u64, Stop> {
        let target = target.unwrap_or_else(|| self.bundle.end_update());
        let state = session.state();
        if state.paused || (state.speed - 1.0).abs() > f32::EPSILON {
            return Err(Stop::Refused(
                "a replay needs the world running at speed 1: resume it (set_simulation) or start the replay again"
                    .into(),
            ));
        }
        let mut now = state.updates;
        while let Some(entry) = self.bundle.entries.get(self.next).filter(|entry| entry.u <= target) {
            let entry = entry.clone();
            let inputs = match &entry.kind {
                EntryKind::Pointer(_) | EntryKind::Poke(_) | EntryKind::Check { .. } | EntryKind::Date(_) => true,
                EntryKind::Menu(menu) => !matches!(menu, MenuEntry::Sound(_)),
                _ => false,
            };
            if entry.u < now {
                if inputs {
                    return Err(Stop::Refused(format!(
                        "the world is at update {now}, past journal entry at update {}; start the replay again",
                        entry.u
                    )));
                }
                self.next += 1;
                continue;
            }
            now = advance(session, now, entry.u)?;
            match &entry.kind {
                EntryKind::Pointer(input) => session
                    .command(Command::Pointer(*input))
                    .map_err(|error| Stop::Refused(format!("journal entry at update {}: {error}", entry.u)))?,
                EntryKind::Poke(target) => session
                    .command(Command::Poke(target.clone()))
                    .map_err(|error| Stop::Refused(format!("journal entry at update {}: {error}", entry.u)))?,
                EntryKind::Menu(menu) if inputs => session
                    .command(Command::Menu(menu.command()))
                    .map_err(|error| Stop::Refused(format!("journal entry at update {}: {error}", entry.u)))?,
                EntryKind::Check { rng, pose } => self.compare(session, entry.u, rng, pose),
                EntryKind::Date(date) => session
                    .command(Command::SetDate(*date))
                    .map_err(|error| Stop::Refused(format!("journal entry at update {}: {error}", entry.u)))?,
                // The speed, pause, mark, GPU and end entries do not change the simulation; a sound switch has no
                // audio engine to change here and the simulation does not read it.
                _ => {}
            }
            self.next += 1;
        }
        Ok(advance(session, now, target)?)
    }

    /// Compares the recorded digests of update `u` with the session's.
    fn compare(&mut self, session: &Session<'_>, u: u64, rng: &str, pose: &str) {
        let state = session.state();
        let (now_rng, now_pose) = (format!("{:08x}", state.rng), format!("{:016x}", state.pose_digest));
        self.compared += 1;
        if now_rng == rng && now_pose == pose {
            self.matched += 1;
        } else if self.first_divergence.is_none() {
            tracing::debug!(
                target: "openosaka::replay",
                event = "replay.first_divergence",
                update = u,
                rng_mismatch = now_rng != rng,
                pose_mismatch = now_pose != pose,
                "Replay checkpoint diverged"
            );
            self.first_divergence = Some(json!({
                "update": u,
                "recorded": { "rng": rng, "pose": pose },
                "replayed": { "rng": now_rng, "pose": now_pose },
            }));
        }
    }

    /// The answer of a request that replayed: where the session is, the checkpoints so far and its state.
    pub(super) fn answer(&self, session: &Session<'_>, replayed_to: u64) -> Value {
        json!({
            "replayed_to": replayed_to,
            "checkpoints": self.checkpoints(),
            "state": view::state(&session.state()),
        })
    }
}

/// Steps `session` from update `now` to `to` and returns `to`. A session that does not advance (it cannot, at speed 1
/// and not paused) is an error rather than a hang.
fn advance(session: &mut Session<'_>, mut now: u64, to: u64) -> Result<u64, SessionError> {
    while now < to {
        session.step(u32::try_from(to - now).unwrap_or(u32::MAX))?;
        let reached = session.state().updates;
        if reached <= now {
            return Err(SessionError::new(format!("the replay cannot advance past update {now}")));
        }
        now = reached;
    }
    Ok(now)
}

/// `{ "u", "reason", "message" }` of an `End` entry.
fn end_json(u: u64, kind: &EntryKind) -> Value {
    match kind {
        EntryKind::End { reason, message } => json!({ "u": u, "reason": reason, "message": message }),
        _ => Value::Null,
    }
}

/// What `debug replay` does at one update on its way to the end.
#[derive(Default)]
struct Stopover {
    /// Write a `trace.jsonl` line.
    trace: bool,
    /// Capture a frame to these files (relative to the output directory).
    captures: Vec<String>,
}

/// Merges requested captures with trace updates without allocating one entry per trace line.
fn planned_stopovers(
    captures: BTreeMap<u64, Stopover>,
    every: Option<u64>,
    until: u64,
) -> impl Iterator<Item = (u64, Stopover)> {
    let mut captures = captures.into_iter().peekable();
    let mut traces = std::iter::successors(every, move |update| update.checked_add(every?))
        .take_while(move |&update| update <= until)
        .peekable();
    std::iter::from_fn(move || {
        let capture = captures.peek().map(|(update, _)| *update);
        let trace = traces.peek().copied();
        let update = match (capture, trace) {
            (Some(a), Some(b)) => a.min(b),
            (Some(update), None) | (None, Some(update)) => update,
            (None, None) => return None,
        };
        let mut stopover = if capture == Some(update) { captures.next()?.1 } else { Stopover::default() };
        if trace == Some(update) {
            stopover.trace = true;
            let _ = traces.next();
        }
        Some((update, stopover))
    })
}

/// `debug replay`.
pub(crate) fn run(settings_args: &SettingsArgs, args: ReplayArgs) -> Result<(), Box<dyn Error>> {
    let _span = tracing::info_span!(target: "openosaka::replay", "replay").entered();
    let settings = settings_args.load_existing(Some(openosaka_config::Mode::Window))?;
    openosaka_runtime::diagnostics::configure(&settings);
    let bundle = Bundle::open(&args.bundle)?;
    let out = match &args.out {
        Some(out) => out.clone(),
        None => super::world::fresh_out_dir(&format!("replay-{}", bundle.name))?,
    };
    fs::create_dir_all(&out).map_err(|error| format!("{}: {error}", out.display()))?;

    // What the command needs of the bundle after it moves to the world thread.
    let (end, name) = (bundle.end_update(), bundle.name.clone());
    let until = args.until.unwrap_or(end);
    let mut stopovers: BTreeMap<u64, Stopover> = BTreeMap::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut marks = Vec::new();
    for mark in &bundle.marks {
        let mut entry = json!({ "index": mark.index, "update": mark.update, "original": null, "replay": null });
        if let Some(png) = &mark.screenshot {
            let file = format!("mark-{}.original.png", mark.index);
            write_file(&out, &file, png)?;
            entry["original"] = json!(file);
        }
        if args.capture_marks {
            if mark.update > until {
                warnings.push(format!(
                    "mark {} (update {}) is after --until {until}; not captured",
                    mark.index, mark.update
                ));
            } else {
                let file = format!("mark-{}.replay.png", mark.index);
                entry["replay"] = json!(file);
                stopovers.entry(mark.update).or_default().captures.push(file);
            }
        }
        marks.push(entry);
    }
    for &update in &args.capture_at {
        if update > until {
            warnings
                .push(format!("--capture-at {update} is after the end of the replay (update {until}); not captured"));
        } else {
            stopovers.entry(update).or_default().captures.push(format!("u{update}.png"));
        }
    }
    let crash = bundle.crash.clone();

    let client = Client::start(Setup::new(&settings, settings_args.config.clone()))?;
    super::world::tune_client(&client, &args.tune.tune)?;
    let started = json_of(client.call(Request::Start(StartRequest {
        seed: bundle.header.seed,
        profile: None,
        canvas: None,
        start_time: None,
        date: None,
        replay: Some(ReplayStart { bundle: Box::new(bundle), run: false, until: None }),
    }))?)?;
    let described = started["replay"].clone();
    let local_warning_count = warnings.len();
    for line in described["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        openosaka_runtime::warning!("replay", "{line}");
        warnings.push(line.to_owned());
    }

    let mut trace = match args.trace_every {
        Some(_) => Some(BufWriter::new(
            fs::File::create(out.join("trace.jsonl")).map_err(|error| format!("trace.jsonl: {error}"))?,
        )),
        None => None,
    };
    for (update, stopover) in planned_stopovers(stopovers, args.trace_every, until) {
        let reached = json_of(client.call(Request::ReplayTo(Some(update)))?)?;
        if let (true, Some(trace)) = (stopover.trace, trace.as_mut()) {
            writeln!(trace, "{}", trace::line(update, &reached["state"], None, None, None))?;
        }
        for file in &stopover.captures {
            match client.call(Request::Capture)? {
                Output::Image { png, .. } => write_file(&out, file, &png)?,
                Output::Json(_) => return Err("the capture did not return an image".into()),
            }
        }
    }
    if let Some(trace) = trace.as_mut() {
        trace.flush().map_err(|error| format!("trace.jsonl: {error}"))?;
    }
    let finished = json_of(client.call(Request::ReplayTo(Some(until)))?)?;
    drop(client);

    let checkpoints = finished["checkpoints"].clone();
    let diverged = !checkpoints["first_divergence"].is_null();
    let report = json!({
        "bundle": args.bundle.display().to_string(),
        "build_match": described["build_match"],
        "content_match": described["content_match"],
        "mods_match": described["mods_match"],
        "replayed_to": finished["replayed_to"],
        "end": described["end"],
        "end_update": end,
        "checkpoints": checkpoints,
        "marks": marks,
        "crash": crash,
        "warnings": warnings,
        "state": finished["state"],
    });
    let report_path = out.join("replay.json");
    fs::write(&report_path, serde_json::to_string_pretty(&report)?)
        .map_err(|error| format!("{}: {error}", report_path.display()))?;
    for line in &warnings[..local_warning_count] {
        openosaka_runtime::warning!("replay", "{line}");
    }
    if args.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print_summary(&name, &report, &out);
    }
    if diverged {
        let divergence = &checkpoints["first_divergence"];
        return Err(format!(
            "the replay diverged from the recording at update {} (rng {} against {}, pose {} against {}); see {}",
            divergence["update"],
            divergence["recorded"]["rng"],
            divergence["replayed"]["rng"],
            divergence["recorded"]["pose"],
            divergence["replayed"]["pose"],
            report_path.display()
        )
        .into());
    }
    Ok(())
}

/// The few lines `debug replay` prints without `--json`.
fn print_summary(name: &str, report: &Value, out: &Path) {
    let checkpoints = &report["checkpoints"];
    println!("replayed {name} to update {} (the recording has {})", report["replayed_to"], report["end_update"]);
    println!("checkpoints: {} of {} match", checkpoints["matched"], checkpoints["compared"]);
    for (label, key) in [("build", "build_match"), ("content", "content_match"), ("mods", "mods_match")] {
        println!(
            "{label}: {}",
            if report[key] == true { "same as the recording" } else { "differs from the recording" }
        );
    }
    match &report["end"] {
        Value::Null => println!("the recording has no end entry (the game was killed or crashed)"),
        end => println!("the recording ended with: {}", end["reason"]),
    }
    if !report["crash"].is_null() {
        println!("the session crashed: {}", report["crash"]["message"]);
    }
    for mark in report["marks"].as_array().into_iter().flatten() {
        println!("mark {} at update {}", mark["index"], mark["update"]);
    }
    println!("{}", out.display());
}

/// Writes `bytes` to `relative` under `out`.
fn write_file(out: &Path, relative: &str, bytes: &[u8]) -> Result<(), String> {
    let path = out.join(relative);
    fs::write(&path, bytes).map_err(|error| format!("{}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopovers_merge_captures_and_traces_in_order() {
        let captures = [(0, "start"), (2, "both"), (5, "capture"), (6, "last")]
            .into_iter()
            .map(|(update, name)| (update, Stopover { trace: false, captures: vec![name.to_owned()] }))
            .collect();
        let actual: Vec<_> =
            planned_stopovers(captures, Some(2), 6).map(|(update, stop)| (update, stop.trace, stop.captures)).collect();
        assert_eq!(
            actual,
            vec![
                (0, false, vec!["start".to_owned()]),
                (2, true, vec!["both".to_owned()]),
                (4, true, vec![]),
                (5, false, vec!["capture".to_owned()]),
                (6, true, vec!["last".to_owned()]),
            ]
        );
    }

    #[test]
    fn trace_stopovers_are_lazy_and_stop_at_integer_overflow() {
        let first: Vec<_> =
            planned_stopovers(BTreeMap::new(), Some(1), u64::MAX).take(3).map(|(update, _)| update).collect();
        assert_eq!(first, [1, 2, 3]);
        let last: Vec<_> =
            planned_stopovers(BTreeMap::new(), Some(u64::MAX), u64::MAX).map(|(update, _)| update).collect();
        assert_eq!(last, [u64::MAX]);
        assert_eq!(planned_stopovers(BTreeMap::new(), None, u64::MAX).count(), 0);
    }
}
