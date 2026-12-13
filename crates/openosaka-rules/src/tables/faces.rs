//! Numbered face textures selected by animation tracks and face cues.

use super::TableDefs;
use crate::read::{only_fields, required_text, required_whole};
use crate::registry;
use crate::vm::ScriptError;
use mlua::Table;

/// A stable face selector slot and the logical texture it displays.
#[derive(Debug, Clone)]
pub struct FaceDef {
    /// Prototype identifier.
    pub name: String,
    /// One-based selector value, from 1 through 255.
    pub slot: u32,
    /// Logical texture name in the effective content.
    pub texture: String,
}

pub(super) fn declare_face(defs: &mut TableDefs, prototype: &Table, name: &str, what: &str) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted("face"), what)?;
    let slot = required_whole(prototype, "slot", 255, what)?;
    let texture = required_text(prototype, "texture", what)?;
    if slot == 0 || texture.is_empty() {
        return Err(ScriptError::invalid(format!("{what}: face slot must be nonzero and texture must not be empty")));
    }
    defs.faces.push(FaceDef { name: name.to_owned(), slot, texture });
    Ok(())
}

pub(super) fn check_faces(faces: &[FaceDef]) -> Result<(), ScriptError> {
    for (index, face) in faces.iter().enumerate() {
        if faces[..index].iter().any(|other| other.slot == face.slot) {
            return Err(ScriptError::invalid(format!("face slot {} is declared twice", face.slot)));
        }
        if face.slot <= 12 && face.name != format!("face_{}", face.slot) {
            return Err(ScriptError::invalid(format!("face slot {} is reserved for face_{}", face.slot, face.slot)));
        }
    }
    for slot in 1..=12 {
        let name = format!("face_{slot}");
        if !faces.iter().any(|face| face.name == name && face.slot == slot) {
            return Err(ScriptError::invalid(format!("required face {name} must keep slot {slot}")));
        }
    }
    Ok(())
}
