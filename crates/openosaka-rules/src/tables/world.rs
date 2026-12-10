//! The world clock's start, the palettes of its time-of-day lighting and the fades that follow the hour.

use super::TableDefs;
use crate::read::{float_list, only_fields, required_number, required_strings, required_table};
use crate::registry;
use crate::vm::ScriptError;
use mlua::Table;

/// Palettes the lighting blends: dawn, noon, evening, night and the night of a sleeping actor.
pub const PALETTES: usize = 5;
/// Gate and material fades the world tick drives.
pub const FADES: usize = 6;

/// The world clock at construction (`0045af90`).
#[derive(Debug, Clone, Copy)]
pub struct WorldDef {
    /// The seconds of the day. Source: `0045af90` (`477d2000`).
    pub start_seconds: f32,
    /// The day-clock ratio. Source: `0045af90` (`42f00000`).
    pub start_ratio: f32,
}

/// Four colour vectors the lighting owners read. Source: the palettes of `00453e70`.
#[derive(Debug, Clone)]
pub struct PaletteDef {
    /// The palette's label.
    pub name: String,
    /// The vectors, four lanes each.
    pub vectors: [[f32; 4]; 4],
}

/// A scene gate and its two materials, faded by the hour. Source: gates `+20..+34` and material pairs `+38..+64` of the
/// world object, joined by name against a live run of the original.
#[derive(Debug, Clone)]
pub struct FadeDef {
    /// The gate owner's name.
    pub gate: String,
    /// The material names the fade colours.
    pub materials: [String; 2],
}

fn declared_twice(what: &str) -> ScriptError {
    ScriptError::invalid(format!("{what} is declared twice"))
}

pub(super) fn declare_world(defs: &mut TableDefs, prototype: &Table, what: &str) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted("world"), what)?;
    let start_seconds = required_number(prototype, "start_seconds", what)? as f32;
    let start_ratio = required_number(prototype, "start_ratio", what)? as f32;
    if !(0.0..86_400.0).contains(&start_seconds) {
        return Err(ScriptError::invalid(format!("{what}: `start_seconds` is not a second of the day")));
    }
    if !start_ratio.is_finite() || start_ratio < 0.0 {
        return Err(ScriptError::invalid(format!("{what}: `start_ratio` is not a rate")));
    }
    if defs.world.replace(WorldDef { start_seconds, start_ratio }).is_some() {
        return Err(declared_twice(what));
    }
    Ok(())
}

pub(super) fn declare_palette(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted("palette"), what)?;
    let list = required_table(prototype, "vectors", what)?;
    let mut vectors = [[0.0; 4]; 4];
    let rows = crate::read::tables(&list, what)?;
    if rows.len() != vectors.len() {
        return Err(ScriptError::invalid(format!(
            "{what}: a palette needs {} vectors, found {}",
            vectors.len(),
            rows.len()
        )));
    }
    for (vector, row) in vectors.iter_mut().zip(&rows) {
        *vector = float_list::<4>(row, "vectors", what)?;
        if vector.iter().any(|lane| !(0.0..=1.0).contains(lane)) {
            return Err(ScriptError::invalid(format!("{what}: a colour lane is not in 0..=1")));
        }
    }
    if defs.palettes.iter().any(|palette| palette.name == name) {
        return Err(declared_twice(what));
    }
    defs.palettes.push(PaletteDef { name: name.to_owned(), vectors });
    Ok(())
}

pub(super) fn declare_time_fade(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted("time_fade"), what)?;
    let materials = required_strings(prototype, "materials", what)?;
    let Ok(materials) = <[String; 2]>::try_from(materials) else {
        return Err(ScriptError::invalid(format!("{what}: a fade colours exactly two materials")));
    };
    if defs.fades.iter().any(|fade| fade.gate == name) {
        return Err(declared_twice(what));
    }
    defs.fades.push(FadeDef { gate: name.to_owned(), materials });
    Ok(())
}

impl TableDefs {
    /// Fails on a world without its start, without the five palettes or without the six fades the tick drives.
    pub(super) fn check_world(&self) -> Result<(), ScriptError> {
        let invalid = |message: String| Err(ScriptError::invalid(message));
        if self.world.is_none() {
            return invalid("the world is missing".to_owned());
        }
        if self.palettes.len() != PALETTES {
            return invalid(format!("{} palettes, the lighting blends {PALETTES}", self.palettes.len()));
        }
        if self.fades.len() != FADES {
            return invalid(format!("{} time fades, the world tick drives {FADES}", self.fades.len()));
        }
        // A material follows one fade: the scene takes the first slot that names it.
        let materials: Vec<&str> =
            self.fades.iter().flat_map(|fade| fade.materials.iter().map(String::as_str)).collect();
        for (at, material) in materials.iter().enumerate() {
            if materials[..at].contains(material) {
                return invalid(format!("the material `{material}` is faded by more than one slot"));
            }
        }
        Ok(())
    }
}
