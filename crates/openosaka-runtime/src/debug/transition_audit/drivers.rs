//! The worlds of a run and the natural and forced drivers that play them.

use crate::debug::builtin_entries;
use openosaka_config::{Pacing, VisualOptions};
use openosaka_sim::action::{Command, Name, Params};
use openosaka_sim::registry::Kind;

use super::analysis::analyze;
use super::trace::step;
use super::{Capturer, Cfg, Class, FORCED_SEED, Output, RefStore, Trace, Visit, clip_name};
use crate::debug::audit::{AuditError, with_world};
use crate::world::Autonomous;
use crate::world::CameraPointer;
use crate::world::WorldSpec;

/// Worlds start from the original's fresh progression (no profile): the audit reads only the imported content.
pub(super) fn spec<'a>(cfg: &Cfg<'a>, pointer: &'a CameraPointer, smooth: bool, seed: u32) -> WorldSpec<'a> {
    let mut visual = VisualOptions::original();
    visual.smooth_transitions = smooth;
    WorldSpec {
        content: cfg.content,
        seed: Some(seed),
        world_seconds: None,
        date: Some(openosaka_sim::Date::FIXED),
        pacing: Pacing::Modern,
        visual,
        resolution: Some(1),
        camera_auto: None,
        hirahira: None,
        hidden_content: false,
        mod_options: Default::default(),
        menu: false,
        initialize: false,
        clip: false,
        audio: Some(false),
        volume: 0,
        mute_when_hidden: true,
        audio_device: None,
        headless: true,
        clicks: vec![],
        autobuy_ms: None,
        console: crate::world::Console::silent(),
        journal: None,
        pointer,
        persistence: None,
    }
}

fn list_bones_once(listed: &std::sync::Once, enabled: bool, print: impl FnOnce()) {
    if enabled {
        listed.call_once(print);
    }
}

pub(super) fn bone_names(world: &Autonomous<'_>, cfg: &Cfg<'_>) -> Vec<String> {
    list_bones_once(&cfg.listed_bones, cfg.list_bones, || {
        let pose = &world.sim.actor().pose;
        for (i, t) in pose.osaka().iter().enumerate() {
            eprintln!("[bone] {i} {} parent {:?}", t.name(), pose.parent(i).map(|p| pose.osaka()[p].name()));
        }
    });
    world.sim.actor().pose.osaka().iter().map(|t| t.name().to_string()).collect()
}

