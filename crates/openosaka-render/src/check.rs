//! Finds a way to start the GPU that the graphics driver survives.
//!
//! A driver that crashes takes the process with it and returns no error, so the fallback between backends inside one
//! [`GpuContext`] never sees it. [`GpuCheck::run`] therefore starts this executable again, once per
//! [`GpuAttempt`], and reads how each child ends; the child makes its window and calls [`answer`]. A start of the
//! configured choice that reached its first frame leaves a record ([`GpuCheck::started`]), and the next start skips
//! the check. The record is taken away before the GPU starts, so a crash brings the check back.

use std::{
    ffi::OsString,
    fmt, fs,
    path::{Path, PathBuf},
    process::{self, Command, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use openosaka_config::{Backend, Gpu, Settings};
use wgpu::rwh::{HasDisplayHandle, HasWindowHandle};

use crate::{AdapterKind, GpuContext, GpuProfile, SceneQuality};

/// The child started the GPU on a hardware adapter.
const EXIT_WORKS: i32 = 0;
/// The child started the GPU on a software adapter.
const EXIT_SOFTWARE: i32 = 10;
/// The GPU did not start and the renderer said why.
const EXIT_REFUSED: i32 = 11;
/// The child had no window to start the GPU on, which says nothing about the driver.
const EXIT_NO_WINDOW: i32 = 12;

/// How long a child may take. A context with its first frame takes one to two seconds on a laptop whose graphics card
/// was asleep; a driver that needs this long hangs.
const DEADLINE: Duration = Duration::from_secs(20);
/// How often a running child is looked at.
const POLL: Duration = Duration::from_millis(10);

/// The adapter name of WARP, the software adapter every Windows has.
/// Source: https://learn.microsoft.com/en-us/windows/win32/direct3darticles/directx-warp
const WARP_NAME: &str = "Microsoft Basic Render Driver";

/// One choice of `graphics.backend` and `graphics.gpu`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuAttempt {
    /// The graphics backend.
    pub backend: Backend,
    /// Which adapter renders.
    pub gpu: Gpu,
}

impl fmt::Display for GpuAttempt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "graphics.backend = \"{}\" and graphics.gpu = \"{}\"", self.backend.as_str(), self.gpu.as_str())
    }
}

/// How a child ended.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Verdict {
    Works,
    Software,
    /// The renderer returned an error.
    Refused,
    /// Nothing was learned about the driver.
    Unknown,
    /// The process crashed or hung, with what is known about it.
    Died(String),
}

/// No choice the settings leave open starts the GPU, and at least one crashed or hung.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuCheckError {
    /// Every choice tried, in order, and how it ended.
    tried: Vec<(GpuAttempt, String)>,
}

impl fmt::Display for GpuCheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the graphics driver does not start: ")?;
        for (attempt, reason) in &self.tried {
            write!(f, "{attempt} ({reason}); ")?;
        }
        write!(f, "update the graphics driver")?;
        // The configured choice was tried first; with both on `auto` there is nothing more to open up.
        if self.tried.first().is_some_and(|(first, _)| first.backend != Backend::Auto || first.gpu != Gpu::Auto) {
            write!(f, ", or set graphics.backend and graphics.gpu to \"auto\" to try the others")?;
        }
        Ok(())
    }
}

impl std::error::Error for GpuCheckError {}

/// The choice a run starts its GPU with.
#[derive(Debug, Clone)]
pub struct GpuCheck {
    /// The configured choice, or the first one after it that works.
    pub attempt: GpuAttempt,
    /// Why `attempt` is not the configured choice; `None` when it is.
    pub warning: Option<String>,
    record: Option<Record>,
}

