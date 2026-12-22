//! The circles of the room floor the mods keep her walks around.

use super::TableDefs;
use crate::read::{only_fields, required_number, text};
use crate::registry;
use crate::vm::ScriptError;
use mlua::Table;

/// The widest circle: a wider one would cover the room.
const MAX_RADIUS: f64 = 200.0;
/// The farthest from the middle of the room a circle may stand, on each axis; the room is well inside it.
const MAX_OFFSET: f64 = 1000.0;

/// A circle of the floor a walk goes around.
#[derive(Debug, Clone)]
pub struct ObstacleDef {
    /// `<mod>:<slug>`.
    pub name: String,
    /// Room X and Z of its middle.
    pub center: [f32; 2],
    /// Its radius in room units.
    pub radius: f32,
    /// The room item that stands there: the circle is there while the room shows it. `None` is always there.
    pub item: Option<String>,
}

pub(super) fn declare_obstacle(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted("obstacle"), what)?;
    let within = |field, limit: f64| -> Result<f32, ScriptError> {
        let value = required_number(prototype, field, what)?;
        if value.abs() > limit {
            return Err(ScriptError::invalid(format!("{what}: `{field}` is {value}, beyond {limit} room units")));
        }
        Ok(value as f32)
    };
    let center = [within("x", MAX_OFFSET)?, within("z", MAX_OFFSET)?];
    let radius = within("radius", MAX_RADIUS)?;
    if radius < 1.0 {
        return Err(ScriptError::invalid(format!("{what}: `radius` is {radius}, at least 1 room unit is needed")));
    }
    defs.obstacles.push(ObstacleDef { name: name.to_owned(), center, radius, item: text(prototype, "item", what)? });
    Ok(())
}
