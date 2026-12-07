//! Replacements: a key that another key takes the place of when a condition holds.

use super::{Declared, check_name};
use crate::read::{self, only_fields, required_text};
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
        only_fields(prototype, &["type", "name", "from", "to", "when"], what)?;
        check_name(what, name, false)?;
        let from = required_text(prototype, "from", what)?;
        let to = required_text(prototype, "to", what)?;
        if from.is_empty() || to.is_empty() {
            return Err(ScriptError::invalid(format!("{what}: names an empty key")));
        }
        let when = read::function(prototype, "when", what)?;
        self.replaces.entry(name.to_owned()).or_default().push(ReplaceDef { from, when, to });
        Ok(())
    }

    /// The replacements named `name`, in declaration order.
    pub(super) fn replaces(&self, name: &str) -> &[ReplaceDef] {
        self.replaces.get(name).map_or(&[], Vec::as_slice)
    }
}
