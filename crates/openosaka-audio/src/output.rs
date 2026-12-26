//! The output of an [`Audio`](crate::Audio) engine: a cpal stream that drains a rodio mixer, that can be paused and
//! that can be closed.
//!
//! The engine owns the stream so it can pause during silence and close the device after a longer idle period.
//! A new voice resumes the stream or reopens the device. Device selection tries the default configuration with
//! a buffer of about 50 ms, then the other supported configurations.
//!
//! Pausing the stream avoids mixing silence; closing it also stops backend wakeups. A game-paused voice keeps
//! its device. A backend that refuses to pause stays running until close and is not asked to pause again.
//! The runtime uses the next idle deadline to sleep the engine thread; menu cues can reopen the device.
//!
//! A pulled output ([`Live::pulled`]) has no device: its owner fills buffers from it, through the same mixing as the
//! stream's callback, so what it gives is what the device would have played.

use std::cell::{Cell, Ref, RefCell};
use std::num::NonZero;
use std::sync::Arc;

use crate::menu::{MenuControl, MenuMix};

use rodio::cpal::{
    self, BufferSize, Device, FromSample, I24, Sample, SampleFormat, Stream, StreamConfig, SupportedStreamConfig, U24,
    traits::{DeviceTrait, StreamTrait},
};
use rodio::mixer::{Mixer, MixerSource, mixer};
use rodio::stream::supported_output_configs;
use rodio::{ChannelCount, SampleRate};

/// The first attempt uses a buffer of about 50 ms, rounded to the nearest power of two.
/// Other configurations keep the device's default buffer.
const BUFFER_FRAMES_DIVISOR: u32 = 20;

/// What the engine asks of a running stream. The real one is the cpal stream; the tests' records the calls.
pub(crate) trait Transport {
    /// Starts or resumes the data callback.
    fn play(&self) -> Result<(), String>;
    /// Stops the data callback until the next [`Transport::play`]. A backend may refuse.
    fn pause(&self) -> Result<(), String>;
}

impl Transport for Stream {
    fn play(&self) -> Result<(), String> {
        StreamTrait::play(self).map_err(|error| error.to_string())
    }

    fn pause(&self) -> Result<(), String> {
        StreamTrait::pause(self).map_err(|error| error.to_string())
    }
}

/// The transport of [`Live::virtual_device`]: it answers every call and does nothing.
pub(crate) struct Virtual;

impl Transport for Virtual {
    fn play(&self) -> Result<(), String> {
        Ok(())
    }

    fn pause(&self) -> Result<(), String> {
        Ok(())
    }
}

/// Channels of the sound of a pulled engine ([`Audio::pull`](crate::Audio::pull)): stereo, like the sink of an
/// ordinary machine.
pub const PULLED_CHANNELS: u16 = 2;
/// Sample rate of the sound of a pulled engine: the rate of the game's decoded sounds.
pub const PULLED_RATE: u32 = 48_000;

/// Channels of a virtual output.
pub(crate) const VIRTUAL_CHANNELS: ChannelCount = ChannelCount::new(PULLED_CHANNELS).expect("nonzero channel count");
/// Sample rate of a virtual output.
const VIRTUAL_RATE: SampleRate = SampleRate::new(PULLED_RATE).expect("nonzero sample rate");

/// An opened device: the mixer that voices join, and the stream that plays it. Dropping it closes the device.
pub(crate) struct Live {
    mixer: Mixer,
    stream: Box<dyn Transport>,
    menu: Arc<MenuControl>,
    /// The end the owner of a pulled output reads; a device's stream holds its own.
    tap: Option<Tap>,
}

/// What fills the buffers of an output: the voices of the mixer with the menu's cue over them.
struct Tap {
    source: MixerSource,
    control: Arc<MenuControl>,
    menu: MenuMix,
    channels: u16,
}

impl Tap {
    fn new(source: MixerSource, control: Arc<MenuControl>, channels: u16, rate: u32) -> Self {
        Self { source, control, menu: MenuMix::new(rate), channels }
    }

