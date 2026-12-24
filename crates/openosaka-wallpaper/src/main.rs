//! Optional wallpaper frontend: `openosaka-app` stays free of it.
//!
//! Modules: `run` (CLI, `FrameCap`, `Stats`), `pause` (the pause policy all frontends share), `throttle` (the pause
//! and the frame cap, decided once for every frontend), `presentation` (what the winit frontends share), `presenters`
//! (drawing and settings changes of every frontend's presenters), `linux`
//! (Wayland layer shell: `wall`, `handlers`, `pointer`, `idle`, `cover`, `surface`, `sys`; X11 desktop windows: `x11`),
//! `windows` (`app`, `ffi`, `logic`); the power state is read through `openosaka_runtime::power` and the frame cap is
//! scheduled by `openosaka_runtime::pacer::Pacer`.
//! Must not be depended on by any other crate; talks to the game only through `openosaka-runtime`'s `Shared` mailbox
//! (pointer events through `openosaka-input`) and to the GPU only through `openosaka-render`.
#![expect(clippy::print_stdout, reason = "the wallpaper binary prints its --help and status to stdout")]
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "linux", windows))]
mod pause;
#[cfg(any(target_os = "linux", windows))]
mod presentation;
#[cfg(any(target_os = "linux", windows))]
mod presenters;
mod run;
#[cfg(any(target_os = "linux", windows))]
mod throttle;
mod windows;

use std::{path::PathBuf, process, sync::OnceLock};

/// The session directory of this run, once its journal exists: where the crash hook writes `crash.json`.
static SESSION_DIR: OnceLock<PathBuf> = OnceLock::new();

fn main() {
    // SAFETY: first statement of `main`, before any thread is spawned.
    unsafe { openosaka_runtime::limit_allocator_arenas() };
    // SAFETY: still before any thread is spawned.
    #[cfg(all(feature = "audio", target_os = "linux"))]
    unsafe {
        openosaka_runtime::export_pulse_server()
    };
    openosaka_runtime::diagnostics::install();
    openosaka_runtime::journal::install_crash_hook(&SESSION_DIR, Some(crashed));
    if let Err(error) = run() {
        tracing::debug!(
            target: "openosaka::startup", event = "process.failed", detail = %error,
            "Wallpaper could not complete the command"
        );
        #[cfg(windows)]
        openosaka_desktop::windows_error::show_if_unavailable(&error.to_string());
        use std::io::Write;
        drop(writeln!(std::io::stderr().lock(), "openosaka-wallpaper: {error}"));
        process::exit(1);
    }
}

/// After a crash the session journal is on disk; `openosaka report` packages it.
fn crashed(session: &std::path::Path) {
    eprintln!(
        "openosaka-wallpaper crashed; the session journal is in {} (`openosaka report` packages it)",
        session.display()
    );
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let _span = tracing::info_span!(target: "openosaka::startup", "startup").entered();
    let run = run::parse_cli().into_run()?;
    if let Some(journal) = &run.journal {
        // Set once per process: nothing else sets it.
        drop(SESSION_DIR.set(journal.dir.clone()));
    }
    #[cfg(target_os = "linux")]
    let switch_requested = linux::run(&run)?;
    #[cfg(windows)]
    let switch_requested = windows::run(&run)?;
    #[cfg(any(target_os = "linux", windows))]
    {
        if switch_requested && let Some(command) = run.window {
            #[cfg(target_os = "linux")]
            if let Err(error) = openosaka_runtime::background::restore_event_loop() {
                openosaka_runtime::warning!("startup", "cannot restore the event loop's timers: {error}");
            }
            openosaka_desktop::handoff::launch(command)?;
        }
        Ok(())
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = run;
        Err("openosaka-wallpaper supports only Linux (Wayland layer shell or X11) and Windows".into())
    }
}
