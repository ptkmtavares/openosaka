//! The gates of the transition and dress audits: the standard runs end without a failed gate. The report files of a run
//! come from `openosaka debug audit`; these tests only judge.

use openosaka_runtime::debug::{DressAuditOptions, TransitionAuditOptions, dress_audit, transition_audit};

use crate::support::content;

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT); heavy audit, see the module docs of the transition audit"]
fn the_transition_audit_gate_passes() {
    let output = transition_audit(content(), &TransitionAuditOptions::default()).unwrap();
    assert!(output.failures.is_empty(), "the audit gates failed:\n{}", output.failures.join("\n"));
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT); heavy audit, see the module docs of the dress audit"]
fn the_dress_audit_gate_passes() {
    let output = dress_audit(content(), &DressAuditOptions::default()).unwrap();
    assert!(output.failures.is_empty(), "the audit gates failed:\n{}", output.failures.join("\n"));
}
