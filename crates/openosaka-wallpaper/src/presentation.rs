//! The wallpaper itself, independent of the window system: what pauses it, how often it draws, what its outputs show
//! and how the world, the tray and the settings file reach it.
//!
//! A window system (`crate::backend`) adds one [`Screen`] per output, writes what it observes into
//! [`Presentation::conditions`], feeds [`Presentation::mouse`] and, at the end of every turn of its event loop, calls
//! [`Presentation::turn`], which draws what is due and says how long to sleep. Everything that draws happens there:
//! handling an [`Event`] only records it, so a slow present never keeps a loop from its other events.
//!
//! Modules: `host` (the pass thread and the events from other threads), `screen` (one output and [`Native`], the
//! trait a window system implements for it), `pause` (what each condition does), `throttle` (the pause, the silence
//! and the frame cap that follow), `selection` (`wallpaper.output`), `settings` (a changed settings file), `stats`.
mod host;
pub(crate) mod pause;
mod screen;
pub(crate) mod selection;
mod settings;
mod stats;
pub(crate) mod throttle;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

pub(crate) use host::{Event, Sender, host};
pub(crate) use screen::{Native, Screen};

use openosaka_config::{ConditionAction, ControlSettings, VisualOptions, reload::Reload};
use openosaka_input::Mouse;
use openosaka_render::{GpuCheck, GpuPool, OutputSettings, PresentModeRequest, RenderOptions, SceneQuality};
use openosaka_runtime::{CameraPointer, Frame, Shared, power::Power};
use openosaka_scene::scene::SceneAssets;

use crate::backend::AudioWatch;
use crate::cli::Run;
use pause::{Conditions, PauseReason, Picture, Policy, Windows};
use screen::{Next, Renderer};
use stats::Stats;
use throttle::{PauseChange, Throttle, settled};

/// How a turn of the event loop ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Turn {
    /// The wallpaper is over; `switch` asks for the game window.
    Exit { switch: bool },
    /// Sleep until this time, or until an event if `None`.
    Sleep(Option<Instant>),
}

/// The state of a running wallpaper over the outputs of one window system.
pub(crate) struct Presentation<'a, 's, N: Native> {
    /// Declared before `pool`: every presenter drops before the context whose device it uses.
    screens: Vec<Screen<N>>,
    pool: GpuPool,
    shared: &'a Shared<'s>,
    /// Origin of the pass clock (`Shared::set_present_due_us` is relative to it).
    clock: Instant,
    /// Set while an output waits for a new frame: only then does the pass thread wake the event loop.
    awaiting: &'a AtomicBool,
    assets: &'s SceneAssets,
    /// The newest frame taken from the pass thread.
    frame: Option<Frame<'s>>,
    output: OutputSettings,
    visual: VisualOptions,
    throttle: Throttle,
    /// Read every [`openosaka_runtime::power::POLL`]; `None` for a window system that is told about power.
    power: Option<Power>,
    power_due: Instant,
    reload: Option<Reload>,
    tray: host::TrayIcon,
    mouse: Option<Mouse>,
    /// Reaches this loop from other threads.
    send: Sender,
    /// Tells whether another application plays sound, while `wallpaper.on_audio` acts on it.
    audio_watch: Option<AudioWatch>,
    stats: Stats,
    /// Told once that the GPU presented a frame.
    gpu_check: Option<GpuCheck>,
    /// The due time the pass thread was last given.
    due_sent: Option<u64>,
    exit: Option<bool>,
    failure: Option<String>,
}

/// The mouse of the wallpaper, when a control binding uses it: it writes the camera pointer the world reads.
pub(crate) fn mouse(run: &Run, pointer: Arc<CameraPointer>) -> Option<Mouse> {
    let controls = run.settings.wallpaper_controls();
    controls.pointer_bound().then(|| Mouse::new(pointer, run.settings.fit, controls))
}

/// The line that says the wallpaper's mouse is on and what the control bindings make of it.
pub(crate) fn mouse_banner(controls: &ControlSettings) -> String {
    let named =
        |binding: Option<openosaka_config::Binding>| binding.map_or_else(|| "off".to_owned(), |b| b.to_string());
    format!(
        "wallpaper mouse: on (camera drag {}, zoom {}, TV shop click {})",
        named(controls.camera),
        named(controls.zoom),
        named(controls.shop)
    )
}

/// What a frontend hands the presentation besides the world.
pub(crate) struct Observers {
    /// The mouse, unless the bindings or the window system leave the pointer alone.
    pub mouse: Option<Mouse>,
    /// Where the power state is read, for a window system that does not report it.
    pub power: Option<Power>,
    /// The backend and adapter a check of the driver chose; `None` takes them from the settings.
    pub gpu: Option<GpuCheck>,
}

