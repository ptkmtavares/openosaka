//! Direction of a window's world from outside: the pass thread wraps the world it runs in a [`Session`] and lets a
//! [`Director`] command and observe it between updates, so a live run and a headless one share every command.

use std::{fmt, num::NonZeroU32};

use openosaka_scene::scene::SceneAssets;

use super::{AUDIO_HINT, Autonomous, EVENT_LOG_HINT, ModReport, Session, Watch};

/// Drives a windowed world while it plays ([`WorldInput::director`](crate::WorldInput::director)). It runs on the
/// thread that owns the world, with the modern fixed game clock only.
pub trait Director: Send {
    /// Commands and reads the world, then says how many ticks of the game clock pass before the next call, as
    /// [`Session::step`] counts them; `None` leaves the world to itself from here on.
    ///
    /// # Errors
    /// An error ends the run; the frontend reports it.
    fn direct(&mut self, session: &mut Session<'_>) -> Result<Option<NonZeroU32>, DirectorError>;
}

/// Why a [`Director`] stopped the run.
#[derive(Debug)]
pub struct DirectorError(String);

impl DirectorError {
    /// An error with `message`, which the frontend shows as it is.
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for DirectorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DirectorError {}

impl<'s> Session<'s> {
    /// A session over a built `world` that draws with `assets`: events are recorded from here on.
    pub(in crate::world) fn adopt(mut world: Autonomous<'s>, assets: &'s SceneAssets, mods: ModReport<'s>) -> Self {
        world.audio.recorded = Some(Vec::with_capacity(AUDIO_HINT));
        if let Some(events) = &mut world.sound_events {
            events.recorded = Some(Vec::new());
        }
        let watch = Watch::new(&world);
        Session {
            world,
            assets,
            mods,
            watch,
            canvas_changed: false,
            events: Vec::with_capacity(EVENT_LOG_HINT),
            speed: 1.0,
            carry: 0.0,
            paused: false,
            shown: None,
        }
    }

    /// The world under the session, for the pass loop that presents it.
    pub(in crate::world) fn world_mut(&mut self) -> &mut Autonomous<'s> {
        &mut self.world
    }

    /// Ends the session, leaving the world to be saved by its owner.
    pub(in crate::world) fn into_world(self) -> Autonomous<'s> {
        self.world
    }
}
