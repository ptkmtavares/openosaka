//! `decor_visibility`: the condition under which a room decoration of a mod is shown. The prototype's name is the
//! decoration's id, `<mod>:<slug>`.

use super::{Declared, rule_function};
use crate::read::only_fields;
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

impl Declared {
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
