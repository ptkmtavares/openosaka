use std::{
    error::Error,
    path::PathBuf,
    sync::{Arc, atomic::Ordering},
    thread,
    time::{Duration, Instant},
};

use openosaka_config::{Backend, Fit, Fullscreen, Pacing, Settings};
use openosaka_render::{GpuContext, Presenter, RenderOptions, TextureSampling};
use openosaka_runtime::MAX_BLEND_TICKS;
use openosaka_runtime::background::{Background, Level};
use openosaka_runtime::power::Power;
use openosaka_runtime::{
    Autonomous, CameraPointer, ClipMask, FinishOnUnwind, Frame, PASS_THREAD, Shared, Wake, WorldInput, end_passes,
    modern_passes, report, snapshot,
};
use openosaka_scene::animation::BlendPlan;
use openosaka_scene::overlay::menu::MenuScene;
use openosaka_scene::scene::PreparedScene;
use openosaka_scene::scene::SceneAssets;
use winit::{
    application::ApplicationHandler,
    dpi::{PhysicalPosition, PhysicalSize, Size},
    event::{DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, OwnedDisplayHandle},
    keyboard::{KeyCode, PhysicalKey},
    window::{Fullscreen as WinitFullscreen, Window, WindowId},
};

use openosaka_runtime::pacer::{Pacer, interval};

use crate::cursor::{Cursors, Region, Shape};
use crate::menu::{Controls, Menu};

use super::{Options, ui_click};
use super::{
    battery::{BatteryCap, follows},
    hud::Hud,
    splash::{StartupSplash, load_splash},
};

