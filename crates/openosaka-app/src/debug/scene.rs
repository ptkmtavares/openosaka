//! The scenario of one script or action, written for `mod dev` and `debug audit jumps`: she stands up, does it, and the
//! world runs until she is idle again. A headless world measures how long that takes first, which also refuses a name
//! that does not exist.
use std::{path::Path, path::PathBuf};

use openosaka_config::Settings;
use serde_json::{Value, json};

use super::{
    client::Client,
    engine::Setup,
    world::{Run, STAND_UP, Start, call_tool, canvas_text, options_args},
};
use crate::debug_args::Canvas;

/// Updates she rests after it, a second of the game, so that a looped scene reads as separate takes.
const REST: u64 = 60;

/// What the scene plays.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Subject<'a> {
    /// A script of the rules, by key.
    Script(&'a str),
    /// A registry action or clip, and how long it runs when that is not up to the action.
    Action { name: &'a str, milliseconds: Option<u32> },
}

impl Subject<'_> {
    /// The call that queues it behind what she does.
    fn call(self) -> (&'static str, Value) {
        match self {
            Self::Script(script) => ("force_script", json!({ "script": script, "timing": "next" })),
            Self::Action { name, milliseconds } => {
                let params: Vec<String> = milliseconds.iter().map(|ms| format!("{ms}t")).collect();
                ("force_action", json!({ "action": name, "params": params, "timing": "next" }))
            }
        }
    }
}

/// The world a scene plays in.
pub(crate) struct Stage<'a> {
    pub(crate) seed: u32,
    pub(crate) canvas: Canvas,
    /// `config_set` options applied as the world starts.
    pub(crate) options: &'a [(String, String)],
    /// Items she is given before she starts.
    pub(crate) grant: &'a [String],
}

/// A written scene.
pub(crate) struct Scene {
    /// The scenario, as `play --scenario` and `debug run` read it.
    pub(crate) text: String,
    /// The updates before the script or action starts: what it takes her to stand up.
    pub(crate) lead: u64,
}

/// Writes the scene of `subject`, measured in a world of `settings` (their content and mods directories).
///
/// # Errors
/// The world cannot start, or it refuses a name: the message lists the valid ones.
pub(crate) fn scene(
    settings: &Settings,
    config: Option<PathBuf>,
    subject: Subject<'_>,
    stage: &Stage<'_>,
) -> Result<Scene, String> {
    let client = Client::start(Setup::new(settings, config)).map_err(|error| error.to_string())?;
    let mut run = Run::start(
        &client,
        &Start {
            command: "the scene",
            seed: stage.seed,
            canvas: stage.canvas,
            options: stage.options,
            scenario: &[],
            scenario_out: Path::new(""),
        },
    )?;
    call_tool(&client, "set_autonomy", json!({ "enabled": false }))?;
    for key in stage.grant {
        call_tool(&client, "item_grant", json!({ "key": key }))?;
    }
    call_tool(&client, "force_action", json!({ "action": "stand", "params": [STAND_UP] }))?;
    let lead = passes_until_idle(&mut run)?;
    let (tool, args) = subject.call();
    call_tool(&client, tool, args)?;
    let length = passes_until_idle(&mut run)?;
    Ok(Scene { text: written(subject, stage, lead, length), lead })
}

fn passes_until_idle(run: &mut Run<'_>) -> Result<u64, String> {
    let start = run.updates();
    run.run_until_idle()?;
    Ok(run.updates() - start)
}

/// The scenario lines: she stands for `lead` updates, then the subject runs for `length` and she rests.
fn written(subject: Subject<'_>, stage: &Stage<'_>, lead: u64, length: u64) -> String {
    let mut lines = vec![("world_start", json!({ "seed": stage.seed, "canvas": canvas_text(stage.canvas) }))];
    if !stage.options.is_empty() {
        lines.push(("config_set", options_args(stage.options)));
    }
    lines.push(("set_autonomy", json!({ "enabled": false })));
    lines.extend(stage.grant.iter().map(|key| ("item_grant", json!({ "key": key }))));
    lines.push(("force_action", json!({ "action": "stand", "params": [STAND_UP] })));
    lines.push(("world_step", json!({ "passes": lead })));
    lines.push(subject.call());
    lines.push(("world_step", json!({ "passes": length + REST })));
    lines.into_iter().map(|(tool, args)| format!("{}\n", json!({ "tool": tool, "args": args }))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debug::{live::Live, scenario};

    #[test]
    fn the_scene_of_a_script_or_an_action_is_a_scenario_a_window_loops() {
        let stage = Stage {
            seed: 7,
            canvas: Canvas::Small,
            options: &[("hirahira".into(), "true".into())],
            grant: &["milk".to_owned()],
        };
        for (subject, call) in [
            (Subject::Script("my:dance"), r#""script":"my:dance""#),
            (Subject::Action { name: "my:bow", milliseconds: Some(500) }, r#""action":"my:bow","params":["500t"]"#),
        ] {
            let text = written(subject, &stage, 40, 300);
            let tools: Vec<String> = scenario::parse(&text).unwrap().iter().map(|step| step.tool.clone()).collect();
            let force = if matches!(subject, Subject::Script(_)) { "force_script" } else { "force_action" };
            assert_eq!(
                tools,
                [
                    "world_start",
                    "config_set",
                    "set_autonomy",
                    "item_grant",
                    "force_action",
                    "world_step",
                    force,
                    "world_step"
                ],
                "{text}"
            );
            assert!(text.contains(call) && text.contains(r#""passes":360"#), "{text}");
            let live = Live::parse(&text, true).unwrap();
            assert_eq!((live.seed, live.resolution), (7, "small"));
        }
    }
}
