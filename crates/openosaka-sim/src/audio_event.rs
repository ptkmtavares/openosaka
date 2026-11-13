//! Audio cue points of the original's audio dispatch, shopping and ending scenes. Presentation output only: events are never
//! part of the simulation state and never feed back into it.

/// One source audio call, in callback order. `Cue` keys are the literal source strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioEvent {
    /// Named sound cue (`tvJingle`, `tvRegi`).
    Cue(&'static str),
    /// Ending Init.enter (`00458000`).
    LoadMusic,
    /// Ending FadeOut.enter (`004580e0`).
    PlayMusic,
    /// Ending EndRoll.exit: StopAll then release (`00458120`).
    UnloadMusic,
}
