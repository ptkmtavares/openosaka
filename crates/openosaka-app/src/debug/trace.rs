//! `debug trace`: the state of a seeded run, update by update, as JSON lines; and [`line()`], the one definition of that
//! line that `debug replay --trace-every` writes too, so a trace of a recording and a trace of a seed compare with
//! `debug compare`.
//!
//! Each line is `{"u": update, "state": ..}` where `state` is what `world_step` answers; `--with physics` adds
//! `"physics"` (the `world_state` physics summary), `--with events` adds `"events"` (what the world reported since the
//! previous line; the events of a `--scenario` come before the first line and are not in it) and `--with choices` adds
//! `"choices"` (the picks of the rules since the previous line). The first line of a world with mods has `"mods"`, those
//! it applies and each one left out with why. The lines start at `--from`, or where a `--scenario` left the world when
//! that is later.
use std::{
    error::Error,
    fs::{self, File},
    io::{BufWriter, Write},
    path::{Component, Path, PathBuf},
};

use openosaka_config::cli::SettingsArgs;
use serde_json::{Value, json};

use super::{
    client::Client,
    engine::Setup,
    scenario::Step,
    world::{self, Run, Start},
};
use crate::debug_args::{TraceArgs, TraceWith};

/// One line of a trace: the update, its state, and the optional physics summary, events and picks of the rules.
pub(super) fn line(
    update: u64,
    state: &Value,
    physics: Option<Value>,
    events: Option<Vec<Value>>,
    choices: Option<Vec<Value>>,
) -> Value {
    let mut line = json!({ "u": update, "state": state });
    if let Some(physics) = physics {
        line["physics"] = physics;
    }
    if let Some(events) = events {
        line["events"] = Value::Array(events);
    }
    if let Some(choices) = choices {
        line["choices"] = Value::Array(choices);
    }
    line
}

/// `debug trace`.
pub(crate) fn run(settings_args: &SettingsArgs, args: TraceArgs) -> Result<(), Box<dyn Error>> {
    if args.from > args.updates {
        return Err(format!("--from {} is after --updates {}", args.from, args.updates).into());
    }
    let steps = world::load_scenario(args.scenario.as_deref(), "debug trace")?;
    let settings = settings_args.load_existing(Some(openosaka_config::Mode::Window))?;
    let out = args.out.clone().unwrap_or_else(|| PathBuf::from(format!("trace-{}.jsonl", args.seed)));
    check_scenario_saves(&steps, &out)?;
    let folder = out.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or(Path::new("."));
    fs::create_dir_all(folder).map_err(|error| format!("{}: {error}", folder.display()))?;

    let client = Client::start(Setup::new(&settings, settings_args.config.clone()))?;
    let mut run = Run::start(
        &client,
        &Start {
            command: "debug trace",
            seed: args.seed,
            canvas: args.world.canvas,
            options: &args.world.options,
            scenario: &steps,
            scenario_out: folder,
        },
    )?;
    if run.updates() > args.updates {
        return Err(format!("the scenario already stepped past --updates {}", args.updates).into());
    }
    let mut file = BufWriter::new(File::create(&out).map_err(|error| format!("{}: {error}", out.display()))?);
    let with_physics = args.with.contains(&TraceWith::Physics);
    let with_events = args.with.contains(&TraceWith::Events);
    run.collect_events = with_events;
    let with_choices = args.with.contains(&TraceWith::Choices);
    if with_choices {
        run.log_picks()?;
    }

    let mut written = 0_u64;
    // A scenario that stepped the world past `--from` has the lines start where it left off.
    let mut update = args.from.max(run.updates());
    while update <= args.updates {
        run.step_to(update)?;
        let physics = if with_physics { Some(run.physics()?) } else { None };
        let events = with_events.then(|| std::mem::take(&mut run.events));
        let choices = with_choices.then(|| std::mem::take(&mut run.choices));
        let mut record = line(run.updates(), &run.state, physics, events, choices);
        if written == 0
            && let Some(mods) = &run.mods
        {
            record["mods"] = mods.clone();
        }
        writeln!(file, "{record}").map_err(|error| format!("{}: {error}", out.display()))?;
        written += 1;
        let Some(next) = update.checked_add(args.every) else { break };
        update = next;
    }
    file.flush().map_err(|error| format!("{}: {error}", out.display()))?;
    drop(client);
    eprintln!("{written} lines");
    println!("{}", out.display());
    Ok(())
}