impl<'a, 's, N: Native> Presentation<'a, 's, N> {
    fn new(run: &Run, link: host::Link<'a, 's>, observers: Observers, send: Sender) -> Self {
        let canvas = link.canvas;
        let mut mouse = observers.mouse;
        if let Some(mouse) = mouse.as_mut() {
            mouse.set_canvas(canvas, run.settings.visual.ui_viewport(canvas));
        }
        let graphics = &run.settings.graphics;
        let (backend, gpu) = observers
            .gpu
            .as_ref()
            .map_or((graphics.backend, &graphics.gpu), |check| (check.attempt.backend, &check.attempt.gpu));
        let mut presentation = Self {
            screens: Vec::new(),
            pool: GpuPool::new(),
            shared: link.shared,
            clock: link.clock,
            awaiting: link.awaiting,
            assets: link.assets,
            frame: None,
            output: OutputSettings {
                canvas,
                fit: run.settings.fit,
                backend,
                gpu: gpu.clone(),
                quality: SceneQuality::from_settings(&run.settings),
                present: PresentModeRequest::Fifo,
                render: RenderOptions::for_wallpaper(&run.settings),
            },
            visual: run.settings.visual,
            throttle: Throttle::new(&run.settings),
            power: observers.power,
            power_due: link.clock,
            reload: Reload::new(&run.settings, run.overrides.clone(), openosaka_config::Mode::Wallpaper),
            tray: host::TrayIcon::new(run, Arc::clone(&send)),
            mouse,
            send,
            audio_watch: None,
            stats: Stats::new(),
            gpu_check: observers.gpu,
            due_sent: None,
            exit: None,
            failure: None,
        };
        presentation.watch_audio();
        presentation
    }

    /// Starts or ends the watch for other applications' sound, as `wallpaper.on_audio` needs it.
    fn watch_audio(&mut self) {
        if self.throttle.policy().audio == ConditionAction::Keep {
            self.audio_watch = None;
            self.throttle.audio.report(false, Instant::now());
        } else if self.audio_watch.is_none() {
            let send = Arc::clone(&self.send);
            self.audio_watch = AudioWatch::start(move |playing| {
                send(Event::OtherAudio(playing));
            });
        }
    }

    /// Adds an output.
    pub(crate) fn add(&mut self, name: String, native: N) {
        self.screens.push(Screen::new(name, native, self.throttle.interval()));
    }

    /// The outputs, in the order they were added.
    pub(crate) fn screens(&mut self) -> &mut [Screen<N>] {
        &mut self.screens
    }

    /// Removes the output at `index`.
    #[cfg(target_os = "linux")]
    pub(crate) fn remove(&mut self, index: usize) {
        self.screens.remove(index);
        self.lose_mouse();
    }

    /// Removes every output and drops the GPU, for a new monitor layout.
    #[cfg(any(windows, target_os = "linux"))]
    pub(crate) fn clear(&mut self) {
        self.release_gpu();
        self.screens.clear();
        self.lose_mouse();
    }

    /// Drops every presenter and the GPU context, keeping the outputs and their pictures.
    pub(crate) fn release_gpu(&mut self) {
        for screen in &mut self.screens {
            screen.release();
        }
        self.pool.clear();
    }

    fn lose_mouse(&mut self) {
        if let Some(mouse) = self.mouse.as_mut() {
            mouse.lost();
        }
    }

    /// What the window system observes for the whole session. What windows do on an output is in its `Screen`.
    pub(crate) fn conditions(&mut self) -> &mut Conditions {
        &mut self.throttle.conditions
    }

    /// The actions of the settings, which say what a window system has to observe.
    pub(crate) fn policy(&self) -> Policy {
        self.throttle.policy()
    }

    /// The mouse, if the wallpaper has one.
    pub(crate) fn mouse(&mut self) -> Option<&mut Mouse> {
        self.mouse.as_mut()
    }

    /// Whether presentation is paused.
    #[cfg(windows)]
    pub(crate) fn is_paused(&self) -> bool {
        self.throttle.paused().is_some()
    }

    /// Ends the wallpaper with an error at the next turn.
    pub(crate) fn fail(&mut self, message: String) {
        self.failure.get_or_insert(message);
    }

    /// Adds the tray icon, once. Call it from the thread that runs the event loop.
    pub(crate) fn start_tray(&mut self) {
        self.tray.start(self.shared.speed_milli());
    }

