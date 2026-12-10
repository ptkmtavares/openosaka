//! The shop's rules in the real imported world: a mod adds an accessory, a piece of clothing and a room item with the assets
//! the game already has, the actor owns and wears them, a save keeps them while the mod is off, and a reference to an asset
//! that is not there keeps the mod out.
use std::fs;
use std::path::{Path, PathBuf};

use openosaka_config::{Persistence, SaveName};
use openosaka_content::ContentStore;
use openosaka_import::modpack;
use openosaka_runtime::session::{Command, Profile, Session, SessionConfig, WorldState};
use openosaka_testkit::Scratch;

/// An accessory that shows the node of an existing cap, a garment that reuses a skirt and an existing texture, and a room
/// item with no scene of its own.
const SHOP_RULES: &str = r#"
data:extend {
  { type = "item", name = "zzCap", class = "accessory", price = 100 },
  { type = "accessory", name = "zzCap", node = "cap_Mugiwara", bucket = 0 },
  { type = "item", name = "zzDress", class = "clothing", price = 200 },
  { type = "garment", name = "zzDress", ordinary_excluded = false, node = "miniSkirt", alternative = 0,
    pairs = { { "miniSkirt_m4", "clothHatan.tga" } } },
  { type = "item", name = "zzCoupon", class = "room", price = 300 },
}
data:modify { type = "item", name = "milk", price = 1 }
-- The actor wears `clothDefault` from the start, so the scene applies these at the first update.
data:modify { type = "garment", name = "clothDefault", node = "miniSkirt",
  pairs = { { "miniSkirt_m4", "clothHatan.tga" }, { "osaka2003E_m1", "osaka_skinHatan.tga" } } }
"#;

/// A source folder `<scratch>/source/<id>` with an API 3 `mod.toml` and the rule file `rules/shop.luau`.
fn shop_mod(scratch: &Path, id: &str, rules: &str) -> PathBuf {
    let source = scratch.join("source").join(id);
    fs::create_dir_all(source.join("rules")).unwrap();
    fs::write(source.join("mod.toml"), format!("api = 3\nid = \"{id}\"\nname = \"{id}\"\nversion = \"1.0.0\"\n"))
        .unwrap();
    fs::write(source.join("rules/shop.luau"), rules).unwrap();
    source
}

fn owned(state: &WorldState, key: &str) -> bool {
    state.items.contains(&key)
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_mod_item_can_be_owned_worn_and_dressed_with_the_game_assets() {
    let scratch = Scratch::new("mod-items-session");
    let content = openosaka_testkit::content();
    let mods = scratch.join("mods");
    modpack::add(&content, &mods, &shop_mod(&scratch, "shopkeeper", SHOP_RULES)).expect("install the shop mod");
    let store = ContentStore::open_with_mods(&content, &mods).unwrap();
    assert_eq!(store.mods().len(), 1, "{:?}", store.warnings());

    Session::with(&store, &SessionConfig::new(7), |session| {
        for key in ["zzCap", "zzDress", "zzCoupon"] {
            session.command(Command::GrantItem(key.to_owned())).expect("grant");
        }
        session.step(900)?;
        let state = session.state();
        for key in ["zzCap", "zzDress", "zzCoupon"] {
            assert!(owned(&state, key), "{key}: {:?}", state.items);
        }
        Ok(())
    })
    .expect("a world with the mod's items builds the scene and runs");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_save_keeps_a_mod_item_while_the_mod_is_off() {
    let scratch = Scratch::new("mod-items-save");
    let content = openosaka_testkit::content();
    let mods = scratch.join("mods");
    modpack::add(&content, &mods, &shop_mod(&scratch, "shopkeeper", SHOP_RULES)).expect("install the shop mod");
    let with_mod = ContentStore::open_with_mods(&content, &mods).unwrap();
    let profile = scratch.join("profile");
    let config = || SessionConfig {
        profile: Profile::Directory(Persistence::new(profile.clone(), SaveName::default())),
        ..SessionConfig::new(7)
    };

    Session::with(&with_mod, &config(), |session| {
        session.command(Command::SetMoney(1_000_000)).expect("money");
        session.command(Command::ForceOffer("zzCoupon".to_owned())).expect("offer");
        for _ in 0..60 {
            session.step(60)?;
            if session.state().offer.as_ref().is_some_and(|offer| offer.item == "zzCoupon") {
                break;
            }
        }
        session.command(Command::BuyOffer).expect("buy");
        for _ in 0..60 {
            session.step(60)?;
            let state = session.state();
            if owned(&state, "zzCoupon") && state.offer.is_none() {
                break;
            }
        }
        assert!(owned(&session.state(), "zzCoupon"));
        Ok(())
    })
    .expect("buy the mod item");

    let plain = ContentStore::open(&content).unwrap();
    Session::with(&plain, &config(), |session| {
        session.step(120)?;
        assert!(!owned(&session.state(), "zzCoupon"), "the item is not in the game without the mod");
        Ok(())
    })
    .expect("a world without the mod reads the save that holds the mod's item");

    Session::with(&with_mod, &config(), |session| {
        assert!(owned(&session.state(), "zzCoupon"), "the save kept the item while the mod was off");
        Ok(())
    })
    .expect("the mod comes back");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_reference_to_an_asset_the_content_lacks_keeps_the_mod_out() {
    let scratch = Scratch::new("mod-items-assets");
    let content = openosaka_testkit::content();
    let mods = scratch.join("mods");
    for (id, line, named) in [
        (
            "badnode",
            r#"data:extend { { type = "item", name = "zzCap", class = "accessory", price = 1 }, { type = "accessory", name = "zzCap", node = "noSuchNode", bucket = 0 } }"#,
            "noSuchNode",
        ),
        (
            "badtexture",
            r#"data:modify { type = "garment", name = "swim", pairs = { { "osaka2003E_m1", "noSuchTexture.tga" } } }"#,
            "noSuchTexture.tga",
        ),
        ("badclip", r#"data:modify { type = "shop", name = "shop", animate_clip = "noSuchClip" }"#, "noSuchClip"),
    ] {
        let error = modpack::add(&content, &mods, &shop_mod(&scratch, id, line)).expect_err("the build refuses it");
        let message = error.to_string();
        assert!(message.contains(named) && message.contains("does not hold"), "{id}: {message}");
    }
    assert!(!mods.join(".built").exists() || fs::read_dir(mods.join(".built")).unwrap().next().is_none());
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_layer_whose_asset_went_missing_is_left_out_when_the_game_starts() {
    let scratch = Scratch::new("mod-items-resolve");
    let content = openosaka_testkit::content();
    let mods = scratch.join("mods");
    modpack::add(&content, &mods, &shop_mod(&scratch, "shopkeeper", SHOP_RULES)).expect("install the shop mod");
    let good = ContentStore::open_with_mods(&content, &mods).unwrap();
    assert!(openosaka_rules::resolve(&good).unwrap().skipped().is_empty());

    // The built layer is what the game reads: point its accessory at a node no model has.
    let built = mods.join(".built/shopkeeper/rules/shopkeeper");
    let file = fs::read_dir(&built).unwrap().next().unwrap().unwrap().path();
    let text = fs::read_to_string(&file).unwrap().replace("cap_Mugiwara", "noSuchNode");
    fs::write(&file, text).unwrap();
    let broken = ContentStore::open_with_mods(&content, &mods).unwrap();
    let resolution = openosaka_rules::resolve(&broken).expect("the game starts without the mod");
    assert_eq!(resolution.skipped(), ["shopkeeper"]);
    assert!(resolution.content(&broken).mods().is_empty());
}
