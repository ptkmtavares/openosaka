//! The thread that owns the world.
//!
//! A [`Session`] is scoped (it borrows the loaded content) and not `Send` (the scene is single-threaded), so one
//! dedicated thread builds each world with `Session::with` and serves the tool calls that reach it over a channel.
//! The same thread owns the offscreen renderer a frame capture draws with. `world_start` while a world runs ends it
//! (publishing its profile) and builds the next one on this thread. The MCP server sends its calls asynchronously;
//! every other debug command goes through the blocking [`Client`](super::client::Client).
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::mpsc::{Receiver, Sender},
};

use openosaka_config::{Backend, Persistence, SaveName, Settings, TextureCompression, VisualOptions};
use openosaka_content::ContentStore;
use openosaka_runtime::{
    BuildInfo,
    journal::settings_map,
    session::{Profile, Session, SessionConfig, SessionError},
};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::{
    bundle::Bundle,
    params::{CanvasName, Commands},
    replay::{self, Cursor, Stop},
    view,
};

/// Most ticks one `world_step` runs, so a call always returns.
pub(super) const MAX_PASSES: u32 = 1_000_000;

/// Stack size of the `openosaka-world` thread (the commands that drive a session on their own thread use it too).
pub(super) const WORKER_STACK_BYTES: usize = 16 << 20;
/// Seconds in one game day.
const DAY_SECONDS: f32 = 86_400.0;

/// What the world thread was started with.
#[cfg_attr(
    not(feature = "window"),
    expect(dead_code, reason = "the renderer settings are read by the offscreen renderer, which needs `window`")
)]
pub(super) struct Setup {
    /// The imported content, or why there is none (reported when a world starts, not before).
    pub content: Result<PathBuf, String>,
    pub mods: PathBuf,
    pub visual: VisualOptions,
    pub backend: Backend,
    pub mipmaps: bool,
    pub texture_compression: TextureCompression,
    /// `graphics.render_scale` in thousandths, for `frame_capture`.
    pub render_scale_milli: u32,
    /// Brightness of the 3D view in percent, for `frame_capture`.
    pub brightness_percent: u16,
    /// Brightness of the in-game interface in percent, for `frame_capture`.
    pub ui_brightness_percent: u16,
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
            backend: settings.graphics.backend,
            mipmaps: settings.graphics.mipmaps,
            texture_compression: settings.graphics.texture_compression,
            render_scale_milli: settings.graphics.render_scale_milli,
            brightness_percent: settings.color.brightness_percent,
            ui_brightness_percent: settings.color.ui_brightness_percent,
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
    /// A recording to rebuild the world from; it replaces `seed`, `profile`, `canvas` and `start_time`.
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
    Drain,
    /// Commands computed from the current state and applied in order.
    Commands(Commands),
    ConfigGet,
    /// Replays the recording the world was started from (`StartRequest::replay`) up to this update (`None`: its end).
    ReplayTo(Option<u64>),
    Capture,
    /// A fixed answer that needs no world (the `list_*` tools); it is answered with or without a running world.
    Static(Value),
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
        let (start, reply) = match pending.take() {
            Some(next) => next,
            None => match wait_for_start(setup, jobs) {
                Some(next) => next,
                None => return,
            },
        };
        pending = run_world(setup, jobs, start, reply);
    }
}

