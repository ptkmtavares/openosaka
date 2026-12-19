//! Crossfades OpenOsaka menu cues on the device clock. Stock voices keep their own playback policy.

use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicU32, Ordering},
};

use crate::{I16_FULL_SCALE, Pcm16};

/// Time to go from one cue to another without cutting a waveform, short enough to preserve the strike of a bar.
const CROSSFADE_MS: f64 = 8.0;
/// Reserves room for one menu cue and the game during a transition back to the room.
const MENU_SHARE: f32 = 0.65;

#[derive(Default)]
pub(crate) struct MenuControl {
    next: Mutex<Option<Pcm16>>,
    pending: AtomicBool,
    playing: AtomicBool,
    reset: AtomicBool,
    volume: AtomicU32,
}

impl MenuControl {
    pub(crate) fn play(&self, pcm: Pcm16, volume: f32) {
        self.set_volume(volume);
        let mut next = self.next.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *next = Some(pcm);
        self.pending.store(true, Ordering::Release);
    }

    pub(crate) fn set_volume(&self, volume: f32) {
        self.volume.store(volume.to_bits(), Ordering::Relaxed);
    }

    pub(crate) fn stop(&self) {
        let mut next = self.next.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *next = None;
        self.reset.store(true, Ordering::Release);
        self.pending.store(false, Ordering::Release);
        self.playing.store(false, Ordering::Release);
    }

    pub(crate) fn active(&self) -> bool {
        self.pending.load(Ordering::Acquire) || self.playing.load(Ordering::Acquire)
    }

    fn take(&self) -> Option<Pcm16> {
        if !self.pending.load(Ordering::Acquire) {
            return None;
        }
        // Never wait for the frontend on the device thread. A contended request starts on a later frame.
        let mut next = self.next.try_lock().ok()?;
        let pcm = next.take();
        self.playing.store(pcm.is_some(), Ordering::Release);
        self.pending.store(false, Ordering::Release);
        pcm
    }
}

struct Cursor {
    pcm: Pcm16,
    position: f64,
    step: f64,
}

impl Cursor {
    fn new(pcm: Pcm16, output_rate: u32) -> Self {
        let step = f64::from(pcm.sample_rate.get()) / f64::from(output_rate);
        Self { pcm, position: 0.0, step }
    }

    fn next(&mut self, release: u32) -> MenuFrame {
        let index = self.position as usize;
        let Some(&sample) = self.pcm.data.get(index) else { return MenuFrame::default() };
        let next = self.pcm.data.get(index + 1).copied().unwrap_or(0);
        let fraction = self.position.fract() as f32;
        let sample = (f32::from(sample) * (1.0 - fraction) + f32::from(next) * fraction) / I16_FULL_SCALE;
        // Decoded Opus can have a nonzero last sample. Release to zero even for an uninterrupted cue.
        let remaining = (self.pcm.data.len() as f64 - 1.0 - self.position).max(0.0);
        let envelope = (remaining / (self.step * f64::from(release))).min(1.0) as f32;
        self.position += self.step;
        MenuFrame { sample: sample * envelope, cover: envelope }
    }

    fn finished(&self) -> bool {
        self.position >= self.pcm.data.len() as f64
    }
}

#[derive(Default)]
pub(crate) struct MenuFrame {
    sample: f32,
    cover: f32,
}

impl MenuFrame {
    /// Both buses are bounded while a menu cue is audible. With no menu contribution, pass the game through unchanged.
    pub(crate) fn over(&self, game: f32) -> f32 {
        if self.cover == 0.0 {
            return game;
        }
        game.clamp(-1.0, 1.0) * (1.0 - self.cover) + self.sample
    }
}

pub(crate) struct MenuMix {
    current: Option<Cursor>,
    outgoing: Option<Cursor>,
    fade: u32,
    length: u32,
    rate: u32,
}

impl MenuMix {
    pub(crate) fn new(rate: u32) -> Self {
        let length = (f64::from(rate) * CROSSFADE_MS / 1000.0).round().max(1.0) as u32;
        Self { current: None, outgoing: None, fade: length, length, rate }
    }

