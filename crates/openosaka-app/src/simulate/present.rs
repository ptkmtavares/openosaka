use std::{
    cell::Cell,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use openosaka_config::RENDER_SCALE_UNIT;
use openosaka_render::{
    GpuContext, GpuProfile, PresentModeRequest, PresentedFrame, Presenter, RenderError, UiPaint, canvas_region,
    scene_extent, scene_layout,
};
use openosaka_runtime::MAX_BLEND_TICKS;
use winit::{
    event_loop::ActiveEventLoop,
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

use openosaka_runtime::journal::{EntryKind, Journal, MARKS_DIR};

use crate::ppm::write_ppm;

use super::{
    hud::{Persist, cut},
    window::App,
};

/// How long a requested redraw may stay unanswered before presentation pauses. A hidden Wayland surface receives
/// frame callbacks at most about once a second, or never; a visible one is answered within a refresh.
const REDRAW_UNANSWERED: Duration = Duration::from_millis(250);

/// Longest time between frame-callback requests. Periodic probes detect hidden surfaces without pacing every present
/// on a compositor round trip. The redraw after a probe waits for the compositor's answer, up to one refresh, so each
/// probe is one late frame; a hidden surface is noticed [`REDRAW_UNANSWERED`] after its probe. Source: measured on the
/// window under `mailbox` with a 357 fps cap: probes every 100 ms gave a p99 frame time of 4.9 ms
/// with room shadows off and 7.8 ms with them on, and every second gave 2.9 ms with both.
const FRAME_CALLBACK_EVERY: Duration = Duration::from_millis(1000);

/// When a present asks the compositor for a frame callback, which the next redraw then waits for.
#[derive(Default)]
struct CallbackRequests {
    asked_at: Cell<Option<Instant>>,
}

impl CallbackRequests {
    /// Whether the present at `now` asks for one: every [`FRAME_CALLBACK_EVERY`], and always while the window is
    /// `hidden`. A redraw that waits for no callback comes at once and would pass for one of a visible window: a
    /// compositor may answer a hidden window every 995 ms, just before the next request would be due.
    fn due(&self, hidden: bool, now: Instant) -> bool {
        let asks =
            hidden || self.asked_at.get().is_none_or(|at| now.saturating_duration_since(at) >= FRAME_CALLBACK_EVERY);
        if asks {
            self.asked_at.set(Some(now));
        }
        asks
    }
}

/// Longest time between two queries of the minimized state on X11. The X server sends no event when the window
/// manager iconifies a window, so presentation notices it by asking, at most this often.
const MINIMIZED_POLL_EVERY: Duration = Duration::from_millis(100);

/// Visibility from a native occlusion event, a polled minimized state or the compositor's redraw latency.
#[derive(Default)]
pub(super) struct Visibility {
    pub(super) occluded: bool,
    minimized: bool,
    minimized_polled: Option<Instant>,
    requested_at: Option<Instant>,
    paused: bool,
    /// `paused` for the renderer's present hook, which cannot borrow this.
    hidden: Arc<AtomicBool>,
}

impl Visibility {
    fn requested(&mut self, now: Instant) {
        self.requested_at.get_or_insert(now);
    }

    fn check(&mut self, now: Instant) {
        self.paused |= self.requested_at.is_some_and(|at| now.saturating_duration_since(at) >= REDRAW_UNANSWERED);
    }

    fn received(&mut self, now: Instant) {
        if let Some(at) = self.requested_at.take() {
            // A hidden surface can still get a callback. Only a timely answer proves it is being redrawn normally.
            self.paused = self.occluded || self.minimized || now.saturating_duration_since(at) >= REDRAW_UNANSWERED;
        }
    }

    fn set_occluded(&mut self, occluded: bool) {
        if self.occluded != occluded {
            self.occluded = occluded;
            self.paused = occluded || self.minimized;
            self.requested_at = None;
        }
    }

    /// Whether the minimized state is due: always while minimized (the restore must be noticed at once), else
    /// once per [`MINIMIZED_POLL_EVERY`].
    fn minimized_poll_due(&mut self, now: Instant) -> bool {
        let due = self.minimized
            || self.minimized_polled.is_none_or(|at| now.saturating_duration_since(at) >= MINIMIZED_POLL_EVERY);
        if due {
            self.minimized_polled = Some(now);
        }
        due
    }

    fn set_minimized(&mut self, minimized: bool) {
        if self.minimized != minimized {
            self.minimized = minimized;
            self.paused = minimized || self.occluded;
            self.requested_at = None;
        }
    }
}

impl App<'_, '_> {
    /// Whether the window has a drawable (nonzero, uncovered) surface.
    pub(super) fn visible(&self) -> bool {
        !self.pacing.visibility.occluded
            && !self.pacing.visibility.minimized
            && self.window.as_ref().is_some_and(|window| {
                let size = window.inner_size();
                size.width != 0 && size.height != 0
            })
    }

    /// Requests a redraw and starts timing its answer (see [`Visibility`]).
    pub(super) fn request_redraw(&mut self) {
        if let Some(window) = &self.window {
            self.pacing.visibility.requested(Instant::now());
            window.request_redraw();
        }
    }

    /// Checks for a compositor that has stopped answering redraws promptly, and for a minimized X11 window.
    pub(super) fn sync_presentation(&mut self) {
        self.poll_minimized();
        self.update_visibility(|visibility| visibility.check(Instant::now()));
    }

    pub(super) fn redraw_received(&mut self) {
        self.poll_minimized();
        self.update_visibility(|visibility| visibility.received(Instant::now()));
    }

    /// Asks an X11 window whether the window manager minimized it: X11 reports no event for it. Other window systems
    /// deliver `Occluded` or throttle frame callbacks, which `Visibility` already follows.
    fn poll_minimized(&mut self) {
        if !self.pacing.visibility.minimized_poll_due(Instant::now()) {
            return;
        }
        let minimized = self.window.as_deref().filter(|window| is_x11(window)).and_then(Window::is_minimized);
        if let Some(minimized) = minimized {
            self.update_visibility(|visibility| visibility.set_minimized(minimized));
        }
    }

    pub(super) fn set_occluded(&mut self, occluded: bool) {
        self.update_visibility(|visibility| visibility.set_occluded(occluded));
    }

    /// The pass thread uses this signal both to skip frame preparation and to mute hidden audio when configured. A
    /// coupled world has no pass thread to read it, so it is told here.
    fn update_visibility(&mut self, update: impl FnOnce(&mut Visibility)) {
        let visibility = &mut self.pacing.visibility;
        let paused = visibility.paused;
        update(visibility);
        let hidden = visibility.paused;
        if hidden != paused {
            visibility.hidden.store(hidden, Ordering::Relaxed);
            self.shared.set_present_due_us(if hidden { u64::MAX } else { 0 });
            if let Some(world) = self.world.as_deref() {
                world.set_hidden(hidden);
            }
        }
    }

    /// Requests a present of the newest frame, on the nominal grid of the frame cap when capped.
    pub(super) fn request_present(&mut self) {
        if !self.visible() {
            return;
        }
        if self.pacing.pacer.interval().is_none() {
            return self.request_redraw();
        }
        if self.pacing.redraw_due.is_some() {
            return;
        }
        match self.pacing.pacer.wait_until(Instant::now()) {
            None => self.request_redraw(),
            Some(due) => self.pacing.redraw_due = Some(due),
        }
    }

    /// Redraws now, ignoring the presentation cap (the panel answers input, not game updates).
    pub(super) fn redraw_now(&self) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    /// Redraws at `at` (or at the capped redraw already due, if earlier).
    fn redraw_at(&mut self, at: Instant) {
        if self.visible() {
            self.pacing.redraw_due = Some(self.pacing.redraw_due.map_or(at, |due| due.min(at)));
        }
    }

    /// Brings the presenter and the window shape to the window's size now: once for however many size changes arrived since
    /// the last redraw ([`App::resize_pending`]).
    fn follow_resize(&mut self, width: u32, height: u32) -> Result<(), String> {
        if let Some((_, presenter)) = &mut self.renderer {
            presenter.resize(width, height).map_err(|error| format!("resizing renderer: {error}"))?;
            if let Some(warning) = presenter.take_scale_warning() {
                openosaka_runtime::warning!("window", "{warning}");
            }
        }
        if self.clip_mask.is_some()
            && let Err(error) = self.reshape()
        {
            self.report(&format!("window shape: {error}"));
        }
        Ok(())
    }

    /// Presents the newest published frame, or the frame drawn last when none is newer.
    pub(super) fn redraw(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        let Some(window) = self.window.clone() else { return Ok(()) };
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            return Ok(());
        }
        if std::mem::take(&mut self.resize_pending) {
            self.follow_resize(size.width, size.height)?;
        }
        let mut fresh_scene = false;
        if let Some(mut frame) = self.shared.take() {
            fresh_scene = true;
            // Blend from the unseen frame published just before this one, else from the frame shown before it.
            let (from, from_us, from_updates, from_canvas) =
                match (frame.previous.take(), self.presentation.frame.take()) {
                    (Some(previous), _) => (Some(previous.scene), previous.real_us, previous.updates, previous.canvas),
                    (None, Some(old)) => (Some(old.scene), old.real_us, old.updates, old.canvas),
                    (None, None) => (None, 0, 0, frame.canvas),
                };
            self.presentation.span_us = frame.real_us.saturating_sub(from_us);
            let close = frame.updates > from_updates && frame.updates - from_updates <= MAX_BLEND_TICKS;
            // A state that cannot blend (a cut, another drawn structure) keeps the blend's clock: `from` stays on screen
            // until the move would have reached `frame`, so the new state never shows a tick early and then stalls.
            // Another canvas is another projection: that state is never shown again.
            self.presentation.from =
                from.filter(|_| self.presentation.interpolate && close && from_canvas == frame.canvas);
            self.presentation.blendable = match self.presentation.from.as_ref() {
                Some(from) if !frame.cut => self.presentation.plan.fit(from, &frame.scene),
                _ => false,
            };
            self.presentation.frame = Some(frame);
        }
        let Some(frame) = self.presentation.frame.as_ref() else { return Ok(()) };
        if self.renderer.is_none() {
            let surface = (size.width, size.height);
            let notify = window.clone();
            let (context, mut presenter) = GpuContext::new(
                window,
                self.display.clone(),
                surface,
                self.viewport,
                self.fit,
                self.gpu.backend,
                GpuProfile::Interactive,
                &self.gpu.gpu,
                self.quality,
            )
            .map_err(|error| format!("initializing renderer: {error}"))?;
            for warning in context.warnings() {
                openosaka_runtime::warning!("window", "{warning}");
            }
            presenter.set_render_options(self.render).map_err(|error| format!("sizing the scene target: {error}"))?;
            if let Some(warning) = presenter.take_scale_warning() {
                openosaka_runtime::warning!("window", "{warning}");
            }
            // Frame-callback throttling is how a hidden window is noticed (see `Visibility`). The request
            // goes out with the commit itself, never before a draw that may commit nothing: winit then withholds
            // every redraw until a callback that no commit asked for. The coupled pacing keeps presenting at the
            // display rate (its frame rate is the game speed), and a capture needs every present.
            if self.world.is_none() && self.capture.is_none() {
                let callbacks = CallbackRequests::default();
                let hidden = Arc::clone(&self.pacing.visibility.hidden);
                presenter.set_pre_present(move || {
                    if callbacks.due(hidden.load(Ordering::Relaxed), Instant::now()) {
                        notify.pre_present_notify();
                    }
                });
            }
            let requested = PresentModeRequest::from(self.present_mode);
            let effective =
                presenter.set_present_mode(requested).map_err(|error| format!("setting present mode: {error}"))?;
            eprintln!(
                "renderer {:?} on {}: present requested {requested:?} effective {effective:?}, surface {}x{}, fit {:?}, scene {:?}, canvas region {:?}, canvas {}x{}",
                context.backend(),
                context.device_name(),
                surface.0,
                surface.1,
                self.fit,
                scene_layout(self.viewport, surface, self.fit),
                canvas_region(self.viewport, surface, self.fit),
                self.viewport.0,
                self.viewport.1
            );
            let scale_milli = presenter.render_scale_milli();
            if scale_milli != RENDER_SCALE_UNIT
                && let Some((rect, _)) = scene_layout(self.viewport, surface, self.fit)
            {
                let (width, height) = scene_extent((rect.2, rect.3), scale_milli);
                eprintln!(
                    "render scale {:.3}: scene target {width}x{height}, the 2D interface at the full size",
                    f64::from(scale_milli) / f64::from(RENDER_SCALE_UNIT)
                );
            }
            if let Some(journal) = &self.journal {
                journal.record(
                    frame.updates,
                    EntryKind::Gpu {
                        backend: format!("{:?}", context.backend()),
                        adapter: context.device_name().to_owned(),
                    },
                );
            }
            // A see-through window is cut by the renderer that now exists.
            if self.shaped
                && let (Some(window), Some(mask)) = (self.window.as_ref(), self.clip_mask.as_ref())
                && let Err(error) = cut(window, mask, self.viewport, Some(&mut presenter))
            {
                openosaka_runtime::warning!("window", "window.clip: {error}; the window stays whole");
                window.set_transparent(false);
                window.set_decorations(true);
                self.shaped = false;
                self.clip_mask = None;
            }
            self.renderer = Some((context, presenter));
        }
        // The panel is prepared from its current state for every present and drawn over the game frame;
        // an unchanged view reuses the previous scene.
        let mut interface = match self.window.clone() {
            Some(window) if self.openosaka_menu_shown() => {
                let area = self.menu_area((size.width, size.height));
                self.menu.as_mut().map(|host| host.menu.frame(&window, area, Instant::now()))
            }
            _ => None,
        };
        let mut sliding = false;
        let overlay = if self.hud.as_ref().is_some_and(|hud| hud.menu.shows()) {
            let layout = self.layout();
            let pointer = self.pointer_canvas();
            let catalog = self.catalog;
            self.hud
                .as_mut()
                .and_then(|hud| {
                    let view = hud.menu.view(catalog, layout, pointer, Instant::now())?;
                    sliding = view.offset_x != 0.0;
                    Some(hud.scene.prepare(&view).map(|scene| (hud.assets, scene)))
                })
                .transpose()
                .map_err(|error| format!("preparing the menu: {error}"))?
        } else {
            None
        };
        // A paused world draws the same scene again until something moves it: the interface alone changes.
        let reuse_scene = !fresh_scene
            && self.presentation.from.is_none()
            && self.menu.as_ref().is_some_and(|host| host.pause_acknowledged());
        let Some((context, presenter)) = self.renderer.as_mut() else { return Ok(()) };
        // A frame is drawn for the canvas it was projected for, whatever order the canvas change reached the world
        // and this presenter in. When the presenter had refused the switch before, the pointer and menu layout follow
        // what is drawn.
        if presenter.canvas() != frame.canvas {
            presenter
                .set_canvas(frame.canvas)
                .map_err(|error| format!("canvas {}x{}: {error}", frame.canvas.0, frame.canvas.1))?;
            self.viewport = frame.canvas;
            self.ui_viewport = self.visual.ui_viewport(frame.canvas);
        }
        // Interpolation: until the newest game state is fully reached, draw the state `t` of the way from what was
        // on screen when it arrived (or, when the two cannot blend, keep that state). `t` advances with real time over
        // the interval between the two updates.
        let reached_at = self.start + Duration::from_micros(frame.real_us.saturating_add(self.presentation.span_us));
        let scene = {
            let t = if self.presentation.from.is_none() || self.presentation.span_us == 0 {
                1.0
            } else {
                ((self.start.elapsed().as_micros() as u64).saturating_sub(frame.real_us) as f32
                    / self.presentation.span_us as f32)
                    .min(1.0)
            };
            if t >= 1.0 {
                self.presentation.from = None;
                self.presentation.blendable = false;
            }
            match (self.presentation.from.as_ref(), self.presentation.blendable) {
                (Some(from), true) => {
                    self.presentation.plan.apply(
                        from,
                        &frame.scene,
                        t,
                        self.presentation.blended.get_or_insert_with(|| frame.scene.clone()),
                    );
                    self.presentation.blended.as_ref().unwrap_or(&frame.scene)
                }
                (Some(from), false) => from,
                (None, _) => &frame.scene,
            }
        };
        let assets = self.assets;
        let mut draw = |context: &mut GpuContext, presenter: &mut Presenter| {
            draw_frame(context, presenter, assets, scene, overlay, interface.as_mut(), reuse_scene)
        };
        let mut drawn = draw(context, presenter)?;
        if drawn.skipped_outdated {
            // The renderer reconfigured the surface and skipped this frame: draw it again.
            drawn = draw(context, presenter)?;
        }
        if !drawn.presented {
            self.menu_after_frame(event_loop, interface.as_ref().map(|frame| frame.repaint), false);
            return Ok(());
        }
        if let Some(check) = self.gpu_check.take() {
            check.started();
        }
        self.pacing.pacer.presented(Instant::now());
        let presented = self.shared.presented.fetch_add(1, Ordering::Relaxed) + 1;
        // A capture of the startup panel waits until its numbers are known so the image holds the real panel.
        let panel_pending = self.hud.as_ref().is_some_and(|hud| hud.menu.visible && !hud.menu.shows());
        if let Some((after, path)) = self.capture.as_ref().filter(|_| !panel_pending)
            && frame.updates >= *after
        {
            let rgba = context.readback_rgba(presenter).map_err(|error| format!("reading back frame: {error}"))?;
            write_ppm(path, drawn.width, drawn.height, &rgba)
                .map_err(|error| format!("writing {}: {error}", path.display()))?;
            let seconds = self.start.elapsed().as_secs_f64();
            let rate = if seconds > 0.0 { format!("{:.2}", frame.updates as f64 / seconds) } else { "-".into() };
            println!(
                "captured {} after {} presents in {seconds:.3}s ({rate} updates/s): {}",
                path.display(),
                presented,
                frame.state
            );
            event_loop.exit();
        }
        if std::mem::take(&mut self.pending_mark)
            && let Some(journal) = &self.journal
        {
            self.marks += 1;
            let rgba = context.readback_rgba(presenter).map_err(|error| error.to_string());
            record_mark(journal, self.marks, frame.updates, (drawn.width, drawn.height), rgba);
        }
        // The fresh save was published before startup. Consume the one-shot request only after it is displayed;
        // if clearing fails, stop without a shutdown save so a retry cannot overwrite the preserved backup.
        if std::mem::take(&mut self.clear_initialize) {
            match self.persist(&[("game.initialize", "off")]) {
                Ok(()) => {}
                Err(Persist::Published(error)) => {
                    self.report(&format!("Initialize request cleared, but the write was not fully durable: {error}"))
                }
                Err(Persist::Rejected(error)) => {
                    return Err(format!("clearing the applied Initialize request: {error}"));
                }
                Err(Persist::Unverified(error)) => {
                    return Err(format!("the Initialize request may or may not be cleared (not retried): {error}"));
                }
            }
        }
        self.menu_after_frame(event_loop, interface.as_ref().map(|frame| frame.repaint), true);
        // Ask for a fresh callback even if the pass thread is asleep. A delayed callback can present this probe,
        // but must not re-enable frame preparation or sound until the probe is answered promptly.
        if self.pacing.visibility.paused && self.visible() {
            self.request_redraw();
            return Ok(());
        }

        // A move to the newest state is still in progress: keep presenting at the display rate (a present mode that
        // waits for the display, or `frame.max_fps`). A held state changes only when the move would have ended.
        match (self.presentation.from.is_some(), self.presentation.blendable) {
            (true, true) => self.request_present(),
            _ if sliding => self.request_present(),
            (true, false) => self.redraw_at(reached_at),
            (false, _) => {}
        }
        Ok(())
    }
}

/// Draws the game frame, with the menu's interface over it when there is one.
fn draw_frame(
    context: &mut GpuContext,
    presenter: &mut Presenter,
    assets: &openosaka_scene::scene::SceneAssets,
    scene: &openosaka_scene::scene::PreparedScene<'_, '_>,
    overlay: Option<(&openosaka_scene::scene::SceneAssets, &openosaka_scene::scene::PreparedScene<'_, '_>)>,
    interface: Option<&mut openosaka_menu::Frame>,
    reuse_scene: bool,
) -> Result<PresentedFrame, String> {
    let drawn = match interface {
        Some(frame) => {
            let mut paint = UiPaint {
                primitives: &frame.primitives,
                textures: &mut frame.textures,
                pixels_per_point: frame.pixels_per_point,
                reuse_scene,
            };
            context.draw_with_ui(presenter, assets, scene, overlay, &mut paint)
        }
        None => context.draw(presenter, assets, scene, overlay),
    };
    for warning in context.take_effect_warnings() {
        openosaka_runtime::warning!("window", "{warning}");
    }
    drawn.map_err(|error: RenderError| format!("drawing frame: {error}"))
}

/// Whether `window` is an X11 window (Xlib or XCB handle).
fn is_x11(window: &Window) -> bool {
    window
        .window_handle()
        .is_ok_and(|handle| matches!(handle.as_raw(), RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_)))
}