impl GpuCheck {
    /// Finds the choice to start the GPU with for `settings` and `profile`. `arguments` makes the command line with
    /// which this executable checks one choice; `state_dir` holds the record, and without one every start checks.
    ///
    /// Only what the settings leave on `auto` varies: the other backends on the same adapter, then the other adapter,
    /// then the software one. A choice that differs from the configured one is found anew at every start, so a repaired
    /// driver is used again.
    ///
    /// # Errors
    /// Every choice failed and at least one crashed or hung. When all of them only returned errors, the configured
    /// choice is returned, and starting it reports its error.
    pub fn run(
        settings: &Settings,
        profile: GpuProfile,
        state_dir: Option<&Path>,
        arguments: impl Fn(&GpuAttempt) -> Vec<OsString>,
    ) -> Result<Self, GpuCheckError> {
        let configured = GpuAttempt { backend: settings.graphics.backend, gpu: settings.graphics.gpu.clone() };
        let record = state_dir.map(|dir| Record::new(dir, profile, &configured, SceneQuality::from_settings(settings)));
        if record.as_ref().is_some_and(Record::take) {
            return Ok(Self { attempt: configured, warning: None, record });
        }
        let (attempt, failed) = choose(attempts(&configured, profile), |attempt| {
            let verdict = check(&arguments(attempt));
            tracing::debug!(target: "openosaka::graphics", event = "graphics.checked", backend = attempt.backend.as_str(), verdict = ?verdict, "Graphics driver checked");
            verdict
        })?;
        let warning = failed.first().filter(|_| attempt != configured).map(|(first, reason)| {
            format!("the graphics driver does not start with {first} ({reason}); using {attempt}. Updating the driver may fix it")
        });
        let record = record.filter(|_| attempt == configured);
        Ok(Self { attempt, warning, record })
    }

    /// The run presented a frame: the next start with the same settings needs no check.
    pub fn started(self) {
        if let Some(record) = self.record
            && let Err(error) = record.write()
        {
            tracing::debug!(target: "openosaka::graphics", event = "graphics.check_record_failed", detail = %error, "The graphics check could not be recorded");
        }
    }
}

/// The file that says the configured choice started. Its text is what the choice depends on, so other settings or
/// another version check again.
#[derive(Debug, Clone)]
struct Record {
    path: PathBuf,
    text: String,
}

impl Record {
    fn new(dir: &Path, profile: GpuProfile, configured: &GpuAttempt, quality: SceneQuality) -> Self {
        let name = match profile {
            GpuProfile::Interactive => "gpu-window",
            GpuProfile::Wallpaper => "gpu-wallpaper",
        };
        Self { path: dir.join(name), text: format!("{} {configured:?} {quality:?}\n", env!("CARGO_PKG_VERSION")) }
    }

    /// Removes the record; `true` when it was there, for the same choice. One that cannot be removed does not count: it
    /// would outlive a crash.
    fn take(&self) -> bool {
        let same = fs::read_to_string(&self.path).is_ok_and(|text| text == self.text);
        fs::remove_file(&self.path).is_ok() && same
    }

    fn write(&self) -> std::io::Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(&self.path, &self.text)
    }
}

/// The choices to try for `configured`, best first.
fn attempts(configured: &GpuAttempt, profile: GpuProfile) -> Vec<GpuAttempt> {
    let backends: &[Backend] = match &configured.backend {
        Backend::Auto => &[Backend::Auto, Backend::Dx12, Backend::OpenGl],
        named => std::slice::from_ref(named),
    };
    let other = match profile {
        GpuProfile::Interactive => Gpu::LowPower,
        GpuProfile::Wallpaper => Gpu::HighPerformance,
    };
    let any_gpu = configured.gpu == Gpu::Auto;
    let gpus = std::iter::once(configured.gpu.clone()).chain(any_gpu.then_some(other));
    let mut attempts: Vec<GpuAttempt> =
        gpus.flat_map(|gpu| backends.iter().map(move |&backend| GpuAttempt { backend, gpu: gpu.clone() })).collect();
    if any_gpu && backends.contains(&Backend::Dx12) {
        attempts.push(GpuAttempt { backend: Backend::Dx12, gpu: Gpu::Named(WARP_NAME.to_owned()) });
    }
    attempts
}

