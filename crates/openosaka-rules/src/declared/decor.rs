//! The rules whose condition is read after every update: `decor_visibility`, under which a room decoration of a mod is
//! shown (its name is the decoration's id, `<mod>:<slug>`), and `ambience`, under which a sound of a mod plays over and
//! over.

use super::{Declared, rule_function};
use crate::read::{only_fields, required_text};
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
    /// It plays while this returns true; always when there is none. It takes the facts and draws nothing from the game.
    pub when: Option<RuleFunction>,
}

impl Declared {
    /// The loops in declaration order.
    pub(super) fn ambiences(&self) -> &[AmbienceDef] {
        &self.ambiences
    }

    pub(super) fn declare_ambience(&mut self, prototype: &Prototype, what: &str) -> Result<(), ScriptError> {
        only_fields(&prototype.table, &registry::accepted("ambience"), what)?;
        self.ambiences.push(AmbienceDef {
            name: prototype.name.clone(),
            sound: required_text(&prototype.table, "sound", what)?,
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
