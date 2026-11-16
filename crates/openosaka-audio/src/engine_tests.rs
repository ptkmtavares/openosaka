//! The engine over a device that is nowhere: when its stream pauses and its device closes, what a failed reopen leaves,
//! and what muting does to voices.

use std::cell::Cell;
use std::rc::Rc;

use super::*;
use crate::output::Reopen;

fn members() -> Vec<Member> {
    CUES.iter()
        .map(|&(_, name)| Member { name: name.into(), channels: 1, sample_rate: 44100, samples: vec![0; 4] })
        .collect()
}

/// An engine over a virtual device that is opened again by another one (or not at all), counting the times it is.
struct Rig {
    audio: Audio,
    opens: Rc<Cell<u32>>,
}

fn rig(policy: VoicePolicy, reopen_fails: bool) -> Rig {
    let opens = Rc::new(Cell::new(0));
    let counted = Rc::clone(&opens);
    let reopen: Reopen = Box::new(move || {
        counted.set(counted.get() + 1);
        if reopen_fails { Err("no device".to_owned()) } else { Ok(Live::virtual_device()) }
    });
    let output = Output::new(Live::virtual_device(), reopen);
    Rig { audio: Audio::with_output(prepare_all(members()).unwrap(), 100, policy, Some(output)), opens }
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
    audio.set_paused(true);
    audio.idle(start);
    audio.idle(start + AUDIO_IDLE_PAUSE);
    assert!(!audio.stream_running());
    audio.set_paused(false);
    assert!(audio.stream_running(), "the paused voice plays on, so the stream must run");
}

#[test]
fn an_engine_without_a_device_has_nothing_to_pause_or_close() {
    let audio = Audio::open(false, 100, VoicePolicy::Parallel, members()).unwrap();
    let start = Instant::now();
    audio.idle(start + 10 * AUDIO_IDLE_CLOSE);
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
fn a_voice_paused_with_the_game_keeps_the_device_open_however_long_the_game_stays_paused() {
    let Rig { audio, .. } = rig(VoicePolicy::Parallel, false);
    let start = Instant::now();
    assert!(audio.play_cue("kettei"));
    audio.set_paused(true);
    audio.idle(start);
    audio.idle(start + AUDIO_IDLE_PAUSE);
    audio.idle(start + 10 * AUDIO_IDLE_CLOSE);
    assert!(!audio.stream_closed() && !audio.stream_running(), "closing would end the voice the game will resume");
    audio.set_paused(false);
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
    assert!(!rig.audio.play_music());
    assert_eq!(rig.opens.get(), 1, "one attempt, one report");
    assert_eq!(rig.audio.playing(), 0);
}

#[test]
fn a_muted_engine_stops_its_voices_refuses_new_ones_and_plays_nothing_late_when_unmuted() {
    let Rig { audio, .. } = rig(VoicePolicy::Parallel, false);
    assert!(audio.audible());
    assert!(audio.play_cue("kettei"));
    audio.set_muted(true);
    assert!(audio.muted() && !audio.audible(), "a muted engine is not heard, so a frontend may batch");
    assert_eq!(audio.playing(), 0, "muting stops what plays");
    assert!(!audio.stream_running(), "and there is nothing for the stream to do");
    assert!(!audio.play_cue("kettei") && !audio.play_menu_cue("kettei"));
    assert_eq!(audio.playing(), 0);
    audio.set_muted(true);
    audio.set_muted(false);
    assert!(audio.audible());
    assert_eq!(audio.playing(), 0, "what came due while it was muted is not played late");
    assert!(!audio.stream_running(), "the stream waits for the next voice");
    assert!(audio.play_cue("kettei"), "sound is back at once");
    assert!(audio.stream_running());
}

#[test]
fn a_muted_engine_closes_its_device_after_the_long_idle_and_the_show_plays_on_a_device_opened_again() {
    let Rig { audio, opens } = rig(VoicePolicy::Parallel, false);
    let start = Instant::now();
    assert!(audio.play_cue("kettei"));
    audio.set_muted(true);
    audio.idle(start);
    audio.idle(start + AUDIO_IDLE_CLOSE);
    assert!(audio.stream_closed(), "nothing plays while muted, so the device closes");
    audio.set_muted(false);
    assert!(audio.stream_closed(), "the show opens nothing: the next voice does");
    assert!(audio.play_cue("kettei"));
    assert_eq!(opens.get(), 1);
    assert!(audio.stream_running());
}
