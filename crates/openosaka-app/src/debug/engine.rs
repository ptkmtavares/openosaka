//! The thread that owns the world.
//!
//! A [`Session`] is scoped (it borrows the loaded content) and not `Send` (the scene is single-threaded), so one
//! dedicated thread builds each world with `Session::with` and serves the tool calls that reach it over a channel.
//! The same thread owns the offscreen renderer a frame capture draws with. A replacement is prepared before the
//! running world ends and publishes its profile. The MCP server sends its calls asynchronously; every other debug
//! command goes through the blocking [`Client`](super::client::Client).
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::mpsc::{Receiver, Sender},
};

use openosaka_config::{Persistence, SaveName, Settings, VisualOptions};
use openosaka_content::ContentStore;
use openosaka_rules::Ruleset;
use openosaka_runtime::{
    BuildInfo, DAY_SECONDS,
    journal::settings_map,
    session::{Date, Profile, Session, SessionConfig, SessionError},
};
use openosaka_sim::Tables;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::{
    bundle::Bundle,
    params::{CanvasName, Commands, Listing, MenuCall, ShadowMapName},
    replay::{self, Cursor, Stop},
    view,
};

/// Most ticks one `world_step` runs, so a call always returns.
pub(super) const MAX_PASSES: u32 = 1_000_000;

/// Stack size of the `openosaka-world` thread (the commands that drive a session on their own thread use it too).
pub(super) const WORKER_STACK_BYTES: usize = 16 << 20;

/// What the world thread was started with.
pub(super) struct Setup {
    /// The imported content, or why there is none (reported when a world starts, not before).
    pub content: Result<PathBuf, String>,
    pub mods: PathBuf,
    pub visual: VisualOptions,
    /// The settings the run was started with, for the offscreen renderer of `frame_capture` and `debug bench --render`.
    pub resolved: Settings,
    pub config_file: Option<PathBuf>,
    /// Every registry key with its effective value (what `config_get` reports as `settings`).
    pub settings: BTreeMap<String, String>,
    /// What this binary was built from (`config_get` reports it as `build`).
    pub build: BuildInfo,
}

impl Setup {
    /// The setup of the loaded `settings`; `config_file` is the `--config` the settings came from, if any.
    pub(super) fn new(settings: &Settings, config_file: Option<PathBuf>) -> Self {
        Self {
            content: settings.content_dir().map_err(|error| error.to_string()),
            mods: settings.mods_dir(),
            visual: settings.visual,
            resolved: settings.clone(),
            config_file,
            settings: settings_map(settings),
            build: crate::build_info(),
        }
    }
}

/// How a world starts: the `world_start` tool's parameters, or a replay.
pub(super) struct StartRequest {
    pub seed: u32,
    pub profile: Option<PathBuf>,
    pub canvas: Option<CanvasName>,
    pub start_time: Option<f32>,
    pub date: Option<Date>,
    /// A recording to rebuild the world from; it replaces `seed`, `profile`, `canvas`, `start_time` and `date`.
    pub replay: Option<ReplayStart>,
}

/// A recording and how far to replay it as the world starts.
pub(super) struct ReplayStart {
    pub bundle: Box<Bundle>,
    /// Replay to `until` before the start is answered (the `world_replay` tool); `false` leaves the world at update 0
    /// for `Request::ReplayTo` calls.
    pub run: bool,
    /// Where `run` replays to; `None` is the recording's end.
    pub until: Option<u64>,
}

