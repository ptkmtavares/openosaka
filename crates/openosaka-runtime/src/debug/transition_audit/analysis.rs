//! Finding the transitions of a trace and the peaks of the metrics over each one.

use std::fmt::Write as _;

use openosaka_sim::registry::Kind;

use super::{Cfg, Class, Cluster, Raw, RefStore, Scope, Trace};

/// Boundary events merged while the controller is mid-transition; classes by what the frames show.
fn clusters(trace: &Trace) -> Vec<Cluster> {
    let info = &trace.info;
    let steady = |f: usize| info[f].state == 1 && !info[f].blending;
    // The action named by the controller as of each frame (state 0 keeps the previous one).
    let mut named = Vec::with_capacity(info.len());
    let mut last = None;
    for i in info {
        if i.current.is_some() {
            last = i.current;
        }
        named.push(last);
    }
    let events: Vec<usize> = (3..info.len()).filter(|&f| info[f].event).collect();
    let mut out: Vec<Cluster> = Vec::new();
    let mut index = 0;
    while index < events.len() {
        let start = events[index];
        let mut end = start;
        index += 1;
        while index < events.len() && (events[index] - end <= 2 || (end + 1..events[index]).all(|f| !steady(f))) {
            end = events[index];
            index += 1;
        }
        let (from, to) = (named[start - 1], named[end]);
        let blending = (start..=end).any(|f| info[f].blending);
        let actions = (start..=end).any(|f| info[f].action_event);
        let class = if blending {
            Class::Blend
        } else if actions {
            Class::Hard
        } else {
            Class::WalkEvent
        };
        out.push(Cluster { start, end, from, to, class });
    }
    out
}

