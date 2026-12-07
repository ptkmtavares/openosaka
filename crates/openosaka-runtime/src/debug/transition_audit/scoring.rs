//! Scoring a transition: its peaks against the ordinary motion of the clips around it.

use super::{Cfg, JUDGED, JUDGED_ROTATION, METRICS, Raw, RefStore, Scored, UNFLOORED_REFERENCE, Verdict, clip_name};

/// The winning (largest) ratio of a transition: its bone and metric, the peak and the reference it was divided by.
#[derive(Clone, Copy, Default)]
struct Best {
    ratio: f32,
    bone: usize,
    metric: usize,
    peak: f32,
    reference: f32,
}

/// What the presentation of `metric` of `bone` is measured against around the transition: the larger p99.9 of the ordinary
/// motion of the clips it goes from and to, at least `floor`.
fn reference(refs: &RefStore, raw: &Raw, bone: usize, metric: usize, floor: f32) -> f32 {
    refs.p999(raw.from, bone, metric).max(refs.p999(raw.to, bone, metric)).max(floor)
}

pub(super) fn score(raw: &Raw, refs: &RefStore, cfg: &Cfg, bones: &[String]) -> Scored {
    let mut best = Best::default();
    let mut auth = 0.0_f32;
    let teleport = raw.inst_step > cfg.teleport;
    // Position frames near a teleport were already left out per frame in `analyze`; only the plain verdict drops them wholesale.
    let judged: &[usize] = if teleport && (cfg.plain || cfg.loose) { &JUDGED_ROTATION } else { &JUDGED };
    // The reference of every judged metric of every bone, once: each quantile scans a histogram.
    let references: Vec<[f32; 6]> = (0..raw.peaks.len())
        .map(|bone| {
            let mut row = [0.0; 6];
            for &metric in judged {
                row[metric] = reference(refs, raw, bone, metric, cfg.floors[metric]);
            }
            row
        })
        .collect();
    let excluded = |all: &[[f32; 6]]| {
        all.iter()
            .enumerate()
            .any(|(bone, peaks)| judged.iter().any(|&metric| peaks[metric] / references[bone][metric] > cfg.threshold))
    };
    let (mut best_global, mut auth_global) = (0.0_f32, 0.0_f32);
    for (bone, peaks) in raw.peaks.iter().enumerate() {
        for &metric in judged {
            let peak = peaks[metric];
            let floored = references[bone][metric];
            let ratio = peak / floored;
            if ratio > best.ratio {
                best = Best { ratio, bone, metric, peak, reference: floored };
            }
            let hidden = match metric {
                1 => raw.auth_masked[bone][0],
                3 => raw.auth_masked[bone][1],
                _ => 0.0,
            };
            auth = auth.max(raw.auth_peaks[bone][metric].max(hidden) / floored);
            // The same against the bone's global ordinary p99.9 (all clips pooled) when that is the larger.
            let wide = floored.max(refs.global.get(&bone).map_or(0.0, |h| h[metric].quantile(0.999)));
            best_global = best_global.max(peak / wide);
            auth_global = auth_global.max(raw.auth_peaks[bone][metric].max(hidden) / wide);
        }
    }
    let fail_global =
        best_global > cfg.threshold && (auth_global <= cfg.threshold || best_global > auth_global * cfg.reduction);
    if cfg.explain.as_deref().is_some_and(|list| Cfg::names_pair(list, raw)) {
        explain(raw, refs, best, cfg.threshold, judged, bones);
    }
    let verdict = if best.ratio <= cfg.threshold {
        Verdict::Pass
    } else if auth <= cfg.threshold {
        Verdict::Introduced
    } else if best.ratio <= auth * cfg.reduction {
        Verdict::Reduced
    } else {
        Verdict::Uncured
    };
    // Without any motion there is no winning bone and no reference to divide the source pop by.
    let class_auth_ratio = if best.reference > 0.0 {
        auth.max(raw.auth_source_peaks[best.bone][best.metric] / best.reference)
    } else {
        auth
    };
    Scored {
        from: clip_name(raw.from).to_owned(),
        to: clip_name(raw.to).to_owned(),
        class: raw.class,
        teleport,
        inst_step: raw.inst_step,
        seed: raw.seed,
        frame: raw.frame,
        ratio: best.ratio,
        rel_step: raw.peaks.iter().map(|p| p[4]).fold(0.0, f32::max),
        rel_acc: raw.peaks.iter().map(|p| p[5]).fold(0.0, f32::max),
        auth_ratio: auth,
        class_auth_ratio,
        ratio_raw: best.peak / reference(refs, raw, best.bone, best.metric, UNFLOORED_REFERENCE),
        verdict,
        metric: METRICS[best.metric],
        bone: bones[best.bone].clone(),
        peak: best.peak,
        reference: best.reference,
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

/// Prints (`--explain`) what the worst ratio of a transition above `threshold` was measured against, then its eight largest
/// raw peaks.
fn explain(raw: &Raw, refs: &RefStore, best: Best, threshold: f32, judged: &[usize], bones: &[String]) {
    let samples =
        |clip: Option<usize>| clip.and_then(|clip| refs.clip.get(&(clip, best.bone))).map(|hists| hists[best.metric].n);
    if best.ratio > threshold {
        eprintln!(
            "[explain] {}->{} bone {} {} peak {:.3} ref {:.3}: from p999 {:.3} (n {:?}) to p999 {:.3} (n {:?}) global {:.3}",
            clip_name(raw.from),
            clip_name(raw.to),
            bones[best.bone],
            METRICS[best.metric],
            best.peak,
            best.reference,
            refs.p999(raw.from, best.bone, best.metric),
            samples(raw.from),
            refs.p999(raw.to, best.bone, best.metric),
            samples(raw.to),
            refs.global.get(&best.bone).map_or(0.0, |h| h[best.metric].quantile(0.999))
        );
    }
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
