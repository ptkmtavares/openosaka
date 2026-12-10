//! Captures native reference phases and their draw metadata for comparison with recorded fixtures.
//!
//! Source fixtures come from `$OPENOSAKA_RUNTIME`; the output directory contains frame records and readbacks.
mod output;
mod sample;
use output::{CaptureOutput, FrameRecord};

use std::{
    error::Error,
    io,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use openosaka_config::{Backend, Fit};
use openosaka_content::ContentStore;
use openosaka_render::{GpuContext, GpuProfile, Presenter, SceneQuality};
use openosaka_rules::Ruleset;
use openosaka_scene::Catalog;
use openosaka_scene::debug::{ReferenceInputs, SceneState, load_reference_clips, prepare_reference};
use openosaka_scene::scene::SceneAssets;
use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, OwnedDisplayHandle},
    window::{Window, WindowId},
};

const RERENDERS_PER_PHASE: u32 = 3;
/// Poll skipped frames because Winit lacks unocclusion events on Wayland and Windows.
const SKIPPED_FRAME_RETRY_DELAY: Duration = Duration::from_millis(100);
/// Give a temporarily occluded window time to recover without leaving a capture running indefinitely.
const SKIPPED_FRAME_RETRY_LIMIT: Duration = Duration::from_secs(10);

#[derive(Default)]
struct SkippedFrames {
    since: Option<Instant>,
}

impl SkippedFrames {
    fn retry(&mut self, now: Instant) -> bool {
        let since = *self.since.get_or_insert(now);
        now.duration_since(since) < SKIPPED_FRAME_RETRY_LIMIT
    }

    fn reset(&mut self) {
        self.since = None;
    }
}

pub(crate) use sample::Sample;

/// Replays a fixture sample in a native window. It works on the catalog of the built-in rules; a later phase resolves
/// it from the installed mods.
pub(crate) fn run(
    content_directory: &Path,
    sample: Sample,
    capture_directory: &Path,
    backend: Backend,
) -> Result<(), Box<dyn Error>> {
    let content = ContentStore::open(content_directory)
        .map_err(|error| format!("content at {}: {error}", content_directory.display()))?;
    let fixture_directory = sample.fixture_path()?;
    let catalog = Catalog::of(Ruleset::builtin());
    let assets = SceneAssets::resolve(&content, &catalog, catalog.selected_models())?;
    let inputs = ReferenceInputs::load(&fixture_directory)?;
    let source_observation_path = inputs.source_observation_path().to_owned();
    let source_capture_sha256 = inputs.source_capture_sha256().to_owned();
    let clips = load_reference_clips(&content)?;
    let mut state = SceneState::new(&catalog, &clips, &assets, &inputs)?;
    for phase in sample.prepare_before_loop() {
        prepare_reference(&mut state, &inputs, phase)?;
    }

    let (width, height) = sample.extent();
    let event_loop = EventLoop::new()?;
    let mut capture_directory_guard = CaptureDirectory::create(capture_directory)?;
    let display = event_loop.owned_display_handle();
    let mut app = NativeApp {
        renderer: None,
        window: None,
        assets: &assets,
        inputs: &inputs,
        source_observation_path,
        source_capture_sha256,
        state: &mut state,
        sample,
        backend,
        display: display.clone(),
        capture: CaptureOutput::new(capture_directory.to_owned()),
        phase_index: 0,
        repeat_index: 0,
        width,
        height,
        retry_deadline: None,
        skipped_frames: SkippedFrames::default(),
        frame_index: 0,
        native_display: None,
        actual_backend: None,
        device_name: None,
        failure: None,
        complete: false,
    };
    event_loop.run_app(&mut app)?;
    if let Some(error) = app.failure.take() {
        return Err(io::Error::other(error).into());
    }
    if !app.complete {
        return Err(io::Error::other(format!(
            "native window closed before sample {} finished phase {}: {} of {} presents completed ({} total)",
            app.sample.name(),
            app.phase(),
            app.repeat_index,
            RERENDERS_PER_PHASE,
            app.frame_index
        ))
        .into());
    }
    capture_directory_guard.complete = true;
    println!("Captured {} at {}x{} to {}", sample.name(), width, height, capture_directory.display());
    Ok(())
}

