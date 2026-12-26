//! The soundtrack of a session: the game's own audio engine with the caller in the place of the output device.

use super::Session;
#[cfg(feature = "audio")]
use super::{SessionError, failed};
#[cfg(feature = "audio")]
use crate::world::audio_setup::AudioSetup;
#[cfg(feature = "audio")]
use crate::world::error::WorldError;

#[cfg(feature = "audio")]
const _: () = assert!(
    super::SOUNDTRACK_RATE == openosaka_audio::PULLED_RATE
        && super::SOUNDTRACK_CHANNELS == openosaka_audio::PULLED_CHANNELS
);

impl Session<'_> {
    /// Opens the world's sound as a track the caller takes with [`Session::mix`] instead of a device playing it: the
    /// game's cues, the sounds and loops of mods and the ending music, at `volume_percent`; silent while not `enabled`
    /// (until the menu's sound row turns it on). It holds what is raised from the next update on.
    ///
    /// # Errors
    /// The sounds of the content cannot be loaded.
    #[cfg(feature = "audio")]
    pub fn open_soundtrack(&mut self, enabled: bool, volume_percent: u8) -> Result<(), SessionError> {
        let content = self.world.audio.content.ok_or(WorldError::Contract("the world has no content for sound"))?;
        let setup = AudioSetup {
            content,
            menu_sounds: &[],
            volume: volume_percent,
            mute_when_hidden: false,
            enabled,
            device: None,
        };
        self.world.audio.engine = Some(setup.open_pulled().map_err(failed)?);
        self.world.audio.deferred = None;
        self.world.audio.mute_when_hidden = false;
        Ok(())
    }

    /// Fills `samples`, whole frames of [`SOUNDTRACK_CHANNELS`](super::SOUNDTRACK_CHANNELS) interleaved channels at
    /// [`SOUNDTRACK_RATE`](super::SOUNDTRACK_RATE), with what the soundtrack plays next and moves its clock on by
    /// them; silence without one, and in a build without the `audio` feature. A sound raised by an update is heard from
    /// the first frame taken after it.
    pub fn mix(&mut self, samples: &mut [f32]) {
        #[cfg(feature = "audio")]
        if let Some(engine) = &self.world.audio.engine {
            engine.pull(samples);
            return;
        }
        samples.fill(0.0);
    }
}
