mod create;
mod events;
mod menu_audio;
mod menu_host;
mod pacing;
mod touch;

pub(super) use create::create_window;
use menu_host::MenuHost;

use std::{
    error::Error,
    path::PathBuf,
    sync::{Arc, atomic::Ordering},
    thread,
    time::{Duration, Instant},
};

use openosaka_config::reload::Reload;
use openosaka_config::{Fit, Fullscreen, MenuKind, Pacing, Persistence, Settings};
use openosaka_desktop::watch::FileWatch;
use openosaka_input::{Notches, Router};
use openosaka_render::{GpuAttempt, GpuCheck, GpuContext, Presenter, RenderOptions, SceneQuality};
use openosaka_runtime::MAX_BLEND_TICKS;
use openosaka_runtime::background::Level;
use openosaka_runtime::power::Power;
use openosaka_runtime::{
    Autonomous, CameraPointer, ClipMask, FinishOnUnwind, Frame, Shared, Wake, WorldInput, end_passes, report, snapshot,
    spawn_passes,
};
use openosaka_scene::Catalog;
use openosaka_scene::animation::BlendPlan;
use openosaka_scene::overlay::menu::MenuScene;
use openosaka_scene::scene::PreparedScene;
use openosaka_scene::scene::SceneAssets;
use winit::{
    application::ApplicationHandler,
    dpi::{PhysicalPosition, PhysicalSize, Size},
    event::{DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy, OwnedDisplayHandle},
    keyboard::PhysicalKey,
    window::{Fullscreen as WinitFullscreen, Window, WindowId},
};

use openosaka_runtime::pacer::{Pacer, interval};

use crate::cursor::{Cursors, Region, Shape};
use crate::menu::{Controls, Menu};

use super::{Exit, Options};
use super::{
    battery::{BatteryCap, follows},
    hud::Hud,
    present::Visibility,
    splash::{StartupSplash, load_splash},
};

enum Event {
    World(Wake),
    SettingsChanged,
    /// Standard input ended (`play --close-with-stdin`): the window closes as its close button does.
    Close,
    /// An answer for the menu that a thread worked out.
    MenuReply(openosaka_menu::host::Reply),
    #[cfg(any(target_os = "linux", windows))]
    Tray(openosaka_desktop::tray::Action),
}

#[cfg(any(target_os = "linux", windows))]
struct Tray {
    /// The event-loop proxy and the menu's options, until the loop runs and starts the tray; none with `app.tray` off.
    start: Option<(winit::event_loop::EventLoopProxy<Event>, openosaka_desktop::tray::Options)>,
    icon: Option<openosaka_desktop::tray::Tray>,
}

/// Asks the loop to close once standard input ends, which also happens when the process that held the pipe is gone.
fn close_with_stdin(proxy: EventLoopProxy<Event>) -> std::io::Result<()> {
    thread::Builder::new().name("osaka-stdin".into()).spawn(move || {
        // What arrives means nothing, and a read error ends the pipe like its end.
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        let _ = proxy.send_event(Event::Close);
    })?;
    Ok(())
}

