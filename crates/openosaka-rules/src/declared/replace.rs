//! Replacements: a key that another key takes the place of when a condition holds. Each is a prototype of its own, with
//! a `group` that says which replacements the simulation applies together: `second_supplier` is the one it applies.

use super::{Declaration, Declared, SECOND_SUPPLIER, check_name, rule_function};
use crate::read::{only_fields, required_text};
use crate::registry;
use crate::stage::Prototype;
use crate::vm::{RuleFunction, ScriptError};

/// A key that another key replaces when a condition holds; the replacement costs one draw.
#[derive(Debug, Clone)]
pub struct ReplaceDef {
    /// The `replace` prototype.
    pub declaration: Declaration,
    /// The key that is replaced.
    pub from: String,
    /// The replacement applies only while this returns true.
    pub when: Option<RuleFunction>,
    /// The key that takes its place.
    pub to: String,
}

impl Declared {
    pub(super) fn declare_replace(
        &mut self,
        prototype: &Prototype,
        declaration: Declaration,
        what: &str,
    ) -> Result<(), ScriptError> {
        let table = &prototype.table;
        only_fields(table, &registry::accepted("replace"), what)?;
        check_name(what, &prototype.name, false)?;
        let group = required_text(table, "group", what)?;
        let from = required_text(table, "from", what)?;
        let to = required_text(table, "to", what)?;
        if from.is_empty() || to.is_empty() {
            return Err(ScriptError::invalid(format!("{what}: names an empty key")));
        }
        if group != SECOND_SUPPLIER {
            return Err(ScriptError::invalid(format!(
                "{what}: `group` is `{group}`, and the game applies the replacements of `{SECOND_SUPPLIER}` only"
            )));
        }
        let when = rule_function(prototype, "when", what)?;
        self.replaces.push(ReplaceDef { declaration, from, when, to });
        Ok(())
    }

    /// The replacements in declaration order.
    pub(super) fn replaces(&self) -> &[ReplaceDef] {
        &self.replaces
    }
}
