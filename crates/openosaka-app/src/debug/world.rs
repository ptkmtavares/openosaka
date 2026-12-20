//! A world of its own for the commands that drive one from the command line (`trace`, `capture`): the start sequence
//! they share (`world_start`, the `--option`s, the `--scenario`) and the steps and frames that follow. Everything goes
//! through the same requests as the MCP tools, so what these commands show is what an agent probing by hand would see.
use std::{fs, io, path::Path};

use serde_json::{Map, Value, json};

use super::{
    client::Client,
    engine::{MAX_PASSES, Output, Request},
    params::CanvasName,
    scenario::{self, Step},
    tools,
};
use crate::debug_args::Canvas;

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

/// What a command starts its world with.
pub(super) struct Start<'a> {
    /// The command, for the messages (`debug trace`).
    pub command: &'a str,
    pub seed: u32,
    pub canvas: Canvas,
    /// `config_set` options applied right after the world starts.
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
}

impl<'c> Run<'c> {
    /// Starts the world (ending any the client still runs), applies the options and plays the scenario.
    pub(super) fn start(client: &'c Client, start: &Start<'_>) -> Result<Self, String> {
        let world = json!({ "seed": start.seed, "canvas": canvas_text(start.canvas) });
        call_tool(client, "world_start", world)?;
        if !start.options.is_empty() {
            call_tool(client, "config_set", options_args(start.options))?;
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
        // The physics summary comes with the state of this request; a trace line asks for it on its own.
        if let Some(fields) = state.as_object_mut() {
            fields.remove("physics");
        }
        Ok(Self { client, state, events: Vec::new(), collect_events: false })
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
            if self.updates() <= before {
                return Err(format!("the world does not advance past update {before} (is it paused?)"));
            }
        }
        Ok(())
    }

    /// The physics summary of the world as it is now.
    pub(super) fn physics(&self) -> Result<Value, String> {
        let mut state = json_of(self.client.call(Request::State)?)?;
        state
            .as_object_mut()
            .and_then(|fields| fields.remove("physics"))
            .ok_or_else(|| "the world state has no physics summary".to_owned())
    }

    /// The PNG of the world as it is now and, for a lighting comparison, its measurements.
    pub(super) fn capture(
        &self,
        menu: Option<crate::debug_args::MenuPage>,
        lighting: bool,
    ) -> Result<(Vec<u8>, Option<Value>), String> {
        let request =
            if lighting { Request::CaptureLighting } else { menu.map_or(Request::Capture, Request::CaptureMenu) };
        match self.client.call(request)? {
            Output::Image { png, info } => Ok((png, lighting.then_some(info))),
            Output::Json(_) => Err("the capture did not return an image".into()),
        }
    }
}

/// Calls the tool `name` with `args`, for the requests a command builds itself.
fn call_tool(client: &Client, name: &str, args: Value) -> Result<(), String> {
    let request = tools::request(name, args)?;
    client.call(request).map(drop).map_err(|error| format!("{name}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::options_args;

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
