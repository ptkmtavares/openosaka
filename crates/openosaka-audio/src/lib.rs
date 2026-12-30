//! Content sound members and PCM playback, independent of simulation and render.
//!
//! The `content` module loads members, `pcm` holds them as playable sources, `output` manages the device, `voice`
//! tracks playback, and `pulse` resolves the Linux PulseAudio server. The engine is defined here.
//! Depends only on `openosaka-content` (plus rodio/cpal, and x11rb for the X11 PulseAudio lookup); must not depend on
//! `openosaka-import`, `openosaka-sim`, `openosaka-scene`, `openosaka-render` or `openosaka-runtime`.
//!
//! An engine plays through an output device, or is pulled ([`Audio::pulled`]): the caller takes its sound a buffer at
//! a time with [`Audio::pull`], and the engine's clock ([`Audio::now`]) is the sound taken so far, so a recording is
//! the same whether it is made faster or slower than real time.
//!
//! Source facts: `PlayCue` plays a sound00 member by key and
//! misses silently on an unknown key; `PlayMusic` plays ED_MIX_MASTER once; `StopAll`
//! stops everything; SoundMode off drops every play request but assets still load. The ending track is 131 s of
//! stereo PCM (24 MiB), so it is not loaded with the cues: [`Audio::load_music`] decodes it on its own thread when
//! the ending starts, [`Audio::play_music`] takes the result and [`Audio::unload_music`] frees it.
mod content;
mod fade;
mod menu;
mod output;
mod pcm;
#[cfg(target_os = "linux")]
mod pulse;
mod voice;
#[cfg(target_os = "linux")]
pub use pulse::export_pulse_server;

use std::cell::{Cell, RefCell};

pub use content::{MusicSource, load_content_members};
use openosaka_content::{ContentError, MUSIC_MEMBER, Member, cue_member};
pub use output::{PULLED_CHANNELS, PULLED_RATE};

use fade::Fading;
use output::{Live, Output, State};
pub(crate) use pcm::{I16_FULL_SCALE, Pcm16, require_cues, validate_member};
use pcm::{Looping, prepare, prepare_all};
use rodio::{Player, Source};
use std::sync::atomic::Ordering;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use voice::{Track, Voice, VoiceRole};

/// The clock of a pulled engine: where it started and how many frames were taken since.
struct Pulled {
    start: Instant,
    frames: Cell<u64>,
}

/// Failure to load playable audio or open an output device.
#[derive(Debug)]
pub enum AudioError {
    /// Imported sound content could not be read or decoded.
    Content(ContentError),
    /// A decoded member has no channels, rate, or samples.
    InvalidMember {
        /// Name of the invalid member.
        name: String,
        /// Number of interleaved channels.
        channels: u16,
        /// Sample rate in Hz.
        sample_rate: u32,
        /// Number of interleaved samples.
        samples: usize,
    },
    /// A cue or music member required by the source tables is absent.
    MissingMember(&'static str),
    /// No output device could be opened.
    Device,
}

impl std::fmt::Display for AudioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Content(error) => error.fmt(f),
            Self::InvalidMember { name, channels, sample_rate, samples } => write!(
                f,
                "audio member {name}: channels={channels} sample_rate={sample_rate} samples={samples} must be nonzero"
            ),
            Self::MissingMember(name) => write!(f, "audio member {name} required by the source cue table is absent"),
            Self::Device => f.write_str("no audio output could be opened"),
        }
    }
}

impl std::error::Error for AudioError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Content(error) => Some(error),
            _ => None,
        }
    }
}

impl From<ContentError> for AudioError {
    fn from(error: ContentError) -> Self {
        Self::Content(error)
    }
}

/// A join of the ending-track decode that waits longer than this at `PlayMusic` is printed to stderr: the decode
/// (about 250 ms) starts at `Download`, 1261 updates earlier, so a wait means the run is fast-forwarded. Our
/// diagnostic threshold, not a source value.
const MUSIC_WAIT_REPORT: Duration = Duration::from_millis(50);

/// Pause an idle stream after a short silence to avoid mixing silence between bursts of cues.
const AUDIO_IDLE_PAUSE: Duration = Duration::from_secs(3);

/// Close an idle device after a longer silence to stop backend wakeups.
const AUDIO_IDLE_CLOSE: Duration = Duration::from_secs(30);

/// How often [`Audio::idle`] asks to be called again while a voice plays: the end of a voice is found by looking, and
/// the voices that play while the game is paused (a menu cue) are a fraction of a second to a few seconds long.
const VOICE_POLL: Duration = Duration::from_millis(500);

/// Maximum simultaneous add-on one-shots, independent of stock voices.
const MAX_MOD_EFFECT_VOICES: usize = 4;

/// What a new voice does to voices already playing. The source behavior is an
/// UNRESOLVED question: LIKELY primary-segment replacement (DirectMusic docs,
/// not observed), overlap unproven. There is deliberately no `Default`; the
/// caller must choose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoicePolicy {
    /// A new stock cue or music stops every stock voice that is still playing.
    ReplacePrimary,
    /// New voices mix over those already playing.
    Parallel,
}

/// Prunes finished voices and replaces primary voices unless they are exempt.
fn make_room<V>(policy: VoicePolicy, voices: &mut Vec<V>, finished: impl Fn(&V) -> bool, exempt: impl Fn(&V) -> bool) {
    voices.retain(|voice| !finished(voice) && (policy == VoicePolicy::Parallel || exempt(voice)));
}

/// Audio playback engine: prepared PCM buffers and the voices playing them; silent when disabled.
pub struct Audio {
    /// Policy for replacing or mixing stock voices.
    policy: VoicePolicy,
    /// Cue PCM taken at `open`, plus the music while it is loaded; voices clone these at cursor 0.
    buffers: Vec<(String, Pcm16)>,
    /// The decode of the ending track while it runs (see [`Audio::load_music`]).
    decoding: Option<JoinHandle<Result<Member, AudioError>>>,
    /// Master gain applied to new and existing voices.
    volume: f32,
    /// Silenced by the frontend (see [`Audio::set_muted`]): no voice plays, and none starts.
    muted: Cell<bool>,
    /// Whether game voices are held for a pause.
    paused: Cell<bool>,
    /// The newest stock voice is a menu cue: the pause request following it must not silence it.
    last_is_cue: Cell<bool>,
    /// `Some` while a device was opened (and not lost); dropping it ends all playback.
    output: Option<Output>,
    /// `Some` for an engine whose sound the caller takes ([`Audio::pulled`]): it opens no device.
    pulled: Option<Pulled>,
    /// The output device the player chose (`audio.device`: a name, or part of one); `None` is the system's default.
    /// The device that opens is this one when it is there, and the search of [`find_live`] otherwise.
    device: Option<String>,
    /// When the engine last found nothing playing, while it still finds nothing: the stream pauses
    /// [`AUDIO_IDLE_PAUSE`] after it and the device closes [`AUDIO_IDLE_CLOSE`] after it. `None` while a voice plays.
    idle_since: Cell<Option<Instant>>,
    /// The frontend expects a cue at any moment (see [`Audio::expect_cue`]).
    cue_expected: Cell<bool>,
    /// Dropping a `Player` stops its sound.
    voices: RefCell<Vec<Voice>>,
    /// The music a muted engine would be playing: its tracks go on in time, and the engine starts them again at the
    /// position they reached when it is unmuted (see [`Audio::set_muted`]).
    silent: RefCell<Vec<Track>>,
}

/// An output device a player can choose, as [`output_devices`] lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputDevice {
    /// Its name, as the system calls it: what `audio.device` holds to choose it.
    pub name: String,
    /// Whether it is the system's default output.
    pub default: bool,
}

/// The output devices of this machine, for a player to choose from: those of the first audio system that has any (the
/// one the game plays through; Linux lists PulseAudio, which PipeWire also serves, before the raw ALSA devices),
/// without the placeholder `null` devices. The default one is marked.
pub fn output_devices() -> Vec<OutputDevice> {
    use rodio::cpal::traits::{DeviceTrait, HostTrait};
    for &id in rodio::cpal::ALL_HOSTS {
        let Ok(host) = rodio::cpal::host_from_id(id) else { continue };
        let default = host.default_output_device().and_then(|device| device.id().ok());
        let mut devices: Vec<OutputDevice> = Vec::new();
        for device in host.output_devices().into_iter().flatten() {
            let Some(description) = device.description().ok().filter(|desc| desc.driver() != Some("null")) else {
                continue;
            };
            // Two devices of one name could not be told apart by it: the first stands for both.
            if devices.iter().any(|listed| listed.name == description.name()) {
                continue;
            }
            let is_default = default.is_some() && device.id().ok() == default;
            devices.push(OutputDevice { name: description.name().to_owned(), default: is_default });
        }
        if !devices.is_empty() {
            return devices;
        }
    }
    Vec::new()
}