/// The first of `attempts` that works on a hardware adapter, else the first that works on a software one, with the
/// ones that failed before the search ended. An attempt that could not be checked is taken as it is.
fn choose(
    attempts: Vec<GpuAttempt>,
    mut check: impl FnMut(&GpuAttempt) -> Verdict,
) -> Result<(GpuAttempt, Vec<(GpuAttempt, String)>), GpuCheckError> {
    let configured = attempts.first().cloned();
    let (mut software, mut failed, mut died) = (None, Vec::new(), false);
    for attempt in attempts {
        match check(&attempt) {
            Verdict::Works | Verdict::Unknown => return Ok((attempt, failed)),
            Verdict::Software => software = software.or(Some(attempt)),
            Verdict::Refused => failed.push((attempt, "it reported an error".to_owned())),
            Verdict::Died(reason) => {
                died = true;
                failed.push((attempt, reason));
            }
        }
    }
    match software.or(configured.filter(|_| !died)) {
        Some(attempt) => Ok((attempt, failed)),
        None => Err(GpuCheckError { tried: failed }),
    }
}

/// Runs this executable with `arguments` and reads its answer.
fn check(arguments: &[OsString]) -> Verdict {
    let Ok(program) = std::env::current_exe() else { return Verdict::Unknown };
    let mut command = Command::new(program);
    command.args(arguments);
    #[cfg(windows)]
    if std::env::var_os("OPENOSAKA_DESKTOP_LAUNCH").is_some() {
        use std::os::windows::process::CommandExt;
        /// This process has no console, and a console executable started from it would open one.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    watch(command, DEADLINE)
}

/// Runs `command` for at most `deadline`. Its stderr is this process's, so `OPENOSAKA_LOG` shows what it tried.
fn watch(mut command: Command, deadline: Duration) -> Verdict {
    let Ok(mut child) = command.stdin(Stdio::null()).stdout(Stdio::null()).spawn() else { return Verdict::Unknown };
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return match status.code() {
                    Some(EXIT_WORKS) => Verdict::Works,
                    Some(EXIT_SOFTWARE) => Verdict::Software,
                    Some(EXIT_REFUSED) => Verdict::Refused,
                    Some(EXIT_NO_WINDOW) => Verdict::Unknown,
                    _ => Verdict::Died(format!("it crashed, {status}")),
                };
            }
            Ok(None) if started.elapsed() < deadline => thread::sleep(POLL),
            result => {
                drop(child.kill());
                drop(child.wait());
                return match result {
                    Ok(_) => Verdict::Died(format!("it did not answer in {} seconds", deadline.as_secs())),
                    Err(_) => Verdict::Unknown,
                };
            }
        }
    }
}

/// The child's side of [`GpuCheck::run`]: starts the GPU on `window` as `settings` and `profile` ask and ends the
/// process with the answer. The context is never dropped, so only its start is judged.
pub fn answer<W, D>(window: Arc<W>, display: D, size: (u32, u32), profile: GpuProfile, settings: &Settings) -> !
where
    W: HasWindowHandle + HasDisplayHandle + Send + Sync + 'static,
    D: HasDisplayHandle + fmt::Debug + Clone + Send + Sync + 'static,
{
    let started = GpuContext::new(
        window,
        display,
        size,
        size,
        settings.fit,
        settings.graphics.backend,
        profile,
        &settings.graphics.gpu,
        SceneQuality::from_settings(settings),
    );
    process::exit(match &started {
        Ok((context, _)) if context.adapter_kind() == AdapterKind::Software => EXIT_SOFTWARE,
        Ok(_) => EXIT_WORKS,
        Err(_) => EXIT_REFUSED,
    })
}

