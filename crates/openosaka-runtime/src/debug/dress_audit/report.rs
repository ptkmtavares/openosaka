//! The report: the corpus check, the overall and per-capsule, per-group and per-clip tables, and the two files.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use super::stats::{Key, METRICS, clip_label, key, stat};
use super::{
    Cfg, Deep, GROUP_NONE, Group, HOPS, MIN_CLIP_SAMPLES, Mode, PIERCED_TRIANGLE, RUN_BUCKETS, Report, Role, RowSample,
    RunOut, Sample, Setup,
};

impl Report<'_> {
    pub(super) fn samples(&self, mode: Mode) -> impl Iterator<Item = &Sample> {
        self.samples_in(mode, None)
    }

    /// The samples of `mode` of one group of the corpus, or of all of it.
    pub(super) fn samples_in(&self, mode: Mode, group: Option<Group>) -> impl Iterator<Item = &Sample> {
        self.runs
            .iter()
            .filter(move |r| r.mode == mode && group.is_none_or(|g| r.group == g))
            .flat_map(|r| r.samples.iter())
    }

    pub(super) fn index(&self, mode: Mode) -> HashMap<Key, &Sample> {
        self.samples(mode).map(|s| (key(s), s)).collect()
    }

    pub(super) fn present_modes(&self) -> Vec<Mode> {
        Mode::ALL.into_iter().filter(|m| self.runs.iter().any(|r| r.mode == *m)).collect()
    }

    /// The same seed gives the same gameplay in every mode: the clip sequences of the runs of one `(group, id)` agree.
    fn corpus_check(&self, md: &mut String) -> bool {
        let mut by_run: BTreeMap<(Group, u32), Vec<(Mode, &RunOut)>> = BTreeMap::new();
        for r in self.runs {
            by_run.entry((r.group, r.id)).or_default().push((r.mode, r));
        }
        let (mut same, mut different) = (0, 0);
        let mut details = Vec::new();
        for ((group, id), modes) in &by_run {
            let Some((_, first)) = modes.first() else { continue };
            for (mode, other) in &modes[1..] {
                let at = first.clips.iter().zip(&other.clips).position(|(a, b)| a != b);
                if at.is_none() && first.clips.len() == other.clips.len() {
                    same += 1;
                } else {
                    different += 1;
                    details.push(format!(
                        "{} {id}: {} vs {}: first difference at update {:?}, lengths {} / {}",
                        group.name(),
                        modes[0].0.name(),
                        mode.name(),
                        at.map(|a| a + 1),
                        first.clips.len(),
                        other.clips.len()
                    ));
                }
            }
        }
        let _ = writeln!(
            md,
            "- same seed, same gameplay: {same} (group, id) pairs of modes have an identical clip sequence update by update, {different} differ{}",
            if different == 0 { " (the claim holds)" } else { " (THE CLAIM DOES NOT HOLD for these)" }
        );
        for line in details.iter().take(20) {
            let _ = writeln!(md, "  - {line}");
        }
        different == 0
    }

    fn overall(&self, md: &mut String, json: &mut String) {
        let modes = self.present_modes();
        let groups: Vec<Option<Group>> = std::iter::once(None)
            .chain(
                [Group::Natural, Group::Sequence, Group::Forced]
                    .into_iter()
                    .filter(|g| self.runs.iter().any(|r| r.group == *g))
                    .map(Some),
            )
            .collect();
        json.push_str("\"overall\":{");
        for (k, group) in groups.iter().enumerate() {
            let title = group.map_or("whole corpus", Group::name);
            let _ = writeln!(md, "## Overall per mode, {title} (mean / p99 / max over the sampled updates)\n");
            let _ = write!(md, "|metric|");
            for m in &modes {
                let _ = write!(md, "{} ({} samples)|", m.name(), self.samples_in(*m, *group).count());
            }
            let _ = writeln!(md, "\n|---|{}", "---|".repeat(modes.len()));
            for (name, f) in METRICS {
                let _ = write!(md, "|{name}|");
                for m in &modes {
                    let s = stat(self.samples_in(*m, *group).map(f).collect());
                    let _ = write!(md, "{:.2} / {:.2} / {:.2}|", s.mean, s.p99, s.max);
                }
                md.push('\n');
            }
            md.push('\n');
            let _ = write!(json, "{}\"{}\":{{", if k == 0 { "" } else { "," }, title.replace(' ', "-"));
            for (j, m) in modes.iter().enumerate() {
                let _ = write!(
                    json,
                    "{}\"{}\":{{\"samples\":{}",
                    if j == 0 { "" } else { "," },
                    m.name(),
                    self.samples_in(*m, *group).count()
                );
                for (name, f) in METRICS {
                    let s = stat(self.samples_in(*m, *group).map(f).collect());
                    let value = serde_json::json!({"mean": s.mean, "p99": s.p99, "max": s.max});
                    let _ = write!(json, ",{}:{value}", serde_json::json!(name));
                }
                json.push('}');
            }
            json.push('}');
        }
        json.push('}');
    }

    /// Per mode, how often a point is held deeper than `max_push` and for how long.
    fn deep(&self, md: &mut String) {
        let _ = writeln!(
            md,
            "\n## Points deeper than max_push ({:.2}), which the solver never pushes again\n",
            self.setup.max_push
        );
        let _ = writeln!(
            md,
            "Counted on the collider rows (the capsules the dress meets and does not leave out). A run is consecutive sampled updates (every {} updates) one point stays deeper in the same capsule.\n",
            self.cfg.every
        );
        let _ = writeln!(
            md,
            "|mode|samples|samples with a point > max_push|share|mean points per such sample|point-capsule instances|distinct points ever|longest run (samples)|runs 1|2-3|4-9|10-24|25-99|100+|\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"
        );
        for mode in self.present_modes() {
            let samples: Vec<&Sample> = self.samples(mode).collect();
            let with = samples.iter().filter(|s| s.pts_push > 0).count();
            let mean = samples.iter().filter(|s| s.pts_push > 0).fold(0.0, |sum, s| sum + f64::from(s.pts_push))
                / with.max(1) as f64;
            let mut deep = Deep::default();
            for r in self.runs.iter().filter(|r| r.mode == mode) {
                deep.instances += r.deep.instances;
                for k in 0..RUN_BUCKETS {
                    deep.runs[k] += r.deep.runs[k];
                }
                if r.deep.longest.0 > deep.longest.0 {
                    deep.longest = r.deep.longest;
                }
                deep.points.extend(r.deep.points.iter().copied());
            }
            let _ = writeln!(
                md,
                "|{}|{}|{}|{:.2}%|{:.2}|{}|{}|{} (at update {}, row {})|{}|",
                mode.name(),
                samples.len(),
                with,
                100.0 * with as f64 / samples.len().max(1) as f64,
                mean,
                deep.instances,
                deep.points.len(),
                deep.longest.0,
                deep.longest.3,
                self.setup.rows.get(deep.longest.2).map_or("-", |r| r.name.as_str()),
                deep.runs.iter().map(|n| n.to_string()).collect::<Vec<_>>().join("|"),
            );
        }
        let _ = writeln!(
            md,
            "\nPoints deeper than max_push by hop distance from the pins (sampled instances, all runs):\n"
        );
        let _ = writeln!(
            md,
            "|mode|{}|\n|---|{}",
            (0..HOPS).map(|h| h.to_string()).collect::<Vec<_>>().join("|"),
            "---|".repeat(HOPS)
        );
        for mode in self.present_modes() {
            let mut by_hop = [0_u64; HOPS];
            for r in self.runs.iter().filter(|r| r.mode == mode) {
                for (total, n) in by_hop.iter_mut().zip(&r.deep.by_hop) {
                    *total += n;
                }
            }
            let _ = writeln!(
                md,
                "|{}|{}|",
                mode.name(),
                by_hop.iter().map(|n| n.to_string()).collect::<Vec<_>>().join("|")
            );
        }
    }

    /// Per capsule or helper (row): M1 and M2 over every sampled update.
    fn rows(&self, md: &mut String) {
        let _ = writeln!(md, "\n## Per capsule (rows: the body capsules, then the six helpers of the dress)\n");
        for mode in self.present_modes() {
            let samples: Vec<&Sample> = self.samples(mode).collect();
            let n = samples.len().max(1) as f64;
            let _ = writeln!(md, "### {}\n", mode.name());
            let _ = writeln!(
                md,
                "|row|role|M1 points>0.5 mean|M1 points>max_push mean|M1 samples with one|M1 deepest|M2 triangles>1.0 mean|M2 samples with one|M2 deepest|M2 between mean|M2 between max|\n|---|---|---|---|---|---|---|---|---|---|"
            );
            for (r, row) in self.setup.rows.iter().enumerate() {
                let col = |f: fn(&RowSample) -> f64| samples.iter().fold(0.0, |sum, s| sum + f(&s.rows[r])) / n;
                let with =
                    |f: fn(&RowSample) -> bool| samples.iter().filter(|s| f(&s.rows[r])).count() as f64 * 100.0 / n;
                let max = |f: fn(&RowSample) -> f32| samples.iter().map(|s| f(&s.rows[r])).fold(0.0, f32::max);
                let _ = writeln!(
                    md,
                    "|{}|{}|{:.2}|{:.2}|{:.2}%|{:.2}|{:.2}|{:.2}%|{:.2}|{:.3}|{}|",
                    row.name,
                    row.role.name(),
                    col(|s| f64::from(s.pts_seen)),
                    col(|s| f64::from(s.pts_push)),
                    with(|s| s.pts_push > 0),
                    max(|s| s.pt_max),
                    col(|s| f64::from(s.tri_over)),
                    with(|s| s.tri_over > 0),
                    max(|s| s.tri_max),
                    col(|s| f64::from(s.tri_between)),
                    samples.iter().map(|s| s.rows[r].tri_between).max().unwrap_or(0),
                );
            }
            md.push('\n');
        }
    }

    /// How much of the piercing is between the vertices: triangles pierced deeper than 1.0 while every vertex is outside.
    fn between(&self, md: &mut String) {
        let _ = writeln!(
            md,
            "\n## Piercing between the vertices (M2): triangle-capsule piercings deeper than {PIERCED_TRIANGLE} while all three vertices are outside the capsule\n"
        );
        let _ = writeln!(
            md,
            "|mode|role|piercings (sum over the samples)|of them between the vertices|share|samples with one between|\n|---|---|---|---|---|---|"
        );
        for mode in self.present_modes() {
            for role in [Role::Collider, Role::Helper, Role::Excluded, Role::Other] {
                let rows: Vec<usize> =
                    self.setup.rows.iter().enumerate().filter(|(_, r)| r.role == role).map(|(i, _)| i).collect();
                if rows.is_empty() {
                    continue;
                }
                let (mut over, mut between, mut with) = (0_u64, 0_u64, 0_u64);
                for s in self.samples(mode) {
                    let b: u64 = rows.iter().map(|&r| u64::from(s.rows[r].tri_between)).sum();
                    over += rows.iter().map(|&r| u64::from(s.rows[r].tri_over)).sum::<u64>();
                    between += b;
                    with += u64::from(b > 0);
                }
                let _ = writeln!(
                    md,
                    "|{}|{}|{over}|{between}|{:.3}%|{with}|",
                    mode.name(),
                    role.name(),
                    100.0 * between as f64 / over.max(1) as f64
                );
            }
        }
    }

    /// M3 per body group.
    fn groups(&self, md: &mut String) {
        let _ = writeln!(
            md,
            "\n## Skin exposure per body group (M3; share of the group's covered-at-rest vertices; mean / p99 of the per-update share)\n"
        );
        let mut totals = vec![0_u32; self.setup.groups.len()];
        for &v in &self.setup.mask {
            let g = self.setup.group_of[v as usize];
            if g != GROUP_NONE {
                totals[usize::from(g)] += 1;
            }
        }
        let _ = writeln!(
            md,
            "|group|vertices|{}|",
            self.present_modes()
                .iter()
                .map(|m| format!("{} pierced %|{} bare %|{} bad p99 %", m.name(), m.name(), m.name()))
                .collect::<Vec<_>>()
                .join("|")
        );
        let _ = writeln!(md, "|---|---|{}", "---|---|---|".repeat(self.present_modes().len()));
        for (g, label) in self.setup.groups.iter().enumerate() {
            let _ = write!(md, "|{label}|{}|", totals[g]);
            for mode in self.present_modes() {
                let share = |state: usize| -> Vec<f32> {
                    self.samples(mode).map(|s| 100.0 * s.by_group[g][state] as f32 / totals[g].max(1) as f32).collect()
                };
                let bad: Vec<f32> = self
                    .samples(mode)
                    .map(|s| 100.0 * (s.by_group[g][1] + s.by_group[g][2]) as f32 / totals[g].max(1) as f32)
                    .collect();
                let _ = write!(md, "{:.2}|{:.2}|{:.2}|", stat(share(1)).mean, stat(share(2)).mean, stat(bad).p99);
            }
            md.push('\n');
        }
    }

    pub(super) fn clip_stats(&self, mode: Mode, natural_only: bool) -> BTreeMap<u16, Vec<&Sample>> {
        let mut by: BTreeMap<u16, Vec<&Sample>> = BTreeMap::new();
        for s in self.samples_in(mode, natural_only.then_some(Group::Natural)) {
            by.entry(s.clip).or_default().push(s);
        }
        by
    }

    /// Per clip per mode: the mean and the maximum of every metric (for tools that read the JSON).
    fn clips_json(&self, json: &mut String) {
        json.push_str("\"clips\":{");
        for (k, mode) in self.present_modes().iter().enumerate() {
            let _ = write!(json, "{}\"{}\":{{", if k == 0 { "" } else { "," }, mode.name());
            let mut first = true;
            for (clip, v) in self.clip_stats(*mode, false) {
                if v.len() < MIN_CLIP_SAMPLES {
                    continue;
                }
                let _ = write!(
                    json,
                    "{}{}:{{\"samples\":{}",
                    if first { "" } else { "," },
                    serde_json::json!(clip_label(clip)),
                    v.len()
                );
                first = false;
                for (name, f) in METRICS {
                    let s = stat(v.iter().map(|x| f(x)).collect());
                    let _ = write!(json, ",{}:{}", serde_json::json!(name), serde_json::json!([s.mean, s.max]));
                }
                json.push('}');
            }
            json.push('}');
        }
        json.push('}');
    }

    /// Per clip per mode, sorted by the M3 pierced + bare share in `modern`.
    fn clips(&self, md: &mut String) {
        let modes = self.present_modes();
        let sort_mode = modes.first().copied().unwrap_or(Mode::Modern);
        let _ = writeln!(
            md,
            "\n## Per clip (sorted by the mean M3 pierced + bare share in `{}`; clips with at least {MIN_CLIP_SAMPLES} samples)\n",
            sort_mode.name()
        );
        let mut order: Vec<(u16, f32)> = self
            .clip_stats(sort_mode, false)
            .into_iter()
            .filter(|(_, v)| v.len() >= MIN_CLIP_SAMPLES)
            .map(|(clip, v)| (clip, stat(v.iter().map(|s| s.bad_pct).collect()).mean))
            .collect();
        order.sort_by(|a, b| b.1.total_cmp(&a.1));
        for mode in &modes {
            let stats = self.clip_stats(*mode, false);
            let _ = writeln!(md, "### {}\n", mode.name());
            let _ = writeln!(
                md,
                "|clip|samples|M3 bad % mean|M3 pierced %|of it within 3|M3 bare %|M3 bad % max|M2 tris mean|M2 tris max|M2 between mean|M1 >max_push mean|M1 >max_push max|M1 deepest max|stuck max|hem dist mean|hem rise mean|reach max|\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"
            );
            for &(clip, _) in &order {
                let Some(v) = stats.get(&clip) else { continue };
                let s = |f: fn(&Sample) -> f32| stat(v.iter().map(|x| f(x)).collect());
                let _ = writeln!(
                    md,
                    "|{}|{}|{:.2}|{:.2}|{:.2}|{:.2}|{:.2}|{:.1}|{:.0}|{:.1}|{:.2}|{:.0}|{:.2}|{}|{:.2}|{:+.2}|{:.1}|",
                    clip_label(clip),
                    v.len(),
                    s(|x| x.bad_pct).mean,
                    s(|x| x.pierced_pct).mean,
                    s(|x| x.shallow_pct).mean,
                    s(|x| x.bare_pct).mean,
                    s(|x| x.bad_pct).max,
                    s(|x| x.tris as f32).mean,
                    s(|x| x.tris as f32).max,
                    s(|x| x.between as f32).mean,
                    s(|x| x.pts_push as f32).mean,
                    s(|x| x.pts_push as f32).max,
                    s(|x| x.depth_max).max,
                    v.iter().map(|x| x.stuck).max().unwrap_or(0),
                    s(|x| x.hem_mean).mean,
                    s(|x| x.hem_rise).mean,
                    s(|x| x.reach).max,
                );
            }
            md.push('\n');
        }
    }
}