    pub(crate) fn active(&self, control: &MenuControl) -> bool {
        self.current.is_some() || self.outgoing.is_some() || control.active()
    }

    pub(crate) fn frame(&mut self, control: &MenuControl) -> MenuFrame {
        if control.reset.load(Ordering::Acquire) && control.reset.swap(false, Ordering::AcqRel) {
            self.current = None;
            self.outgoing = None;
            self.fade = self.length;
        }
        // Finish the existing transition first. With repeated requests there are still only two cursors and one
        // pending cue. The most recent request wins without dropping a cursor whose gain is still nonzero.
        if self.fade == self.length
            && let Some(pcm) = control.take()
        {
            self.outgoing = self.current.take();
            self.current = Some(Cursor::new(pcm, self.rate));
            self.fade = 0;
        }
        let read = |cursor: &mut Option<Cursor>| {
            let Some(playing) = cursor else { return MenuFrame::default() };
            let frame = playing.next(self.length);
            if playing.finished() {
                *cursor = None;
            }
            frame
        };
        let incoming = read(&mut self.current);
        let outgoing = read(&mut self.outgoing);
        let t = self.fade as f32 / self.length as f32;
        if self.fade < self.length {
            self.fade += 1;
            if self.fade == self.length {
                self.outgoing = None;
            }
        }
        if self.current.is_none() && self.outgoing.is_none() && control.playing.load(Ordering::Relaxed) {
            control.playing.store(false, Ordering::Release);
            self.fade = self.length;
        }
        let gain = MENU_SHARE * f32::from_bits(control.volume.load(Ordering::Relaxed));
        MenuFrame {
            sample: gain * (outgoing.sample * (1.0 - t) + incoming.sample * t),
            cover: gain * (outgoing.cover * (1.0 - t) + incoming.cover * t),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChannelCount, SampleRate};
    use std::{sync::Arc, time::Duration};

    fn cue(sample: i16, frames: usize) -> Pcm16 {
        Pcm16 {
            data: Arc::new(vec![sample; frames]),
            pos: 0,
            channels: ChannelCount::new(1).unwrap(),
            sample_rate: SampleRate::new(48_000).unwrap(),
            duration: Duration::from_secs_f64(frames as f64 / 48_000.0),
        }
    }

    #[test]
    fn spamming_cues_does_not_jump_or_overload_the_mix() {
        let control = MenuControl::default();
        let mut mix = MenuMix::new(48_000);
        let mut last = 0.9;
        let mut heard_latest = false;
        for frame in 0..3_000 {
            match frame {
                0 => control.play(cue(28_000, 1_200), 1.0),
                600 => control.play(cue(-28_000, 1_200), 1.0),
                650 => control.play(cue(28_000, 1_200), 1.0),
                700 => control.play(cue(-24_000, 1_200), 1.0),
                _ => {}
            }
            let sample = mix.frame(&control).over(0.9);
            assert!((sample - last).abs() < 0.004, "discontinuous sample at {frame}: {last} to {sample}");
            assert!(sample.abs() <= 1.0, "overload at {frame}: {sample}");
            if frame > 1_400 && sample < 0.0 {
                heard_latest = true;
            }
            last = sample;
        }
        assert!(heard_latest, "the latest cue was not lost during the fade");
        assert!(!control.active());
        assert!((last - 0.9).abs() < f32::EPSILON, "the game returns to full volume");
    }

    #[test]
    fn muting_drops_a_pending_cue_and_does_not_replay_it() {
        let control = MenuControl::default();
        let mut mix = MenuMix::new(44_100);
        control.play(cue(28_000, 1_200), 1.0);
        for _ in 0..500 {
            mix.frame(&control);
        }
        control.play(cue(-28_000, 1_200), 1.0);
        control.stop();
        for _ in 0..100 {
            assert!(mix.frame(&control).over(0.0).abs() < f32::EPSILON);
        }
        assert!(!control.active());
    }
}
