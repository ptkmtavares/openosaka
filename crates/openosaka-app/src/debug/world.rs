//! A world of its own for the commands that drive one from the command line (`trace`, `capture`): the start sequence
//! they share (`world_start`, the `--option`s, the `--scenario`) and the steps and frames that follow. Everything goes
//! through the same requests as the MCP tools, so what these commands show is what an agent probing by hand would see.
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use openosaka_runtime::session::Command;
use serde_json::{Map, Value, json};

use super::{
    client::Client,
    engine::{MAX_PASSES, Output, Request},
    params::{self, CanvasName},
    scenario::{self, Step},
    tools,
};
use crate::debug_args::Canvas;

/// The `stand` clip's duration token that only brings her to her feet, so that nothing starts from the pose the world
/// happened to begin with.
pub(super) const STAND_UP: &str = "100t";

/// The directory under the system temp directory that holds the default output of the debug commands, so a run started
/// from a checkout does not leave its frames in the checkout.
const OUT_ROOT: &str = "openosaka-debug";

/// Creates an empty directory `<temp>/openosaka-debug/<label>-<unix time>[-<n>]` for the output of a debug command that
/// was not given `--out`. `label` names the command or the recording; characters that are not letters, digits, `-` or
/// `_` become `-`, so it cannot climb out of the root.
pub(super) fn fresh_out_dir(label: &str) -> Result<PathBuf, String> {
    let label: String =
        label.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') { c } else { '-' }).collect();
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|error| error.to_string())?.as_secs();
    let root = std::env::temp_dir().join(OUT_ROOT);
    fs::create_dir_all(&root).map_err(|error| format!("{}: {error}", root.display()))?;
    for suffix in 0_u64.. {
        let name = if suffix == 0 { format!("{label}-{seconds}") } else { format!("{label}-{seconds}-{suffix}") };
        let path = root.join(name);
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("{}: {error}", path.display())),
        }
    }
    unreachable!("output directory suffixes exhausted")
}

/// Longest action or script [`Run::run_until_idle`] follows to its end: two minutes of the game clock.
const MAX_IDLE_UPDATES: u64 = 7200;

/// The scenario tools that would start or end a world: the command owns its world, so a scenario must not.
const WORLD_LIFECYCLE_TOOLS: [&str; 2] = ["world_start", "world_stop"];

/// The canvas as the tools name it.
pub(super) fn canvas_name(canvas: Canvas) -> CanvasName {
    match canvas {
        Canvas::Small => CanvasName::Small,
        Canvas::Medium => CanvasName::Medium,
        Canvas::Big => CanvasName::Big,
    }
}

/// The canvas as the `world_start` tool spells it.
pub(super) fn canvas_text(canvas: Canvas) -> &'static str {
    match canvas {
        Canvas::Small => "small",
        Canvas::Medium => "medium",
        Canvas::Big => "big",
    }
}

/// The arguments of a `config_set` call for `KEY=VALUE` options: a value that is JSON (`true`, `3`) is taken as such and
/// anything else (`big`) as text. A later pair replaces an earlier one with the same key.
pub(super) fn options_args(options: &[(String, String)]) -> Value {
    let mut args = Map::new();
    for (key, value) in options {
        let value = serde_json::from_str(value).unwrap_or_else(|_| Value::String(value.clone()));
        args.insert(key.clone(), value);
    }
    Value::Object(args)
}

/// Reads and validates the `--scenario` file of `command`. No file is no steps.
pub(super) fn load_scenario(path: Option<&Path>, command: &str) -> Result<Vec<Step>, String> {
    let Some(path) = path else {
        return Ok(Vec::new());
    };
    let steps = scenario::load(path)?;
    if steps.iter().any(|step| WORLD_LIFECYCLE_TOOLS.contains(&step.tool.as_str())) {
        return Err(format!(
            "the scenario of {command} runs inside its world; remove world_start/world_stop ({})",
            path.display()
        ));
    }
    Ok(steps)
}

/// The JSON a request answered with.
pub(super) fn json_of(output: Output) -> Result<Value, String> {
    match output {
        Output::Json(value) => Ok(value),
        Output::Image { .. } => Err("an image answered a request that has none".into()),
    }
}

/// The key prefix that routes an option of [`Start::options`] to `render_tune` instead of `config_set`.
pub(super) const TUNE_PREFIX: &str = "tune.";

/// `NAME=VALUE` pairs as the values `render_tune` takes.
pub(super) fn tune_values(pairs: &[(String, String)]) -> Result<Vec<(String, f32)>, String> {
    pairs
        .iter()
        .map(|(name, value)| {
            let number: f32 = value.parse().map_err(|_| format!("--tune {name}: `{value}` is not a number"))?;
            Ok((name.clone(), number))
        })
        .collect()
}

/// `KEY=VALUE` pairs in the order they were given.
type Pairs = Vec<(String, String)>;

