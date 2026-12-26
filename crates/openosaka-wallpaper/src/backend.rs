//! The window systems the wallpaper runs on. Each one creates a surface per output (`presentation::Native`), observes
//! what pauses the wallpaper and feeds the pointer, and runs the event loop; everything else is `crate::presentation`.
//!
//! | Window system | Module | Surface | Event loop |
//! |---|---|---|---|
//! | Wayland (wlr-layer-shell) | `wayland` | one background layer surface per output | `poll(2)` on the socket |
//! | X11 | `x11` | one desktop-type window per monitor | `winit_loop` |
//! | Windows | `windows` | one window per monitor under the shell's wallpaper host | `winit_loop` |
//!
//! `unix` holds the stop signals of the Linux backends. [`AudioWatch`] tells whether another program plays sound:
//! `pulse` on Linux, the Windows audio sessions on Windows. A new window system is a module here with its own `run` and an
//! arm in [`run`]. One that winit drives implements `winit_loop::WindowSystem`, whose outputs already implement
//! `Native`; any other implements `Native` for its surfaces and turns the presentation from its own loop. A new
//! operating system also joins the `cfg` lists of the `presentation` items the compiler then reports missing.
#[cfg(target_os = "linux")]
mod pulse;
#[cfg(target_os = "linux")]
mod unix;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(any(target_os = "linux", windows))]
mod windows;
#[cfg(any(target_os = "linux", windows))]
mod winit_loop;
#[cfg(target_os = "linux")]
mod x11;

#[cfg(target_os = "linux")]
pub(crate) use pulse::AudioWatch;
#[cfg(windows)]
pub(crate) use windows::{AudioWatch, check_gpu};

use std::error::Error;

use crate::cli::Run;

/// Runs the wallpaper on this system's window system until it ends; `true` when the user asked to switch to the game
/// window.
///
/// # Errors
/// The settings ask for what a wallpaper cannot do, no window system is reachable, or the wallpaper failed.
pub(crate) fn run(run: &Run) -> Result<bool, Box<dyn Error>> {
    #[cfg(any(target_os = "linux", windows))]
    crate::cli::check_mode(&run.settings)?;
    #[cfg(target_os = "linux")]
    return linux(run);
    #[cfg(windows)]
    return windows::run(run);
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = run;
        Err("openosaka-wallpaper supports only Linux (Wayland layer shell or X11) and Windows".into())
    }
}

/// Wayland where a compositor is reachable, else X11.
#[cfg(target_os = "linux")]
fn linux(run: &Run) -> Result<bool, Box<dyn Error>> {
    // The wallpaper is background work for its whole life; the threads it spawns from here inherit the slack.
    if let Err(error) = openosaka_runtime::background::relax_event_loop() {
        openosaka_runtime::warning!("startup", "cannot relax the event loop's timers: {error}");
    }
    let requested_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty())
        || std::env::var("WAYLAND_SOCKET").is_ok();
    match wayland::connect() {
        Ok(connection) => wayland::run(run, connection),
        // No Wayland compositor: an X session has no layer shell, its wallpaper is a desktop-type window.
        Err(error) if std::env::var_os("DISPLAY").is_some_and(|value| !value.is_empty()) => {
            if requested_wayland {
                openosaka_runtime::warning!("startup", "no Wayland compositor ({error}); using the X server");
            }
            x11::run(run)
        }
        Err(error) => {
            Err(format!("cannot connect to a Wayland compositor ({error}) or an X server (DISPLAY is not set)").into())
        }
    }
}
