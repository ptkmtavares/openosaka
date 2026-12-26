//! A pulled engine: the sound a recording takes, in its own time.

use std::time::Duration;

use openosaka_audio::{Audio, PULLED_CHANNELS, PULLED_RATE, VoicePolicy};
use openosaka_content::{CUES, MUSIC_MEMBER, Member};

/// Samples of one picture at 60 a second.
const UPDATE: usize = (PULLED_RATE / 60) as usize * PULLED_CHANNELS as usize;

fn member(name: &str, channels: u16, samples: Vec<i16>) -> Member {
    Member { name: name.to_owned(), channels, sample_rate: PULLED_RATE, samples }
}

/// The cues, silent; a mono and a stereo sound; and two seconds of music whose frame `f` holds `f % 16000 + 1`.
fn engine(volume: u8) -> Audio {
    let mut members: Vec<Member> = CUES.iter().map(|&(_, name)| member(name, 1, vec![0; 4])).collect();
    members.push(member("BEEP", 1, vec![16384; 1000]));
    members.push(member("PAIR", 2, [8192, -8192].repeat(600)));
    let music = (0..2 * PULLED_RATE).flat_map(|frame| [(frame % 16000 + 1) as i16; 2]).collect();
    members.push(member(MUSIC_MEMBER, 2, music));
    Audio::pulled(true, volume, VoicePolicy::ReplacePrimary, members).expect("the members load")
}

fn pull(audio: &Audio, samples: usize) -> Vec<f32> {
    let mut out = vec![f32::NAN; samples];
    audio.pull(&mut out);
    out
}

/// The interleaved samples of `audio` that are not silence: where the first is, how many there are and their values.
fn heard(audio: &[f32]) -> (Option<usize>, usize, Vec<f32>) {
    let mut values: Vec<f32> = audio.iter().copied().filter(|&sample| sample != 0.0).collect();
    let count = values.len();
    values.dedup();
    (audio.iter().position(|&sample| sample != 0.0), count, values)
}

#[test]
fn a_sound_is_heard_from_the_first_sample_taken_after_it_started() {
    for (name, volume, sound, expected) in [
        ("a mono sound on both channels", 100, "BEEP", (2000, vec![0.5])),
        ("at half the volume", 50, "BEEP", (2000, vec![0.25])),
        ("a stereo sound keeps its sides from its start", 100, "PAIR", (1200, [0.25, -0.25].repeat(600))),
    ] {
        let audio = engine(volume);
        assert_eq!(heard(&pull(&audio, 3 * UPDATE)).1, 0, "{name}: silence before it");
        assert!(audio.play_cue(sound), "{name}");
        let out = pull(&audio, 3 * UPDATE);
        let (first, count, values) = heard(&out);
        assert_eq!((first, count, values), (Some(0), expected.0, expected.1), "{name}");
    }
}

#[test]
fn the_clock_is_the_sound_taken() {
    let mut audio = engine(100);
    let start = audio.now();
    assert!(audio.play_music(audio.now()));
    pull(&audio, 60 * UPDATE);
    assert_eq!(audio.now() - start, Duration::from_secs(1), "sixty pictures of sound are a second");
    // Muted for half a second, the music comes back where it would be had it played on.
    audio.set_muted(true, audio.now());
    pull(&audio, 30 * UPDATE);
    audio.set_muted(false, audio.now());
    let frame = 90 * UPDATE / 2;
    let out = pull(&audio, UPDATE);
    assert_eq!(out[0], (frame % 16000 + 1) as f32 / 32768.0, "from frame {frame} of the track");
}

#[test]
fn a_long_silence_and_sound_switched_off_leave_no_device_to_reopen() {
    let mut audio = engine(100);
    assert_eq!(audio.idle(audio.now() + Duration::from_secs(3600)), None, "nothing to pause or close");
    assert!(audio.play_cue("BEEP"));
    assert_eq!(heard(&pull(&audio, UPDATE)).0, Some(0), "after the idle time");
    audio.set_enabled(false).expect("switching off");
    assert!(!audio.play_cue("BEEP"));
    assert_eq!(heard(&pull(&audio, UPDATE)).1, 0);
    audio.set_enabled(true).expect("switching on opens no device");
    assert!(audio.play_cue("BEEP"));
    assert_eq!(heard(&pull(&audio, UPDATE)).0, Some(0));
}
