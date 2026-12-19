//! The gates of the transition and dress audits: a run on a smaller population than the standard one ends without a
//! failed gate. The standard run (20 seeds and the whole forced matrix for the transitions, 12 seeds for the dress) is
//! `openosaka debug audit`, which also writes the report files; run it before a release. These tests only judge.

use openosaka_runtime::debug::{DressAuditOptions, TransitionAuditOptions, dress_audit, transition_audit};

use crate::support::content;

/// Natural seeds of the transition gate: enough ordinary motion for the reference of every bone.
const TRANSITION_SEEDS: u32 = 4;
/// The gate drives one forced pair in this many; the forced matrix is most of the cost of the standard run.
const FORCED_STRIDE: usize = 8;
/// Natural seeds of the dress gate.
const DRESS_SEEDS: u32 = 3;

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT); heavy audit, see the module docs of the transition audit"]
fn the_transition_audit_gate_passes() {
    let options =
        TransitionAuditOptions { seeds: TRANSITION_SEEDS, forced_stride: FORCED_STRIDE, ..Default::default() };
    let output = transition_audit(content(), &options).unwrap();
    assert!(output.failures.is_empty(), "the audit gates failed:\n{}", output.failures.join("\n"));
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT); heavy audit, see the module docs of the dress audit"]
fn the_dress_audit_gate_passes() {
    let output = dress_audit(content(), &DressAuditOptions { seeds: DRESS_SEEDS, ..Default::default() }).unwrap();
    assert!(output.failures.is_empty(), "the audit gates failed:\n{}", output.failures.join("\n"));
}