/// Window loop. Original pacing runs its pass here; modern pacing runs passes on their own thread.
pub(super) fn windowed<'s>(input: WorldInput<'s>, options: &Options, began: Instant) -> Result<(), Box<dyn Error>> {
    let event_loop = EventLoop::<Wake>::with_user_event().build()?;
    let proxy = event_loop.create_proxy();
    let settings = &options.settings;
    // `startup_hud_ms`: the original startup window (bitmap 146 of the executable); the game starts when it closes.
    // Its deadline counts from `began` (before loading), like the original's splash thread (`00458a40(0x1388)`).
    let splash = (settings.startup_hud_ms > 0).then(|| load_splash(input.content)).flatten();
    let startup = splash.is_some();
    let shared = Shared::new(startup);
    shared.set_speed_milli(options.settings.speed_milli);
    // The cap in force: `display.max_fps`, lowered while the computer runs on battery (`display.battery_fps`).
    let battery = follows(options.pacing, options.capture.is_some(), settings.battery_fps).then(|| {
        let power = options.sysfs_root.clone().map_or_else(Power::system, Power::at);
        BatteryCap::new(power, options.max_fps, settings.battery_fps, Instant::now())
    });
    let pacer = Pacer::new(interval(battery.as_ref().map_or(options.max_fps, BatteryCap::cap).unwrap_or(0)));
    if options.pacing == Pacing::Modern {
        // A frame cap slower than the update rate lets the pass thread wake once per frame while nothing is heard.
        shared.set_present_interval(pacer.interval());
    }
    if options.settings.interpolation && options.pacing == Pacing::Modern && options.capture.is_none() {
        // The pass thread publishes a real state at least this often, so every blend spans few updates.
        shared.set_publish_span(MAX_BLEND_TICKS as u32);
    }
    let start = Instant::now();
    let capture_after = options.capture.as_ref().map(|(after, _)| *after);
    // Presentation only borrows these; the input itself (with the profile store) moves once to whichever
    // thread owns the world.
    let (assets, pointer, viewport, content) = (input.assets, input.pointer, input.viewport, input.content);
    let journal = input.journal.clone();
    let (cfg_fix, cfg_topmost) = (input.fix, input.topmost);
    let controls_config = input.window_config as u8;
    let controls = Controls {
        resolution: input.window_config as u8,
        shape: if options.settings.window_clip {
            0
        } else if options.fullscreen == Fullscreen::Borderless {
            2
        } else {
            1
        },
        fix: false,
        topmost: false,
        camera: input.camera_auto,
        hirahira: input.start.hirahira,
        sound: input.sound,
    };
    let menu_assets = input.menu;
    let (mut coupled, pass_input) = match options.pacing {
        Pacing::Original => (Some(input.build()?), None),
        Pacing::Modern => (None, Some(input)),
    };
    let mut hud = None;
    if let Some(menu_assets) = menu_assets {
        let menu = Menu::new(controls, false);
        hud = Some(Hud {
            scene: MenuScene::new(menu_assets)?,
            assets: menu_assets,
            menu,
            pause_request: None,
            pending: None,
            quit_at: None,
            swallow_release: false,
        });
    }
    thread::scope(|scope| -> Result<(), Box<dyn Error>> {
        let _unwind = FinishOnUnwind(&shared);
        let shared = &shared;
        let pass = pass_input
            .map(|input| {
                let notify = move |wake| proxy.send_event(wake).is_ok();
                thread::Builder::new().name(PASS_THREAD.into()).spawn_scoped(scope, move || {
                    modern_passes(input, shared, &notify, start, capture_after, Background::os(Level::Foreground))
                })
            })
            .transpose()?;
        let mut app = App {
            renderer: None,
            window: None,
            display: event_loop.owned_display_handle(),
            assets,
            backend: options.backend,
            world: coupled.as_mut(),
            awaiting_present: false,
            paused: startup,
            shared,
            frame: None,
            interpolate: options.settings.interpolation
                && options.pacing == Pacing::Modern
                && options.capture.is_none(),
            from: None,
            span_us: 0,
            plan: BlendPlan::for_assets(assets),
            blendable: false,
            blended: None,
            start,
            failure: None,
            capture: options.capture.clone(),
            pointer,
            viewport,
            ui_viewport: options.visual.ui_viewport(viewport),
            visual: options.visual,
            initial_size: PhysicalSize::from(options.size.unwrap_or(viewport)),
            fullscreen: options.fullscreen,
            fit: options.fit,
            sampling: TextureSampling {
                mipmaps: options.settings.mipmaps,
                compression: options.settings.texture_compression,
            },
            render: RenderOptions { scale_milli: options.settings.render_scale_milli, share_scene: false },
            vsync: options.vsync,
            pacer,
            battery,
            redraw_due: None,
            redraw_requested_at: None,
            occluded: false,
            presentation_paused: false,
            last_report: 0,
            hud,
            splash: splash
                .map(|image| StartupSplash::new(image, began + Duration::from_millis(settings.startup_hud_ms.into()))),
            startup_pause: startup,
            cursors: None,
            cursor_shown: None,
            rotating: false,
            settings: settings.clone(),
            overrides: options.overrides.clone(),
            protected: super::settings_protected(&options.content, &options.settings),
            content,
            clear_initialize: settings.initialize,
            shift: false,
            config: controls_config,
            clip: options.settings.window_clip,
            clip_mask: None,
            shaped: false,
            fixed: None,
            startup_fix: settings.fix_position.unwrap_or(cfg_fix),
            startup_topmost: settings.topmost.unwrap_or(cfg_topmost),
            journal,
            pending_mark: false,
            marks: 0,
        };
        let result = event_loop.run_app(&mut app);
        let frontend: Result<(), Box<dyn Error>> =
            result.map_err(Into::into).and_then(|()| app.failure.take().map_or(Ok(()), |error| Err(error.into())));
        match pass {
            // Stops the pass thread, which saves on a normal end; its result (shutdown save included) is
            // returned after the join even when the wake messages failed.
            Some(pass) => end_passes(shared, pass, frontend),
            None => frontend,
        }
    })?;
    // Coupled (original) pacing: the world lives here, so a normal close finalizes here; an error returned
    // above is fatal and skips the save.
    if let Some(world) = coupled.as_mut() {
        world.journal_end("quit", None);
        world.finish()?;
    }
    Ok(())
}

