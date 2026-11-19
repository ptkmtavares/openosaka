//! `debug power` and `debug bench --power`: what a run costs in energy, wakeups and memory, measured the same way for
//! the headless bench, the window and the wallpaper so a later change can show its effect.
//!
//! - CPU package energy: the RAPL counters of `/sys/class/powercap`, found by their `name` (see [`rapl`]).
//! - GPU power, vendor neutral: `hwmon` power or energy files (amdgpu, Intel discrete), then `nvidia-smi` if it is
//!   installed (see [`gpu`]). An integrated GPU's power is inside the CPU package figure and a software adapter's is
//!   CPU work: with the adapter known ([`Adapter`]) the report says so instead of showing the GPU as missing.
//! - The process: CPU time, context switches ("wakeups") and resident memory from `/proc/<pid>` (see [`process`]); with
//!   `--threads`, the same per thread, to tell the project's threads from the driver's (see [`threads`]).
//!
//! The package and GPU figures are system-wide: they include everything else running on the machine, which is why
//! `debug power --baseline N` measures an idle system first. Every source answers [`Unavailable`] with its reason
//! instead of failing the run (no RAPL permission, no GPU sensor, and on Windows and macOS all of them: they read
//! Linux's `/sys` and `/proc`).
//!
//! A [`Run`] holds the sources and takes samples at instants it is given, so tests drive it with a synthetic clock; a
//! [`Monitor`] is a `Run` sampled by a thread of its own, started before the work it measures and stopped after it.

use std::{
    error::Error,
    ffi::{OsStr, OsString},
    fmt, fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use openosaka_config::cli::SettingsArgs;
use serde_json::{Value, json};

use crate::cli::PowerArgs;

mod gpu;
mod process;
mod rapl;
mod threads;

use gpu::{DeviceFigure, Gpu};
pub(crate) use process::Resident;
use process::{Snapshot, USER_HZ};
use rapl::{ZoneEnergy, Zones};
use threads::{ThreadFigure, Threads};

/// How often `debug bench --power` samples, in seconds; the counters are cumulative, so this only has to be shorter
/// than the RAPL wrap period (minutes at package power) and long enough not to be what the bench measures.
const BENCH_INTERVAL: Duration = Duration::from_secs(1);

/// How often `debug power` looks at whether the measured process is still alive while it waits.
const LIVENESS_POLL: Duration = Duration::from_millis(200);

/// Kibibytes in a mebibyte.
const KIB_PER_MIB: f64 = 1024.0;

/// Why a figure could not be measured; the report carries it where the number would be.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Unavailable(String);

impl fmt::Display for Unavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What a machine without a GPU power sensor of its own draws on: the three GPU cases that are not a fault.
const GPU_HINT: &str = "an integrated GPU (Intel, AMD APU) draws inside the cpu package figure and a software adapter \
                         (llvmpipe, lavapipe) on the CPU; only a discrete card has a power sensor of its own (amdgpu \
                         hwmon power1_*, Intel xe/i915 energy1_input, or nvidia-smi)";

/// The kind of graphics adapter a measured process draws with: it decides what the GPU figure can mean.
#[cfg_attr(
    not(any(feature = "window", test)),
    expect(dead_code, reason = "only the renderer, which needs `window`, names the adapter")
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AdapterKind {
    /// A graphics card with its own power budget.
    Discrete,
    /// The GPU of the CPU package (an Intel iGPU, an AMD APU): its power is inside the package's.
    Integrated,
    /// A software rasterizer (llvmpipe, lavapipe, WARP): the work is CPU work.
    Software,
    /// A virtual GPU or an adapter the driver does not classify.
    Other,
}

impl AdapterKind {
    fn label(self) -> &'static str {
        match self {
            Self::Discrete => "discrete",
            Self::Integrated => "integrated",
            Self::Software => "software",
            Self::Other => "other",
        }
    }
}

/// The adapter wgpu picked, when it is known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Adapter {
    pub(crate) name: String,
    pub(crate) kind: AdapterKind,
}

#[cfg(feature = "window")]
impl Adapter {
    /// The adapter a renderer's context runs on.
    pub(crate) fn of(context: &openosaka_render::GpuContext) -> Self {
        use openosaka_render::AdapterKind as Kind;
        let kind = match context.adapter_kind() {
            Kind::Discrete => AdapterKind::Discrete,
            Kind::Integrated => AdapterKind::Integrated,
            Kind::Software => AdapterKind::Software,
            Kind::Other => AdapterKind::Other,
        };
        Self { name: format!("{:?} on {}", context.backend(), context.device_name()), kind }
    }
}

/// The trees and tools the sources read, so a test can point them at a fixture.
struct Roots {
    powercap: PathBuf,
    drm: PathBuf,
    proc: PathBuf,
    /// The `nvidia-smi` program, when it is one of the GPU sources.
    nvidia_smi: Option<OsString>,
}

