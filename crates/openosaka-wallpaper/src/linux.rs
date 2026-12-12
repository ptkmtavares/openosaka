//! Linux wallpaper frontends: Wayland wlr-layer-shell, and X11 desktop windows (`x11`) when no Wayland compositor is
//! reachable.
//!
//! The Wayland frontend: one background layer surface per selected `wl_output`, each with its own
//! `openosaka_render::Presenter`. Presenters share `openosaka_render::GpuContext`s through a `GpuPool` (one wgpu
//! instance, device and GPU copy of the scene resources): an output attaches to the first context whose adapter can
//! present to it, and only creates another when none can. The pass thread (`modern_passes`) steps the simulation at its
//! own rate and publishes into the 1-slot mailbox; this thread only presents. It presents on `wl_surface.frame`
//! callbacks, at most `frame.max_fps` times per second, and otherwise blocks in `poll(2)` on the Wayland socket plus a
//! wake socket.
mod cover;
mod handlers;
mod idle;
mod pointer;
mod surface;
mod sys;
mod wall;
mod x11;

use std::{
    error::Error,
    os::fd::AsRawFd,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use openosaka_config::{
    Pacing as GamePacing,
    reload::{Change, Group, Reload},
};
use openosaka_desktop::tray::{Action, Frontend, Tray};
use openosaka_desktop::watch::FileWatch;
use openosaka_render::{
    GpuPool, OutputSettings, PresentModeRequest, Presenter, RenderOptions, SceneQuality, canvas_region, scene_layout,
};
use openosaka_runtime::background::{Level, relax_event_loop};
use openosaka_runtime::{CameraPointer, FinishOnUnwind, Frame, Shared, Wake, WorldInput, end_passes, spawn_passes};
use openosaka_scene::scene::SceneAssets;
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    delegate_compositor, delegate_layer, delegate_output, delegate_registry,
    output::{OutputHandler, OutputState},
    reexports::{
        client::{
            Connection, Dispatch, EventQueue, QueueHandle, delegate_noop,
            globals::{GlobalList, registry_queue_init},
            protocol::{wl_output, wl_surface},
        },
        protocols::wp::{
            fractional_scale::v1::client::{
                wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
                wp_fractional_scale_v1::{self, WpFractionalScaleV1},
            },
            viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
        },
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::SeatState,
    shell::{
        WaylandSurface,
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure,
        },
    },
};

use crate::run::{Run, Stats, output_selected};
use crate::throttle::Throttle;
use openosaka_runtime::{pacer::Pacer, power::Power};
use surface::{Display, Surface};
use wayland_backend::client::WaylandError;

use wall::{Pacing, Wall};

/// How often the power state is read from sysfs. The wake the loop has anyway for its statistics line: a paused
/// wallpaper wakes no more often than it did before the power conditions, and unplugging pauses it (or lowers its
/// frame rate) within one period.
const POWER_POLL: Duration = Duration::from_secs(10);

