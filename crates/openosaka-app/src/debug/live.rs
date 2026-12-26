//! `play --scenario` and `debug record --scenario`: the calls of a scenario driving a world that is shown, so that what
//! `debug run` checks headless can be watched live or filmed.
//!
//! One world is shown, so the file starts with its only `world_start`. A `world_step` of N passes lets the world play
//! N ticks before the next call. Calls that draw or list (`frame_capture`, the menu and shadow tools, `list_*`,
//! `config_get`) and `world_stop` are left out, since the game is what is shown.
use std::{
    num::NonZeroU32,
    path::{Path, PathBuf},
    sync::Arc,
};

use openosaka_runtime::session::{Date, Director, DirectorError, Session};
use serde_json::Value;

use super::{
    engine::{self, Request},
    params::CanvasName,
    scenario::{self, Step},
    tools,
};

/// A scenario ready to drive a window: how its world starts, and the calls after that.
pub(crate) struct Live {
    /// The seed of `world_start`.
    pub(crate) seed: u32,
    /// The profile directory `world_start` names; `None` plays a fresh start and saves nothing.
    pub(crate) profile: Option<PathBuf>,
    /// The `display.resolution` of the canvas of `world_start` (800x600 when it names none).
    pub(crate) resolution: &'static str,
    /// The canvas of `world_start` (medium when it names none).
    pub(super) canvas: CanvasName,
    /// The time of day `world_start` names.
    pub(crate) start_time: Option<f32>,
    /// The calendar date of `world_start`: the one it names, or the debug worlds' fixed one.
    pub(crate) date: Date,
    steps: Arc<[Step]>,
    repeat: bool,
}

impl Live {
    /// Reads the scenario at `path`; `repeat` runs the calls after `world_start` again each time they end.
    ///
    /// # Errors
    /// The file cannot be read or parsed, or a window cannot play it.
    pub(crate) fn load(path: &Path, repeat: bool) -> Result<Self, String> {
        Self::from_steps(scenario::load(path)?, repeat).map_err(|error| format!("{}: {error}", path.display()))
    }

    /// [`load`](Self::load) of a scenario the program wrote itself.
    pub(super) fn parse(text: &str, repeat: bool) -> Result<Self, String> {
        Self::from_steps(scenario::parse(text)?, repeat)
    }

    fn from_steps(steps: Vec<Step>, repeat: bool) -> Result<Self, String> {
        let mut passes = false;
        let mut start = None;
        for (index, step) in steps.iter().enumerate() {
            let line = step.line;
            let request = match step.tool.as_str() {
                // A replay opens its recording when it is built.
                "world_replay" => {
                    return Err(format!("line {line}: a recording cannot be played here; use debug replay"));
                }
                _ => tools::request(&step.tool, step.args.clone()).map_err(|error| format!("line {line}: {error}"))?,
            };
            match request {
                Request::Start(request) if index == 0 && step.repeat == 1 => start = Some(request),
                Request::Start(_) => return Err(format!("line {line}: one world is shown, started once")),
                _ if index == 0 => break,
                Request::Step(count) => passes |= count > 0,
                Request::State | Request::Drain | Request::Commands(_) => {}
                _ if step.expect.is_empty() => {}
                _ => {
                    return Err(format!("line {line}: {} is left out here, so it cannot expect anything", step.tool));
                }
            }
        }
        let Some(start) = start else {
            return Err("the first call must be world_start".to_owned());
        };
        if repeat && !passes {
            return Err("--loop needs a world_step that passes time".to_owned());
        }
        let canvas = start.canvas.unwrap_or(CanvasName::Medium);
        Ok(Self {
            seed: start.seed,
            profile: start.profile,
            resolution: match canvas {
                CanvasName::Small => "small",
                CanvasName::Medium => "medium",
                CanvasName::Big => "big",
            },
            canvas,
            start_time: start.start_time,
            date: start.date.unwrap_or(Date::FIXED),
            steps: steps.into(),
            repeat,
        })
    }

    /// The director that plays the calls in a window's world. `echo` reports each call on stderr, and the end of the
    /// scenario.
    pub(crate) fn director(&self, echo: bool) -> Box<dyn Director> {
        Box::new(self.player(echo))
    }