    /// Takes in what another thread sent. Nothing is drawn here.
    pub(crate) fn handle(&mut self, event: Event) {
        match event {
            // The turn that follows takes the frame from the mailbox.
            Event::Frame => {}
            Event::Failed(error) => self.fail(error),
            Event::Stop { switch } => {
                self.exit.get_or_insert(switch);
            }
            Event::Speed(milli) => {
                self.shared.set_speed_milli(milli);
                self.tray.set_speed(milli);
            }
            Event::TrayPause(on) => self.throttle.tray_paused = on,
            Event::OtherAudio(playing) => self.throttle.audio.report(playing, Instant::now()),
            Event::SettingsChanged => self.reload_settings(),
            Event::SettingsApplied(applied) => self.apply_canvas(&applied),
        }
    }

    /// One turn of the event loop, after the window system observed what it observes: applies the conditions and the
    /// frame cap, draws what is due and tells the pass thread when the next frame is due.
    ///
    /// # Errors
    /// The world, a renderer or the window system failed.
    pub(crate) fn turn(&mut self, now: Instant) -> Result<Turn, String> {
        if let Some(error) = self.failure.take() {
            return Err(error);
        }
        if let Some(switch) = self.exit {
            return Ok(Turn::Exit { switch });
        }
        let power_due = self.poll_power(now);
        self.apply_conditions(now);
        self.apply_cap();
        // Set before the mailbox is read, so that a frame published while this turn draws wakes the loop again.
        self.awaiting.store(true, Ordering::Relaxed);
        if let Some(frame) = self.shared.take() {
            self.stats.updates(frame.updates);
            self.frame = Some(frame);
        }
        let (waiting, frame_due) = self.present(now)?;
        if self.stats.presents() > 0
            && let Some(check) = self.gpu_check.take()
        {
            check.started();
        }
        // The first frame of an output is what makes a pause possible, and a present or a probe may have asked the
        // window system for an answer whose deadline the loop has to wake for.
        let tick_due = self.apply_conditions(now);
        let waiting = waiting && self.throttle.paused().is_none();
        self.awaiting.store(waiting, Ordering::Relaxed);
        self.schedule_pass(now, waiting);
        self.shared.presented.store(self.stats.presents(), Ordering::Relaxed);
        if let Some(line) = self.stats.line(now) {
            println!("{line}");
        }
        let wake = [frame_due, tick_due, power_due, Some(self.stats.due())].into_iter().flatten().min();
        Ok(Turn::Sleep(wake))
    }

    /// Lets the outputs judge whether they are covered, then applies what every condition asks of each picture, of the
    /// pause of the whole wallpaper and of the sound. Returns when the answer can change by itself.
    fn apply_conditions(&mut self, now: Instant) -> Option<Instant> {
        let cover_due = self.screens.iter_mut().filter_map(|screen| screen.native.tick(now)).min();
        let audio_due = self.throttle.audio.update(now);
        let policy = self.throttle.policy();
        let session = self.throttle.session();
        let all = self.screens.iter().map(Screen::occupants).fold(Windows::default(), Windows::merge);
        let software = self.pool.has_software_adapter();
        let several = self.screens.len() > 1;
        let mut mute = session.mute;
        for screen in &mut self.screens {
            let effect = policy.output(session, screen.occupants(), all);
            mute = mute.or(effect.mute);
            let picture = settled(effect, screen.drawn(), screen.native.covered());
            screen.apply(picture, effect.reason, software, several);
        }
        if let Some(change) = self.throttle.update_mute(mute) {
            println!("{change}");
            self.shared.set_muted(mute.is_some());
        }
        self.apply_pause(software);
        [cover_due, audio_due].into_iter().flatten().min()
    }

    /// Serves every output. Returns whether one waits for a new frame, and when one waits for the clock.
    fn present(&mut self, now: Instant) -> Result<(bool, Option<Instant>), String> {
        let mut renderer =
            Renderer { pool: &mut self.pool, settings: &self.output, assets: self.assets, stats: &mut self.stats };
        let (mut waiting, mut due) = (false, None::<Instant>);
        let software = renderer.pool.has_software_adapter();
        let mut repainted_stopped = false;
        for screen in &mut self.screens {
            let stopped = !software && screen.picture().0 == Picture::Stop;
            let repainting = stopped && screen.repainting();
            match screen.serve(&mut renderer, self.frame.as_ref(), now)? {
                Next::Frame => waiting = true,
                Next::At(at) => due = Some(due.map_or(at, |due| due.min(at))),
                Next::Window => {}
            }
            // A stopped output gives its renderer back as soon as its new picture is up.
            if repainting && !screen.repainting() {
                screen.release();
                repainted_stopped = true;
            }
        }
        if repainted_stopped && self.screens.iter().all(|screen| screen.picture().0 == Picture::Stop) {
            self.pool.clear();
        }
        Ok((waiting, due))
    }

    /// Reads the power state when the policy or the frame cap depends on it; returns when to read it next.
    fn poll_power(&mut self, now: Instant) -> Option<Instant> {
        let power = self.power.as_ref().filter(|_| self.throttle.polls_power())?;
        if now >= self.power_due {
            self.throttle.poll_power(power);
            self.power_due = now + openosaka_runtime::power::POLL;
        }
        Some(self.power_due)
    }

