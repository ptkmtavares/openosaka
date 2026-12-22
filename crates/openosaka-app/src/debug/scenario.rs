//! Scenarios: a text file of tool calls, one JSON object per line, that `debug run` plays against a world thread.
//!
//! ```text
//! // blank lines and lines that start with `//` are ignored
//! {"tool": "world_start", "args": {"seed": 7}}
//! {"tool": "world_step", "args": {"passes": 600}}
//! {"tool": "frame_capture", "save": "u{i}.png", "repeat": 1}
//! ```
//!
//! `args`, `save`, `repeat`, `expect` and `expect_event` are optional. `save` is a path inside the output directory
//! (`{i}` stands for the 0-based repetition index): the PNG of `frame_capture`, the pretty JSON result of any other
//! tool. `expect` names fields the state the call answers must have (the elements of a list, for the tools that answer
//! one), `expect_event` the fields one of the events it reports must have (see [`Expect`]); a call that does not meet
//! them fails. The commands that start a world of their own (`trace`, `capture`) reuse [`parse`] and [`execute`] to
//! play a scenario inside it.
use std::{
    error::Error,
    fs::{self, File},
    io::{BufWriter, Write},
    path::{Component, Path},
};

use openosaka_config::cli::SettingsArgs;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    client::Client,
    engine::{Output, Setup},
    expect::Expect,
    tools, world,
};
use crate::debug_args::RunArgs;

/// The file in the output directory that has one line per call.
const RESULTS_FILE: &str = "results.jsonl";

/// The placeholder in `save` that stands for the repetition index.
const INDEX_PLACEHOLDER: &str = "{i}";

/// One line of a scenario file.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Line {
    tool: String,
    #[serde(default)]
    args: Value,
    save: Option<String>,
    repeat: Option<u32>,
    expect: Option<Value>,
    expect_event: Option<Value>,
}

/// One validated scenario line.
pub(super) struct Step {
    /// The line number in the scenario file (1-based, counting blank and comment lines).
    pub line: usize,
    pub tool: String,
    pub args: Value,
    /// The path to save the result at, relative to the output directory; may hold `{i}`.
    pub save: Option<String>,
    /// How many times the call runs (at least 1).
    pub repeat: u32,
    /// Whether the line named `repeat` (its results then carry the repetition index).
    repeated: bool,
    /// What the line's answer must hold, checked after every call.
    pub expect: Expect,
}

/// Parses a scenario, checking its JSON shape, tool arguments and save paths before it runs.
/// Replay bundles are opened when their calls execute.
pub(super) fn parse(text: &str) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with("//") {
            continue;
        }
        let parsed: Line = serde_json::from_str(trimmed).map_err(|error| format!("line {line}: {error}"))?;
        tools::validate(&parsed.tool, parsed.args.clone()).map_err(|error| format!("line {line}: {error}"))?;
        if let Some(save) = &parsed.save {
            check_save(save).map_err(|error| format!("line {line}: {error}"))?;
        }
        let repeat = parsed.repeat.unwrap_or(1);
        if repeat == 0 {
            return Err(format!("line {line}: `repeat` must be at least 1"));
        }
        let expect = Expect::new(&parsed.tool, parsed.expect, parsed.expect_event)
            .map_err(|error| format!("line {line}: {error}"))?;
        steps.push(Step {
            line,
            tool: parsed.tool,
            args: parsed.args,
            save: parsed.save,
            repeat,
            repeated: parsed.repeat.is_some(),
            expect,
        });
    }
    Ok(steps)
}

/// `save` stays inside the output directory: a relative path of plain names.
fn check_save(save: &str) -> Result<(), String> {
    let plain = Path::new(save).components().all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
    if save.is_empty() || !plain {
        return Err(format!("`save` {save:?} must be a relative path inside the output directory, without `..`"));
    }
    Ok(())
}