/// One call to the world thread: a tool of the debug suite.
pub(super) enum Request {
    /// Builds a world, ending the running one.
    Start(StartRequest),
    /// Ends the running world.
    Stop,
    Step(u32),
    State,
    /// What the choices would answer now ([`Session::explain_choices`]), all of them or the named one.
    Explain(Option<String>),
    Drain,
    /// Commands computed from the current state and applied in order.
    Commands(Commands),
    ConfigGet,
    /// Replays the recording the world was started from (`StartRequest::replay`) up to this update (`None`: its end).
    ReplayTo(Option<u64>),
    Capture,
    /// Compare the two lighting experiments on the current frame.
    CaptureLighting,
    /// Like `Capture`, with the OpenOsaka menu open on this page over the frame.
    CaptureMenu(crate::debug_args::MenuPage),
    /// Replaces the shader constants the offscreen renderer is tuned with (empty: every default) and drops the
    /// renderer, so the next frame builds its pipelines with them; `None` only lists them. Answered with or without a
    /// running world.
    Tune(Option<Vec<(String, f32)>>),
    /// The layout and sizes of the room shadows after drawing the current frame.
    ShadowStats,
    /// One room shadow map as a grey PNG, after drawing the current frame.
    ShadowMap(ShadowMapName),
    /// One call to the live menu the menu tools drive.
    Menu(MenuCall),
    /// A `list_*` tool: the running world's names, or the built-in rules' while none runs.
    List(Listing),
}

/// What a request answers with.
pub(super) enum Output {
    Json(Value),
    Image { png: Vec<u8>, info: Value },
}

/// The answer to a request: its output, or the refusal or failure message.
pub(super) type Answer = Result<Output, String>;

/// A request and the channel its answer goes back on.
pub(super) struct Job {
    pub request: Request,
    pub reply: oneshot::Sender<Answer>,
}

type Prepared = (ContentStore, SessionConfig, Option<replay::TempProfile>);
type Pending = ((StartRequest, Prepared), oneshot::Sender<Answer>);

enum ReplyKind {
    Starting,
    Stopping,
    Failed,
}

type DeferredReply = (oneshot::Sender<Answer>, ReplyKind);

/// Why a request failed: a refusal leaves the world as it was; a fatal error ended it.
enum Failure {
    Refused(String),
    Fatal(String),
}

impl From<SessionError> for Failure {
    fn from(error: SessionError) -> Self {
        Self::Fatal(format!("the world failed and was ended: {error}"))
    }
}

fn ok(value: Value) -> Result<Output, Failure> {
    Ok(Output::Json(value))
}

/// Starts the world thread; it ends when every sender of `jobs` is gone.
pub(super) fn spawn(setup: Setup, jobs: Receiver<Job>) -> std::io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new()
        .name("openosaka-world".into())
        .stack_size(WORKER_STACK_BYTES)
        .spawn(move || serve(&setup, &jobs))
}

fn serve(setup: &Setup, jobs: &Receiver<Job>) {
    let mut pending = None;
    loop {
        let (start, prepared, reply) = match pending.take() {
            Some(((start, prepared), reply)) => (start, prepared, reply),
            None => match wait_for_start(setup, jobs) {
                Some((start, reply)) => match prepare(setup, &start) {
                    Ok(prepared) => (start, prepared, reply),
                    Err(message) => {
                        drop(reply.send(Err(message)));
                        continue;
                    }
                },
                None => return,
            },
        };
        pending = run_world(setup, jobs, start, prepared, reply);
    }
}

/// Answers what needs no world until a `world_start` arrives; `None` when the server is gone.
fn wait_for_start(setup: &Setup, jobs: &Receiver<Job>) -> Option<(StartRequest, oneshot::Sender<Answer>)> {
    loop {
        let job = jobs.recv().ok()?;
        match job.request {
            Request::Start(start) => return Some((start, job.reply)),
            Request::ConfigGet => drop(job.reply.send(Ok(Output::Json(config(setup, None))))),
            Request::Tune(values) => drop(job.reply.send(capture::tune(values.as_deref()).map(Output::Json))),
            Request::List(listing) => {
                let names = listing.answer(&Tables::of(Ruleset::builtin()));
                drop(job.reply.send(Ok(Output::Json(names))));
            }
            Request::Stop => {
                drop(job.reply.send(Ok(Output::Json(json!({ "stopped": false, "reason": "no world is running" })))))
            }
            _ => drop(job.reply.send(Err("no world is running: call world_start first".into()))),
        }
    }
}

