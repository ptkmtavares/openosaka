//! The aggregates the report tables are made of: percentiles, the named metrics of a sample, the labels of clips and the
//! correlation.

use super::{Group, Sample, Stat};
use crate::debug::audit::nearest_rank;
use crate::debug::played_entry;

pub(super) fn stat(mut values: Vec<f32>) -> Stat {
    if values.is_empty() {
        return Stat::default();
    }
    values.sort_by(f32::total_cmp);
    let n = values.len();
    Stat {
        mean: (values.iter().map(|&v| f64::from(v)).sum::<f64>() / n as f64) as f32,
        p99: nearest_rank(&values, 0.99),
        max: values[n - 1],
    }
}

/// A named scalar of a sample.
pub(super) type Metric = (&'static str, fn(&Sample) -> f32);

/// The scalar metrics of a sample the tables aggregate.
pub(super) const METRICS: [Metric; 29] = [
    ("M1 points > 0.5", |s| s.pts_seen as f32),
    ("M1 points > max_push", |s| s.pts_push as f32),
    ("M1 deepest point", |s| s.depth_max),
    ("M1 stuck run (samples)", |s| s.stuck as f32),
    ("M1 helper points > max_push", |s| s.helper_pts_push as f32),
    ("solver's own depth", |s| s.solver_depth),
    ("M2 triangles > 1.0", |s| s.tris as f32),
    ("M2 between the vertices", |s| s.between as f32),
    ("M2 deepest triangle", |s| s.tri_depth),
    ("M2 helper triangles > 1.0", |s| s.helper_tris as f32),
    ("M3 pierced %", |s| s.pierced_pct),
    ("M3 bare %", |s| s.bare_pct),
    ("M3 pierced, of which cloth within 3 of the skin %", |s| s.shallow_pct),
    ("M3 pierced + bare %", |s| s.bad_pct),
    ("M5 hips in sight %", |s| s.hips_seen),
    ("M5 pierced vertices in sight", |s| s.pokes_seen as f32),
    ("M4 hem distance mean", |s| s.hem_mean),
    ("M4 hem distance max", |s| s.hem_max),
    ("M4 hem rise (+ = above rigid)", |s| s.hem_rise),
    ("M4 reach", |s| s.reach),
    ("L1 leg points > 0.5", |s| s.l1_seen as f32),
    ("L1 leg points > max_push", |s| s.l1_push as f32),
    ("L1 leg deepest point", |s| s.l1_depth),
    ("L1 leg stuck run (samples)", |s| s.l_stuck as f32),
    ("L2 leg triangles > 1.0", |s| s.l2_tris as f32),
    ("L2 leg deepest triangle", |s| s.l2_depth),
    ("Stretch: links over 1.25x %", |s| s.stretch_125),
    ("Stretch: links over 1.5x %", |s| s.stretch_150),
    ("Stretch: largest link ratio", |s| s.stretch_max),
];

/// The clip of a sample, and for a forced transition the clip before it (`from -> clip`).
pub(super) fn clip_pair(s: &Sample) -> String {
    if s.group == Group::Forced {
        format!("{} -> {}", clip_label(s.from), clip_label(s.clip))
    } else {
        clip_label(s.clip)
    }
}

pub(super) fn clip_label(clip: u16) -> String {
    let Some(index) = usize::from(clip).checked_sub(1) else { return "-".to_owned() };
    played_entry(index).map_or("?", |entry| entry.action).to_owned()
}

pub(super) type Key = (Group, u32, u32);

pub(super) fn key(sample: &Sample) -> Key {
    (sample.group, sample.id, sample.update)
}

pub(super) fn pearson(pairs: &[(f32, f32)]) -> f32 {
    let n = pairs.len() as f64;
    if n < 2.0 {
        return 0.0;
    }
    let (mx, my) =
        (pairs.iter().map(|p| f64::from(p.0)).sum::<f64>() / n, pairs.iter().map(|p| f64::from(p.1)).sum::<f64>() / n);
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for &(x, y) in pairs {
        let (dx, dy) = (f64::from(x) - mx, f64::from(y) - my);
        (sxy, sxx, syy) = (sxy + dx * dy, sxx + dx * dx, syy + dy * dy);
    }
    if sxx <= 0.0 || syy <= 0.0 { 0.0 } else { (sxy / (sxx * syy).sqrt()) as f32 }
}
