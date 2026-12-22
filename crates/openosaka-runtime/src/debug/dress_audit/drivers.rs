//! Running the corpus: the world of each run, the natural, natural-sequence and forced drivers and the worker threads.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::debug::builtin_entries;
use openosaka_config::Pacing;
use openosaka_content::ContentStore;
use openosaka_sim::registry::Kind;

use super::{Cfg, Group, Mode, Observer, RunOut, Setup};
use crate::debug::audit::{AuditError, with_world};
use crate::debug::transition_audit::{
    Cfg as TransitionCfg, FORCED_SEED, Script, Visit, cycles, drive, drive_script, natural_seed, scripts,
};
use crate::world::Autonomous;
use crate::world::CameraPointer;
use crate::world::WorldSpec;

pub(super) fn spec<'a>(
    content: &'a ContentStore,
    mode: Mode,
    pointer: &'a CameraPointer,
    seed: u32,
    resolution: u8,
) -> WorldSpec<'a> {
    WorldSpec {
        content,
        seed: Some(seed),
        world_seconds: None,
        date: Some(openosaka_sim::Date::FIXED),
        pacing: Pacing::Modern,
        visual: mode.visual(),
        resolution: Some(resolution),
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

/// The medium canvas, the one of the transition audit.
pub(super) const MEDIUM: u8 = 1;

/// One observed update: the world pass, then the observer's look at it.
pub(super) fn observed_pass(world: &mut Autonomous<'_>, observer: &mut Observer<'_>) -> Result<(), AuditError> {
    world.pass(1, false).map_err(|error| AuditError::Pass { cause: error.to_string() })?;
    observer.after(world)
}

fn natural(setup: &Setup, cfg: &Cfg<'_>, mode: Mode, index: u32) -> Result<RunOut, AuditError> {
    let pointer = CameraPointer::default();
    let seed = natural_seed(index);
    with_world(spec(cfg.content, mode, &pointer, seed, MEDIUM), |input| {
        let mut world = input.build()?;
        let mut observer = Observer::new(setup, cfg, mode, Group::Natural, seed);
        for _ in 0..cfg.updates {
            observed_pass(&mut world, &mut observer)?;
        }
        Ok(observer.finish())
    })
    .map_err(|error| AuditError::World {
        context: format!("natural run, seed {seed}, {}", mode.name()),
        cause: error.to_string(),
    })
}

fn sequence(
    setup: &Setup,
    cfg: &Cfg<'_>,
    transition: &TransitionCfg<'_>,
    mode: Mode,
    worker: usize,
) -> Result<RunOut, AuditError> {
    let pointer = CameraPointer::default();
    with_world(spec(cfg.content, mode, &pointer, FORCED_SEED, MEDIUM), |input| {
        let mut world = input.build()?;
        world.sim.set_scripted_only(true);
        let all: Vec<Script> = scripts(world.tables, world.sim.action_origins(), transition.scripts())?;
        let mut observer = Observer::new(setup, cfg, mode, Group::Sequence, worker as u32);
        for script in all.iter().skip(worker).step_by(cfg.threads.max(1)) {
            drive_script(&mut world, &mut |world| observed_pass(world, &mut observer), script, transition)?;
        }
        Ok(observer.finish())
    })
    .map_err(|error| AuditError::World {
        context: format!("sequence run, worker {worker}, {}", mode.name()),
        cause: error.to_string(),
    })
}

fn forced(
    setup: &Setup,
    cfg: &Cfg<'_>,
    transition: &TransitionCfg<'_>,
    mode: Mode,
    worker: usize,
) -> Result<RunOut, AuditError> {
    let pointer = CameraPointer::default();
    let pose_entries: Vec<usize> = (0..builtin_entries().len())
        .filter(|&i| matches!(builtin_entries()[i].kind, Kind::Clip { .. } | Kind::Walk { .. } | Kind::Wrapper { .. }))
        .collect();
    let all = cycles(&pose_entries, cfg.forced_stride);
    with_world(spec(cfg.content, mode, &pointer, FORCED_SEED, MEDIUM), |input| {
        let mut world = input.build()?;
        world.sim.set_scripted_only(true);
        let mut observer = Observer::new(setup, cfg, mode, Group::Forced, worker as u32);
        let mut estimate = openosaka_sim::predicate::actor_position(world.sim.actor());
        for job in (worker..all.len()).step_by(cfg.threads.max(1)) {
            let visits: Vec<Visit> =
                all[job].iter().enumerate().map(|(k, &entry)| Visit { entry, blend: k > 0 }).collect();
            drive(&mut world, &mut |world| observed_pass(world, &mut observer), &visits, transition, &mut estimate)?;
        }
        Ok(observer.finish())
    })
    .map_err(|error| AuditError::World {
        context: format!("forced run, worker {worker}, {}", mode.name()),
        cause: error.to_string(),
    })
}

#[derive(Clone, Copy)]
enum Job {
    Natural(u32),
    Sequence(usize),
    Forced(usize),
}

pub(super) fn run_all(setup: &Setup, cfg: &Cfg<'_>, transition: &TransitionCfg<'_>) -> Result<Vec<RunOut>, AuditError> {
    let mut jobs: Vec<(Mode, Job)> = vec![];
    for &mode in &cfg.modes {
        jobs.extend((0..cfg.seeds).map(|i| (mode, Job::Natural(i))));
        if cfg.sequence {
            jobs.extend((0..cfg.threads).map(|w| (mode, Job::Sequence(w))));
        }
        if cfg.forced {
            jobs.extend((0..cfg.threads).map(|w| (mode, Job::Forced(w))));
        }
    }
    let next = AtomicUsize::new(0);
    let failed = AtomicBool::new(false);
    let started = std::time::Instant::now();
    let results = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..cfg.threads)
            .map(|_| {
                scope.spawn(|| {
                    loop {
                        // A failed job ends the run: no worker starts another 36000-update job whose result is dropped.
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(&(mode, job)) = jobs.get(index) else { break };
                        if failed.load(Ordering::Relaxed) {
                            break;
                        }
                        let out = match job {
                            Job::Natural(i) => natural(setup, cfg, mode, i),
                            Job::Sequence(w) => sequence(setup, cfg, transition, mode, w),
                            Job::Forced(w) => forced(setup, cfg, transition, mode, w),
                        };
                        match &out {
                            Ok(out) => eprintln!(
                                "[dress-audit] {index}/{} {} {:?} done at {:?}: {} samples",
                                jobs.len(),
                                mode.name(),
                                out.group,
                                started.elapsed(),
                                out.samples.len()
                            ),
                            Err(_) => failed.store(true, Ordering::Relaxed),
                        }
                        // A poisoned lock only means a sibling worker panicked; the results already pushed are still whole.
                        results.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push((index, out));
                    }
                })
            })
            .collect();
        let mut panicked = false;
        for worker in workers {
            if worker.join().is_err() {
                failed.store(true, Ordering::Relaxed);
                panicked = true;
            }
        }
        if panicked { Err(AuditError::WorkerPanicked) } else { Ok(()) }
    })?;
    // The error of the run is the one of the first job (in job order) that failed, whatever order the workers finished in.
    let mut results = results.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
    results.sort_by_key(|(index, _)| *index);
    let mut out = results.into_iter().map(|(_, out)| out).collect::<Result<Vec<_>, _>>()?;
    out.sort_by_key(|r| (r.mode, r.group, r.id));
    Ok(out)
}
