//! Audio cue points of the original's audio dispatch, shopping and ending scenes. Presentation output only: events are never
//! part of the simulation state and never feed back into it.

/// One source audio call, in callback order. `Cue` keys are the cue names of the ruleset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioEvent<'r> {
    /// Named sound cue (`tvJingle`, `tvRegi`).
    Cue(&'r str),
    /// Ending Init.enter (`00458000`).
    LoadMusic,
    /// Ending FadeOut.enter (`004580e0`).
    PlayMusic,
    /// Ending EndRoll.exit: StopAll then release (`00458120`).
    UnloadMusic,
}

/// Events a buffer of them holds before it grows. An update raises a few at most (the shop's jingle and register, the
/// ending's music, the cues of the sound graph), and the frontend empties the buffer after each one.
pub(crate) const AUDIO_EVENTS_HINT: usize = 16;
