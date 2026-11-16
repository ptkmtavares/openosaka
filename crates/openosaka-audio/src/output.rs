//! The output of an [`Audio`](crate::Audio) engine: a cpal stream that drains a rodio mixer, and that can be paused.
//!
//! It is built here and not by rodio's `MixerDeviceSink`, whose stream is private: an engine with sound on and nothing
//! playing would otherwise keep its stream running, and the audio stack wakes about 120 times a second to play silence
//! (measured with `openosaka debug power --threads`). A paused stream costs nothing; it is resumed by the next voice.
//! The configuration follows what the sink did: the device's default configuration with a buffer of about 50 ms, then
//! every other configuration it supports.

use std::cell::Cell;
use std::num::NonZero;

use rodio::cpal::{
    self, BufferSize, Device, FromSample, I24, Sample, SampleFormat, Stream, StreamConfig, SupportedStreamConfig, U24,
    traits::{DeviceTrait, StreamTrait},
};
use rodio::mixer::{Mixer, MixerSource, mixer};
use rodio::stream::supported_output_configs;
use rodio::{ChannelCount, SampleRate};

/// The first attempt's buffer is the sample rate over this many, rounded to the nearest power of two: about 50 ms of
/// audio, what rodio's sink asks for and no device of the tested ones underruns on. The other configurations keep the
/// device's own default buffer.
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

/// Whether the stream's callback runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Running,
    Paused,
    /// The backend refused to pause: it stays running, and is not asked again.
    Unpausable,
}

/// The transport of [`Output::virtual_device`]: it answers every call and does nothing.
struct Virtual;

impl Transport for Virtual {
    fn play(&self) -> Result<(), String> {
        Ok(())
    }

    fn pause(&self) -> Result<(), String> {
        Ok(())
    }
}

/// Channels of a virtual output: stereo, like the sink of an ordinary machine.
const VIRTUAL_CHANNELS: ChannelCount = ChannelCount::MIN.saturating_add(1);
/// Sample rate of a virtual output (the rate the game's cues are mixed for on most devices).
const VIRTUAL_RATE: SampleRate = SampleRate::MIN.saturating_add(47_999);

/// An open output device: the mixer that voices join, and the stream that plays it.
pub(crate) struct Output {
    mixer: Mixer,
    stream: Box<dyn Transport>,
    state: Cell<State>,
    /// A failed resume was already printed: a voice that cannot be heard says so once.
    resume_failed: Cell<bool>,
}

impl Output {
    /// An output over an already running `stream` that drains `mixer`.
    pub(crate) fn new(mixer: Mixer, stream: Box<dyn Transport>) -> Self {
        Self { mixer, stream, state: Cell::new(State::Running), resume_failed: Cell::new(false) }
    }

    /// An output over no device: it runs and pauses like one, but nothing drains its mixer.
    pub(crate) fn virtual_device() -> Self {
        let (mixer, _source) = mixer(VIRTUAL_CHANNELS, VIRTUAL_RATE);
        Self::new(mixer, Box::new(Virtual))
    }

