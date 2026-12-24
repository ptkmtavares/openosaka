//! The sound members of the imported base content, and the fallback when a mod's sounds fail after its build.

use openosaka_audio::{Audio, MusicSource, VoicePolicy, load_content_members};
use openosaka_content::{CUES, ContentStore, MUSIC_MEMBER, Member, Origin};
use openosaka_testkit::Scratch;

use crate::support::write_mod_layer;

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn loads_all_cues_from_content_store_and_the_ending_track_on_demand() {
    let store = ContentStore::open(&openosaka_testkit::content()).expect("open content store");
    let mut members = load_content_members(&store).expect("load content members");
    assert!(members.len() >= CUES.iter().map(|(_, member)| member).collect::<std::collections::HashSet<_>>().len());
    for m in &members {
        assert_eq!(m.sample_rate, 48_000, "{}", m.name);
        assert!(!m.samples.is_empty(), "{}", m.name);
        assert_eq!(m.channels, 1, "{}", m.name);
        assert_eq!(m.samples.capacity(), m.samples.len(), "{}: spare capacity", m.name);
    }

    members.push(Member { name: "MOD_CUSTOM_BEEP".into(), channels: 1, sample_rate: 48_000, samples: vec![0; 480] });
    let mut audio = Audio::open(false, 80, VoicePolicy::ReplacePrimary, members).expect("open audio");
    for &(cue, member) in &CUES {
        assert!(audio.has_cue(cue), "cue {cue} must resolve");
        assert!(audio.has_cue(member), "member {member} must resolve directly");
    }
    assert!(!audio.has_music(), "the ending track is not loaded at open");
    assert!(audio.has_cue("MOD_CUSTOM_BEEP"), "extra mod member must resolve");
    assert!(!audio.play_cue("MOD_CUSTOM_BEEP"));
    assert!(!audio.has_cue("NONEXISTENT_CUE"));

    let music = MusicSource::from_store(&store).decode().expect("decode the ending track");
    assert_eq!((music.name.as_str(), music.channels, music.sample_rate), (MUSIC_MEMBER, 2, 48_000));
    assert!(!music.samples.is_empty());
    assert_eq!(music.samples.capacity(), music.samples.len(), "the ending track holds no spare capacity");

    audio.load_music(MusicSource::from_store(&store));
    assert!(audio.music_requested());
    assert!(!audio.has_music(), "the decode runs on its own thread");
    audio.play_music(std::time::Instant::now()); // no device: nothing plays, the decoded track is taken
    assert!(audio.has_cue(MUSIC_MEMBER), "ending track must resolve once loaded");
    audio.unload_music();
    assert!(!audio.has_music());
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn bad_mod_sound_does_not_fail_all_members() {
    let content = openosaka_testkit::content();
    let root = Scratch::new("badmod");
    let mods = root.join("mods");
    // A new sound that stays good (a base sound, already valid Opus), a new sound that goes bad, and a replacement of a
    // base sound that goes bad.
    let good = std::fs::read(content.join("base/sounds/HELI2.opus")).expect("a valid base sound to copy");
    write_mod_layer(
        &root,
        "base",
        &[
            ("sounds/GOODBEEP.wav", b"source".to_vec()),
            ("sounds/BADBEEP.wav", b"source".to_vec()),
            ("sounds/HELI2.wav", b"source".to_vec()),
        ],
        &[
            ("GOODBEEP", good),
            ("BADBEEP", b"corrupted after the build".to_vec()),
            ("HELI2", b"corrupted after the build".to_vec()),
        ],
    );

    let base_only = ContentStore::open_with_mods(&content, &root.join("no-mods")).expect("base store");
    let base_members = load_content_members(&base_only).expect("base members");
    let store = ContentStore::open_with_mods(&content, &mods).expect("store with the mod");
    assert_eq!(store.mods().len(), 1);
    assert_eq!(store.origin("sounds/HELI2"), Some(Origin::Mod("base")));
    let members = load_content_members(&store).expect("a bad mod sound must not fail the rest");

    assert_eq!(members.len(), base_members.len() + 1, "the good mod sound is added, the bad one is not");
    assert!(members.iter().any(|m| m.name == "GOODBEEP" && m.sample_rate == 48_000));
    assert!(!members.iter().any(|m| m.name == "BADBEEP"));
    let heli =
        |all: &[Member]| all.iter().find(|m| m.name == "HELI2").map(|m| (m.channels, m.sample_rate, m.samples.clone()));
    assert!(heli(&base_members).is_some());
    assert_eq!(heli(&members), heli(&base_members), "the base sound continues when the replacement is bad");
    for cue in CUES {
        assert!(members.iter().any(|m| m.name == cue.1), "{}", cue.0);
    }

    // A second broken mod above `base` must also fall through that mod to the real base sound.
    write_mod_layer(
        &root,
        "upper",
        &[("sounds/HELI2.wav", b"source".to_vec())],
        &[("HELI2", b"corrupted after the build".to_vec())],
    );
    std::fs::write(mods.join("order.txt"), "base\nupper\n").expect("order");
    let layered = ContentStore::open_with_mods(&content, &mods).expect("layered store");
    assert_eq!(layered.origin("sounds/HELI2"), Some(Origin::Mod("upper")));
    let members = load_content_members(&layered).expect("both broken mods fall back");
    assert_eq!(heli(&members), heli(&base_members));
}

/// The ending track of a mod that fails after its build is not what plays: the background decode falls back to the
/// layer below, exactly as the cues do, and decodes the same samples as the base track.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_bad_mod_ending_track_falls_back_to_the_base_track() {
    let content = openosaka_testkit::content();
    let root = Scratch::new("badmusic");
    write_mod_layer(
        &root,
        "base",
        &[("sounds/ED_MIX_MASTER.wav", b"source".to_vec())],
        &[(MUSIC_MEMBER, b"corrupted after the build".to_vec())],
    );
    let base_only = ContentStore::open_with_mods(&content, &root.join("no-mods")).expect("base store");
    let eager = MusicSource::from_store(&base_only).decode().expect("the base track");
    let store = ContentStore::open_with_mods(&content, &root.join("mods")).expect("store with the mod");
    assert_eq!(store.origin("sounds/ED_MIX_MASTER"), Some(Origin::Mod("base")));
    let source = MusicSource::from_store(&store);
    let fallback = std::thread::spawn(move || source.decode()).join().expect("the decode thread").expect("fallback");
    assert_eq!(
        (fallback.channels, fallback.sample_rate, fallback.samples),
        (eager.channels, eager.sample_rate, eager.samples)
    );
}
