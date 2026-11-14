//! The worst instants: the ranked lists of the report, each instant against the other modes, and their JSON.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use super::stats::{Key, clip_label, clip_pair, key};
use super::{Group, JSON_LIST, Mode, Report, SEPARATION, Sample};

impl Report<'_> {
    fn instant_line(&self, s: &Sample, others: &[(Mode, Option<&Sample>)]) -> String {
        let one = |s: &Sample| {
            format!(
                "M1 {}/{} d{:.2} stuck {}; M2 {} (between {}) d{:.2}; M3 {:.1}% (p {:.1} b {:.1}); M4 hem {:.1} rise {:+.1} reach {:.1}; L1 {}/{} d{:.2} stuck {}; L2 {} d{:.2}",
                s.pts_seen,
                s.pts_push,
                s.depth_max,
                s.stuck,
                s.tris,
                s.between,
                s.tri_depth,
                s.bad_pct,
                s.pierced_pct,
                s.bare_pct,
                s.hem_mean,
                s.hem_rise,
                s.reach,
                s.l1_seen,
                s.l1_push,
                s.l1_depth,
                s.l_stuck,
                s.l2_tris,
                s.l2_depth
            )
        };
        let mut line = format!("|{} {}|{}|`{}`|modern: {}|", s.group.name(), s.id, s.update, clip_pair(s), one(s));
        for (mode, other) in others {
            match other {
                Some(o) if o.clip == s.clip => {
                    let _ = write!(line, "{}: {}|", mode.name(), one(o));
                }
                Some(o) => {
                    let _ = write!(line, "{}: CLIP DIFFERS (`{}`) {}|", mode.name(), clip_label(o.clip), one(o));
                }
                None => {
                    let _ = write!(line, "{}: no sample|", mode.name());
                }
            }
        }
        line
    }

    fn worst_table(&self, md: &mut String, title: &str, picks: &[&Sample]) {
        let _ = writeln!(md, "\n### {title}\n");
        let modes: Vec<Mode> = self.present_modes().into_iter().filter(|m| *m != Mode::Modern).collect();
        let _ = writeln!(
            md,
            "|run|update|clip|{}|\n|---|---|---|---|{}",
            std::iter::once("modern".to_string())
                .chain(modes.iter().map(|m| m.name().to_string()))
                .collect::<Vec<_>>()
                .join("|"),
            "---|".repeat(modes.len())
        );
        let indexes: Vec<(Mode, HashMap<Key, &Sample>)> = modes.iter().map(|m| (*m, self.index(*m))).collect();
        for s in picks {
            let others: Vec<(Mode, Option<&Sample>)> =
                indexes.iter().map(|(m, idx)| (*m, idx.get(&key(s)).copied())).collect();
            let _ = writeln!(md, "{}", self.instant_line(s, &others));
        }
    }

    /// The worst instants of `modern` (by `f`), and where `modern` is worst relative to `original`.
    pub(super) fn worst(&self, md: &mut String, json: &mut String) {
        let modern: Vec<&Sample> = self.samples(Mode::Modern).collect();
        if modern.is_empty() {
            return;
        }
        let original = self.index(Mode::Original);
        fn top<'s>(mut v: Vec<&'s Sample>, by: &dyn Fn(&Sample) -> f32, n: usize) -> Vec<&'s Sample> {
            v.sort_by(|a, b| by(b).total_cmp(&by(a)).then(key(a).cmp(&key(b))));
            let mut picked: Vec<&Sample> = Vec::new();
            for s in v {
                if picked.len() == n {
                    break;
                }
                if picked.iter().all(|p| {
                    (p.group, p.id) != (s.group, s.id)
                        || if s.group == Group::Forced {
                            (p.from, p.clip) != (s.from, s.clip)
                        } else {
                            p.update.abs_diff(s.update) >= SEPARATION
                        }
                }) {
                    picked.push(s);
                }
            }
            picked
        }
        let natural: Vec<&Sample> = modern.iter().copied().filter(|s| s.group == Group::Natural).collect();
        let m2 = |s: &Sample| s.tris as f32 + s.tri_depth * 0.001;
        let m3 = |s: &Sample| s.bad_pct;
        let l2 = |s: &Sample| s.l2_tris as f32 + s.l2_depth * 0.001;
        let forced: Vec<&Sample> = modern.iter().copied().filter(|s| s.group == Group::Forced).collect();
        let delta =
            |f: &dyn Fn(&Sample) -> f32, s: &Sample| original.get(&key(s)).map_or(f32::NEG_INFINITY, |o| f(s) - f(o));
        let lists: [(&str, &str, Vec<&Sample>); 9] = [
            (
                "worst_m2",
                "Worst instants in `modern` by M2 (triangles pierced deeper than 1.0 in a collider, then the depth)",
                top(modern.clone(), &m2, JSON_LIST),
            ),
            (
                "worst_m3",
                "Worst instants in `modern` by M3 (pierced + bare share of the covered-at-rest vertices)",
                top(modern.clone(), &m3, JSON_LIST),
            ),
            (
                "worst_m2_natural",
                "Worst instants in `modern` by M2, natural seeds only (the ones a picture can replay)",
                top(natural.clone(), &m2, JSON_LIST),
            ),
            (
                "worst_m3_natural",
                "Worst instants in `modern` by M3, natural seeds only (the ones a picture can replay)",
                top(natural.clone(), &m3, JSON_LIST),
            ),
            (
                "worst_vs_original_m3",
                "Instants where `modern` is worst relative to `original` by M3 (modern - original, same seed and update)",
                top(modern.clone(), &|s| delta(&m3, s), JSON_LIST),
            ),
            (
                "worst_vs_original_m2",
                "Instants where `modern` is worst relative to `original` by M2 (modern - original, same seed and update)",
                top(modern.clone(), &|s| delta(&m2, s), JSON_LIST),
            ),
            (
                "worst_l2",
                "Worst instants in `modern` by L2 (triangles with no pinned vertex deeper than 1.0 in a leg row, then the depth)",
                top(modern.clone(), &l2, JSON_LIST),
            ),
            (
                "worst_l2_natural",
                "Worst instants in `modern` by L2, natural seeds only (the ones a picture can replay)",
                top(natural.clone(), &l2, JSON_LIST),
            ),
            (
                "worst_l2_forced",
                "Worst instants in `modern` by L2, forced pairs only (`from -> clip`; one instant per pair)",
                top(forced, &l2, JSON_LIST),
            ),
        ];
        let indexes: Vec<(Mode, HashMap<Key, &Sample>)> =
            self.present_modes().into_iter().map(|m| (m, self.index(m))).collect();
        json.push_str("\"lists\":{");
        for (k, (name, title, picks)) in lists.iter().enumerate() {
            let shown: Vec<&Sample> = picks.iter().take(self.cfg.list).copied().collect();
            self.worst_table(md, title, &shown);
            let _ = write!(json, "{}\"{name}\":[", if k == 0 { "" } else { "," });
            for (j, s) in picks.iter().enumerate() {
                let _ = write!(json, "{}{}", if j == 0 { "" } else { "," }, instant_json(s, &indexes));
            }
            json.push(']');
        }
        // Ordinary instants (natural seeds): the clips by frequency, one instant each: the sample at the clip's median M3 share.
        let mut by_clip: BTreeMap<u16, Vec<&Sample>> = BTreeMap::new();
        for s in &natural {
            by_clip.entry(s.clip).or_default().push(s);
        }
        let mut frequent: Vec<(u16, Vec<&Sample>)> = by_clip.into_iter().filter(|(clip, _)| *clip != 0).collect();
        frequent.sort_by_key(|(clip, v)| (std::cmp::Reverse(v.len()), *clip));
        let _ = write!(json, ",\"ordinary\":[");
        for (j, (clip, v)) in frequent.iter().take(JSON_LIST).enumerate() {
            let mut sorted: Vec<&Sample> = v.clone();
            sorted.sort_by(|a, b| a.bad_pct.total_cmp(&b.bad_pct));
            let middle = sorted[sorted.len() / 2];
            let _ = write!(
                json,
                "{}{{\"clip\":\"{}\",\"samples\":{},\"pick\":{}}}",
                if j == 0 { "" } else { "," },
                clip_label(*clip),
                v.len(),
                instant_json(middle, &indexes)
            );
        }
        json.push_str("]}");
    }
}

