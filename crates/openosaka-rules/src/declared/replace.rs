//! Replacements: a key that another key takes the place of when a condition holds. Each is a prototype of its own, with
//! a `group` that says which replacements the simulation applies together: `second_supplier` is the one it applies.

use super::{Declared, SECOND_SUPPLIER, check_name};
use crate::read::{self, only_fields, required_text};
use crate::registry;
use crate::vm::ScriptError;
use mlua::{Function, Table};

/// A key that another key replaces when a condition holds; the replacement costs one draw.
#[derive(Debug, Clone)]
pub struct ReplaceDef {
    /// The key that is replaced.
    pub from: String,
    /// The replacement applies only while this returns true.
    pub when: Option<Function>,
    /// The key that takes its place.
    pub to: String,
}

impl Declared {
    pub(super) fn declare_replace(&mut self, prototype: &Table, name: &str, what: &str) -> Result<(), ScriptError> {
        only_fields(prototype, &registry::accepted("replace"), what)?;
        check_name(what, name, false)?;
        let group = required_text(prototype, "group", what)?;
        let from = required_text(prototype, "from", what)?;
        let to = required_text(prototype, "to", what)?;
        if from.is_empty() || to.is_empty() {
            return Err(ScriptError::invalid(format!("{what}: names an empty key")));
        }
        if group != SECOND_SUPPLIER {
            return Err(ScriptError::invalid(format!(
                "{what}: `group` is `{group}`, and the game applies the replacements of `{SECOND_SUPPLIER}` only"
            )));
        }
        let when = read::function(prototype, "when", what)?;
        self.replaces.push(ReplaceDef { from, when, to });
        Ok(())
    }

    /// The replacements in declaration order.
    pub(super) fn replaces(&self) -> &[ReplaceDef] {
        &self.replaces
    }
}
