//! The sound members loaded from the imported base content.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "test helpers assert by panicking; clippy.toml exempts only #[test] bodies"
)]
use std::path::{Path, PathBuf};

use openosaka_audio::{Audio, MusicSource, VoicePolicy, load_content_members, load_music_member};
use openosaka_content::{BuildRecord, CUES, ContentStore, MUSIC_MEMBER, Member, SourceHash, hash_file};

/// The imported content directory (tier 2): `OPENOSAKA_CONTENT`.
fn base_content() -> PathBuf {
    let dir = std::env::var_os("OPENOSAKA_CONTENT")
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("OPENOSAKA_CONTENT is not set: point it at the imported content directory"));
    assert!(
        dir.join("base/content.toml").is_file(),
        "OPENOSAKA_CONTENT={} holds no imported base content",
        dir.display()
    );
    dir
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn loads_all_cues_from_content_store_and_the_ending_track_on_demand() {
    let store = ContentStore::open(&base_content()).expect("open content store");
    let mut members = load_content_members(&store).expect("load content members");
    assert_eq!(members.len(), 24, "every sound but the ending track");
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

    let started = std::time::Instant::now();
    let music = load_music_member(&store).expect("decode the ending track");
    println!("ending track decoded in {:?}", started.elapsed());
    assert_eq!((music.name.as_str(), music.channels, music.sample_rate), (MUSIC_MEMBER, 2, 48_000));
    assert!(!music.samples.is_empty());
    assert_eq!(music.samples.capacity(), music.samples.len(), "the ending track holds no spare capacity");

    let started = std::time::Instant::now();
    audio.load_music(MusicSource::from_store(&store));
    println!("Audio::load_music returned in {:?}", started.elapsed());
    assert!(audio.music_requested());
    assert!(!audio.has_music(), "the decode runs on its own thread");
    audio.play_music(); // no device: nothing plays, the decoded track is taken
    assert!(audio.has_cue(MUSIC_MEMBER), "ending track must resolve once loaded");
    audio.unload_music();
    assert!(!audio.has_music());
}

