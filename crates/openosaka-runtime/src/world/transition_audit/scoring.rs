//! Scoring a transition: its peaks against the ordinary motion of the clips around it.

use super::{Cfg, JUDGED, JUDGED_ROTATION, METRICS, Raw, RefStore, Scored, UNFLOORED_REFERENCE, Verdict, clip_name};

pub(super) fn score(raw: &Raw, refs: &RefStore, cfg: &Cfg, bones: &[String]) -> Scored {
    let mut best = (0.0_f32, 0, 0, 0.0_f32, 0.0_f32);
    let mut auth = 0.0_f32;
    let teleport = raw.inst_step > cfg.teleport;
    // Position frames near a teleport were already left out per frame in `analyze`; only the legacy verdict drops them wholesale.
    let judged: &[usize] = if teleport && (cfg.legacy || cfg.loose) { &JUDGED_ROTATION } else { &JUDGED };
    let excluded = |all: &[[f32; 6]]| {
        all.iter().enumerate().any(|(bone, peaks)| {
            judged.iter().any(|&metric| {
                peaks[metric]
                    / refs.p999(raw.from, bone, metric).max(refs.p999(raw.to, bone, metric)).max(cfg.floors[metric])
                    > cfg.threshold
            })
        })
    };
    let (mut best_global, mut auth_global) = (0.0_f32, 0.0_f32);
    for (bone, peaks) in raw.peaks.iter().enumerate() {
        for &metric in judged {
            let peak = peaks[metric];
            let reference =
                refs.p999(raw.from, bone, metric).max(refs.p999(raw.to, bone, metric)).max(cfg.floors[metric]);
            let ratio = peak / reference;
            if ratio > best.0 {
                best = (ratio, bone, metric, peak, reference);
            }
            let hidden = match metric {
                1 => raw.auth_masked[bone][0],
                3 => raw.auth_masked[bone][1],
                _ => 0.0,
            };
            auth = auth.max(raw.auth_peaks[bone][metric].max(hidden) / reference);
            // The same against the bone's global ordinary p99.9 (all clips pooled) when that is the larger.
            let wide = reference.max(refs.global.get(&bone).map_or(0.0, |h| h[metric].quantile(0.999)));
            best_global = best_global.max(peak / wide);
            auth_global = auth_global.max(raw.auth_peaks[bone][metric].max(hidden) / wide);
        }
    }
    let fail_global =
        best_global > cfg.threshold && (auth_global <= cfg.threshold || best_global > auth_global * cfg.reduction);
    let explained = cfg.explain.as_deref().is_some_and(|list| Cfg::names_pair(list, raw));
    if explained && best.0 > cfg.threshold {
        let n = |clip: Option<usize>| clip.and_then(|c| refs.clip.get(&(c, best.1))).map(|h| h[best.2].n);
        eprintln!(
            "[explain] {}->{} bone {} {} peak {:.3} ref {:.3}: from p999 {:.3} (n {:?}) to p999 {:.3} (n {:?}) global {:.3}",
            clip_name(raw.from),
            clip_name(raw.to),
            bones[best.1],
            METRICS[best.2],
            best.3,
            best.4,
            refs.p999(raw.from, best.1, best.2),
            n(raw.from),
            refs.p999(raw.to, best.1, best.2),
            n(raw.to),
            refs.global.get(&best.1).map_or(0.0, |h| h[best.2].quantile(0.999))
        );
    }
    if explained {
        // Raw peaks of the judged metrics, largest first (reference-independent, so a single-pair run compares with the full one).
        let mut all: Vec<(f32, usize, usize)> =
            (0..raw.peaks.len()).flat_map(|b| judged.iter().map(move |&m| (raw.peaks[b][m], b, m))).collect();
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (peak, bone, metric) in all.into_iter().take(8) {
            eprintln!(
                "[explain] peak {peak:.3} auth {:.3} {} {} (inst step {:.1})",
                raw.auth_peaks[bone][metric], bones[bone], METRICS[metric], raw.inst_step
            );
        }
    }
    let verdict = if best.0 <= cfg.threshold {
        Verdict::Pass
    } else if auth <= cfg.threshold {
        Verdict::Introduced
    } else if best.0 <= auth * cfg.reduction {
        Verdict::Reduced
    } else {
        Verdict::Uncured
    };
    Scored {
        from: clip_name(raw.from),
        to: clip_name(raw.to),
        class: raw.class,
        teleport,
        inst_step: raw.inst_step,
        seed: raw.seed,
        frame: raw.frame,
        ratio: best.0,
        rel_step: raw.peaks.iter().map(|p| p[4]).fold(0.0, f32::max),
        rel_acc: raw.peaks.iter().map(|p| p[5]).fold(0.0, f32::max),
        auth_ratio: auth,
        class_auth_ratio: auth.max(raw.auth_source_peaks[best.1][best.2] / best.4),
        ratio_raw: best.3
            / refs.p999(raw.from, best.1, best.2).max(refs.p999(raw.to, best.1, best.2)).max(UNFLOORED_REFERENCE),
        verdict,
        metric: METRICS[best.2],
        bone: bones[best.1].clone(),
        peak: best.3,
        reference: best.4,
        tr_peak: raw.tr_peak,
        overshoot_rot: raw.overshoot_rot,
        overshoot_tr: raw.overshoot_tr,
        settle_ms: raw.settle_frames as f32 * openosaka_sim::scheduler::INTERVAL_MS,
        unsettled: raw.unsettled,
        source_pop: excluded(&raw.source_peaks),
        reset_pop: excluded(&raw.reset_peaks),
        fail_global,
        cloth_peak: raw.cloth_peak,
        body_mean_peak: raw.body_mean_peak,
        body_max_peak: raw.body_max_peak,
    }
}
