//! Autonomous mode: `openosaka-scene` drives the simulation through `AutonomousScene`. Modern pacing runs a fixed game
//! clock (times `game.speed`) on its own thread; original pacing runs one update per presented frame.
//! Presentation reads the latest prepared state.
//!
//! Window mode also owns the original CONFIGMENU panel (`crate::menu`): it pauses the game at a pass boundary
//! (modern: acknowledged by `Wake::PauseApplied`; original/coupled: locally), draws over the last game frame and
//! applies each control to its real owner. The wallpaper has none of this.
#[cfg(feature = "window")]
mod battery;
#[cfg(feature = "window")]
pub(crate) mod gpu_check;
#[cfg(feature = "window")]
mod hud;
#[cfg(feature = "window")]
mod identity;
#[cfg(feature = "window")]
mod input;
#[cfg(feature = "window")]
mod present;
#[cfg(feature = "window")]
mod splash;
#[cfg(feature = "window")]
mod window;
#[cfg(feature = "window")]
use window::windowed;

#[cfg(feature = "window")]
use std::time::{Duration, Instant};
use std::{error::Error, path::PathBuf};

use openosaka_config::{Fit, Fullscreen, MenuKind, Pacing, Persistence, Settings};
use openosaka_content::ContentStore;
use openosaka_runtime::session::Director;
use openosaka_runtime::{CameraPointer, Console, WorldInput, WorldSpec, headless, with_world, with_world_recovering};
#[cfg(feature = "window")]
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
#[cfg(feature = "window")]
use winit::window::Window;

#[cfg(feature = "window")]
const TITLE: &str = concat!("OpenOsaka (", env!("CARGO_PKG_VERSION"), ")");
/// The original waits one second after the Quit confirm sound before closing (`Sleep(1000)`, `0042ab33..abc1`).
#[cfg(feature = "window")]
const QUIT_DELAY: Duration = Duration::from_millis(1000);

/// Prints one console line of the world on stdout: the world never prints, this frontend owns stdout.
fn print_line(line: std::fmt::Arguments<'_>) {
    println!("{line}");
}

#[cfg_attr(
    not(feature = "window"),
    expect(dead_code, reason = "window-only settings; only the window frontend reads them")
)]
pub(crate) struct Options {
    /// Imported content directory (`Settings::content_dir`): holds `base/content.toml`.
    pub content: PathBuf,
    pub seed: Option<u32>,
    /// The backend and adapter a check of the driver chose; `None` takes them from `settings`.
    #[cfg(feature = "window")]
    pub gpu_check: Option<openosaka_render::GpuCheck>,
    /// How the renderer fits the scene and maps the centred canvas to the surface.
    pub fit: Fit,
    pub headless_passes: Option<u64>,
    /// Window mode: after this many update callbacks, read back the presented frame to a PPM and exit.
    pub capture: Option<(u64, PathBuf)>,
    /// Initial world time in seconds; `None` uses the constructor default of 64,800 seconds (18:00).
    pub world_seconds: Option<f32>,
    /// The calendar date of the rules; `None` follows the local date.
    pub date: Option<openosaka_runtime::session::Date>,
    /// Project pacing setting; not part of `tsu_han.cfg`.
    pub pacing: Pacing,
    /// Scripted left clicks `(simulation update, window x, window y)` (`--click`, repeatable).
    pub clicks: Vec<(u64, i32, i32)>,
    /// Initial inner size in physical pixels; the canvas size when `None`.
    pub size: Option<(u32, u32)>,
    pub fullscreen: Fullscreen,
    /// `frame.present_mode`: how the window's frames reach the display.
    pub present_mode: openosaka_config::PresentMode,
    /// Presentation cap in frames per second; `None` is uncapped. With original pacing it is the game speed.
    pub max_fps: Option<u32>,
    /// Where the power state is read from for `frame.battery_fps`; `None` is the system's own. A fixture directory
    /// for the tests and `openosaka debug power`, never the user's `/sys`.
    pub sysfs_root: Option<PathBuf>,
    /// Explicit modern audio override; `None` = `openosaka_config::DEFAULT_AUDIO` (on, the shipped `SoundMode` 1).
    pub audio: Option<bool>,
    /// Master volume percent (modern control, not a proved original curve).
    pub volume: u8,
    /// Resolved profile; `None` is stateless.
    pub persistence: Option<Persistence>,
    pub visual: openosaka_config::VisualOptions,
    /// File settings with the CLI overrides applied: the menu's baseline and the document it edits.
    pub settings: Settings,
    /// The CLI values that win over the file, re-applied after every settings write.
    pub overrides: openosaka_config::Overrides,
    /// Where this session is journaled; `None` records nothing (`debug.journal = false`, or no state directory).
    pub journal: Option<openosaka_runtime::journal::JournalSpec>,
    /// The sibling wallpaper launch, available only for ordinary compatible runs.
    #[cfg(all(feature = "window", any(target_os = "linux", windows)))]
    pub wallpaper: Option<std::process::Command>,
    /// This program again, with the arguments of this run, for the menu's Restart now.
    #[cfg(all(feature = "window", any(target_os = "linux", windows)))]
    pub restart: Option<std::process::Command>,
    /// Lines the previous run could not finish before it restarted this one: the menu shows them when it first opens.
    #[cfg_attr(not(feature = "window"), expect(dead_code, reason = "only the menu of the window shows them"))]
    pub notices: Vec<String>,
    /// The calls of `play --scenario`, made on the window's world.
    pub director: Option<Box<dyn Director>>,
    /// The window closes when standard input ends.
    pub close_with_stdin: bool,
}