struct CaptureDirectory<'a> {
    path: &'a Path,
    complete: bool,
}

impl<'a> CaptureDirectory<'a> {
    fn create(path: &'a Path) -> io::Result<Self> {
        std::fs::create_dir(path).map_err(|error| {
            io::Error::new(error.kind(), format!("creating capture directory {}: {error}", path.display()))
        })?;
        Ok(Self { path, complete: false })
    }
}

impl Drop for CaptureDirectory<'_> {
    fn drop(&mut self) {
        if !self.complete {
            let _ = std::fs::remove_dir_all(self.path);
        }
    }
}

struct NativeApp<'source, 'app> {
    // The renderer is dropped before the application's Arc<Window>; its wgpu surface also owns an Arc.
    renderer: Option<(GpuContext, Presenter)>,
    window: Option<Arc<Window>>,
    assets: &'app SceneAssets,
    inputs: &'app ReferenceInputs,
    source_observation_path: String,
    source_capture_sha256: String,
    state: &'app mut SceneState<'source>,
    sample: Sample,
    backend: Backend,
    display: OwnedDisplayHandle,
    capture: CaptureOutput,
    phase_index: usize,
    repeat_index: u32,
    width: u32,
    height: u32,
    retry_deadline: Option<Instant>,
    skipped_frames: SkippedFrames,
    native_display: Option<&'static str>,
    actual_backend: Option<String>,
    device_name: Option<String>,
    frame_index: usize,
    failure: Option<String>,
    complete: bool,
}