pub(super) fn natural(cfg: &Cfg<'_>, smooth: bool, seed: u32) -> Result<Output, AuditError> {
    let pointer = CameraPointer::default();
    with_world(spec(cfg, &pointer, smooth, seed), |input| {
        let mut world = input.build()?;
        let bones = bone_names(&world, cfg);
        let mut trace = Trace::new(bones.len(), cfg);
        trace.reserve(cfg.updates as usize);
        let mut capturer = Capturer::new(bones.len());
        for _ in 0..cfg.updates {
            step(&mut world, &mut capturer, &mut trace)?;
        }
        let (mut refs, mut raws) = (RefStore::default(), vec![]);
        analyze(&trace, cfg, smooth, seed, None, &mut refs, &mut raws);
        Ok(Output { raws, refs, bones, missing: 0, designated: 0 })
    })
    .map_err(|error| AuditError::World { context: format!("natural run, seed {seed}"), cause: error.to_string() })
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// One Hamiltonian-cycle visit list per `(d, start)`: transitions `i -> i+d (mod n)`.
pub(in crate::debug) fn cycles(pose: &[usize], stride: usize) -> Vec<Vec<usize>> {
    let n = pose.len();
    let mut out = vec![];
    for d in (1..n).filter(|d| (d - 1) % stride == 0) {
        let g = gcd(n, d);
        for start in 0..g {
            out.push((0..=n / g).map(|j| pose[(start + j * d) % n]).collect());
        }
    }
    // The repeats `A -> A` are no `i -> i+d` step (d = 0): one two-visit cycle each. Walks are left to the natural run (walk ->
    // walk waypoint chains): a forced second walk to a scripted target can stall in the same state.
    out.extend(
        pose.iter()
            .step_by(stride)
            .filter(|&&entry| !matches!(builtin_entries()[entry].kind, Kind::Walk { .. }))
            .map(|&entry| vec![entry, entry]),
    );
    out
}

/// Plays `visits` (first is a hard cut from whatever runs) and returns once the last one has run `window` frames. `advance` steps
/// the world by one update (and may observe it).
pub(in crate::debug) fn drive(
    world: &mut Autonomous<'_>,
    advance: &mut dyn FnMut(&mut Autonomous<'_>) -> Result<(), AuditError>,
    visits: &[Visit],
    cfg: &Cfg<'_>,
    estimate: &mut [f32; 3],
) -> Result<(), AuditError> {
    let play = cfg.walk_frames() as f32;
    let mut pushed = 0;
    let push = |world: &mut Autonomous<'_>, visit: &Visit, estimate: &mut [f32; 3]| -> Result<usize, AuditError> {
        let walk_target = match builtin_entries()[visit.entry].kind {
            Kind::Walk { rate } => {
                let distance = rate * play;
                // Walk back toward the origin so repeated walk visits stay inside the room.
                Some([estimate[0] + if estimate[0] > 0.0 { -distance } else { distance }, 0.0, estimate[2]])
            }
            _ => None,
        };
        if visit.blend {
            let blend =
                Params::copy_of(&["0".to_owned(), format!("{}", cfg.blend)]).map_err(|_| AuditError::BlendRejected)?;
            if !world.sim.push_command(&Command { name: Name::fixed("blend"), params: blend }) {
                return Err(AuditError::BlendRejected);
            }
        }
        let name = builtin_entries()[visit.entry].action;
        // A walk takes its target, every other clip the play time (none: it plays to its end).
        let params = match walk_target {
            Some(target) => Ok(Params::floats(&[target[0], target[2]])),
            None if cfg.play_ms <= 0.0 => Ok(Params::NONE),
            None => Params::copy_of(&[format!("{}t", cfg.play_ms as i32)]),
        };
        let rejected = || AuditError::Rejected { script: None, command: Name::fixed(name) };
        let params = params.map_err(|_| rejected())?;
        if !world.sim.push_command(&Command { name: Name::fixed(name), params }) {
            return Err(rejected());
        }
        // A clip leaves the root where the previous action ended; only walks move the estimate.
        if let Some(target) = walk_target {
            *estimate = target;
        }
        Ok(1 + usize::from(visit.blend))
    };
    // The queue stays one visit ahead so the blend marker and the next clip are queued before the current one ends. (A waypoint
    // the controller inserts before a walk is dispatched ahead of it and leaves the walk queued, so that visit counts as started
    // when the walk itself starts.) A visit
    // has started once its clip left the queue: counting commands, not watching `current`, because a clip queued without a
    // duration token can be as short as one update (the `Handle` clips of the props) and is never seen current.
    let mut queued = 0;
    let mut ends = Vec::with_capacity(visits.len());
    for visit in visits.iter().take(2) {
        queued += push(world, visit, estimate)?;
        ends.push(queued);
        pushed += 1;
    }
    let (mut started, mut tail, mut history) = (0, 0, Vec::<(u8, bool, Option<usize>, usize)>::new());
    // A visit may take this long since the previous one started: clips queued without a duration token (`play_ms` 0) play to
    // their end, so a total budget scaled by the play time would run out in the middle of a cycle. The floor lets a still-running
    // slow walk of the previous cycle finish before a two-visit cycle starts.
    let stall = 4 * (cfg.play_frames() + cfg.blend as usize + 40) + 6000;
    let mut since_start = 0;
    while since_start <= stall {
        since_start += 1;
        advance(world)?;
        let c = world.sim.controller();
        let now = (c.state().as_u8(), c.blending(), c.current(), c.queue_len());
        if history.last() != Some(&now) {
            history.push(now);
        }
        let taken = queued - c.queue_len();
        while started < pushed && ends[started] <= taken {
            started += 1;
            since_start = 0;
            if pushed < visits.len() {
                queued += push(world, &visits[pushed], estimate)?;
                ends.push(queued);
                pushed += 1;
            }
        }
        if started == visits.len() {
            tail += 1;
            if tail >= cfg.window {
                return Ok(());
            }
        }
    }
    let c = world.sim.controller();
    let words = c.current().map_or_else(String::new, |i| {
        format!(
            ", words {:?} dt {} shop {}",
            world.sim.objects().snapshot(i).map(f32::from_bits),
            world.sim.last_dt(),
            world.sim.shop().open
        )
    });
    let recent: Vec<String> = history
        .iter()
        .rev()
        .take(12)
        .rev()
        .map(|(state, blending, current, queued)| format!("({state}, {blending}, {}, {queued})", clip_name(*current)))
        .collect();
    Err(AuditError::Stalled {
        detail: format!(
            "forced drive did not finish ({} of {} visits): state {} current {:?} pending {:?} blending {} queue {:?}, last visit {}; recent (state, blending, current, queued): {}{words}",
            pushed,
            visits.len(),
            c.state().as_u8(),
            clip_name(c.current()),
            c.pending(),
            c.blending(),
            c.queue_names().collect::<Vec<_>>(),
            builtin_entries()[visits[pushed - 1].entry].action,
            recent.join(" ")
        ),
    })
}

pub(super) fn forced(
    cfg: &Cfg<'_>,
    smooth: bool,
    class: Class,
    worker: usize,
    workers: usize,
) -> Result<Output, AuditError> {
    let pointer = CameraPointer::default();
    let pose_entries: Vec<usize> = (0..builtin_entries().len())
        .filter(|&i| matches!(builtin_entries()[i].kind, Kind::Clip { .. } | Kind::Walk { .. } | Kind::Wrapper { .. }))
        .collect();
    let mut all = cycles(&pose_entries, cfg.stride);
    // Worker `w` runs cycles `w, w + workers, ...` in order on one persistent world, so a run is deterministic for a thread
    // count (a cycle's context is the cycles before it on its worker). `--pair from,to` replays exactly the owning
    // worker's cycles up to the pair's (same `--threads` and `--forced-stride` as the run being reproduced);
    // with 3+ names, that sequence alone on a fresh world.
    let mut jobs: Vec<usize> = (worker..all.len()).step_by(workers.max(1)).collect();
    if let Some(pair) = &cfg.pair {
        let find =
            |name: &str| {
                pose_entries.iter().copied().find(|&i| builtin_entries()[i].action == name).ok_or_else(|| {
                    AuditError::UnknownClip { option: "pair", pose_bearing: true, name: name.to_string() }
                })
            };
        let names = pair.split(',').map(find).collect::<Result<Vec<_>, _>>()?;
        if let [from, to] = names[..] {
            let owner = all
                .iter()
                .position(|c| c.windows(2).any(|w| w == [from, to]))
                .ok_or_else(|| AuditError::PairInNoCycle { pair: pair.clone() })?;
            jobs.retain(|&j| j % workers.max(1) == owner % workers.max(1) && j <= owner);
        } else {
            all = vec![names];
            jobs = if worker == 0 { vec![0] } else { vec![] };
        }
        if jobs.is_empty() {
            return Ok(Output { raws: vec![], refs: RefStore::default(), bones: vec![], missing: 0, designated: 0 });
        }
    }
    with_world(spec(cfg, &pointer, smooth, FORCED_SEED), |input| {
        let mut world = input.build()?;
        world.sim.set_scripted_only(true);
        let bones = bone_names(&world, cfg);
        for (i, entry) in builtin_entries().iter().enumerate() {
            if world.sim.objects().name(i) != entry.action {
                return Err(AuditError::RegistryOrder { index: i, action: entry.action }.into());
            }
        }
        let (mut trace, mut capturer) = (Trace::new(bones.len(), cfg), Capturer::new(bones.len()));
        let mut estimate = openosaka_sim::predicate::actor_position(world.sim.actor());
        let (mut refs, mut raws, mut missing, mut designated) = (RefStore::default(), vec![], 0, 0);
        for &job in &jobs {
            let cycle = &all[job];
            trace.clear();
            let visits: Vec<Visit> = cycle
                .iter()
                .enumerate()
                .map(|(k, &entry)| Visit { entry, blend: class == Class::Blend && k > 0 })
                .collect();
            drive(&mut world, &mut |world| step(world, &mut capturer, &mut trace), &visits, cfg, &mut estimate)?;
            let pairs: Vec<(usize, usize)> = cycle.windows(2).map(|w| (w[0], w[1])).collect();
            designated += pairs.len();
            let matched = analyze(&trace, cfg, smooth, FORCED_SEED, Some(&pairs), &mut refs, &mut raws);
            missing += pairs.len().saturating_sub(matched);
        }
        Ok(Output { raws, refs, bones, missing, designated })
    })
    .map_err(|error| AuditError::World { context: format!("forced run, worker {worker}"), cause: error.to_string() })
}

/// Runs `work(0..threads)` on scoped threads; the first error of a worker is the error of the run.
pub(super) fn parallel<F: Fn(usize) -> Result<Output, AuditError> + Sync>(
    threads: usize,
    work: F,
) -> Result<Vec<Output>, AuditError> {
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|t| {
                let work = &work;
                scope.spawn(move || work(t))
            })
            .collect();
        handles.into_iter().map(|handle| handle.join().unwrap_or(Err(AuditError::WorkerPanicked))).collect()
    })
}

pub(super) fn merge(outputs: Vec<Output>) -> Output {
    let mut merged = Output { raws: vec![], refs: RefStore::default(), bones: vec![], missing: 0, designated: 0 };
    for o in outputs {
        merged.raws.extend(o.raws);
        merged.refs.merge(&o.refs);
        merged.missing += o.missing;
        merged.designated += o.designated;
        if merged.bones.is_empty() {
            merged.bones = o.bones;
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_audit_lists_bones_once_despite_parallel_worlds() {
        let output = std::sync::Mutex::new(Vec::new());
        for bone in ["first content", "second content"] {
            let listed = std::sync::Once::new();
            list_bones_once(&listed, false, || output.lock().unwrap().push("disabled"));
            std::thread::scope(|scope| {
                for _ in 0..8 {
                    scope.spawn(|| list_bones_once(&listed, true, || output.lock().unwrap().push(bone)));
                }
            });
        }
        assert_eq!(*output.lock().unwrap(), ["first content", "second content"]);
    }
}