/// Canonical PCM16 mono WAV of a 440 Hz tone, 0.2 s at 22.05 kHz.
fn tone_wav() -> Vec<u8> {
    let samples: Vec<i16> = (0..4410)
        .map(|n| ((f64::from(n) * 440.0 * std::f64::consts::TAU / 22_050.0).sin() * 10_000.0) as i16)
        .collect();
    let data_len = (samples.len() * 2) as u32;
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    for field in [
        16u32.to_le_bytes().to_vec(),
        1u16.to_le_bytes().to_vec(),
        1u16.to_le_bytes().to_vec(),
        22_050u32.to_le_bytes().to_vec(),
        44_100u32.to_le_bytes().to_vec(),
        2u16.to_le_bytes().to_vec(),
        16u16.to_le_bytes().to_vec(),
    ] {
        out.extend_from_slice(&field);
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("test-openosaka-audio-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

/// Writes a fresh mod layer as `mod build` leaves it, through openosaka-content's public contract: the source folder
/// holds `sources` (their digests go to `build.toml`), and the built layer holds one Opus file per `sounds` entry.
fn write_mod_layer(root: &Path, id: &str, sources: &[(&str, Vec<u8>)], sounds: &[(&str, Vec<u8>)]) {
    let source = root.join("mods").join(id);
    let built = root.join("mods/.built").join(id);
    let recorded: Vec<SourceHash> = sources
        .iter()
        .map(|(rel, bytes)| {
            let path = source.join(rel);
            std::fs::create_dir_all(path.parent().expect("a file has a directory")).expect("source dir");
            std::fs::write(&path, bytes).expect("source file");
            SourceHash { path: (*rel).to_owned(), blake3: hash_file(&path).expect("hash the source") }
        })
        .collect();
    std::fs::create_dir_all(built.join("sounds")).expect("layer dirs");
    std::fs::write(built.join("mod.toml"), format!("api = 1\nid = \"{id}\"\nname = \"Sounds\"\nversion = \"1.0.0\"\n"))
        .expect("mod.toml");
    let mut manifest = String::from("format = 1\ncursors = []\n");
    for (name, bytes) in sounds {
        let file = built.join(format!("sounds/{name}.opus"));
        std::fs::write(&file, bytes).expect("sound");
        let digest = hash_file(&file).expect("hash the sound");
        manifest.push_str(&format!(
            "\n[[resources]]\nlogical = \"sounds/{name}\"\nfile = \"sounds/{name}.opus\"\nblake3 = \"{digest}\"\n"
        ));
    }
    std::fs::write(built.join("content.toml"), manifest).expect("content.toml");
    BuildRecord { api: 1, importer: "audio-test-fixture".to_owned(), sources: recorded }
        .write(&built)
        .expect("build.toml");
    std::fs::write(root.join("mods/order.txt"), format!("{id}\n")).expect("order.txt");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn bad_mod_sound_does_not_fail_all_members() {
    let content = base_content();
    let root = scratch("badmod");
    let mods = root.join("mods");
    // A new sound that stays good (a base sound, already valid Opus), a new sound that goes bad, and a replacement of a
    // base sound that goes bad.
    let good = std::fs::read(content.join("base/sounds/HELI2.opus")).expect("a valid base sound to copy");
    write_mod_layer(
        &root,
        "sounds-mod",
        &[("sounds/GOODBEEP.wav", tone_wav()), ("sounds/BADBEEP.wav", tone_wav()), ("sounds/HELI2.wav", tone_wav())],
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
    assert_eq!(store.origin("sounds/HELI2"), Some("sounds-mod"));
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
    let _ = std::fs::remove_dir_all(&root);
}

/// The ending track of a mod that fails after its build is not what plays: the background decode falls back to the
/// layer below, exactly as the cues do, and decodes the same samples as the base track.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_bad_mod_ending_track_falls_back_to_the_base_track() {
    let content = base_content();
    let root = scratch("badmusic");
    write_mod_layer(
        &root,
        "music-mod",
        &[("sounds/ED_MIX_MASTER.wav", tone_wav())],
        &[(MUSIC_MEMBER, b"corrupted after the build".to_vec())],
    );
    let base_only = ContentStore::open_with_mods(&content, &root.join("no-mods")).expect("base store");
    let eager = load_music_member(&base_only).expect("the base track");
    let store = ContentStore::open_with_mods(&content, &root.join("mods")).expect("store with the mod");
    assert_eq!(store.origin("sounds/ED_MIX_MASTER"), Some("music-mod"));
    let source = MusicSource::from_store(&store);
    let fallback = std::thread::spawn(move || source.decode()).join().expect("the decode thread").expect("fallback");
    assert_eq!(
        (fallback.channels, fallback.sample_rate, fallback.samples),
        (eager.channels, eager.sample_rate, eager.samples)
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn bad_base_sound_is_still_an_error() {
    let root = scratch("badbase");
    let base = root.join("content/base");
    std::fs::create_dir_all(base.join("sounds")).expect("base dirs");
    std::fs::write(base.join("sounds/BROKEN.opus"), b"not opus").expect("broken sound");
    let digest = hash_file(&base.join("sounds/BROKEN.opus")).expect("hash the sound");
    let manifest = format!(
        "format = 1\ncursors = []\n\n[[resources]]\nlogical = \"sounds/BROKEN\"\nfile = \"sounds/BROKEN.opus\"\nblake3 = \"{digest}\"\n"
    );
    std::fs::write(base.join("content.toml"), manifest).expect("base content.toml");
    let store = ContentStore::open_with_mods(&root.join("content"), &root.join("mods")).expect("store");
    let error = load_content_members(&store).expect_err("a base sound that fails stays an error");
    assert!(error.to_string().contains("BROKEN") || error.to_string().contains("opus"), "{error}");
    let _ = std::fs::remove_dir_all(&root);
}
