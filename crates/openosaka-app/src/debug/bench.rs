//! `debug bench`: how long the simulation takes per update (and, with `--frame`, how long a frame takes to build).
//!
//! It runs on a thread of its own with [`Session::with`] directly (no world thread, no requests), so nothing but the
//! session is timed. The content opens once; every repeat starts a fresh world of the same seed, applies the options,
//! runs the warm-up, then times each of the `--updates` updates (and frames) one by one. The report has the minimum,
//! median, 99th percentile and maximum over every timed update, the mean of each repeat, the peak resident memory of the
//! process (Linux; `null` elsewhere), the physics summary at the end and the build.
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
use serde_json::{Value, json};

use super::{
    engine::{Setup, WORKER_STACK_BYTES},
    params::ConfigSet,
    view,
    world::{canvas_name, options_args},
};
use crate::cli::BenchArgs;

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
        let at = |fraction: f64| {
            let last = self.all.len().saturating_sub(1);
            self.all.get(((last as f64) * fraction).round() as usize).copied().map_or(0.0, micros)
        };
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
    openosaka_runtime::warn_compiled_out(&settings);
    let setup = Setup::new(&settings, settings_args.config.clone());
    let options = options_args(&args.world.options);
    // Checked before the timing starts: a misspelled option must not cost a measurement.
    serde_json::from_value::<ConfigSet>(options.clone()).map_err(|error| format!("--option: {error}"))?;
    let (seed, updates, repeat, frame) = (args.seed, args.updates, args.repeat, args.frame);
    let canvas = canvas_name(args.world.canvas).canvas();

    let measured = thread::Builder::new()
        .name("openosaka-bench".into())
        .stack_size(WORKER_STACK_BYTES)
        .spawn(move || -> Result<(Samples, Samples, Value), String> {
            let content = setup.content.as_ref().map_err(Clone::clone)?;
            let store = ContentStore::open_with_mods(content, &setup.mods)
                .map_err(|error| format!("content at {}: {error}", content.display()))?;
            let mut config = SessionConfig::new(seed);
            config.visual = setup.visual;
            config.canvas = canvas;
            let (mut steps, mut frames, mut physics) = (Samples::default(), Samples::default(), Value::Null);
            for _ in 0..repeat {
                let (first_step, first_frame) = (steps.all.len(), frames.all.len());
                Session::with(&store, &config, |session| {
                    let commands = serde_json::from_value::<ConfigSet>(options.clone())
                        .map_err(|error| SessionError::new(error.to_string()))?
                        .commands();
                    for command in commands {
                        session.command(command).map_err(|error| SessionError::new(error.to_string()))?;
                    }
                    session.step(warmup)?;
                    for _ in 0..updates {
                        let began = Instant::now();
                        session.step(1)?;
                        steps.record(began.elapsed());
                        if frame {
                            let began = Instant::now();
                            black_box(session.frame()?);
                            frames.record(began.elapsed());
                        }
                    }
                    physics = view::physics(&session.physics());
                    Ok(())
                })
                .map_err(|error| error.to_string())?;
                steps.end_repeat(first_step);
                frames.end_repeat(first_frame);
            }
            Ok((steps, frames, physics))
        })?
        .join()
        .map_err(|_| "the bench thread panicked")??;

    let (mut steps, mut frames, physics) = measured;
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
    println!(
        "seed {}, {} updates after {} of warm-up, {} repeats",
        report["seed"], report["updates"], report["warmup"], report["repeat"]
    );
    line("step", &report["step_us"]);
    if !report["frame_us"].is_null() {
        line("frame", &report["frame_us"]);
    }
    match report["peak_rss_kib"].as_u64() {
        Some(kib) => println!("peak memory: {} MiB", kib / 1024),
        None => println!("peak memory: not available on this system"),
    }
}
