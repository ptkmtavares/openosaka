//! What plays on the output: a [`Voice`] is a player, and music also carries a [`Track`], the clock that says where the
//! music would be had it never stopped.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use rodio::Player;

use crate::Pcm16;

/// Supplementary effects mix independently of the stock primary-voice policy.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum VoiceRole {
    /// A stock cue or music, held when the game pauses.
    Stock,
    /// A menu cue that can play while the game is paused.
    Menu,
    /// A mod effect independent of the stock replacement policy.
    Supplementary,
    /// A mod's loop, by the slot its caller gives it, which plays until it is turned off.
    Ambient(usize),
}

/// A sound that plays on the output. Dropping it stops the sound.
pub(crate) struct Voice {
    pub(crate) player: Player,
    pub(crate) role: VoiceRole,
    /// `Some` for music: its position is kept by the clock, not by the player, which a muted engine drops.
    pub(crate) track: Option<Track>,
    /// `Some` for a loop that fades: off, it sinks to nothing and ends by itself.
    pub(crate) switch: Option<Arc<AtomicBool>>,
}

/// Where a track is: the time it has played, which runs while the game is not paused and is the same whether the
/// engine plays it or a muted one plays it silently. Unlike the player's position it needs no device draining the
/// mixer.
pub(crate) struct Track {
    /// The whole track, from its first sample.
    pcm: Pcm16,
    /// The time played up to the moment `since` was set.
    played: Duration,
    /// When the clock last started running; `None` while the game holds it.
    since: Option<Instant>,
}

impl Track {
    /// A track that starts at `now`; `running` is false when it starts into a paused game.
    pub(crate) fn start(pcm: Pcm16, now: Instant, running: bool) -> Self {
        Self { pcm, played: Duration::ZERO, since: running.then_some(now) }
    }

    /// How far the track has played at `now`.
    pub(crate) fn position(&self, now: Instant) -> Duration {
        self.played + self.since.map_or(Duration::ZERO, |since| now.saturating_duration_since(since))
    }

    /// Whether the track has played to its end at `now`.
    pub(crate) fn finished(&self, now: Instant) -> bool {
        self.position(now) >= self.pcm.duration
    }

    /// Holds the clock (the game pauses) or lets it run (the game resumes) at `now`.
    pub(crate) fn set_held(&mut self, held: bool, now: Instant) {
        if held {
            self.played = self.position(now);
            self.since = None;
        } else if self.since.is_none() {
            self.since = Some(now);
        }
    }

    /// What is left to play at `now`, from the whole frame the position falls in.
    pub(crate) fn rest(&self, now: Instant) -> Pcm16 {
        self.pcm.resumed_at(self.position(now))
    }
}