/// A scenario runs before tracing and must not overwrite the trace or create a directory at its path.
fn check_scenario_saves(steps: &[Step], out: &Path) -> Result<(), String> {
    let Some(filename) = out.file_name().and_then(|name| name.to_str()) else { return Ok(()) };
    for step in steps {
        let Some(save) = &step.save else { continue };
        let Some(Component::Normal(first)) =
            Path::new(save).components().find(|part| !matches!(part, Component::CurDir))
        else {
            continue;
        };
        let Some(first) = first.to_str() else { continue };
        if save_matches(first, filename, step.repeat) {
            return Err(format!("line {}: `save` conflicts with trace {}", step.line, out.display()));
        }
    }
    Ok(())
}

/// Expands repetition placeholders only for indices that can occur in the target filename.
fn save_matches(pattern: &str, filename: &str, repeat: u32) -> bool {
    if !pattern.contains("{i}") {
        return pattern.eq_ignore_ascii_case(filename);
    }
    for (start, first) in filename.char_indices() {
        if !first.is_ascii_digit() {
            continue;
        }
        for (offset, digit) in filename[start..].char_indices() {
            if !digit.is_ascii_digit() {
                break;
            }
            let digits = &filename[start..start + offset + 1];
            if digits.len() > 1 && digits.starts_with('0') {
                break;
            }
            let Ok(index) = digits.parse::<u32>() else { break };
            if index < repeat && expansion_matches(pattern, digits, filename) {
                return true;
            }
        }
    }
    false
}

fn expansion_matches(pattern: &str, index: &str, filename: &str) -> bool {
    let mut remaining = filename;
    for (position, part) in pattern.split("{i}").enumerate() {
        if position > 0 {
            let Some((head, tail)) = remaining.split_at_checked(index.len()) else { return false };
            if head != index {
                return false;
            }
            remaining = tail;
        }
        let Some((head, tail)) = remaining.split_at_checked(part.len()) else { return false };
        if !head.eq_ignore_ascii_case(part) {
            return false;
        }
        remaining = tail;
    }
    remaining.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_carries_only_what_was_asked_for() {
        let state = json!({ "updates": 3 });
        assert_eq!(line(3, &state, None, None, None), json!({ "u": 3, "state": { "updates": 3 } }));
        let full = line(3, &state, Some(json!({ "k": 1 })), Some(vec![json!("e")]), Some(vec![json!("c")]));
        assert_eq!(full["physics"], json!({ "k": 1 }));
        assert_eq!(full["events"], json!(["e"]));
        assert_eq!(full["choices"], json!(["c"]));
    }

    #[test]
    fn scenario_saves_cannot_collide_with_the_trace() {
        for (save, filename, repeat, conflicts) in [
            ("trace.jsonl", "trace.jsonl", 1, true),
            ("./TRACE-0.jsonl", "trace-0.jsonl", 1, true),
            ("trace-{i}.jsonl", "trace-2.jsonl", 3, true),
            ("trace-{i}-{i}.jsonl", "trace-2-2.jsonl", 3, true),
            ("trace-{i}.jsonl", "trace-2.jsonl", 2, false),
            ("trace-{i}.jsonl", "trace-02.jsonl", 3, false),
            ("trace-{i}.jsonl", "trace-4294967294.jsonl", u32::MAX, true),
            ("trace-{i}.jsonl", "trace-4294967295.jsonl", u32::MAX, false),
            ("trace-{i}.jsonl", "trace-4294967296.jsonl", u32::MAX, false),
            ("sub/trace.jsonl", "trace.jsonl", 1, false),
            ("tracé-{i}.jsonl", "tracé-2.jsonl", 3, true),
            ("trace.jsonl/child", "trace.jsonl", 1, true),
        ] {
            let line = json!({ "tool": "world_state", "save": save, "repeat": repeat });
            let steps = super::super::scenario::parse(&line.to_string()).unwrap();
            assert_eq!(check_scenario_saves(&steps, Path::new(filename)).is_err(), conflicts, "{save}");
        }
    }
}