pub(super) struct App<'w, 's> {
    // The renderer is dropped before the window; its wgpu surface also owns an Arc.
    pub(super) renderer: Option<(GpuContext, Presenter)>,
    pub(super) window: Option<Arc<Window>>,
    pub(super) display: OwnedDisplayHandle,
    pub(super) assets: &'s SceneAssets,
    pub(super) backend: Backend,
    pub(super) fit: Fit,
    /// `mipmaps` setting, fixed at startup.
    pub(super) sampling: TextureSampling,
    /// `display.render_scale`, fixed at startup (the window shares no scene).
    pub(super) render: RenderOptions,
    /// [`Pacing::Original`]: the coupled pass runs on the event loop.
    pub(super) world: Option<&'w mut Autonomous<'s>>,
    /// [`Pacing::Original`]: a pass waits for the previous pass's frame.
    pub(super) awaiting_present: bool,
    /// [`Pacing::Original`]: the menu holds the game; no pass runs.
    pub(super) paused: bool,
    /// [`Pacing::Modern`]: the pass thread's mailbox.
    pub(super) shared: &'w Shared<'s>,
    /// The frame drawn last; redrawn until a newer frame is published.
    pub(super) frame: Option<Frame<'s>>,
    /// Modern window pacing with `interpolation=on` and no capture: draw in-between states of two game updates.
    pub(super) interpolate: bool,
    /// The real state just before `frame` (at most [`MAX_BLEND_TICKS`] updates earlier): where the move to `frame`
    /// starts, held on screen instead when the two cannot blend. `None` when there is nothing close enough to start
    /// from (a jump, or a wider gap would deform).
    pub(super) from: Option<PreparedScene<'s, 's>>,
    /// Microseconds between the publication of `from` and of `frame`: the length of the move.
    pub(super) span_us: u64,
    /// The `t`-independent blend work for `from` -> `frame`, refilled for every new frame in the same storage; meaningful
    /// only while `blendable`.
    pub(super) plan: BlendPlan,
    /// Whether `from` and `frame` can blend (`plan` was fitted to them); `false` with a `from` that is held.
    pub(super) blendable: bool,
    /// Reused storage for the blended scene drawn at each present.
    pub(super) blended: Option<PreparedScene<'s, 's>>,
    pub(super) start: Instant,
    pub(super) failure: Option<String>,
    pub(super) capture: Option<(u64, PathBuf)>,
    /// Camera input shared with the pass thread.
    pub(super) pointer: &'s CameraPointer,
    pub(super) last_report: u64,
    /// Canvas size (`window_size`): the projection, overlays and click space, whatever the window size.
    pub(super) viewport: (u32, u32),
    /// Logical 2D-interface viewport of `viewport` (`VisualOptions::ui_viewport`): the panel layout and the
    /// shop click space. Equals `viewport` for `ui_scale=original`.
    pub(super) ui_viewport: (u32, u32),
    pub(super) visual: openosaka_config::VisualOptions,
    pub(super) initial_size: PhysicalSize<u32>,
    pub(super) fullscreen: Fullscreen,
    pub(super) vsync: bool,
    /// The frame cap's schedule (`display.max_fps`, lowered while power is saved); modern pacing only.
    pub(super) pacer: Pacer,
    /// `display.battery_fps`: reads the power state and lowers the cap while power is saved; `None` when the run
    /// does not follow it (the setting is 0, original pacing, a capture).
    pub(super) battery: Option<BatteryCap>,
    /// A capped redraw request waiting for its deadline.
    pub(super) redraw_due: Option<Instant>,
    /// When the redraw now outstanding was requested; cleared when it arrives. A compositor that throttles a
    /// hidden window's frame callbacks leaves it outstanding: see [`present::presentation_paused`].
    pub(super) redraw_requested_at: Option<Instant>,
    /// The window reported itself fully covered (`WindowEvent::Occluded`: X11, Windows, macOS).
    pub(super) occluded: bool,
    /// The pass thread was told to stop building frames (`Shared::set_present_due_us`).
    pub(super) presentation_paused: bool,
    pub(super) hud: Option<Hud<'s>>,
    /// The startup window while it is up or pending; the game window and the first pass wait for it.
    pub(super) splash: Option<StartupSplash>,
    /// The game is held for the startup window and released when it closes.
    pub(super) startup_pause: bool,
    /// The original cursors, the shape set last, and a camera drag in progress (it keeps the rotate arrow).
    pub(super) cursors: Option<Cursors>,
    pub(super) cursor_shown: Option<Shape>,
    pub(super) rotating: bool,
    /// The settings document the menu edits and the overrides that stay on top of it.
    pub(super) settings: Settings,
    pub(super) overrides: openosaka_config::Overrides,
    /// The content directory and the mods directory: the settings file may not live in or alias either.
    pub(super) protected: Vec<PathBuf>,
    /// The imported content (cursors, clip masks).
    pub(super) content: &'s openosaka_content::ContentStore,
    /// A pending Initialize was applied at startup; the key is cleared once the first frame presented.
    pub(super) clear_initialize: bool,
    pub(super) shift: bool,
    /// Current `WindowConfig` and `Window&Clip` state; the loaded mask of the clipped canvas; whether this run
    /// installed an X11 shape.
    pub(super) config: u8,
    pub(super) clip: bool,
    pub(super) clip_mask: Option<ClipMask>,
    pub(super) shaped: bool,
    /// Window position pinned by Fix, and the Fix/Topmost values the settings (or their shipped defaults) request at startup
    /// (window owner state: independent of the optional menu).
    pub(super) fixed: Option<PhysicalPosition<i32>>,
    pub(super) startup_fix: bool,
    pub(super) startup_topmost: bool,
    /// The session journal; `None` records nothing, and then the bug-mark key does nothing.
    pub(super) journal: Option<Arc<openosaka_runtime::journal::Journal>>,
    /// The bug-mark key was pressed: the next present saves a screenshot and a journal entry.
    pub(super) pending_mark: bool,
    /// Bug marks made in this session.
    pub(super) marks: u32,
}

