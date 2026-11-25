//! X11 desktop wallpaper frontend, for a session that has no Wayland compositor.
//!
//! One borderless winit window per selected monitor, typed `_NET_WM_WINDOW_TYPE_DESKTOP`, asked to stay below every other
//! window and, unless the control bindings give the mouse something to do, transparent to the pointer, so the window manager can treat it as the
//! desktop background. Modules: `app`
//! (event loop, windows, monitors), `idle` (the X server's idle clock), `outputs` (monitor selection). The pass thread,
//! the frame cap, the pause and drawing are `presentation` and `throttle`, shared with the Windows frontend.
mod app;
mod idle;
mod outputs;

use std::{error::Error, sync::Arc};

use openosaka_runtime::CameraPointer;

use super::sys;
use crate::common::Run;

/// Runs the wallpaper on the X server `$DISPLAY` names; `true` when the user asked to switch to the game window.
pub(super) fn run(run: &Run) -> Result<bool, Box<dyn Error>> {
    // The signal handlers write to this wake pipe, so it outlives the event loop; the loop reads `sys::stopped`.
    let wake = sys::Wake::new()?;
    wake.stop_on_signals();
    let pointer = Arc::new(CameraPointer::default());
    run.with_world(&pointer, |input| app::wallpaper(run, input, Arc::clone(&pointer)))
}