    /// The same calls for a command that drives a world itself and stops with them: no window stays behind.
    pub(super) fn headless_director(&self) -> Box<dyn Director> {
        Box::new(self.player(false))
    }

    fn player(&self, echo: bool) -> Player {
        Player { steps: Arc::clone(&self.steps), repeat: self.repeat, next: 0, done: 0, stepping: false, echo }
    }
}

struct Player {
    steps: Arc<[Step]>,
    repeat: bool,
    /// The step to call, and how many of its calls have been made.
    next: usize,
    done: u32,
    /// Whether the last call was a `world_step` whose ticks the window has just played.
    stepping: bool,
    /// Whether someone who started a window on this scenario reads its calls as they are made.
    echo: bool,
}

impl Player {
    /// Checks the answer of the step's current call, reports it and moves to the next call.
    fn answered(&mut self, answer: Result<Value, String>) -> Result<(), DirectorError> {
        let step = &self.steps[self.next];
        if let Err(error) = answer.and_then(|answer| step.expect.check(&answer)) {
            return Err(DirectorError::new(format!("scenario line {} {} failed: {error}", step.line, step.tool)));
        }
        if self.echo {
            eprintln!("line {} {} ok", step.line, step.tool);
        }
        self.done += 1;
        if self.done >= step.repeat {
            self.done = 0;
            self.next += 1;
        }
        Ok(())
    }
}

impl Director for Player {
    fn direct(&mut self, session: &mut Session<'_>) -> Result<Option<NonZeroU32>, DirectorError> {
        if std::mem::take(&mut self.stepping) {
            let answer = engine::step_answer(session);
            self.answered(Ok(answer))?;
        }
        loop {
            let Some(step) = self.steps.get(self.next) else {
                if !self.repeat {
                    if self.echo {
                        eprintln!("the scenario is over; the game goes on until the window closes");
                    }
                    return Ok(None);
                }
                self.next = 1;
                continue;
            };
            let request = tools::request(&step.tool, step.args.clone()).map_err(DirectorError::new)?;
            let answer = match request {
                // The world the window built is the one `world_start` asked for.
                Request::Start(_) => Ok(engine::start_answer(session.state().seed, session)),
                Request::Step(passes) => match NonZeroU32::new(passes) {
                    Some(passes) => {
                        self.stepping = true;
                        return Ok(Some(passes));
                    }
                    None => Ok(engine::step_answer(session)),
                },
                Request::State => Ok(engine::state_answer(session)),
                Request::Drain => Ok(engine::drain_answer(session)),
                Request::Commands(build) => engine::apply(session, build),
                _ => {
                    eprintln!("line {} {} left out: it shows nothing of the game", step.line, step.tool);
                    self.done = 0;
                    self.next += 1;
                    continue;
                }
            };
            self.answered(answer)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(text: &str, repeat: bool) -> Result<Live, String> {
        Live::from_steps(scenario::parse(text).unwrap(), repeat)
    }

    #[test]
    fn the_world_starts_as_the_first_call_says() {
        let live = load(r#"{"tool":"world_start","args":{"seed":7,"canvas":"big","start_time":100}}"#, false).unwrap();
        assert_eq!((live.seed, live.resolution, live.start_time, live.profile), (7, "big", Some(100.0), None));
    }

    #[test]
    fn scenarios_a_window_cannot_play_are_refused() {
        let start = r#"{"tool":"world_start","args":{"seed":7}}"#;
        for (calls, repeat, needle) in [
            (r#"{"tool":"world_state"}"#.to_owned(), false, "first call must be world_start"),
            (format!("{start}\n{start}"), false, "line 2: one world is shown"),
            (format!("{start}\n{{\"tool\":\"world_replay\",\"args\":{{\"bundle\":\"x\"}}}}"), false, "recording"),
            (format!("{start}\n{{\"tool\":\"frame_capture\",\"expect\":{{}}}}"), false, "cannot expect"),
            (start.to_owned(), true, "--loop needs a world_step"),
        ] {
            let error = load(&calls, repeat).err().unwrap();
            assert!(error.contains(needle), "{calls}: {error}");
        }
    }
}