impl App<'_, '_> {
    pub(super) fn fail(&mut self, event_loop: &ActiveEventLoop, message: String) {
        self.failure.get_or_insert(message);
        event_loop.exit();
    }

    /// Reads the power state when its time has come and applies the frame cap it asks for, to the redraw schedule and
    /// to the pass thread (whose cadence follows the cap).
    fn follow_power(&mut self) {
        let Some(cap) = self.battery.as_mut().and_then(|battery| battery.poll(Instant::now())) else { return };
        self.pacer.set_interval(interval(cap.unwrap_or(0)));
        self.shared.set_present_interval(self.pacer.interval());
        match cap {
            Some(fps) => println!("frame cap: {fps} fps"),
            None => println!("frame cap: none"),
        }
    }

    /// Wakes the loop for the next power read, so a change of the power source is seen without another event.
    fn wake_for_power(&self, event_loop: &ActiveEventLoop) {
        let Some(due) = self.battery.as_ref().map(BatteryCap::due) else { return };
        match event_loop.control_flow() {
            ControlFlow::Wait => event_loop.set_control_flow(ControlFlow::WaitUntil(due)),
            ControlFlow::WaitUntil(at) if due < at => event_loop.set_control_flow(ControlFlow::WaitUntil(due)),
            ControlFlow::WaitUntil(_) | ControlFlow::Poll => {}
        }
    }