/// Plays `steps` on `client`, writing one line per call to `results` and the saved files under `out`.
///
/// Prints `line <n> <tool> ok` or `failed: <error>` to stderr for each call. A call fails when it is refused or its
/// answer does not meet the line's expectations; a failed call stops the run unless `keep_going`. Returns how many
/// calls failed; an `Err` is a problem with the output files, which always ends the run.
pub(super) fn execute(
    client: &Client,
    steps: &[Step],
    out: &Path,
    keep_going: bool,
    results: &mut dyn Write,
) -> Result<u32, String> {
    let mut failed = 0;
    for step in steps {
        for repetition in 0..step.repeat {
            let result = tools::request(&step.tool, step.args.clone()).and_then(|request| client.call(request));
            let save = step.save.as_ref().map(|save| save.replace(INDEX_PLACEHOLDER, &repetition.to_string()));
            let mut entry = json!({ "line": step.line, "tool": step.tool });
            if step.repeated {
                entry["i"] = json!(repetition);
            }
            let outcome = match result {
                Ok(Output::Json(value)) => {
                    if let Some(save) = &save {
                        write_file(
                            out,
                            save,
                            serde_json::to_string_pretty(&value).map_err(|error| error.to_string())?.as_bytes(),
                        )?;
                    }
                    let checked = step.expect.check(&value);
                    entry["result"] = value;
                    checked
                }
                Ok(Output::Image { png, info }) => {
                    if let Some(save) = &save {
                        write_file(out, save, &png)?;
                    }
                    let checked = step.expect.check(&info);
                    entry["result"] = json!({ "image": save, "info": info });
                    checked
                }
                Err(error) => Err(error),
            };
            entry["ok"] = json!(outcome.is_ok());
            match outcome {
                Ok(()) => eprintln!("line {} {} ok", step.line, step.tool),
                Err(error) => {
                    failed += 1;
                    eprintln!("line {} {} failed: {error}", step.line, step.tool);
                    entry["error"] = json!(error);
                }
            }
            writeln!(results, "{entry}")
                .and_then(|()| results.flush())
                .map_err(|error| format!("{RESULTS_FILE}: {error}"))?;
            if failed > 0 && !keep_going {
                return Ok(failed);
            }
        }
    }
    Ok(failed)
}

/// Writes `bytes` to `relative` under `out`, creating the folders in between.
fn write_file(out: &Path, relative: &str, bytes: &[u8]) -> Result<(), String> {
    let path = out.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
    }
    fs::write(&path, bytes).map_err(|error| format!("{}: {error}", path.display()))
}

/// Reads and validates a scenario file.
pub(super) fn load(path: &Path) -> Result<Vec<Step>, String> {
    let text = fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    parse(&text).map_err(|error| format!("{}: {error}", path.display()))
}

/// `debug run`: plays the scenario file in a world of its own and prints the output directory.
pub(crate) fn run(settings_args: &SettingsArgs, args: RunArgs) -> Result<(), Box<dyn Error>> {
    let steps = load(&args.scenario)?;
    check_results_collision(&steps)?;
    let settings = settings_args.load(Some(openosaka_config::Mode::Window))?;
    let out = match args.out {
        Some(out) => out,
        None => world::fresh_out_dir("run")?,
    };
    fs::create_dir_all(&out).map_err(|error| format!("{}: {error}", out.display()))?;
    let mut results = BufWriter::new(
        File::create(out.join(RESULTS_FILE))
            .map_err(|error| format!("{}: {error}", out.join(RESULTS_FILE).display()))?,
    );
    let client = Client::start(Setup::new(&settings, settings_args.config.clone()))?;
    world::tune_client(&client, &args.tune.tune)?;
    let failed = execute(&client, &steps, &out, args.keep_going, &mut results)?;
    drop(client);
    results.flush()?;
    println!("{}", out.display());
    if failed > 0 {
        return Err(format!("{failed} call(s) failed; see {}", out.join(RESULTS_FILE).display()).into());
    }
    Ok(())
}