/// The directories the settings file may not live in or alias: the content directory and the mods directory (sources,
/// zips, `order.txt`), like the profile's protected list.
pub(crate) fn settings_protected(content: &std::path::Path, settings: &Settings) -> Vec<PathBuf> {
    vec![content.to_path_buf(), settings.mods_dir()]
}

pub(crate) fn run(mut options: Options) -> Result<(), Box<dyn Error>> {
    #[cfg(feature = "window")]
    let began = Instant::now();
    if options.pacing == Pacing::Original && options.settings.game.speed_milli != openosaka_config::MILLI {
        return Err("game.speed applies only to game.pacing = \"modern\" (original is bound to the frame rate)".into());
    }
    if options.headless_passes.is_none() && options.settings.window.clip && options.fullscreen == Fullscreen::Borderless
    {
        return Err("window.clip = true (Window&Clip) and window.fullscreen = \"borderless\" exclude each other".into());
    }
    let windowed_run = options.headless_passes.is_none();
    #[cfg(not(feature = "window"))]
    if windowed_run {
        crate::compiled_out("window", "a window run (only `play --headless` runs here)");
        return Err("nothing to run".into());
    }
    let hud_allowed = windowed_run;
    let pointer = CameraPointer::default();
    let content = ContentStore::open_with_mods(&options.content, &options.settings.mods_dir())
        .map_err(|error| format!("content at {}: {error}", options.content.display()))?;
    let spec = WorldSpec {
        content: &content,
        seed: options.seed,
        world_seconds: options.world_seconds,
        date: options.date,
        pacing: options.pacing,
        visual: options.visual,
        resolution: options.settings.resolution,
        camera_auto: options.settings.game.camera_auto,
        hirahira: options.settings.game.hirahira,
        hidden_content: options.settings.game.hidden_content,
        mod_options: options.settings.mod_options.clone(),
        menu: hud_allowed && options.settings.window.menu == MenuKind::Original,
        initialize: windowed_run && options.settings.game.initialize,
        clip: windowed_run && options.settings.window.clip,
        audio: options.audio,
        volume: options.volume,
        mute_when_hidden: options.settings.audio.mute_when_hidden,
        audio_device: options.settings.audio.device.clone(),
        headless: !windowed_run,
        clicks: options.clicks.clone(),
        pointer: &pointer,
        persistence: options.persistence.clone(),
        autobuy_ms: options.settings.game.autobuy.then_some(options.settings.game.autobuy_windup_ms),
        console: Console::to(&print_line),
        journal: options.journal.clone(),
    };
    let director = options.director.take();
    let run_world = |input: WorldInput<'_>| -> Result<Exit, Box<dyn Error>> {
        match options.headless_passes {
            Some(passes) => headless(&mut input.build()?, passes).map(|()| Exit::Closed(no_ops())).map_err(Into::into),
            #[cfg(feature = "window")]
            None => {
                let journal = input.journal.clone();
                let result = windowed(input, &options, began);
                if let (Err(error), Some(journal)) = (&result, journal) {
                    journal.fail(&error.to_string());
                }
                result
            }
            #[cfg(not(feature = "window"))]
            None => unreachable!("a window run is refused above"),
        }
    };
    let exit = match director {
        None => with_world_recovering(spec, run_world)?,
        // A scenario tests the mods it was given: a world without one of them is a failure, not a fallback.
        Some(director) => with_world(spec, |mut input| {
            if let Some(reason) = &input.fallback {
                return Err(reason.clone().into());
            }
            input.director = Some(director);
            run_world(input)
        })?,
    };
    // The world has saved and let go of the content and the profile: what the menu queued can touch them now.
    drop(content);
    #[cfg(feature = "window")]
    finish(exit, options)?;
    #[cfg(not(feature = "window"))]
    let _ = exit;
    Ok(())
}

