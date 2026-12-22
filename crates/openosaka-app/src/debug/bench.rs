//! `debug bench`: how long the simulation takes per update (and, with `--frame`, how long a frame takes to build), and
//! how much it allocates while it does.
//!
//! It runs on a thread of its own with [`Session::with`] directly (no world thread, no requests), so nothing but the
//! session is timed. The content opens once; every repeat starts a fresh world of the same seed, applies the options,
//! runs the warm-up, then times each of the `--updates` updates (and frames) one by one. The report has the minimum,
//! median, 99th percentile and maximum over every timed update, the mean of each repeat, the allocations (count and
//! bytes requested, see [`allocation`]) of each timed update and frame as the same four figures and their mean (unless
//! `--no-allocations`), the peak resident memory of the process (Linux; `null` elsewhere), the physics summary at the
//! end and the build. `--overlay` keeps the shop, the ending or the menu open and times only the frames drawn with it up
//! (see [`overlay`]); `--blend` also times what the window's presenter does with each frame (see [`blend`]); `--render`
//! also draws each of them on an offscreen GPU renderer and times and counts that draw (see [`render`]); `--memory`
//! reports the memory each phase of loading adds (see [`memory`]).
use std::{
    error::Error,
    hint::black_box,
    thread,
    time::{Duration, Instant},
};

use openosaka_config::cli::SettingsArgs;
use openosaka_content::ContentStore;
use openosaka_rules::Ruleset;
use openosaka_runtime::session::{Session, SessionConfig, SessionError};
use openosaka_scene::Catalog;
use openosaka_scene::scene::SceneAssets;
use serde_json::{Value, json};

use super::power::{Adapter, Monitor, Report, peak_rss_kib};
use super::{
    allocation::{self, Allocated},
    engine::{Setup, WORKER_STACK_BYTES},
    params::ConfigSet,
    view,
    world::{canvas_name, options_args, tune_values},
};
use crate::debug_args::{BenchArgs, Overlay};

mod blend;
mod compare;
mod memory;
mod overlay;
mod quiet;
mod render;

/// The receiver `--overlay shop` offers unless `--offer` names one: an item whose model has a skinned part, which the
/// shop draws through a bone palette of its own.
const DEFAULT_OFFER: &str = "bodyBlade";

/// Nanoseconds in a microsecond.
const NANOS_PER_MICRO: f64 = 1000.0;

/// The timings of one measured quantity, in nanoseconds per update.
#[derive(Default)]
struct Samples {
    all: Vec<u64>,
    /// The mean of each repeat.
    repeat_means: Vec<f64>,
}

impl Samples {
    fn record(&mut self, elapsed: Duration) {
        self.all.push(u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX));
    }

    /// Closes a repeat that began at `first` samples.
    fn end_repeat(&mut self, first: usize) {
        let repeat = &self.all[first..];
        if !repeat.is_empty() {
            self.repeat_means.push(repeat.iter().map(|&nanos| nanos as f64).sum::<f64>() / repeat.len() as f64);
        }
    }

    /// `{min, median, p99, max, repeat_means}` in microseconds per update.
    fn summary(&mut self) -> Value {
        self.all.sort_unstable();
        let micros = |nanos: u64| nanos as f64 / NANOS_PER_MICRO;
        let at = |fraction: f64| percentile(&self.all, fraction).map_or(0.0, micros);
        json!({
            "count": self.all.len(),
            "min": self.all.first().copied().map_or(0.0, micros),
            "median": at(0.5),
            "p99": at(0.99),
            "max": self.all.last().copied().map_or(0.0, micros),
            "repeat_means": self.repeat_means.iter().map(|nanos| nanos / NANOS_PER_MICRO).collect::<Vec<_>>(),
        })
    }
}

/// The allocations of every timed update (or frame): the calls and the bytes they requested.
#[derive(Default)]
struct Counted {
    counts: Vec<u64>,
    bytes: Vec<u64>,
}

impl Counted {
    fn record(&mut self, allocated: Allocated) {
        self.counts.push(allocated.count);
        self.bytes.push(allocated.bytes);
    }

    /// `{timed, count, bytes}`, `count` and `bytes` each `{min, median, p99, max, mean}` per update.
    fn summary(&mut self) -> Value {
        json!({ "timed": self.counts.len(), "count": distribution(&mut self.counts), "bytes": distribution(&mut self.bytes) })
    }
}

/// The timings and the allocations of one measured quantity.
struct Meter {
    timings: Samples,
    /// `None` when the allocations are not counted.
    allocs: Option<Counted>,
}

impl Meter {
    fn new(count: bool) -> Self {
        Self { timings: Samples::default(), allocs: count.then(Counted::default) }
    }