/// Opens the device `text` names, with its `system / device` name, or says why it cannot. `text` is the name of a
/// device, or a part of it without regard to case when no device has that name; the first audio system that has such a
/// device is the one used.
fn open_chosen(text: &str) -> Result<(Live, String), String> {
    use rodio::cpal::traits::{DeviceTrait, HostTrait};
    let needle = text.to_lowercase();
    for &id in rodio::cpal::ALL_HOSTS {
        let Ok(host) = rodio::cpal::host_from_id(id) else { continue };
        let named: Vec<(String, rodio::cpal::Device)> = host
            .output_devices()
            .into_iter()
            .flatten()
            .filter_map(|device| Some((device.description().ok()?.name().to_owned(), device)))
            .collect();
        let found = named
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(text))
            .or_else(|| named.iter().find(|(name, _)| name.to_lowercase().contains(&needle)));
        if let Some((name, device)) = found {
            let live = Live::open(device).map_err(|error| format!("could not be opened: {error}"))?;
            return Ok((live, format!("{} / {name}", id.name())));
        }
    }
    Err("is not connected".to_owned())
}

/// Opens the output device the player chose (`preference`, a device name) when it works, else the first
/// working one: each audio system in cpal's order (Linux: PulseAudio, then ALSA), its default device first and then
/// the others. Every failed attempt is given to `note` (a line without line ending) so a silent machine can be
/// diagnosed. Returns the device and its `system / device` name.
fn find_live(preference: Option<&str>, note: &mut impl FnMut(String)) -> Result<(Live, String), AudioError> {
    use rodio::cpal::traits::{DeviceTrait, HostTrait};
    if let Some(text) = preference {
        match open_chosen(text) {
            Ok(found) => return Ok(found),
            Err(why) => note(format!("audio: the chosen device `{text}` {why}; using another")),
        }
    }
    let mut fallback = preference.is_some();
    for &id in rodio::cpal::ALL_HOSTS {
        let system = id.name();
        let host = match rodio::cpal::host_from_id(id) {
            Ok(host) => host,
            Err(error) => {
                tracing::debug!(target: "openosaka::audio", event = "audio.backend_unavailable", backend = system, stage = "host", "Audio backend unavailable");
                fallback = true;
                note(format!("audio: {system} unavailable: {error}"));
                continue;
            }
        };
        let default = host.default_output_device();
        let default_id = default.as_ref().and_then(|device| device.id().ok());
        let others = host
            .output_devices()
            .into_iter()
            .flatten()
            .filter(|device| default_id.is_none() || device.id().ok() != default_id)
            .filter(|device| device.description().is_ok_and(|desc| desc.driver() != Some("null")));
        let mut tried = false;
        for device in default.into_iter().chain(others) {
            tried = true;
            let name =
                device.description().map(|desc| desc.name().to_owned()).unwrap_or_else(|_| "unnamed device".to_owned());
            match Live::open(&device) {
                Ok(live) => {
                    tracing::debug!(target: "openosaka::audio", event = "audio.selected", backend = system, fallback, "Audio backend selected");
                    return Ok((live, format!("{system} / {name}")));
                }
                Err(error) => {
                    tracing::debug!(target: "openosaka::audio", event = "audio.device_failed", backend = system, stage = "open", "Audio output could not be opened");
                    fallback = true;
                    note(format!("audio: {system} / {name} failed: {error}"));
                }
            }
        }
        if !tried {
            tracing::debug!(target: "openosaka::audio", event = "audio.backend_unavailable", backend = system, stage = "device", "Audio backend has no output device");
            fallback = true;
            note(format!("audio: {system} has no output device"));
        }
    }
    tracing::debug!(target: "openosaka::audio", event = "audio.failed", "No audio output could be opened");
    Err(AudioError::Device)
}

/// [`find_live`] as an output that opens the same way again after it was closed.
fn find_output(preference: Option<&str>, note: &mut impl FnMut(String)) -> Result<(Output, String), AudioError> {
    let (live, name) = find_live(preference, note)?;
    let preference = preference.map(str::to_owned);
    Ok((Output::new(live, Box::new(move || reopen_device(preference.as_deref()))), name))
}

/// Opens the device again for an output that closed it: the search of [`Audio::open_on`], quietly. The reason is the
/// attempts that failed.
fn reopen_device(preference: Option<&str>) -> Result<Live, String> {
    let mut attempts = Vec::new();
    find_live(preference, &mut |line| attempts.push(line)).map(|(live, _)| live).map_err(|_| {
        let reasons: Vec<&str> = attempts.iter().map(|line| line.strip_prefix("audio: ").unwrap_or(line)).collect();
        reasons.join("; ")
    })
}

/// [`find_output`] for playback: every failed attempt and the device that works are printed to stderr.
fn open_device(preference: Option<&str>) -> Result<Output, AudioError> {
    let (output, name) = find_output(preference, &mut |line| {
        tracing::warn!(target: "openosaka::audio", event = "audio.warning", detail = %format_args!("{line}"));
    })?;
    // The device's name is a status for the terminal only; the capture records the backend of `audio.selected`.
    eprintln!("audio: playing through {name}");
    Ok(output)
}

/// Why no audio output could be opened: the attempts that failed, in the order they were tried.
#[derive(Debug)]
pub struct ProbeError {
    /// One line per failed attempt (`audio: <system> / <device> failed: <why>`).
    pub attempts: Vec<String>,
}

impl std::fmt::Display for ProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for attempt in &self.attempts {
            write!(f, "{attempt}; ")?;
        }
        std::fmt::Display::fmt(&AudioError::Device, f)
    }
}

impl std::error::Error for ProbeError {}

/// Opens the output device the way [`Audio::open`] does, without printing, and closes it again. Returns the
/// `system / device` name that works; the error lists every attempt that failed.
pub fn probe_output() -> Result<String, ProbeError> {
    let mut attempts = Vec::new();
    match find_output(None, &mut |line| attempts.push(line)) {
        Ok((_stream, name)) => Ok(name),
        Err(_) => Err(ProbeError { attempts }),
    }
}

/// Nanoseconds in a second, for turning a position into a sample count.
const NANOS_PER_SECOND: u128 = 1_000_000_000;

/// Largest volume percentage; 100 percent is unity gain.
const MAX_VOLUME_PERCENT: u8 = 100;
fn percent_to_gain(percent: u8) -> f32 {
    f32::from(percent.min(MAX_VOLUME_PERCENT)) / f32::from(MAX_VOLUME_PERCENT)
}

impl Audio {
    /// `members` must contain every cue member; [`MUSIC_MEMBER`] is optional here (see [`Audio::load_music`]). When
    /// `enabled` the first working output device is opened and failure is an error; when disabled no device is
    /// touched. `volume_percent` (clamped to 100) is a modern master gain, not a proved original curve.
    pub fn open(
        enabled: bool,
        volume_percent: u8,
        policy: VoicePolicy,
        members: Vec<Member>,
    ) -> Result<Self, AudioError> {
        Self::open_on(None, enabled, volume_percent, policy, members)
    }

    /// [`Audio::open`] on the output device `device` names (see [`OutputDevice::name`]; `None` is the system's default).
    /// A device that is not there or does not open is said on stderr and the search of `open` takes its place.
    pub fn open_on(
        device: Option<&str>,
        enabled: bool,
        volume_percent: u8,
        policy: VoicePolicy,
        members: Vec<Member>,
    ) -> Result<Self, AudioError> {
        let buffers = prepare_all(members)?;
        let output = if enabled { Some(open_device(device)?) } else { None };
        let mut audio = Self::with_output(buffers, volume_percent, policy, output);
        audio.device = device.map(str::to_owned);
        Ok(audio)
    }

    /// An engine whose sound the caller takes with [`Audio::pull`] instead of a device playing it, for recordings.
    /// Its clock is [`Audio::now`], and its output never pauses or closes. `members` is as for [`Audio::open`]; when
    /// not `enabled` it gives silence until [`Audio::set_enabled`] turns sound on.
    ///
    /// # Errors
    ///
    /// A member is invalid or a cue is missing.
    pub fn pulled(
        enabled: bool,
        volume_percent: u8,
        policy: VoicePolicy,
        members: Vec<Member>,
    ) -> Result<Self, AudioError> {
        let buffers = prepare_all(members)?;
        let mut audio = Self::with_output(buffers, volume_percent, policy, enabled.then(Output::pulled));
        audio.pulled = Some(Pulled { start: Instant::now(), frames: Cell::new(0) });
        Ok(audio)
    }