/// Runs one world until it is stopped, replaced (returned) or the server is gone.
fn run_world(
    setup: &Setup,
    jobs: &Receiver<Job>,
    start: StartRequest,
    prepared: Prepared,
    reply: oneshot::Sender<Answer>,
) -> Option<Pending> {
    let (content, config, _temp) = prepared;
    let mut reply = Some((reply, ReplyKind::Starting));
    let mut next = None;
    let (mut cursor, run_to) = match start.replay {
        Some(ReplayStart { bundle, run, until }) => (Some(Cursor::new(bundle)), run.then_some(until)),
        None => (None, None),
    };
    let result = Session::with(&content, &config, |session| {
        // Dropped before the world ends: the renderer keys its resources on the session's assets.
        let mut capture = capture::Capture::new(setup);
        if let Some((start_reply, _)) = reply.take() {
            let started = match cursor.as_mut() {
                Some(cursor) => start_replay(cursor, session, setup, &content, run_to, config.seed),
                None => Ok(start_answer(start.seed, session)),
            };
            match started {
                Ok(answer) => drop(start_reply.send(Ok(Output::Json(answer)))),
                Err(message) => {
                    reply = Some((start_reply, ReplyKind::Failed));
                    return Err(SessionError::new(message));
                }
            }
        }
        while let Ok(job) = jobs.recv() {
            match job.request {
                Request::Start(replacement) => match prepare(setup, &replacement) {
                    Ok(prepared) => {
                        next = Some(((replacement, prepared), job.reply));
                        return Ok(());
                    }
                    Err(message) => drop(job.reply.send(Err(message))),
                },
                Request::Stop => {
                    reply = Some((job.reply, ReplyKind::Stopping));
                    return Ok(());
                }
                request => match handle(setup, session, &mut capture, &mut cursor, request) {
                    Ok(output) => drop(job.reply.send(Ok(output))),
                    Err(Failure::Refused(message)) => drop(job.reply.send(Err(message))),
                    Err(Failure::Fatal(message)) => {
                        reply = Some((job.reply, ReplyKind::Failed));
                        return Err(SessionError::new(message));
                    }
                },
            }
        }
        Ok(())
    });
    finish_world(result, reply, next)
}

fn finish_world<T>(
    result: Result<(), SessionError>,
    reply: Option<DeferredReply>,
    next: Option<(T, oneshot::Sender<Answer>)>,
) -> Option<(T, oneshot::Sender<Answer>)> {
    if let Err(error) = result {
        if let Some((_, reply)) = next {
            drop(reply.send(Err(format!("ending the previous world: {error}"))));
        } else if let Some((reply, kind)) = reply {
            let message = match kind {
                ReplyKind::Starting => format!("starting the world: {error}"),
                ReplyKind::Stopping => format!("ending the world: {error}"),
                ReplyKind::Failed => error.to_string(),
            };
            drop(reply.send(Err(message)));
        } else {
            openosaka_runtime::warning!("tools", "openosaka: the world ended: {error}");
        }
        return None;
    }
    if let Some((reply, ReplyKind::Stopping)) = reply {
        drop(reply.send(Ok(Output::Json(json!({ "stopped": true })))));
    }
    next
}

/// The answer of a replay's start: the recording's description and the world's state; with `run_to` (`Some(until)`;
/// `Some(None)` is the recording's end) the replay has already run that far, as the `world_replay` tool does.
fn start_replay(
    cursor: &mut Cursor,
    session: &mut Session<'_>,
    setup: &Setup,
    content: &ContentStore,
    run_to: Option<Option<u64>>,
    seed: u32,
) -> Result<Value, String> {
    let mut answer = json!({
        "started": true,
        "seed": seed,
        "mods": view::mods(session.mods()),
        "replay": cursor.describe(setup, content),
    });
    if let Some(until) = run_to {
        let reached = cursor.replay_to(session, until).map_err(|stop| match stop {
            Stop::Refused(message) => message,
            Stop::Failed(error) => error.to_string(),
        })?;
        let mut reply = cursor.answer(session, reached);
        answer["replayed_to"] = reply["replayed_to"].take();
        answer["checkpoints"] = reply["checkpoints"].take();
        answer["state"] = reply["state"].take();
    } else {
        answer["state"] = view::state(&session.state());
    }
    Ok(answer)
}