    /// Runs `work` and records its time and allocations. The snapshots sit outside the timer and the figures are
    /// recorded after the second one, so the bench's own pushes are in neither measurement.
    fn measure<R>(&mut self, work: impl FnOnce() -> R) -> R {
        let before = allocation::snapshot();
        let began = Instant::now();
        let result = work();
        let elapsed = began.elapsed();
        let allocated = allocation::snapshot().since(before);
        self.timings.record(elapsed);
        if let Some(counted) = self.allocs.as_mut() {
            counted.record(allocated);
        }
        result
    }
}

/// What the bench thread measured.
struct Measured {
    step: Meter,
    frame: Meter,
    blend: Meter,
    render: Meter,
    /// Time spent after submit waiting for the frame and its readback. Kept out of CPU render time and allocations.
    render_wait: Samples,
    /// The first draw and wait of each newly created renderer, including its resource initialization.
    render_first: Samples,
    /// The GPU time of each part of a frame (`--gpu-passes`): shadow maps, scene, presentation, interface, total.
    gpu_passes: [Samples; 5],
    physics: Value,
    /// The adapter of the offscreen renderer (`--render`).
    adapter: Option<Adapter>,
    /// The memory readings of the first repeat (`--memory`).
    memory: Option<memory::Phases>,
    /// What the scene holds ([`memory::scene`]), `Null` without `--memory`.
    scene: Value,
}

/// The value at `fraction` (0 to 1) of the ascending `sorted`; `None` when it is empty.
fn percentile(sorted: &[u64], fraction: f64) -> Option<u64> {
    let last = sorted.len().saturating_sub(1);
    sorted.get(((last as f64) * fraction).round() as usize).copied()
}

/// `{min, median, p99, max, mean}` of `values` (sorted in place).
fn distribution(values: &mut [u64]) -> Value {
    values.sort_unstable();
    let mean = values.iter().map(|&value| value as f64).sum::<f64>() / values.len().max(1) as f64;
    json!({
        "min": values.first().copied().unwrap_or(0),
        "median": percentile(values, 0.5).unwrap_or(0),
        "p99": percentile(values, 0.99).unwrap_or(0),
        "max": values.last().copied().unwrap_or(0),
        "mean": mean,
    })
}