/// How a run of the game ended.
pub(crate) enum Exit {
    /// The run is over: the window closed, or the player quit. The operations the menu queued still wait.
    Closed(Ops),
    /// The wallpaper takes over; the queued operations run first.
    #[cfg(feature = "window")]
    Switch(Ops),
    /// The player asked for Restart now: the queued operations run, then this program starts again.
    #[cfg(feature = "window")]
    Restart(Ops),
}

/// The operations the menu queued for the end of the run.
#[cfg(feature = "window")]
pub(crate) type Ops = Vec<openosaka_menu::host::ExitOp>;
/// Without a window there is no menu and nothing to queue.
#[cfg(not(feature = "window"))]
pub(crate) struct Ops;

/// No operations waiting.
fn no_ops() -> Ops {
    #[cfg(feature = "window")]
    return Vec::new();
    #[cfg(not(feature = "window"))]
    Ops
}

/// What follows the end of a window run: the queued operations, then a handover or a restart.
#[cfg(feature = "window")]
fn finish(exit: Exit, options: Options) -> Result<(), Box<dyn Error>> {
    match exit {
        Exit::Closed(ops) => {
            crate::exit_ops::run(&ops, &options.settings, options.persistence.as_ref());
        }
        Exit::Switch(ops) => {
            let outcome = crate::exit_ops::run(&ops, &options.settings, options.persistence.as_ref());
            #[cfg(any(target_os = "linux", windows))]
            if let Some(mut command) = options.wallpaper {
                // The command names the save that played; a rename that just ran moved it. The last `--set` wins.
                if let Some(name) = &outcome.renamed {
                    command.arg("--set").arg(format!("game.save={name}"));
                }
                openosaka_desktop::handoff::launch(command)?;
            }
            #[cfg(not(any(target_os = "linux", windows)))]
            let _ = outcome;
        }
        Exit::Restart(ops) => {
            let outcome = crate::exit_ops::run(&ops, &options.settings, options.persistence.as_ref());
            let failures = outcome.failures;
            #[cfg(any(target_os = "linux", windows))]
            if let Some(mut command) = options.restart {
                // A `game.save` given on the command line is repeated by the restart: it names the renamed save now.
                if let Some(name) = &outcome.renamed
                    && options.overrides.set.iter().any(|(key, _)| key == "game.save")
                {
                    command.arg("--set").arg(format!("game.save={name}"));
                }
                if !failures.is_empty() {
                    let report = std::env::temp_dir().join(format!("openosaka-restart-{}.txt", std::process::id()));
                    // A file made now, never an existing one or a link: the name is predictable.
                    let written = std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&report)
                        .and_then(|mut file| std::io::Write::write_all(&mut file, failures.join("\n").as_bytes()));
                    match written {
                        Ok(()) => {
                            command.arg("--restart-report").arg(report);
                        }
                        Err(error) => openosaka_runtime::warning!(
                            "window",
                            "the report of the operations that failed could not be written: {error}"
                        ),
                    }
                }
                openosaka_desktop::handoff::launch(command)?;
            } else {
                openosaka_runtime::warning!("window", "this run cannot start again by itself: start it again by hand");
            }
            #[cfg(not(any(target_os = "linux", windows)))]
            let _ = failures;
        }
    }
    Ok(())
}

/// Whether this window system lets a client place a window and set its stacking level (X11, Win32). Wayland
/// does not (winit 0.30 documents `set_outer_position`/`set_window_level` as unsupported there).
#[cfg(feature = "window")]
fn can_place_window(window: &Window) -> bool {
    window.window_handle().is_ok_and(|handle| {
        matches!(handle.as_raw(), RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_) | RawWindowHandle::Win32(_))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The menu's settings writes may not land in the content directory or in the mods directory.
    #[test]
    fn the_settings_writer_protects_the_content_and_the_mods_directories() {
        let dir = openosaka_testkit::Scratch::new("app-protected");
        let (content, mods) = (dir.join("content"), dir.join("mods"));
        std::fs::create_dir_all(&content).unwrap();
        std::fs::create_dir_all(&mods).unwrap();
        let settings = openosaka_config::Settings {
            mods: Some(mods.clone()),
            source: Some(mods.join("settings.toml")),
            ..openosaka_config::Settings::default()
        };
        let protected = settings_protected(&content, &settings);
        assert_eq!(protected, [content.clone(), mods.clone()]);
        // `persist` passes exactly this list: a settings file inside `mods/` is refused and nothing is written.
        assert!(settings.update(&[openosaka_config::Change::Set("audio.volume", "5")], &protected).is_err());
        assert!(!mods.join("settings.toml").exists());
    }
}