/// The in-game bug mark `index` made while the world was at update `updates`: saves the presented frame as
/// `marks/mark-<index>.png` in the session folder (a failed readback or write only
/// loses the screenshot), writes the journal entry and tells where it went.
fn record_mark(journal: &Journal, index: u32, updates: u64, size: (u32, u32), rgba: Result<Vec<u8>, String>) {
    let relative = format!("{MARKS_DIR}/mark-{index}.png");
    let screenshot = match rgba.and_then(|rgba| crate::report::write_png(&journal.dir().join(&relative), size, &rgba)) {
        Ok(()) => Some(relative),
        Err(error) => {
            openosaka_runtime::warning!("window", "no screenshot for the bug mark: {error}");
            None
        }
    };
    journal.record(updates, EntryKind::Mark { index, screenshot });
    eprintln!("bug mark {index} saved at update {updates}; package it with `openosaka report`");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delayed_redraws_keep_the_window_hidden_until_a_timely_answer() {
        let mut visibility = Visibility::default();
        let at = Instant::now();
        let time = |ms| at + Duration::from_millis(ms);

        visibility.requested(time(0));
        visibility.check(time(42));
        assert!(!visibility.paused);
        visibility.check(time(250));
        assert!(visibility.paused, "an unanswered request hides the window");

        for ms in [1000, 2000, 3000] {
            visibility.received(time(ms));
            assert!(visibility.paused, "a throttled callback must not briefly unmute the window");
            visibility.requested(time(ms));
        }
        visibility.received(time(3042));
        assert!(!visibility.paused, "a timely callback restores the window");

        visibility.requested(time(4000));
        visibility.received(time(5000));
        assert!(visibility.paused, "a late callback also hides the window if no check ran");

        visibility.set_occluded(true);
        visibility.requested(time(5000));
        visibility.received(time(5042));
        assert!(visibility.paused, "a redraw cannot override native occlusion");
        visibility.set_occluded(false);
        assert!(!visibility.paused, "native uncovering does not need a probe");
    }

    /// A compositor that answers a hidden window about once a second does not make it look shown between two answers,
    /// which would turn its sound on for a moment each time.
    #[test]
    fn slow_answers_never_show_a_hidden_window() {
        for answer in [995, 1000, 1995].map(Duration::from_millis) {
            let mut visibility = Visibility::default();
            let callbacks = CallbackRequests::default();
            let mut now = Instant::now();
            assert!(callbacks.due(visibility.paused, now), "the first present asks");
            visibility.requested(now);
            visibility.check(now + REDRAW_UNANSWERED);
            for _ in 0..5 {
                now += answer;
                visibility.received(now);
                let waits = callbacks.due(visibility.paused, now);
                visibility.requested(now);
                if !waits {
                    visibility.received(now);
                }
                assert!(visibility.paused, "answered every {answer:?}");
            }
        }
    }

    #[test]
    fn a_minimized_window_pauses_until_it_is_restored() {
        let mut visibility = Visibility::default();
        let at = Instant::now();
        let time = |ms| at + Duration::from_millis(ms);

        assert!(visibility.minimized_poll_due(time(0)), "the first poll is always due");
        assert!(!visibility.minimized_poll_due(time(50)), "a visible window is asked at most every poll period");
        assert!(visibility.minimized_poll_due(time(100)));

        visibility.set_minimized(true);
        assert!(visibility.paused);
        assert!(visibility.minimized_poll_due(time(101)), "a minimized window is asked on every wake");
        assert!(visibility.minimized_poll_due(time(102)));

        visibility.requested(time(102));
        visibility.received(time(110));
        assert!(visibility.paused, "a timely redraw cannot override the minimized state");
        visibility.set_occluded(true);
        visibility.set_occluded(false);
        assert!(visibility.paused, "uncovering a minimized window keeps it paused");

        visibility.set_minimized(false);
        assert!(!visibility.paused, "restoring the window resumes presentation");
    }
}
