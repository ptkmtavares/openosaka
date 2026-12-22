//! Presentation-only mod content in the real imported world.
mod ambience;
mod catalog;
mod debugging;
mod gifts;
mod items;
mod reactions;
mod rules;
mod sounds;

use std::fs;
use std::path::{Path, PathBuf};

use openosaka_content::ContentStore;
use openosaka_import::modpack;
use openosaka_runtime::session::{Session, SessionConfig, WorldState};
use serde_json::Value;

/// A source folder `<scratch>/source/<id>` with a `mod.toml` and the rule file `rules/<file>.luau`.
pub(super) fn rules_mod(scratch: &Path, id: &str, file: &str, rules: &str) -> PathBuf {
    let source = scratch.join("source").join(id);
    fs::create_dir_all(source.join("rules")).unwrap();
    fs::write(source.join("mod.toml"), format!("api = 5\nid = \"{id}\"\nname = \"{id}\"\nversion = \"1.0.0\"\n"))
        .unwrap();
    fs::write(source.join("rules").join(format!("{file}.luau")), rules).unwrap();
    source
}

// Change only the JSON chunk of the generated, original-free glTF; the binary buffers stay intact.
fn rename_starter(path: &Path, material: bool) {
    let bytes = fs::read(path).expect("read starter GLB");
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let mut json: Value = serde_json::from_slice(&bytes[20..20 + json_len]).expect("starter JSON");
    json["nodes"][0]["name"] = "clothBlue".into();
    if material {
        json["materials"][0]["name"] = "osaka2003E_m1".into();
    }
    let mut encoded = serde_json::to_vec(&json).unwrap();
    while !encoded.len().is_multiple_of(4) {
        encoded.push(b' ');
    }
    let length = 20 + encoded.len() + bytes.len() - 20 - json_len;
    let mut out = Vec::with_capacity(length);
    out.extend_from_slice(&bytes[..8]);
    out.extend_from_slice(&(length as u32).to_le_bytes());
    out.extend_from_slice(&(encoded.len() as u32).to_le_bytes());
    out.extend_from_slice(&bytes[16..20]);
    out.extend_from_slice(&encoded);
    out.extend_from_slice(&bytes[20 + json_len..]);
    fs::write(path, out).expect("write renamed starter");
}

/// The stock state of a session, owned so that it outlives the session.
struct Stock {
    rng: u32,
    pose_digest: u64,
    money: u32,
    items: Vec<String>,
}

fn stock(state: &WorldState<'_>) -> Stock {
    Stock {
        rng: state.rng,
        pose_digest: state.pose_digest,
        money: state.money,
        items: state.items.iter().map(|&item| item.to_owned()).collect(),
    }
}

fn assert_stock_equal(a: &Stock, b: &Stock) {
    assert_eq!(a.rng, b.rng, "stock random stream");
    assert_eq!(a.pose_digest, b.pose_digest, "stock actor pose");
    assert_eq!(a.money, b.money);
    assert_eq!(a.items, b.items);
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn mod_platform_world_decor() {
    let scratch = openosaka_testkit::Scratch::new("mod-platform-world-decor");
    let content = openosaka_testkit::content();
    let mods = scratch.join("mods");
    let source = scratch.join("source");
    modpack::init_decor("marker", &source).expect("create decor starter");
    fs::write(
        source.join("decor/marker.toml"),
        "position = [0.0, 25.0, 0.0]\ncycle_ticks = 120\n[[animations]]\nclip = \"bob\"\nweight = 1\n",
    )
    .unwrap();
    fs::remove_file(source.join("anims/openosaka-mod/marker/decor/marker/still.glb")).unwrap();
    rename_starter(&source.join("models/openosaka-mod/marker/decor/marker.glb"), true);
    rename_starter(&source.join("anims/openosaka-mod/marker/decor/marker/bob.glb"), false);
    modpack::check(&content, &mods, &source, None).expect("check starter");
    modpack::add(&content, &mods, &source).expect("install starter");
    let decorated = ContentStore::open_with_mods(&content, &mods).expect("open decorated content");
    assert_eq!(decorated.room_decorations().len(), 1);
    let base = ContentStore::open(&content).expect("open base content");
    let config = SessionConfig::new(12345);

    let baseline = Session::with(&base, &config, |session| {
        session.step(61)?;
        Ok(stock(&session.state()))
    })
    .expect("base world");
    let (batched, midpoint) = Session::with(&decorated, &config, |session| {
        session.step(1)?;
        let first = session.frame()?;
        let draw = first
            .scene
            .draws
            .iter()
            .find(|draw| {
                draw.source_transform_name == "clothBlue"
                    && draw.material.name == "osaka2003E_m1"
                    && draw.vertex_count == 3
            })
            .expect("decoration draw");
        let start = draw.world[13];
        assert!((start - 25.0).abs() < 0.01, "initial marker height: {start}");
        let redraw = session.frame()?;
        let again = redraw
            .scene
            .draws
            .iter()
            .find(|draw| {
                draw.source_transform_name == "clothBlue"
                    && draw.material.name == "osaka2003E_m1"
                    && draw.vertex_count == 3
            })
            .expect("redrawn decoration");
        assert_eq!(again.world[13], start, "redraw must not advance animation");
        session.step(60)?;
        let frame = session.frame()?;
        let draw = frame
            .scene
            .draws
            .iter()
            .find(|draw| {
                draw.source_transform_name == "clothBlue"
                    && draw.material.name == "osaka2003E_m1"
                    && draw.vertex_count == 3
            })
            .expect("animated decoration");
        let midpoint = draw.world[13];
        assert!((midpoint - 29.0).abs() < 0.01, "mid-cycle marker height: {midpoint}");
        Ok((stock(&session.state()), midpoint))
    })
    .expect("decorated world");
    assert_stock_equal(&baseline, &batched);
    let incremental = Session::with(&decorated, &config, |session| {
        for _ in 0..61 {
            session.step(1)?;
            let _ = session.frame()?;
        }
        let frame = session.frame()?;
        let draw = frame
            .scene
            .draws
            .iter()
            .find(|draw| {
                draw.source_transform_name == "clothBlue"
                    && draw.material.name == "osaka2003E_m1"
                    && draw.vertex_count == 3
            })
            .expect("incremental decoration");
        assert!((draw.world[13] - midpoint).abs() < 0.001, "batched and incremental samples");
        Ok(stock(&session.state()))
    })
    .expect("incremental world");
    assert_stock_equal(&batched, &incremental);
    assert!(modpack::set_enabled(&mods, "marker", false).expect("disable decoration"));
    let disabled = ContentStore::open_with_mods(&content, &mods).expect("reopen content");
    assert!(disabled.room_decorations().is_empty());
    let after = Session::with(&disabled, &config, |session| {
        session.step(61)?;
        let frame = session.frame()?;
        assert!(
            !frame.scene.draws.iter().any(|draw| draw.source_transform_name == "clothBlue"
                && draw.material.name == "osaka2003E_m1"
                && draw.vertex_count == 3),
            "disabled marker must not draw"
        );
        Ok(stock(&session.state()))
    })
    .expect("world after disable");
    assert_stock_equal(&baseline, &after);
}
