//! The sound a world opens: the content's cues on an output device, or pulled by the caller.

use openosaka_content::ContentStore;

/// Source audio engine: the content's `sounds/` cues and the master volume. Opened where the passes run. A world with
/// sound off keeps the setup and decodes no cue until the menu's Sound control or a settings edit turns sound on.
#[derive(Clone, Copy)]
pub struct AudioSetup<'s> {
    /// The content whose `sounds/` members hold the cues.
    pub content: &'s ContentStore,
    /// Named Opus sounds supplied by the frontend for its menu.
    pub menu_sounds: &'s [(&'static str, &'static [u8])],
    /// Master volume percent.
    pub volume: u8,
    /// `audio.mute_when_hidden`: the engine is muted while the pass thread finds the game hidden (see
    /// `Autonomous::set_hidden`).
    pub mute_when_hidden: bool,
    /// Whether a device is opened; the world builds no engine while this is `false`.
    pub enabled: bool,
    /// `audio.device`: the output device to open, as the menu lists it; `None` is the system's default.
    pub device: Option<&'s str>,
}

impl AudioSetup<'_> {
    /// Loads the cue members and opens the output engine: a new voice replaces the previous one
    /// ([`openosaka_audio::VoicePolicy::ReplacePrimary`], a deliberate modern-presentation choice; the replacement
    /// itself is documentation-derived, LIKELY). Source: `PlaySegmentEx` flags 0 (primary segment).
    pub fn open(self) -> Result<openosaka_audio::Audio, openosaka_audio::AudioError> {
        self.open_on(self.device)
    }

    /// [`AudioSetup::open`] on `device` instead of the one the setup names: the player's current choice.
    pub fn open_on(self, device: Option<&str>) -> Result<openosaka_audio::Audio, openosaka_audio::AudioError> {
        openosaka_audio::Audio::open_on(
            device,
            self.enabled,
            self.volume,
            openosaka_audio::VoicePolicy::ReplacePrimary,
            self.members()?,
        )
    }

    /// [`AudioSetup::open`] with the sound taken by the caller ([`openosaka_audio::Audio::pulled`]), not by a device.
    pub(in crate::world) fn open_pulled(self) -> Result<openosaka_audio::Audio, openosaka_audio::AudioError> {
        openosaka_audio::Audio::pulled(
            self.enabled,
            self.volume,
            openosaka_audio::VoicePolicy::ReplacePrimary,
            self.members()?,
        )
    }

    /// The sounds of the content with the frontend's menu sounds over them.
    fn members(self) -> Result<Vec<openosaka_content::Member>, openosaka_audio::AudioError> {
        let mut members = openosaka_audio::load_content_members(self.content)?;
        for &(name, bytes) in self.menu_sounds {
            let sound = openosaka_content::sound::decode_opus_sound(name, bytes)?;
            if let Some(member) = members.iter_mut().find(|member| member.name == name) {
                *member = sound;
            } else {
                members.push(sound);
            }
        }
        Ok(members)
    }
}
