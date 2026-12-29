//! The report of an audit: the markdown tables and the JSON.

use std::fmt::Write as _;

use super::gates::{DEFECT_SHARE, FLIP_SHARE};
use super::looks::{FLAWS, LIMITS, Looks, flawed};
use super::{ACCEPTED_LISTED, Cfg, Group, METRICS, Scored, Verdict};
use crate::debug::audit::nearest_rank;

fn json_row(out: &mut String, row: &Scored) {
    let value = serde_json::json!({
        "from": row.from, "to": row.to, "class": row.class.name(), "teleport": row.teleport,
        "verdict": row.verdict.name(), "ratio": row.ratio, "ratio_raw": row.ratio_raw,
        "auth_ratio": row.auth_ratio, "class_auth_ratio": row.class_auth_ratio,
        "metric": row.metric, "bone": row.bone, "peak": row.peak, "ref": row.reference,
        "body_step": row.body_step, "rel_step": row.rel_step, "rel_acc": row.rel_acc,
        "trans_step": row.tr_peak, "overshoot_rot": row.overshoot_rot, "overshoot_trans": row.overshoot_tr,
        "settle_ms": row.settle_ms, "unsettled": row.unsettled, "source_pop": row.source_pop,
        "reset_pop": row.reset_pop, "fail_global": row.fail_global, "cloth_peak": row.cloth_peak,
        "body_mean_peak": row.body_mean_peak, "body_max_peak": row.body_max_peak,
        "seed": row.seed, "frame": row.frame,
        "looks": row.looks.map(|[presented, source]| {
            let named = |looks: Looks| {
                FLAWS.iter().zip(looks).map(|(flaw, value)| ((*flaw).to_string(), value.into())).collect()
            };
            [presented, source].map(|looks| serde_json::Value::Object(named(looks)))
        })
    });
    let _ = write!(out, "{value}");
}

/// The flaws of the groups the game plays: how much of each the presentation shows next to the source, how many transitions show
/// too much, and the worst of them.
fn looks_table(md: &mut String, groups: &[Group]) {
    let _ = writeln!(
        md,
        "\nWhat looks wrong (`looks.rs` says what each flaw measures; presented / source; `flawed` is over the limit and more than half of the source's):\n\n\
        |group|flaw|limit|p50|p90|p99|max|flawed|worst|\n|---|---|---|---|---|---|---|---|---|"
    );
    for group in groups {
        let judged: Vec<(&Scored, [Looks; 2])> =
            group.rows.iter().filter(|row| !row.teleport).filter_map(|row| Some((row, row.looks?))).collect();
        if judged.is_empty() {
            continue;
        }
        for (flaw, name) in FLAWS.iter().enumerate() {
            let sorted = |side: usize| {
                let mut values: Vec<f32> = judged.iter().map(|(_, looks)| looks[side][flaw]).collect();
                values.sort_by(f32::total_cmp);
                values
            };
            let (presented, source) = (sorted(0), sorted(1));
            let at = |q: f64| format!("{:.2} / {:.2}", nearest_rank(&presented, q), nearest_rank(&source, q));
            let worst = judged.iter().max_by(|a, b| a.1[0][flaw].total_cmp(&b.1[0][flaw]));
            let _ = writeln!(
                md,
                "|{}|{name}|{}|{}|{}|{}|{}|{}|{}|",
                group.name,
                LIMITS[flaw],
                at(0.5),
                at(0.9),
                at(0.99),
                at(1.0),
                judged.iter().filter(|(_, looks)| flawed(looks, flaw)).count(),
                worst.map_or(String::new(), |(row, _)| format!(
                    "{} -> {} ({}, {})",
                    row.from, row.to, row.seed, row.frame
                ))
            );
        }
    }
}

