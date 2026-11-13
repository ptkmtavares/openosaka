//! `debug trace`: the state of a seeded run, update by update, as JSON lines; and [`line`], the one definition of that
//! line that `debug replay --trace-every` writes too, so a trace of a recording and a trace of a seed compare with
//! `debug compare`.
//!
//! Each line is `{"u": update, "state": ..}` where `state` is the `world_state` view; `--with physics` adds `"physics"`
//! (the `world_state` physics summary) and `--with events` adds `"events"` (what the world reported since the previous
//! line; the events of a `--scenario` come before the first line and are not in it). The lines start at `--from`, or
//! where a `--scenario` left the world when that is later.
use std::{
    error::Error,
    fs::{self, File},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};

use openosaka_config::cli::SettingsArgs;
use serde_json::{Value, json};

use super::{
    client::Client,
    engine::Setup,
    world::{self, Run, Start},
};
use crate::cli::{TraceArgs, TraceWith};

/// One line of a trace: the update, its state, and the optional physics summary and events.
pub(super) fn line(update: u64, state: &Value, physics: Option<Value>, events: Option<Vec<Value>>) -> Value {
    let mut line = json!({ "u": update, "state": state });
    if let Some(physics) = physics {
        line["physics"] = physics;
    }
    if let Some(events) = events {
        line["events"] = Value::Array(events);
    }
    line
}

/// `debug trace`.
pub(crate) fn run(settings_args: &SettingsArgs, args: TraceArgs) -> Result<(), Box<dyn Error>> {
    if args.from > args.updates {
        return Err(format!("--from {} is after --updates {}", args.from, args.updates).into());
    }
    let steps = world::load_scenario(args.scenario.as_deref(), "debug trace")?;
    let settings = settings_args.load_existing()?;
    openosaka_runtime::warn_compiled_out(&settings);
    let out = args.out.clone().unwrap_or_else(|| PathBuf::from(format!("trace-{}.jsonl", args.seed)));
    let folder = out.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or(Path::new("."));
    fs::create_dir_all(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let mut file = BufWriter::new(File::create(&out).map_err(|error| format!("{}: {error}", out.display()))?);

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
    let with_physics = args.with.contains(&TraceWith::Physics);
    let with_events = args.with.contains(&TraceWith::Events);
    run.collect_events = with_events;

    let mut written = 0_u64;
    // A scenario that stepped the world past `--from` has the lines start where it left off.
    let mut update = args.from.max(run.updates());
    while update <= args.updates {
        run.step_to(update)?;
        let physics = if with_physics { Some(run.physics()?) } else { None };
        let events = with_events.then(|| std::mem::take(&mut run.events));
        writeln!(file, "{}", line(run.updates(), &run.state, physics, events))
            .map_err(|error| format!("{}: {error}", out.display()))?;
        written += 1;
        update += args.every;
    }
    file.flush().map_err(|error| format!("{}: {error}", out.display()))?;
    drop(client);
    eprintln!("{written} lines");
    println!("{}", out.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::line;

    #[test]
    fn a_line_carries_only_what_was_asked_for() {
        let state = json!({ "updates": 3 });
        assert_eq!(line(3, &state, None, None), json!({ "u": 3, "state": { "updates": 3 } }));
        let full = line(3, &state, Some(json!({ "k": 1 })), Some(vec![json!("e")]));
        assert_eq!(full["physics"], json!({ "k": 1 }));
        assert_eq!(full["events"], json!(["e"]));
    }
}
