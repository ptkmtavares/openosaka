//! Scoring a transition: its peaks against the ordinary motion of the clips around it.

use super::{Cfg, JUDGED, METRICS, Raw, RefStore, Scored, UNFLOORED_REFERENCE, Verdict};

/// The winning (largest) ratio of a transition: its bone and metric, the peak and the reference it was divided by.
#[derive(Clone, Copy, Default)]
struct Best {
    ratio: f32,
    bone: usize,
    metric: usize,
    peak: f32,
    reference: f32,
}

/// The clip whose legs step.
const WALK: &str = "walk";
/// How many times as hard as in the walk a leg may start and end a step: one taken in place is shorter in time, and the
/// acceleration grows with the square of the pace. The filmed steps up to 1.5 times this start without a jerk.
const STEP_HASTE: f32 = 3.5;
/// How fast a foot may turn in the air, and a hand, radians per frame: an about-face on two steps turns each half round in 13 frames,
/// which peaks at 1.5 times this. The filmed ones read as a pivot.
const FOOT_TURN: f32 = 0.24;
const FEET: [&str; 6] = ["ashiL1", "ashiL2", "ashiL_e", "ashiR1", "ashiR2", "ashiR_e"];
/// How fast a thigh or a shin may turn, radians per frame: a step that places the foot 25 units on in 9 frames, while the
/// hips turn, swings the shin at 1.5 times this.
const LIMB_TURN: f32 = 0.16;
/// The bones of the upper arm and the forearm, and the bracelet the forearm wears, which may turn as fast.
const ARM: [&str; 2] = ["ude", "etonaBracelet"];
/// How fast the ends of her limbs may travel, units per frame: a hand that drops from her head while she turns, or the toes
/// of a foot that does, crosses 100 units in half a second and peaks at 1.5 times this.
const END_TRAVEL: f32 = 8.0;
/// How hard they may accelerate, units per frame squared: a hand carried round half a turn at that speed is drawn to the
/// axis by 1.5 times this, all along the curve.
const END_BEND: f32 = 3.3;
/// The pigtails she flies with beat like wings, 0.18 radians a frame one way and then the other: a blend that joins two
/// beats turns them round as hard as the clip does.
const WINGS: &str = "osageChiyo";
const WING_BEAT: f32 = 0.15;
const HANDS: [&str; 5] = ["teL", "teR", "yubi", "oya", "osakaHandling"];
/// The fingers among them, 5 units long: the angle that moves their tips by [`super::POSITION_FLOOR`], a pixel.
const FINGERS: [&str; 4] = ["yubi", "oya", "teL_e", "teR_e"];
const FINGER_TURN: f32 = 0.31;
/// How far above the bone's ordinary motion a pop of the source may stay once the layer has taken half of it away: a clip that
/// starts with a tug of its own shows it.
const REDUCED_MOST: f32 = 2.5;
/// The metrics from this one on are accelerations.
const ACCELERATIONS: usize = 2;
/// The bones that move when she takes a step.
const LEGS: [&str; 10] =
    ["legL1", "LegL2", "ashiL1", "ashiL2", "ashiL_e", "legR1", "LegR2", "ashiR1", "ashiR2", "ashiR_e"];

/// What the presentation of `metric` of `bone` is measured against around the transition: the larger p99.9 of the ordinary
/// motion of the clips it goes from and to, at least `floor`. The layer walks her feet from one stance to the next, so a leg
/// is measured against `walk` too: between two still clips any step would be a pop.
fn reference(refs: &RefStore, raw: &Raw, step: Option<usize>, bone: usize, metric: usize, floor: f32) -> f32 {
    let haste = if metric >= ACCELERATIONS { STEP_HASTE } else { 1.0 };
    let stepping = step.map_or(0.0, |walk| haste * refs.p999(Some(walk), bone, metric));
    refs.p999(raw.from, bone, metric).max(refs.p999(raw.to, bone, metric)).max(stepping).max(floor)
}

