//! The wallpaper's side of the graphics driver check (`openosaka_render::GpuCheck`): the command line that checks one
//! choice, and the window under the shell's wallpaper host the checking process starts the GPU on. The window has the
//! parent, styles and size of a real one, because a driver can fail on those alone; it is never shown.

use std::sync::Arc;

use openosaka_config::{Mode, Settings};
use openosaka_render::{GpuCheck, GpuCheckError, GpuProfile, answer, answer_without_window};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop},
    window::{Window, WindowId},
};

use super::{app::open_window, ffi, logic::Rect, logic::choose_layout};
use crate::cli::Run;

/// The backend and adapter this run starts with.
pub(super) fn find(run: &Run) -> Result<GpuCheck, GpuCheckError> {
    let state = openosaka_config::default_state_dir(openosaka_config::host_env, openosaka_config::IS_WINDOWS);
    let check = GpuCheck::run(&run.settings, GpuProfile::Wallpaper, state.as_deref(), |attempt| {
        openosaka_config::cli::gpu_check_args(&run.arguments, Mode::Wallpaper, attempt.backend, &attempt.gpu)
    })?;
    if let Some(warning) = &check.warning {
        openosaka_runtime::warning!("graphics", "{warning}");
    }
    Ok(check)
}

/// `--check-gpu`: starts the GPU as `settings` ask and ends the process with the answer.
pub(crate) fn check_gpu(settings: &Settings) -> ! {
    openosaka_desktop::windows_error::silence_crash_dialogs();
    if let Ok(event_loop) = EventLoop::new() {
        drop(event_loop.run_app(&mut Check { settings }));
    }
    answer_without_window()
}

struct Check<'a> {
    settings: &'a Settings,
}

/// A hidden wallpaper window over the first monitor, with its size.
fn hidden_window(event_loop: &ActiveEventLoop) -> Result<(Window, (u32, u32)), String> {
    let monitor = event_loop.available_monitors().next().ok_or("no monitor")?;
    let (position, size) = (monitor.position(), monitor.size());
    let layout = choose_layout(&ffi::probe(), ffi::windows_build())?;
    let rect = Rect::at(position.x, position.y, size.width, size.height);
    let (window, _) = open_window(event_loop, &layout, rect, false)?;
    Ok((window, size.into()))
}

impl ApplicationHandler for Check<'_> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        match hidden_window(event_loop) {
            Ok((window, size)) => {
                answer(Arc::new(window), event_loop.owned_display_handle(), size, GpuProfile::Wallpaper, self.settings)
            }
            Err(_) => answer_without_window(),
        }
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
}