pub(crate) fn run(run: &Run) -> Result<bool, Box<dyn Error>> {
    crate::run::check_mode(&run.settings)?;
    // The wallpaper is background work for its whole life; the threads it spawns from here inherit the slack.
    if let Err(error) = relax_event_loop() {
        openosaka_runtime::warning!("startup", "cannot relax the event loop's timers: {error}");
    }
    let requested_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty())
        || std::env::var("WAYLAND_SOCKET").is_ok();
    let connection = match Connection::connect_to_env() {
        Ok(connection) => connection,
        // No Wayland compositor: an X session has no layer shell, its wallpaper is a desktop-type window.
        Err(error) if std::env::var_os("DISPLAY").is_some_and(|value| !value.is_empty()) => {
            if requested_wayland {
                openosaka_runtime::warning!("startup", "no Wayland compositor ({error}); using the X server");
            }
            return x11::run(run);
        }
        Err(error) => {
            return Err(format!(
                "cannot connect to a Wayland compositor ({error}) or an X server (DISPLAY is not set)"
            )
            .into());
        }
    };
    let (globals, mut queue) =
        registry_queue_init::<Wall>(&connection).map_err(|error| format!("reading the Wayland registry: {error}"))?;
    let qh = queue.handle();
    let layer_shell = LayerShell::bind(&globals, &qh).map_err(|error| {
        format!("the compositor does not provide zwlr_layer_shell_v1 ({error}); wallpaper mode needs a layer-shell compositor and never falls back to a window")
    })?;
    let compositor =
        CompositorState::bind(&globals, &qh).map_err(|error| format!("wl_compositor is not available: {error}"))?;
    // Optional: without both, the integer output scale is used.
    let fractional = globals.bind::<WpFractionalScaleManagerV1, _, _>(&qh, 1..=1, ()).ok();
    let viewporter = globals.bind::<WpViewporter, _, _>(&qh, 1..=1, ()).ok();
    let display = Display::new(&connection)?;
    let wake = Arc::new(sys::Wake::new()?);
    wake.stop_on_signals()?;
    let pointer = Arc::new(CameraPointer::default());
    let controls = run.settings.wallpaper_controls();
    let pointing = controls
        .pointer_bound()
        .then(|| pointer::Pointing::bind(&globals, &qh, Arc::clone(&pointer), run.settings.fit, controls.clone()))
        .flatten();
    let mut wall = Wall {
        registry: RegistryState::new(&globals),
        outputs: OutputState::new(&globals, &qh),
        compositor,
        layer_shell,
        fractional,
        viewporter,
        display,
        outs: Vec::new(),
        pool: GpuPool::new(),
        filter: run.settings.wallpaper.output.clone().filter(|name| name != "all"),
        pacing: Pacing { pending_interval: None, pending_due: None },
        output: OutputSettings {
            canvas: (0, 0),
            fit: run.settings.fit,
            backend: run.settings.graphics.backend,
            gpu: run.settings.graphics.gpu.clone(),
            quality: SceneQuality::from_settings(&run.settings),
            present: PresentModeRequest::Fifo,
            render: RenderOptions::for_wallpaper(&run.settings),
        },
        visual: run.settings.visual,
        stats: Stats::new(),
        failure: None,
        throttle: Throttle::new(&run.settings),
        power: run.sysfs_root.clone().map_or_else(Power::system, Power::at),
        awaiting_frame: false,
        seat: SeatState::new(&globals, &qh),
        idle: None,
        pointing,
    };
    prepare_outputs(run, &globals, &qh, &mut queue, &mut wall)?;
    match &wall.pointing {
        Some(pointing) if pointing.has_pointer() => {
            println!("{}", crate::run::mouse_banner(&controls));
        }
        Some(_) => openosaka_runtime::warning!(
            "startup",
            "wallpaper mouse: no seat has a pointer yet; the mouse works once one appears"
        ),
        None => {}
    }
    let tray_wake = Arc::clone(&wake);
    let tray = Tray::start(run.tray_options(Frontend::Wallpaper), move |action| match action {
        Action::Quit => tray_wake.request_stop(sys::Exit::Quit),
        Action::Switch => tray_wake.request_stop(sys::Exit::Switch),
        Action::Speed(milli) => tray_wake.request_speed(milli),
        Action::Show => {}
    });
    run.with_world(&pointer, |input| run_world(run, &connection, &mut queue, &mut wall, &wake, tray.as_ref(), input))
}