    /// Fills `data` (whole frames) with the next samples; silence where nothing plays.
    fn fill<T: Sample + FromSample<f32>>(&mut self, data: &mut [T]) {
        let Self { source, control, menu, channels } = self;
        if menu.active(control) {
            for frame in data.chunks_mut(usize::from(*channels)) {
                let cue = menu.frame(control);
                for slot in frame {
                    *slot = T::from_sample(cue.over(source.next().unwrap_or(0.0)));
                }
            }
        } else {
            for slot in data {
                *slot = source.next().map_or(T::EQUILIBRIUM, T::from_sample);
            }
        }
    }
}

impl Live {
    /// A device over an already running `stream` that drains `mixer`.
    pub(crate) fn new(mixer: Mixer, stream: Box<dyn Transport>) -> Self {
        Self { mixer, stream, menu: Arc::default(), tap: None }
    }

    /// A device that is nowhere: it runs and pauses like one, but nothing drains its mixer.
    pub(crate) fn virtual_device() -> Self {
        let (mixer, _source) = mixer(VIRTUAL_CHANNELS, VIRTUAL_RATE);
        Self::new(mixer, Box::new(Virtual))
    }

    /// A device whose mixer its owner drains ([`Output::pull`]), in stereo at [`VIRTUAL_RATE`].
    fn pulled() -> Self {
        let (mixer, source) = mixer(VIRTUAL_CHANNELS, VIRTUAL_RATE);
        let menu: Arc<MenuControl> = Arc::default();
        let tap = Tap::new(source, Arc::clone(&menu), VIRTUAL_CHANNELS.get(), VIRTUAL_RATE.get());
        Self { mixer, stream: Box::new(Virtual), menu, tap: Some(tap) }
    }

    /// Opens `device`: its default configuration first, then every other it supports. The first error is returned
    /// when none opens.
    pub(crate) fn open(device: &Device) -> Result<Self, cpal::Error> {
        let default = device.default_output_config()?;
        let rate = default.sample_rate();
        let buffer = BufferSize::Fixed(nearest_power_of_two(rate / BUFFER_FRAMES_DIVISOR));
        let error = match Self::with_config(device, &default, buffer) {
            Ok(live) => return Ok(live),
            Err(error) => {
                tracing::debug!(target: "openosaka::audio", event = "audio.config_fallback", detail = %error, "Default audio configuration failed; trying supported configurations");
                error
            }
        };
        if let Ok(configs) = supported_output_configs(device) {
            for config in configs {
                if let Ok(live) = Self::with_config(device, &config, BufferSize::Default) {
                    tracing::debug!(target: "openosaka::audio", event = "audio.config_selected", fallback = true, "Fallback audio configuration selected");
                    return Ok(live);
                }
            }
        }
        Err(error)
    }

    fn with_config(
        device: &Device,
        config: &SupportedStreamConfig,
        buffer_size: BufferSize,
    ) -> Result<Self, cpal::Error> {
        let unsupported = |what: &'static str| cpal::Error::with_message(cpal::ErrorKind::UnsupportedConfig, what);
        let channels =
            NonZero::new(config.channels()).ok_or_else(|| unsupported("a configuration without channels"))?;
        let rate = NonZero::new(config.sample_rate()).ok_or_else(|| unsupported("a configuration without a rate"))?;
        let (mixer, source) = mixer(channels, rate);
        let stream_config =
            StreamConfig { channels: config.channels(), sample_rate: config.sample_rate(), buffer_size };
        let menu: Arc<MenuControl> = Arc::default();
        let tap = Tap::new(source, Arc::clone(&menu), stream_config.channels, stream_config.sample_rate);
        let stream = build(device, stream_config, config.sample_format(), tap)?;
        StreamTrait::play(&stream)?;
        Ok(Self { mixer, stream: Box::new(stream), menu, tap: None })
    }
}

