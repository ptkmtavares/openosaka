//! The rules whose condition is read after every update: `decor_visibility`, under which a room decoration of a mod is
//! shown (its name is the decoration's id, `<mod>:<slug>`), `ambience`, under which a sound of a mod plays over and
//! over, and `wind`, under which a mod's air moves her hair.

use super::{Declared, rule_function};
use crate::read::{number, only_fields, required_number, required_text};
use crate::registry;
use crate::stage::Prototype;
use crate::vm::{RuleFunction, ScriptError};

/// The condition of one decoration.
#[derive(Debug, Clone)]
pub struct DecorCondition {
    /// The decoration, `<mod>:<slug>`.
    pub name: String,
    /// The decoration is shown while this returns true. It takes the facts and draws nothing from the game.
    pub when: RuleFunction,
}

/// A sound that plays in a loop.
#[derive(Debug, Clone)]
pub struct AmbienceDef {
    /// `<mod>:<slug>`.
    pub name: String,
    /// The `sounds/` member that plays.
    pub sound: String,
    /// The milliseconds it takes to rise from nothing and to sink back; zero starts and stops it at once.
    pub fade: u32,
    /// It plays while this returns true; always when there is none. It takes the facts and draws nothing from the game.
    pub when: Option<RuleFunction>,
}

/// Air that blows on her hair.
#[derive(Debug, Clone)]
pub struct WindDef {
    /// `<mod>:<slug>`.
    pub name: String,
    /// The room point a stream like the fan's starts from; `None` blows the same everywhere.
    pub origin: Option<[f32; 3]>,
    /// The unit direction it blows toward, level with the floor.
    pub direction: [f32; 3],
    /// From 0 to 1.
    pub strength: f32,
    /// It blows while this returns true; always when there is none. It takes the facts and draws nothing from the game.
    pub when: Option<RuleFunction>,
}

impl Declared {
    /// The winds in declaration order.
    pub(super) fn winds(&self) -> &[WindDef] {
        &self.winds
    }

    pub(super) fn declare_wind(&mut self, prototype: &Prototype, what: &str) -> Result<(), ScriptError> {
        /// The farthest from the middle of the room a stream may start, on each axis.
        const MAX_OFFSET: f64 = 1000.0;
        let table = &prototype.table;
        only_fields(table, &registry::accepted("wind"), what)?;
        let origin = match [number(table, "x", what)?, number(table, "y", what)?, number(table, "z", what)?] {
            [Some(x), Some(y), Some(z)] if [x, y, z].iter().all(|value| value.abs() <= MAX_OFFSET) => {
                Some([x as f32, y as f32, z as f32])
            }
            [None, None, None] => None,
            _ => {
                return Err(ScriptError::invalid(format!(
                    "{what}: `x`, `y` and `z` go together, each within {MAX_OFFSET} room units"
                )));
            }
        };
        let yaw = required_number(table, "yaw", what)?;
        if !yaw.is_finite() {
            return Err(ScriptError::invalid(format!("{what}: `yaw` is not a number of degrees")));
        }
        let strength = number(table, "strength", what)?.unwrap_or(1.0);
        if !(0.0..=1.0).contains(&strength) {
            return Err(ScriptError::invalid(format!("{what}: `strength` is {strength}, from 0 to 1")));
        }
        let (sin, cos) = (yaw as f32).to_radians().sin_cos();
        self.winds.push(WindDef {
            name: prototype.name.clone(),
            origin,
            direction: [sin, 0.0, cos],
            strength: strength as f32,
            when: rule_function(prototype, "when", what)?,
        });
        Ok(())
    }

    /// The loops in declaration order.
    pub(super) fn ambiences(&self) -> &[AmbienceDef] {
        &self.ambiences
    }

    pub(super) fn declare_ambience(&mut self, prototype: &Prototype, what: &str) -> Result<(), ScriptError> {
        /// The longest a loop may take to rise or sink, in milliseconds.
        const MAX_FADE: f64 = 60_000.0;
        only_fields(&prototype.table, &registry::accepted("ambience"), what)?;
        let fade = number(&prototype.table, "fade", what)?.unwrap_or(0.0);
        if !(0.0..=MAX_FADE).contains(&fade) {
            return Err(ScriptError::invalid(format!("{what}: `fade` is {fade}, from 0 to {MAX_FADE} milliseconds")));
        }
        self.ambiences.push(AmbienceDef {
            name: prototype.name.clone(),
            sound: required_text(&prototype.table, "sound", what)?,
            fade: fade as u32,
            when: rule_function(prototype, "when", what)?,
        });
        Ok(())
    }

    /// The conditions of room decorations in declaration order.
    pub(super) fn decor_conditions(&self) -> &[DecorCondition] {
        &self.decor
    }

    pub(super) fn declare_decor_visibility(&mut self, prototype: &Prototype, what: &str) -> Result<(), ScriptError> {
        only_fields(&prototype.table, &registry::accepted("decor_visibility"), what)?;
        let Some(when) = rule_function(prototype, "when", what)? else {
            return Err(ScriptError::invalid(format!("{what}: `when` is missing")));
        };
        if !prototype.name.contains(':') {
            return Err(ScriptError::invalid(format!("{what}: the name is not a decoration id, `<mod>:<slug>`")));
        }
        self.decor.push(DecorCondition { name: prototype.name.clone(), when });
        Ok(())
    }
}
