//! The `events` of an action: what happens at frames of its clip while that action plays.
//!
//! Both families read the field: the plain tables keep the frames, which the assets check against the clip, and the
//! rules keep what each event does.

use crate::read::{function, only_fields, required_whole, table, tables, text};
use crate::vm::ScriptError;
use mlua::{Function, Table};

/// Most events one action has.
const MAX_EVENTS: usize = 256;

/// What an event does.
pub(crate) enum Play {
    /// Plays the manual `audio_event` of this name.
    Sound(String),
    /// Runs this function of the actor.
    Run(Function),
}

/// One entry of the `events` of `prototype`, which `what` names in errors.
pub(crate) fn events_of(prototype: &Table, what: &str) -> Result<Vec<(u32, Play)>, ScriptError> {
    let Some(list) = table(prototype, "events", what)? else { return Ok(Vec::new()) };
    let what = format!("{what}: `events`");
    let list = tables(&list, &what)?;
    if list.len() > MAX_EVENTS {
        return Err(ScriptError::invalid(format!("{what} holds at most {MAX_EVENTS}")));
    }
    list.iter()
        .map(|event| {
            only_fields(event, &["frame", "sound", "run"], &what)?;
            let frame = required_whole(event, "frame", u32::MAX, &what)?;
            if frame == 0 {
                return Err(ScriptError::invalid(format!("{what}: `frame` must be positive")));
            }
            match (text(event, "sound", &what)?, function(event, "run", &what)?) {
                (Some(sound), None) => Ok((frame, Play::Sound(sound))),
                (None, Some(run)) => Ok((frame, Play::Run(run))),
                _ => Err(ScriptError::invalid(format!("{what}: frame {frame} needs either `sound` or `run`"))),
            }
        })
        .collect()
}