/// [`answer`] for a child that could not make its window.
pub fn answer_without_window() -> ! {
    process::exit(EXIT_NO_WINDOW)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_testkit::Scratch;

    fn attempt(backend: Backend, gpu: Gpu) -> GpuAttempt {
        GpuAttempt { backend, gpu }
    }

    fn died() -> Verdict {
        Verdict::Died("it crashed".to_owned())
    }

    /// The same adapter comes before the other one, software last, and a setting that is not `auto` never varies.
    #[test]
    fn only_what_is_left_on_auto_varies() {
        use Backend::{Auto, Dx12, OpenGl, Vulkan};
        let warp = || Gpu::Named(WARP_NAME.to_owned());
        let check = |configured: (Backend, Gpu), profile, expected: Vec<(Backend, Gpu)>| {
            let found = attempts(&attempt(configured.0, configured.1.clone()), profile);
            let expected: Vec<_> = expected.into_iter().map(|(backend, gpu)| attempt(backend, gpu)).collect();
            assert_eq!(found, expected, "{configured:?} {profile:?}");
        };
        check(
            (Auto, Gpu::Auto),
            GpuProfile::Wallpaper,
            vec![
                (Auto, Gpu::Auto),
                (Dx12, Gpu::Auto),
                (OpenGl, Gpu::Auto),
                (Auto, Gpu::HighPerformance),
                (Dx12, Gpu::HighPerformance),
                (OpenGl, Gpu::HighPerformance),
                (Dx12, warp()),
            ],
        );
        check((Vulkan, Gpu::Auto), GpuProfile::Interactive, vec![(Vulkan, Gpu::Auto), (Vulkan, Gpu::LowPower)]);
        check(
            (Auto, Gpu::LowPower),
            GpuProfile::Wallpaper,
            vec![(Auto, Gpu::LowPower), (Dx12, Gpu::LowPower), (OpenGl, Gpu::LowPower)],
        );
        check((Vulkan, Gpu::LowPower), GpuProfile::Wallpaper, vec![(Vulkan, Gpu::LowPower)]);
    }

    /// Each row gives the verdict of each attempt and which one is chosen (`None`: the check fails).
    #[test]
    fn the_first_attempt_the_driver_survives_is_chosen() {
        let all = || {
            vec![
                attempt(Backend::Auto, Gpu::Auto),
                attempt(Backend::Dx12, Gpu::Auto),
                attempt(Backend::OpenGl, Gpu::Auto),
            ]
        };
        for (name, verdicts, chosen) in [
            ("healthy", [Verdict::Works, died(), died()], Some(0)),
            ("the first crashes", [died(), Verdict::Works, died()], Some(1)),
            ("the first returns an error", [Verdict::Refused, died(), Verdict::Works], Some(2)),
            ("hardware before software", [died(), Verdict::Software, Verdict::Works], Some(2)),
            ("only software", [died(), Verdict::Software, Verdict::Refused], Some(1)),
            ("no window to check on", [Verdict::Unknown, died(), died()], Some(0)),
            (
                "errors alone are left to the real start",
                [Verdict::Refused, Verdict::Refused, Verdict::Refused],
                Some(0),
            ),
            ("nothing survives", [died(), Verdict::Refused, died()], None),
        ] {
            let mut verdicts = verdicts.into_iter();
            let found = choose(all(), |_| verdicts.next().unwrap());
            assert_eq!(
                found.ok().map(|(attempt, _)| attempt),
                chosen.map(|index: usize| all().remove(index)),
                "{name}"
            );
        }
    }

    /// A record counts once: a run that ends before its first frame leaves none, and the next start checks again.
    #[test]
    fn a_record_counts_once_and_only_for_the_same_settings() {
        let scratch = Scratch::new("gpu-check-record");
        let record =
            |gpu| Record::new(&scratch, GpuProfile::Wallpaper, &attempt(Backend::Auto, gpu), SceneQuality::LEVEL_ZERO);
        assert!(!record(Gpu::Auto).take(), "nothing was recorded yet");
        record(Gpu::Auto).write().unwrap();
        assert!(record(Gpu::Auto).take());
        assert!(!record(Gpu::Auto).take(), "the first take removed it");
        record(Gpu::Auto).write().unwrap();
        assert!(!record(Gpu::LowPower).take(), "other settings");
    }

    #[cfg(unix)]
    #[test]
    fn a_child_that_crashes_or_hangs_is_told_from_one_that_answers() {
        let run = |script: &str, deadline| {
            let mut command = Command::new("sh");
            command.args(["-c", script]);
            watch(command, deadline)
        };
        for (script, expected) in [
            ("exit 0", Verdict::Works),
            ("exit 10", Verdict::Software),
            ("exit 11", Verdict::Refused),
            ("exit 12", Verdict::Unknown),
        ] {
            assert_eq!(run(script, DEADLINE), expected, "{script}");
        }
        assert!(matches!(run("kill -SEGV $$", DEADLINE), Verdict::Died(_)));
        assert!(matches!(run("exec sleep 60", Duration::from_millis(50)), Verdict::Died(_)));
        assert_eq!(watch(Command::new("./no-such-program"), DEADLINE), Verdict::Unknown);
    }
}