/// Runs the pass thread alongside the Wayland presentation loop.
fn run_world(
    run: &Run,
    connection: &Connection,
    queue: &mut EventQueue<Wall>,
    wall: &mut Wall,
    wake: &Arc<sys::Wake>,
    tray: Option<&Tray>,
    input: WorldInput<'_>,
) -> Result<bool, Box<dyn Error>> {
    wall.output.canvas = input.viewport;
    if let Some(pointing) = wall.pointing.as_mut() {
        pointing.mouse.set_canvas(input.viewport, run.settings.visual.ui_viewport(input.viewport));
    }
    let shared = Shared::new(false);
    shared.set_present_interval(run.min_interval());
    shared.set_speed_milli(run.settings.game.speed_milli);
    let first_frame = AtomicBool::new(false);
    // The event loop skipped an output because its frame was unchanged: the next published frame wakes it.
    let awaiting = AtomicBool::new(false);
    let changed = Arc::new(AtomicBool::new(false));
    let mut reload = Reload::new(&run.settings, run.overrides.clone(), openosaka_config::Mode::Wallpaper);
    let watch_changed = Arc::clone(&changed);
    let watch_wake = Arc::clone(wake);
    let _watch = reload.as_ref().and_then(|reload| {
        FileWatch::start(reload.path(), move || {
            watch_changed.store(true, Ordering::Release);
            watch_wake.notify();
        })
    });
    let failure = Mutex::new(None::<String>);
    let applied = Mutex::new(Vec::<openosaka_runtime::Applied>::new());
    let notify = |message: Wake| match message {
        Wake::Pass => {
            // Presents are driven by frame callbacks; only the first frame (renderer creation waits for a
            // scene) and a frame an idle-skipped output waits for need a wake.
            if !first_frame.swap(true, Ordering::Relaxed) || awaiting.swap(false, Ordering::Relaxed) {
                wake.notify();
            }
            !shared.stop.load(Ordering::Relaxed)
        }
        Wake::PauseApplied { .. } | Wake::CommandApplied { .. } => true,
        Wake::SettingsApplied(settings) => {
            applied.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(settings);
            wake.notify();
            true
        }
        Wake::Failed(error) => {
            *failure.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(error);
            wake.notify();
            false
        }
    };
    let start = Instant::now();
    let assets = input.assets;
    thread::scope(|scope| {
        let _unwind = FinishOnUnwind(&shared);
        let pass = spawn_passes(scope, input, &shared, notify, start, None, Level::Background)?;
        let result = event_loop(
            connection,
            queue,
            wall,
            wake,
            &shared,
            Link {
                failure: &failure,
                applied: &applied,
                awaiting: &awaiting,
                start,
                changed: &changed,
                reload: &mut reload,
                tray,
            },
            assets,
        );
        // A handled SIGINT/SIGTERM returns `Ok` from the loop: the pass thread saves on that normal end
        // and its result, shutdown save included, comes back through the join. Errors skip the save.
        let switch_requested = result.as_ref().is_ok_and(|&switch| switch);
        end_passes(&shared, pass, result.map(|_| ()))?;
        Ok(switch_requested)
    })
}

/// Waits for output names, validates the selection and enables idle notifications.
fn prepare_outputs(
    run: &Run,
    globals: &GlobalList,
    qh: &QueueHandle<Wall>,
    queue: &mut EventQueue<Wall>,
    wall: &mut Wall,
) -> Result<(), Box<dyn Error>> {
    // Outputs and their names arrive within two roundtrips; a filter that matches none is an error.
    for _ in 0..2 {
        queue.roundtrip(wall).map_err(|error| format!("Wayland roundtrip: {error}"))?;
    }
    if wall.outs.is_empty() {
        let names: Vec<String> = wall.outputs.outputs().filter_map(|output| wall.outputs.info(&output)?.name).collect();
        return Err(format!(
            "no output matches wallpaper.output={:?}; available outputs: {}",
            wall.filter.as_deref().unwrap_or("all"),
            names.join(", ")
        )
        .into());
    }
    println!(
        "wallpaper: fractional scale {}, fps cap {}, output {}",
        if wall.fractional.is_some() && wall.viewporter.is_some() {
            "available"
        } else {
            "unavailable (integer scale)"
        },
        run.settings.frame.max_fps.unwrap_or(0),
        wall.filter.as_deref().unwrap_or("all"),
    );
    if run.settings.wallpaper.idle_pause_s > 0 {
        wall.idle = idle::Idle::bind(globals, qh, run.settings.wallpaper.idle_pause_s, wall);
    }
    Ok(())
}

/// What the pass thread's notify closure shares with the event loop.
struct Link<'a> {
    failure: &'a Mutex<Option<String>>,
    applied: &'a Mutex<Vec<openosaka_runtime::Applied>>,
    /// Set when an output was skipped for an unchanged frame: the next published frame wakes the loop.
    awaiting: &'a AtomicBool,
    /// Origin of the pass clock (`Shared::set_present_due_us` is relative to it).
    start: Instant,
    changed: &'a AtomicBool,
    reload: &'a mut Option<Reload>,
    tray: Option<&'a Tray>,
}