pub(super) fn report(cfg: &Cfg, results: &[(bool, Vec<Group>)]) -> (String, String) {
    let mut json = String::new();
    let mut md = String::new();
    let mut header = serde_json::json!({
        "threshold": cfg.threshold, "reduction": cfg.reduction, "floors": cfg.floors,
        "window_frames": cfg.window, "play_ms": cfg.play_ms, "blend_frames": cfg.blend
    })
    .to_string();
    header.pop();
    json.push_str(&header);
    json.push_str(",\"modes\":[");
    let _ = writeln!(
        md,
        "# Transition audit\n\nratio = presented peak / max(p99.9 ordinary motion of the from/to clips, floor); floors {:?} ({}); \
        threshold {}x; window {} frames; forced play {} ms, blend {} frames.\n\n\
        Verdicts: `pass` ratio <= threshold; `reduced` the authoritative pose pops (ratio_auth > threshold) and the presentation is <= {}x of it; \
        `uncured` source pops and the presentation does not reduce it enough; `introduced` source within threshold, presentation above. \
        failing = uncured + introduced. `teleports` counts transitions whose body the source puts more than {} units away in one frame (its position is not judged there; the layer follows at once).\n",
        cfg.floors,
        METRICS[..4].join("/"),
        cfg.threshold,
        cfg.window,
        cfg.play_ms,
        cfg.blend,
        cfg.reduction,
        cfg.teleport
    );
    for (mode_index, (smooth, groups)) in results.iter().enumerate() {
        if mode_index > 0 {
            json.push(',');
        }
        let mode = if *smooth { "on" } else { "off" };
        let _ = write!(json, "{{\"smooth_transitions\":\"{mode}\",\"groups\":[");
        let _ = writeln!(
            md,
            "## smooth_transitions={mode}\n\n|group|transitions|teleports|pass|reduced|uncured|introduced|failing|failing vs global|ratio p50|p90|p99|max|auth p50|auth max|reduction x p50|unsettled|missing|source pops|reset pops|settle ms p50|p99|max|\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"
        );
        for (group_index, group) in groups.iter().enumerate() {
            if group_index > 0 {
                json.push(',');
            }
            let sorted = |f: fn(&Scored) -> f32| {
                let mut v: Vec<f32> = group.rows.iter().map(f).collect();
                v.sort_by(f32::total_cmp);
                v
            };
            let (ratios, auths) = (sorted(|r| r.ratio), sorted(|r| r.auth_ratio));
            let mut worst: Vec<&Scored> = group.rows.iter().collect();
            worst.sort_by(|a, b| b.ratio.total_cmp(&a.ratio));
            worst.truncate(20);
            let unsettled = group.rows.iter().filter(|r| r.unsettled).count();
            let (source_pops, reset_pops) =
                (group.rows.iter().filter(|r| r.source_pop).count(), group.rows.iter().filter(|r| r.reset_pop).count());
            let failing_global = group.rows.iter().filter(|r| r.fail_global).count();
            let settles = sorted(|r| r.settle_ms);
            let mut reductions: Vec<f32> = group
                .rows
                .iter()
                .filter(|r| r.auth_ratio > cfg.threshold && r.ratio > 0.0)
                .map(|r| r.auth_ratio / r.ratio)
                .collect();
            reductions.sort_by(f32::total_cmp);
            let teleports = group.rows.iter().filter(|r| r.teleport).count();
            let counts =
                [Verdict::Pass, Verdict::Reduced, Verdict::Uncured, Verdict::Introduced].map(|v| group.count(v));
            let mut group_json = serde_json::json!({
                "name": group.name, "transitions": group.rows.len(), "designated": group.designated,
                "missing": group.missing, "teleports": teleports, "pass": counts[0], "reduced": counts[1],
                "uncured": counts[2], "introduced": counts[3], "failing": group.failing(),
                "failing_global": failing_global, "unsettled": unsettled, "source_pops": source_pops,
                "reset_pops": reset_pops, "settle_p50": nearest_rank(&settles, 0.5),
                "settle_p99": nearest_rank(&settles, 0.99), "settle_max": nearest_rank(&settles, 1.0),
                "ratio_p50": nearest_rank(&ratios, 0.5), "ratio_p90": nearest_rank(&ratios, 0.9),
                "ratio_p99": nearest_rank(&ratios, 0.99), "ratio_max": nearest_rank(&ratios, 1.0),
                "auth_ratio_p50": nearest_rank(&auths, 0.5), "auth_ratio_max": nearest_rank(&auths, 1.0),
                "reduction_p50": nearest_rank(&reductions, 0.5)
            })
            .to_string();
            group_json.pop();
            json.push_str(&group_json);
            json.push_str(",\"worst20\":[");
            let _ = writeln!(
                md,
                "|{}|{}|{}|{}|{}|{}|{}|{}|{}|{:.2}|{:.2}|{:.2}|{:.2}|{:.2}|{:.2}|{:.1}|{}|{}|{}|{}|{:.0}|{:.0}|{:.0}|",
                group.name,
                group.rows.len(),
                teleports,
                counts[0],
                counts[1],
                counts[2],
                counts[3],
                group.failing(),
                failing_global,
                nearest_rank(&ratios, 0.5),
                nearest_rank(&ratios, 0.9),
                nearest_rank(&ratios, 0.99),
                nearest_rank(&ratios, 1.0),
                nearest_rank(&auths, 0.5),
                nearest_rank(&auths, 1.0),
                nearest_rank(&reductions, 0.5),
                unsettled,
                group.missing,
                source_pops,
                reset_pops,
                nearest_rank(&settles, 0.5),
                nearest_rank(&settles, 0.99),
                nearest_rank(&settles, 1.0)
            );
            for (k, row) in worst.iter().enumerate() {
                if k > 0 {
                    json.push(',');
                }
                json_row(&mut json, row);
            }
            json.push(']');
            let classes = group.classes();
            let _ = write!(
                json,
                ",\"classes\":{{\"flip\":{},\"limit\":{},\"defect\":{},\"failing_teleports\":{}}}",
                classes[0], classes[1], classes[2], classes[3]
            );
            let _ = write!(
                json,
                ",\"gate\":\"{}\",\"gated\":{},\"accepted\":{}",
                group.gate.name(),
                group.gated().len(),
                group.rows.iter().filter(|row| row.accepted().is_some()).count()
            );
            if cfg.table {
                json.push_str(",\"table\":[");
                for (k, row) in group.rows.iter().enumerate() {
                    if k > 0 {
                        json.push(',');
                    }
                    json_row(&mut json, row);
                }
                json.push(']');
            }
            json.push('}');
        }
        json.push_str("]}");
        let _ = writeln!(
            md,
            "\nFailing transitions by class: `flip` the presented peak stays within {FLIP_SHARE}-{DEFECT_SHARE}x of the authoritative pop (a source pop, mostly an instance \
            teleport flipping a limb through pi, that the layer passes through and mode off shows with the same metric); `limit` reduced, but by less than {}x \
            (the cubic's limit); `defect` the layer adds more than {DEFECT_SHARE}x of the authoritative pop, or pops where the authoritative pose does not.\n\n\
            |group|gate|failing|flip|limit|defect|of which teleport|fail the gate|accepted|\n|---|---|---|---|---|---|---|---|---|",
            1.0 / cfg.reduction
        );
        for group in groups {
            let classes = group.classes();
            let _ = writeln!(
                md,
                "|{}|{}|{}|{}|{}|{}|{}|{}|{}|",
                group.name,
                group.gate.name(),
                group.failing(),
                classes[0],
                classes[1],
                classes[2],
                classes[3],
                group.gated().len(),
                group.rows.iter().filter(|row| row.accepted().is_some()).count()
            );
        }
        let _ = writeln!(
            md,
            "\nAccepted exceptions (see `Scored::accepted`; the reason is in the last column; listed, not hidden):\n\n\
            |group|from|to|bone|metric|ratio|raw ratio (no floor)|auth|body step|seed|frame|reason|\n|---|---|---|---|---|---|---|---|---|---|---|---|"
        );
        let mut listed = std::collections::BTreeMap::<(&str, &str), usize>::new();
        for group in groups {
            for (row, reason) in group.rows.iter().filter_map(|row| row.accepted().map(|reason| (row, reason))) {
                let count = listed.entry((group.name.as_str(), reason)).or_insert(0);
                *count += 1;
                if *count > ACCEPTED_LISTED {
                    continue;
                }
                let _ = writeln!(
                    md,
                    "|{}|{}|{}|{}|{}|{:.1}|{:.1}|{:.1}|{:.1}|{}|{}|{}|",
                    group.name,
                    row.from,
                    row.to,
                    row.bone,
                    row.metric,
                    row.ratio,
                    row.ratio_raw,
                    row.auth_ratio,
                    row.body_step,
                    row.seed,
                    row.frame,
                    reason
                );
            }
        }
        for ((group, reason), count) in listed.iter().filter(|(_, count)| **count > ACCEPTED_LISTED) {
            let _ = writeln!(
                md,
                "|{group}|... {} more rows of this reason ({count} in all; the JSON table has every row)||||||||||{reason}|",
                count - ACCEPTED_LISTED
            );
        }
        looks_table(&mut md, groups);
        let _ = writeln!(md, "\nWorst 20 per group (by presented ratio):\n");
        for group in groups {
            let mut worst: Vec<&Scored> = group.rows.iter().collect();
            worst.sort_by(|a, b| b.ratio.total_cmp(&a.ratio));
            let _ = writeln!(
                md,
                "### {} ({mode})\n\n|from|to|class|T|verdict|ratio|raw ratio (no floor)|auth|metric|bone|peak|ref|body step|settle ms|\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|",
                group.name
            );
            for row in worst.iter().take(20) {
                let _ = writeln!(
                    md,
                    "|{}|{}|{}|{}|{}|{:.1}|{:.1}|{:.1}|{}|{}|{:.4}|{:.4}|{:.1}|{:.0}|",
                    row.from,
                    row.to,
                    row.class.name(),
                    if row.teleport { "T" } else { "" },
                    row.verdict.name(),
                    row.ratio,
                    row.ratio_raw,
                    row.auth_ratio,
                    row.metric,
                    row.bone,
                    row.peak,
                    row.reference,
                    row.body_step,
                    row.settle_ms
                );
            }
            md.push('\n');
        }
        let _ = writeln!(
            md,
            "\nGarment reach and presented-body deviation (world units; ordinary play stays under {} for the garment): \
            transitions over the limit, then the worst 5 of each group.\n",
            cfg.cloth_limit
        );
        for group in groups {
            let over = group.rows.iter().filter(|row| row.cloth_peak > cfg.cloth_limit).count();
            let _ = writeln!(
                md,
                "### {} ({mode}): {over} of {} over the garment limit\n\n|from|to|T|cloth reach|body mean|body max|seed|frame|\n|---|---|---|---|---|---|---|---|",
                group.name,
                group.rows.len()
            );
            let mut worst: Vec<&Scored> = group.rows.iter().collect();
            worst.sort_by(|a, b| b.cloth_peak.total_cmp(&a.cloth_peak));
            for row in worst.iter().take(5) {
                let _ = writeln!(
                    md,
                    "|{}|{}|{}|{:.1}|{:.1}|{:.1}|{}|{}|",
                    row.from,
                    row.to,
                    if row.teleport { "T" } else { "" },
                    row.cloth_peak,
                    row.body_mean_peak,
                    row.body_max_peak,
                    row.seed,
                    row.frame
                );
            }
            worst.sort_by(|a, b| b.body_max_peak.total_cmp(&a.body_max_peak));
            for row in worst.iter().take(5) {
                let _ = writeln!(
                    md,
                    "|{}|{}|{}|{:.1}|{:.1}|{:.1}|{}|{} (by body)|",
                    row.from,
                    row.to,
                    if row.teleport { "T" } else { "" },
                    row.cloth_peak,
                    row.body_mean_peak,
                    row.body_max_peak,
                    row.seed,
                    row.frame
                );
            }
            md.push('\n');
        }
    }
    json.push_str("]}");
    (json, md)
}