    /// The time the engine is at: the clock of the machine, or, for a pulled engine, the moment it was made plus the
    /// sound taken from it. Every `now` this engine is given should be this.
    pub fn now(&self) -> Instant {
        self.pulled.as_ref().map_or_else(Instant::now, |pulled| {
            let nanos = u128::from(pulled.frames.get()) * NANOS_PER_SECOND / u128::from(PULLED_RATE);
            pulled.start + Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX))
        })
    }

    /// Fills `samples`, whole frames of [`PULLED_CHANNELS`] interleaved channels at [`PULLED_RATE`], with what a
    /// pulled engine plays next, and moves its clock on by them. A voice started since the last call is heard from
    /// the first frame. An engine over a device gives silence.
    pub fn pull(&self, samples: &mut [f32]) {
        debug_assert_eq!(samples.len() % usize::from(PULLED_CHANNELS), 0, "whole frames only");
        match &self.output {
            Some(output) => output.pull(samples),
            None => samples.fill(0.0),
        }
        if let Some(pulled) = &self.pulled {
            let frames = (samples.len() / usize::from(PULLED_CHANNELS)) as u64;
            pulled.frames.set(pulled.frames.get() + frames);
        }
    }

    /// An enabled engine over a virtual output: it is audible like one over a device, but no device is touched and
    /// nothing drains its mixer, so a voice never ends by itself ([`Audio::stop_all`] ends it). For tests of what
    /// drives an engine; `members` is as for [`Audio::open`].
    #[doc(hidden)]
    pub fn open_virtual(volume_percent: u8, policy: VoicePolicy, members: Vec<Member>) -> Result<Self, AudioError> {
        let buffers = prepare_all(members)?;
        Ok(Self::with_output(buffers, volume_percent, policy, Some(Output::virtual_device())))
    }

    fn with_output(
        buffers: Vec<(String, Pcm16)>,
        volume_percent: u8,
        policy: VoicePolicy,
        output: Option<Output>,
    ) -> Self {
        Self {
            policy,
            buffers,
            decoding: None,
            volume: percent_to_gain(volume_percent),
            muted: Cell::new(false),
            paused: Cell::new(false),
            last_is_cue: Cell::new(false),
            output,
            pulled: None,
            device: None,
            idle_since: Cell::new(None),
            cue_expected: Cell::new(false),
            voices: RefCell::new(Vec::new()),
            silent: RefCell::new(Vec::new()),
        }
    }

    /// The output while it can still play: not one that could not be opened again.
    fn device(&self) -> Option<&Output> {
        self.output.as_ref().filter(|output| output.state() != State::Failed)
    }

    /// Whether an output device is open (or closed for lack of sound, to open again), so cues can play.
    pub fn enabled(&self) -> bool {
        self.device().is_some()
    }

    /// Whether anything this engine plays can be heard: a device is open, the master volume is not zero and the
    /// engine is not muted. A frontend that stops presenting may then run the simulation in batches, because no sound
    /// would move in time.
    pub fn audible(&self) -> bool {
        self.device().is_some() && self.volume > 0.0 && !self.muted.get()
    }

    /// Silences the engine at `now`, or lets it play again. Muting stops every voice but the music, refuses new ones
    /// (`play_cue` and the others return false) and pauses the output stream; unmuting starts nothing but the music:
    /// a cue that came due meanwhile is not played late, and the stream resumes with the next voice. Music is not
    /// dropped: a track that plays when the engine is muted, or that starts meanwhile, goes on silently and is
    /// started again at unmute from the position it reached, as if it had played on (a game paused meanwhile holds
    /// it, as it holds a voice). This is what a game nobody sees gets (see the `audio.mute_when_hidden` setting); the
    /// device stays open for a while (a long silence closes it, as it closes the device of an engine that plays
    /// nothing), so sound is back at once.
    pub fn set_muted(&self, muted: bool, now: Instant) {
        if self.muted.replace(muted) == muted {
            return;
        }
        if muted {
            self.stop_interface_cues();
            let mut voices = self.voices.borrow_mut();
            if !voices.is_empty() {
                self.idle_since.set(None);
            }
            self.silent.borrow_mut().extend(voices.drain(..).filter_map(|voice| voice.track));
            if let Some(output) = &self.output {
                output.pause();
            }
        } else {
            let tracks = std::mem::take(&mut *self.silent.borrow_mut());
            for track in tracks.into_iter().filter(|track| !track.finished(now)) {
                let source = track.rest(now);
                self.join(source, Some(track), self.paused.get(), VoiceRole::Stock);
            }
        }
    }

    /// Whether the engine is muted (see [`Audio::set_muted`]).
    pub fn muted(&self) -> bool {
        self.muted.get()
    }

    /// Whether `key` resolves (via [`CUES`](openosaka_content::CUES) or directly by member name) to a loaded sound buffer.
    pub fn has_cue(&self, key: &str) -> bool {
        self.buffer(cue_member(key).unwrap_or(key)).is_some()
    }

    /// Source `PlayCue`: resolves [`CUES`](openosaka_content::CUES) first, then direct member names, except the ending music.
    /// Returns false for a disabled engine, unknown key, or the ending music member.
    pub fn play_cue(&self, key: &str) -> bool {
        let name = cue_member(key).unwrap_or(key);
        name != MUSIC_MEMBER && self.start_voice(name, false, None)
    }

    /// Plays a compiled member as a bounded supplementary one-shot without replacing stock audio.
    /// Returns false if the member or device is unavailable, or the engine is muted or paused.
    pub fn play_mod_effect(&self, name: &str) -> bool {
        if self.muted.get() || self.paused.get() {
            return false;
        }
        let Some(buffer) = self.buffer(name) else { return false };
        self.join(buffer, None, false, VoiceRole::Supplementary)
    }

    /// Keeps the member `name` playing over and over under `slot` while `on`, and stops it otherwise. A frontend says
    /// so after every update: a loop that a mute, a `stop_all` or a reopened device dropped starts again, and an unknown
    /// member plays nothing. A muted engine starts none; a paused one holds it with the other voices. It takes `fade`
    /// to rise from nothing and as long to sink back; turned on again as it sinks, it rises from where it is.
    pub fn set_loop(&self, slot: usize, name: &str, on: bool, fade: Duration) {
        let role = VoiceRole::Ambient(slot);
        let mut voices = self.voices.borrow_mut();
        if let Some(voice) = voices.iter().find(|voice| voice.role == role) {
            match &voice.switch {
                Some(switch) if !voice.player.empty() => return switch.store(on, Ordering::Relaxed),
                None if on => return,
                _ => voices.retain(|voice| voice.role != role),
            }
        }
        drop(voices);
        if !on || self.muted.get() {
            return;
        }
        let Some(buffer) = self.buffer(name) else { return };
        let held = self.paused.get();
        if fade.is_zero() {
            self.join(Looping(buffer), None, held, role);
            return;
        }
        let (source, switch) = Fading::new(Looping(buffer), fade);
        if self.join(source, None, held, role)
            && let Some(voice) = self.voices.borrow_mut().last_mut()
        {
            voice.switch = Some(switch);
        }
    }

    /// Source `PlayMusic` at `now`: plays ED_MIX_MASTER once. A decode started by [`Audio::load_music`] that is still
    /// running is joined first (the one place the caller waits for it; a wait over `MUSIC_WAIT_REPORT` is printed to
    /// stderr). False when disabled or when no music was loaded; a muted engine plays it silently (see
    /// [`Audio::set_muted`]) and says true.
    pub fn play_music(&mut self, now: Instant) -> bool {
        self.take_decoded_music();
        self.start_voice(MUSIC_MEMBER, false, Some(now))
    }

    /// Whether the ending track is loaded or its decode is running: [`Audio::load_music`] would do nothing.
    pub fn music_requested(&self) -> bool {
        self.decoding.is_some() || self.has_music()
    }

    /// Whether [`MUSIC_MEMBER`] is loaded (decoded and taken) and so [`Audio::play_music`] starts it at once.
    pub fn has_music(&self) -> bool {
        self.buffers.iter().any(|(name, _)| name == MUSIC_MEMBER)
    }

    /// Source `Download`: starts decoding the ending track on its own thread; the caller never waits for it here.
    /// Nothing happens while the track is loaded or its decode is running, so a repeated request starts no second
    /// decode. The result is taken by [`Audio::play_music`].
    pub fn load_music(&mut self, source: MusicSource) {
        self.load_music_with(move || source.decode());
    }

    /// [`Audio::load_music`] with the decode given as a closure.
    fn load_music_with(&mut self, decode: impl FnOnce() -> Result<Member, AudioError> + Send + 'static) {
        if self.music_requested() {
            return;
        }
        match std::thread::Builder::new().name("ending-music".to_owned()).spawn(decode) {
            Ok(handle) => self.decoding = Some(handle),
            Err(error) => {
                tracing::warn!(target: "openosaka::audio", event = "audio.warning", detail = %format_args!("audio: the ending music cannot be decoded: no thread: {error}"))
            }
        }
    }

    /// Joins a running decode and files its track as the music buffer; a failed decode is printed to stderr and
    /// leaves the engine without music.
    fn take_decoded_music(&mut self) {
        let Some(handle) = self.decoding.take() else { return };
        let finished = handle.is_finished();
        let started = Instant::now();
        let decoded = handle.join();
        let waited = started.elapsed();
        // A pulled engine runs as fast as its caller, so a wait says nothing about its timing.
        if !finished && waited > MUSIC_WAIT_REPORT && self.pulled.is_none() {
            tracing::warn!(target: "openosaka::audio", event = "audio.warning", detail = %format_args!("audio: the ending music was still decoding at PlayMusic; waited {waited:?}"));
        }
        match decoded {
            Ok(Ok(member)) => match prepare(member) {
                Ok(prepared) => self.buffers.push(prepared),
                Err(error) => {
                    tracing::warn!(target: "openosaka::audio", event = "audio.warning", detail = %format_args!("audio: the ending music cannot be used: {error}"))
                }
            },
            Ok(Err(error)) => {
                tracing::warn!(target: "openosaka::audio", event = "audio.warning", detail = %format_args!("audio: the ending music cannot be decoded: {error}"))
            }
            Err(_) => {
                tracing::warn!(target: "openosaka::audio", event = "audio.warning", detail = %format_args!("audio: the ending music decode thread panicked"))
            }
        }
    }

    /// Releases the ending track (source `StopAll` / unload). A decode still running is abandoned: its thread ends
    /// by itself and drops the result. A voice still playing the track keeps its share of the PCM until it ends or
    /// is stopped ([`Audio::stop_all`]).
    pub fn unload_music(&mut self) {
        self.decoding = None;
        self.buffers.retain(|(name, _)| name != MUSIC_MEMBER);
    }

    /// Menu cue (`kettei`, `cancel`, `open`) while the game is paused: audible at once, with the same
    /// primary-voice replacement as every cue. Paused game voices are replaced, never resumed or restarted.
    /// Source: PlayCue menu path at 0x00457fa0.
    pub fn play_menu_cue(&self, key: &str) -> bool {
        let name = cue_member(key).unwrap_or(key);
        name != MUSIC_MEMBER && self.start_voice(name, true, None)
    }

    /// Plays a mono OpenOsaka menu member on its own bus, independent of the game's pause and voice policy.
    /// A newer request crossfades from the previous cue. Returns false if muted, unavailable or not a mono member.
    pub fn play_interface_cue(&self, name: &str) -> bool {
        if self.muted.get() {
            return false;
        }
        let Some(pcm) = self.buffer(name).filter(|pcm| pcm.channels.get() == 1) else { return false };
        let Some(output) = self.device().filter(|output| output.resume()) else { return false };
        let Some(menu) = output.menu() else { return false };
        self.idle_since.set(None);
        menu.play(pcm, self.volume);
        true
    }

    fn stop_interface_cues(&self) {
        if let Some(menu) = self.output.as_ref().and_then(Output::menu) {
            menu.stop();
        }
    }

    /// Pauses or resumes existing voices without replacing their sinks or cursors, at `now`.
    /// Voices started while paused inherit the requested pause state.
    pub fn set_paused(&self, paused: bool, now: Instant) {
        self.paused.set(paused);
        let mut voices = self.voices.borrow_mut();
        let menu = (paused && self.last_is_cue.get())
            .then(|| voices.iter().rposition(|voice| voice.role == VoiceRole::Menu))
            .flatten();
        for (index, voice) in voices.iter_mut().enumerate() {
            if Some(index) == menu {
                continue;
            }
            if paused {
                voice.player.pause();
            } else {
                voice.player.play();
            }
            if let Some(track) = &mut voice.track {
                track.set_held(paused, now);
            }
        }
        for track in self.silent.borrow_mut().iter_mut() {
            track.set_held(paused, now);
        }
        if !paused && !voices.is_empty() {
            self.idle_since.set(None);
            if let Some(output) = &self.output {
                output.resume();
            }
        }
    }

    /// Says whether a cue may be asked for at any moment, in answer to the player. While one is, a silent device pauses
    /// but does not close: opening it again takes long enough to hold up the frame that answers the click. A muted engine
    /// plays no cue, so its device closes all the same.
    pub fn expect_cue(&self, expected: bool) {
        self.cue_expected.set(expected);
    }

    /// Lets the output wind down once nothing has played for a while: the stream pauses after `AUDIO_IDLE_PAUSE` (3 s)
    /// and the device closes after `AUDIO_IDLE_CLOSE` (30 s) (the next voice resumes or opens it
    /// again). `now` is the caller's clock; a frontend calls this after every pass, and while the game is paused for as
    /// long as the answer says to. A voice that is paused with the game is not playing, but keeps the device open.
    /// Returns how long after `now` a call can change something (a pause or close due, or a voice to be found ended),
    /// `None` when nothing will until a voice starts.
    pub fn idle(&self, now: Instant) -> Option<Duration> {
        // A pulled output has no stream to pause and no device to close.
        if self.pulled.is_some() {
            return None;
        }
        let output = self.device().filter(|output| output.state() != State::Closed)?;
        let mut voices = self.voices.borrow_mut();
        if output.menu().is_some_and(|menu| menu.active())
            || voices.iter().any(|voice| !voice.player.empty() && !voice.player.is_paused())
        {
            self.idle_since.set(None);
            return Some(VOICE_POLL);
        }
        let held = voices.iter().any(|voice| !voice.player.empty()) || (self.cue_expected.get() && !self.muted.get());
        let since = self.idle_since.get().unwrap_or(now);
        self.idle_since.set(Some(since));
        let quiet = now.saturating_duration_since(since);
        if quiet >= AUDIO_IDLE_PAUSE {
            output.pause();
        }
        if quiet >= AUDIO_IDLE_CLOSE && !held {
            voices.clear();
            output.close();
            return None;
        }
        if output.state() == State::Running {
            Some(AUDIO_IDLE_PAUSE.saturating_sub(quiet))
        } else if held {
            None
        } else {
            Some(AUDIO_IDLE_CLOSE.saturating_sub(quiet))
        }
    }

    /// Whether the output stream runs (false while it is paused or closed for lack of sound).
    pub fn stream_running(&self) -> bool {
        self.device().is_some_and(Output::running)
    }

    /// Whether the output device is closed for lack of sound: the next voice opens it again.
    pub fn stream_closed(&self) -> bool {
        self.device().is_some_and(|output| output.state() == State::Closed)
    }

    /// Voices still playing: started and not yet ended or stopped.
    pub fn playing(&self) -> usize {
        self.voices.borrow().iter().filter(|voice| !voice.player.empty()).count()
            + usize::from(self.output.as_ref().and_then(Output::menu).is_some_and(|menu| menu.active()))
    }

    /// Source `StopAll`: every voice stops, the music that a muted engine would be playing too.
    pub fn stop_all(&self) {
        self.stop_interface_cues();
        self.voices.borrow_mut().clear();
        self.silent.borrow_mut().clear();
    }

    /// Source `SetEnabled`: disabling stops everything and releases the device; enabling
    /// opens it (error leaves the engine disabled).
    pub fn set_enabled(&mut self, enabled: bool) -> Result<(), AudioError> {
        match (enabled, self.enabled()) {
            (true, false) => {
                self.output = Some(match self.pulled {
                    Some(_) => Output::pulled(),
                    None => open_device(self.device.as_deref())?,
                });
                self.idle_since.set(None);
            }
            (false, true) => {
                self.voices.get_mut().clear();
                self.silent.get_mut().clear();
                self.output = None;
            }
            _ => {}
        }
        Ok(())
    }

    /// Plays through the output device `device` names (see [`OutputDevice::name`]; `None` is the system's default) from
    /// now on. With the engine enabled the new device opens first and the old one is released after it, so a device
    /// that does not open leaves the engine as it was; the voices that were playing stop. Disabled, the choice waits
    /// for [`Audio::set_enabled`].
    ///
    /// # Errors
    ///
    /// No output device could be opened.
    pub fn set_device(&mut self, device: Option<&str>) -> Result<(), AudioError> {
        if self.device.as_deref() == device {
            return Ok(());
        }
        if self.enabled() && self.pulled.is_none() {
            let output = open_device(device)?;
            self.voices.get_mut().clear();
            self.output = Some(output);
            self.idle_since.set(None);
        }
        self.device = device.map(str::to_owned);
        Ok(())
    }

    /// Modern master gain, `percent` clamped to 100. Not a proved original curve (the
    /// source sets no volume); applies to voices already playing.
    pub fn set_volume_percent(&mut self, percent: u8) {
        self.volume = percent_to_gain(percent);
        if let Some(menu) = self.output.as_ref().and_then(Output::menu) {
            menu.set_volume(self.volume);
        }
        for voice in self.voices.get_mut().iter() {
            voice.player.set_volume(self.volume);
        }
    }

    /// The selected master volume, independent of whether the device is open.
    pub fn volume_percent(&self) -> u8 {
        // Gain is an integer percentage divided by MAX_VOLUME_PERCENT; rounding recovers that integer.
        (self.volume * f32::from(MAX_VOLUME_PERCENT)).round() as u8
    }

    /// Fresh cursor-0 clone of a prepared member; shares the PCM, copies nothing.
    fn buffer(&self, name: &str) -> Option<Pcm16> {
        self.buffers.iter().find(|(prepared, _)| prepared == name).map(|(_, buffer)| buffer.clone())
    }

    /// The only place a voice starts from a name. `music_at` is the clock of the music voice (`Some(now)`: the voice
    /// is a track, see [`Track`]); a muted engine plays no cue, and starts a track silently.
    fn start_voice(&self, name: &str, while_paused: bool, music_at: Option<Instant>) -> bool {
        if self.device().is_none() {
            return false;
        }
        let Some(buffer) = self.buffer(name) else { return false };
        if self.muted.get() {
            let Some(now) = music_at else { return false };
            let track = Track::start(buffer, now, !self.paused.get());
            let mut silent = self.silent.borrow_mut();
            make_room(self.policy, &mut *silent, |track| track.finished(now), |_| false);
            silent.push(track);
            return true;
        }
        let track = music_at.map(|now| Track::start(buffer.clone(), now, !self.paused.get()));
        let role = if while_paused { VoiceRole::Menu } else { VoiceRole::Stock };
        if !self.join(buffer, track, self.paused.get() && !while_paused, role) {
            return false;
        }
        self.last_is_cue.set(while_paused);
        true
    }

    /// Plays `source` as a new voice on the output (opened again when it was closed), after making room for it by
    /// the policy; paused when `held`. False when the device cannot be opened again.
    fn join(&self, source: impl Source + Send + 'static, track: Option<Track>, held: bool, role: VoiceRole) -> bool {
        let Some(output) = self.device() else { return false };
        if !output.resume() {
            return false;
        }
        let Some(mixer) = output.mixer() else { return false };
        self.idle_since.set(None);
        let mut voices = self.voices.borrow_mut();
        // Mod sounds mix with everything: they make no room and nothing makes room over them.
        let mixes = |role| matches!(role, VoiceRole::Supplementary | VoiceRole::Ambient(_));
        make_room(self.policy, &mut *voices, |voice| voice.player.empty(), |voice| mixes(role) || mixes(voice.role));
        if role == VoiceRole::Supplementary
            && voices.iter().filter(|voice| voice.role == VoiceRole::Supplementary).count() >= MAX_MOD_EFFECT_VOICES
            && let Some(oldest) = voices.iter().position(|voice| voice.role == VoiceRole::Supplementary)
        {
            voices.remove(oldest);
        }
        let (player, queue) = Player::new();
        player.set_volume(self.volume);
        if held {
            player.pause();
        }
        player.append(source);
        // The mixer reads the format of a queue as it takes it: an empty one would have the first 512 samples of a
        // stereo sound played as mono.
        mixer.add(queue);
        voices.push(Voice { player, track, role, switch: None });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_content::CUES;
    use std::sync::Arc;

    fn members() -> Vec<Member> {
        CUES.iter()
            .map(|&(_, name)| name)
            .chain([MUSIC_MEMBER])
            .map(|name| Member { name: name.into(), channels: 1, sample_rate: 44100, samples: vec![0; 4] })
            .collect()
    }

    #[test]
    fn a_device_choice_that_is_not_there_is_said_and_waits_while_the_engine_is_off() {
        let absent = "no such device \u{1F50A} 0e4f";
        let why = open_chosen(absent).err().expect("a device that is not there is refused");
        assert!(why.contains("not connected"), "{why}");
        let mut notes = Vec::new();
        let _ = find_live(Some(absent), &mut |line| notes.push(line));
        assert!(
            notes.first().is_some_and(|line| line.contains(&format!("the chosen device `{absent}`"))),
            "the engine says why it looks elsewhere: {notes:?}"
        );

        let mut audio = Audio::open_on(Some("one"), false, 100, VoicePolicy::Parallel, members()).unwrap();
        assert!(!audio.enabled(), "an engine that is off touches no device, chosen or not");
        audio.set_device(Some("two")).expect("a disabled engine only remembers the choice");
        assert_eq!(audio.device.as_deref(), Some("two"));
        audio.set_device(None).unwrap();
        assert_eq!(audio.device, None);
    }

    #[test]
    fn replace_primary_drops_every_previous_voice_even_unfinished() {
        let mut voices = vec![1, 2, 3];
        make_room(VoicePolicy::ReplacePrimary, &mut voices, |_| false, |_| false);
        assert!(voices.is_empty());
    }

    #[test]
    fn parallel_keeps_unfinished_voices_and_prunes_finished() {
        let mut voices = vec![1, 2, 3, 4];
        make_room(VoicePolicy::Parallel, &mut voices, |v| v % 2 == 0, |_| false);
        assert_eq!(voices, [1, 3]);
    }

    #[test]
    fn disabled_engine_opens_no_device_and_plays_nothing() {
        let mut audio = Audio::open(false, 80, VoicePolicy::Parallel, members()).unwrap();
        assert!(!audio.enabled() && !audio.audible());
        assert!(!audio.play_cue("kettei"));
        assert!(!audio.play_music(Instant::now()));
        audio.stop_all();
        audio.set_volume_percent(250);
        assert_eq!(audio.volume, 1.0);
        audio.set_enabled(false).unwrap();
        assert!(!audio.enabled());
    }

    #[test]
    fn unknown_cue_is_false_and_missing_member_is_an_error() {
        let audio = Audio::open(false, 100, VoicePolicy::ReplacePrimary, members()).unwrap();
        assert!(!audio.play_cue("nope"));
        let mut partial = members();
        partial.retain(|member| member.name != "CANSEL");
        match Audio::open(false, 100, VoicePolicy::ReplacePrimary, partial) {
            Err(AudioError::MissingMember("CANSEL")) => {}
            other => panic!("expected MissingMember(CANSEL), got {:?}", other.err()),
        }
    }

    #[test]
    fn open_rejects_zero_channels_or_rate_without_device() {
        for (channels, sample_rate) in [(0, 44100), (1, 0)] {
            let mut bad = members();
            bad[0].channels = channels;
            bad[0].sample_rate = sample_rate;
            match Audio::open(false, 100, VoicePolicy::Parallel, bad) {
                Err(AudioError::InvalidMember { .. }) => {}
                other => panic!("expected invalid member error, got {:?}", other.err()),
            }
        }
    }

    #[test]
    fn conversion_keeps_the_first_member_when_names_repeat() {
        let mut all = members();
        all[1].samples = vec![16384];
        let name = all[1].name.clone();
        all.push(Member { name: name.clone(), channels: 1, sample_rate: 44100, samples: vec![-16384] });
        let audio = Audio::open(false, 100, VoicePolicy::Parallel, all).unwrap();
        assert_eq!(audio.buffer(&name).unwrap().next(), Some(0.5));
    }

    #[test]
    fn buffers_are_normalized_and_each_voice_starts_at_cursor_zero() {
        let mut all = members();
        all[0].samples = vec![i16::MIN, 0, 16384, i16::MAX];
        let name = all[0].name.clone();
        let audio = Audio::open(false, 100, VoicePolicy::Parallel, all).unwrap();
        let mut first = audio.buffer(&name).unwrap();
        assert_eq!(first.next(), Some(-1.0));
        assert_eq!(first.next(), Some(0.0));
        let mut second = audio.buffer(&name).unwrap();
        assert_eq!(second.next(), Some(-1.0));
        assert_eq!(first.next(), Some(0.5));
        assert_eq!(first.next(), Some(f32::from(i16::MAX) / 32768.0));
        assert_eq!(second.next(), Some(0.0));
        assert!(audio.buffer("nope").is_none());
    }

    #[test]
    fn ending_music_cannot_start_as_a_cue() {
        let audio = Audio::open_virtual(100, VoicePolicy::Parallel, members()).unwrap();
        assert!(!audio.play_cue(MUSIC_MEMBER));
        assert!(!audio.play_menu_cue(MUSIC_MEMBER));
        assert_eq!(audio.playing(), 0);
    }

    #[test]
    fn a_loop_plays_once_until_turned_off_and_comes_back_after_a_stop() {
        let audio = Audio::open_virtual(100, VoicePolicy::ReplacePrimary, members()).unwrap();
        let [first, second] = [CUES[0].1, CUES[1].1];
        audio.set_loop(0, first, true, Duration::ZERO);
        audio.set_loop(0, first, true, Duration::ZERO);
        audio.set_loop(1, "no such member", true, Duration::ZERO);
        assert_eq!(audio.playing(), 1, "a loop starts once and an unknown member plays nothing");
        audio.set_loop(1, second, true, Duration::ZERO);
        assert!(audio.play_cue(first));
        assert!(audio.play_cue(first));
        assert_eq!(audio.playing(), 3, "a cue replaces a cue and leaves the loops");
        audio.stop_all();
        audio.set_loop(0, first, true, Duration::ZERO);
        assert_eq!(audio.playing(), 1);
        audio.set_loop(0, first, false, Duration::ZERO);
        assert_eq!(audio.playing(), 0);
        audio.set_muted(true, Instant::now());
        audio.set_loop(0, first, true, Duration::ZERO);
        assert_eq!(audio.playing(), 0, "a muted engine starts none");
    }

    /// A loop that is full at 0.5 and takes a second to rise or sink, heard a tenth of a second at a time.
    #[test]
    fn a_fading_loop_rises_sinks_and_ends() {
        let mut all = members();
        for member in &mut all {
            member.sample_rate = PULLED_RATE;
            member.samples = vec![16384; 100];
        }
        let name = CUES[0].1;
        let audio = Audio::pulled(true, 100, VoicePolicy::Parallel, all).unwrap();
        let mut heard = vec![0.0; PULLED_RATE as usize / 10 * usize::from(PULLED_CHANNELS)];
        let mut tenths = |on: bool, count: usize| {
            for _ in 0..count {
                audio.set_loop(0, name, on, Duration::from_secs(1));
                audio.pull(&mut heard);
            }
            *heard.last().unwrap()
        };
        let near = |got: f32, wanted: f32| (got - wanted).abs() < 0.02;
        assert!(near(tenths(true, 5), 0.25), "half way up after half a second");
        assert!(near(tenths(true, 10), 0.5), "full, and no louder");
        assert!(near(tenths(false, 5), 0.25), "half way down");
        assert!(near(tenths(true, 2), 0.35), "up again from where it was");
        assert!(near(tenths(false, 9), 0.0));
        assert_eq!(audio.playing(), 0, "a loop that sank to nothing is over");
        assert!(near(tenths(true, 5), 0.25), "and starts again from nothing");
    }

    #[test]
    fn extra_members_are_indexed_and_resolved_by_name() {
        let mut all = members();
        all.push(Member {
            name: "MOD_CUSTOM_BEEP".into(),
            channels: 1,
            sample_rate: 48_000,
            samples: vec![16384; 480],
        });
        let audio = Audio::open(false, 100, VoicePolicy::ReplacePrimary, all).unwrap();
        assert!(audio.has_cue("tvJingle"));
        assert!(audio.has_cue("AZU_005"));
        assert!(audio.has_cue("MOD_CUSTOM_BEEP"));
        assert!(!audio.has_cue("UNKNOWN_SOUND"));
        assert!(!audio.play_cue("MOD_CUSTOM_BEEP"));
        assert!(!audio.play_menu_cue("MOD_CUSTOM_BEEP"));
        assert_eq!(audio.buffer("MOD_CUSTOM_BEEP").unwrap().next(), Some(0.5));
    }

    fn music(samples: Vec<i16>) -> Member {
        Member { name: MUSIC_MEMBER.into(), channels: 2, sample_rate: 48_000, samples }
    }

    /// A disabled engine (no device) without the ending track, as the runtime opens it.
    fn audio_without_music() -> Audio {
        let mut without = members();
        without.retain(|member| member.name != MUSIC_MEMBER);
        Audio::open(false, 100, VoicePolicy::ReplacePrimary, without).unwrap()
    }

    fn first_sample(audio: &Audio) -> Option<f32> {
        audio.buffer(MUSIC_MEMBER).and_then(|mut pcm| pcm.next())
    }

    #[test]
    fn the_music_is_not_required_to_open() {
        let mut audio = audio_without_music();
        assert!(!audio.music_requested());
        assert!(!audio.has_music());
        assert!(!audio.has_cue(MUSIC_MEMBER));
        assert!(!audio.play_music(Instant::now()));
    }

    #[test]
    fn a_decode_started_at_load_is_filed_at_play_and_freed_at_unload() {
        let mut audio = audio_without_music();
        audio.load_music_with(|| Ok(music(vec![16384, -16384])));
        assert!(audio.music_requested());
        // No device: nothing plays, but the play request takes the decoded track.
        assert!(!audio.play_music(Instant::now()));
        assert!(audio.has_music());
        assert_eq!(first_sample(&audio), Some(0.5));
        assert!(audio.decoding.is_none());
        audio.unload_music();
        assert!(!audio.music_requested());
        audio.unload_music();
    }

    #[test]
    fn a_repeated_load_starts_no_second_decode() {
        let started = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut audio = audio_without_music();
        for _ in 0..3 {
            let started = Arc::clone(&started);
            audio.load_music_with(move || {
                started.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Ok(music(vec![16384]))
            });
        }
        audio.play_music(Instant::now());
        assert_eq!(started.load(std::sync::atomic::Ordering::SeqCst), 1, "while the decode runs or is waiting");
        let again = Arc::clone(&started);
        audio.load_music_with(move || {
            again.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(music(vec![16384]))
        });
        audio.play_music(Instant::now());
        assert_eq!(started.load(std::sync::atomic::Ordering::SeqCst), 1, "while the track is loaded");
        audio.unload_music();
        let after = Arc::clone(&started);
        audio.load_music_with(move || {
            after.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(music(vec![-16384]))
        });
        audio.play_music(Instant::now());
        assert_eq!(started.load(std::sync::atomic::Ordering::SeqCst), 2, "after an unload the next load decodes again");
        assert_eq!(first_sample(&audio), Some(-0.5));
    }

    #[test]
    fn an_unload_abandons_a_decode_that_is_still_running() {
        let (release, hold) = std::sync::mpsc::channel::<()>();
        let mut audio = audio_without_music();
        audio.load_music_with(move || {
            let _ = hold.recv();
            Ok(music(vec![16384]))
        });
        assert!(audio.music_requested());
        audio.unload_music();
        assert!(!audio.music_requested(), "the abandoned decode is not requested any more");
        release.send(()).unwrap();
        assert!(!audio.play_music(Instant::now()));
        assert!(!audio.has_music(), "an abandoned result is dropped, never filed");
    }

    #[test]
    fn a_failed_or_unusable_decode_leaves_no_music() {
        let mut audio = audio_without_music();
        audio.load_music_with(|| Err(AudioError::Content(ContentError::Missing("music".into()))));
        assert!(!audio.play_music(Instant::now()));
        assert!(!audio.has_music());
        let mut silent = music(vec![0; 4]);
        silent.channels = 0;
        audio.load_music_with(move || Ok(silent));
        assert!(!audio.play_music(Instant::now()));
        assert!(!audio.has_music());
        audio.load_music_with(|| panic!("the decode thread panics"));
        assert!(!audio.play_music(Instant::now()));
        assert!(!audio.has_music());
    }

    #[test]
    fn the_pcm_of_a_member_is_taken_without_a_copy() {
        let samples = vec![1i16; 1000];
        let address = samples.as_ptr();
        let (_, pcm) = prepare(music(samples)).unwrap();
        assert_eq!(pcm.data.as_ptr(), address);
    }

    /// The ending track decoded on its own thread is, sample for sample, the track decoded at once: a voice started
    /// at `PlayMusic` plays the same PCM whichever way it was loaded.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn a_background_decode_gives_the_samples_of_an_eager_decode() {
        let store = openosaka_content::ContentStore::open(&openosaka_testkit::content()).unwrap();
        let eager = MusicSource::from_store(&store).decode().unwrap();
        let mut audio = audio_without_music();
        audio.load_music(MusicSource::from_store(&store));
        assert!(!audio.has_music(), "the track is taken at PlayMusic, not at Download");
        audio.play_music(Instant::now());
        let (_, pcm) = audio.buffers.iter().find(|(name, _)| name == MUSIC_MEMBER).unwrap();
        assert_eq!((pcm.channels.get(), pcm.sample_rate.get()), (eager.channels, eager.sample_rate));
        assert_eq!(pcm.data.as_slice(), eager.samples.as_slice());
        let played: Vec<f32> = audio.buffer(MUSIC_MEMBER).unwrap().take(4096).collect();
        let expected: Vec<f32> =
            eager.samples.iter().take(4096).map(|&s| f32::from(s) * (1.0 / I16_FULL_SCALE)).collect();
        assert_eq!(played, expected);
    }

    mod engine {
        //! The engine over a device that is nowhere: when its stream pauses and its device closes, what a failed reopen leaves,
        //! and what muting does to voices and music. The test drains the device's mixer itself, so what is heard says where
        //! each voice plays from.

        use std::cell::{Cell, RefCell};
        use std::rc::Rc;

        use rodio::SampleRate;
        use rodio::mixer::{MixerSource, mixer};

        use super::*;
        use crate::output::{Reopen, Virtual};

        /// Frames a second of the test device and of the test track (stereo).
        const FRAMES_PER_SECOND: usize = 100;
        /// Seconds the test track lasts.
        const TRACK_SECONDS: usize = 60;

        /// The cues (silent, one frame) and a stereo track whose samples are its frame number plus one, at the device's rate:
        /// what the mixer gives says which frame a voice plays from.
        fn members() -> Vec<Member> {
            let cues = CUES.iter().map(|&(_, name)| Member {
                name: name.into(),
                channels: 1,
                sample_rate: 44100,
                samples: vec![0; 4],
            });
            let samples = (0..TRACK_SECONDS * FRAMES_PER_SECOND)
                .flat_map(|frame| [i16::try_from(frame + 1).unwrap(); 2])
                .collect();
            let rate = u32::try_from(FRAMES_PER_SECOND).unwrap();
            let effects = (1..=5).map(|index| Member {
                name: format!("openosaka-mod/test/{index}"),
                channels: 2,
                sample_rate: rate,
                samples: vec![index * 100; 200],
            });
            cues.chain([Member { name: MUSIC_MEMBER.into(), channels: 2, sample_rate: rate, samples }])
                .chain(effects)
                .collect()
        }

        type Drain = Rc<RefCell<Option<MixerSource>>>;

        /// An engine over a stereo device of [`FRAMES_PER_SECOND`], opened again by the same kind of device (or not at all).
        struct Rig {
            audio: Audio,
            drain: Drain,
            opens: Rc<Cell<u32>>,
        }

        fn device(drain: &Drain) -> Live {
            let channels = crate::output::VIRTUAL_CHANNELS;
            let rate = SampleRate::new(u32::try_from(FRAMES_PER_SECOND).unwrap()).unwrap();
            let (mixer, source) = mixer(channels, rate);
            *drain.borrow_mut() = Some(source);
            Live::new(mixer, Box::new(Virtual))
        }

        fn rig(policy: VoicePolicy, reopen_fails: bool) -> Rig {
            let drain: Drain = Rc::new(RefCell::new(None));
            let opens = Rc::new(Cell::new(0));
            let reopen: Reopen = {
                let (drain, opens) = (Rc::clone(&drain), Rc::clone(&opens));
                Box::new(move || {
                    opens.set(opens.get() + 1);
                    if reopen_fails { Err("no device".to_owned()) } else { Ok(device(&drain)) }
                })
            };
            let output = Output::new(device(&drain), reopen);
            let audio = Audio::with_output(prepare_all(members()).unwrap(), 100, policy, Some(output));
            Rig { audio, drain, opens }
        }

        impl Rig {
            /// The track frame the mixer plays now: the first sound it gives (what plays before it is silence), `None` when it
            /// is silent.
            fn frame_heard(&self) -> Option<i64> {
                let mut drain = self.drain.borrow_mut();
                let source = drain.as_mut().unwrap();
                let sample = (0..16).filter_map(|_| source.next()).find(|sample| *sample != 0.0)?;
                Some((f64::from(sample) * 32768.0).round() as i64 - 1)
            }
        }

        fn secs(seconds: u64) -> Duration {
            Duration::from_secs(seconds)
        }

        #[test]
        fn mod_sound_event_mixes_with_music_and_evicts_only_oldest_effect() {
            let mut rig = rig(VoicePolicy::ReplacePrimary, false);
            assert!(rig.audio.play_music(Instant::now()));
            for index in 1..=5 {
                assert!(rig.audio.play_mod_effect(&format!("openosaka-mod/test/{index}")));
            }
            assert_eq!(rig.audio.playing(), 5);
            assert_eq!(rig.frame_heard(), Some(1400), "music sample 1 plus effects 200 + 300 + 400 + 500");
            assert!(rig.audio.play_cue("kettei"));
            assert_eq!(rig.audio.playing(), 5, "stock replacement leaves supplementary voices alone");
        }

        #[test]
        fn mod_sound_event_obeys_pause_mute_stop_and_menu_exemption() {
            let rig = rig(VoicePolicy::Parallel, false);
            let audio = &rig.audio;
            let now = Instant::now();
            assert!(audio.play_menu_cue("kettei"));
            assert!(audio.play_mod_effect("openosaka-mod/test/1"));
            audio.set_paused(true, now);
            {
                let voices = audio.voices.borrow();
                assert!(!voices[0].player.is_paused(), "the stock menu cue stays audible");
                assert!(voices[1].player.is_paused(), "the supplementary voice is held");
            }
            assert!(!audio.play_mod_effect("openosaka-mod/test/2"));
            audio.set_paused(false, now);
            assert_eq!(audio.playing(), 2, "no missed effect is queued");
            audio.set_muted(true, now);
            assert!(!audio.play_mod_effect("openosaka-mod/test/2"));
            audio.set_muted(false, now);
            assert_eq!(audio.playing(), 0);
            assert!(audio.play_mod_effect("openosaka-mod/test/3"));
            audio.stop_all();
            assert_eq!(audio.playing(), 0);
            assert!(!audio.play_mod_effect("missing"));
        }

        #[test]
        fn a_quiet_engine_pauses_its_stream_after_the_idle_time_and_the_next_voice_resumes_it() {
            let Rig { audio, .. } = rig(VoicePolicy::Parallel, false);
            let start = Instant::now();
            audio.idle(start);
            audio.idle(start + AUDIO_IDLE_PAUSE - Duration::from_millis(1));
            assert!(audio.stream_running(), "not yet: a burst of cues would pause between them");
            audio.idle(start + AUDIO_IDLE_PAUSE);
            assert!(!audio.stream_running() && !audio.stream_closed());
            assert!(audio.play_cue("kettei"), "a paused stream still takes a voice");
            assert!(audio.stream_running(), "the voice resumed it");
            assert_eq!(audio.playing(), 1);
        }

        #[test]
        fn a_voice_that_plays_keeps_the_stream_running_and_its_end_starts_the_idle_time() {
            let Rig { audio, .. } = rig(VoicePolicy::Parallel, false);
            let start = Instant::now();
            assert!(audio.play_cue("kettei"));
            audio.idle(start);
            audio.idle(start + 10 * AUDIO_IDLE_PAUSE);
            assert!(audio.stream_running());
            audio.stop_all();
            audio.idle(start + 10 * AUDIO_IDLE_PAUSE);
            assert!(audio.stream_running(), "the idle time counts from when the voice ended");
            audio.idle(start + 11 * AUDIO_IDLE_PAUSE);
            assert!(!audio.stream_running());
        }

        #[test]
        fn a_voice_paused_with_the_game_does_not_keep_the_stream_running_and_resuming_the_game_restarts_it() {
            let Rig { audio, .. } = rig(VoicePolicy::Parallel, false);
            let start = Instant::now();
            assert!(audio.play_cue("kettei"));
            audio.set_paused(true, start);
            audio.idle(start);
            audio.idle(start + AUDIO_IDLE_PAUSE);
            assert!(!audio.stream_running());
            audio.set_paused(false, start);
            assert!(audio.stream_running(), "the paused voice plays on, so the stream must run");
        }

        #[test]
        fn an_engine_without_a_device_has_nothing_to_pause_or_close() {
            let audio = Audio::open(false, 100, VoicePolicy::Parallel, members()).unwrap();
            let start = Instant::now();
            assert_eq!(audio.idle(start + 10 * AUDIO_IDLE_CLOSE), None);
            assert!(!audio.stream_running() && !audio.stream_closed());
        }

        #[test]
        fn a_quiet_engine_closes_its_device_after_the_long_idle_and_the_next_voice_opens_it_again() {
            let rig = rig(VoicePolicy::Parallel, false);
            let audio = &rig.audio;
            let start = Instant::now();
            audio.idle(start);
            audio.idle(start + AUDIO_IDLE_CLOSE - Duration::from_millis(1));
            assert!(!audio.stream_closed(), "not yet: a pause is cheap to leave, a close is not");
            audio.idle(start + AUDIO_IDLE_CLOSE);
            assert!(audio.stream_closed() && !audio.stream_running());
            assert!(
                audio.enabled() && audio.audible(),
                "a closed device is still a device: it opens for the next voice"
            );
            assert_eq!(rig.opens.get(), 0);
            assert!(audio.play_cue("kettei"), "a closed device still takes a voice");
            assert_eq!(rig.opens.get(), 1, "and was opened for it");
            assert!(audio.stream_running() && !audio.stream_closed());
            assert_eq!(audio.playing(), 1);
            audio.play_cue("kettei");
            assert_eq!(rig.opens.get(), 1, "an open device is not opened again");
        }

        #[test]
        fn a_device_stays_open_while_a_cue_is_expected_unless_the_engine_is_muted() {
            let rig = rig(VoicePolicy::Parallel, false);
            let audio = &rig.audio;
            let start = Instant::now();
            audio.expect_cue(true);
            audio.idle(start);
            audio.idle(start + 10 * AUDIO_IDLE_CLOSE);
            assert!(!audio.stream_running() && !audio.stream_closed(), "it pauses, and stays open");
            assert!(audio.play_cue("kettei"));
            assert_eq!(rig.opens.get(), 0, "the cue did not have to open the device");
            audio.stop_all();
            audio.idle(start + 11 * AUDIO_IDLE_CLOSE);
            audio.expect_cue(false);
            audio.idle(start + 12 * AUDIO_IDLE_CLOSE);
            assert!(audio.stream_closed(), "nothing expected: the long silence closes it");

            assert!(audio.play_cue("kettei"));
            audio.expect_cue(true);
            audio.set_muted(true, start + 13 * AUDIO_IDLE_CLOSE);
            audio.idle(start + 13 * AUDIO_IDLE_CLOSE);
            audio.idle(start + 14 * AUDIO_IDLE_CLOSE);
            assert!(audio.stream_closed(), "a muted engine plays no cue");
        }

        #[test]
        fn the_idle_answer_says_when_a_pause_or_a_close_is_due_and_then_that_there_is_nothing_to_wait_for() {
            let Rig { audio, .. } = rig(VoicePolicy::Parallel, false);
            let start = Instant::now();
            assert_eq!(audio.idle(start), Some(AUDIO_IDLE_PAUSE));
            assert_eq!(audio.idle(start + secs(1)), Some(AUDIO_IDLE_PAUSE - secs(1)));
            assert_eq!(audio.idle(start + AUDIO_IDLE_PAUSE), Some(AUDIO_IDLE_CLOSE - AUDIO_IDLE_PAUSE));
            assert_eq!(audio.idle(start + AUDIO_IDLE_CLOSE), None, "closed now");
            assert_eq!(audio.idle(start + 2 * AUDIO_IDLE_CLOSE), None, "and a closed device has no clock");
            assert!(audio.play_cue("kettei"));
            assert_eq!(audio.idle(start + 3 * AUDIO_IDLE_CLOSE), Some(VOICE_POLL), "a voice is found ended by looking");
            audio.stop_all();
            assert_eq!(
                audio.idle(start + 4 * AUDIO_IDLE_CLOSE),
                Some(AUDIO_IDLE_PAUSE),
                "the clock restarts when it ended"
            );
        }

        #[test]
        fn a_voice_paused_with_the_game_keeps_the_device_open_however_long_the_game_stays_paused() {
            let Rig { audio, .. } = rig(VoicePolicy::Parallel, false);
            let start = Instant::now();
            assert!(audio.play_cue("kettei"));
            audio.set_paused(true, start);
            assert_eq!(audio.idle(start), Some(AUDIO_IDLE_PAUSE));
            assert_eq!(audio.idle(start + AUDIO_IDLE_PAUSE), None, "the stream rests, nothing more to wait for");
            audio.idle(start + 10 * AUDIO_IDLE_CLOSE);
            assert!(
                !audio.stream_closed() && !audio.stream_running(),
                "closing would end the voice the game will resume"
            );
            audio.set_paused(false, start + 11 * AUDIO_IDLE_CLOSE);
            assert!(audio.stream_running() && audio.playing() == 1);
        }

        #[test]
        fn a_device_that_cannot_be_opened_again_leaves_a_silent_engine_that_does_not_try_again() {
            let mut rig = rig(VoicePolicy::Parallel, true);
            let start = Instant::now();
            rig.audio.idle(start);
            rig.audio.idle(start + AUDIO_IDLE_CLOSE);
            assert!(rig.audio.stream_closed());
            assert!(!rig.audio.play_cue("kettei"), "no device, no sound");
            assert_eq!(rig.opens.get(), 1);
            assert!(!rig.audio.enabled() && !rig.audio.audible(), "the engine is as one that never had a device");
            assert!(!rig.audio.play_cue("kettei") && !rig.audio.play_menu_cue("kettei"));
            assert!(!rig.audio.play_music(start) && rig.audio.idle(start).is_none());
            assert_eq!(rig.opens.get(), 1, "one attempt, one report");
            assert_eq!(rig.audio.playing(), 0);
        }

        #[test]
        fn disabling_sound_in_the_menu_then_reopening_it_stays_silent() {
            let mut rig = rig(VoicePolicy::ReplacePrimary, false);
            let audio = &mut rig.audio;
            let start = Instant::now();
            assert!(audio.play_menu_cue("open"));
            audio.set_paused(true, start);
            audio.set_enabled(false).unwrap();
            assert!(!audio.enabled());
            assert!(!audio.play_menu_cue("cancel"), "closing the menu stays silent");
            audio.set_paused(false, start);
            assert_eq!(audio.idle(start + 2 * AUDIO_IDLE_CLOSE), None);
            audio.set_paused(true, start + 2 * AUDIO_IDLE_CLOSE);
            assert!(!audio.play_menu_cue("open"), "reopening the menu stays silent");
            assert_eq!(audio.idle(start + 2 * AUDIO_IDLE_CLOSE), None);
            assert_eq!(audio.playing(), 0);
        }

        #[test]
        fn a_muted_engine_stops_its_voices_refuses_new_ones_and_plays_nothing_late_when_unmuted() {
            let mut rig = rig(VoicePolicy::Parallel, false);
            let t = Instant::now();
            let audio = &mut rig.audio;
            assert!(audio.audible());
            assert!(audio.play_cue("kettei"));
            audio.set_muted(true, t);
            assert!(audio.muted() && !audio.audible(), "a muted engine is not heard, so a frontend may batch");
            assert_eq!(audio.playing(), 0, "muting stops what plays");
            assert!(!audio.stream_running(), "and there is nothing for the stream to do");
            assert!(!audio.play_cue("kettei") && !audio.play_menu_cue("kettei"));
            assert_eq!(audio.playing(), 0);
            audio.set_muted(true, t);
            audio.set_muted(false, t);
            assert!(audio.audible());
            assert_eq!(audio.playing(), 0, "what came due while it was muted is not played late");
            assert!(!audio.stream_running(), "the stream waits for the next voice");
            assert!(audio.play_cue("kettei"), "sound is back at once");
            assert!(audio.stream_running());
        }

        #[test]
        fn a_muted_engine_closes_its_device_after_the_long_idle_and_the_show_plays_on_a_device_opened_again() {
            let Rig { audio, opens, .. } = rig(VoicePolicy::Parallel, false);
            let start = Instant::now();
            assert!(audio.play_cue("kettei"));
            audio.set_muted(true, start);
            audio.idle(start);
            audio.idle(start + AUDIO_IDLE_CLOSE);
            assert!(audio.stream_closed(), "nothing plays while muted, so the device closes");
            audio.set_muted(false, start + AUDIO_IDLE_CLOSE);
            assert!(audio.stream_closed(), "the show opens nothing: the next voice does");
            assert!(audio.play_cue("kettei"));
            assert_eq!(opens.get(), 1);
            assert!(audio.stream_running());
        }

        #[test]
        fn music_that_plays_when_the_engine_is_muted_goes_on_and_is_heard_from_where_it_has_got_to_at_unmute() {
            let mut rig = rig(VoicePolicy::ReplacePrimary, false);
            let t = Instant::now();
            assert!(rig.audio.play_music(t));
            rig.audio.set_muted(true, t + secs(10));
            assert_eq!(rig.audio.playing(), 0, "nothing plays while muted");
            assert!(!rig.audio.audible());
            rig.audio.set_muted(false, t + secs(25));
            assert_eq!(rig.audio.playing(), 1, "the track plays again");
            assert_eq!(rig.frame_heard(), Some(25 * FRAMES_PER_SECOND as i64), "from 25 s, as if it had played on");
        }

        #[test]
        fn a_cue_that_comes_due_while_the_music_goes_on_silently_is_not_played_late() {
            let mut rig = rig(VoicePolicy::Parallel, false);
            let t = Instant::now();
            assert!(rig.audio.play_music(t));
            rig.audio.set_muted(true, t + secs(1));
            assert!(!rig.audio.play_cue("kettei"), "a cue due while muted is refused");
            rig.audio.set_muted(false, t + secs(2));
            assert_eq!(rig.audio.playing(), 1, "the music only");
            assert_eq!(rig.frame_heard(), Some(2 * FRAMES_PER_SECOND as i64));
        }

        #[test]
        fn music_that_ends_while_the_engine_is_muted_is_not_started_again() {
            let mut rig = rig(VoicePolicy::Parallel, false);
            let t = Instant::now();
            assert!(rig.audio.play_music(t));
            rig.audio.set_muted(true, t + secs(10));
            rig.audio.set_muted(false, t + secs(TRACK_SECONDS as u64 + 1));
            assert_eq!(rig.audio.playing(), 0);
            assert!(!rig.audio.stream_running(), "nothing started, so the stream still waits");
        }

        #[test]
        fn music_that_starts_while_the_engine_is_muted_plays_silently_from_its_start() {
            let mut rig = rig(VoicePolicy::Parallel, false);
            let t = Instant::now();
            rig.audio.set_muted(true, t);
            assert!(rig.audio.play_music(t + secs(3)), "the track plays, silently");
            assert_eq!(rig.audio.playing(), 0);
            rig.audio.set_muted(false, t + secs(10));
            assert_eq!(rig.audio.playing(), 1);
            assert_eq!(rig.frame_heard(), Some(7 * FRAMES_PER_SECOND as i64), "7 s after it started");
        }

        #[test]
        fn a_game_paused_while_the_music_goes_on_silently_holds_its_clock() {
            let mut rig = rig(VoicePolicy::Parallel, false);
            let t = Instant::now();
            assert!(rig.audio.play_music(t));
            rig.audio.set_muted(true, t + secs(5));
            rig.audio.set_paused(true, t + secs(10));
            rig.audio.set_paused(false, t + secs(30));
            rig.audio.set_muted(false, t + secs(40));
            assert_eq!(
                rig.frame_heard(),
                Some(20 * FRAMES_PER_SECOND as i64),
                "10 s before the pause and 10 s after it"
            );
        }

        #[test]
        fn stopping_everything_ends_the_music_that_goes_on_silently() {
            let mut rig = rig(VoicePolicy::Parallel, false);
            let t = Instant::now();
            assert!(rig.audio.play_music(t));
            rig.audio.set_muted(true, t + secs(1));
            rig.audio.stop_all();
            rig.audio.set_muted(false, t + secs(2));
            assert_eq!(rig.audio.playing(), 0, "the ending that stopped it is over");
        }

        #[test]
        fn the_music_is_started_again_on_a_device_that_was_closed_while_the_game_was_muted() {
            let mut rig = rig(VoicePolicy::Parallel, false);
            let t = Instant::now();
            assert!(rig.audio.play_music(t));
            rig.audio.set_muted(true, t + secs(1));
            rig.audio.idle(t + secs(1));
            rig.audio.idle(t + secs(1) + AUDIO_IDLE_CLOSE);
            assert!(rig.audio.stream_closed(), "nothing plays while muted, so the device closes");
            rig.audio.set_muted(false, t + secs(50));
            assert_eq!(rig.opens.get(), 1, "the show opens it again");
            assert_eq!(rig.audio.playing(), 1);
            assert_eq!(rig.frame_heard(), Some(50 * FRAMES_PER_SECOND as i64));
        }

        #[test]
        fn a_cue_after_the_show_replaces_the_music_under_the_primary_voice_policy_as_it_would_have_unmuted() {
            let mut rig = rig(VoicePolicy::ReplacePrimary, false);
            let t = Instant::now();
            assert!(rig.audio.play_music(t));
            rig.audio.set_muted(true, t + secs(1));
            rig.audio.set_muted(false, t + secs(2));
            assert!(rig.audio.play_cue("kettei"));
            assert_eq!(rig.audio.playing(), 1);
            assert_eq!(rig.frame_heard(), None, "the cue is the only voice: the music is gone");
        }

        #[test]
        fn a_position_falls_on_a_whole_frame_and_past_the_end_leaves_nothing() {
            let (_, pcm) = prepare_all(members()).unwrap().into_iter().find(|(name, _)| name == MUSIC_MEMBER).unwrap();
            let from = pcm.resumed_at(Duration::from_millis(1234));
            assert_eq!(from.pos, 2 * 123, "123 whole frames of two samples");
            assert_eq!(from.duration, pcm.duration - Duration::from_millis(1234));
            assert_eq!(pcm.resumed_at(secs(TRACK_SECONDS as u64 + 5)).pos, pcm.data.len());
        }
    }
}
