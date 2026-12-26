//! Transition, dress and fit audits driven by `openosaka debug audit`.

use std::sync::LazyLock;

use openosaka_sim::{Tables, registry::Entry};

mod audit;
mod dress_audit;
mod fit_audit;
mod transition_audit;

pub use audit::{AuditError, AuditOutput, DressAuditOptions, TransitionAuditOptions, dress_audit, transition_audit};
pub use fit_audit::{FitAuditOptions, fit_audit};

/// The rows of the ruleset the audits build their worlds with: their pair lists and gates are written for the original's
/// registry, which the built-in rules declare.
fn builtin_tables() -> &'static Tables<'static> {
    static TABLES: LazyLock<Tables<'static>> = LazyLock::new(|| Tables::of(openosaka_rules::Ruleset::builtin()));
    &TABLES
}

/// The entry a controller index names in a world of the audits: the original layer's, then the hidden clips.
fn played_entry(index: usize) -> Option<&'static Entry<'static>> {
    let tables = builtin_tables();
    tables.base_entries().iter().chain(tables.hidden_entries()).nth(index)
}

/// The registry of the original layer under the built-in rules, in registry order.
fn builtin_entries() -> &'static [Entry<'static>] {
    builtin_tables().base_entries()
}
