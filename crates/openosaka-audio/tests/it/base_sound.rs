//! A base sound that fails to decode is an error, not a skipped member.

use openosaka_audio::{AudioError, MusicSource, load_content_members};
use openosaka_content::{ContentError, ContentStore, hash_file};
use openosaka_testkit::Scratch;

#[test]
fn bad_base_sound_is_an_error() {
    let root = Scratch::new("badbase");
    let base = root.join("content/base");
    std::fs::create_dir_all(base.join("sounds")).expect("base dirs");
    std::fs::write(base.join("sounds/BROKEN.opus"), b"not opus").expect("broken sound");
    let digest = hash_file(&base.join("sounds/BROKEN.opus")).expect("hash the sound");
    let manifest = format!(
        "format = 2\ncursors = []\n\n[[resources]]\nlogical = \"sounds/BROKEN\"\nfile = \"sounds/BROKEN.opus\"\nblake3 = \"{digest}\"\n"
    );
    std::fs::write(base.join("content.toml"), manifest).expect("base content.toml");
    let store = ContentStore::open_with_mods(&root.join("content"), &root.join("mods")).expect("store");
    let error = load_content_members(&store).expect_err("a base sound that fails stays an error");
    assert!(
        matches!(&error, AudioError::Content(ContentError::Format(message)) if message.contains("BROKEN")),
        "{error}"
    );
}

#[test]
fn bad_base_ending_music_is_an_error() {
    let root = Scratch::new("badbasemusic");
    let base = root.join("content/base");
    std::fs::create_dir_all(base.join("sounds")).expect("base dirs");
    let sound = base.join("sounds/ED_MIX_MASTER.opus");
    std::fs::write(&sound, b"not opus").expect("broken music");
    let digest = hash_file(&sound).expect("hash the music");
    let manifest = format!(
        "format = 2\ncursors = []\n\n[[resources]]\nlogical = \"sounds/ED_MIX_MASTER\"\nfile = \"sounds/ED_MIX_MASTER.opus\"\nblake3 = \"{digest}\"\n"
    );
    std::fs::write(base.join("content.toml"), manifest).expect("base content.toml");
    let store = ContentStore::open_with_mods(&root.join("content"), &root.join("mods")).expect("store");
    assert!(MusicSource::from_store(&store).decode().is_err(), "bad base music must not be skipped");
}
