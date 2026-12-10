//! The clock, the lighting and the sound cues in the real imported world: a mod changes them and the session follows.
use std::fs;
use std::path::{Path, PathBuf};

use openosaka_content::ContentStore;
use openosaka_import::modpack;
use openosaka_runtime::session::{Command, EventKind, Session, SessionConfig};
use openosaka_sim::AudioEvent;
use openosaka_testkit::Scratch;

/// A clock that starts at 06:00, a shop that opens with the chime, and a lighting and sound walker set that still load.
const AMBIENCE: &str = r#"
data:modify { type = "world", name = "world", start_seconds = 21600, start_ratio = 60 }
data:modify { type = "cue", name = "shop_open", key = "chime" }
data:modify { type = "palette", name = "noon", vectors = { { 0.5, 0.5, 0.5, 1 }, { 0.5, 0.5, 0.5, 1 }, { 0.5, 0.5, 0.5, 1 }, { 0.5, 0.5, 0.5, 1 } } }
data:remove { type = "sound_element", name = "furin_root" }
data:extend { { type = "sound_element", name = "party_root", before = "room_root" } }
"#;

/// A source folder `<scratch>/source/<id>` with an API 3 `mod.toml` and the rule file `rules/ambience.luau`.
fn ambience_mod(scratch: &Path, id: &str, rules: &str) -> PathBuf {
    let source = scratch.join("source").join(id);
    fs::create_dir_all(source.join("rules")).unwrap();
    fs::write(source.join("mod.toml"), format!("api = 3\nid = \"{id}\"\nname = \"{id}\"\nversion = \"1.0.0\"\n"))
        .unwrap();
    fs::write(source.join("rules/ambience.luau"), rules).unwrap();
    source
}

/// The clock the session starts at, and the cues raised while the shop offers an item.
fn observe(store: &ContentStore) -> (f32, Vec<String>) {
    Session::with(store, &SessionConfig::new(7), |session| {
        let start = session.state().clock.seconds;
        session.command(Command::ForceOffer("greenCap".to_owned())).expect("offer");
        session.step(300)?;
        let cues = session
            .drain_events()
            .filter_map(|event| match event.kind {
                EventKind::Audio(AudioEvent::Cue(key)) => Some(key.to_owned()),
                _ => None,
            })
            .collect();
        Ok((start, cues))
    })
    .expect("the world runs")
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_mod_moves_the_clock_and_changes_the_cue_of_the_shop() {
    let scratch = Scratch::new("mod-ambience");
    let content = openosaka_testkit::content();
    let mods = scratch.join("mods");
    let (stock_start, stock_cues) = observe(&ContentStore::open_with_mods(&content, &mods).unwrap());
    assert_eq!(stock_start, 64800.0);
    assert!(stock_cues.iter().any(|key| key == "tvJingle"), "{stock_cues:?}");

    modpack::add(&content, &mods, &ambience_mod(&scratch, "ambience", AMBIENCE)).expect("install the mod");
    let store = ContentStore::open_with_mods(&content, &mods).unwrap();
    assert_eq!(store.mods().len(), 1, "{:?}", store.warnings());
    let (start, cues) = observe(&store);
    assert_eq!(start, 21600.0, "the clock starts where the mod says");
    assert!(cues.iter().any(|key| key == "chime") && !cues.iter().any(|key| key == "tvJingle"), "{cues:?}");
}
