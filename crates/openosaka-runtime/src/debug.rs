//! Transition and dress audits driven by `openosaka debug audit`.

use std::sync::LazyLock;

use openosaka_rules::Ruleset;
use openosaka_sim::{Tables, registry::Entry};

mod audit;
mod dress_audit;
mod transition_audit;

pub use audit::{AuditError, AuditOutput, DressAuditOptions, TransitionAuditOptions, dress_audit, transition_audit};

/// The rows of the built-in rules, which the audits work on: their pair lists and gates are written for the original's
/// registry, not for a session's ruleset.
fn builtin_tables() -> &'static Tables<'static> {
    static TABLES: LazyLock<Tables<'static>> = LazyLock::new(|| Tables::of(Ruleset::builtin()));
    &TABLES
}

/// The registry of the original layer under the built-in rules, in registry order.
fn builtin_entries() -> &'static [Entry<'static>] {
    builtin_tables().base_entries()
}
