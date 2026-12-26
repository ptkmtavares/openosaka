//! `openosaka mod dev DIR`: the folder of a mod built into a mods directory of its own and played in a window that
//! closes and opens again after every change that builds.
//!
//! The window is another process (`openosaka play`), because a window cannot move from one world to another. Its
//! standard input is a pipe this command holds: closing it closes the window in order, and the window also closes when
//! this command is gone.
mod interrupt;
mod project;

use std::{
    error::Error,
    fs, io,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

use openosaka_config::{Mode, Settings, cli::SettingsArgs};
use openosaka_desktop::watch::FileWatch;

use self::project::{Project, Refresh};
use crate::cli::ModDevArgs;

/// How often the command looks at the window and at Ctrl+C while nothing changes.
const POLL: Duration = Duration::from_millis(100);
/// How long the window has to save and close before it is stopped.
const CLOSE_DEADLINE: Duration = Duration::from_secs(10);

/// A directory under the system temp directory, removed when the run ends.
struct Work(PathBuf);

impl Work {
    fn new() -> io::Result<Self> {
        for number in 0_u32.. {
            let path = std::env::temp_dir().join(format!("openosaka-dev-{}-{number}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            openosaka_runtime::warning!("mods", "could not remove {}: {error}", self.0.display());
        }
    }
}

/// The open window and the mods directory it reads.
struct Window {
    process: Child,
    mods: PathBuf,
}

impl Window {
    fn open(mut command: Command, mods: PathBuf) -> io::Result<Self> {
        command.stdin(Stdio::piped());
        interrupt::shield(&mut command);
        Ok(Self { process: command.spawn()?, mods })
    }

    /// How the window ended, once it did.
    fn ended(&mut self) -> io::Result<Option<ExitStatus>> {
        self.process.try_wait()
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        drop(self.process.stdin.take());
        let deadline = Instant::now() + CLOSE_DEADLINE;
        while matches!(self.process.try_wait(), Ok(None)) && Instant::now() < deadline {
            thread::sleep(POLL / 5);
        }
        if matches!(self.process.try_wait(), Ok(None)) {
            openosaka_runtime::warning!(
                "mods",
                "the window did not close in {} seconds; stopping it",
                CLOSE_DEADLINE.as_secs()
            );
            // It may have ended just now: there is then nothing to stop.
            let _ = self.process.kill();
            let _ = self.process.wait();
        }
    }
}

struct Dev<'a> {
    settings_args: &'a SettingsArgs,
    settings: Settings,
    args: &'a ModDevArgs,
    work: &'a Path,
    /// The settings file of the window.
    config: PathBuf,
    /// The imported content, absolute: a relative one resolves against the player's settings file.
    content: PathBuf,
    project: Project,
    window: Option<Window>,
}

impl Dev<'_> {
    /// Builds what changed and, when that works, opens the window on it in place of the one that shows. A build or a
    /// scene that fails is printed and leaves the window alone.
    fn reload(&mut self) -> Result<(), Box<dyn Error>> {
        let started = Instant::now();
        let shown = self.window.as_ref().map(|window| window.mods.as_path());
        let built = match self.project.refresh(shown) {
            Ok(Refresh::Unchanged) => return Ok(()),
            Ok(Refresh::Built(built)) => built,
            Err(error) => {
                self.failed(&error.to_string());
                return Ok(());
            }
        };
        for warning in &built.warnings {
            openosaka_runtime::warning!("mods", "{warning}");
        }
        let settings = Settings { mods: Some(built.mods.clone()), ..self.settings.clone() };
        let scene = match scene_file(&settings, self.settings_args, self.args, self.work) {
            Ok(scene) => scene,
            Err(error) => {
                self.failed(&error);
                return Ok(());
            }
        };
        // Closed by hand while this was building: that ends the command.
        if let Some(window) = &mut self.window
            && window.ended()?.is_some_and(|status| status.success())
        {
            return Ok(());
        }
        println!("Built mod `{}` in {:.1} s; opening the game", built.id, started.elapsed().as_secs_f32());
        let seed = self.settings.game.seed.unwrap_or(1);
        let command =
            play_command(self.settings_args, &self.config, &self.content, &built.mods, scene.as_deref(), seed)?;
        self.window = None;
        self.window = Some(Window::open(command, built.mods)?);
        Ok(())
    }

    fn failed(&self, error: &str) {
        eprintln!("error: {error}");
        if self.window.is_some() {
            println!("The window stays as it was");
        } else {
            println!("Waiting for a change; Ctrl+C ends");
        }
    }
}

/// The scenario the window loops: the one of `--scenario`, or one written for `--script` or `--action` with the mods as
/// they are now. `None` without any of them.
#[cfg(feature = "debug")]
fn scene_file(
    settings: &Settings,
    settings_args: &SettingsArgs,
    args: &ModDevArgs,
    work: &Path,
) -> Result<Option<PathBuf>, String> {
    use crate::{
        debug::{
            live::Live,
            scene::{self, Stage, Subject},
        },
        debug_args::Canvas,
    };

    if let Some(file) = &args.scenario {
        // Refuses a scenario that a window cannot loop before one is opened for it.
        if Live::load(file, true)?.profile.is_some() {
            return Err(format!(
                "{}: `mod dev` saves nothing, so world_start cannot name a `profile`; give her items with item_grant",
                file.display()
            ));
        }
        return Ok(Some(file.clone()));
    }
    let subject = match (&args.script, &args.action) {
        (Some(script), _) => Subject::Script(script),
        (None, Some(action)) => Subject::Action { name: action, milliseconds: None },
        (None, None) => return Ok(None),
    };
    let canvas = match settings.resolution.unwrap_or(openosaka_config::DEFAULT_WINDOW_CONFIG) {
        0 => Canvas::Small,
        1 => Canvas::Medium,
        _ => Canvas::Big,
    };
    let stage = Stage { seed: settings.game.seed.unwrap_or(1), canvas, options: &[], grant: &args.grant };
    let scene = scene::scene(settings, settings_args.config.clone(), subject, &stage)?;
    let path = work.join("scene.jsonl");
    fs::write(&path, scene.text).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(Some(path))
}

#[cfg(not(feature = "debug"))]
fn scene_file(_: &Settings, _: &SettingsArgs, _: &ModDevArgs, _: &Path) -> Result<Option<PathBuf>, String> {
    Ok(None)
}

/// A copy of the settings file and of the user's presets in `work`: what the player changes in the window's menu goes there
/// and lasts until the command ends.
fn settings_copy(settings: &Settings, given: Option<&Path>, work: &Path) -> io::Result<PathBuf> {
    let directory = work.join("settings");
    let presets = directory.join(openosaka_config::presets::DIR);
    fs::create_dir_all(&presets)?;
    let copy = directory.join("openosaka.toml");
    let default = || openosaka_config::default_path(openosaka_config::host_env, openosaka_config::IS_WINDOWS);
    match given.map(Path::to_path_buf).or_else(default).map(fs::read) {
        Some(Ok(text)) => fs::write(&copy, text)?,
        // No settings yet: the defaults.
        Some(Err(error)) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => fs::write(&copy, "")?,
    }
    let entries = match fs::read_dir(settings.presets_dir()) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(copy),
        entries => entries?,
    };
    for entry in entries {
        let path = entry?.path();
        if let Some(name) = path.file_name().filter(|_| path.is_file()) {
            fs::copy(&path, presets.join(name))?;
        }
    }
    Ok(copy)
}

