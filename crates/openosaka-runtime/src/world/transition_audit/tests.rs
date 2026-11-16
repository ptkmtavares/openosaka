//! The transition audit's tests: the gate (tier 2), and the option lists, the rotation helpers, the script pairs and the
//! accepted exceptions (tier 1).

use openosaka_core::math::length;
use openosaka_sim::action::{Command, Params};
use openosaka_sim::registry::ENTRIES;

use super::gates::{
    ARRIVAL_MAX_INSTANCE_STEP, ARRIVAL_MAX_RATIO, ARRIVAL_REASON, BED_ENTRY_MAX_VS_AUTH, BED_ENTRY_REASON, GLIDE_BONE,
    GLIDE_MAX_RATIO, GLIDE_PAIRS, GLIDE_REASON, TELEPORT_REASON,
};
use super::sequence::script_pairs;
use super::trace::{rel_vec, rot3, unit_scale};
use super::{Class, Hist, POSITION_FLOOR, Scored, Script, Verdict, switch_list};
use crate::world::audit::TransitionAuditOptions;

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT); heavy audit, see module docs"]
fn transition_audit() {
    let output =
        crate::world::audit::transition_audit(crate::world::tests::content(), &TransitionAuditOptions::default())
            .unwrap();
    crate::world::audit::finish("openosaka-transition-audit", &output);
}

#[test]
fn mode_lists_take_on_and_off_only() {
    assert_eq!(switch_list("modes", "off,on").unwrap(), [false, true]);
    assert_eq!(switch_list("modes", " on ").unwrap(), [true]);
    for bad in ["", "on,maybe", "none", "on,,off"] {
        let error = switch_list("modes", bad).unwrap_err().to_string();
        assert!(error.contains("`modes` must list on and/or off"), "{bad:?}: {error}");
    }
}

#[test]
fn rotation_vector_and_histogram_helpers() {
    let a = rot3(&unit_scale(&[0.0; 9]));
    let b = rot3(&unit_scale(&[0.0, 0.0, 0.0, 0.3, 0.0, 0.0, 1.0, 1.0, 1.0]));
    assert!((length(rel_vec(&a, &b)) - 0.3).abs() < 1e-5);
    assert!(length(rel_vec(&b, &b)) < 1e-6);
    let mut hist = Hist::new();
    for v in 1..=1000 {
        hist.add(v as f32 * 0.001);
    }
    let q = hist.quantile(0.999);
    assert!((0.999..1.2).contains(&q), "{q}");
}

#[test]
fn script_pairs_join_the_pose_bearing_commands_only() {
    let command = |name: &'static str| Command { name, params: Params::NONE };
    let script = Script {
        key: "test",
        commands: ["blend", "walk", "blend", "washHands00", "changeAcce", "washHands01", "wait"].map(command).to_vec(),
    };
    let named: Vec<(&str, &str)> =
        script_pairs(&script).into_iter().map(|(from, to)| (ENTRIES[from].action, ENTRIES[to].action)).collect();
    assert_eq!(named, [("walk", "washHands00"), ("washHands00", "washHands01"), ("washHands01", "wait")]);
}