fn event_loop(
    connection: &Connection,
    queue: &mut EventQueue<Wall>,
    wall: &mut Wall,
    wake: &sys::Wake,
    shared: &Shared<'_>,
    link: Link<'_>,
    assets: &SceneAssets,
) -> Result<bool, Box<dyn Error>> {
    let Link { failure, applied, awaiting, start, changed, reload, tray } = link;
    let mut power_due = Instant::now();
    let qh = queue.handle();
    let mut frame: Option<Frame<'_>> = None;
    loop {
        queue.dispatch_pending(wall)?;
        for applied in std::mem::take(&mut *applied.lock().unwrap_or_else(std::sync::PoisonError::into_inner)) {
            if applied.changes.iter().any(|change| change.name == "display.resolution") {
                if let Some(to) = shared.take_reprojection()
                    && let Some(frame) = frame.as_mut()
                {
                    to.apply(frame);
                }
                match openosaka_runtime::window_size_for(
                    i32::from(applied.settings.resolution.unwrap_or(openosaka_config::DEFAULT_WINDOW_CONFIG)),
                    false,
                ) {
                    Ok(canvas) => {
                        wall.output.canvas = canvas;
                        if let Some(pointing) = &mut wall.pointing {
                            pointing.mouse.set_canvas(canvas, wall.visual.ui_viewport(canvas));
                        }
                        for out in &mut wall.outs {
                            if let Some(presenter) = &mut out.presenter
                                && let Err(error) = presenter.set_canvas(canvas)
                            {
                                openosaka_runtime::warning!("startup", "cannot apply canvas on {}: {error}", out.name);
                            }
                            out.shown = None;
                            out.ready = true;
                        }
                    }
                    Err(error) => openosaka_runtime::warning!("startup", "cannot apply canvas: {error}"),
                }
            }
        }
        // The answers just dispatched say whether a window covers an output; a change pauses or resumes at once.
        wall.update_cover(Instant::now());
        if wall.throttle.polls_power() && Instant::now() >= power_due {
            wall.poll_power();
            power_due = Instant::now() + POWER_POLL;
        }
        if let Some(error) =
            wall.failure.take().or_else(|| failure.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take())
        {
            return Err(error.into());
        }
        wall.hand_over(shared);
        if sys::stopped() {
            println!("stopping on signal");
            return Ok(false);
        }
        match wake.requested_exit() {
            sys::Exit::Running => {}
            sys::Exit::Quit => return Ok(false),
            sys::Exit::Switch => return Ok(true),
        }
        if changed.swap(false, Ordering::Acquire)
            && let Some(reload) = reload.as_mut()
            && let Some(reloaded) = shared.read_settings(reload, GamePacing::Modern)
        {
            if let (Some(milli), Some(tray)) = (reloaded.speed, tray) {
                tray.set_speed(milli);
            }
            let mut changes = reloaded.changes;
            if changes.touches(Group::Render) {
                let options = RenderOptions::for_wallpaper(&changes.settings);
                let mut applied = true;
                for out in &mut wall.outs {
                    if let Some(presenter) = &mut out.presenter {
                        if let Err(error) = presenter.set_render_options(options) {
                            openosaka_runtime::warning!(
                                "startup",
                                "cannot apply renderer settings on {}: {error}",
                                out.name
                            );
                            applied = false;
                        } else if let Some(warning) = presenter.take_scale_warning() {
                            openosaka_runtime::warning!("startup", "output {}: {warning}", out.name);
                        }
                    }
                    out.shown = None;
                    out.ready = true;
                }
                wall.output.render = options;
                let group = changes.take(Group::Render);
                if applied {
                    Change::announce(&group);
                }
            }
            if changes.touches(Group::Layout) {
                let fit = changes.settings.fit;
                let mut applied = true;
                for out in &mut wall.outs {
                    if let Some(presenter) = &mut out.presenter
                        && let Err(error) = presenter.set_fit(fit)
                    {
                        openosaka_runtime::warning!("startup", "cannot apply fit on {}: {error}", out.name);
                        applied = false;
                    }
                    out.shown = None;
                    out.ready = true;
                }
                wall.output.fit = fit;
                if let Some(pointing) = &mut wall.pointing {
                    pointing.mouse.set_fit(fit);
                }
                let group = changes.take(Group::Layout);
                if applied {
                    Change::announce(&group);
                }
            }
            if changes.touches(Group::Cadence) {
                wall.throttle.set_cap(&changes.settings);
                if wall.throttle.polls_power() {
                    wall.poll_power();
                    power_due = Instant::now() + POWER_POLL;
                } else {
                    wall.apply_cap();
                }
                Change::announce(&changes.take(Group::Cadence));
            }
            if changes.touches(Group::Policy) {
                wall.throttle.set_policy(&changes.settings);
                if wall.throttle.polls_power() {
                    wall.poll_power();
                    power_due = Instant::now() + POWER_POLL;
                } else {
                    wall.update_pause();
                }
                Change::announce(&changes.take(Group::Policy));
            }
            crate::presentation::Presentation::<std::convert::Infallible>::apply_input(
                &mut changes,
                wall.pointing.as_mut().map(|pointing| &mut pointing.mouse),
            );
            if !changes.world.is_empty()
                && let Err(error) = shared.send_settings(changes.settings, changes.world)
            {
                openosaka_runtime::warning!("startup", "cannot apply settings: {error}");
            }
        }
        if let Some(milli) = wake.take_speed() {
            shared.set_speed_milli(milli);
            if let Some(tray) = tray {
                tray.set_speed(milli);
            }
        }
        if let Some(newest) = shared.take() {
            wall.stats.updates(newest.updates);
            frame = Some(newest);
        }
        let deadline = match &frame {
            Some(frame) => wall.service(&qh, assets, frame)?,
            None => None,
        };
        // The first frame of every output makes a pause possible (`Wall::warm`); a request that has gone unanswered long
        // enough says its output is covered.
        let cover_due = wall.update_cover(Instant::now());
        wall.hand_over(shared);
        shared.presented.store(wall.stats.presents(), Ordering::Relaxed);
        awaiting.store(wall.awaiting_frame, Ordering::Relaxed);
        // Tell the pass thread when the next frame is due so it builds one only for the pass that ends there. An
        // output that is due but already shows the newest frame asks for one now: after a stall longer than
        // `STALE_PRESENT_US` (output covered) the old due would otherwise never prepare another frame.
        if wall.throttle.interval().is_some() && wall.throttle.paused().is_none() {
            let now = Instant::now();
            let next = wall.outs.iter().filter_map(|out| out.pacer.due()).filter(|due| *due > now).min();
            if let Some(due) = next.or(wall.awaiting_frame.then_some(now)) {
                shared.set_present_due_us(due.saturating_duration_since(start).as_micros() as u64);
            }
        }
        connection.flush()?;
        // Another thread (the Vulkan WSI) may already have queued events for us.
        let Some(guard) = queue.prepare_read() else { continue };
        let now = Instant::now();
        let mut timeout = deadline
            .map_or(crate::run::STATS_PERIOD, |at| at.saturating_duration_since(now).min(crate::run::STATS_PERIOD));
        if let Some(at) = cover_due {
            timeout = timeout.min(at.saturating_duration_since(now));
        }
        if wall.throttle.polls_power() {
            timeout = timeout.min(power_due.saturating_duration_since(now));
        }
        let ready = sys::wait([guard.connection_fd().as_raw_fd(), wake.fd()], Some(timeout));
        if ready[0] {
            match guard.read() {
                Ok(_) => {}
                Err(WaylandError::Io(error)) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(error.into()),
            }
        } else {
            drop(guard);
        }
        if ready[1] {
            wake.drain();
        }
        if let Some(line) = wall.stats.line(Instant::now()) {
            println!("{line}");
        }
    }
}