/// What the world of `start` is built from. A replay takes everything from the recording's header (the seed, the
/// canvas, the options, the profile it started from) and ignores the other fields of the request. The profile folder
/// of a replay that starts from a native save is removed when the guard drops.
fn prepare(setup: &Setup, start: &StartRequest) -> Result<Prepared, String> {
    let content = setup.content.as_ref().map_err(Clone::clone)?;
    if let Some(seconds) = start.start_time
        && !(0.0..DAY_SECONDS).contains(&seconds)
    {
        return Err(format!("start_time {seconds} is outside 0..86400"));
    }
    let (config, temp) = match &start.replay {
        Some(replay) => replay::config(&replay.bundle)?,
        None => {
            let mut config = SessionConfig::new(start.seed);
            config.visual = setup.visual;
            config.hidden_content = setup.resolved.game.hidden_content;
            config.mod_options.clone_from(&setup.resolved.mod_options);
            config.world_seconds = start.start_time;
            if let Some(date) = start.date {
                config.date = date;
            }
            if let Some(canvas) = start.canvas {
                config.canvas = canvas.canvas();
            }
            if let Some(dir) = &start.profile {
                config.profile = Profile::Directory(Persistence::new(dir.clone(), SaveName::default()));
            }
            (config, None)
        }
    };
    let store = ContentStore::open_with_mods(content, &setup.mods)
        .map_err(|error| format!("content at {}: {error}", content.display()))?;
    Ok((store, config, temp))
}

fn handle<'s>(
    setup: &Setup,
    session: &mut Session<'s>,
    capture: &mut capture::Capture<'s>,
    replay: &mut Option<Cursor>,
    request: Request,
) -> Result<Output, Failure> {
    match request {
        Request::Step(passes) => {
            if passes > MAX_PASSES {
                return Err(Failure::Refused(format!("passes {passes} is above the limit of {MAX_PASSES} per call")));
            }
            session.step(passes)?;
            ok(step_answer(session))
        }
        Request::State => ok(state_answer(session)),
        Request::Explain(choice) => {
            explain_answer(session, choice.as_deref()).map(Output::Json).map_err(Failure::Refused)
        }
        Request::Drain => ok(drain_answer(session)),
        Request::Commands(build) => apply(session, build).map_err(Failure::Refused).and_then(ok),
        Request::ConfigGet => ok(config(setup, Some(session))),
        Request::Capture => {
            let (png, (width, height)) = capture.png(session).map_err(Failure::Refused)?;
            let actor = session.actor_rect()?.map(|rect| view::pixels(rect, (width, height)));
            Ok(Output::Image {
                info: json!({ "width": width, "height": height, "updates": session.state().updates, "actor": actor }),
                png,
            })
        }
        Request::CaptureLighting => {
            let (png, info) = capture.lighting(session).map_err(Failure::Refused)?;
            Ok(Output::Image { png, info })
        }
        Request::CaptureMenu(page) => {
            let (png, (width, height)) = capture.menu_png(session, page).map_err(Failure::Refused)?;
            Ok(Output::Image {
                info: json!({ "width": width, "height": height, "updates": session.state().updates }),
                png,
            })
        }
        Request::Tune(values) => capture.retune(values.as_deref()).map(Output::Json).map_err(Failure::Refused),
        Request::ShadowStats => capture.shadow_stats(session).map(Output::Json).map_err(Failure::Refused),
        Request::ShadowMap(map) => {
            let (png, info) = capture.shadow_map(session, map).map_err(Failure::Refused)?;
            Ok(Output::Image { png, info })
        }
        Request::Menu(call) => capture.menu(session, call).map_err(Failure::Refused),
        Request::List(listing) => ok(listing.answer(session.tables())),
        Request::ReplayTo(target) => {
            // The worker runs the comparison, so the span has to be entered here for its events to carry it.
            let _span = tracing::info_span!(target: "openosaka::replay", "replay").entered();
            let Some(cursor) = replay.as_mut() else {
                return Err(Failure::Refused(
                    "the running world is not a replay: start one with world_replay (or `openosaka debug replay`)"
                        .into(),
                ));
            };
            match cursor.replay_to(session, target) {
                Ok(updates) => ok(cursor.answer(session, updates)),
                Err(Stop::Refused(message)) => Err(Failure::Refused(message)),
                Err(Stop::Failed(error)) => Err(error.into()),
            }
        }
        Request::Start(_) | Request::Stop => unreachable!("handled by the caller"),
    }
}

