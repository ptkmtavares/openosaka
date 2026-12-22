//! `reaction`: a script the actor runs after an event of the world, once what she is doing is over.

use super::{Declared, rule_function};
use crate::event::{self, EventSelector};
use crate::read::{only_fields, required_text};
use crate::registry;
use crate::stage::Prototype;
use crate::vm::{RuleFunction, ScriptError};

/// One reaction.
#[derive(Debug, Clone)]
pub struct ReactionDef {
    /// Qualified identity, `<mod>:<slug>`.
    pub name: String,
    /// The event waited for.
    pub selector: EventSelector,
    /// The key of the script to run.
    pub script: String,
    /// Read when she is about to queue the script: a false answer drops the reaction.
    pub when: Option<RuleFunction>,
}

impl Declared {
    /// The reactions in declaration order.
    pub(super) fn reactions(&self) -> &[ReactionDef] {
        &self.reactions
    }

    pub(super) fn declare_reaction(&mut self, prototype: &Prototype, what: &str) -> Result<(), ScriptError> {
        only_fields(&prototype.table, &registry::accepted("reaction"), what)?;
        let trigger = required_text(&prototype.table, "trigger", what)?;
        let Some(selector) = event::read(&prototype.table, &trigger, &["script", "when"], what)? else {
            return Err(ScriptError::invalid(format!("{what}: unknown reaction trigger `{trigger}`")));
        };
        self.reactions.push(ReactionDef {
            name: prototype.name.clone(),
            selector,
            script: required_text(&prototype.table, "script", what)?,
            when: rule_function(prototype, "when", what)?,
        });
        Ok(())
    }
}