/// Window loop. Original pacing runs its pass here; modern pacing runs passes on their own thread.
pub(in crate::simulate) fn windowed<'s>(
    input: WorldInput<'s>,
    options: &Options,
    began: Instant,
) -> Result<Exit, Box<dyn Error>> {
    let event_loop = EventLoop::<Event>::with_user_event().build()?;
    let display = event_loop.owned_display_handle();
    let proxy = event_loop.create_proxy();
    if options.close_with_stdin {
        close_with_stdin(proxy.clone())?;
    }
    let settings = &options.settings;
    #[cfg(feature = "audio")]
    let input = {
        let mut input = input;
        if settings.window.menu == MenuKind::OpenOsaka
            && let Some(audio) = &mut input.audio
        {
            audio.menu_sounds = menu_audio::SOUNDS;
        }
        input
    };
    let reload = options
        .capture
        .is_none()
        .then(|| Reload::new(settings, options.overrides.clone(), openosaka_config::Mode::Window))
        .flatten();
    let watch = reload.as_ref().and_then(|reload| {
        let proxy = proxy.clone();
        FileWatch::start(reload.path(), move || {
            let _ = proxy.send_event(Event::SettingsChanged);
        })
    });
    #[cfg(any(target_os = "linux", windows))]
    let tray = Tray {
        start: settings.tray.then(|| {
            let folders = openosaka_config::UserFolders::of(options.persistence.as_ref());
            let options = openosaka_desktop::tray::Options {
                enabled: true,
                frontend: openosaka_desktop::tray::Frontend::Game,
                settings: settings.source.clone(),
                saves_dir: folders.saves,
                reports_dir: folders.reports,
                mods_dir: Some(settings.mods_dir()),
                switch_available: options.wallpaper.is_some() && wallpaper_supported(&display),
                // The speed has no effect under original pacing.
                speed: (options.pacing == Pacing::Modern).then(|| openosaka_desktop::tray::SpeedMenu {
                    presets: settings.game.speed_presets.clone(),
                    current: settings.game.speed_milli,
                }),
            };
            (proxy.clone(), options)
        }),
        icon: None,
    };
    // The deadline counts from before loading, even if the splash has not opened yet.
    let splash =
        (settings.window.startup_hud_ms > 0).then(|| load_splash(&settings.window.splash, input.content)).flatten();
    let startup = splash.is_some();
    let shared = Shared::new(startup);
    shared.set_speed_milli(options.settings.game.speed_milli);
    let interpolate = options.settings.interpolation && options.pacing == Pacing::Modern && options.capture.is_none();
    let (battery, pacer) = pacing::configure(options, &shared, interpolate);
    let start = Instant::now();
    let capture_after = options.capture.as_ref().map(|(after, _)| *after);
    // Presentation only borrows these; the input itself (with the profile store) moves once to whichever
    // thread owns the world.
    let (assets, catalog, pointer, viewport, content) =
        (input.assets, input.catalog, input.pointer, input.viewport, input.content);
    let journal = input.journal.clone();
    let (cfg_fix, cfg_topmost) = (input.fix, input.topmost);
    let controls_config = input.window_config as u8;
    let controls = create::controls(&input, options);
    let menu_assets = input.menu;
    let rules = input.tables;
    let (mut coupled, pass_input) = match options.pacing {
        Pacing::Original => (Some(input.build()?), None),
        Pacing::Modern => (None, Some(input)),
    };
    let hud = create::hud(catalog, menu_assets, controls)?;
    let menu = (settings.window.menu == MenuKind::OpenOsaka).then(|| MenuHost::new(options.notices.clone(), rules));
    let app_proxy = proxy.clone();
    let exit = thread::scope(|scope| -> Result<Exit, Box<dyn Error>> {
        let _unwind = FinishOnUnwind(&shared);
        let shared = &shared;
        let pass = pass_input
            .map(|input| {
                let notify = move |wake| proxy.send_event(Event::World(wake)).is_ok();
                spawn_passes(scope, input, shared, notify, start, capture_after, Level::Foreground)
            })
            .transpose()?;
        let mut app = App {
            renderer: None,
            window: None,
            #[cfg(any(target_os = "linux", windows))]
            tray,
            switch_requested: false,
            restart_requested: false,
            display,
            assets,
            catalog,
            gpu: options.gpu_check.as_ref().map_or_else(
                || GpuAttempt { backend: settings.graphics.backend, gpu: settings.graphics.gpu.clone() },
                |check| check.attempt.clone(),
            ),
            gpu_check: options.gpu_check.clone(),
            world: coupled.as_mut(),
            awaiting_present: false,
            paused: startup,
            shared,
            presentation: Presentation {
                frame: None,
                interpolate,
                from: None,
                span_us: 0,
                plan: BlendPlan::for_assets(assets),
                blendable: false,
                blended: None,
            },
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
            quality: SceneQuality::from_settings(&options.settings),
            render: RenderOptions { own_scene: true, ..RenderOptions::from_settings(&options.settings) },
            present_mode: options.present_mode,
            pacing: WindowPacing { pacer, redraw_due: None, visibility: Visibility::default() },
            power: WindowPower { battery },
            sysfs_root: options.sysfs_root.clone(),
            last_report: 0,
            hud,
            menu,
            startup_settings: settings.clone(),
            persistence: options.persistence.clone(),
            proxy: app_proxy,
            content_dir: options.content.clone(),
            splash: Splash {
                active: splash.map(|image| {
                    StartupSplash::new(image, began + Duration::from_millis(settings.window.startup_hud_ms.into()))
                }),
                startup_pause: startup,
            },
            cursor: Cursor { cursors: None, cursor_shown: None, rotating: false },
            settings: settings.clone(),
            reload,
            _watch: watch,
            reload_pending: false,
            pending_fullscreen: None,
            settings_in_flight: false,
            retry_clip: None,
            overrides: options.overrides.clone(),
            protected: super::settings_protected(&options.content, &options.settings),
            content,
            clear_initialize: settings.game.initialize,
            router: Router::new(settings.controls.clone()),
            notches: Notches::default(),
            touch: touch::Touches::default(),
            pending_click: None,
            camera_held: false,
            config: controls_config,
            clip: options.settings.window.clip,
            clip_mask: None,
            resize_pending: false,
            shaped: false,
            fixed: None,
            startup_fix: settings.window.fix_position.unwrap_or(cfg_fix),
            topmost: false,
            startup_topmost: settings.window.topmost.unwrap_or(cfg_topmost),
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
        .map(|()| app.exit())
    })?;
    // Coupled (original) pacing: the world lives here, so a normal close finalizes here; an error returned
    // above is fatal and skips the save.
    if let Some(world) = coupled.as_mut() {
        world.journal_end("quit", None);
        world.finish()?;
    }
    Ok(exit)
}

pub(super) struct App<'w, 's> {
    // The renderer is dropped before the window; its wgpu surface also owns an Arc.
    pub(super) renderer: Option<(GpuContext, Presenter)>,
    pub(super) window: Option<Arc<Window>>,
    #[cfg(any(target_os = "linux", windows))]
    tray: Tray,
    switch_requested: bool,
    /// The menu's Restart now was chosen: the run ends with [`Exit::Restart`].
    restart_requested: bool,
    pub(super) display: OwnedDisplayHandle,
    pub(super) assets: &'s SceneAssets,
    /// The session's scene catalog: the settings menu's layout.
    pub(super) catalog: &'s Catalog<'s>,
    /// The backend and adapter of this run's GPU contexts, fixed at startup.
    pub(super) gpu: GpuAttempt,
    /// Told once that the GPU presented a frame.
    pub(super) gpu_check: Option<GpuCheck>,
    pub(super) fit: Fit,
    /// Mip chains, anisotropy, mip bias, compression and multisampling of the scene (the `graphics` settings), fixed at
    /// startup.
    pub(super) quality: SceneQuality,
    /// Scene scale, 3D look and interface brightness, fixed at startup (the window shares no scene).
    pub(super) render: RenderOptions,
    /// [`Pacing::Original`]: the coupled pass runs on the event loop.
    pub(super) world: Option<&'w mut Autonomous<'s>>,
    /// [`Pacing::Original`]: a pass waits for the previous pass's frame.
    pub(super) awaiting_present: bool,
    /// [`Pacing::Original`]: the menu holds the game; no pass runs.
    pub(super) paused: bool,
    /// [`Pacing::Modern`]: the pass thread's mailbox.
    pub(super) shared: &'w Shared<'s>,
    pub(super) presentation: Presentation<'s>,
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
    pub(super) present_mode: openosaka_config::PresentMode,
    pub(super) pacing: WindowPacing,
    pub(super) power: WindowPower,
    pub(super) sysfs_root: Option<PathBuf>,
    pub(super) hud: Option<Hud<'s>>,
    /// The OpenOsaka menu, when `window.menu` chooses it; then there is no original panel.
    pub(super) menu: Option<MenuHost<'s>>,
    /// The settings the run started with: what the keys that need a restart still use.
    pub(super) startup_settings: Settings,
    /// The profile of this run; `None` when it does not save.
    pub(super) persistence: Option<Persistence>,
    /// Wakes the event loop for a settings file the menu started to watch.
    proxy: EventLoopProxy<Event>,
    /// The imported content directory, which the mod list and the item pictures read.
    pub(super) content_dir: PathBuf,
    pub(super) splash: Splash,
    pub(super) cursor: Cursor,
    /// The settings document the menu edits and the overrides that stay on top of it.
    pub(super) settings: Settings,
    pub(super) overrides: openosaka_config::Overrides,
    pub(super) reload: Option<Reload>,
    _watch: Option<FileWatch>,
    pub(super) reload_pending: bool,
    pending_fullscreen: Option<openosaka_config::reload::Change>,
    pub(super) settings_in_flight: bool,
    retry_clip: Option<openosaka_config::reload::Change>,
    /// The content directory and the mods directory: the settings file may not live in or alias either.
    pub(super) protected: Vec<PathBuf>,
    /// The imported content (cursors, clip masks).
    pub(super) content: &'s openosaka_content::ContentStore,
    /// A pending Initialize was applied at startup; the key is cleared once the first frame presented.
    pub(super) clear_initialize: bool,
    /// What the keys and buttons mean (`[controls]`) and the modifiers held.
    pub(super) router: Router,
    /// The wheel's fraction not yet a whole notch.
    pub(super) notches: Notches,
    /// Active touchscreen contacts and their gesture.
    touch: touch::Touches,
    /// Press of the click binding awaiting a release that did not turn into a drag.
    pub(super) pending_click: Option<(openosaka_config::Trigger, (f64, f64), bool)>,
    /// Whether the window camera binding is held, independently of the cursor icon.
    pub(super) camera_held: bool,
    /// Current `WindowConfig` and `Window&Clip` state; the loaded mask of the clipped canvas; whether this run
    /// installed an X11 shape.
    pub(super) config: u8,
    pub(super) clip: bool,
    pub(super) clip_mask: Option<ClipMask>,
    /// The window changed size and neither the presenter nor the window shape followed yet: the next redraw does it once,
    /// with the size it finds.
    pub(super) resize_pending: bool,
    pub(super) shaped: bool,
    /// Window position pinned by Fix, and the Fix/Topmost values the settings (or their shipped defaults) request at startup
    /// (window owner state: independent of the optional menu).
    pub(super) fixed: Option<PhysicalPosition<i32>>,
    pub(super) startup_fix: bool,
    pub(super) topmost: bool,
    pub(super) startup_topmost: bool,
    /// The session journal; `None` records nothing, and then the bug-mark key does nothing.
    pub(super) journal: Option<Arc<openosaka_runtime::journal::Journal>>,
    /// The bug-mark key was pressed: the next present saves a screenshot and a journal entry.
    pub(super) pending_mark: bool,
    /// Bug marks made in this session.
    pub(super) marks: u32,
}

pub(super) struct Presentation<'s> {
    /// The last published frame and the preceding state used for interpolation.
    pub(super) frame: Option<Frame<'s>>,
    pub(super) interpolate: bool,
    pub(super) from: Option<PreparedScene<'s, 's>>,
    /// Time between publications, in microseconds.
    pub(super) span_us: u64,
    /// Reused interpolation plan and output storage.
    pub(super) plan: BlendPlan,
    pub(super) blendable: bool,
    pub(super) blended: Option<PreparedScene<'s, 's>>,
}