/// What `world_step` answers once its ticks have run.
pub(super) fn step_answer(session: &mut Session<'_>) -> Value {
    let events = drain_answer(session);
    let mut reply = json!({ "state": view::state(&session.state()), "events": events });
    let picks = session.drain_picks();
    if !picks.is_empty() {
        reply["choices"] = picks.iter().map(view::pick).collect();
    }
    reply
}

/// What `explain_choices` answers: every choice, or the one named.
fn explain_answer(session: &Session<'_>, choice: Option<&str>) -> Result<Value, String> {
    let mut picks = session.explain_choices().map_err(|error| error.to_string())?;
    if let Some(name) = choice {
        if !picks.iter().any(|pick| pick.choice == name) {
            let valid: Vec<&str> = picks.iter().map(|pick| pick.choice.as_str()).collect();
            return Err(format!("unknown choice {name:?}; valid choices: {}", valid.join(", ")));
        }
        picks.retain(|pick| pick.choice == name);
    }
    Ok(picks.iter().map(view::pick).collect())
}

/// What `world_state` answers.
pub(super) fn state_answer(session: &mut Session<'_>) -> Value {
    let snapshot = session.state();
    let mut state = view::state(&snapshot);
    view::actor(&mut state, &snapshot, &session.rule_facts());
    state["physics"] = view::physics(&session.physics());
    state["mods"] = view::mods(session.mods());
    state
}

/// What `world_start` answers for a world that runs from its seed.
pub(super) fn start_answer(seed: u32, session: &Session<'_>) -> Value {
    json!({ "started": true, "seed": seed, "mods": view::mods(session.mods()), "state": view::state(&session.state()) })
}

/// What `events_drain` answers: the events since the last drain.
pub(super) fn drain_answer(session: &mut Session<'_>) -> Value {
    Value::Array(session.drain_events().map(|event| view::event(&event)).collect())
}

/// Applies the commands of a tool that changes the world, and what such a tool answers.
pub(super) fn apply(session: &mut Session<'_>, build: Commands) -> Result<Value, String> {
    let commands = build(&session.state());
    let total = commands.len();
    for (applied, command) in commands.into_iter().enumerate() {
        session.command(command).map_err(|error| {
            let applied = if applied == 0 {
                String::new()
            } else {
                format!(" ({applied} of {total} commands were applied before it)")
            };
            format!("{error}{applied}")
        })?;
    }
    Ok(json!({ "applied": total, "takes_effect": "at the next world_step", "state": view::state(&session.state()) }))
}

/// What `config_get` reports: the server's paths, the effective settings, the build and (with a world) its options.
fn config(setup: &Setup, session: Option<&Session<'_>>) -> Value {
    json!({
        "content": setup.content.as_ref().ok().map(|path| path.display().to_string()),
        "content_error": setup.content.as_ref().err(),
        "mods": setup.mods.display().to_string(),
        "settings_file": setup.config_file.as_ref().map(|path| path.display().to_string()),
        "settings": setup.settings,
        "build": setup.build,
        "options": session.map(|session| view::options(&session.state().options)),
    })
}

/// Offscreen frame rendering, which needs the window feature's renderer.
#[cfg(feature = "window")]
mod capture;

#[cfg(not(feature = "window"))]
mod capture {
    use openosaka_runtime::session::Session;

    use super::Setup;