    /// Whether a condition of the whole session freezes every output, so that no window can change the picture.
    #[cfg(windows)]
    pub(crate) fn frozen_for_all(&self) -> bool {
        self.throttle.session().picture != Picture::Run
    }

    /// Applies a change of the pause of the whole wallpaper, which holds while no output is drawn. Outputs that are
    /// all stopped also drop the GPU context (not a `software` adapter's).
    fn apply_pause(&mut self, software: bool) {
        let outputs = self.screens.iter().filter(|screen| screen.native.size() != (0, 0)).map(Screen::picture);
        let Some(change) = self.throttle.update_pause(outputs, software) else { return };
        println!("{change}");
        if let Some(watch) = self.audio_watch.as_ref() {
            // While something else keeps the picture frozen, other programs' sound is not urgent.
            watch.set_idle(matches!(change, PauseChange::Paused { reason, .. } if reason != PauseReason::OtherAudio));
        }
        match change {
            PauseChange::Paused { release_gpu, .. } => {
                if let Some(mouse) = self.mouse.as_mut() {
                    mouse.set_active(false);
                }
                if release_gpu {
                    self.release_gpu();
                }
            }
            PauseChange::Resumed => {
                if let Some(mouse) = self.mouse.as_mut() {
                    mouse.set_active(true);
                }
            }
        }
    }

    /// Applies the frame cap the power state asks for: `frame.max_fps` on mains, lowered to `frame.battery_fps` on
    /// battery or in the power-saving mode.
    fn apply_cap(&mut self) {
        let Some(change) = self.throttle.update_cap() else { return };
        for screen in &mut self.screens {
            screen.pacer.set_interval(change.interval);
        }
        self.shared.set_present_interval(change.interval);
        println!("{change}");
    }

    /// Tells the pass thread when to build the next frame, so that it builds one only for the pass that ends there.
    fn schedule_pass(&mut self, now: Instant, waiting: bool) {
        let paused =
            self.throttle.paused().is_some() || self.screens.iter().all(|screen| screen.native.size() == (0, 0));
        let next_slot = self
            .screens
            .iter()
            .filter(|screen| screen.picture().0 == Picture::Run)
            .filter_map(|screen| screen.pacer.due())
            .filter(|due| *due > now)
            .min();
        let due = match pass_due(paused, self.throttle.interval().is_some(), next_slot, waiting.then_some(now)) {
            PassDue::Keep => return,
            PassDue::Never => u64::MAX,
            PassDue::Every => 0,
            PassDue::At(at) => u64::try_from(at.saturating_duration_since(self.clock).as_micros()).unwrap_or(u64::MAX),
        };
        if self.due_sent != Some(due) {
            self.due_sent = Some(due);
            self.shared.set_present_due_us(due);
        }
    }
}

impl<N: Native> Drop for Presentation<'_, '_, N> {
    fn drop(&mut self) {
        // Every surface is released before any renderer resource.
        for screen in &mut self.screens {
            screen.release_surface();
        }
    }
}

/// When the pass thread should build a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PassDue {
    /// What it was last told still holds.
    Keep,
    /// Nothing is shown: build none.
    Never,
    /// Every pass is shown.
    Every,
    /// For the pass that reaches this time.
    At(Instant),
}

/// What to tell the pass thread: nothing is built while nothing is `shown`, every pass without a cap, and under a cap
/// the next slot of an output. With no slot ahead, an output that waits for a frame asks for one `now`: after a stall
/// the pass thread has stopped building frames for the old due time.
fn pass_due(paused: bool, capped: bool, next_slot: Option<Instant>, waiting_since: Option<Instant>) -> PassDue {
    if paused {
        PassDue::Never
    } else if !capped {
        PassDue::Every
    } else {
        next_slot.or(waiting_since).map_or(PassDue::Keep, PassDue::At)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_pass_thread_builds_nothing_while_hidden_every_pass_uncapped_and_the_next_slot_when_capped() {
        let now = Instant::now();
        let slot = now + Duration::from_millis(16);
        for (paused, capped, next_slot, waiting, due) in [
            (true, false, Some(slot), Some(now), PassDue::Never),
            (true, true, Some(slot), None, PassDue::Never),
            (false, false, Some(slot), Some(now), PassDue::Every),
            (false, true, Some(slot), Some(now), PassDue::At(slot)),
            (false, true, None, Some(now), PassDue::At(now)),
            (false, true, None, None, PassDue::Keep),
        ] {
            assert_eq!(pass_due(paused, capped, next_slot, waiting), due, "{paused} {capped} {next_slot:?}");
        }
    }
}
