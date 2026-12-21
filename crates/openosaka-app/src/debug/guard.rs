//! `debug guard`: the workspace's standard equivalence guard of the original layer as one command.
//!
//! The guard plays the `original` preset (no hidden content, the original's tables and arithmetic) and writes, for each
//! of [`SEEDS`], a trace of [`TRACE_UPDATES`] updates with the physics summary and the events, and the frames at
//! [`CAPTURE_AT`]. `--record` writes them as a baseline from the build to protect; without it the same files are written
//! to a fresh folder and compared with the baseline byte for byte, tolerance 0. A baseline is never overwritten, and a
//! missing or empty one blocks the check instead of passing it.
use std::{error::Error, fs, io, path::Path};

use openosaka_config::cli::SettingsArgs;

use super::{capture, compare, trace, world};
use crate::debug_args::{CaptureArgs, CompareArgs, GuardArgs, TraceArgs, TraceWith, TuneArgs, WorldOptions};

/// The seeds of the standard guard. Source: the guard in the game-logic skill, which compares all three, not the first.
const SEEDS: [u32; 3] = [1, 7, 42];

/// How many updates each trace covers. Source: the guard in the game-logic skill.
const TRACE_UPDATES: u64 = 20_000;

/// The updates each seed is captured at. Source: the guard in the game-logic skill.
const CAPTURE_AT: [u64; 3] = [600, 6_000, 18_000];

/// The preset the guard plays: the layer that is frozen.
const PRESET: &str = "original";

/// `debug guard`.
pub(crate) fn run(settings_args: &SettingsArgs, args: GuardArgs) -> Result<(), Box<dyn Error>> {
    let settings_args = SettingsArgs { preset: Some(PRESET.to_owned()), ..settings_args.clone() };
    if args.record {
        require_new(&args.baseline)?;
        play(&settings_args, &args.baseline)?;
        println!("baseline recorded in {}", args.baseline.display());
        return Ok(());
    }
    require_baseline(&args.baseline)?;
    let after = world::fresh_out_dir("guard")?;
    play(&settings_args, &after)?;
    let differences = after.join("differences");
    let result = compare::run(CompareArgs {
        a: args.baseline.clone(),
        b: after.clone(),
        tolerance: 0,
        out: Some(differences.clone()),
        crop: None,
        strip: false,
        zoom: 1,
        json: false,
    });
    match result {
        Ok(()) => {
            println!("the original layer matches the baseline in {}", args.baseline.display());
            Ok(())
        }
        Err(_) => Err(format!(
            "the original layer differs from the baseline in {}; the new files are in {} and the difference images in {}",
            args.baseline.display(),
            after.display(),
            differences.display()
        )
        .into()),
    }
}

/// Writes the traces and the captures of every seed under `out`.
fn play(settings_args: &SettingsArgs, out: &Path) -> Result<(), Box<dyn Error>> {
    for seed in SEEDS {
        trace::run(
            settings_args,
            TraceArgs {
                seed,
                updates: TRACE_UPDATES,
                from: 0,
                every: 1,
                with: vec![TraceWith::Physics, TraceWith::Events],
                out: Some(out.join(format!("trace-{seed}.jsonl"))),
                scenario: None,
                world: WorldOptions::default(),
            },
        )?;
        capture::run(
            settings_args,
            CaptureArgs {
                seed,
                at: CAPTURE_AT.to_vec(),
                variant: Vec::new(),
                crop: None,
                menu: None,
                lighting: false,
                sheet: false,
                out: out.join(format!("capture-{seed}")),
                scenario: None,
                world: WorldOptions::default(),
                tune: TuneArgs::default(),
            },
        )?;
    }
    Ok(())
}

/// Whether `folder` holds anything; a folder that does not exist holds nothing.
fn has_entries(folder: &Path) -> io::Result<Option<bool>> {
    match fs::read_dir(folder) {
        Ok(mut entries) => Ok(Some(entries.next().is_some())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// A baseline is immutable: recording refuses a folder that already holds anything.
fn require_new(baseline: &Path) -> Result<(), String> {
    match has_entries(baseline).map_err(|error| format!("{}: {error}", baseline.display()))? {
        Some(true) => Err(format!(
            "{} already holds files; a baseline is never overwritten, so record into a new folder",
            baseline.display()
        )),
        Some(false) | None => Ok(()),
    }
}

/// Checking needs a baseline: a missing or empty folder is reported as blocked, not as a pass.
fn require_baseline(baseline: &Path) -> Result<(), String> {
    let blocked = |why: String| {
        format!(
            "the guard is blocked: {why}; record one with `openosaka debug guard --record --baseline {}` from the build to protect",
            baseline.display()
        )
    };
    match has_entries(baseline).map_err(|error| format!("{}: {error}", baseline.display()))? {
        Some(true) => Ok(()),
        Some(false) => Err(blocked(format!("{} is empty", baseline.display()))),
        None => Err(blocked(format!("there is no baseline at {}", baseline.display()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_baseline_is_never_overwritten() {
        let scratch = openosaka_testkit::Scratch::new("guard-baseline");
        let folder = scratch.join("baseline");
        assert!(require_new(&folder).is_ok(), "a folder that does not exist yet can be recorded");
        fs::create_dir(&folder).unwrap();
        assert!(require_new(&folder).is_ok(), "an empty folder can be recorded");
        fs::write(folder.join("trace-1.jsonl"), b"{}").unwrap();
        let error = require_new(&folder).unwrap_err();
        assert!(error.contains("never overwritten"), "{error}");
    }

    #[test]
    fn a_check_without_a_baseline_is_blocked_not_passed() {
        let scratch = openosaka_testkit::Scratch::new("guard-blocked");
        let folder = scratch.join("baseline");
        let missing = require_baseline(&folder).unwrap_err();
        assert!(missing.contains("blocked") && missing.contains("no baseline"), "{missing}");
        fs::create_dir(&folder).unwrap();
        let empty = require_baseline(&folder).unwrap_err();
        assert!(empty.contains("blocked") && empty.contains("is empty"), "{empty}");
        fs::write(folder.join("trace-1.jsonl"), b"{}").unwrap();
        assert!(require_baseline(&folder).is_ok());
    }
}
