//! The report of an audit: the markdown tables and the JSON.

use std::fmt::Write as _;

use super::{ACCEPTED_LISTED, Cfg, Group, METRICS, Scored, Verdict};

fn quantile(sorted: &[f32], q: f64) -> f32 {
    if sorted.is_empty() { 0.0 } else { sorted[(((sorted.len() - 1) as f64) * q).round() as usize] }
}

fn json_row(out: &mut String, row: &Scored) {
    let value = serde_json::json!({
        "from": row.from, "to": row.to, "class": row.class.name(), "teleport": row.teleport,
        "verdict": row.verdict.name(), "ratio": row.ratio, "ratio_raw": row.ratio_raw,
        "auth_ratio": row.auth_ratio, "class_auth_ratio": row.class_auth_ratio,
        "metric": row.metric, "bone": row.bone, "peak": row.peak, "ref": row.reference,
        "instance_step": row.inst_step, "rel_step": row.rel_step, "rel_acc": row.rel_acc,
        "trans_step": row.tr_peak, "overshoot_rot": row.overshoot_rot, "overshoot_trans": row.overshoot_tr,
        "settle_ms": row.settle_ms, "unsettled": row.unsettled, "source_pop": row.source_pop,
        "reset_pop": row.reset_pop, "fail_global": row.fail_global, "cloth_peak": row.cloth_peak,
        "body_mean_peak": row.body_mean_peak, "body_max_peak": row.body_max_peak,
        "seed": row.seed, "frame": row.frame
    });
    let _ = write!(out, "{value}");
}

pub(super) fn report(cfg: &Cfg, results: &[(bool, Vec<Group>)]) -> (String, String) {
    let mut json = String::new();
    let mut md = String::new();
    let _ = write!(
        json,
        "{{\"threshold\":{},\"reduction\":{},\"floors\":{:?},\"window_frames\":{},\"play_ms\":{},\"blend_frames\":{},\"modes\":[",
        cfg.threshold, cfg.reduction, cfg.floors, cfg.window, cfg.play_ms, cfg.blend
    );
    let _ = writeln!(
        md,
        "# Transition audit\n\nratio = presented peak / max(p99.9 ordinary motion of the from/to clips, floor); floors {:?} ({}); \
        threshold {}x; window {} frames; forced play {} ms, blend {} frames.\n\n\
        Verdicts: `pass` ratio <= threshold; `reduced` the authoritative pose pops (ratio_auth > threshold) and the presentation is <= {}x of it; \
        `uncured` source pops and the presentation does not reduce it enough; `introduced` source within threshold, presentation above. \
        failing = uncured + introduced. `teleports` counts transitions whose gameplay instance translation steps > {} units/frame (judged on local rotation only; the layer passes instance translation through by design).\n",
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
            let _ = write!(
                json,
                "{{\"name\":\"{}\",\"transitions\":{},\"designated\":{},\"missing\":{},\"teleports\":{},\"pass\":{},\"reduced\":{},\
                \"uncured\":{},\"introduced\":{},\"failing\":{},\"failing_global\":{},\"unsettled\":{},\"source_pops\":{},\"reset_pops\":{},\"settle_p50\":{:.1},\"settle_p99\":{:.1},\"settle_max\":{:.1},\
                \"ratio_p50\":{:.3},\"ratio_p90\":{:.3},\"ratio_p99\":{:.3},\
                \"ratio_max\":{:.3},\"auth_ratio_p50\":{:.3},\"auth_ratio_max\":{:.3},\"reduction_p50\":{:.2},\"worst20\":[",
                group.name,
                group.rows.len(),
                group.designated,
                group.missing,
                teleports,
                counts[0],
                counts[1],
                counts[2],
                counts[3],
                group.failing(),
                failing_global,
                unsettled,
                source_pops,
                reset_pops,
                quantile(&settles, 0.5),
                quantile(&settles, 0.99),
                quantile(&settles, 1.0),
                quantile(&ratios, 0.5),
                quantile(&ratios, 0.9),
                quantile(&ratios, 0.99),
                quantile(&ratios, 1.0),
                quantile(&auths, 0.5),
                quantile(&auths, 1.0),
                quantile(&reductions, 0.5)
            );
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
                quantile(&ratios, 0.5),
                quantile(&ratios, 0.9),
                quantile(&ratios, 0.99),
                quantile(&ratios, 1.0),
                quantile(&auths, 0.5),
                quantile(&auths, 1.0),
                quantile(&reductions, 0.5),
                unsettled,
                group.missing,
                source_pops,
                reset_pops,
                quantile(&settles, 0.5),
                quantile(&settles, 0.99),
                quantile(&settles, 1.0)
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
            "\nFailing transitions by class: `flip` the presented peak stays within 0.9-1.25x of the authoritative pop (a source pop, mostly an instance \
            teleport flipping a limb through pi, that the layer passes through and mode off shows with the same metric); `limit` reduced, but by less than {}x \
            (the cubic's limit); `defect` the layer adds more than 1.25x of the authoritative pop, or pops where the authoritative pose does not.\n\n\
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
            "\nAccepted exceptions (`ACCEPTED_SOURCE_SNAPS`, the real teleports and the walk arrival; listed, not hidden):\n\n\
            |group|from|to|bone|metric|ratio|raw ratio (no floor)|auth|inst step|seed|frame|reason|\n|---|---|---|---|---|---|---|---|---|---|---|---|"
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
                    row.inst_step,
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
        let _ = writeln!(md, "\nWorst 20 per group (by presented ratio):\n");
        for group in groups {
            let mut worst: Vec<&Scored> = group.rows.iter().collect();
            worst.sort_by(|a, b| b.ratio.total_cmp(&a.ratio));
            let _ = writeln!(
                md,
                "### {} ({mode})\n\n|from|to|class|T|verdict|ratio|raw ratio (no floor)|auth|metric|bone|peak|ref|inst step|settle ms|\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|",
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
                    row.inst_step,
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
            inst_step: f32::NEG_INFINITY,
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
