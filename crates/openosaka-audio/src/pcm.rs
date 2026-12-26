//! Decoded sound members as PCM that voices play: shared samples with a cursor, looping, resuming at a position, and
//! the checks a set of members passes before it is played.

use std::num::NonZero;
use std::sync::Arc;
use std::time::Duration;

use openosaka_content::{CUES, Member};
use rodio::{ChannelCount, SampleRate, Source};

use crate::{AudioError, NANOS_PER_SECOND};

/// Magnitude of the most negative i16 sample (2^15). Dividing by it maps PCM16 onto [-1, 1).
pub(crate) const I16_FULL_SCALE: f32 = 32768.0;

/// PCM16 kept as i16 (half the memory of f32) and normalized per sample at playback; clones share the PCM. The
/// samples stay in the `Vec` the decoder produced (`Arc<[i16]>::from` would copy them).
#[derive(Clone)]
pub(crate) struct Pcm16 {
    pub(crate) data: Arc<Vec<i16>>,
    pub(crate) pos: usize,
    pub(crate) channels: ChannelCount,
    pub(crate) sample_rate: SampleRate,
    pub(crate) duration: Duration,
}

impl Iterator for Pcm16 {
    type Item = f32;

    #[inline]
    fn next(&mut self) -> Option<f32> {
        let sample = *self.data.get(self.pos)?;
        self.pos += 1;
        Some(f32::from(sample) * (1.0 / I16_FULL_SCALE))
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.data.len() - self.pos;
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for Pcm16 {}

/// The PCM from its start again each time it ends, with no copy and no buffer of its own. An empty member never loads.
pub(crate) struct Looping(pub(crate) Pcm16);

impl Iterator for Looping {
    type Item = f32;

    #[inline]
    fn next(&mut self) -> Option<f32> {
        if self.0.pos >= self.0.data.len() {
            self.0.pos = 0;
        }
        self.0.next()
    }
}

impl Source for Looping {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> ChannelCount {
        self.0.channels
    }
    fn sample_rate(&self) -> SampleRate {
        self.0.sample_rate
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

impl Pcm16 {
    /// The same PCM from `position` on, at a whole frame (at the end when the position is past it): what a track
    /// that played for `position` has left.
    pub(crate) fn resumed_at(&self, position: Duration) -> Self {
        let frames = position.as_nanos() * u128::from(self.sample_rate.get()) / NANOS_PER_SECOND;
        let samples = usize::try_from(frames * u128::from(self.channels.get())).unwrap_or(usize::MAX);
        Self { pos: samples.min(self.data.len()), duration: self.duration.saturating_sub(position), ..self.clone() }
    }
}

impl Source for Pcm16 {
    fn current_span_len(&self) -> Option<usize> {
        Some(self.data.len().saturating_sub(self.pos))
    }
    fn channels(&self) -> ChannelCount {
        self.channels
    }
    fn sample_rate(&self) -> SampleRate {
        self.sample_rate
    }
    fn total_duration(&self) -> Option<Duration> {
        Some(self.duration)
    }
}

/// Validates a member before loading or preparing it for playback.
pub(crate) fn validate_member(member: &Member) -> Result<(ChannelCount, SampleRate), AudioError> {
    if let (Some(channels), Some(sample_rate), false) =
        (NonZero::new(member.channels), NonZero::new(member.sample_rate), member.samples.is_empty())
    {
        return Ok((channels, sample_rate));
    }
    Err(AudioError::InvalidMember {
        name: member.name.clone(),
        channels: member.channels,
        sample_rate: member.sample_rate,
        samples: member.samples.len(),
    })
}

/// Takes the samples of `member` without copying.
pub(crate) fn prepare(member: Member) -> Result<(String, Pcm16), AudioError> {
    let (channels, sample_rate) = validate_member(&member)?;
    let duration_ns =
        NANOS_PER_SECOND * member.samples.len() as u128 / u128::from(sample_rate.get()) / u128::from(channels.get());
    let pcm = Pcm16 {
        data: Arc::new(member.samples),
        pos: 0,
        channels,
        sample_rate,
        duration: Duration::from_nanos(u64::try_from(duration_ns).unwrap_or(u64::MAX)),
    };
    Ok((member.name, pcm))
}

/// Rejects a set of members missing a required cue.
pub(crate) fn require_cues(members: &[Member]) -> Result<(), AudioError> {
    for name in CUES.iter().map(|&(_, member)| member) {
        if !members.iter().any(|member| member.name == name) {
            return Err(AudioError::MissingMember(name));
        }
    }
    Ok(())
}

/// The prepared buffers of `members`, the first of each name; every cue member must be there.
pub(crate) fn prepare_all(members: Vec<Member>) -> Result<Vec<(String, Pcm16)>, AudioError> {
    require_cues(&members)?;
    let mut buffers: Vec<(String, Pcm16)> = Vec::with_capacity(members.len());
    for member in members {
        if buffers.iter().any(|(prepared, _)| *prepared == member.name) {
            continue;
        }
        buffers.push(prepare(member)?);
    }
    Ok(buffers)
}