/// `options` split into the shader tunings (named `tune.NAME`, returned as `NAME=VALUE`) and the rest; each keeps its
/// order.
fn split_tuning(options: &[(String, String)]) -> (Pairs, Pairs) {
    let (tuned, rest): (Vec<_>, Vec<_>) = options.iter().cloned().partition(|(key, _)| key.starts_with(TUNE_PREFIX));
    let tuned = tuned.into_iter().map(|(key, value)| (key[TUNE_PREFIX.len()..].to_owned(), value)).collect();
    (tuned, rest)
}

/// Tunes the renderer of `client`'s world thread with `--tune` pairs; no pairs send nothing, so a run without `--tune`
/// keeps whatever tuning the thread has (none, for a command's own thread).
pub(super) fn tune_client(client: &Client, pairs: &[(String, String)]) -> Result<(), String> {
    if pairs.is_empty() {
        return Ok(());
    }
    let values = tune_values(pairs)?;
    json_of(client.call(Request::Tune(Some(values)))?).map(|_| ())
}

/// What a command starts its world with.
pub(super) struct Start<'a> {
    /// The command, for the messages (`debug trace`).
    pub command: &'a str,
    pub seed: u32,
    pub canvas: Canvas,
    /// `config_set` options applied right after the world starts; one named `tune.NAME` tunes the shader constant `NAME`
    /// instead (see `render_tune`), and the tuning of a world that has none is the defaults.
    pub options: &'a [(String, String)],
    /// The scenario that runs after the options.
    pub scenario: &'a [Step],
    /// Where the scenario's `save` paths go.
    pub scenario_out: &'a Path,
}

/// A running world and the last state seen of it.
pub(super) struct Run<'c> {
    client: &'c Client,
    /// The state after the latest step, as `view::state` shows it.
    pub state: Value,
    /// The events of the steps since they were last taken, when `collect_events` is on.
    pub events: Vec<Value>,
    pub collect_events: bool,
    /// The picks of the rules of the steps since they were last taken, once [`Self::log_picks`] turned them on.
    pub choices: Vec<Value>,
    /// The mods of the world as `world_state` names them, for the output of a world that has any; `None` without one, so
    /// that the output of a run without mods does not change.
    pub mods: Option<Value>,
}

impl<'c> Run<'c> {
    /// Starts the world (ending any the client still runs), applies the options and plays the scenario.
    pub(super) fn start(client: &'c Client, start: &Start<'_>) -> Result<Self, String> {
        let world = json!({ "seed": start.seed, "canvas": canvas_text(start.canvas) });
        call_tool(client, "world_start", world)?;
        let (tuned, options) = split_tuning(start.options);
        let tuning: Map<String, Value> =
            tune_values(&tuned)?.into_iter().map(|(name, value)| (name, json!(value))).collect();
        call_tool(client, "render_tune", json!({ "values": tuning }))?;
        if !options.is_empty() {
            call_tool(client, "config_set", options_args(&options))?;
        }
        if !start.scenario.is_empty() {
            fs::create_dir_all(start.scenario_out)
                .map_err(|error| format!("{}: {error}", start.scenario_out.display()))?;
            let failed = scenario::execute(client, start.scenario, start.scenario_out, false, &mut io::sink())?;
            if failed > 0 {
                return Err(format!("the scenario of {} failed; the call is named above", start.command));
            }
        }
        let mut state = json_of(client.call(Request::State).map_err(|error| format!("reading the state: {error}"))?)?;
        // A trace line holds what a step answers: what this request adds (the physics summary, the mods, what the actor
        // does and the rules read) is left out; the physics summary is asked for on its own.
        let mut mods = None;
        if let Some(fields) = state.as_object_mut() {
            let added = [
                "physics",
                "script",
                "reaction",
                "waiting_reactions",
                "ambiences",
                "winds",
                "speech",
                "room_light",
                "screen_effect",
                "counters",
                "face",
                "facts",
            ];
            for field in added {
                fields.remove(field);
            }
            mods = fields.remove("mods").filter(|mods| {
                ["applied", "ignored"].iter().any(|list| mods[list].as_array().is_some_and(|list| !list.is_empty()))
            });
        }
        Ok(Self { client, state, events: Vec::new(), collect_events: false, choices: Vec::new(), mods })
    }

    /// Has the world report each pick of its rules from here on.
    pub(super) fn log_picks(&self) -> Result<(), String> {
        self.client.call(params::just(Command::LogPicks(true))).map(drop)
    }

    /// The update the world is at.
    pub(super) fn updates(&self) -> u64 {
        self.state["updates"].as_u64().unwrap_or(0)
    }

