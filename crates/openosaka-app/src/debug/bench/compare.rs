//! `debug bench --compare A B`: two builds of the binary measured by turns.
//!
//! Each round runs `A debug bench ... --json` and `B debug bench ... --json` as child processes, one repeat each, and
//! the builds swap places every round, so a drift of the machine (clocks, temperature, other work) lands on both. The
//! report gives each metric's median over the rounds and the lowest and highest round, and says whether the two builds'
//! ranges are apart: a difference inside the ranges is noise.
use std::{
    error::Error,
    ffi::OsString,
    path::{Path, PathBuf},
    process::Command,
};

use openosaka_config::cli::SettingsArgs;
use serde_json::{Value, json};

use super::quiet;
use crate::debug_args::BenchArgs;

/// The timed quantities of a bench report whose `median` is compared, by their key in the child's JSON.
const METRICS: [&str; 6] = ["step_us", "frame_us", "blend_us", "render_us", "render_wait_us", "render_first_us"];

/// The parts of `gpu_pass_us` (`--gpu-passes`), as keys of the child's JSON.
const GPU_PASSES: [&str; 5] = ["shadow_maps", "scene", "present", "interface", "total"];

/// `--compare`'s two builds and how many rounds.
pub(super) struct Plan<'a> {
    pub builds: [&'a Path; 2],
    pub rounds: u32,
}

/// The order the two builds run in each round: `0` is the first build. The order flips every round.
fn schedule(rounds: u32) -> Vec<[usize; 2]> {
    (0..rounds).map(|round| if round % 2 == 0 { [0, 1] } else { [1, 0] }).collect()
}

/// The command line of one child run: the settings of this run, then `debug bench` for one repeat with the options that
/// shape what is measured. What `--compare` itself replaces (`--repeat`, `--json`) is not forwarded.
fn child_args(settings: &SettingsArgs, args: &BenchArgs) -> Vec<OsString> {
    let mut out: Vec<OsString> = Vec::new();
    let mut flag = |name: &str, value: Option<String>| {
        out.push(name.into());
        out.extend(value.map(OsString::from));
    };
    if let Some(config) = &settings.config {
        flag("--config", Some(config.display().to_string()));
    }
    if let Some(content) = &settings.content {
        flag("--content", Some(content.display().to_string()));
    }
    if let Some(preset) = &settings.preset {
        flag("--preset", Some(preset.clone()));
    }
    for (key, value) in &settings.set {
        flag("--set", Some(format!("{key}={value}")));
    }
    flag("debug", None);
    flag("bench", None);
    flag("--seed", Some(args.seed.to_string()));
    flag("--updates", Some(args.updates.to_string()));
    flag("--warmup", Some(args.warmup.to_string()));
    flag("--repeat", Some("1".to_owned()));
    flag("--json", None);
    for (enabled, name) in [
        (args.frame, "--frame"),
        (args.blend, "--blend"),
        (args.render, "--render"),
        (args.gpu_passes, "--gpu-passes"),
        (args.no_allocations, "--no-allocations"),
    ] {
        if enabled {
            flag(name, None);
        }
    }
    flag("--canvas", Some(format!("{:?}", args.world.canvas).to_lowercase()));
    for (key, value) in &args.world.options {
        flag("--option", Some(format!("{key}={value}")));
    }
    for (name, value) in &args.tune.tune {
        flag("--tune", Some(format!("{name}={value}")));
    }
    out
}

/// The median of every timed quantity a child reported, by name.
fn medians(report: &Value) -> Vec<(String, f64)> {
    let mut found = Vec::new();
    for key in METRICS {
        if let Some(median) = report[key]["median"].as_f64() {
            found.push((key.trim_end_matches("_us").to_owned(), median));
        }
    }
    for part in GPU_PASSES {
        if let Some(median) = report["gpu_pass_us"][part]["median"].as_f64() {
            found.push((format!("gpu_{part}"), median));
        }
    }
    found
}

/// A build's rounds of one metric.
#[derive(Debug, PartialEq)]
struct Spread {
    median: f64,
    low: f64,
    high: f64,
}

fn spread(rounds: &[f64]) -> Option<Spread> {
    let mut sorted = rounds.to_vec();
    sorted.sort_by(f64::total_cmp);
    let (&low, &high) = (sorted.first()?, sorted.last()?);
    let middle = sorted.len() / 2;
    let median = if sorted.len() % 2 == 1 { sorted[middle] } else { (sorted[middle - 1] + sorted[middle]) / 2.0 };
    Some(Spread { median, low, high })
}

/// The comparison of every metric both builds reported in every round.
fn summarize(rounds: &[[Vec<(String, f64)>; 2]]) -> Vec<Value> {
    let mut names: Vec<&str> = Vec::new();
    for [a, b] in rounds {
        for (name, _) in a.iter().chain(b) {
            if !names.contains(&name.as_str()) {
                names.push(name);
            }
        }
    }
    let series = |build: usize, name: &str| -> Option<Vec<f64>> {
        rounds
            .iter()
            .map(|round| round[build].iter().find(|(known, _)| known == name).map(|(_, median)| *median))
            .collect()
    };
    names
        .into_iter()
        .filter_map(|name| {
            let (a, b) = (spread(&series(0, name)?)?, spread(&series(1, name)?)?);
            let delta = if a.median == 0.0 { Value::Null } else { json!(100.0 * (b.median - a.median) / a.median) };
            // Apart when the ranges of the rounds do not overlap: then the order of the builds cannot be noise.
            let apart = b.low > a.high || b.high < a.low;
            Some(json!({
                "metric": name,
                "a": { "median_us": a.median, "low_us": a.low, "high_us": a.high },
                "b": { "median_us": b.median, "low_us": b.low, "high_us": b.high },
                "delta_percent": delta,
                "apart": apart,
            }))
        })
        .collect()
}