/// How a closed output opens its device again, with the reason when it cannot.
pub(crate) type Reopen = Box<dyn Fn() -> Result<Live, String>>;

/// Where an output's device is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    /// The stream's callback runs.
    Running,
    /// The stream is paused; the device stays open.
    Paused,
    /// The backend refused to pause: it stays running, and is not asked again.
    Unpausable,
    /// The stream is dropped, so the audio client's threads are gone; the next voice opens the device again.
    Closed,
    /// The device could not be opened again: the output is silent, as one that was never opened.
    Failed,
}

/// An output device: the mixer that voices join, and the stream that plays it while it is open.
pub(crate) struct Output {
    /// `None` exactly while the state is `Closed` or `Failed`.
    live: RefCell<Option<Live>>,
    reopen: Reopen,
    state: Cell<State>,
    /// A failed resume was already printed: a voice that cannot be heard says so once.
    resume_failed: Cell<bool>,
}

impl Output {
    /// An output over an already running `live` device; `reopen` opens it again after a [`Output::close`].
    pub(crate) fn new(live: Live, reopen: Reopen) -> Self {
        Self {
            live: RefCell::new(Some(live)),
            reopen,
            state: Cell::new(State::Running),
            resume_failed: Cell::new(false),
        }
    }

    /// An output over no device: it runs, pauses and closes like one, but nothing drains its mixer.
    pub(crate) fn virtual_device() -> Self {
        Self::new(Live::virtual_device(), Box::new(|| Ok(Live::virtual_device())))
    }

    /// An output over no device that its owner drains with [`Output::pull`].
    pub(crate) fn pulled() -> Self {
        Self::new(Live::pulled(), Box::new(|| Ok(Live::pulled())))
    }

    /// Fills `samples` with the next ones of a pulled output; silence for any other, and while it is closed.
    pub(crate) fn pull(&self, samples: &mut [f32]) {
        match self.live.borrow_mut().as_mut().and_then(|live| live.tap.as_mut()) {
            Some(tap) => tap.fill(samples),
            None => samples.fill(0.0),
        }
    }

    /// The mixer voices join; `None` while the device is closed or lost.
    pub(crate) fn mixer(&self) -> Option<Mixer> {
        self.live.borrow().as_ref().map(|live| live.mixer.clone())
    }

    /// The current device's menu mailbox. Reopening creates a new one with no waiting cues.
    pub(crate) fn menu(&self) -> Option<Ref<'_, MenuControl>> {
        Ref::filter_map(self.live.borrow(), |live| live.as_ref().map(|live| live.menu.as_ref())).ok()
    }

    /// Where the device is.
    pub(crate) fn state(&self) -> State {
        self.state.get()
    }

    /// Whether the stream's callback runs.
    pub(crate) fn running(&self) -> bool {
        matches!(self.state.get(), State::Running | State::Unpausable)
    }

    /// Makes the device ready for a voice: a paused stream resumes and a closed device opens again. Returns whether
    /// there is a mixer to join afterwards: false once the device could not be opened again, which is printed once
    /// and keeps the output silent (like one that was never opened) until the engine opens a new one. A failed resume
    /// of a paused stream is printed once, and the next call tries again.
    pub(crate) fn resume(&self) -> bool {
        match self.state.get() {
            State::Running | State::Unpausable => true,
            State::Failed => false,
            State::Paused => {
                let live = self.live.borrow();
                let Some(live) = live.as_ref() else { return false };
                match live.stream.play() {
                    Ok(()) => {
                        self.resume_failed.set(false);
                        self.state.set(State::Running);
                        true
                    }
                    Err(error) => {
                        if !self.resume_failed.replace(true) {
                            tracing::debug!(target: "openosaka::audio", event = "audio.resume_failed", "Audio stream could not be resumed");
                            tracing::warn!(target: "openosaka::audio", event = "audio.warning", detail = %format_args!("audio: the output stream could not be resumed: {error}"));
                        }
                        false
                    }
                }
            }
            State::Closed => match (self.reopen)() {
                Ok(live) => {
                    *self.live.borrow_mut() = Some(live);
                    self.resume_failed.set(false);
                    self.state.set(State::Running);
                    true
                }
                Err(error) => {
                    tracing::debug!(target: "openosaka::audio", event = "audio.reopen_failed", "Audio output could not be reopened");
                    tracing::warn!(target: "openosaka::audio", event = "audio.warning", detail = %format_args!("audio: the output device could not be opened again, the game stays silent: {error}"));
                    self.state.set(State::Failed);
                    false
                }
            },
        }
    }

    /// Pauses a running stream. A backend that refuses is left running, and not asked again.
    pub(crate) fn pause(&self) {
        if self.state.get() != State::Running {
            return;
        }
        let live = self.live.borrow();
        let Some(live) = live.as_ref() else { return };
        match live.stream.pause() {
            Ok(()) => self.state.set(State::Paused),
            Err(error) => {
                tracing::debug!(target: "openosaka::audio", event = "audio.pause_failed", "Audio stream cannot be paused");
                tracing::warn!(target: "openosaka::audio", event = "audio.warning", detail = %format_args!("audio: the output stream cannot be paused, it keeps running: {error}"));
                self.state.set(State::Unpausable);
            }
        }
    }

    /// Drops the stream, running or paused: the device is closed until the next [`Output::resume`]. Voices that still
    /// play on it end with it, so the caller closes only an output with none.
    pub(crate) fn close(&self) {
        if matches!(self.state.get(), State::Closed | State::Failed) {
            return;
        }
        drop(self.live.borrow_mut().take());
        self.state.set(State::Closed);
    }
}