    /// Original pacing: one engine pass per presented frame on the event loop, then the frame is requested (capped
    /// by `max_fps`). Modern pacing passes run on their own thread; this loop only presents.
    fn pace(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(until) = self.splash.as_ref().and_then(|splash| splash.until) {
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
        match self.redraw_due {
            Some(due) if Instant::now() < due => event_loop.set_control_flow(ControlFlow::WaitUntil(due)),
            Some(_) => {
                self.redraw_due = None;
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
            if self.redraw_due.is_none() {
                event_loop.set_control_flow(ControlFlow::Wait);
            }
            return;
        }
        // One update per presented frame: the frame rate (vsync / `max_fps`) is the game speed.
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
        event_loop.set_control_flow(self.redraw_due.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

impl ApplicationHandler<Wake> for App<'_, '_> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() || self.splash.as_ref().is_some_and(|splash| splash.window.is_some()) {
            return;
        }
        // Loading already spent the whole startup time: the window would only flash.
        if self.splash.as_ref().is_some_and(|splash| splash.until.is_some_and(|until| Instant::now() < until)) {
            match self.open_splash(event_loop) {
                Ok(()) => return,
                Err(error) => {
                    eprintln!("openosaka: startup_hud: the startup image is not shown ({error}); starting without it")
                }
            }
        }
        self.finish_startup(event_loop);
    }

    /// Reads the power state when it is due, paces the presentation (`App::pace`), and wakes for the next read.
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.follow_power();
        self.pace(event_loop);
        self.wake_for_power(event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Wake) {
        match event {
            Wake::Pass => {
                self.request_present();
                self.sync_presentation();
            }
            Wake::PauseApplied { request, paused } => {
                if let Some(hud) = self.hud.as_mut() {
                    // An acknowledgement of a superseded request says nothing about the panel; only the newest
                    // pause (or the startup pause, which has no request of ours) carries the numbers.
                    if paused && hud.pause_request.is_none_or(|latest| latest == request) {
                        hud.menu.values = self.shared.menu_values();
                    }
                }
                self.redraw_now();
            }
            Wake::CommandApplied { id, error } => {
                // A resolution change re-lays out the frames: nothing of the old canvas may be blended in.
                self.from = None;
                if let Some(to) = self.shared.take_reprojection()
                    && let Some(frame) = self.frame.as_mut()
                {
                    frame.scene.reproject(&to);
                }
                let pending = self.hud.as_mut().and_then(|hud| hud.pending.take_if(|(pending, _)| *pending == id));
                match (pending, error) {
                    (Some((_, setting)), None) => self.commit(setting),
                    (Some(_), Some(error)) => self.report(&error),
                    (None, Some(error)) => self.report(&error),
                    (None, None) => {}
                }
                if let Some(hud) = self.hud.as_mut()
                    && hud.menu.visible
                {
                    hud.menu.values = self.shared.menu_values().or(hud.menu.values);
                }
                self.redraw_now();
            }
            Wake::Failed(error) => self.fail(event_loop, error),
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        self.renderer.take();
        self.window.take();
    }

    /// Raw relative mouse motion while the window has focus: the `P` deltas that the source reads.
    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _device_id: DeviceId, event: DeviceEvent) {
        if self.menu_visible() {
            return;
        }
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event {
            self.pointer.motion(dx, dy);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, window_id: WindowId, event: WindowEvent) {
        if let Some(splash) =
            self.splash.as_mut().filter(|splash| splash.window.as_ref().is_some_and(|window| window.id() == window_id))
        {
            let result = match (event, splash.renderer.as_mut()) {
                (WindowEvent::CloseRequested, _) => return event_loop.exit(),
                (WindowEvent::Resized(size), Some(renderer)) => renderer.resize(size.width, size.height),
                (WindowEvent::RedrawRequested, Some(renderer)) => renderer.draw(),
                _ => Ok(()),
            };
            if let Err(error) = result {
                // The image is cosmetic: report and let the game start.
                eprintln!("openosaka: startup_hud: {error}; starting without it");
                splash.until = Some(Instant::now());
            }
            return;
        }
        if self.window.as_ref().is_some_and(|window| window.id() != window_id) {
            return;
        }
        let menu_visible = self.menu_visible();
        match event {
            // Native close works from every panel and dialog state: the normal exit path saves.
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer.position(position.x, position.y);
                self.refresh_cursor();
                if menu_visible {
                    let canvas = self.canvas_position((position.x, position.y));
                    let layout = self.layout();
                    if self.hud.as_mut().is_some_and(|hud| hud.menu.hover(layout, canvas)) {
                        self.redraw_now();
                    }
                }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                let pressed = state == ElementState::Pressed;
                if menu_visible {
                    // The panel owns the click and its release; neither reaches the camera or the shop.
                    if let Some(hud) = self.hud.as_mut() {
                        hud.swallow_release = pressed;
                    }
                    if pressed && self.hud.as_ref().is_some_and(|hud| hud.quit_at.is_none()) {
                        let position = self.pointer_canvas();
                        let layout = self.layout();
                        let outcome = self.hud.as_mut().map(|hud| hud.menu.press(layout, position)).unwrap_or_default();
                        self.handle(outcome);
                    }
                } else if !pressed && self.hud.as_mut().is_some_and(|hud| std::mem::take(&mut hud.swallow_release)) {
                    // The release of the press that closed the panel.
                } else {
                    let region = self.region();
                    if pressed && region == Region::Window {
                        // Class 1 (`00427ae0`): the press drags the window, never the camera; Fix pins it.
                        if let (None, Some(window)) = (self.fixed, &self.window) {
                            let _ = window.drag_window();
                        }
                    } else {
                        self.rotating = pressed && region == Region::Camera;
                        let surface = self.window.as_ref().map_or((0, 0), |window| window.inner_size().into());
                        self.pointer.button(pressed, |position| {
                            ui_click(self.ui_viewport, self.viewport, surface, self.fit, position)
                        });
                    }
                    self.refresh_cursor();
                }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Right, .. }
                if !menu_visible && self.hud.is_some() =>
            {
                self.open_menu()
            }
            WindowEvent::MouseWheel { delta: MouseScrollDelta::LineDelta(_, lines), .. } if !menu_visible => {
                self.pointer.wheel(lines.round() as i32);
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let pressed = event.state == ElementState::Pressed;
                if let PhysicalKey::Code(code) = event.physical_key {
                    if matches!(code, KeyCode::ShiftLeft | KeyCode::ShiftRight) {
                        self.shift = pressed;
                        if !menu_visible {
                            self.pointer.shift(pressed);
                        }
                    } else if pressed {
                        self.key_pressed(code, event.repeat, menu_visible);
                    }
                }
            }
            WindowEvent::Focused(false) => {
                self.pointer.release();
                self.rotating = false;
            }
            WindowEvent::Moved(position) => {
                // Fix: the window goes back where it was pinned.
                if let (Some(window), Some(fixed)) = (&self.window, self.fixed)
                    && position != fixed
                {
                    window.set_outer_position(fixed);
                }
            }
            WindowEvent::Occluded(occluded) => {
                self.occluded = occluded;
                self.sync_presentation();
                if !occluded {
                    self.request_present();
                }
            }
            WindowEvent::Resized(size) => {
                if size.width == 0 || size.height == 0 {
                    self.redraw_due = None;
                    event_loop.set_control_flow(ControlFlow::Wait);
                } else {
                    if let Some((_, presenter)) = &mut self.renderer
                        && let Err(error) = presenter.resize(size.width, size.height)
                    {
                        return self.fail(event_loop, format!("resizing renderer: {error}"));
                    }
                    if self.clip_mask.is_some()
                        && let Err(error) = self.reshape()
                    {
                        self.report(&format!("window shape: {error}"));
                    }
                    if let Some(window) = &self.window {
                        window.request_redraw();
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                self.redraw_requested_at = None;
                self.sync_presentation();
                let result = self.redraw(event_loop);
                self.awaiting_present = false;
                if let Err(error) = result {
                    self.fail(event_loop, error);
                }
            }
            _ => {}
        }
    }
}

/// Creates the resizable simulation window with inner size `size` (physical pixels), or borderless
/// fullscreen on the current monitor. A windowed window that did not get `size` (scale factor
/// unknown before mapping, as in `create_fixed_window`) is replaced once using its own scale.
pub(super) fn create_window(
    event_loop: &ActiveEventLoop,
    title: &str,
    size: PhysicalSize<u32>,
    fullscreen: Fullscreen,
    clip: bool,
) -> Result<Window, String> {
    // `Window&Clip` is a plain `WS_POPUP` in the original (`00427430`, style 0x80000000): no caption or frame.
    let attributes = |size: Size| {
        Window::default_attributes()
            .with_title(title)
            .with_inner_size(size)
            .with_decorations(!clip)
            .with_fullscreen((fullscreen == Fullscreen::Borderless).then_some(WinitFullscreen::Borderless(None)))
    };
    let window =
        event_loop.create_window(attributes(size.into())).map_err(|error| format!("creating window: {error}"))?;
    if fullscreen == Fullscreen::Borderless || window.inner_size() == size {
        return Ok(window);
    }
    let logical_size = size.to_logical::<f64>(window.scale_factor());
    drop(window);
    event_loop
        .create_window(attributes(logical_size.into()))
        .map_err(|error| format!("creating measured HiDPI window: {error}"))
}
