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
//! (see [`overlay`]).
use std::{
    error::Error,
    fs,
    hint::black_box,
    thread,
    time::{Duration, Instant},
};

use openosaka_config::cli::SettingsArgs;
use openosaka_content::ContentStore;
use openosaka_runtime::session::{Session, SessionConfig, SessionError};
use openosaka_scene::scene::{MENU_MODELS, SceneAssets};
use serde_json::{Value, json};

use super::{
    allocation::{self, Allocated},
    engine::{Setup, WORKER_STACK_BYTES},
    params::ConfigSet,
    view,
    world::{canvas_name, options_args},
};
use crate::cli::{BenchArgs, Overlay};

mod overlay;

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

/// What the bench thread measured.
struct Measured {
    steps: Samples,
    frames: Samples,
    /// The allocations of each update and of each frame; `None` when they are not counted.
    step_allocs: Option<Counted>,
    frame_allocs: Option<Counted>,
    physics: Value,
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

/// The peak resident set of this process in KiB (`VmHWM` of `/proc/self/status`); `None` where there is no such file.
fn peak_rss_kib() -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find_map(|line| line.strip_prefix("VmHWM:"))?;
    line.split_whitespace().next()?.parse().ok()
}

/// `debug bench`.
pub(crate) fn run(settings_args: &SettingsArgs, args: BenchArgs) -> Result<(), Box<dyn Error>> {
    let warmup = u32::try_from(args.warmup).map_err(|_| format!("--warmup {} is too large", args.warmup))?;
    let settings = settings_args.load_existing()?;
    let setup = Setup::new(&settings, settings_args.config.clone());
    let options = options_args(&args.world.options);
    // Checked before the timing starts: a misspelled option must not cost a measurement.
    serde_json::from_value::<ConfigSet>(options.clone()).map_err(|error| format!("--option: {error}"))?;
    if args.offer.is_some() && args.overlay != Some(Overlay::Shop) {
        return Err("--offer needs --overlay shop".into());
    }
    let (seed, updates, repeat, overlay, count) =
        (args.seed, args.updates, args.repeat, args.overlay, !args.no_allocations);
    let frame = args.frame || overlay.is_some();
    let offer = args.offer.clone().unwrap_or_else(|| DEFAULT_OFFER.to_owned());
    let canvas = canvas_name(args.world.canvas).canvas();

    let shop_offer = offer.clone();
    let measured = thread::Builder::new()
        .name("openosaka-bench".into())
        .stack_size(WORKER_STACK_BYTES)
        .spawn(move || -> Result<Measured, String> {
            let content = setup.content.as_ref().map_err(Clone::clone)?;
            let store = ContentStore::open_with_mods(content, &setup.mods)
                .map_err(|error| format!("content at {}: {error}", content.display()))?;
            let mut config = SessionConfig::new(seed);
            config.visual = setup.visual;
            config.canvas = canvas;
            let menu_assets = (overlay == Some(Overlay::Menu))
                .then(|| SceneAssets::resolve(&store, MENU_MODELS))
                .transpose()
                .map_err(|error| format!("the menu assets: {error}"))?;
            // Counting starts once the content is open; only the snapshots around each update and frame read it.
            let _counting = count.then(allocation::enable);
            let mut measured = Measured {
                steps: Samples::default(),
                frames: Samples::default(),
                step_allocs: count.then(Counted::default),
                frame_allocs: (count && frame).then(Counted::default),
                physics: Value::Null,
            };
            for _ in 0..repeat {
                let (first_step, first_frame) = (measured.steps.all.len(), measured.frames.all.len());
                Session::with(&store, &config, |session| {
                    let commands = serde_json::from_value::<ConfigSet>(options.clone())
                        .map_err(|error| SessionError::new(error.to_string()))?
                        .commands();
                    for command in commands {
                        session.command(command).map_err(|error| SessionError::new(error.to_string()))?;
                    }
                    session.step(warmup)?;
                    let mut held = overlay
                        .map(|overlay| {
                            overlay::Held::new(overlay, &shop_offer, menu_assets.as_ref(), config.canvas, session)
                        })
                        .transpose()?;
                    for _ in 0..updates {
                        if let Some(held) = held.as_mut() {
                            held.keep_open(session)?;
                        }
                        // The snapshots sit outside the timer and the timings are recorded after the second one, so
                        // the bench's own pushes are in neither measurement.
                        let before = allocation::snapshot();
                        let began = Instant::now();
                        session.step(1)?;
                        let elapsed = began.elapsed();
                        let allocated = allocation::snapshot().since(before);
                        measured.steps.record(elapsed);
                        if let Some(counted) = measured.step_allocs.as_mut() {
                            counted.record(allocated);
                        }
                        // With an overlay a frame is timed only while it is up.
                        if frame && held.as_mut().is_none_or(|held| held.is_open(session)) {
                            let before = allocation::snapshot();
                            let began = Instant::now();
                            match held.as_mut() {
                                Some(held) => held.frame(session)?,
                                None => {
                                    black_box(session.frame()?);
                                }
                            }
                            let elapsed = began.elapsed();
                            let allocated = allocation::snapshot().since(before);
                            measured.frames.record(elapsed);
                            if let Some(counted) = measured.frame_allocs.as_mut() {
                                counted.record(allocated);
                            }
                        }
                    }
                    measured.physics = view::physics(&session.physics());
                    Ok(())
                })
                .map_err(|error| error.to_string())?;
                measured.steps.end_repeat(first_step);
                measured.frames.end_repeat(first_frame);
            }
            Ok(measured)
        })?
        .join()
        .map_err(|_| "the bench thread panicked")??;

    let Measured { mut steps, mut frames, mut step_allocs, mut frame_allocs, physics } = measured;
    let report = json!({
        "build": serde_json::to_value(crate::build_info())?,
        "seed": seed,
        "updates": updates,
        "warmup": warmup,
        "repeat": repeat,
        "canvas": format!("{:?}", args.world.canvas).to_lowercase(),
        "options": args.world.options.iter().map(|(key, value)| json!([key, value])).collect::<Vec<_>>(),
        "step_us": steps.summary(),
        "frame_us": if frame { frames.summary() } else { Value::Null },
        "overlay": args.overlay.map(|overlay| json!({
            "kind": format!("{overlay:?}").to_lowercase(),
            "offer": (overlay == Overlay::Shop).then_some(offer.as_str()),
        })),
        "step_allocs": step_allocs.as_mut().map(Counted::summary),
        "frame_allocs": frame_allocs.as_mut().map(Counted::summary),
        "peak_rss_kib": peak_rss_kib(),
        "physics": physics,
    });
    if args.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print_summary(&report);
    }
    Ok(())
}

/// The few lines `debug bench` prints without `--json`.
fn print_summary(report: &Value) {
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
    line("step", &report["step_us"]);
    allocations("step", &report["step_allocs"]);
    if !report["frame_us"].is_null() {
        line("frame", &report["frame_us"]);
        allocations("frame", &report["frame_allocs"]);
    }
    match report["peak_rss_kib"].as_u64() {
        Some(kib) => println!("peak memory: {} MiB", kib / 1024),
        None => println!("peak memory: not available on this system"),
    }
}
