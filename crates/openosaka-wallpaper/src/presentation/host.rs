//! What runs beside a window system's event loop: the pass thread that plays the world, the settings file watch and
//! the tray. All of them reach the loop as an [`Event`].

use std::{
    error::Error,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Instant,
};

use openosaka_config::reload::Reload;
use openosaka_desktop::tray::{Action, Frontend, Options as TrayOptions, Tray};
use openosaka_desktop::watch::FileWatch;
use openosaka_runtime::{
    Applied, FinishOnUnwind, Shared, Wake, WorldInput, background::Level, end_passes, spawn_passes,
};
use openosaka_scene::scene::SceneAssets;

use super::{Native, Observers, Presentation};
use crate::cli::Run;

/// What another thread tells the event loop.
pub(crate) enum Event {
    /// The pass thread published a frame an output waits for.
    Frame,
    /// The pass thread or the window system failed.
    Failed(String),
    /// Quit, or switch to the game window.
    Stop { switch: bool },
    /// The speed chosen in the tray menu, in thousandths of the original's.
    Speed(u32),
    /// The tray menu's Pause Wallpaper was checked or cleared.
    TrayPause(bool),
    /// Another application started or stopped playing sound.
    OtherAudio(bool),
    /// The settings file changed.
    SettingsChanged,
    /// The pass thread applied changed settings to the world.
    SettingsApplied(Applied),
}

/// Hands an [`Event`] to the event loop from any thread and wakes it; `false` once the loop is gone.
pub(crate) type Sender = Arc<dyn Fn(Event) -> bool + Send + Sync>;

/// What the presentation shares with the pass thread, and the world it shows.
pub(super) struct Link<'a, 's> {
    pub shared: &'a Shared<'s>,
    pub clock: Instant,
    pub awaiting: &'a AtomicBool,
    pub assets: &'s SceneAssets,
    pub canvas: (u32, u32),
}

/// The tray icon, or what it takes to add it.
pub(super) struct TrayIcon {
    tray: Option<Tray>,
    pending: Option<(TrayOptions, Sender)>,
}

impl TrayIcon {
    pub(super) fn new(run: &Run, send: Sender) -> Self {
        let pending = run.settings.tray.then(|| (run.tray_options(Frontend::Wallpaper), send));
        Self { tray: None, pending }
    }

    pub(super) fn start(&mut self, speed_milli: u32) {
        let Some((options, send)) = self.pending.take() else { return };
        self.tray = Tray::start(options, move |action| {
            let event = match action {
                Action::Quit => Event::Stop { switch: false },
                Action::Switch => Event::Stop { switch: true },
                Action::Speed(milli) => Event::Speed(milli),
                Action::Pause(on) => Event::TrayPause(on),
                Action::Show => return,
            };
            send(event);
        });
        self.set_speed(speed_milli);
    }

    pub(super) fn set_speed(&self, milli: u32) {
        if let Some(tray) = &self.tray {
            tray.set_speed(milli);
        }
    }
}

/// Plays the world on a pass thread while `frontend` runs its window system's event loop over the [`Presentation`].
/// `send` must reach that loop. The pass thread is stopped and joined when `frontend` returns: it saves on a normal end
/// and skips the save after an error. Returns what `frontend` returns, whether the user asked for the game window.
pub(crate) fn host<N: Native>(
    run: &Run,
    input: WorldInput<'_>,
    send: Sender,
    observers: Observers,
    frontend: impl FnOnce(Presentation<'_, '_, N>) -> Result<bool, Box<dyn Error>>,
) -> Result<bool, Box<dyn Error>> {
    let shared = Shared::new(false);
    shared.set_speed_milli(run.settings.game.speed_milli);
    shared.set_present_interval(run.min_interval());
    // The first frame is waited for: the renderer is built for a scene.
    let awaiting = AtomicBool::new(true);
    let clock = Instant::now();
    let (assets, canvas) = (input.assets, input.viewport);
    thread::scope(|scope| {
        let _unwind = FinishOnUnwind(&shared);
        let watched = Reload::new(&run.settings, run.overrides.clone(), openosaka_config::Mode::Wallpaper);
        let watch_send = Arc::clone(&send);
        let _watch = watched.and_then(|reload| {
            FileWatch::start(reload.path(), move || {
                watch_send(Event::SettingsChanged);
            })
        });
        let pass_send = Arc::clone(&send);
        let waiting = &awaiting;
        let notify = move |wake: Wake| match wake {
            Wake::Pass => !waiting.swap(false, Ordering::Relaxed) || pass_send(Event::Frame),
            Wake::PauseApplied { .. } | Wake::CommandApplied { .. } => true,
            Wake::SettingsApplied(applied) => pass_send(Event::SettingsApplied(applied)),
            Wake::Failed(error) => pass_send(Event::Failed(error)),
        };
        let pass = spawn_passes(scope, input, &shared, notify, clock, None, Level::Background)?;
        let link = Link { shared: &shared, clock, awaiting: &awaiting, assets, canvas };
        let result = frontend(Presentation::new(run, link, observers, send));
        let switch = result.as_ref().is_ok_and(|&switch| switch);
        end_passes(&shared, pass, result.map(drop))?;
        Ok(switch)
    })
}