    pub(super) struct Capture<'s>(std::marker::PhantomData<&'s ()>);

    /// Nothing can be tuned without a renderer: an empty set is accepted, a value is refused.
    pub(super) fn tune(values: Option<&[(String, f32)]>) -> Result<serde_json::Value, String> {
        if values.is_none_or(<[_]>::is_empty) {
            Ok(serde_json::json!({ "tunables": [] }))
        } else {
            Err("render_tune is unavailable: this build has no `window` feature".into())
        }
    }

    impl<'s> Capture<'s> {
        pub(super) fn new(_: &Setup) -> Self {
            Self(std::marker::PhantomData)
        }

        pub(super) fn retune(&mut self, values: Option<&[(String, f32)]>) -> Result<serde_json::Value, String> {
            tune(values)
        }

        pub(super) fn png(&mut self, _: &mut Session<'_>) -> Result<(Vec<u8>, (u32, u32)), String> {
            Err("frame_capture is unavailable: this build has no `window` feature".into())
        }

        pub(super) fn lighting(&mut self, _: &mut Session<'_>) -> Result<(Vec<u8>, serde_json::Value), String> {
            Err("lighting comparison is unavailable: this build has no `window` feature".into())
        }

        pub(super) fn shadow_stats(&mut self, _: &mut Session<'_>) -> Result<serde_json::Value, String> {
            Err("shadow_stats is unavailable: this build has no `window` feature".into())
        }

        pub(super) fn shadow_map(
            &mut self,
            _: &mut Session<'_>,
            _: super::ShadowMapName,
        ) -> Result<(Vec<u8>, serde_json::Value), String> {
            Err("shadow_map is unavailable: this build has no `window` feature".into())
        }

        pub(super) fn menu(&mut self, _: &mut Session<'_>, _: super::MenuCall) -> Result<super::Output, String> {
            Err("the menu tools are unavailable: this build has no `window` feature".into())
        }

        pub(super) fn menu_png(
            &mut self,
            _: &mut Session<'_>,
            _: crate::debug_args::MenuPage,
        ) -> Result<(Vec<u8>, (u32, u32)), String> {
            Err("the menu capture is unavailable: this build has no `window` feature".into())
        }
    }
}

/// Sender half the server clones per call.
pub(super) type Jobs = Sender<Job>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_reports_the_final_save_result() {
        for succeeds in [true, false] {
            let (reply, mut answer) = oneshot::channel();
            assert!(matches!(answer.try_recv(), Err(oneshot::error::TryRecvError::Empty)));
            let result = if succeeds {
                Ok(())
            } else {
                Err(openosaka_runtime::WorldError::FinalSave(openosaka_runtime::ProfileError::Store(
                    openosaka_runtime::persistence::StoreError::Io {
                        path: "profile".into(),
                        operation: "write",
                        source: std::io::Error::from(std::io::ErrorKind::PermissionDenied),
                        publication: openosaka_runtime::persistence::Publication::NotPublished,
                    },
                ))
                .into())
            };
            finish_world::<()>(result, Some((reply, ReplyKind::Stopping)), None);
            match answer.try_recv().expect("stop receives an answer") {
                Ok(Output::Json(value)) if succeeds => assert_eq!(value["stopped"], true),
                Err(message) if !succeeds => assert!(message.contains("final save:"), "{message}"),
                _ => panic!("stop must report the final save result"),
            }
        }
    }

    #[test]
    fn replacement_waits_for_previous_world_to_finish() {
        let (reply, mut answer) = oneshot::channel();
        let error = openosaka_runtime::WorldError::FinalSave(openosaka_runtime::ProfileError::Store(
            openosaka_runtime::persistence::StoreError::Io {
                path: "profile".into(),
                operation: "write",
                source: std::io::Error::from(std::io::ErrorKind::PermissionDenied),
                publication: openosaka_runtime::persistence::Publication::NotPublished,
            },
        ));
        let result = finish_world(Err(error.into()), None, Some((7, reply)));
        assert!(result.is_none(), "a failed final save must not start the replacement");
        let Err(message) = answer.try_recv().expect("the replacement receives an answer") else {
            panic!("the replacement must receive an error");
        };
        assert!(message.contains("final save:"), "{message}");

        let (reply, mut answer) = oneshot::channel();
        let Some((seed, reply)) = finish_world(Ok(()), None, Some((7, reply))) else {
            panic!("a successful final save must allow the replacement");
        };
        assert_eq!(seed, 7);
        drop(reply.send(Ok(Output::Json(json!({ "started": true })))));
        assert!(matches!(answer.try_recv(), Ok(Ok(Output::Json(_)))));
    }
}