fn instant_json(s: &Sample, indexes: &[(Mode, HashMap<Key, &Sample>)]) -> String {
    let one = |s: &Sample| {
        format!(
            "{{\"clip\":\"{}\",\"from\":\"{}\",\"m1_seen\":{},\"m1_push\":{},\"m1_depth\":{:.3},\"stuck\":{},\"m2_tris\":{},\"m2_between\":{},\"m2_depth\":{:.3},\"m3_pierced\":{:.3},\"m3_bare\":{:.3},\"m3_bad\":{:.3},\"m3_shallow\":{:.3},\"hem\":{:.3},\"rise\":{:.3},\"reach\":{:.3},\"solver_depth\":{:.4},\"l1_seen\":{},\"l1_push\":{},\"l1_depth\":{:.3},\"l_stuck\":{},\"l2_tris\":{},\"l2_depth\":{:.3},\"stretch_125\":{:.3},\"stretch_150\":{:.3},\"stretch_max\":{:.3},\"still\":{},\"jit_mean\":{:.5},\"jit_p99\":{:.5},\"jit_max\":{:.5}}}",
            clip_label(s.clip),
            clip_label(s.from),
            s.pts_seen,
            s.pts_push,
            s.depth_max,
            s.stuck,
            s.tris,
            s.between,
            s.tri_depth,
            s.pierced_pct,
            s.bare_pct,
            s.bad_pct,
            s.shallow_pct,
            s.hem_mean,
            s.hem_rise,
            s.reach,
            s.solver_depth,
            s.l1_seen,
            s.l1_push,
            s.l1_depth,
            s.l_stuck,
            s.l2_tris,
            s.l2_depth,
            s.stretch_125,
            s.stretch_150,
            s.stretch_max,
            s.still,
            s.jit_mean,
            s.jit_p99,
            s.jit_max
        )
    };
    let mut out = format!(
        "{{\"group\":\"{}\",\"id\":{},\"update\":{},\"clip\":\"{}\",\"from\":\"{}\"",
        s.group.name(),
        s.id,
        s.update,
        clip_label(s.clip),
        clip_label(s.from)
    );
    for (mode, index) in indexes {
        match index.get(&key(s)) {
            Some(o) => {
                let _ = write!(out, ",\"{}\":{}", mode.name(), one(o));
            }
            None => {
                let _ = write!(out, ",\"{}\":null", mode.name());
            }
        }
    }
    out.push('}');
    out
}