impl NativeApp<'_, '_> {
    fn phase(&self) -> &'static str {
        self.sample.render_phases()[self.phase_index]
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, message: impl Into<String>) {
        if self.failure.is_none() {
            self.failure = Some(message.into());
        }
        event_loop.exit();
    }

    fn schedule_retry(&mut self, event_loop: &ActiveEventLoop) {
        let deadline = Instant::now() + SKIPPED_FRAME_RETRY_DELAY;
        self.retry_deadline = Some(deadline);
        event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
    }

    fn initialize_renderer(&mut self, window: Arc<Window>, width: u32, height: u32) -> Result<(), Box<dyn Error>> {
        let (context, presenter) = GpuContext::new(
            window,
            self.display.clone(),
            (width, height),
            (width, height),
            Fit::Letterbox,
            self.backend,
            GpuProfile::Interactive,
            // The fixture replay does not read the user's settings (see the sampling below): the default adapter.
            &openosaka_config::Gpu::Auto,
            // The fixture replay compares with the original's captures: always level 0.
            SceneQuality::LEVEL_ZERO,
        )?;
        self.actual_backend = Some(format!("{:?}", context.backend()));
        self.device_name = Some(context.device_name().to_owned());
        self.renderer = Some((context, presenter));
        Ok(())
    }

    fn validate_extent(&mut self, event_loop: &ActiveEventLoop, size: PhysicalSize<u32>) -> bool {
        if size.width == 0 || size.height == 0 {
            return true;
        }
        if size.width != self.width || size.height != self.height {
            self.fail(
                event_loop,
                format!(
                    "sample {} requires physical client extent {}x{}, but native window is {}x{}",
                    self.sample.name(),
                    self.width,
                    self.height,
                    size.width,
                    size.height
                ),
            );
            return false;
        }
        true
    }

    fn start_window(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let size = PhysicalSize::new(self.width, self.height);
        let window = match create_fixed_window(event_loop, "OpenOsaka source reference", size) {
            Ok(window) => window,
            Err(error) => {
                self.fail(event_loop, error);
                return;
            }
        };
        let window = Arc::new(window);
        self.native_display = match native_display_name(&window) {
            Ok(name) => Some(name),
            Err(error) => {
                self.fail(event_loop, format!("querying native display handle: {error}"));
                return;
            }
        };
        let actual_size = window.inner_size();
        if !self.validate_extent(event_loop, actual_size) {
            return;
        }
        self.window = Some(Arc::clone(&window));
        if actual_size.width == 0 || actual_size.height == 0 {
            return;
        }
        if let Err(error) = self.initialize_renderer(window, actual_size.width, actual_size.height) {
            self.fail(event_loop, format!("initializing {} renderer: {error}", self.sample.name()));
            return;
        }
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }
    fn request_measured_extent(&self) {
        if let Some(window) = &self.window {
            let size = PhysicalSize::new(self.width, self.height);
            window.set_min_inner_size(Some(size));
            window.set_max_inner_size(Some(size));
            let _ = window.request_inner_size(size);
        }
    }

    fn resized(&mut self, event_loop: &ActiveEventLoop, size: PhysicalSize<u32>) {
        if !self.validate_extent(event_loop, size) {
            return;
        }
        self.retry_deadline = None;
        if size.width == 0 || size.height == 0 {
            self.skipped_frames.reset();
        }
        if let Some((_, presenter)) = &mut self.renderer {
            if let Err(error) = presenter.resize(size.width, size.height) {
                self.fail(event_loop, format!("resizing native renderer to {}x{}: {error}", size.width, size.height));
                return;
            }
        } else if size.width != 0
            && size.height != 0
            && let Some(window) = self.window.as_ref().map(Arc::clone)
            && let Err(error) = self.initialize_renderer(window, size.width, size.height)
        {
            self.fail(event_loop, format!("initializing renderer after restore: {error}"));
            return;
        }
        if size.width != 0
            && size.height != 0
            && let Some(window) = &self.window
        {
            window.request_redraw();
        }
    }

    fn redraw(&mut self, event_loop: &ActiveEventLoop) {
        let Some(window) = self.window.as_ref().map(Arc::clone) else { return };
        let size = window.inner_size();
        if !self.validate_extent(event_loop, size) {
            return;
        }
        if size.width == 0 || size.height == 0 {
            return;
        }
        let phase = self.phase();
        // An outdated surface is reconfigured by the renderer and the frame skipped: draw once more.
        let mut retried = false;
        let draw_result = loop {
            let result = match self.state.prepared_scene() {
                Ok(scene) => match self.renderer.as_mut() {
                    Some((context, presenter)) => {
                        context.draw(presenter, self.assets, scene, None).map_err(|error| error.to_string())
                    }
                    None => Err("renderer unavailable".to_owned()),
                },
                Err(error) => Err(format!("loading prepared {phase} scene: {error}")),
            };
            match result {
                Ok(frame) if frame.skipped_outdated && !retried => retried = true,
                other => break other,
            }
        };
        let frame = match draw_result {
            Ok(frame) => frame,
            Err(error) => {
                self.fail(event_loop, format!("drawing {phase} phase: {error}"));
                return;
            }
        };
        if frame.skipped_outdated {
            self.fail(event_loop, format!("surface still outdated after redrawing {phase}"));
            return;
        }
        if frame.skipped_zero_extent {
            self.fail(
                event_loop,
                format!("renderer skipped {phase} at nonzero physical window extent {}x{}", size.width, size.height),
            );
            return;
        }
        if frame.skipped_occluded || frame.skipped_timeout {
            if self.skipped_frames.retry(Instant::now()) {
                self.schedule_retry(event_loop);
            } else {
                self.fail(event_loop, format!("timed out waiting for an unoccluded frame in {phase} phase"));
            }
            return;
        }
        if !frame.submitted || !frame.presented {
            self.fail(
                event_loop,
                format!(
                    "renderer did not submit and present {} phase (submitted={}, presented={}, skipped_zero_extent={})",
                    self.phase(),
                    frame.submitted,
                    frame.presented,
                    frame.skipped_zero_extent
                ),
            );
            return;
        }
        self.skipped_frames.reset();
        if frame.width != size.width || frame.height != size.height {
            self.fail(
                event_loop,
                format!(
                    "presented frame extent {}x{} differs from physical native client extent {}x{}",
                    frame.width, frame.height, size.width, size.height
                ),
            );
            return;
        }
        self.retry_deadline = None;

        let frame_number = self.repeat_index + 1;
        let mut record = FrameRecord::new(
            self.frame_index,
            phase,
            frame_number,
            frame,
            size,
            self.native_display.unwrap_or("unknown"),
            self.actual_backend.as_deref().unwrap_or("unknown"),
            self.device_name.as_deref().unwrap_or("unknown"),
        );
        if frame_number == 1 || frame_number == RERENDERS_PER_PHASE {
            let rgba = match self.renderer.as_mut().map(|(context, presenter)| context.readback_rgba(presenter)) {
                Some(Ok(rgba)) => rgba,
                Some(Err(error)) => {
                    self.fail(event_loop, format!("reading back presented {phase} source target: {error}"));
                    return;
                }
                None => {
                    self.fail(event_loop, "renderer unavailable during readback");
                    return;
                }
            };
            let expected_bytes = match (self.width as usize)
                .checked_mul(self.height as usize)
                .and_then(|pixels| pixels.checked_mul(4))
            {
                Some(bytes) => bytes,
                None => {
                    self.fail(event_loop, "native readback extent overflows address space");
                    return;
                }
            };
            if rgba.len() != expected_bytes {
                self.fail(
                    event_loop,
                    format!(
                        "renderer readback has {} RGBA bytes; expected {expected_bytes} for {}x{}",
                        rgba.len(),
                        self.width,
                        self.height
                    ),
                );
                return;
            }
            let scene = match self.state.prepared_scene() {
                Ok(scene) => scene,
                Err(error) => {
                    self.fail(event_loop, format!("loading generated {phase} draw metadata: {error}"));
                    return;
                }
            };
            let capture_result = self.capture.write_phase(
                self.sample,
                &self.source_observation_path,
                &self.source_capture_sha256,
                phase,
                scene,
                &rgba,
                &mut record,
                self.native_display.unwrap_or("unknown"),
                self.actual_backend.as_deref().unwrap_or("unknown"),
                self.device_name.as_deref().unwrap_or("unknown"),
                backend_preference_name(&self.backend),
            );
            if let Err(error) = capture_result {
                self.fail(event_loop, format!("writing {phase} native capture: {error}"));
                return;
            }
        } else if let Err(error) = self.capture.record_frame(record) {
            self.fail(event_loop, format!("recording presented {phase} frame: {error}"));
            return;
        }
        self.frame_index += 1;

        if frame_number < RERENDERS_PER_PHASE {
            self.repeat_index += 1;
            window.request_redraw();
            return;
        }
        self.repeat_index = 0;
        let next_phase = self.phase_index + 1;
        if next_phase == self.sample.render_phases().len() {
            self.complete = true;
            event_loop.exit();
            return;
        }
        let phase = self.sample.render_phases()[next_phase];
        if let Err(error) = prepare_reference(self.state, self.inputs, phase) {
            self.fail(event_loop, format!("preparing explicit source phase {phase}: {error}"));
            return;
        }
        self.phase_index = next_phase;
        window.request_redraw();
    }
}