/// Ordinary samples go to `refs`; each cluster becomes a `Raw`. `wanted`: the designated forced transitions `(from, to)`; other
/// clusters are dropped when `wanted` is `Some`.
#[expect(clippy::needless_range_loop, reason = "index loop over parallel fixed-size arrays")]
pub(super) fn analyze(
    trace: &Trace,
    cfg: &Cfg,
    smooth: bool,
    seed: u32,
    wanted: Option<&[(usize, usize)]>,
    refs: &mut RefStore,
    out: &mut Vec<Raw>,
) -> usize {
    let found = clusters(trace);
    let frames = trace.frames();
    let mut covered = vec![false; frames];
    let mut windows = Vec::with_capacity(found.len());
    for (k, cluster) in found.iter().enumerate() {
        let next = found.get(k + 1).map_or(frames, |n| n.start);
        let end = (cluster.end + cfg.window).min(next.saturating_sub(1)).min(frames - 1);
        // Ordinary motion excludes the transition itself and, with the smoother on, its residual window; the
        // raw (`off`) presentation has no residual, so only a short guard is needed.
        let guard = if smooth { end } else { (cluster.end + 3).min(end) };
        for f in cluster.start.saturating_sub(2)..=guard {
            covered[f] = true;
        }
        windows.push(end);
    }
    for f in 3..frames {
        let i = trace.info[f];
        // A running walk (`Kind::Walk`, state 2; the controller reports it as blending) is ordinary motion at walking
        // speed even though its start and end events merge into one cluster: only frames near an event are excluded.
        let walking = i.state == 2
            && i.current
                .and_then(|current| cfg.entry(current))
                .is_some_and(|entry| matches!(entry.kind, Kind::Walk { .. }))
            && !(f - 3..=f).any(|g| trace.info[g].event);
        if !walking && (covered[f] || i.event || i.state != 1 || i.blending) {
            continue;
        }
        for bone in 0..trace.bones {
            refs.add(i.current, bone, trace.metrics(f, bone).0);
        }
        if let Some(anatomy) = &trace.anatomy {
            anatomy.note(trace, f, &mut refs.poses);
        }
    }
    let mut matched = 0;
    for (cluster, &end) in found.iter().zip(&windows) {
        if let Some(pairs) = wanted {
            let (Some(from), Some(to)) = (cluster.from, cluster.to) else { continue };
            if !pairs.contains(&(from, to)) {
                continue;
            }
            matched += 1;
        }
        let mut raw = Raw {
            from: cluster.from,
            to: cluster.to,
            class: cluster.class,
            seed,
            frame: cluster.start,
            peaks: vec![[0.0; 6]; trace.bones],
            source_peaks: vec![[0.0; 6]; trace.bones],
            reset_peaks: vec![[0.0; 6]; trace.bones],
            auth_peaks: vec![[0.0; 4]; trace.bones],
            auth_source_peaks: vec![[0.0; 4]; trace.bones],
            auth_masked: vec![[0.0; 2]; trace.bones],
            looks: trace
                .anatomy
                .as_ref()
                .filter(|_| end > cluster.end)
                .map(|anatomy| anatomy.judge(trace, (cluster.start, cluster.end, end), cfg.book.get())),
            body_step: 0.0,
            cut: (cluster.start..=end).any(|frame| trace.info[frame].cut),
            tr_peak: 0.0,
            overshoot_rot: 0.0,
            overshoot_tr: 0.0,
            settle_frames: 0,
            unsettled: false,
            cloth_peak: 0.0,
            body_mean_peak: 0.0,
            body_max_peak: 0.0,
        };
        let f0 = cluster.start;
        for f in f0..=end {
            raw.cloth_peak = raw.cloth_peak.max(trace.cloth[f]);
            raw.body_mean_peak = raw.body_mean_peak.max(trace.body[f][0]);
            raw.body_max_peak = raw.body_max_peak.max(trace.body[f][1]);
        }
        // `--dump from,to[:bone];from,to[:bone]...` (bone index; default the largest position acceleration).
        let dump_bone = cfg.dump.as_deref().and_then(|list| {
            list.split(';').find_map(|entry| {
                let (pair, bone) = entry.split_once(':').map_or((entry, None), |(p, b)| (p, b.parse().ok()));
                (pair == format!("{},{}", cfg.clip_name(cluster.from), cfg.clip_name(cluster.to))).then_some(bone)
            })
        });
        if let Some(chosen) = dump_bone
            && cfg.dump_frame.is_none_or(|frame| frame == cluster.start)
        {
            // Per-frame presented state of one bone for diagnosing a pair; `--list-bones` lists indices, names and parents.
            let bone = chosen.or(cfg.dump_bone).unwrap_or_else(|| {
                (0..trace.bones)
                    .max_by(|&a, &b| {
                        let peak =
                            |bone: usize| (f0.max(2)..=end).map(|f| trace.metrics(f, bone).0[3]).fold(0.0, f32::max);
                        peak(a).total_cmp(&peak(b))
                    })
                    .unwrap_or(0)
            });
            let mut text = format!(
                "[dump] {}->{} frame0 {f0} bone index {bone}\n",
                cfg.clip_name(cluster.from),
                cfg.clip_name(cluster.to)
            );
            for f in f0.saturating_sub(3).max(3)..=end {
                let i = trace.at(f, bone);
                let (metrics, _) = trace.metrics(f, bone);
                let scope = match trace.scope(f, bone) {
                    Scope::Full => "full",
                    Scope::Excess => "excess",
                    Scope::Reset => "reset",
                };
                let _ = writeln!(
                    text,
                    "[dump] frame {f} {scope} m {:.4?} ex {:.3?} state {}{} blend {} wp {:?} auth_wp {:?} tl {:?} rv {:?} auth_rv {:?} res_rot {:.4} res_tr {:.3} inst {:?}",
                    &metrics[..4],
                    trace.excess(f, bone),
                    trace.info[f].state,
                    if trace.info[f].event { "E" } else { "" },
                    trace.info[f].blending,
                    trace.wp[i],
                    trace.twp[i],
                    trace.tl[i],
                    trace.rv[i],
                    trace.trv[i],
                    trace.rr[i],
                    trace.tr[i],
                    trace.inst[f]
                );
            }
            // Bones whose presented orientation steps by more than 1 rad in a frame (source flips).
            for f in f0..=end {
                let flips: Vec<_> = (0..trace.bones).filter(|&b| trace.metrics(f, b).0[0] > 1.0).collect();
                if !flips.is_empty() {
                    let _ = writeln!(text, "[dump] flips frame {f}: {flips:?}");
                }
            }
            eprint!("{text}");
        }
        raw.body_step = (f0..=end).map(|f| trace.body_step(f)).fold(0.0, f32::max);
        let mut last_unsettled = None;
        for bone in (0..trace.bones).filter(|&bone| trace.judged[bone]) {
            let start_rot = (f0..=(f0 + 1).min(end)).map(|f| trace.rr[trace.at(f, bone)]).fold(0.0, f32::max);
            let start_tr = (f0..=(f0 + 1).min(end)).map(|f| trace.tr[trace.at(f, bone)]).fold(0.0, f32::max);
            for f in f0..=end {
                let (mut values, tl) = trace.metrics(f, bone);
                // Per frame, not per transition: only the frames whose window holds a jump of the body lose their position metrics.
                let jumping = !cfg.plain && trace.teleporting(f, cfg.teleport);
                let skip_position = jumping || !trace.placed[bone];
                if skip_position {
                    values[1] = 0.0;
                    values[3] = 0.0;
                }
                let scope = trace.scope(f, bone);
                let sink = match scope {
                    Scope::Reset => &mut raw.reset_peaks[bone],
                    Scope::Excess => &mut raw.source_peaks[bone],
                    Scope::Full => &mut raw.peaks[bone],
                };
                for (peak, value) in sink.iter_mut().zip(values) {
                    *peak = peak.max(value);
                }
                if scope == Scope::Excess {
                    // A pop the layer adds is one the viewer sees: what it adds to a turn of half a round swings while the
                    // presented pose is smooth, and undoes a pop of the source.
                    let mut layer = trace.excess(f, bone);
                    for (added, &seen) in layer.iter_mut().zip(&values) {
                        *added = added.min(seen);
                    }
                    if skip_position {
                        layer[1] = 0.0;
                        layer[3] = 0.0;
                    }
                    for (peak, value) in raw.peaks[bone].iter_mut().zip(layer.into_iter().chain([values[4], values[5]]))
                    {
                        *peak = peak.max(value);
                    }
                }
                raw.tr_peak = raw.tr_peak.max(tl);
                let auth_full = trace.authoritative(f, bone);
                let auth = if skip_position { [auth_full[0], 0.0, auth_full[2], 0.0] } else { auth_full };
                if jumping && trace.placed[bone] && scope == Scope::Full {
                    raw.auth_masked[bone][0] = raw.auth_masked[bone][0].max(auth_full[1]);
                    raw.auth_masked[bone][1] = raw.auth_masked[bone][1].max(auth_full[3]);
                }
                match scope {
                    Scope::Full => {
                        for (peak, value) in raw.auth_peaks[bone].iter_mut().zip(auth) {
                            *peak = peak.max(value);
                        }
                    }
                    Scope::Excess => {
                        for (peak, value) in raw.auth_source_peaks[bone].iter_mut().zip(auth) {
                            *peak = peak.max(value);
                        }
                    }
                    Scope::Reset => {}
                }
                let (rr, tr) = (trace.rr[trace.at(f, bone)], trace.tr[trace.at(f, bone)]);
                if f > f0 + 1 {
                    raw.overshoot_rot = raw.overshoot_rot.max(rr - start_rot);
                    raw.overshoot_tr = raw.overshoot_tr.max(tr - start_tr);
                }
                if rr > 0.005 || tr > 0.05 {
                    last_unsettled = Some(last_unsettled.map_or(f, |l: usize| l.max(f)));
                }
            }
        }
        if let Some(last) = last_unsettled {
            raw.settle_frames = (last + 1).saturating_sub(cluster.end);
            raw.unsettled = last == end && end - f0 + 1 >= cfg.window;
        }
        out.push(raw);
    }
    matched
}