/// The power of two nearest to `n` (the lower one on a tie); 1 for 0 and 1.
fn nearest_power_of_two(n: u32) -> u32 {
    if n <= 1 {
        return 1;
    }
    let next = n.next_power_of_two();
    let previous = next >> 1;
    if n - previous <= next - n { previous } else { next }
}

/// The stream of `tap` in the device's sample format: the callback fills every sample from it.
fn build(device: &Device, config: StreamConfig, format: SampleFormat, tap: Tap) -> Result<Stream, cpal::Error> {
    fn drain<T: Sample + FromSample<f32>>(
        mut tap: Tap,
    ) -> impl FnMut(&mut [T], &cpal::OutputCallbackInfo) + Send + 'static {
        move |data, _| tap.fill(data)
    }
    let on_error = |error: cpal::Error| {
        // Runs on the audio thread, which must not wait for the capture's lock or file: the target is no capture part.
        tracing::warn!(target: "openosaka::stream", detail = %format_args!("audio: stream error: {error}"));
    };
    macro_rules! stream_of {
        ($($format:ident => $sample:ty),+ $(,)?) => {
            match format {
                $(SampleFormat::$format => {
                    device.build_output_stream::<$sample, _, _>(
                    config,
                    drain::<$sample>(tap),
                    on_error,
                    None,
                )
                })+
                other => Err(cpal::Error::with_message(
                    cpal::ErrorKind::UnsupportedConfig,
                    format!("the sample format {other:?} is not supported"),
                )),
            }
        };
    }
    stream_of!(
        F32 => f32, F64 => f64, I8 => i8, I16 => i16, I24 => I24, I32 => i32, I64 => i64,
        U8 => u8, U16 => u16, U24 => U24, U32 => u32, U64 => u64,
    )
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc};

    use super::*;

    type Calls = Rc<RefCell<Vec<&'static str>>>;

    /// A transport that records the calls it gets (and its drop, the close) and refuses what it is told to.
    struct Fake {
        calls: Calls,
        refuse_pause: bool,
        play_failures: Cell<u32>,
    }

    impl Transport for Fake {
        fn play(&self) -> Result<(), String> {
            self.calls.borrow_mut().push("play");
            if self.play_failures.get() > 0 {
                self.play_failures.set(self.play_failures.get() - 1);
                return Err("the server is gone".to_owned());
            }
            Ok(())
        }

        fn pause(&self) -> Result<(), String> {
            self.calls.borrow_mut().push("pause");
            if self.refuse_pause { Err("cork refused".to_owned()) } else { Ok(()) }
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            self.calls.borrow_mut().push("close");
        }
    }

    fn fake_live(calls: &Calls, refuse_pause: bool, play_failures: u32) -> Live {
        let fake = Fake { calls: Rc::clone(calls), refuse_pause, play_failures: Cell::new(play_failures) };
        let (mixer, _source) = mixer(VIRTUAL_CHANNELS, VIRTUAL_RATE);
        Live::new(mixer, Box::new(fake))
    }

    /// An output whose device is the fake; it opens again as the fake, or not at all when `reopen_fails`.
    fn output(refuse_pause: bool, play_failures: u32, reopen_fails: bool) -> (Output, Calls) {
        let calls: Calls = Rc::new(RefCell::new(Vec::new()));
        let again = Rc::clone(&calls);
        let reopen: Reopen = Box::new(move || {
            again.borrow_mut().push("open");
            if reopen_fails { Err("no device".to_owned()) } else { Ok(fake_live(&again, false, 0)) }
        });
        (Output::new(fake_live(&calls, refuse_pause, play_failures), reopen), calls)
    }

    #[test]
    fn a_paused_stream_is_resumed_by_the_next_voice_and_not_before() {
        let (output, calls) = output(false, 0, false);
        assert!(output.running());
        assert!(output.resume());
        output.pause();
        output.pause();
        assert!(!output.running());
        assert!(output.resume());
        assert!(output.resume());
        assert!(output.running());
        assert_eq!(*calls.borrow(), ["pause", "play"], "a call only where the state changes");
    }

    #[test]
    fn a_backend_that_refuses_to_pause_keeps_the_stream_running_and_is_not_asked_again() {
        let (output, calls) = output(true, 0, false);
        output.pause();
        output.pause();
        assert!(output.running(), "the voices that follow must play");
        assert_eq!(*calls.borrow(), ["pause"]);
    }

    #[test]
    fn a_resume_that_fails_is_tried_again_by_the_next_voice() {
        let (output, calls) = output(false, 1, false);
        output.pause();
        assert!(!output.resume(), "a voice must not join a stopped stream");
        assert_eq!(output.state(), State::Paused, "the stream did not start");
        assert!(output.resume());
        assert!(!output.resume_failed.get());
        assert!(output.running());
        assert_eq!(*calls.borrow(), ["pause", "play", "play"]);
    }

    #[test]
    fn a_closed_output_opens_its_device_again_for_the_next_voice_and_not_before() {
        let (output, calls) = output(false, 0, false);
        output.pause();
        output.close();
        output.close();
        assert_eq!(output.state(), State::Closed);
        assert!(!output.running());
        assert!(output.mixer().is_none(), "no voice can join a closed device");
        assert_eq!(*calls.borrow(), ["pause", "close"], "the stream is dropped once");
        assert!(output.resume());
        assert!(output.running() && output.mixer().is_some());
        assert_eq!(*calls.borrow(), ["pause", "close", "open"]);
    }

    #[test]
    fn a_running_stream_can_be_closed_without_pausing_it_first() {
        let (output, calls) = output(true, 0, false);
        output.pause();
        output.close();
        assert_eq!(*calls.borrow(), ["pause", "close"], "a backend that cannot pause can still be closed");
    }

    #[test]
    fn a_device_that_cannot_be_opened_again_leaves_the_output_silent_and_is_not_asked_again() {
        let (output, calls) = output(false, 0, true);
        output.close();
        assert!(!output.resume(), "there is nothing to play on");
        assert_eq!(output.state(), State::Failed);
        assert!(!output.resume());
        output.close();
        output.pause();
        assert!(output.mixer().is_none() && !output.running());
        assert_eq!(*calls.borrow(), ["close", "open"], "one attempt");
    }
}