    /// Opens `device`: its default configuration first, then every other it supports. The first error is returned
    /// when none opens.
    pub(crate) fn open(device: &Device) -> Result<Self, cpal::Error> {
        let default = device.default_output_config()?;
        let rate = default.sample_rate();
        let buffer = BufferSize::Fixed(nearest_power_of_two(rate / BUFFER_FRAMES_DIVISOR));
        let error = match Self::with_config(device, &default, buffer) {
            Ok(output) => return Ok(output),
            Err(error) => error,
        };
        if let Ok(configs) = supported_output_configs(device) {
            for config in configs {
                if let Ok(output) = Self::with_config(device, &config, BufferSize::Default) {
                    return Ok(output);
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
        let stream = build(device, stream_config, config.sample_format(), source)?;
        StreamTrait::play(&stream)?;
        Ok(Self::new(mixer, Box::new(stream)))
    }

    /// The mixer voices join.
    pub(crate) fn mixer(&self) -> &Mixer {
        &self.mixer
    }

    /// Whether the stream's callback runs.
    pub(crate) fn running(&self) -> bool {
        self.state.get() != State::Paused
    }

    /// Resumes a paused stream. A failure is printed once: the voices that follow cannot be heard, and the next call
    /// tries again.
    pub(crate) fn resume(&self) {
        if self.state.get() != State::Paused {
            return;
        }
        match self.stream.play() {
            Ok(()) => self.state.set(State::Running),
            Err(error) => {
                if !self.resume_failed.replace(true) {
                    eprintln!("audio: the output stream could not be resumed: {error}");
                }
            }
        }
    }

    /// Pauses a running stream. A backend that refuses is left running, and not asked again.
    pub(crate) fn pause(&self) {
        if self.state.get() != State::Running {
            return;
        }
        match self.stream.pause() {
            Ok(()) => self.state.set(State::Paused),
            Err(error) => {
                eprintln!("audio: the output stream cannot be paused, it keeps running: {error}");
                self.state.set(State::Unpausable);
            }
        }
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

/// The stream of `source` in the device's sample format: the callback fills every sample from the mixer and plays
/// silence where it has none.
fn build(
    device: &Device,
    config: StreamConfig,
    format: SampleFormat,
    source: MixerSource,
) -> Result<Stream, cpal::Error> {
    fn drain<T: Sample + FromSample<f32>>(
        mut source: MixerSource,
    ) -> impl FnMut(&mut [T], &cpal::OutputCallbackInfo) + Send + 'static {
        move |data, _| {
            for slot in data {
                *slot = source.next().map_or(T::EQUILIBRIUM, T::from_sample);
            }
        }
    }
    let on_error = |error: cpal::Error| eprintln!("audio stream error: {error}");
    macro_rules! stream_of {
        ($($format:ident => $sample:ty),+ $(,)?) => {
            match format {
                $(SampleFormat::$format => {
                    device.build_output_stream::<$sample, _, _>(config, drain::<$sample>(source), on_error, None)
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

    /// A transport that records the calls it gets and refuses what it is told to.
    struct Fake {
        calls: Rc<RefCell<Vec<&'static str>>>,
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

    fn output(refuse_pause: bool, play_failures: u32) -> (Output, Rc<RefCell<Vec<&'static str>>>) {
        let calls = Rc::new(RefCell::new(Vec::new()));
        let fake = Fake { calls: Rc::clone(&calls), refuse_pause, play_failures: Cell::new(play_failures) };
        let (mixer, _source) = mixer(VIRTUAL_CHANNELS, VIRTUAL_RATE);
        (Output::new(mixer, Box::new(fake)), calls)
    }

    #[test]
    fn a_paused_stream_is_resumed_by_the_next_voice_and_not_before() {
        let (output, calls) = output(false, 0);
        assert!(output.running());
        output.resume();
        output.pause();
        output.pause();
        assert!(!output.running());
        output.resume();
        output.resume();
        assert!(output.running());
        assert_eq!(*calls.borrow(), ["pause", "play"], "a call only where the state changes");
    }

    #[test]
    fn a_backend_that_refuses_to_pause_keeps_the_stream_running_and_is_not_asked_again() {
        let (output, calls) = output(true, 0);
        output.pause();
        output.pause();
        assert!(output.running(), "the voices that follow must play");
        assert_eq!(*calls.borrow(), ["pause"]);
    }

    #[test]
    fn a_resume_that_fails_is_tried_again_by_the_next_voice() {
        let (output, calls) = output(false, 1);
        output.pause();
        output.resume();
        assert!(!output.running(), "the stream did not start");
        output.resume();
        assert!(output.running());
        assert_eq!(*calls.borrow(), ["pause", "play", "play"]);
    }
}