pub(super) fn score(raw: &Raw, refs: &RefStore, cfg: &Cfg, bones: &[String]) -> Scored {
    let mut best = Best::default();
    let mut auth = 0.0_f32;
    let teleport = raw.body_step > cfg.teleport;
    let judged: &[usize] = &JUDGED;
    let walk = cfg.tables.base_entries().iter().position(|entry| entry.action == WALK);
    let step = |bone: usize| walk.filter(|_| LEGS.contains(&bones[bone].as_str()));
    let floor = |bone: usize, metric: usize| {
        let name = bones[bone].as_str();
        let (foot, hand) = (FEET.contains(&name), HANDS.iter().any(|hand| name.starts_with(hand)));
        let finger = FINGERS.iter().any(|finger| name.starts_with(finger));
        cfg.floors[metric].max(match metric {
            0 | 2 if finger => FINGER_TURN,
            0 if foot || hand => FOOT_TURN,
            0 if LEGS.contains(&name) || ARM.iter().any(|arm| name.starts_with(arm)) => LIMB_TURN,
            1 if foot || hand => END_TRAVEL,
            3 if foot || hand => END_BEND,
            2 if name.starts_with(WINGS) => WING_BEAT,
            _ => 0.0,
        })
    };
    // The reference of every judged metric of every bone, once: each quantile scans a histogram.
    let references: Vec<[f32; 6]> = (0..raw.peaks.len())
        .map(|bone| {
            let mut row = [0.0; 6];
            for &metric in judged {
                row[metric] = reference(refs, raw, step(bone), bone, metric, floor(bone, metric));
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
    if cfg.explain.as_deref().is_some_and(|list| cfg.names_pair(list, raw)) {
        explain(cfg, raw, refs, best, bones);
    }
    // The pop of the source at the same place where the layer passes it on: a clip that starts with a tug of its own.
    let passed = if best.reference > 0.0 {
        auth.max(raw.auth_source_peaks[best.bone][best.metric] / best.reference)
    } else {
        auth
    };
    let verdict = if best.ratio <= cfg.threshold {
        Verdict::Pass
    } else if auth <= cfg.threshold {
        Verdict::Introduced
    } else if best.ratio <= passed * cfg.reduction && best_global <= REDUCED_MOST {
        Verdict::Reduced
    } else {
        Verdict::Uncured
    };
    // Without any motion there is no winning bone and no reference to divide the source pop by.
    Scored {
        from: cfg.clip_name(raw.from).to_owned(),
        to: cfg.clip_name(raw.to).to_owned(),
        teleports: raw.cut || [raw.from, raw.to].into_iter().any(|clip| cfg.tables.teleports(cfg.clip_name(clip))),
        class: raw.class,
        teleport,
        body_step: raw.body_step,
        looks: raw.looks,
        seed: raw.seed,
        frame: raw.frame,
        ratio: best.ratio,
        rel_step: raw.peaks.iter().map(|p| p[4]).fold(0.0, f32::max),
        rel_acc: raw.peaks.iter().map(|p| p[5]).fold(0.0, f32::max),
        auth_ratio: auth,
        class_auth_ratio: passed,
        ratio_raw: best.peak / reference(refs, raw, step(best.bone), best.bone, best.metric, UNFLOORED_REFERENCE),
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

/// Prints (`--explain`) what the worst ratio of a transition above the threshold was measured against, then its eight largest
/// raw peaks.
fn explain(cfg: &Cfg, raw: &Raw, refs: &RefStore, best: Best, bones: &[String]) {
    let samples =
        |clip: Option<usize>| clip.and_then(|clip| refs.clip.get(&(clip, best.bone))).map(|hists| hists[best.metric].n);
    if best.ratio > cfg.threshold {
        eprintln!(
            "[explain] {}->{} bone {} {} peak {:.3} ref {:.3}: from p999 {:.3} (n {:?}) to p999 {:.3} (n {:?}) global {:.3}",
            cfg.clip_name(raw.from),
            cfg.clip_name(raw.to),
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
        (0..raw.peaks.len()).flat_map(|b| JUDGED.iter().map(move |&m| (raw.peaks[b][m], b, m))).collect();
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (peak, bone, metric) in all.into_iter().take(8) {
        eprintln!(
            "[explain] peak {peak:.3} auth {:.3} {} {} (inst step {:.1})",
            raw.auth_peaks[bone][metric], bones[bone], METRICS[metric], raw.body_step
        );
    }
}
