//! The engine over a device that is nowhere: when its stream pauses and its device closes, what a failed reopen leaves,
//! and what muting does to voices and music. The test drains the device's mixer itself, so what is heard says where
//! each voice plays from.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rodio::mixer::{MixerSource, mixer};
use rodio::{ChannelCount, SampleRate};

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
    let samples =
        (0..TRACK_SECONDS * FRAMES_PER_SECOND).flat_map(|frame| [i16::try_from(frame + 1).unwrap(); 2]).collect();
    let rate = u32::try_from(FRAMES_PER_SECOND).unwrap();
    cues.chain([Member { name: MUSIC_MEMBER.into(), channels: 2, sample_rate: rate, samples }]).collect()
}

type Drain = Rc<RefCell<Option<MixerSource>>>;

/// An engine over a stereo device of [`FRAMES_PER_SECOND`], opened again by the same kind of device (or not at all).
struct Rig {
    audio: Audio,
    drain: Drain,
    opens: Rc<Cell<u32>>,
}

fn device(drain: &Drain) -> Live {
    let channels = ChannelCount::MIN.saturating_add(1);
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
    assert!(audio.enabled() && audio.audible(), "a closed device is still a device: it opens for the next voice");
    assert_eq!(rig.opens.get(), 0);
    assert!(audio.play_cue("kettei"), "a closed device still takes a voice");
    assert_eq!(rig.opens.get(), 1, "and was opened for it");
    assert!(audio.stream_running() && !audio.stream_closed());
    assert_eq!(audio.playing(), 1);
    audio.play_cue("kettei");
    assert_eq!(rig.opens.get(), 1, "an open device is not opened again");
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
    assert_eq!(audio.idle(start + 4 * AUDIO_IDLE_CLOSE), Some(AUDIO_IDLE_PAUSE), "the clock restarts when it ended");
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
    assert!(!audio.stream_closed() && !audio.stream_running(), "closing would end the voice the game will resume");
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
    assert_eq!(rig.frame_heard(), Some(20 * FRAMES_PER_SECOND as i64), "10 s before the pause and 10 s after it");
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
