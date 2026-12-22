//! The durable counters of the mods.

use super::TableDefs;
use crate::read::{only_fields, required_whole, text};
use crate::registry;
use crate::vm::ScriptError;
use mlua::Table;
use openosaka_content::native_save::MAX_KEY;

/// The largest `max` of a counter: the largest whole number a script's command holds exactly.
const MAX_COUNT: u32 = 16_777_216;

/// When a counter goes back to 0 on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CounterReset {
    /// Only a script changes it.
    Never,
    /// When the actor wakes up.
    Wake,
    /// Once the calendar date is another than that of its last change.
    Day,
}

/// A number a mod's scripts count, which the save keeps.
#[derive(Debug, Clone)]
pub struct CounterDef {
    /// `<mod>:<slug>`.
    pub name: String,
    /// The most it holds.
    pub max: u32,
    /// When it goes back to 0.
    pub reset: CounterReset,
}

pub(super) fn declare_counter(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted("counter"), what)?;
    let max = required_whole(prototype, "max", MAX_COUNT, what)?;
    if max == 0 {
        return Err(ScriptError::invalid(format!("{what}: `max` is 0, and a counter counts to at least 1")));
    }
    let reset = match text(prototype, "reset", what)?.as_deref() {
        None | Some("never") => CounterReset::Never,
        Some("wake") => CounterReset::Wake,
        Some("day") => CounterReset::Day,
        Some(reset) => {
            return Err(ScriptError::invalid(format!("{what}: the reset `{reset}` is not never, wake or day")));
        }
    };
    if name.len() > MAX_KEY || !name.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(ScriptError::invalid(format!(
            "{what}: the name of a counter is at most {MAX_KEY} ASCII characters, as the save stores it"
        )));
    }
    defs.counters.push(CounterDef { name: name.to_owned(), max, reset });
    Ok(())
}