pub(super) fn report(cfg: &Cfg<'_>, setup: &Setup, runs: &[RunOut], elapsed: std::time::Duration) -> (String, String) {
    let r = Report { cfg, setup, runs };
    let mut md = String::new();
    let mut json = String::from("{");
    let _ = writeln!(md, "# Dress visibility audit\n");
    let _ = writeln!(
        md,
        "Corpus: {} natural seeds x {} updates (seed sequence of the transition audit), sampled every {} updates; natural-sequence {}; forced pairs {}; {} threads; {:.0?} of wall time.\n",
        cfg.seeds,
        cfg.updates,
        cfg.every,
        if cfg.sequence { "on" } else { "off" },
        if cfg.forced { format!("on (1/{} of the pairs, blend class)", cfg.forced_stride) } else { "off".to_string() },
        cfg.threads,
        elapsed
    );
    let _ = writeln!(md, "## Facts of the dress and the body\n\n{}", setup.facts.text);
    let _ = writeln!(md, "## Corpus check\n");
    let holds = r.corpus_check(&mut md);
    let hidden: Vec<String> = Mode::ALL
        .into_iter()
        .map(|m| format!("{}: {}", m.name(), runs.iter().filter(|x| x.mode == m).map(|x| x.hidden).sum::<u32>()))
        .collect();
    let _ = writeln!(md, "- sampled updates skipped because the dress was not drawn: {}\n", hidden.join(", "));
    let _ = write!(
        json,
        "\"config\":{{\"seeds\":{},\"updates\":{},\"every\":{},\"sequence\":{},\"forced\":{},\"threads\":{},\"same_gameplay\":{holds}}},\"facts\":{},",
        cfg.seeds, cfg.updates, cfg.every, cfg.sequence, cfg.forced, cfg.threads, setup.facts.json
    );
    r.overall(&mut md, &mut json);
    json.push(',');
    r.deep(&mut md);
    r.hem(&mut md);
    r.rows(&mut md);
    r.between(&mut md);
    r.groups(&mut md);
    r.clips(&mut md);
    r.compare(&mut md, false);
    r.compare(&mut md, true);
    r.clips_leg(&mut md);
    r.shake(&mut md);
    r.clips_json(&mut json);
    json.push(',');
    let _ = writeln!(md, "\n## Worst instants\n");
    r.worst(&mut md, &mut json);
    json.push('}');
    (json, md)
}
