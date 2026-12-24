use super::{
    ActiveEventLoop, App, BatteryCap, ControlFlow, Instant, MAX_BLEND_TICKS, Options, Ordering, Pacer, Pacing, Power,
    Shared, follows, interval, report, snapshot,
};

pub(super) fn configure(options: &Options, shared: &Shared<'_>, interpolate: bool) -> (Option<BatteryCap>, Pacer) {
    let battery = follows(options.pacing, options.capture.is_some(), options.settings.frame.battery_fps).then(|| {
        let power = options.sysfs_root.clone().map_or_else(Power::system, Power::at);
        BatteryCap::new(power, options.max_fps, options.settings.frame.battery_fps, Instant::now())
    });
    let pacer = Pacer::new(interval(battery.as_ref().map_or(options.max_fps, BatteryCap::cap).unwrap_or(0)));
    if options.pacing == Pacing::Modern {
        shared.set_present_interval(pacer.interval());
    }
    if interpolate {
        shared.set_publish_span(MAX_BLEND_TICKS as u32);
    }
    (battery, pacer)
}

/// Keeps the loop from sleeping past `due`.
pub(super) fn wake_by(event_loop: &ActiveEventLoop, due: Instant) {
    match event_loop.control_flow() {
        ControlFlow::Wait => event_loop.set_control_flow(ControlFlow::WaitUntil(due)),
        ControlFlow::WaitUntil(at) if due < at => event_loop.set_control_flow(ControlFlow::WaitUntil(due)),
        ControlFlow::WaitUntil(_) | ControlFlow::Poll => {}
    }
}

impl App<'_, '_> {
    /// Reads the power state when its time has come and applies the frame cap it asks for, to the redraw schedule and
    /// to the pass thread (whose cadence follows the cap).
    pub(super) fn follow_power(&mut self) {
        let Some(cap) = self.power.battery.as_mut().and_then(|battery| battery.poll(Instant::now())) else { return };
        self.pacing.pacer.set_interval(interval(cap.unwrap_or(0)));
        self.shared.set_present_interval(self.pacing.pacer.interval());
        match cap {
            Some(fps) => eprintln!("frame cap: {fps} fps"),
            None => eprintln!("frame cap: none"),
        }
    }

    /// Wakes the loop for the next power read, so a change of the power source is seen without another event.
    pub(super) fn wake_for_power(&self, event_loop: &ActiveEventLoop) {
        if let Some(due) = self.power.battery.as_ref().map(BatteryCap::due) {
            wake_by(event_loop, due);
        }
    }

    /// Handles splash and quit deadlines, schedules redraws, and drives the coupled original-pacing pass.
    /// Modern pacing runs passes on its own thread.
    pub(super) fn pace(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(until) = self.splash.active.as_ref().map(|splash| splash.until) {
            if Instant::now() < until {
                return event_loop.set_control_flow(ControlFlow::WaitUntil(until));
            }
            self.finish_startup(event_loop);
        }
        if let Some(at) = self.hud.as_ref().and_then(|hud| hud.quit_at) {
            if Instant::now() >= at {
                // Normal close path: the pass thread (or the coupled world) saves after the loop.
                return event_loop.exit();
            }
            return event_loop.set_control_flow(ControlFlow::WaitUntil(at));
        }
        match self.pacing.redraw_due {
            Some(due) if Instant::now() < due => event_loop.set_control_flow(ControlFlow::WaitUntil(due)),
            Some(_) => {
                self.pacing.redraw_due = None;
                event_loop.set_control_flow(ControlFlow::Wait);
                self.request_redraw();
            }
            // Nothing is due: block for events. Without this an expired deadline left by the startup window keeps
            // `WaitUntil` in the past and the loop spins (the modern loop below never sets a flow of its own).
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
        let visible = self.visible();
        let paused = self.paused;
        let Some(world) = self.world.as_deref_mut() else { return };
        // A zero-sized (minimized) window runs no coupled pass: nothing could be presented. A paused game runs none
        // either; the game has no clock of its own, so nothing is caught up on release.
        if self.awaiting_present || !visible || paused {
            // A capped redraw (`max_fps`) keeps the deadline set above.
            if self.pacing.redraw_due.is_none() {
                event_loop.set_control_flow(ControlFlow::Wait);
            }
            return;
        }
        // One update per presented frame: the frame rate (the display's refresh under a present mode that waits for it,
        // else `frame.max_fps`) is the game speed.
        if let Err(error) = world.pass(1, self.capture.is_some()) {
            return self.fail(event_loop, format!("engine pass: {error}"));
        }
        report(world, self.start, self.shared.presented.load(Ordering::Relaxed), &mut self.last_report);
        match snapshot(world) {
            Ok(frame) => self.shared.publish(frame),
            Err(error) => return self.fail(event_loop, error.to_string()),
        }
        self.awaiting_present = true;
        self.request_present();
        // `request_present` wakes the loop for the redraw; nothing else is due.
        event_loop.set_control_flow(self.pacing.redraw_due.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}