/// Runs one child and reads its JSON report.
fn measure(binary: &Path, arguments: &[OsString]) -> Result<Value, String> {
    let output =
        Command::new(binary).args(arguments).output().map_err(|error| format!("{}: {error}", binary.display()))?;
    if !output.status.success() {
        return Err(format!(
            "{} failed ({}): {}",
            binary.display(),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("{} did not print a JSON report: {error}", binary.display()))
}

/// `debug bench --compare`.
pub(super) fn run(settings: &SettingsArgs, args: &BenchArgs, plan: &Plan<'_>) -> Result<(), Box<dyn Error>> {
    let arguments = child_args(settings, args);
    let mut rounds: Vec<[Vec<(String, f64)>; 2]> = Vec::new();
    for order in schedule(plan.rounds) {
        quiet::warn_if_busy();
        let mut round: [Vec<(String, f64)>; 2] = [Vec::new(), Vec::new()];
        for build in order {
            round[build] = medians(&measure(plan.builds[build], &arguments)?);
        }
        rounds.push(round);
    }
    let metrics = summarize(&rounds);
    if metrics.is_empty() {
        return Err("the builds reported no timings in common".into());
    }
    if args.json {
        let report = json!({
            "builds": plan.builds.map(|build| build.display().to_string()),
            "rounds": plan.rounds,
            "order": "the builds swap places every round",
            "metrics": metrics,
        });
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }
    println!(
        "A: {}\nB: {}\n{} rounds, the builds swapping places each round (microseconds, median of the rounds)",
        plan.builds[0].display(),
        plan.builds[1].display(),
        plan.rounds
    );
    println!("{:<18} {:>10} {:>10} {:>9}  range A, range B", "metric", "A", "B", "B vs A");
    for metric in &metrics {
        let value = |build: &str, key: &str| metric[build][key].as_f64().unwrap_or(0.0);
        let delta = metric["delta_percent"].as_f64().map_or_else(|| "n/a".to_owned(), |delta| format!("{delta:+.1}%"));
        println!(
            "{:<18} {:>10.1} {:>10.1} {:>9}  {:.1} to {:.1}, {:.1} to {:.1}{}",
            metric["metric"].as_str().unwrap_or_default(),
            value("a", "median_us"),
            value("b", "median_us"),
            delta,
            value("a", "low_us"),
            value("a", "high_us"),
            value("b", "low_us"),
            value("b", "high_us"),
            if metric["apart"] == true { "  (apart)" } else { "  (within noise)" },
        );
    }
    Ok(())
}

/// The two builds of `--compare` as paths.
pub(super) fn builds(paths: &[PathBuf]) -> Result<[&Path; 2], String> {
    match paths {
        [a, b] => Ok([a, b]),
        _ => Err("--compare takes two binaries".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(render: f64, wait: f64) -> Value {
        json!({ "render_us": { "median": render }, "render_wait_us": { "median": wait }, "frame_us": null })
    }

    #[test]
    fn the_builds_swap_places_every_round() {
        assert_eq!(schedule(4), [[0, 1], [1, 0], [0, 1], [1, 0]]);
        assert_eq!(schedule(1), [[0, 1]]);
    }

    #[test]
    fn only_timed_quantities_are_taken_from_a_report() {
        let mut full = report(150.0, 780.0);
        full["gpu_pass_us"] = json!({ "scene": { "median": 90.0 }, "total": { "median": 120.0 } });
        let found = medians(&full);
        let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["render", "render_wait", "gpu_scene", "gpu_total"]);
    }

    #[test]
    fn a_difference_is_apart_only_when_the_rounds_of_the_builds_do_not_overlap() {
        let round = |a: f64, b: f64| [vec![("render".to_owned(), a)], vec![("render".to_owned(), b)]];
        // B is slower by about 90% and every round of B is above every round of A.
        let apart = summarize(&[round(10.0, 20.0), round(12.0, 21.0), round(11.0, 22.0)]);
        assert_eq!(apart[0]["a"]["median_us"], 11.0);
        assert_eq!(apart[0]["b"]["median_us"], 21.0);
        assert!((apart[0]["delta_percent"].as_f64().unwrap() - 90.909).abs() < 0.01);
        assert_eq!(apart[0]["apart"], true);
        // The ranges overlap: the same medians' ordering says nothing.
        let noisy = summarize(&[round(10.0, 11.0), round(14.0, 13.0), round(12.0, 12.5)]);
        assert_eq!(noisy[0]["apart"], false);
    }

    #[test]
    fn a_metric_one_build_did_not_report_is_left_out() {
        let rounds = [[vec![("render".to_owned(), 1.0), ("frame".to_owned(), 5.0)], vec![("render".to_owned(), 2.0)]]];
        let names: Vec<_> = summarize(&rounds).iter().map(|metric| metric["metric"].clone()).collect();
        assert_eq!(names, [json!("render")]);
    }

    #[test]
    fn an_even_number_of_rounds_has_the_middle_of_its_two_middle_values_as_its_median() {
        assert_eq!(spread(&[4.0, 1.0, 3.0, 2.0]), Some(Spread { median: 2.5, low: 1.0, high: 4.0 }));
        assert_eq!(spread(&[]), None);
    }
}
