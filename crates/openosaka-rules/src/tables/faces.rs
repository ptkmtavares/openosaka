//! Numbered face textures selected by animation tracks and face cues.

use super::TableDefs;
use crate::read::{only_fields, required_text, whole};
use crate::registry;
use crate::vm::ScriptError;
use mlua::Table;

/// Last selector value a face can take.
const LAST_SLOT: u32 = 255;
/// First selector value past the twelve the content's clips select.
const FIRST_FREE_SLOT: u32 = 13;

/// A face selector slot and the logical texture it displays.
#[derive(Debug, Clone)]
pub struct FaceDef {
    /// Prototype identifier.
    pub name: String,
    /// One-based selector value, from 1 through 255.
    pub slot: u32,
    /// Whether the declaration states the slot. A clip track selects a face by number, so only such a slot is one.
    pub fixed: bool,
    /// Logical texture name in the effective content.
    pub texture: String,
}

pub(super) fn declare_face(defs: &mut TableDefs, prototype: &Table, name: &str, what: &str) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted("face"), what)?;
    let slot = whole(prototype, "slot", LAST_SLOT, what)?;
    let texture = required_text(prototype, "texture", what)?;
    if slot == Some(0) || texture.is_empty() {
        return Err(ScriptError::invalid(format!("{what}: face slot must be nonzero and texture must not be empty")));
    }
    // `assign_slots` numbers the faces without one once every declaration is read.
    defs.faces.push(FaceDef { name: name.to_owned(), slot: slot.unwrap_or_default(), fixed: slot.is_some(), texture });
    Ok(())
}

/// Gives each face that states no slot the first free one from 13, in declaration order, which is load order.
pub(super) fn assign_slots(faces: &mut [FaceDef]) -> Result<(), ScriptError> {
    let mut taken = [false; LAST_SLOT as usize + 1];
    for face in faces.iter().filter(|face| face.fixed) {
        taken[face.slot as usize] = true;
    }
    let mut free = (FIRST_FREE_SLOT..=LAST_SLOT).filter(|&slot| !taken[slot as usize]);
    for face in faces.iter_mut().filter(|face| !face.fixed) {
        face.slot = free.next().ok_or_else(|| {
            ScriptError::invalid(format!(
                "face `{}`: no slot from {FIRST_FREE_SLOT} to {LAST_SLOT} is free for it",
                face.name
            ))
        })?;
    }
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
