//! Command names: the words a script queues (`a.emit`, `a.cue`, `a.at_origin`, `a.rolled`), declared once so every command
//! queued under a name shares one allocation and the set of shared names is the declared one, whatever a script asks for.

use super::{Declared, check_name};
use crate::read::only_fields;
use crate::registry;
use crate::vm::ScriptError;
use mlua::Table;
use std::sync::Arc;

impl Declared {
    pub(super) fn declare_command(&mut self, prototype: &Table, name: &str, what: &str) -> Result<(), ScriptError> {
        only_fields(prototype, &registry::accepted("command"), what)?;
        check_name(what, name, true)?;
        self.commands.insert(Arc::from(name));
        Ok(())
    }

    /// The declared command name spelled `text`, or `None` for a word no rule declares.
    pub(super) fn command(&self, text: &str) -> Option<&Arc<str>> {
        self.commands.get(text)
    }

    /// Every declared command name.
    #[cfg(test)]
    pub(super) fn commands(&self) -> impl Iterator<Item = &str> {
        self.commands.iter().map(|name| &**name)
    }
}
