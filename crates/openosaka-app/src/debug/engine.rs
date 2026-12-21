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
use openosaka_runtime::{
    BuildInfo, DAY_SECONDS,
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
    /// Compare the two lighting experiments on the current frame.
    CaptureLighting,
    /// Like `Capture`, with the OpenOsaka menu open on this page over the frame.
    CaptureMenu(crate::debug_args::MenuPage),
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
                None => Ok(json!({ "started": true, "seed": start.seed, "state": view::state(&session.state()) })),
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
    let mut answer = json!({ "started": true, "seed": seed, "replay": cursor.describe(setup, content) });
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
        Request::Static(value) => ok(value),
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
mod capture {
    use std::time::{Duration, Instant};

    use openosaka_config::Settings;
    use openosaka_menu::host::{ModsRequest, PresetsRequest, Request, SavesRequest};
    use openosaka_menu::{Area, Menu, Page};
    use openosaka_render::{
        GpuContext, GpuProfile, Presenter, RenderOptions, SceneQuality, UiPaint,
        debug::{HYBRID_COLUMNS, LightingComparison},
    };
    use openosaka_rules::Ruleset;
    use openosaka_runtime::saves::Saves;
    use openosaka_runtime::session::Session;
    use openosaka_sim::Tables;

    use crate::debug_args::MenuPage;
    use crate::menu_data;

    use super::Setup;

    /// The presenter is declared first so it drops before its context.
    struct Gpu {
        presenter: Presenter,
        context: GpuContext,
        size: (u32, u32),
        lighting: Option<LightingComparison>,
    }

    pub(super) struct Capture {
        gpu: Option<Gpu>,
        settings: Settings,
    }

    impl Capture {
        pub(super) fn new(setup: &Setup) -> Self {
            Self { gpu: None, settings: setup.resolved.clone() }
        }

        /// The renderer of `size`, built on first use.
        fn gpu(&mut self, size: (u32, u32)) -> Result<&mut Gpu, String> {
            let gpu = match &mut self.gpu {
                Some(gpu) => gpu,
                slot => {
                    let (context, mut presenter) = GpuContext::headless(
                        size,
                        self.settings.graphics.backend,
                        GpuProfile::Interactive,
                        &self.settings.graphics.gpu,
                        SceneQuality::from_settings(&self.settings),
                    )
                    .map_err(|error| format!("creating the offscreen renderer: {error}"))?;
                    for warning in context.warnings() {
                        openosaka_runtime::warning!("tools", "{warning}");
                    }
                    presenter
                        .set_render_options(RenderOptions::from_settings(&self.settings))
                        .map_err(|error| format!("sizing the offscreen scene target: {error}"))?;
                    if let Some(warning) = presenter.take_scale_warning() {
                        openosaka_runtime::warning!("tools", "{warning}");
                    }
                    slot.insert(Gpu { presenter, context, size, lighting: None })
                }
            };
            if gpu.size != size {
                gpu.presenter
                    .resize(size.0, size.1)
                    .map_err(|error| format!("resizing the offscreen target: {error}"))?;
                gpu.presenter.set_canvas(size).map_err(|error| format!("changing the offscreen canvas: {error}"))?;
                if let Some(warning) = gpu.presenter.take_scale_warning() {
                    openosaka_runtime::warning!("tools", "{warning}");
                }
                gpu.size = size;
            }
            Ok(gpu)
        }

        /// The current state as a PNG at the canvas size; nothing advances.
        pub(super) fn png(&mut self, session: &mut Session<'_>) -> Result<(Vec<u8>, (u32, u32)), String> {
            self.draw(session, None)
        }

        pub(super) fn lighting(&mut self, session: &mut Session<'_>) -> Result<(Vec<u8>, serde_json::Value), String> {
            let size = session.canvas_size();
            let frame = session.frame().map_err(|error| error.to_string())?;
            let gpu = self.gpu(size)?;
            let comparison = match gpu.lighting.as_mut() {
                Some(comparison) => comparison,
                None => gpu.lighting.insert(LightingComparison::new(&gpu.context).map_err(|error| error.to_string())?),
            };
            let shot = comparison
                .capture(&mut gpu.context, size, session.assets(), &frame.scene)
                .map_err(|error| error.to_string())?;
            let width = (4 + HYBRID_COLUMNS.len() as u32) * size.0;
            let mut png = Vec::new();
            crate::png::encode(&mut png, (width, size.1), &shot.rgba).map_err(|error| error.to_string())?;
            let errors = shot.errors.map(|error| {
                serde_json::json!({
                    "direct_mae": error.direct_mae, "ambient_mae": error.ambient_mae, "pixels": error.pixels,
                })
            });
            let gpu_ms = shot.gpu_ms.map(|[positions, raster, world, hybrid, bake, reference]| {
                serde_json::json!({
                    "positions": positions, "raster": raster, "world": world, "hybrid": hybrid,
                    "hybrid_bake": bake, "reference": reference,
                })
            });
            let state = session.state();
            Ok((
                png,
                serde_json::json!({
                    "width": width, "height": size.1,
                    "columns": ["legacy", "raster", "world", "hybrid", "hybrid", "dense_world"],
                    "hybrid_columns": HYBRID_COLUMNS,
                    "legacy_wait_ms": { "frame": shot.legacy.frame_ms, "empty_submission": shot.legacy.empty_ms },
                    "pixel_lit_wait_ms": {
                        "frame": shot.pixel_lit.frame_ms, "empty_submission": shot.pixel_lit.empty_ms,
                    },
                    "adapter": gpu.context.device_name(), "backend": format!("{:?}", gpu.context.backend()),
                    "triangles": { "rigid": shot.triangles[0], "deforming": shot.triangles[1] },
                    "light": shot.light,
                    "cpu_ms": {
                        "geometry": shot.geometry_ms, "hierarchy": shot.hierarchy_ms, "spheres": shot.spheres_ms,
                    },
                    "gpu_ms": gpu_ms,
                    "mask_error": { "raster": errors[0], "world": errors[1], "hybrid": errors[2] },
                    "hybrid": {
                        "baked": shot.hybrid_baked, "nodes": shot.hybrid_nodes, "spheres": shot.hybrid_spheres,
                    },
                    "raster_cache_rebuilt": shot.raster_cache_rebuilt,
                    "presentation": "neutral", "receiver_scope": "opaque world geometry",
                    "gpu_timing_scope": "passes only; excludes CPU preparation, uploads and readback",
                    "representation_bytes": {
                        "raster": shot.representation_bytes[0], "world": shot.representation_bytes[1],
                        "hybrid_nodes": shot.representation_bytes[2],
                    },
                    "clock_seconds": state.clock.seconds, "sleeping": state.sleeping,
                }),
            ))
        }

        /// The current state as a PNG with the OpenOsaka menu open on `page` over it. The saves, mods and presets come
        /// from the settings' directories, read only.
        pub(super) fn menu_png(
            &mut self,
            session: &mut Session<'_>,
            page: MenuPage,
        ) -> Result<(Vec<u8>, (u32, u32)), String> {
            let tables = Tables::of(Ruleset::builtin());
            let state = session.state();
            let snapshot = menu_data::debug_snapshot(
                &self.settings,
                &tables,
                state.money,
                state.completion_percent,
                state.clock.seconds,
                state.items.iter().copied(),
            );
            let mut menu = Menu::new();
            menu.open(snapshot);
            let page = match page {
                MenuPage::Settings => Page::Settings,
                MenuPage::Setting(key) => Page::Setting(
                    openosaka_config::keys::keys()
                        .find(|candidate| candidate.name == key)
                        .map(|key| key.name)
                        .ok_or_else(|| format!("no setting `{key}`"))?,
                ),
                MenuPage::Saves => Page::Saves,
                MenuPage::Save(name) => Page::Save(openosaka_config::SaveName::new(&name).map_err(|e| e.to_string())?),
                MenuPage::Mods => Page::Mods,
                MenuPage::Mod(id) => Page::Mod(id),
                MenuPage::Shelf => Page::Shelf,
                MenuPage::ShelfOf(name) => {
                    Page::ShelfOf(openosaka_config::SaveName::new(&name).map_err(|e| e.to_string())?)
                }
                MenuPage::Sheet => Page::Sheet,
                MenuPage::Busy => Page::Busy,
                MenuPage::Peek => Page::Peek,
                MenuPage::Presets => Page::Presets,
                MenuPage::Preset(name) => Page::Preset(name),
                MenuPage::DeleteSaveDialog => {
                    let name = if self.settings.game.save.as_str() == "example" { "example2" } else { "example" };
                    Page::DeleteSaveDialog(openosaka_config::SaveName::new(name).map_err(|e| e.to_string())?)
                }
                MenuPage::NewSaveDialog => Page::NewSaveDialog,
                MenuPage::Toast => Page::Toast,
            };
            menu.goto(page);
            let size = session.canvas_size();
            let area = Area { x: 0.0, y: 0.0, width: size.0 as f32, height: size.1 as f32 };
            let saves_dir = self
                .settings
                .saves_dir(None, openosaka_config::host_env, openosaka_config::IS_WINDOWS)
                .map_err(|error| error.to_string())?;
            let (content, mods) = (self.settings.content_path(), self.settings.mods_dir());
            let presets = self.settings.presets_dir();
            // Long enough for the slide, the badge and every fade to finish, with the replies drawn in between.
            const FRAMES: u32 = 40;
            const FRAME_MS: u64 = 25;
            let start = Instant::now();
            let mut drawn: Option<openosaka_menu::Frame> = None;
            for step in 0..FRAMES {
                let now = start + Duration::from_millis(u64::from(step) * FRAME_MS);
                let mut frame = menu.run_idle(area, now);
                if let Some(mut earlier) = drawn.take() {
                    frame.absorb_textures(&mut earlier);
                }
                drawn = Some(frame);
                let requests: Vec<Request> = menu.take_requests().collect();
                for request in requests {
                    let saves = Saves::at(&saves_dir, &tables);
                    let replies = match request {
                        Request::Saves(SavesRequest::List) => menu_data::saves_replies(&saves),
                        Request::Saves(SavesRequest::Owned(name)) => vec![menu_data::owned_reply(&saves, name)],
                        Request::Mods(ModsRequest::List) => menu_data::mods_replies(&content, &mods),
                        Request::Presets(PresetsRequest::List) => menu_data::presets_replies(&presets),
                        Request::Stickers(keys) => vec![menu_data::stickers_reply(&content, &mods, &keys)],
                        Request::Gpus => vec![menu_data::gpus_reply(self.settings.graphics.backend)],
                        Request::Screens => vec![openosaka_menu::host::Reply::Screens(Vec::new())],
                        Request::SoundDevices => vec![menu_data::sound_devices_reply()],
                        _ => Vec::new(),
                    };
                    for reply in replies {
                        menu.reply(reply);
                    }
                }
            }
            let mut frame = drawn.ok_or("the menu drew nothing")?;
            self.draw(session, Some(&mut frame))
        }

        fn draw(
            &mut self,
            session: &mut Session<'_>,
            menu: Option<&mut openosaka_menu::Frame>,
        ) -> Result<(Vec<u8>, (u32, u32)), String> {
            let size = session.canvas_size();
            let frame = session.frame().map_err(|error| error.to_string())?;
            let gpu = self.gpu(size)?;
            let drawn = match menu {
                Some(menu) => {
                    let mut paint = UiPaint {
                        primitives: &menu.primitives,
                        textures: &mut menu.textures,
                        pixels_per_point: menu.pixels_per_point,
                        reuse_scene: false,
                    };
                    gpu.context.draw_with_ui(&mut gpu.presenter, session.assets(), &frame.scene, None, &mut paint)
                }
                None => gpu.context.draw(&mut gpu.presenter, session.assets(), &frame.scene, None),
            }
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

        pub(super) fn lighting(&mut self, _: &mut Session<'_>) -> Result<(Vec<u8>, serde_json::Value), String> {
            Err("lighting comparison is unavailable: this build has no `window` feature".into())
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
