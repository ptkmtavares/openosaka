//! The window's side of the graphics driver check (`openosaka_render::GpuCheck`): the command line that checks one choice,
//! and the hidden window the checking process starts the GPU on.

use std::sync::Arc;

use openosaka_config::{Mode, Settings, cli::SettingsArgs};
use openosaka_render::{GpuCheck, GpuCheckError, GpuProfile, answer, answer_without_window};
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop},
    window::WindowId,
};

use super::identity;

/// The size of the hidden window: the canvas of `display.resolution = "small"`.
const SIZE: PhysicalSize<u32> = PhysicalSize::new(640, 480);

/// The backend and adapter this window run starts with.
pub(crate) fn find(arguments: &SettingsArgs, settings: &Settings) -> Result<GpuCheck, GpuCheckError> {
    let state = openosaka_config::default_state_dir(openosaka_config::host_env, openosaka_config::IS_WINDOWS);
    let check = GpuCheck::run(settings, GpuProfile::Interactive, state.as_deref(), |attempt| {
        let checked = openosaka_config::cli::gpu_check_args(arguments, Mode::Window, attempt.backend, &attempt.gpu);
        std::iter::once("play".into()).chain(checked).collect()
    })?;
    if let Some(warning) = &check.warning {
        openosaka_runtime::warning!("graphics", "{warning}");
    }
    Ok(check)
}

/// `play --check-gpu`: starts the GPU as `settings` ask on a hidden window and ends the process with the answer.
pub(crate) fn run(settings: &Settings) -> ! {
    #[cfg(windows)]
    openosaka_desktop::windows_error::silence_crash_dialogs();
    if let Ok(event_loop) = EventLoop::new() {
        drop(event_loop.run_app(&mut Check { settings }));
    }
    answer_without_window()
}

struct Check<'a> {
    settings: &'a Settings,
}

impl ApplicationHandler for Check<'_> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        match event_loop.create_window(identity::attributes().with_visible(false).with_inner_size(SIZE)) {
            Ok(window) => answer(
                Arc::new(window),
                event_loop.owned_display_handle(),
                SIZE.into(),
                GpuProfile::Interactive,
                self.settings,
            ),
            Err(_) => answer_without_window(),
        }
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
}
