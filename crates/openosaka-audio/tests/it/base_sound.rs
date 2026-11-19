//! A base sound that fails to decode is an error, not a skipped member.

use openosaka_audio::load_content_members;
use openosaka_content::{ContentStore, hash_file};
use openosaka_testkit::Scratch;

#[test]
fn bad_base_sound_is_still_an_error() {
    let root = Scratch::new("badbase");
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
}