/// `debug bench`.
pub(crate) fn run(settings_args: &SettingsArgs, args: BenchArgs) -> Result<(), Box<dyn Error>> {
    let warmup = u32::try_from(args.warmup).map_err(|_| format!("--warmup {} is too large", args.warmup))?;
    if let Some(paths) = &args.compare {
        let builds = compare::builds(paths)?;
        return compare::run(settings_args, &args, &compare::Plan { builds, rounds: args.rounds });
    }
    quiet::warn_if_busy();
    let settings = settings_args.load_existing(Some(openosaka_config::Mode::Window))?;
    let setup = Setup::new(&settings, settings_args.config.clone());
    let options = options_args(&args.world.options);
    // Checked before the timing starts: a misspelled option must not cost a measurement.
    let commands =
        serde_json::from_value::<ConfigSet>(options).map_err(|error| format!("--option: {error}"))?.commands();
    if args.offer.is_some() && args.overlay != Some(Overlay::Shop) {
        return Err("--offer needs --overlay shop".into());
    }
    let (seed, updates, repeat, overlay, count, memory) =
        (args.seed, args.updates, args.repeat, args.overlay, !args.no_allocations && !args.power, args.memory);
    let render = render::available(args.render);
    let blend = args.blend || render;
    let frame = args.frame || overlay.is_some() || blend;
    let offer = args.offer.clone().unwrap_or_else(|| DEFAULT_OFFER.to_owned());
    let canvas = canvas_name(args.world.canvas).canvas();

    render::tune(&tune_values(&args.tune.tune)?)?;
    let monitor = args.power.then(Monitor::this_process).transpose()?;
    let shop_offer = offer.clone();
    let release_cycles = args.release_cycles;
    let gpu_passes = args.gpu_passes;
    let measured = thread::Builder::new()
        .name("openosaka-bench".into())
        .stack_size(WORKER_STACK_BYTES)
        .spawn(move || -> Result<Measured, String> {
            // The heap is a net figure since counting began, so `--memory` counts from before the content opens.
            let memory_guard = memory.then(allocation::enable);
            let mut phases = memory.then(memory::Phases::new);
            let content = setup.content.as_ref().map_err(Clone::clone)?;
            let store = ContentStore::open_with_mods(content, &setup.mods)
                .map_err(|error| format!("content at {}: {error}", content.display()))?;
            if let Some(phases) = phases.as_mut() {
                phases.mark("content index opened", None);
            }
            let mut config = SessionConfig::new(seed);
            config.visual = setup.visual;
            config.hidden_content = setup.resolved.game.hidden_content;
            config.mod_options.clone_from(&setup.resolved.mod_options);
            config.canvas = canvas;
            // The menu is the window's panel, not the session's: it is laid out from the catalog of the built-in rules,
            // which is what a session plays today.
            let catalog = Catalog::of(Ruleset::builtin());
            let menu_assets = (overlay == Some(Overlay::OriginalMenu))
                .then(|| SceneAssets::resolve(&store, &catalog, catalog.menu_models()))
                .transpose()
                .map_err(|error| format!("the menu assets: {error}"))?;
            // Counting starts once the content is open; only the snapshots around each update and frame read it.
            let _counting_guard = memory_guard.or_else(|| count.then(allocation::enable));
            let mut measured = Measured {
                step: Meter::new(count),
                frame: Meter::new(count),
                blend: Meter::new(count),
                render: Meter::new(count),
                render_wait: Samples::default(),
                render_first: Samples::default(),
                gpu_passes: Default::default(),
                physics: Value::Null,
                adapter: None,
                memory: phases,
                scene: Value::Null,
            };
            let mut warned_no_timestamps = false;
            for repeat_index in 0..repeat {
                let first_repeat = repeat_index == 0;
                let first = (measured.step.timings.all.len(), measured.frame.timings.all.len());
                let first_blend = measured.blend.timings.all.len();
                let first_render = measured.render.timings.all.len();
                let first_wait = measured.render_wait.all.len();
                let first_start = measured.render_first.all.len();
                Session::with(&store, &config, |session| {
                    if first_repeat && let Some(phases) = measured.memory.as_mut() {
                        phases.mark("world built", None);
                        measured.scene = memory::scene(session.assets());
                    }
                    for command in commands.iter().cloned() {
                        session.command(command).map_err(|error| SessionError::new(error.to_string()))?;
                    }
                    if first_repeat && let Some(phases) = measured.memory.as_mut() {
                        phases.restart();
                    }
                    session.step(warmup)?;
                    if first_repeat && let Some(phases) = measured.memory.as_mut() {
                        phases.mark("warmed up", None);
                    }
                    // The bench reads the event log the way a debugger does: after each step, so that it never grows.
                    drop(session.drain_events());
                    let mut held = overlay
                        .map(|overlay| {
                            overlay::Held::new(
                                overlay,
                                &shop_offer,
                                &setup.resolved,
                                &catalog,
                                menu_assets.as_ref(),
                                config.canvas,
                                session,
                            )
                        })
                        .transpose()?;
                    let mut presenter = blend.then(|| blend::Blend::new(session.assets()));
                    let size = session.canvas_size();
                    let make_renderer = || render::Renderer::new(size, &setup, gpu_passes);
                    let mut renderer = match measured.memory.as_mut().filter(|_| render && first_repeat) {
                        Some(phases) => Some(memory::load_renderer(phases, session, &make_renderer, release_cycles)?),
                        None => render.then(&make_renderer).transpose()?,
                    };
                    if let Some(renderer) = renderer.as_ref() {
                        measured.adapter = Some(renderer.adapter());
                    }
                    let mut menu_drawn = false;
                    for _ in 0..updates {
                        if let Some(held) = held.as_mut() {
                            held.keep_open(session)?;
                        }
                        measured.step.measure(|| session.step(1))?;
                        drop(session.drain_events());
                        // With an overlay a frame is timed only while it is up.
                        if frame && held.as_mut().is_none_or(|held| held.is_open(session)) {
                            let shown = measured.frame.measure(|| match held.as_mut() {
                                Some(held) => held.frame(session),
                                None => session.frame(),
                            })?;
                            let drawn = match presenter.as_mut() {
                                Some(presenter) => measured.blend.measure(|| presenter.present(&shown)),
                                None => &shown.scene,
                            };
                            if let Some(renderer) = renderer.as_mut() {
                                let (overlay, mut interface) = match held.as_mut() {
                                    Some(held) => held.over()?,
                                    None => (None, None),
                                };
                                if !renderer.is_warm() {
                                    let began = Instant::now();
                                    renderer.draw(session.assets(), drawn, overlay, None)?;
                                    renderer.settle()?;
                                    measured.render_first.record(began.elapsed());
                                }
                                // The first frame of the menu builds its context, atlas and pipeline: timed apart.
                                if !menu_drawn && let Some(frame) = interface.as_deref_mut() {
                                    menu_drawn = true;
                                    let record = first_repeat && measured.memory.is_some();
                                    if record && let Some(phases) = measured.memory.as_mut() {
                                        phases.restart();
                                    }
                                    renderer.draw(session.assets(), drawn, overlay, Some(frame))?;
                                    renderer.settle()?;
                                    if record && let Some(phases) = measured.memory.as_mut() {
                                        phases.mark("menu first frame", renderer.gpu_bytes());
                                    }
                                }
                                measured
                                    .render
                                    .measure(|| renderer.draw(session.assets(), drawn, overlay, interface))?;
                                let began = Instant::now();
                                renderer.settle()?;
                                measured.render_wait.record(began.elapsed());
                                match renderer.pass_times() {
                                    Some(times) => {
                                        for (samples, micros) in measured.gpu_passes.iter_mut().zip(times.micros()) {
                                            samples.record(Duration::from_secs_f64(micros / 1_000_000.0));
                                        }
                                    }
                                    None if gpu_passes && !warned_no_timestamps => {
                                        warned_no_timestamps = true;
                                        openosaka_runtime::warning!(
                                            "tools",
                                            "--gpu-passes: this adapter has no timestamp queries, so the passes are not timed"
                                        );
                                    }
                                    None => {}
                                }
                            }
                            black_box(drawn);
                        }
                    }
                    if first_repeat
                        && let (Some(phases), Some(renderer), Some(held)) =
                            (measured.memory.as_mut(), renderer.as_mut(), held.as_mut())
                        && held.is_interface()
                    {
                        phases.mark("menu open", renderer.gpu_bytes());
                        // What the window does each time the menu closes and opens again: the egui state and the GPU
                        // side of the menu go, then come back with the first frame.
                        for _ in 0..release_cycles.max(1) {
                            held.release_interface();
                            renderer.release_ui();
                            phases.menu_released(renderer.gpu_bytes());
                            held.reopen_interface(&setup.resolved, session)?;
                            let shown = held.frame(session)?;
                            let (overlay, interface) = held.over()?;
                            renderer.draw(session.assets(), &shown.scene, overlay, interface)?;
                            renderer.settle()?;
                            phases.menu_reopened(renderer.gpu_bytes());
                        }
                    }
                    measured.physics = view::physics(&session.physics());
                    Ok(())
                })
                .map_err(|error| error.to_string())?;
                measured.step.timings.end_repeat(first.0);
                measured.frame.timings.end_repeat(first.1);
                measured.blend.timings.end_repeat(first_blend);
                measured.render.timings.end_repeat(first_render);
                measured.render_wait.end_repeat(first_wait);
                measured.render_first.end_repeat(first_start);
            }
            Ok(measured)
        })?
        .join()
        .map_err(|_| "the bench thread panicked")??;
    let Measured {
        mut step,
        frame: mut frame_meter,
        blend: mut blend_meter,
        render: mut render_meter,
        mut render_wait,
        mut render_first,
        gpu_passes: mut gpu_pass_samples,
        physics,
        adapter,
        memory: phases,
        scene,
    } = measured;
    let memory_lines: Vec<String> = phases
        .as_ref()
        .map(|phases| phases.lines().into_iter().chain(memory::scene_lines(&scene)).collect())
        .unwrap_or_default();
    // Without `--render` no GPU is used: the adapter is unknown and the report says what a missing GPU figure can mean.
    let power = monitor.map(Monitor::stop).map(|report| report.with_adapter(adapter));
    let report = json!({
        "build": serde_json::to_value(crate::build_info())?,
        "seed": seed,
        "updates": updates,
        "warmup": warmup,
        "repeat": repeat,
        "canvas": format!("{:?}", args.world.canvas).to_lowercase(),
        "options": args.world.options.iter().map(|(key, value)| json!([key, value])).collect::<Vec<_>>(),
        "tune": args.tune.tune.iter().map(|(key, value)| json!([key, value])).collect::<Vec<_>>(),
        "step_us": step.timings.summary(),
        "frame_us": if frame { frame_meter.timings.summary() } else { Value::Null },
        "blend_us": if blend { blend_meter.timings.summary() } else { Value::Null },
        "render_us": if render { render_meter.timings.summary() } else { Value::Null },
        "render_wait_us": if render { render_wait.summary() } else { Value::Null },
        "render_first_us": if render && !render_first.all.is_empty() { render_first.summary() } else { Value::Null },
        "gpu_pass_us": if gpu_pass_samples[4].all.is_empty() {
            Value::Null
        } else {
            let [shadow_maps, scene, present, interface, total] = &mut gpu_pass_samples;
            json!({
                "shadow_maps": shadow_maps.summary(), "scene": scene.summary(), "present": present.summary(),
                "interface": interface.summary(), "total": total.summary(),
            })
        },
        "overlay": args.overlay.map(|overlay| json!({
            "kind": format!("{overlay:?}").to_lowercase(),
            "offer": (overlay == Overlay::Shop).then_some(offer.as_str()),
        })),
        "step_allocs": step.allocs.as_mut().map(Counted::summary),
        "frame_allocs": frame_meter.allocs.as_mut().filter(|_| frame).map(Counted::summary),
        "blend_allocs": blend_meter.allocs.as_mut().filter(|_| blend).map(Counted::summary),
        "render_allocs": render_meter.allocs.as_mut().filter(|_| render).map(Counted::summary),
        "peak_rss_kib": peak_rss_kib(),
        "power": power.as_ref().map(Report::value),
        "memory": phases.as_ref().map(memory::Phases::value),
        "scene_memory": phases.as_ref().map(|_| scene),
        "gpu_textures": phases.as_ref().map(memory::Phases::textures_value),
        "release_cycles": phases.as_ref().map(memory::Phases::cycles_value),
        "menu_release_cycles": phases.as_ref().map(memory::Phases::menu_cycles_value),
        "physics": physics,
    });
    if args.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print_summary(&report, power.as_ref(), &memory_lines);
    }
    Ok(())
}

