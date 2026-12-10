//! Sound cues: the sound nodes, the scene elements in walker order and the cues the simulation raises.

use super::{REQUIRED_CUES, TableDefs};
use crate::read::{only_fields, required_text};
use crate::registry;
use crate::vm::ScriptError;
use mlua::Table;

fn declared_twice(what: &str) -> ScriptError {
    ScriptError::invalid(format!("{what} is declared twice"))
}

pub(super) fn declare_sound_cue(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted("sound_cue"), what)?;
    let cue = required_text(prototype, "cue", what)?;
    if defs.sound_cues.iter().any(|(base, _)| base == name) {
        return Err(declared_twice(what));
    }
    defs.sound_cues.push((name.to_owned(), cue));
    Ok(())
}

pub(super) fn declare_sound_element(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted("sound_element"), what)?;
    if !name.ends_with("_root") {
        return Err(ScriptError::invalid(format!("{what}: an element is named `<item>_root`")));
    }
    if defs.sound_elements.iter().any(|element| element == name) {
        return Err(declared_twice(what));
    }
    defs.sound_elements.push(name.to_owned());
    Ok(())
}

pub(super) fn declare_cue(defs: &mut TableDefs, prototype: &Table, name: &str, what: &str) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted("cue"), what)?;
    if !REQUIRED_CUES.contains(&name) {
        return Err(ScriptError::invalid(format!("{what}: the simulation raises no cue for `{name}`")));
    }
    let key = required_text(prototype, "key", what)?;
    if defs.cues.iter().any(|(event, _)| event == name) {
        return Err(declared_twice(what));
    }
    defs.cues.push((name.to_owned(), key));
    Ok(())
}