impl Roots {
    fn system() -> Self {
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
struct Run {
    proc: PathBuf,
    started: Instant,
    samples: u32,
    rapl: Result<Zones, Unavailable>,
    gpu: Result<Gpu, Unavailable>,
    process: Option<Tracked>,
    /// The per-thread readings, when asked for and a process is followed.
    threads: Option<Threads>,
}

impl Run {
    /// Opens the sources and takes the first sample at `at`. `target` is the process to follow, if any.
    fn start(roots: &Roots, target: Option<u32>, interval: Duration, at: Instant) -> Self {
        let process = target.map(|pid| Tracked {
            pid,
            trail: process::read_process(&roots.proc, pid).map(|first| Trail {
                first,
                first_at: at,
                last: first,
                last_at: at,
                rss_sum: first.rss_kib,
                rss_samples: 1,
                ended: false,
            }),
        });
        Self {
            proc: roots.proc.clone(),
            started: at,
            samples: 1,
            rapl: Zones::open(&roots.powercap),
            gpu: Gpu::open(&roots.drm, roots.nvidia_smi.as_deref(), interval),
            process,
            threads: None,
        }
    }

    /// Also reads every thread of the followed process, from now on.
    fn with_threads(mut self) -> Self {
        if let Some(Tracked { pid, .. }) = &self.process {
            let mut threads = Threads::default();
            threads.sample(&self.proc, *pid);
            self.threads = Some(threads);
        }
        self
    }

    /// Reads every source at `at`.
    fn sample(&mut self, at: Instant) {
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
    fn finish(mut self, at: Instant) -> Report {
        self.sample(at);
        let seconds = at.saturating_duration_since(self.started).as_secs_f64();
        let pid = self.process.as_ref().map(|tracked| tracked.pid);
        let process = self.process.map(|tracked| tracked.trail.map(|trail| ProcessFigures::new(&trail)));
        let threads = match (self.threads, pid, &process) {
            (Some(threads), Some(pid), Some(Ok(process))) => Some(threads.figures(pid, process.seconds)),
            _ => None,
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

/// `amount` per second over `seconds`; 0 when no time passed.
fn per_second(amount: f64, seconds: f64) -> f64 {
    if seconds > 0.0 { amount / seconds } else { 0.0 }
}

/// The power of one RAPL zone.
struct ZoneFigure {
    name: String,
    package: bool,
    watts: f64,
}

/// The CPU energy over a run.
struct Package {
    zones: Vec<ZoneFigure>,
    /// The sum of the CPU packages; `None` when no zone is named like one.
    watts: Option<f64>,
}

impl Package {
    fn new(energy: Vec<ZoneEnergy>, seconds: f64) -> Self {
        let zones: Vec<ZoneFigure> = energy
            .into_iter()
            .map(|zone| ZoneFigure { watts: per_second(zone.joules, seconds), name: zone.name, package: zone.package })
            .collect();
        let watts = zones
            .iter()
            .any(|zone| zone.package)
            .then(|| zones.iter().filter(|zone| zone.package).map(|zone| zone.watts).sum());
        Self { zones, watts }
    }
}

/// What the measured process did over the run.
struct ProcessFigures {
    /// How long the process was followed: the run, or less when it exited.
    seconds: f64,
    cpu_seconds: f64,
    cpu_percent: f64,
    voluntary_per_s: f64,
    nonvoluntary_per_s: f64,
    rss_mean_kib: f64,
    rss_last_kib: u64,
    peak_kib: u64,
    ended: bool,
}

impl ProcessFigures {
    fn new(trail: &Trail) -> Self {
        let seconds = trail.last_at.saturating_duration_since(trail.first_at).as_secs_f64();
        let cpu_seconds = trail.last.ticks.saturating_sub(trail.first.ticks) as f64 / USER_HZ;
        Self {
            seconds,
            cpu_seconds,
            cpu_percent: per_second(cpu_seconds, seconds) * 100.0,
            voluntary_per_s: per_second(trail.last.voluntary.saturating_sub(trail.first.voluntary) as f64, seconds),
            nonvoluntary_per_s: per_second(
                trail.last.nonvoluntary.saturating_sub(trail.first.nonvoluntary) as f64,
                seconds,
            ),
            rss_mean_kib: trail.rss_sum as f64 / trail.rss_samples as f64,
            rss_last_kib: trail.last.rss_kib,
            peak_kib: trail.last.peak_kib,
            ended: trail.ended,
        }
    }

    /// Context switches per second, voluntary and not: the process's wakeups.
    fn wakeups_per_s(&self) -> f64 {
        self.voluntary_per_s + self.nonvoluntary_per_s
    }
}

/// What the GPU row of a report says.
enum GpuState<'a> {
    /// Power was read from at least one device.
    Measured(&'a [DeviceFigure]),
    /// There is no separate GPU power by construction (an integrated or software adapter): not a fault.
    NotApplicable(String),
    /// A GPU that has a sensor could not be read, or the adapter is unknown and no sensor answered.
    Unavailable(String),
}

/// What a measurement found. The package and GPU figures are system-wide.
pub(crate) struct Report {
    seconds: f64,
    samples: u32,
    package: Result<Package, Unavailable>,
    gpu: Result<Vec<DeviceFigure>, Unavailable>,
    /// `None` when no process was followed.
    process: Option<Result<ProcessFigures, Unavailable>>,
    /// What each thread of the process did, busiest waker first; `None` unless asked for (`--threads`).
    threads: Option<Vec<ThreadFigure>>,
    /// The adapter the measured process draws with, when it is known.
    adapter: Option<Adapter>,
}

impl Report {
    /// The report with the adapter the measured process drew with, which explains a missing GPU figure.
    pub(crate) fn with_adapter(self, adapter: Option<Adapter>) -> Self {
        Self { adapter, ..self }
    }

    /// The CPU package power in watts, when it was measured and a zone is a package.
    fn package_watts(&self) -> Option<f64> {
        self.package.as_ref().ok()?.watts
    }

    /// The GPU power in watts, summed over the GPUs that reported.
    fn gpu_watts(&self) -> Option<f64> {
        Some(self.gpu.as_ref().ok()?.iter().map(|device| device.mean_watts).sum())
    }

    /// What the GPU row says, given the readings and the adapter.
    fn gpu_state(&self) -> GpuState<'_> {
        match (&self.gpu, &self.adapter) {
            (Ok(devices), _) => GpuState::Measured(devices),
            (Err(_), Some(Adapter { kind: AdapterKind::Software, .. })) => {
                GpuState::NotApplicable("n/a (software rendering: the cost is in the CPU figures)".to_owned())
            }
            (Err(_), Some(Adapter { name, kind: AdapterKind::Integrated })) => GpuState::NotApplicable(format!(
                "n/a (integrated GPU, {name}: its power is inside the cpu package figure, the RAPL package zone with its uncore and psys zones where present)"
            )),
            (Err(reason), Some(_)) => GpuState::Unavailable(reason.0.clone()),
            (Err(reason), None) => GpuState::Unavailable(format!("{reason}; {GPU_HINT}")),
        }
    }

    /// What to tell next to measured GPU figures when the adapter says they are not the whole story.
    fn gpu_note(&self) -> Option<&'static str> {
        match self.adapter.as_ref()?.kind {
            AdapterKind::Software => Some(
                "the adapter is software: this is what the cards draw while idle, the rendering is in the CPU figures",
            ),
            AdapterKind::Integrated => {
                Some("the adapter is integrated: its power is also inside the cpu package figure")
            }
            AdapterKind::Discrete | AdapterKind::Other => None,
        }
    }

    /// The report as JSON; a source that was not measured is `{"unavailable": reason}`, and a GPU that has no power of
    /// its own (integrated, software) is `{"not_applicable": text}`.
    pub(crate) fn value(&self) -> Value {
        let unavailable = |reason: &Unavailable| json!({ "unavailable": reason.0 });
        json!({
            "seconds": self.seconds,
            "samples": self.samples,
            "scope": "package and gpu are system-wide: they include everything else running",
            "adapter": self.adapter.as_ref().map(|adapter| json!({
                "name": adapter.name,
                "kind": adapter.kind.label(),
            })),
            "package": match &self.package {
                Ok(package) => json!({
                    "watts": package.watts,
                    "zones": package.zones.iter().map(|zone| json!({
                        "name": zone.name,
                        "package": zone.package,
                        "watts": zone.watts,
                    })).collect::<Vec<_>>(),
                }),
                Err(reason) => unavailable(reason),
            },
            "gpu": match self.gpu_state() {
                GpuState::Measured(devices) => json!({
                    "watts": self.gpu_watts(),
                    "devices": devices.iter().map(|device| json!({
                        "name": device.name,
                        "mean_watts": device.mean_watts,
                        "max_watts": device.max_watts,
                        "samples": device.samples,
                    })).collect::<Vec<_>>(),
                    "note": self.gpu_note(),
                }),
                GpuState::NotApplicable(text) => json!({ "not_applicable": text }),
                GpuState::Unavailable(text) => json!({ "unavailable": text }),
            },
            "process": match &self.process {
                None => Value::Null,
                Some(Ok(process)) => json!({
                    "seconds": process.seconds,
                    "cpu_seconds": process.cpu_seconds,
                    "cpu_percent": process.cpu_percent,
                    "wakeups_per_s": process.wakeups_per_s(),
                    "voluntary_per_s": process.voluntary_per_s,
                    "nonvoluntary_per_s": process.nonvoluntary_per_s,
                    "rss_mean_kib": process.rss_mean_kib,
                    "rss_last_kib": process.rss_last_kib,
                    "peak_rss_kib": process.peak_kib,
                    "exited": process.ended,
                }),
                Some(Err(reason)) => unavailable(reason),
            },
            "threads": self.threads.as_ref().map(|threads| threads.iter().map(ThreadFigure::value).collect::<Vec<_>>()),
        })
    }

    /// The report as the lines `debug bench` and `debug power` print.
    pub(crate) fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if let Some(adapter) = &self.adapter {
            lines.push(format!("adapter: {} ({})", adapter.name, adapter.kind.label()));
        }
        match &self.package {
            Ok(package) => {
                let zones = package
                    .zones
                    .iter()
                    .map(|zone| format!("{} {:.2}", zone.name, zone.watts))
                    .collect::<Vec<_>>()
                    .join(", ");
                match package.watts {
                    Some(watts) => lines.push(format!("cpu package: {watts:.2} W (system-wide; zones in W: {zones})")),
                    None => lines.push(format!("cpu package: no package zone (system-wide; zones in W: {zones})")),
                }
            }
            Err(reason) => lines.push(format!("cpu package: unavailable: {reason}")),
        }
        match self.gpu_state() {
            GpuState::Measured(devices) => {
                let devices = devices
                    .iter()
                    .map(|device| match device.max_watts {
                        Some(max) => format!(
                            "{} {:.2} mean, {max:.2} max over {} readings",
                            device.name, device.mean_watts, device.samples
                        ),
                        None => {
                            format!("{} {:.2} mean over {} readings", device.name, device.mean_watts, device.samples)
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("; ");
                lines.push(format!("gpu: {:.2} W (system-wide; W: {devices})", self.gpu_watts().unwrap_or(0.0)));
                if let Some(note) = self.gpu_note() {
                    lines.push(format!("gpu note: {note}"));
                }
            }
            GpuState::NotApplicable(text) => lines.push(format!("gpu: {text}")),
            GpuState::Unavailable(text) => lines.push(format!("gpu: unavailable: {text}")),
        }
        match &self.process {
            None => {}
            Some(Ok(process)) => {
                lines.push(format!(
                    "cpu time: {:.1} % of one core ({:.2} s in {:.1} s)",
                    process.cpu_percent, process.cpu_seconds, process.seconds
                ));
                lines.push(format!(
                    "wakeups: {:.1} per second (voluntary {:.1}, nonvoluntary {:.1} context switches)",
                    process.wakeups_per_s(),
                    process.voluntary_per_s,
                    process.nonvoluntary_per_s
                ));
                if let Some(threads) = &self.threads {
                    lines.extend(threads::lines(threads));
                }
                lines.push(format!(
                    "memory: RSS {:.1} MiB on average, {:.1} MiB at the end, {:.1} MiB peak",
                    process.rss_mean_kib / KIB_PER_MIB,
                    process.rss_last_kib as f64 / KIB_PER_MIB,
                    process.peak_kib as f64 / KIB_PER_MIB
                ));
                if process.ended {
                    lines.push("the process exited before the measurement ended".to_owned());
                }
            }
            Some(Err(reason)) => lines.push(format!("process: unavailable: {reason}")),
        }
        lines
    }
}

/// The peak resident set of this process in KiB (`VmHWM`); `None` where there is no `/proc/self/status`.
pub(crate) fn peak_rss_kib() -> Option<u64> {
    process::parse_status(&fs::read_to_string("/proc/self/status").ok()?).peak_kib
}

/// The resident memory of this process now, split by what backs it; `None` where there is no `/proc/self/status`.
pub(crate) fn resident_memory() -> Option<Resident> {
    process::parse_resident(&fs::read_to_string("/proc/self/status").ok()?)
}

/// A [`Run`] sampled by a thread of its own: started before the work it measures, [`stop`](Self::stop)ped after it.
pub(crate) struct Monitor {
    stop: mpsc::Sender<()>,
    thread: JoinHandle<Report>,
}

impl Monitor {
    /// Opens the sources, takes the first sample and starts sampling every `interval`.
    fn start_with(roots: &Roots, target: Option<u32>, interval: Duration, threads: bool) -> io::Result<Self> {
        let mut run = Run::start(roots, target, interval, Instant::now());
        if threads {
            run = run.with_threads();
        }
        let (stop, signal) = mpsc::channel::<()>();
        let thread = thread::Builder::new().name("openosaka-power".into()).spawn(move || {
            while let Err(mpsc::RecvTimeoutError::Timeout) = signal.recv_timeout(interval) {
                run.sample(Instant::now());
            }
            run.finish(Instant::now())
        })?;
        Ok(Self { stop, thread })
    }

    /// Follows this process, as `debug bench --power` does.
    pub(crate) fn this_process() -> io::Result<Self> {
        Self::start_with(&Roots::system(), Some(std::process::id()), BENCH_INTERVAL, false)
    }

    /// Takes the last sample and returns the report.
    pub(crate) fn stop(self) -> Report {
        drop(self.stop);
        match self.thread.join() {
            Ok(report) => report,
            Err(panic) => std::panic::resume_unwind(panic),
        }
    }
}

/// Waits `duration`, or until `alive` says the measured process is gone.
fn wait(duration: Duration, alive: &mut dyn FnMut() -> bool) {
    let deadline = Instant::now() + duration;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || !alive() {
            return;
        }
        thread::sleep(left.min(LIVENESS_POLL));
    }
}

/// Whether process `pid` exists; on a system without `/proc` this cannot be known and the answer is yes.
fn exists(pid: u32) -> bool {
    !cfg!(target_os = "linux") || Path::new("/proc").join(pid.to_string()).is_dir()
}

/// Measures `target` for `duration` (the system alone when `None`).
fn measure(
    target: Option<u32>,
    interval: Duration,
    duration: Duration,
    threads: bool,
    alive: &mut dyn FnMut() -> bool,
) -> io::Result<Report> {
    let monitor = Monitor::start_with(&Roots::system(), target, interval, threads)?;
    wait(duration, alive);
    Ok(monitor.stop())
}

/// The difference of two optional figures, when both exist.
fn difference(measured: Option<f64>, baseline: Option<f64>) -> Option<f64> {
    Some(measured? - baseline?)
}

/// A signed power figure for the text report.
fn signed_watts(watts: Option<f64>) -> String {
    watts.map_or_else(|| "unavailable".to_owned(), |watts| format!("{watts:+.2} W"))
}

/// What the measurement of a spawned command found, and how the command ended.
struct Spawned {
    report: Report,
    pid: u32,
    /// Set when the command ended on its own before the measurement did.
    exited: Option<std::process::ExitStatus>,
}

/// Starts the command, lets it settle for `--settle` seconds, measures it for `--seconds` and stops it.
fn spawned(args: &PowerArgs, interval: Duration, requested: Duration) -> Result<Spawned, Box<dyn Error>> {
    let (program, program_args) = args.command.split_first().ok_or("--spawn needs a command after `--`")?;
    let mut child = Command::new(program)
        .args(program_args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .map_err(|error| format!("cannot start {}: {error}", program.to_string_lossy()))?;
    let pid = child.id();
    let report = {
        let mut running = || child.try_wait().is_ok_and(|status| status.is_none());
        wait(Duration::from_secs(args.settle), &mut running);
        measure(Some(pid), interval, requested, args.threads, &mut running)
    };
    // The command is stopped before a failure of the measurement is reported, so it never outlives this run.
    let exited = child.try_wait()?;
    if exited.is_none() {
        drop(child.kill());
        drop(child.wait());
    }
    Ok(Spawned { report: report?, pid, exited })
}

/// Whether the program is the wallpaper plugin, which asks for the low-power adapter where the window asks for the
/// high-performance one (`GpuProfile`): it decides which adapter the probe opens.
fn is_wallpaper(program: &OsStr) -> bool {
    Path::new(program).file_name().is_some_and(|name| name.to_string_lossy().contains("wallpaper"))
}

/// The side length of the probe's offscreen target: the smallest the renderer accepts is enough to learn the adapter.
#[cfg(feature = "window")]
const PROBE_SIZE: u32 = 64;

/// The adapter a window (or, with `wallpaper`, the wallpaper) of this installation draws with: the one the renderer picks
/// for the settings' backend. `None` when this build has no renderer or no adapter opens.
#[cfg(feature = "window")]
fn probe(settings: &SettingsArgs, wallpaper: bool) -> Option<Adapter> {
    use openosaka_render::{GpuContext, GpuProfile, TextureSampling};
    let settings = settings.load_existing().ok()?;
    let profile = if wallpaper { GpuProfile::Wallpaper } else { GpuProfile::Interactive };
    // The presenter is bound last so it drops before its context.
    let (context, _presenter) = GpuContext::headless(
        (PROBE_SIZE, PROBE_SIZE),
        settings.backend,
        profile,
        TextureSampling { mipmaps: settings.mipmaps, compression: settings.texture_compression },
    )
    .ok()?;
    Some(Adapter::of(&context))
}

/// This build has no renderer: the adapter is not known.
#[cfg(not(feature = "window"))]
fn probe(_: &SettingsArgs, _: bool) -> Option<Adapter> {
    None
}

/// `debug power`.
pub(crate) fn run(settings: &SettingsArgs, args: PowerArgs) -> Result<(), Box<dyn Error>> {
    if args.pid.is_some() && args.settle > 0 {
        return Err("--settle waits after spawning: it needs --spawn".into());
    }
    let interval = Duration::from_secs_f64(args.interval);
    if let Some(pid) = args.pid
        && !exists(pid)
    {
        return Err(format!("no process with id {pid}").into());
    }
    let baseline = match args.baseline {
        0 => None,
        seconds => Some(measure(None, interval, Duration::from_secs(seconds), false, &mut || true)?),
    };
    let requested = Duration::from_secs(args.seconds);
    let wallpaper = match args.pid {
        Some(pid) => fs::read_link(format!("/proc/{pid}/exe")).is_ok_and(|exe| is_wallpaper(exe.as_os_str())),
        None => args.command.first().is_some_and(|program| is_wallpaper(program)),
    };
    let (report, target, exited) = match args.pid {
        Some(pid) => {
            (measure(Some(pid), interval, requested, args.threads, &mut || exists(pid))?, json!({ "pid": pid }), None)
        }
        None => {
            let Spawned { report, pid, exited } = spawned(&args, interval, requested)?;
            let command: Vec<String> = args.command.iter().map(|part| part.to_string_lossy().into_owned()).collect();
            (report, json!({ "pid": pid, "spawned": command }), exited)
        }
    };
    // After the measurement, so that opening a GPU context here cannot disturb it (on a hybrid laptop it wakes the card).
    let report = report.with_adapter(probe(settings, wallpaper));
    let above = baseline.as_ref().map(|baseline| {
        (
            difference(report.package_watts(), baseline.package_watts()),
            difference(report.gpu_watts(), baseline.gpu_watts()),
        )
    });
    if args.json {
        let mut document = report.value();
        document["target"] = target;
        document["requested_seconds"] = json!(args.seconds);
        document["interval_seconds"] = json!(args.interval);
        if let (Some(baseline), Some((package, gpu))) = (&baseline, above) {
            document["baseline"] = baseline.value();
            document["above_baseline"] = json!({ "package_watts": package, "gpu_watts": gpu });
        }
        println!("{}", serde_json::to_string_pretty(&document)?);
    } else {
        println!(
            "measured process {} for {:.1} s ({} samples, one every {} s)",
            target["pid"], report.seconds, report.samples, args.interval
        );
        for line in report.lines() {
            println!("  {line}");
        }
        if let (Some(baseline), Some((package, gpu))) = (&baseline, above) {
            println!("baseline, no process ({:.1} s):", baseline.seconds);
            for line in baseline.lines() {
                println!("  {line}");
            }
            println!("above the baseline: cpu package {}, gpu {}", signed_watts(package), signed_watts(gpu));
        }
        println!("cpu package and gpu are system-wide: they include everything else running");
    }
    match exited {
        Some(status) if status.success() => {
            eprintln!(
                "warning: the command exited on its own before the measurement ended; the figures cover what ran"
            );
            Ok(())
        }
        Some(status) => Err(format!("the command exited with {status} before the measurement ended").into()),
        None => Ok(()),
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;

    use openosaka_testkit::Scratch;

    const SECOND: Duration = Duration::from_secs(1);

    /// The text of a `status` file with the counters the figures read.
    fn status(voluntary: u64, nonvoluntary: u64, rss: u64, peak: u64) -> String {
        format!(
            "VmHWM:\t{peak} kB\nVmRSS:\t{rss} kB\nvoluntary_ctxt_switches:\t{voluntary}\nnonvoluntary_ctxt_switches:\t{nonvoluntary}\n"
        )
    }

    /// A machine under `scratch`: one package, one `amdgpu`-style GPU sensor and process 7 with a single thread.
    struct Machine {
        roots: Roots,
    }

    impl Machine {
        fn new(scratch: &Scratch) -> Self {
            let roots = Roots {
                powercap: scratch.join("powercap"),
                drm: scratch.join("drm"),
                proc: scratch.join("proc"),
                nvidia_smi: None,
            };
            let zone = roots.powercap.join("intel-rapl:0");
            fs::create_dir_all(&zone).unwrap();
            fs::write(zone.join("name"), "package-0\n").unwrap();
            fs::write(zone.join("max_energy_range_uj"), "1000000000\n").unwrap();
            let sensor = roots.drm.join("card1/device/hwmon/hwmon1");
            fs::create_dir_all(&sensor).unwrap();
            fs::write(sensor.join("name"), "amdgpu\n").unwrap();
            fs::create_dir_all(roots.proc.join("7/task/7")).unwrap();
            Self { roots }
        }

        /// Sets what every source reads from now on: `[energy_uj, gpu_uw]` and, for process 7 while it exists,
        /// `[ticks, voluntary, nonvoluntary, rss, peak]`.
        fn set(&self, [energy_uj, gpu_uw]: [u64; 2], [ticks, voluntary, nonvoluntary, rss, peak]: [u64; 5]) {
            fs::write(self.roots.powercap.join("intel-rapl:0/energy_uj"), format!("{energy_uj}\n")).unwrap();
            let sensor = self.roots.drm.join("card1/device/hwmon/hwmon1");
            if sensor.is_dir() {
                fs::write(sensor.join("power1_average"), format!("{gpu_uw}\n")).unwrap();
            }
            let process = self.roots.proc.join("7");
            if process.is_dir() {
                let text = status(voluntary, nonvoluntary, rss, peak);
                fs::write(process.join("status"), &text).unwrap();
                fs::write(process.join("task/7/status"), text).unwrap();
                fs::write(
                    process.join("stat"),
                    format!("7 (game) S 1 7 7 0 -1 0 0 0 0 0 {ticks} 0 0 0 20 0 1 0 1 0 0\n"),
                )
                .unwrap();
            }
        }
    }

    #[test]
    fn a_run_turns_counters_into_watts_cpu_percent_wakeups_and_memory() {
        let scratch = Scratch::new("power-run");
        let machine = Machine::new(&scratch);
        let t0 = Instant::now();
        machine.set([900_000_000, 0], [100, 10, 0, 1000, 1000]);
        let mut run = Run::start(&machine.roots, Some(7), SECOND, t0);
        machine.set([950_000_000, 20_000_000], [150, 110, 10, 2000, 2500]);
        run.sample(t0 + SECOND);
        // The counter wrapped between the last two samples.
        machine.set([20_000_000, 40_000_000], [300, 210, 20, 3000, 4096]);
        let report = run.finish(t0 + 2 * SECOND);

        assert_eq!((report.seconds, report.samples), (2.0, 3));
        // 50 J + 50 J up to the wrap + 20 J after it, in 2 s.
        assert!((report.package_watts().unwrap() - 60.0).abs() < 1e-9);
        assert!((report.gpu_watts().unwrap() - 30.0).abs() < 1e-9, "the mean of 20 W and 40 W");
        let process = report.process.as_ref().unwrap().as_ref().unwrap();
        assert!((process.cpu_percent - 100.0).abs() < 1e-9, "200 ticks of 100 Hz in 2 s");
        assert!((process.voluntary_per_s - 100.0).abs() < 1e-9 && (process.nonvoluntary_per_s - 10.0).abs() < 1e-9);
        assert!((process.wakeups_per_s() - 110.0).abs() < 1e-9);
        assert_eq!(
            (process.rss_mean_kib, process.rss_last_kib, process.peak_kib, process.ended),
            (2000.0, 3000, 4096, false)
        );

        let value = report.value();
        assert!((value["package"]["watts"].as_f64().unwrap() - 60.0).abs() < 1e-9);
        assert_eq!(value["gpu"]["devices"][0]["name"], "amdgpu card1 (hwmon)");
        assert_eq!(value["process"]["peak_rss_kib"], 4096);
        assert!(report.lines().iter().any(|line| line.starts_with("cpu package: 60.00 W")), "{:?}", report.lines());
    }

    #[test]
    fn a_process_that_exits_is_measured_up_to_its_last_reading() {
        let scratch = Scratch::new("power-exit");
        let machine = Machine::new(&scratch);
        let t0 = Instant::now();
        machine.set([0, 1_000_000], [0, 0, 0, 1000, 1000]);
        let mut run = Run::start(&machine.roots, Some(7), SECOND, t0);
        machine.set([10_000_000, 1_000_000], [100, 50, 0, 1000, 1000]);
        run.sample(t0 + SECOND);
        fs::remove_dir_all(machine.roots.proc.join("7")).unwrap();
        run.sample(t0 + 2 * SECOND);
        let report = run.finish(t0 + 3 * SECOND);

        let process = report.process.as_ref().unwrap().as_ref().unwrap();
        assert!(process.ended && process.seconds == 1.0, "followed for the one second it lived");
        assert!((process.cpu_percent - 100.0).abs() < 1e-9);
        assert!(report.lines().iter().any(|line| line.contains("exited")), "{:?}", report.lines());
        // The system-wide figures run to the end of the measurement: 10 J in 3 s.
        assert!((report.package_watts().unwrap() - 10.0 / 3.0).abs() < 1e-9);
    }

    #[test]
    fn missing_sources_are_reported_as_unavailable_and_never_fail_the_run() {
        let scratch = Scratch::new("power-none");
        let roots = Roots {
            powercap: scratch.join("no-powercap"),
            drm: scratch.join("no-drm"),
            proc: scratch.join("no-proc"),
            nvidia_smi: None,
        };
        let t0 = Instant::now();
        let mut run = Run::start(&roots, Some(7), SECOND, t0);
        run.sample(t0 + SECOND);
        let report = run.finish(t0 + 2 * SECOND);
        assert!(report.package.is_err() && report.gpu.is_err() && matches!(report.process, Some(Err(_))));
        let value = report.value();
        for source in ["package", "gpu", "process"] {
            assert!(value[source]["unavailable"].is_string(), "{source}: {value}");
        }
        assert!(report.lines().iter().all(|line| line.contains("unavailable")), "{:?}", report.lines());

        let without_process = Run::start(&roots, None, SECOND, t0).finish(t0 + SECOND);
        assert!(without_process.process.is_none() && without_process.value()["process"].is_null());
    }

    /// A machine with a powercap tree and a card without any power sensor: an integrated GPU, or none.
    fn machine_without_gpu_sensor(scratch: &Scratch) -> Report {
        let machine = Machine::new(scratch);
        fs::remove_dir_all(machine.roots.drm.join("card1")).unwrap();
        fs::create_dir_all(machine.roots.drm.join("card0/device")).unwrap();
        machine.set([0, 0], [0, 0, 0, 1000, 1000]);
        let t0 = Instant::now();
        Run::start(&machine.roots, Some(7), SECOND, t0).finish(t0 + SECOND)
    }

    fn adapter(name: &str, kind: AdapterKind) -> Option<Adapter> {
        Some(Adapter { name: name.to_owned(), kind })
    }

    #[test]
    fn a_missing_gpu_sensor_with_an_unknown_adapter_explains_where_the_power_goes() {
        let scratch = Scratch::new("power-gpu-unknown");
        let report = machine_without_gpu_sensor(&scratch);
        let reason = report.value()["gpu"]["unavailable"].as_str().unwrap().to_owned();
        assert!(reason.contains("no GPU power sensor"), "{reason}");
        for hint in ["integrated GPU", "software adapter", "energy1_input", "nvidia-smi"] {
            assert!(reason.contains(hint), "{hint}: {reason}");
        }
    }

    #[test]
    fn an_integrated_adapter_has_no_separate_gpu_power_and_the_report_says_so() {
        let scratch = Scratch::new("power-gpu-integrated");
        let report = machine_without_gpu_sensor(&scratch)
            .with_adapter(adapter("Vulkan on Intel(R) Graphics", AdapterKind::Integrated));
        let value = report.value();
        let text = value["gpu"]["not_applicable"].as_str().unwrap();
        assert!(text.starts_with("n/a (integrated GPU") && text.contains("inside the cpu package"), "{text}");
        assert!(value["gpu"]["unavailable"].is_null());
        assert_eq!(value["adapter"]["kind"], "integrated");
        let lines = report.lines();
        assert!(lines.iter().any(|line| line == "adapter: Vulkan on Intel(R) Graphics (integrated)"), "{lines:?}");
        assert!(lines.iter().any(|line| line.starts_with("gpu: n/a (integrated GPU")), "{lines:?}");
    }

    #[test]
    fn a_software_adapter_has_no_gpu_power_and_its_cost_is_in_the_cpu_figures() {
        let scratch = Scratch::new("power-gpu-software");
        let report =
            machine_without_gpu_sensor(&scratch).with_adapter(adapter("Vulkan on llvmpipe", AdapterKind::Software));
        assert_eq!(report.value()["gpu"]["not_applicable"], "n/a (software rendering: the cost is in the CPU figures)");
        assert!(
            report.lines().iter().any(|line| line == "gpu: n/a (software rendering: the cost is in the CPU figures)")
        );
    }

    #[test]
    fn a_discrete_adapter_with_no_sensor_is_unavailable_without_the_integrated_explanation() {
        let scratch = Scratch::new("power-gpu-discrete");
        let report =
            machine_without_gpu_sensor(&scratch).with_adapter(adapter("Vulkan on Some Card", AdapterKind::Discrete));
        let reason = report.value()["gpu"]["unavailable"].as_str().unwrap().to_owned();
        assert!(reason.contains("no GPU power sensor") && !reason.contains("integrated GPU"), "{reason}");
    }

    #[test]
    fn measured_gpu_figures_carry_a_note_when_the_adapter_is_software_or_integrated() {
        let scratch = Scratch::new("power-gpu-note");
        let machine = Machine::new(&scratch);
        machine.set([0, 5_000_000], [0, 0, 0, 1000, 1000]);
        let t0 = Instant::now();
        let mut report = Run::start(&machine.roots, None, SECOND, t0).finish(t0 + SECOND);
        assert!(report.value()["gpu"]["note"].is_null(), "no adapter, no note");
        for (name, kind, expected) in [
            ("Vulkan on llvmpipe", AdapterKind::Software, Some("rendering is in the CPU figures")),
            ("Vulkan on Intel Graphics", AdapterKind::Integrated, Some("inside the cpu package figure")),
            ("Unknown adapter", AdapterKind::Other, None),
        ] {
            report = report.with_adapter(adapter(name, kind));
            let value = report.value();
            let note = value["gpu"]["note"].as_str();
            if let Some(expected) = expected {
                let note = note.unwrap();
                assert!(note.contains(expected), "{name}: {note}");
                assert!(report.lines().iter().any(|line| line == &format!("gpu note: {note}")), "{name}");
            } else {
                assert!(note.is_none(), "{name}: {value}");
            }
            assert!(report.value()["gpu"]["watts"].as_f64().is_some(), "{name}: the measured figure stays");
            // Recover the report for the next adapter.
            report = report.with_adapter(None);
        }
    }
}
