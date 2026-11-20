//! The tables of the report that compare modes, clips and shake: `modern` against `original`, the leg metric per clip,
//! the dress at rest and the skirt riding up.

use std::fmt::Write as _;

use super::stats::{clip_label, pearson, stat};
use super::{Group, MIN_CLIP_SAMPLES, Mode, Report, STILL_BODY, Sample};

impl Report<'_> {
    /// `modern` against `original` per clip.
    pub(super) fn compare(&self, md: &mut String, natural_only: bool) {
        let (modern, original) =
            (self.clip_stats(Mode::Modern, natural_only), self.clip_stats(Mode::Original, natural_only));
        if modern.is_empty() || original.is_empty() {
            return;
        }
        let which = if natural_only { "natural seeds only" } else { "whole corpus" };
        let _ = writeln!(
            md,
            "\n## `modern` against `original` per clip, {which} (the same instants: mean over the clip's samples; difference = modern - original)\n"
        );
        let _ = writeln!(
            md,
            "|clip|samples m/o|M3 bad % m|o|diff|M2 tris m|o|diff|M2 between m|o|M1 >max_push m|o|hem rise m|o|\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"
        );
        let mut rows: Vec<(String, String, f32)> = Vec::new();
        for (clip, m) in &modern {
            let Some(o) = original.get(clip) else { continue };
            if m.len() < MIN_CLIP_SAMPLES || o.len() < MIN_CLIP_SAMPLES {
                continue;
            }
            let mean = |v: &Vec<&Sample>, f: fn(&Sample) -> f32| stat(v.iter().map(|x| f(x)).collect()).mean;
            let bad = (mean(m, |x| x.bad_pct), mean(o, |x| x.bad_pct));
            let tris = (mean(m, |x| x.tris as f32), mean(o, |x| x.tris as f32));
            let between = (mean(m, |x| x.between as f32), mean(o, |x| x.between as f32));
            let deep = (mean(m, |x| x.pts_push as f32), mean(o, |x| x.pts_push as f32));
            let rise = (mean(m, |x| x.hem_rise), mean(o, |x| x.hem_rise));
            rows.push((
                clip_label(*clip),
                format!(
                    "|{}|{}/{}|{:.2}|{:.2}|{:+.2}|{:.1}|{:.1}|{:+.1}|{:.1}|{:.1}|{:.2}|{:.2}|{:+.2}|{:+.2}|",
                    clip_label(*clip),
                    m.len(),
                    o.len(),
                    bad.0,
                    bad.1,
                    bad.0 - bad.1,
                    tris.0,
                    tris.1,
                    tris.0 - tris.1,
                    between.0,
                    between.1,
                    deep.0,
                    deep.1,
                    rise.0,
                    rise.1
                ),
                bad.0 - bad.1,
            ));
        }
        rows.sort_by(|a, b| b.2.total_cmp(&a.2));
        for (_, line, _) in rows {
            let _ = writeln!(md, "{line}");
        }
    }

    /// Per clip per mode: the leg metric L, sorted by the mean L2 in the first mode.
    pub(super) fn clips_leg(&self, md: &mut String) {
        let modes = self.present_modes();
        let sort_mode = modes.first().copied().unwrap_or(Mode::Modern);
        let _ = writeln!(
            md,
            "\n## Leg metric L per clip (sorted by the mean L2 in `{}`; clips with at least {MIN_CLIP_SAMPLES} samples)\n",
            sort_mode.name()
        );
        let mut order: Vec<(u16, f32)> = self
            .clip_stats(sort_mode, false)
            .into_iter()
            .filter(|(_, v)| v.len() >= MIN_CLIP_SAMPLES)
            .map(|(clip, v)| (clip, stat(v.iter().map(|s| s.l2_tris as f32).collect()).mean))
            .collect();
        order.sort_by(|a, b| b.1.total_cmp(&a.1));
        for mode in &modes {
            let stats = self.clip_stats(*mode, false);
            let _ = writeln!(md, "### {}\n", mode.name());
            let _ = writeln!(
                md,
                "|clip|samples|L1 >0.5 mean|L1 >max_push mean|L1 >max_push max|L1 deepest max|L stuck max|L2 tris mean|L2 tris max|L2 deepest max|stretch >1.25x % mean|reach max|\n|---|---|---|---|---|---|---|---|---|---|---|---|"
            );
            for &(clip, _) in &order {
                let Some(v) = stats.get(&clip) else { continue };
                let s = |f: fn(&Sample) -> f32| stat(v.iter().map(|x| f(x)).collect());
                let _ = writeln!(
                    md,
                    "|{}|{}|{:.2}|{:.2}|{:.0}|{:.2}|{}|{:.1}|{:.0}|{:.2}|{:.2}|{:.1}|",
                    clip_label(clip),
                    v.len(),
                    s(|x| x.l1_seen as f32).mean,
                    s(|x| x.l1_push as f32).mean,
                    s(|x| x.l1_push as f32).max,
                    s(|x| x.l1_depth).max,
                    v.iter().map(|x| x.l_stuck).max().unwrap_or(0),
                    s(|x| x.l2_tris as f32).mean,
                    s(|x| x.l2_tris as f32).max,
                    s(|x| x.l2_depth).max,
                    s(|x| x.stretch_125).mean,
                    s(|x| x.reach).max,
                );
            }
            md.push('\n');
        }
    }

    /// The jitter of the dress at rest: samples whose body capsules did not move more than [`STILL_BODY`] since the previous update.
    pub(super) fn shake(&self, md: &mut String) {
        let _ = writeln!(
            md,
            "\n## Shake: how far the loose points move in one update while the body capsules move at most {STILL_BODY}\n"
        );
        let _ = writeln!(
            md,
            "|mode|scope|samples at rest|share of the samples|per-sample mean displacement: mean / p99 / max|per-sample 99th-percentile point: mean / max|per-sample largest point: mean / max|\n|---|---|---|---|---|---|---|"
        );
        for mode in self.present_modes() {
            for scope in [None, Some(Group::Natural)] {
                let all = self.samples_in(mode, scope).count();
                let still: Vec<&Sample> = self.samples_in(mode, scope).filter(|s| s.still).collect();
                let mean = stat(still.iter().map(|s| s.jit_mean).collect());
                let p99 = stat(still.iter().map(|s| s.jit_p99).collect());
                let max = stat(still.iter().map(|s| s.jit_max).collect());
                let _ = writeln!(
                    md,
                    "|{}|{}|{}|{:.1}%|{:.4} / {:.4} / {:.4}|{:.4} / {:.4}|{:.4} / {:.4}|",
                    mode.name(),
                    scope.map_or("whole corpus", Group::name),
                    still.len(),
                    100.0 * still.len() as f64 / all.max(1) as f64,
                    mean.mean,
                    mean.p99,
                    mean.max,
                    p99.mean,
                    p99.max,
                    max.mean,
                    max.max
                );
            }
        }
    }

    pub(super) fn hem(&self, md: &mut String) {
        let _ = writeln!(md, "\n## Does the exposure come with the skirt riding up? (M4 against M3 per sample)\n");
        let _ = writeln!(
            md,
            "|mode|corr(hem rise, M3 bad %)|corr(hem distance mean, M3 bad %)|corr(reach, M3 bad %)|\n|---|---|---|---|"
        );
        for mode in self.present_modes() {
            let v: Vec<&Sample> = self.samples(mode).collect();
            let c = |f: fn(&Sample) -> f32| pearson(&v.iter().map(|s| (f(s), s.bad_pct)).collect::<Vec<_>>());
            let _ = writeln!(
                md,
                "|{}|{:.3}|{:.3}|{:.3}|",
                mode.name(),
                c(|s| s.hem_rise),
                c(|s| s.hem_mean),
                c(|s| s.reach)
            );
        }
    }
}
