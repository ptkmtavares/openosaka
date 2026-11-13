use std::{
    cell::Cell,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

use openosaka_render::{GpuContext, GpuProfile, PresentModeRequest, canvas_region, scene_layout};
#[cfg(feature = "modern-visuals")]
use openosaka_runtime::MAX_BLEND_TICKS;
#[cfg(feature = "modern-visuals")]
use openosaka_scene::scene::BlendPlan;
use winit::event_loop::ActiveEventLoop;

use openosaka_runtime::journal::{EntryKind, Journal, MARKS_DIR};

use crate::ppm::write_ppm;

use super::{hud::Persist, window::App};

/// How long a requested redraw may stay unanswered before presentation pauses. A Wayland compositor answers the
/// frame callbacks of a hidden window (another workspace, minimized) at most about once a second, or never, so
/// `RedrawRequested` stops (niri: 1 present/s measured).
/// A visible window is answered within a refresh (42 ms at 24 Hz), so a quarter second tells the two apart.
const REDRAW_UNANSWERED: Duration = Duration::from_millis(250);

/// Longest time between two frame-callback requests. Every present waiting for its own callback paces the window on
/// the compositor round trip (12% fewer presents/s measured at 360 Hz); a request every tenth of a second costs
/// about one refresh in that time and still shows within it, plus [`REDRAW_UNANSWERED`], that a window is hidden.
const FRAME_CALLBACK_EVERY: Duration = Duration::from_millis(100);

/// Whether presentation (the pass thread's frame building and the draws) is paused: the window reports itself
/// covered, or the redraw requested at `requested_at` has gone unanswered for [`REDRAW_UNANSWERED`]. It resumes as
/// soon as the window is uncovered or its redraw arrives; the simulation is never affected.
pub(super) fn presentation_paused(occluded: bool, requested_at: Option<Instant>, now: Instant) -> bool {
    occluded || requested_at.is_some_and(|at| now.saturating_duration_since(at) >= REDRAW_UNANSWERED)
}

impl App<'_, '_> {
    /// Whether the window has a drawable (nonzero, uncovered) surface.
    pub(super) fn visible(&self) -> bool {
        !self.occluded
            && self.window.as_ref().is_some_and(|window| {
                let size = window.inner_size();
                size.width != 0 && size.height != 0
            })
    }

    /// Requests a redraw and starts timing its answer (see [`presentation_paused`]).
    pub(super) fn request_redraw(&mut self) {
        if let Some(window) = &self.window {
            self.redraw_requested_at.get_or_insert_with(Instant::now);
            window.request_redraw();
        }
    }

    /// Tells the pass thread to build frames only while presentation is not paused.
    pub(super) fn sync_presentation(&mut self) {
        let paused = presentation_paused(self.occluded, self.redraw_requested_at, Instant::now());
        if paused != std::mem::replace(&mut self.presentation_paused, paused) {
            self.shared.set_present_due_us(if paused { u64::MAX } else { 0 });
        }
    }

    /// Requests a present of the newest frame, at most once per `min_interval` when capped.
    pub(super) fn request_present(&mut self) {
        if !self.visible() {
            return;
        }
        let Some(interval) = self.min_interval else { return self.request_redraw() };
        if self.redraw_due.is_some() {
            return;
        }
        let due = self.last_present.map_or_else(Instant::now, |last| last + interval);
        if due <= Instant::now() {
            self.request_redraw();
        } else {
            self.redraw_due = Some(due);
        }
    }

    /// Redraws now, ignoring the presentation cap (the panel answers input, not game updates).
    pub(super) fn redraw_now(&self) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    /// Redraws at `at` (or at the capped redraw already due, if earlier).
    #[cfg(feature = "modern-visuals")]
    fn redraw_at(&mut self, at: Instant) {
        if self.visible() {
            self.redraw_due = Some(self.redraw_due.map_or(at, |due| due.min(at)));
        }
    }

    /// Presents the newest published frame, or the frame drawn last when none is newer.
    pub(super) fn redraw(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        let Some(window) = self.window.clone() else { return Ok(()) };
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            return Ok(());
        }
        #[cfg(feature = "modern-visuals")]
        if let Some(mut frame) = self.shared.take() {
            // Blend from the unseen frame published just before this one, else from the frame shown before it.
            let (from, from_us, from_updates) = match (frame.previous.take(), self.frame.take()) {
                (Some(previous), _) => (Some(previous.scene), previous.real_us, previous.updates),
                (None, Some(old)) => (Some(old.scene), old.real_us, old.updates),
                (None, None) => (None, 0, 0),
            };
            self.span_us = frame.real_us.saturating_sub(from_us);
            let close = frame.updates > from_updates && frame.updates - from_updates <= MAX_BLEND_TICKS;
            // A state that cannot blend (a cut, another drawn structure) keeps the blend's clock: `from` stays on screen
            // until the move would have reached `frame`, so the new state never shows a tick early and then stalls.
            self.from = from.filter(|_| self.interpolate && close);
            self.plan = self.from.as_ref().filter(|_| !frame.cut).and_then(|from| BlendPlan::new(from, &frame.scene));
            self.frame = Some(frame);
        }
        #[cfg(not(feature = "modern-visuals"))]
        if let Some(frame) = self.shared.take() {
            self.frame = Some(frame);
        }
        let Some(frame) = self.frame.as_ref() else { return Ok(()) };
        if self.renderer.is_none() {
            let surface = (size.width, size.height);
            let notify = window.clone();
            let (context, mut presenter) = GpuContext::new(
                window,
                self.display.clone(),
                surface,
                self.viewport,
                self.fit,
                self.backend,
                GpuProfile::Interactive,
                self.sampling,
            )
            .map_err(|error| format!("initializing renderer: {error}"))?;
            // Frame-callback throttling is how a hidden window is noticed (see `presentation_paused`). The request
            // goes out with the commit itself, never before a draw that may commit nothing: winit then withholds
            // every redraw until a callback that no commit asked for. The coupled pacing keeps presenting at the
            // display rate (its frame rate is the game speed), and a capture needs every present.
            if self.world.is_none() && self.capture.is_none() {
                let requested_at = Cell::new(None::<Instant>);
                presenter.set_pre_present(move || {
                    if requested_at.get().is_none_or(|at| at.elapsed() >= FRAME_CALLBACK_EVERY) {
                        requested_at.set(Some(Instant::now()));
                        notify.pre_present_notify();
                    }
                });
            }
            let requested = if self.vsync { PresentModeRequest::Vsync } else { PresentModeRequest::NoVsync };
            let effective =
                presenter.set_present_mode(requested).map_err(|error| format!("setting present mode: {error}"))?;
            println!(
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
            if let Some(journal) = &self.journal {
                journal.record(
                    frame.updates,
                    EntryKind::Gpu {
                        backend: format!("{:?}", context.backend()),
                        adapter: context.device_name().to_owned(),
                    },
                );
            }
            self.renderer = Some((context, presenter));
        }
        // The panel is prepared from its current state for every present and drawn over the game frame;
        // an unchanged view reuses the previous scene.
        let layout = self.layout();
        let overlay_assets = self.hud.as_ref().map(|hud| hud.assets);
        let overlay = match self.hud.as_mut() {
            Some(hud) if hud.menu.shows() => match hud.menu.view(layout) {
                Some(view) => Some(hud.scene.prepare(&view).map_err(|error| format!("preparing the menu: {error}"))?),
                None => None,
            },
            _ => None,
        };
        let overlay = overlay.zip(overlay_assets).map(|(scene, assets)| (assets, scene));
        let Some((context, presenter)) = self.renderer.as_mut() else { return Ok(()) };
        // Interpolation: until the newest game state is fully reached, draw the state `t` of the way from what was
        // on screen when it arrived (or, when the two cannot blend, keep that state). `t` advances with real time over
        // the interval between the two updates.
        #[cfg(feature = "modern-visuals")]
        let reached_at = self.start + Duration::from_micros(frame.real_us.saturating_add(self.span_us));
        #[cfg(feature = "modern-visuals")]
        let scene = {
            let t = if self.from.is_none() || self.span_us == 0 {
                1.0
            } else {
                ((self.start.elapsed().as_micros() as u64).saturating_sub(frame.real_us) as f32 / self.span_us as f32)
                    .min(1.0)
            };
            if t >= 1.0 {
                self.from = None;
                self.plan = None;
            }
            match (self.from.as_ref(), self.plan.as_ref()) {
                (Some(from), Some(plan)) => {
                    plan.apply(from, &frame.scene, t, self.blended.get_or_insert_with(|| frame.scene.clone()));
                    self.blended.as_ref().unwrap_or(&frame.scene)
                }
                (Some(from), None) => from,
                (None, _) => &frame.scene,
            }
        };
        #[cfg(not(feature = "modern-visuals"))]
        let scene = &frame.scene;
        let mut drawn =
            context.draw(presenter, self.assets, scene, overlay).map_err(|error| format!("drawing frame: {error}"))?;
        if drawn.skipped_outdated {
            // The renderer reconfigured the surface and skipped this frame: draw it again.
            drawn = context
                .draw(presenter, self.assets, scene, overlay)
                .map_err(|error| format!("drawing frame: {error}"))?;
        }
        if drawn.submitted && !drawn.presented && !(drawn.skipped_occluded || drawn.skipped_timeout) {
            event_loop.exit();
            return Err("renderer submitted a frame that was not presented".into());
        }
        if !drawn.presented {
            return Ok(());
        }
        self.last_present = Some(Instant::now());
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
            println!(
                "captured {} after {} presents in {seconds:.3}s ({:.2} updates/s): {}",
                path.display(),
                presented,
                frame.updates as f64 / seconds,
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
        // The fresh start is displayed: the one-shot request is spent. Rejected (file untouched): fatal without a
        // save, so the request and the old progression stay together. Published (file already says off): the
        // run continues and warns. Unverified (Windows replace error, never retried): fatal without a save so
        // the old progression is kept; the file's state is unknown.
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
        // A move to the newest state is still in progress: keep presenting at the display rate (vsync / `max_fps`). A
        // held state changes only when the move would have ended: one redraw then.
        #[cfg(feature = "modern-visuals")]
        match (self.from.is_some(), self.plan.is_some()) {
            (true, true) => self.request_present(),
            (true, false) => self.redraw_at(reached_at),
            (false, _) => {}
        }
        Ok(())
    }
}

/// The in-game bug mark `index` made while the world was at update `updates`: saves the presented frame as
/// `marks/mark-<index>.png` in the session folder (builds with the `report` feature; a failed readback or write only
/// loses the screenshot), writes the journal entry and tells where it went.
fn record_mark(journal: &Journal, index: u32, updates: u64, size: (u32, u32), rgba: Result<Vec<u8>, String>) {
    let relative = format!("{MARKS_DIR}/mark-{index}.png");
    #[cfg(feature = "report")]
    let screenshot = match rgba.and_then(|rgba| crate::report::write_png(&journal.dir().join(&relative), size, &rgba)) {
        Ok(()) => Some(relative),
        Err(error) => {
            eprintln!("warning: no screenshot for the bug mark: {error}");
            None
        }
    };
    #[cfg(not(feature = "report"))]
    let screenshot = {
        let _ = (&relative, size, rgba);
        None::<String>
    };
    journal.record(updates, EntryKind::Mark { index, screenshot });
    eprintln!("bug mark {index} saved at update {updates}; package it with `openosaka report`");
}