fn check_results_collision(steps: &[Step]) -> Result<(), String> {
    for step in steps {
        if let Some(save) = &step.save {
            let mut components = Path::new(save).components().filter(|part| !matches!(part, Component::CurDir));
            if components.next().is_some_and(|part| part.as_os_str().eq_ignore_ascii_case(RESULTS_FILE))
                && components.next().is_none()
            {
                return Err(format!("line {}: `save` conflicts with {RESULTS_FILE}", step.line));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_log_cannot_be_a_scenario_save() {
        for save in ["results.jsonl", "./results.jsonl", "RESULTS.JSONL"] {
            let steps = parse(&format!(r#"{{"tool":"world_state","save":"{save}"}}"#)).unwrap();
            assert!(check_results_collision(&steps).is_err());
        }
        let steps = parse(r#"{"tool":"world_state","save":"sub/results.jsonl"}"#).unwrap();
        assert!(check_results_collision(&steps).is_ok());
    }

    #[test]
    fn blank_and_comment_lines_are_skipped_and_line_numbers_count_them() {
        let steps =
            parse("// setup\n\n{\"tool\": \"world_start\", \"args\": {\"seed\": 7}}\n{\"tool\": \"world_state\"}\n")
                .unwrap();
        assert_eq!(steps.iter().map(|step| step.line).collect::<Vec<_>>(), [3, 4]);
        assert!(steps.iter().all(|step| step.repeat == 1));
    }

    #[test]
    fn bad_lines_are_refused_with_their_number() {
        for (text, needle) in [
            ("{\"tool\": \"nope\"}", "line 1: unknown tool"),
            ("{\"tool\": \"world_step\"}", "line 1: tool `world_step`: invalid arguments"),
            ("\n{\"tool\": \"world_state\", \"save\": \"/tmp/x\"}", "line 2: `save`"),
            ("{\"tool\": \"world_state\", \"save\": \"../x\"}", "line 1: `save`"),
            ("{\"tool\": \"world_state\", \"repeat\": 0}", "line 1: `repeat`"),
            ("{\"tool\": \"world_state\", \"extra\": 1}", "line 1:"),
            ("not json", "line 1:"),
        ] {
            let message = parse(text).err().unwrap();
            assert!(message.contains(needle), "{text:?}: {message}");
        }
    }

    #[test]
    fn missing_replay_is_recorded_and_keep_going_controls_later_calls() {
        let scratch = openosaka_testkit::Scratch::new("scenario-missing-replay");
        let settings = openosaka_config::Settings {
            content: Some(scratch.join("content")),
            mods: Some(scratch.join("mods")),
            saves: Some(scratch.join("saves")),
            ..Default::default()
        };
        let setup = super::super::engine::Setup::new(&settings, None);
        let client = Client::start(setup).unwrap();
        let steps = [
            Step {
                line: 1,
                tool: "world_replay".into(),
                args: json!({ "bundle": scratch.join("removed-bundle") }),
                save: None,
                repeat: 1,
                repeated: false,
                expect: Expect::default(),
            },
            Step {
                line: 2,
                tool: "list_actions".into(),
                args: json!({}),
                save: None,
                repeat: 1,
                repeated: false,
                expect: Expect::default(),
            },
        ];
        for (keep_going, count) in [(false, 1), (true, 2)] {
            let mut results = Vec::new();
            assert_eq!(execute(&client, &steps, scratch.as_ref(), keep_going, &mut results).unwrap(), 1);
            let rows: Vec<Value> = std::str::from_utf8(&results)
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            assert_eq!(rows.len(), count, "keep_going={keep_going}");
            assert_eq!(rows[0]["ok"], false);
            assert_eq!(rows[0]["tool"], "world_replay");
            assert!(rows[0]["error"].as_str().is_some_and(|error| !error.is_empty()));
            if keep_going {
                assert_eq!(rows[1]["ok"], true);
                assert_eq!(rows[1]["tool"], "list_actions");
            }
        }
    }
}
