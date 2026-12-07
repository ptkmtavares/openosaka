//! Sampling sources over a measurement run.

use std::{
    ffi::OsString,
    path::PathBuf,
    time::{Duration, Instant},
};

use super::gpu::Gpu;
use super::process::{self, Snapshot, USER_HZ};
use super::rapl::Zones;
use super::threads::Threads;
use super::{Package, ProcessFigures, Report, Unavailable, per_second};

/// The trees and tools the sources read, so a test can point them at a fixture.
pub(super) struct Roots {
    pub(super) powercap: PathBuf,
    pub(super) drm: PathBuf,
    pub(super) proc: PathBuf,
    /// The `nvidia-smi` program, when it is one of the GPU sources.
    pub(super) nvidia_smi: Option<OsString>,
}

impl Roots {
    pub(super) fn system() -> Self {
        Self {
            powercap: "/sys/class/powercap".into(),
            drm: "/sys/class/drm".into(),
            proc: "/proc".into(),
            nvidia_smi: Some("nvidia-smi".into()),
        }
    }
}

/// A process followed over a run.
struct Trail {
    first: Snapshot,
    first_at: Instant,
    last: Snapshot,
    last_at: Instant,
    voluntary: u64,
    nonvoluntary: u64,
    rss_sum: u64,
    rss_samples: u64,
    /// Whether a read failed after the first: the process exited, and `last` is its last good reading.
    ended: bool,
}

/// The process under measurement: its pid and what has been read of it.
struct Tracked {
    pid: u32,
    trail: Result<Trail, Unavailable>,
}

/// The sources of one measurement and what they have read so far.
pub(super) struct Run {
    proc: PathBuf,
    started: Instant,
    samples: u32,
    rapl: Result<Zones, Unavailable>,
    gpu: Result<Gpu, Unavailable>,
    process: Option<Tracked>,
    /// Per-thread counters are also needed for process wakeups when a thread exits.
    threads: Option<Threads>,
    report_threads: bool,
}

impl Run {
    /// Opens the sources and takes the first sample at `at`. `target` is the process to follow, if any.
    pub(super) fn start(roots: &Roots, target: Option<u32>, interval: Duration, at: Instant) -> Self {
        let process = target.map(|pid| Tracked {
            pid,
            trail: process::read_process(&roots.proc, pid).map(|first| Trail {
                first,
                first_at: at,
                last: first,
                last_at: at,
                voluntary: 0,
                nonvoluntary: 0,
                rss_sum: first.rss_kib,
                rss_samples: 1,
                ended: false,
            }),
        });
        let threads = target.map(|pid| {
            let mut threads = Threads::default();
            threads.sample(&roots.proc, pid);
            threads
        });
        Self {
            proc: roots.proc.clone(),
            started: at,
            samples: 1,
            rapl: Zones::open(&roots.powercap),
            gpu: Gpu::open(&roots.drm, roots.nvidia_smi.as_deref(), interval),
            process,
            threads,
            report_threads: false,
        }
    }

    /// Includes the per-thread figures in the report.
    pub(super) fn with_threads(mut self) -> Self {
        self.report_threads = true;
        self
    }

    /// Reads every source at `at`.
    pub(super) fn sample(&mut self, at: Instant) {
        self.samples += 1;
        if let Ok(zones) = self.rapl.as_mut() {
            zones.sample();
        }
        if let Ok(gpu) = self.gpu.as_mut() {
            gpu.sample();
        }
        if let Some(Tracked { pid, trail: Ok(trail) }) = self.process.as_mut()
            && !trail.ended
        {
            // Once a read fails the pid may be reused by another process: never read it again.
            match process::read_process(&self.proc, *pid) {
                Ok(now) => {
                    trail.voluntary += now.voluntary.saturating_sub(trail.last.voluntary);
                    trail.nonvoluntary += now.nonvoluntary.saturating_sub(trail.last.nonvoluntary);
                    trail.last = now;
                    trail.last_at = at;
                    trail.rss_sum += now.rss_kib;
                    trail.rss_samples += 1;
                }
                Err(_) => trail.ended = true,
            }
            if !trail.ended
                && let Some(threads) = self.threads.as_mut()
            {
                threads.sample(&self.proc, *pid);
            }
        }
    }

    /// Takes the last sample at `at` and turns everything read into the report.
    pub(super) fn finish(mut self, at: Instant) -> Report {
        self.sample(at);
        let seconds = at.saturating_duration_since(self.started).as_secs_f64();
        let pid = self.process.as_ref().map(|tracked| tracked.pid);
        let mut process = self.process.map(|tracked| tracked.trail.map(|trail| ProcessFigures::new(&trail)));
        if let (Some(threads), Some(Ok(figures))) = (&self.threads, &mut process)
            && let Some((voluntary, nonvoluntary)) = threads.wakeup_rates(figures.seconds)
        {
            figures.voluntary_per_s = voluntary;
            figures.nonvoluntary_per_s = nonvoluntary;
        }
        let threads = if self.report_threads {
            match (self.threads, pid, &process) {
                (Some(threads), Some(pid), Some(Ok(process))) => Some(threads.figures(pid, process.seconds)),
                _ => None,
            }
        } else {
            None
        };
        Report {
            seconds,
            samples: self.samples,
            package: self.rapl.map(|zones| Package::new(zones.energy(), seconds)),
            gpu: self.gpu.and_then(|gpu| gpu.finish(seconds)),
            process,
            threads,
            adapter: None,
        }
    }
}

impl ProcessFigures {
    fn new(trail: &Trail) -> Self {
        let seconds = trail.last_at.saturating_duration_since(trail.first_at).as_secs_f64();
        let cpu_seconds = trail.last.ticks.saturating_sub(trail.first.ticks) as f64 / USER_HZ;
        Self {
            seconds,
            cpu_seconds,
            cpu_percent: per_second(cpu_seconds, seconds) * 100.0,
            voluntary_per_s: per_second(trail.voluntary as f64, seconds),
            nonvoluntary_per_s: per_second(trail.nonvoluntary as f64, seconds),
            rss_mean_kib: trail.rss_sum as f64 / trail.rss_samples as f64,
            rss_last_kib: trail.last.rss_kib,
            peak_kib: trail.last.peak_kib,
            ended: trail.ended,
        }
    }
}