/// `openosaka play` with this run's settings on `mods`, looping `scene` when there is one. Nothing it plays is saved.
fn play_command(
    settings: &SettingsArgs,
    config: &Path,
    content: &Path,
    mods: &Path,
    scene: Option<&Path>,
    seed: u32,
) -> Result<Command, Box<dyn Error>> {
    let mut command = Command::new(std::env::current_exe()?);
    command.arg("--config").arg(config).arg("--content").arg(content);
    if let Some(preset) = &settings.preset {
        command.arg("--preset").arg(preset);
    }
    for (key, value) in &settings.set {
        command.arg("--set").arg(format!("{key}={value}"));
    }
    let mods = mods.to_str().ok_or_else(|| format!("{}: the temp directory is not UTF-8", mods.display()))?;
    // No tray, whose switch to the wallpaper would start another program; nothing written that is not the player's.
    for value in ["app.mode=window", "app.tray=false", "debug.journal=false", "game.initialize=false"] {
        command.args(["--set", value]);
    }
    command.arg("--set").arg(format!("paths.mods={mods}")).args(["play", "--close-with-stdin"]);
    match scene {
        Some(file) => {
            command.args(["--set", "game.pacing=modern", "--loop", "--scenario"]).arg(file);
        }
        None => {
            command.args(["--persistence", "off", "--seed"]).arg(seed.to_string());
        }
    }
    Ok(command)
}

/// `openosaka mod dev`.
pub(crate) fn run(settings_args: &SettingsArgs, args: ModDevArgs) -> Result<(), Box<dyn Error>> {
    #[cfg(not(feature = "debug"))]
    if args.script.is_some() || args.action.is_some() || args.scenario.is_some() {
        crate::compiled_out("debug", "`mod dev` with --script, --action or --scenario");
        return Err("nothing to run".into());
    }
    let settings = settings_args.load(Some(Mode::Window))?;
    let content = std::path::absolute(settings.content_dir()?)?;
    let installed = std::path::absolute(settings.mods_dir())?;
    let folder = std::path::absolute(&args.directory)?;
    if !folder.join(openosaka_content::MANIFEST_FILE).is_file() {
        return Err(format!("{}: not the folder of a mod: it has no mod.toml", folder.display()).into());
    }
    interrupt::install()?;
    // Before the window, which is dropped first: the directory goes once nothing reads it.
    let work = Work::new()?;
    let (changed, changes) = mpsc::sync_channel(1);
    let _watch = FileWatch::folder(&folder, move || {
        // A change already waiting covers this one.
        let _ = changed.try_send(());
    })
    .map_err(|error| format!("cannot watch {}: {error}", folder.display()))?;
    println!("Watching {}; close the window or press Ctrl+C to end", folder.display());
    let config = settings_copy(&settings, settings_args.config.as_deref(), &work.0)
        .map_err(|error| format!("cannot copy the settings: {error}"))?;
    let project = Project::new(folder, content.clone(), installed, work.0.clone());
    let mut dev = Dev { settings_args, settings, args: &args, work: &work.0, config, content, project, window: None };
    let mut changed = true;
    while !interrupt::requested() {
        if let Some(window) = &mut dev.window
            && let Some(status) = window.ended()?
        {
            if status.success() {
                println!("The window closed");
                return Ok(());
            }
            eprintln!("error: the game ended with {status}; it opens again after the next change");
            dev.window = None;
        }
        if std::mem::take(&mut changed) {
            dev.reload()?;
        }
        match changes.recv_timeout(POLL) {
            Ok(()) => changed = true,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err("the folder watch stopped".into()),
        }
    }
    Ok(())
}