/// The few lines `debug bench` prints without `--json`.
fn print_summary(report: &Value, power: Option<&Report>, memory: &[String]) {
    let line = |label: &str, timings: &Value| {
        println!(
            "{label}: min {:.1} us, median {:.1} us, p99 {:.1} us, max {:.1} us per update ({} timed)",
            timings["min"].as_f64().unwrap_or(0.0),
            timings["median"].as_f64().unwrap_or(0.0),
            timings["p99"].as_f64().unwrap_or(0.0),
            timings["max"].as_f64().unwrap_or(0.0),
            timings["count"],
        );
    };
    let allocations = |label: &str, allocs: &Value| {
        if allocs.is_null() {
            return;
        }
        let (count, bytes) = (&allocs["count"], &allocs["bytes"]);
        println!(
            "{label} allocations: median {} ({} B), p99 {} ({} B), max {} ({} B), mean {:.2} ({:.0} B) per update",
            count["median"],
            bytes["median"],
            count["p99"],
            bytes["p99"],
            count["max"],
            bytes["max"],
            count["mean"].as_f64().unwrap_or(0.0),
            bytes["mean"].as_f64().unwrap_or(0.0),
        );
    };
    println!(
        "seed {}, {} updates after {} of warm-up, {} repeats",
        report["seed"], report["updates"], report["warmup"], report["repeat"]
    );
    if !report["overlay"].is_null() {
        let overlay = &report["overlay"];
        match overlay["offer"].as_str() {
            Some(offer) => {
                println!("overlay: {} ({offer}) kept open; frames timed only while it is up", overlay["kind"])
            }
            None => println!("overlay: {} kept open; frames timed only while it is up", overlay["kind"]),
        }
    }
    line("step", &report["step_us"]);
    allocations("step", &report["step_allocs"]);
    if !report["frame_us"].is_null() {
        line("frame", &report["frame_us"]);
        allocations("frame", &report["frame_allocs"]);
    }
    if !report["blend_us"].is_null() {
        line("blend", &report["blend_us"]);
        allocations("blend", &report["blend_allocs"]);
    }
    if !report["render_us"].is_null() {
        line("render", &report["render_us"]);
        allocations("render", &report["render_allocs"]);
        line("render wait and readback", &report["render_wait_us"]);
        if !report["render_first_us"].is_null() {
            line("first render and readback", &report["render_first_us"]);
        }
        if !report["gpu_pass_us"].is_null() {
            for (label, key) in [
                ("gpu shadow maps", "shadow_maps"),
                ("gpu scene pass", "scene"),
                ("gpu presentation", "present"),
                ("gpu interface", "interface"),
                ("gpu total", "total"),
            ] {
                line(label, &report["gpu_pass_us"][key]);
            }
        }
    }
    match report["peak_rss_kib"].as_u64() {
        Some(kib) => println!("peak memory: {} MiB", kib / 1024),
        None => println!("peak memory: not available on this system"),
    }
    if !memory.is_empty() {
        println!("memory by phase of loading (heap: net bytes the run added; RSS: resident set, by what backs it):");
        for line in memory {
            println!("  {line}");
        }
    }
    if let Some(power) = power {
        println!("power over the whole run, from before the content opens to the end:");
        for line in power.lines() {
            println!("  {line}");
        }
    }
}