impl ApplicationHandler for NativeApp<'_, '_> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.start_window(event_loop);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(deadline) = self.retry_deadline else {
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        };
        if Instant::now() < deadline {
            event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
            return;
        }
        self.retry_deadline = None;
        event_loop.set_control_flow(ControlFlow::Wait);
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        self.retry_deadline = None;
        self.skipped_frames.reset();
        self.renderer.take();
        self.window.take();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, window_id: WindowId, event: WindowEvent) {
        if self.window.as_ref().is_some_and(|window| window.id() != window_id) {
            return;
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => self.resized(event_loop, size),
            WindowEvent::ScaleFactorChanged { mut inner_size_writer, .. } => {
                self.request_measured_extent();
                if let Err(error) = inner_size_writer.request_inner_size(PhysicalSize::new(self.width, self.height)) {
                    self.fail(event_loop, format!("requesting physical reference extent after scale change: {error}"));
                }
            }
            WindowEvent::RedrawRequested => self.redraw(event_loop),
            _ => {}
        }
    }
}

/// Creates a window whose physical client extent is `size`. Wayland assigns the actual output
/// only during window creation and a tiled surface ignores later size requests, so a still
/// unmapped window with another extent is replaced once using its own scale, never a guessed
/// monitor.
fn create_fixed_window(event_loop: &ActiveEventLoop, title: &str, size: PhysicalSize<u32>) -> Result<Window, String> {
    let attributes = Window::default_attributes()
        .with_title(title)
        .with_inner_size(size)
        .with_min_inner_size(size)
        .with_max_inner_size(size);
    let window = event_loop.create_window(attributes).map_err(|error| format!("creating native window: {error}"))?;
    if window.inner_size() == size {
        return Ok(window);
    }
    let logical_size = size.to_logical::<f64>(window.scale_factor());
    drop(window);
    let attributes = Window::default_attributes()
        .with_title(title)
        .with_inner_size(logical_size)
        .with_min_inner_size(logical_size)
        .with_max_inner_size(logical_size);
    event_loop.create_window(attributes).map_err(|error| format!("creating measured HiDPI native window: {error}"))
}