pub(super) struct WindowPacing {
    /// Frame-cap schedule and the outstanding redraw deadline.
    pub(super) pacer: Pacer,
    pub(super) redraw_due: Option<Instant>,
    pub(super) visibility: Visibility,
}

pub(super) struct WindowPower {
    /// None when battery caps do not apply to this run.
    pub(super) battery: Option<BatteryCap>,
}

pub(super) struct Splash {
    /// The game window and first pass wait until the startup window closes.
    pub(super) active: Option<StartupSplash>,
    pub(super) startup_pause: bool,
}

pub(super) struct Cursor {
    pub(super) cursors: Option<Cursors>,
    pub(super) cursor_shown: Option<Shape>,
    pub(super) rotating: bool,
}

impl App<'_, '_> {
    pub(super) fn fail(&mut self, event_loop: &ActiveEventLoop, message: String) {
        self.failure.get_or_insert(message);
        event_loop.exit();
    }
}

#[cfg(target_os = "linux")]
fn wallpaper_supported(display: &OwnedDisplayHandle) -> bool {
    use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
    display.display_handle().is_ok_and(|handle| match handle.as_raw() {
        RawDisplayHandle::Wayland(_) => true,
        // The X11 wallpaper runs only where no Wayland compositor is reachable: a window on Xwayland has none to switch to.
        RawDisplayHandle::Xlib(_) | RawDisplayHandle::Xcb(_) => std::env::var_os("WAYLAND_DISPLAY").is_none(),
        _ => false,
    })
}

#[cfg(windows)]
fn wallpaper_supported(_: &OwnedDisplayHandle) -> bool {
    true
}
