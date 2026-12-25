//! The framings of the camera the scripts of mods show with `a.shot`.

use super::TableDefs;
use crate::read::{number, only_fields, required_number};
use crate::registry;
use crate::vm::ScriptError;
use mlua::Table;

/// The farthest from the middle of the room a shot may look, on each axis.
const MAX_OFFSET: f64 = 1000.0;
/// The height a shot that names none looks at: that of her middle, which the game's camera follows.
const DEFAULT_HEIGHT: f64 = 30.0;
/// The closest and widest framings: the game's own go from 800 to 2700. At 100 a picture is about 33 room units high in the
/// middle of the room, an eye and a mouth.
const ZOOM: [f64; 2] = [100.0, 2700.0];

/// A framing of the camera.
#[derive(Debug, Clone, PartialEq)]
pub struct CameraShotDef {
    /// `<mod>:<slug>`.
    pub name: String,
    /// The room X and Z it looks at; `None` follows her.
    pub spot: Option<[f32; 2]>,
    /// The height it looks at, in room units from the floor, or above her feet when it follows her.
    pub height: f32,
    /// How wide it frames: the camera's own scale, smaller being closer.
    pub zoom: f32,
}

pub(super) fn declare_camera_shot(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted("camera_shot"), what)?;
    let within = |field: &str, value: f64| -> Result<f32, ScriptError> {
        if value.abs() > MAX_OFFSET {
            return Err(ScriptError::invalid(format!("{what}: `{field}` is {value}, beyond {MAX_OFFSET} room units")));
        }
        Ok(value as f32)
    };
    let spot = match (number(prototype, "x", what)?, number(prototype, "z", what)?) {
        (Some(x), Some(z)) => Some([within("x", x)?, within("z", z)?]),
        (None, None) => None,
        _ => return Err(ScriptError::invalid(format!("{what}: `x` and `z` go together; without them it follows her"))),
    };
    let height = within("y", number(prototype, "y", what)?.unwrap_or(DEFAULT_HEIGHT))?;
    let zoom = required_number(prototype, "zoom", what)?;
    if !(ZOOM[0]..=ZOOM[1]).contains(&zoom) {
        return Err(ScriptError::invalid(format!("{what}: `zoom` is {zoom}, from {} to {}", ZOOM[0], ZOOM[1])));
    }
    defs.camera_shots.push(CameraShotDef { name: name.to_owned(), spot, height, zoom: zoom as f32 });
    Ok(())
}