#[cfg(test)]
mod tests {
    use super::super::Class;
    use super::*;

    #[test]
    fn row_json_escapes_names_and_preserves_nonfinite_values_as_null() {
        let row = Scored {
            from: "from\"\n".into(),
            to: "to\t".into(),
            class: Class::Blend,
            teleport: false,
            teleports: false,
            body_step: f32::NEG_INFINITY,
            looks: None,
            seed: 1,
            frame: 2,
            ratio: f32::NAN,
            rel_step: 0.0,
            rel_acc: 0.0,
            auth_ratio: f32::INFINITY,
            class_auth_ratio: 0.0,
            ratio_raw: 0.0,
            verdict: Verdict::Pass,
            metric: "metric",
            bone: "bone\"\u{0001}".into(),
            peak: 1.0,
            reference: 1.0,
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
        let mut output = String::new();
        json_row(&mut output, &row);
        let parsed: serde_json::Value = serde_json::from_str(&output).expect("valid JSON");
        assert_eq!(parsed["from"], row.from);
        assert_eq!(parsed["to"], row.to);
        assert_eq!(parsed["bone"], row.bone);
        assert!(parsed["ratio"].is_null());
        assert!(parsed["auth_ratio"].is_null());
        assert!(parsed["instance_step"].is_null());
        assert_eq!(parsed["peak"], 1.0);
    }
}