fn native_display_name(window: &Window) -> Result<&'static str, Box<dyn Error>> {
    let display = window.display_handle()?;
    Ok(match display.as_raw() {
        RawDisplayHandle::Wayland(_) => "wayland",
        RawDisplayHandle::Windows(_) => "win32",
        RawDisplayHandle::Xlib(_) | RawDisplayHandle::Xcb(_) => "x11",
        RawDisplayHandle::AppKit(_) => "appkit",
        _ => "other",
    })
}

fn backend_preference_name(backend: &Backend) -> &'static str {
    match backend {
        Backend::Auto => "auto",
        Backend::Vulkan => "vulkan",
        Backend::Dx12 => "dx12",
        Backend::OpenGl => "opengl",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_capture_can_be_retried_without_overwriting_completed_captures() {
        let scratch = openosaka_testkit::Scratch::new("reference-retry");
        let path = scratch.join("capture");
        {
            let _capture = CaptureDirectory::create(&path).unwrap();
            std::fs::write(path.join("partial"), b"partial").unwrap();
        }
        assert!(!path.exists());
        {
            let mut capture = CaptureDirectory::create(&path).unwrap();
            std::fs::write(path.join("complete"), b"complete").unwrap();
            capture.complete = true;
        }
        assert!(CaptureDirectory::create(&path).is_err());
        assert_eq!(std::fs::read(path.join("complete")).unwrap(), b"complete");
    }

    #[test]
    fn invalid_inputs_do_not_create_a_capture_directory() {
        let scratch = openosaka_testkit::Scratch::new("reference-invalid");
        let path = scratch.join("capture");
        assert!(run(&scratch.join("missing"), Sample::QueueV34, &path, Backend::Auto).is_err());
        assert!(!path.exists());
    }

    #[test]
    fn skipped_frames_time_out_but_presented_frames_reset_the_deadline() {
        let start = Instant::now();
        let mut skipped = SkippedFrames::default();
        assert!(skipped.retry(start));
        assert!(!skipped.retry(start + SKIPPED_FRAME_RETRY_LIMIT));
        skipped.reset();
        assert!(skipped.retry(start + SKIPPED_FRAME_RETRY_LIMIT));
        assert!(!skipped.retry(start + 2 * SKIPPED_FRAME_RETRY_LIMIT));
    }

    #[test]
    fn interrupted_retries_get_a_fresh_deadline_after_restoration() {
        let start = Instant::now();
        let mut skipped = SkippedFrames::default();
        assert!(skipped.retry(start));
        // A zero-sized or suspended window interrupts retries until it is restored.
        skipped.reset();
        let restored = start + 2 * SKIPPED_FRAME_RETRY_LIMIT;
        assert!(skipped.retry(restored));
        assert!(!skipped.retry(restored + SKIPPED_FRAME_RETRY_LIMIT));
    }
}