/// Answers what needs no world until a `world_start` arrives; `None` when the server is gone.
fn wait_for_start(setup: &Setup, jobs: &Receiver<Job>) -> Option<(StartRequest, oneshot::Sender<Answer>)> {
    loop {
        let job = jobs.recv().ok()?;
        match job.request {
            Request::Start(start) => return Some((start, job.reply)),
            Request::ConfigGet => drop(job.reply.send(Ok(Output::Json(config(setup, None))))),
            Request::Static(value) => drop(job.reply.send(Ok(Output::Json(value)))),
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
    reply: oneshot::Sender<Answer>,
) -> Option<(StartRequest, oneshot::Sender<Answer>)> {
    let (content, config, _temp) = match prepare(setup, &start) {
        Ok(prepared) => prepared,
        Err(message) => {
            drop(reply.send(Err(message)));
            return None;
        }
    };
    let mut reply = Some(reply);
    let mut next = None;
    let (mut cursor, run_to) = match start.replay {
        Some(ReplayStart { bundle, run, until }) => (Some(Cursor::new(bundle)), run.then_some(until)),
        None => (None, None),
    };
    let result = Session::with(&content, &config, |session| {
        // Dropped before the world ends: the renderer keys its resources on the session's assets.
        let mut capture = capture::Capture::new(setup);
        if let Some(reply) = reply.take() {
            let started = match cursor.as_mut() {
                Some(cursor) => start_replay(cursor, session, setup, &content, run_to, config.seed),
                None => Ok(json!({ "started": true, "seed": start.seed, "state": view::state(&session.state()) })),
            };
            match started {
                Ok(answer) => drop(reply.send(Ok(Output::Json(answer)))),
                Err(message) => {
                    drop(reply.send(Err(message.clone())));
                    return Err(SessionError::new(message));
                }
            }
        }
        while let Ok(job) = jobs.recv() {
            match job.request {
                Request::Start(replacement) => {
                    next = Some((replacement, job.reply));
                    return Ok(());
                }
                Request::Stop => {
                    drop(job.reply.send(Ok(Output::Json(json!({ "stopped": true })))));
                    return Ok(());
                }
                request => match handle(setup, session, &mut capture, &mut cursor, request) {
                    Ok(output) => drop(job.reply.send(Ok(output))),
                    Err(Failure::Refused(message)) => drop(job.reply.send(Err(message))),
                    Err(Failure::Fatal(message)) => {
                        drop(job.reply.send(Err(message.clone())));
                        return Err(SessionError::new(message));
                    }
                },
            }
        }
        Ok(())
    });
    if let Err(error) = result {
        match reply.take() {
            Some(reply) => drop(reply.send(Err(format!("starting the world: {error}")))),
            None => eprintln!("openosaka: the world ended: {error}"),
        }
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
    let mut answer = json!({ "started": true, "seed": seed, "replay": cursor.describe(setup, content) });
    if let Some(until) = run_to {
        let reached = cursor.replay_to(session, until).map_err(|stop| match stop {
            Stop::Refused(message) => message,
            Stop::Failed(error) => error.to_string(),
        })?;
        let reply = cursor.answer(session, reached);
        answer["replayed_to"] = reply["replayed_to"].clone();
        answer["checkpoints"] = reply["checkpoints"].clone();
        answer["state"] = reply["state"].clone();
    } else {
        answer["state"] = view::state(&session.state());
    }
    Ok(answer)
}

/// What the world of `start` is built from. A replay takes everything from the recording's header (the seed, the
/// canvas, the options, the profile it started from) and ignores the other fields of the request. The profile folder
/// of a replay that starts from a native save is removed when the guard drops.
fn prepare(
    setup: &Setup,
    start: &StartRequest,
) -> Result<(ContentStore, SessionConfig, Option<replay::TempProfile>), String> {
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
            config.world_seconds = start.start_time;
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

fn handle(
    setup: &Setup,
    session: &mut Session<'_>,
    capture: &mut capture::Capture,
    replay: &mut Option<Cursor>,
    request: Request,
) -> Result<Output, Failure> {
    match request {
        Request::Step(passes) => {
            if passes > MAX_PASSES {
                return Err(Failure::Refused(format!("passes {passes} is above the limit of {MAX_PASSES} per call")));
            }
            session.step(passes)?;
            let events: Vec<Value> = session.drain_events().map(|event| view::event(&event)).collect();
            ok(json!({
                "state": view::state(&session.state()),
                "events": events,
            }))
        }
        Request::State => {
            let mut state = view::state(&session.state());
            state["physics"] = view::physics(&session.physics());
            ok(state)
        }
        Request::Drain => ok(Value::Array(session.drain_events().map(|event| view::event(&event)).collect())),
        Request::Commands(build) => {
            let commands = build(&session.state());
            let total = commands.len();
            for (applied, command) in commands.into_iter().enumerate() {
                session.command(command).map_err(|error| {
                    let applied = if applied == 0 {
                        String::new()
                    } else {
                        format!(" ({applied} of {total} commands were applied before it)")
                    };
                    Failure::Refused(format!("{error}{applied}"))
                })?;
            }
            ok(
                json!({ "applied": total, "takes_effect": "at the next world_step", "state": view::state(&session.state()) }),
            )
        }
        Request::ConfigGet => ok(config(setup, Some(session))),
        Request::Capture => {
            let (png, (width, height)) = capture.png(session).map_err(Failure::Refused)?;
            Ok(Output::Image {
                info: json!({ "width": width, "height": height, "updates": session.state().updates }),
                png,
            })
        }
        Request::Static(value) => ok(value),
        Request::ReplayTo(target) => {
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

/// What `config_get` reports: the server's paths, the effective settings, the build and (with a world) its options.
fn config(setup: &Setup, session: Option<&Session<'_>>) -> Value {
    json!({
        "content": setup.content.as_ref().ok().map(|path| path.display().to_string()),
        "content_error": setup.content.as_ref().err(),
        "mods": setup.mods.display().to_string(),
        "settings_file": setup.config_file.as_ref().map(|path| path.display().to_string()),
        "settings": setup.settings,
        "build": serde_json::to_value(&setup.build).unwrap_or(Value::Null),
        "options": session.map(|session| view::state(&session.state())["options"].clone()),
    })
}

/// Offscreen frame rendering, which needs the window feature's renderer.
#[cfg(feature = "window")]
mod capture {
    use openosaka_render::{GpuContext, GpuProfile, Presenter, RenderOptions, TextureSampling};
    use openosaka_runtime::session::Session;

    use super::Setup;

    /// The presenter is declared first so it drops before its context.
    struct Gpu {
        presenter: Presenter,
        context: GpuContext,
        size: (u32, u32),
    }

    pub(super) struct Capture {
        gpu: Option<Gpu>,
        backend: openosaka_config::Backend,
        mipmaps: bool,
        texture_compression: openosaka_config::TextureCompression,
        render_scale_milli: u32,
        brightness_percent: u16,
        ui_brightness_percent: u16,
    }

    impl Capture {
        pub(super) fn new(setup: &Setup) -> Self {
            Self {
                gpu: None,
                backend: setup.backend,
                mipmaps: setup.mipmaps,
                texture_compression: setup.texture_compression,
                render_scale_milli: setup.render_scale_milli,
                brightness_percent: setup.brightness_percent,
                ui_brightness_percent: setup.ui_brightness_percent,
            }
        }

        /// The current state as a PNG at the canvas size; nothing advances.
        pub(super) fn png(&mut self, session: &mut Session<'_>) -> Result<(Vec<u8>, (u32, u32)), String> {
            let size = session.canvas_size();
            let frame = session.frame().map_err(|error| error.to_string())?;
            let gpu = match &mut self.gpu {
                Some(gpu) => gpu,
                slot => {
                    let (context, mut presenter) = GpuContext::headless(
                        size,
                        self.backend,
                        GpuProfile::Interactive,
                        TextureSampling { mipmaps: self.mipmaps, compression: self.texture_compression },
                    )
                    .map_err(|error| format!("creating the offscreen renderer: {error}"))?;
                    presenter
                        .set_render_options(RenderOptions {
                            scale_milli: self.render_scale_milli,
                            brightness_percent: self.brightness_percent,
                            ui_brightness_percent: self.ui_brightness_percent,
                            share_scene: false,
                        })
                        .map_err(|error| format!("sizing the offscreen scene target: {error}"))?;
                    slot.insert(Gpu { presenter, context, size })
                }
            };
            if gpu.size != size {
                gpu.presenter
                    .resize(size.0, size.1)
                    .map_err(|error| format!("resizing the offscreen target: {error}"))?;
                gpu.presenter.set_canvas(size).map_err(|error| format!("changing the offscreen canvas: {error}"))?;
                gpu.size = size;
            }
            let drawn = gpu
                .context
                .draw(&mut gpu.presenter, session.assets(), &frame.scene, None)
                .map_err(|error| format!("drawing the frame: {error}"))?;
            if !drawn.submitted {
                return Err("the renderer drew nothing".into());
            }
            let rgba = gpu
                .context
                .readback_rgba(&mut gpu.presenter)
                .map_err(|error| format!("reading back the frame: {error}"))?;
            let mut png = Vec::new();
            crate::png::encode(&mut png, size, &rgba).map_err(|error| format!("encoding the PNG: {error}"))?;
            Ok((png, size))
        }
    }
}

#[cfg(not(feature = "window"))]
mod capture {
    use openosaka_runtime::session::Session;

    use super::Setup;

    pub(super) struct Capture;

    impl Capture {
        pub(super) fn new(_: &Setup) -> Self {
            Self
        }

        pub(super) fn png(&mut self, _: &mut Session<'_>) -> Result<(Vec<u8>, (u32, u32)), String> {
            Err("frame_capture is unavailable: this build has no `window` feature".into())
        }
    }
}

/// Sender half the server clones per call.
pub(super) type Jobs = Sender<Job>;