#[test]
fn the_walk_arrival_exception_is_narrow() {
    let row = |from: &str, metric: &'static str, bone: &str, inst_step: f32| Scored {
        from: from.to_string(),
        to: "box00".to_string(),
        class: Class::Blend,
        teleport: false,
        inst_step,
        seed: 0,
        frame: 0,
        ratio: 2.0,
        rel_step: 0.0,
        rel_acc: 0.0,
        auth_ratio: 3.5,
        class_auth_ratio: 3.5,
        ratio_raw: 2.0,
        verdict: Verdict::Uncured,
        metric,
        bone: bone.to_string(),
        peak: 0.0,
        reference: 0.0,
        tr_peak: 0.0,
        overshoot_rot: 0.0,
        overshoot_tr: 0.0,
        settle_ms: 0.0,
        unsettled: false,
        source_pop: false,
        reset_pop: false,
        fail_global: false,
        cloth_peak: 0.0,
        body_mean_peak: 0.0,
        body_max_peak: 0.0,
    };
    assert_eq!(row("walk", "pos_acc", "ashiL1", 3.2).accepted(), Some(ARRIVAL_REASON));
    assert_eq!(row("walk", "pos_acc", "etonaBraceletL", 3.2).accepted(), Some(ARRIVAL_REASON));
    assert_eq!(row("stand", "pos_acc", "ashiR2", 2.46).accepted(), Some(ARRIVAL_REASON));
    assert_eq!(row("walk", "pos_acc", "ashiL1", 0.5).accepted(), None, "no instance step: not this artifact");
    let teleport = |to: &str, metric: &'static str, bone: &str, inst_step: f32| {
        let mut r = row("walk", metric, bone, inst_step);
        r.to = to.to_string();
        r
    };
    assert_eq!(
        teleport("doorOut00", "pos_acc", "ashiL1", 369.0).accepted(),
        Some(TELEPORT_REASON),
        "a door exit is cut"
    );
    assert_eq!(
        teleport("doorOut00", "rot_acc", "udeR1", 369.0).accepted(),
        Some(TELEPORT_REASON),
        "any bone and metric"
    );
    assert_eq!(teleport("teleporter00", "rot_acc", "udeR2", 236.0).accepted(), Some(TELEPORT_REASON), "the teleporter");
    assert_eq!(
        teleport("sleepIn", "rot_acc", "osaka2002", 325.0).accepted(),
        None,
        "the bed is no teleport: judged as before"
    );
    assert_eq!(teleport("chairDown00", "rot_acc", "osaka2002", 289.0).accepted(), None, "nor is a chair");
    let mut off_stage = teleport("doorIn00", "pos_acc", "nenekoBoneRe", 0.0);
    off_stage.tr_peak = 2993.0;
    assert_eq!(off_stage.accepted(), Some(TELEPORT_REASON), "koshi out of the room with the instance in place");
    let mut lagging = teleport("doorOut00", "rot_acc", "udeR1", 369.0);
    lagging.ratio = 4.0 * lagging.class_auth_ratio;
    assert_eq!(lagging.accepted(), None, "a presentation far above the source pop is not the cut");
    assert_eq!(
        teleport("doorOut00", "rot_acc", "udeR1", 90.0).accepted(),
        None,
        "a step below room size is not a relocation"
    );
    // The handoff exception names no bone: every bone under koshi shows the same kick and the arg-max bone varies. Anything else
    // about it stays narrow: the metric, the source clip, the instance step range (above the position floor, below a relocation)
    // and the ratio cap.
    for bone in ["ashiL1", "etonaWing", "etonaKubiwa", "DynamicsBone", "kata_L"] {
        assert_eq!(row("walk", "pos_acc", bone, 3.2).accepted(), Some(ARRIVAL_REASON), "any bone: {bone}");
        assert_eq!(row("stand", "pos_acc", bone, 3.2).accepted(), Some(ARRIVAL_REASON), "a stand source: {bone}");
        for metric in ["pos_step", "rot_step", "rot_acc"] {
            assert_eq!(row("walk", metric, bone, 3.2).accepted(), None, "another metric {metric}: {bone}");
        }
        for source in ["wait", "teijin00", "sleepOut09"] {
            assert_eq!(row(source, "pos_acc", bone, 3.2).accepted(), None, "another source {source}: {bone}");
        }
        for step in [0.0, POSITION_FLOOR, ARRIVAL_MAX_INSTANCE_STEP, 2.0 * ARRIVAL_MAX_INSTANCE_STEP] {
            assert_eq!(
                row("walk", "pos_acc", bone, step).accepted(),
                None,
                "instance step {step} is outside the range: {bone}"
            );
        }
        let mut big = row("walk", "pos_acc", bone, 3.2);
        big.ratio = ARRIVAL_MAX_RATIO + 0.01;
        assert_eq!(big.accepted(), None, "a ratio over the cap is a new kind of row: {bone}");
    }
    let mut big = row("walk", "pos_acc", "ashiL1", 3.2);
    big.ratio = 2.0 * ARRIVAL_MAX_RATIO;
    assert_eq!(big.accepted(), None, "a larger ratio than observed is a new kind of row");
    let mut passing = row("walk", "pos_acc", "ashiL1", 3.2);
    passing.verdict = Verdict::Reduced;
    assert_eq!(passing.accepted(), None, "only failing rows are exceptions");
    // The glide pairs are data. Their rows are tested before the handoff rule, so they keep the glide reason at any instance step;
    // the narrowness checks use an instance step of 0, where the handoff rule cannot take the row.
    let glide = |to: &str, metric: &'static str, bone: &str, ratio: f32, inst_step: f32| {
        let mut r = row("walk", metric, bone, inst_step);
        r.to = to.to_string();
        r.ratio = ratio;
        r
    };
    for (to, ratio) in
        [("furo01", 1.73), ("furo01", 1.97), ("furo01", 2.45), ("otama01", 2.10), ("otama01", GLIDE_MAX_RATIO)]
    {
        for step in [0.0, 6.5, 19.7] {
            assert_eq!(
                glide(to, "pos_acc", GLIDE_BONE, ratio, step).accepted(),
                Some(GLIDE_REASON),
                "walk -> {to} ratio {ratio} step {step}"
            );
        }
    }
    for (from, to) in GLIDE_PAIRS {
        assert!(
            [from, to].iter().all(|name| ENTRIES.iter().any(|entry| entry.action == *name)),
            "{from} -> {to}: a pair of GLIDE_PAIRS that is no action of the table"
        );
    }
    for to in ["furo02", "otama00", "box00", "furo00"] {
        assert_eq!(glide(to, "pos_acc", GLIDE_BONE, 2.1, 0.0).accepted(), None, "an unlisted pair walk -> {to}");
    }
    let mut stand = glide("otama01", "pos_acc", GLIDE_BONE, 2.1, 0.0);
    stand.from = "stand".to_string();
    assert_eq!(stand.accepted(), None, "another source");
    assert_eq!(glide("otama01", "pos_acc", "etonaWing", 2.1, 0.0).accepted(), None, "another bone");
    assert_eq!(glide("otama01", "pos_step", GLIDE_BONE, 2.1, 0.0).accepted(), None, "another metric");
    assert_eq!(
        glide("otama01", "pos_acc", GLIDE_BONE, GLIDE_MAX_RATIO + 0.01, 0.0).accepted(),
        None,
        "a larger overshoot than observed is a new kind of row"
    );
    let mut bed = row("bodyVacRelease00", "pos_acc", "teL_e", 368.5);
    bed.to = "sleep03".to_string();
    bed.ratio = 70.5;
    bed.class_auth_ratio = 51.1;
    assert_eq!(bed.accepted(), Some(BED_ENTRY_REASON));
    bed.to = "sleepUp00".to_string();
    assert_eq!(bed.accepted(), Some(BED_ENTRY_REASON), "the three sleep targets");
    bed.to = "stand".to_string();
    assert_eq!(bed.accepted(), None, "another pair");
    bed.to = "sleep03".to_string();
    bed.bone = "kata_L".to_string();
    assert_eq!(bed.accepted(), None, "another bone");
    bed.bone = "teL_e".to_string();
    bed.ratio = 2.0 * BED_ENTRY_MAX_VS_AUTH * bed.class_auth_ratio;
    assert_eq!(bed.accepted(), None, "a larger excess than observed is a new kind of row");
}