    /// Steps until the world is at update `target`. Refuses a target the world is already past (a scenario that
    /// stepped, or an earlier target) and a world that does not advance (paused).
    pub(super) fn step_to(&mut self, target: u64) -> Result<(), String> {
        let now = self.updates();
        if target < now {
            return Err(format!(
                "update {target} is behind the world, which is at update {now} (a scenario may have stepped it)"
            ));
        }
        while self.updates() < target {
            let before = self.updates();
            let passes = u32::try_from(target - before).map_or(MAX_PASSES, |passes| passes.min(MAX_PASSES));
            let mut reply = json_of(self.client.call(Request::Step(passes))?)?;
            self.state = reply["state"].take();
            if self.collect_events
                && let Some(events) = reply["events"].as_array()
            {
                self.events.extend(events.iter().cloned());
            }
            if let Some(Value::Array(choices)) = reply.get_mut("choices").map(Value::take) {
                self.choices.extend(choices);
            }
            if self.updates() <= before {
                return Err(format!("the world does not advance past update {before} (is it paused?)"));
            }
        }
        Ok(())
    }

    /// Steps `updates` updates.
    pub(super) fn step(&mut self, updates: u64) -> Result<(), String> {
        self.step_to(self.updates() + updates)
    }

    /// Steps until no action runs or waits, and says how many updates that took. Gives up after two minutes of the game
    /// clock, saying so.
    pub(super) fn run_until_idle(&mut self) -> Result<u64, String> {
        let start = self.updates();
        while self.updates() - start < MAX_IDLE_UPDATES {
            self.step(1)?;
            if self.state["action"].is_null() && self.state["queue"].as_array().is_some_and(Vec::is_empty) {
                return Ok((self.updates() - start - 1).max(1));
            }
        }
        eprintln!("it was still running after {MAX_IDLE_UPDATES} updates, which is as far as it is followed");
        Ok(MAX_IDLE_UPDATES)
    }

    /// The physics summary of the world as it is now.
    pub(super) fn physics(&self) -> Result<Value, String> {
        let mut state = json_of(self.client.call(Request::State)?)?;
        state
            .as_object_mut()
            .and_then(|fields| fields.remove("physics"))
            .ok_or_else(|| "the world state has no physics summary".to_owned())
    }

    /// The PNG of the world as it is now, with the menu over it when `menu` names a page.
    pub(super) fn capture(&self, menu: Option<crate::debug_args::MenuPage>) -> Result<Vec<u8>, String> {
        let request = menu.map_or(Request::Capture, Request::CaptureMenu);
        match self.client.call(request)? {
            Output::Image { png, .. } => Ok(png),
            Output::Json(_) => Err("the capture did not return an image".into()),
        }
    }
}

/// Calls the tool `name` with `args`, for the requests a command builds itself.
pub(super) fn call_tool(client: &Client, name: &str, args: Value) -> Result<(), String> {
    let request = tools::request(name, args)?;
    client.call(request).map(drop).map_err(|error| format!("{name}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::{fresh_out_dir, options_args, split_tuning, tune_values};

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect()
    }

    #[test]
    fn a_variant_option_named_tune_goes_to_the_renderer_and_the_rest_to_the_world() {
        let options =
            pairs(&[("hirahira", "true"), ("tune.FILTER_REACH", "2"), ("canvas", "big"), ("tune.BIAS_FLOOR", "0.1")]);
        let (tuned, rest) = split_tuning(&options);
        assert_eq!(tuned, pairs(&[("FILTER_REACH", "2"), ("BIAS_FLOOR", "0.1")]));
        assert_eq!(rest, pairs(&[("hirahira", "true"), ("canvas", "big")]));
    }

    #[test]
    fn a_tuning_that_is_not_a_number_is_refused_naming_its_constant() {
        assert_eq!(tune_values(&pairs(&[("FILTER_REACH", "2.5")])).unwrap(), [("FILTER_REACH".to_owned(), 2.5)]);
        let error = tune_values(&pairs(&[("FILTER_REACH", "wide")])).unwrap_err();
        assert!(error.contains("FILTER_REACH") && error.contains("`wide`"), "{error}");
    }

    #[test]
    fn a_default_output_directory_is_new_empty_and_under_the_temp_directory() {
        let (first, second) = (fresh_out_dir("run").unwrap(), fresh_out_dir("run").unwrap());
        assert_ne!(first, second, "two runs started in the same second must not share a directory");
        for dir in [&first, &second] {
            assert!(dir.starts_with(std::env::temp_dir()), "{} is not under the temp directory", dir.display());
            assert_eq!(std::fs::read_dir(dir).unwrap().count(), 0);
        }
        // A recording's name cannot leave the root.
        let hostile = fresh_out_dir("../../etc/x y").unwrap();
        assert_eq!(hostile.parent(), first.parent(), "{}", hostile.display());
        for dir in [first, second, hostile] {
            std::fs::remove_dir(dir).unwrap();
        }
    }

    #[test]
    fn options_are_json_when_they_can_be_and_text_otherwise() {
        let args = options_args(&[
            ("secondary_physics".into(), "true".into()),
            ("canvas".into(), "big".into()),
            ("secondary_physics".into(), "false".into()),
        ]);
        assert_eq!(args, serde_json::json!({ "secondary_physics": false, "canvas": "big" }));
    }
}
