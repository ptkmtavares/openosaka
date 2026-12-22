//! The scene's catalogs in the real imported world: a mod gives a new room item a model and a shop card, changes the
//! overlay light and the credits' images, and the world builds its scene and shop with them.
use std::collections::{BTreeSet, HashSet};
use std::fs;

use openosaka_content::ContentStore;
use openosaka_import::modpack;
use openosaka_runtime::session::{Command, Session, SessionConfig};
use openosaka_testkit::Scratch;

/// A room item that shows a model the game ships but no item uses, with the card of another item (not the kotatsu's, which the plate shows by default), a brighter overlay and a
/// credits material that shows another image.
const CATALOG_RULES: &str = r#"
data:extend {
  { type = "item", name = "zzCushion", class = "room", price = 50 },
  { type = "item_model", name = "zzCushion", model = "CUSHION", element = "zzCushion_root" },
  { type = "shop_card", name = "zzCushion", texture = "TV_ITEM02_BODYBLADE" },
}
data:modify { type = "overlay_light", name = "overlay", diffuse = { 1, 1, 1, 1 } }
data:modify { type = "light_owner", name = "renderPntLightTransRoom", root_scalars = { 0, 250, 0, 0, 0, 0, 1, 1, 1 } }
data:modify { type = "end_material", name = "STAFFA", texture = "END_STAFF2" }
"#;

/// A small opaque PNG for the card of the item.
fn card_image() -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 8, 8);
    encoder.set_color(png::ColorType::Rgba);
    let mut writer = encoder.write_header().expect("PNG header");
    writer.write_image_data(&[200, 30, 30, 255].repeat(8 * 8)).expect("encode PNG");
    drop(writer);
    bytes
}

/// The names of the meshes only `model` has, among the models the scene loads.
pub(super) fn cushion_meshes(store: &ContentStore, model: &str) -> HashSet<String> {
    let meshes = |model: &str| -> Vec<String> {
        store.load_model(model).expect("a model of the content").meshes.into_iter().map(|mesh| mesh.name).collect()
    };
    let others: HashSet<String> =
        crate::support::sim::catalog().autonomous_models().iter().flat_map(|m| meshes(m)).collect();
    meshes(model).into_iter().filter(|name| !others.contains(name)).collect()
}

/// How many draws of the frame belong to the cushion.
pub(super) fn cushion_draws(session: &mut Session<'_>, cushion: &HashSet<String>) -> usize {
    let frame = session.frame().expect("the scene presents");
    frame.scene.draws.iter().filter(|draw| cushion.contains(draw.source_mesh_name)).count()
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_mod_item_with_a_model_and_a_card_is_offered_bought_and_kept() {
    let scratch = Scratch::new("mod-catalog-session");
    let content = openosaka_testkit::content();
    let mods = scratch.join("mods");
    modpack::add(&content, &mods, &super::rules_mod(&scratch, "cushions", "catalog", CATALOG_RULES))
        .expect("install the mod");
    let store = ContentStore::open_with_mods(&content, &mods).unwrap();
    assert_eq!(store.mods().len(), 1, "{:?}", store.warnings());
    let cushion = cushion_meshes(&store, "CUSHION");
    assert!(!cushion.is_empty(), "the cushion has meshes of its own");

    Session::with(&store, &SessionConfig::new(7), |session| {
        session.command(Command::SetMoney(1000)).expect("money");
        session.command(Command::ForceOffer("zzCushion".to_owned())).expect("offer");
        session.step(300)?;
        assert!(session.state().offer.is_some(), "the shop offers the item");
        assert!(cushion_draws(session, &cushion) > 0, "the shop shows the model of the item it offers");
        session.command(Command::BuyOffer).expect("buy");
        session.step(300)?;
        let state = session.state();
        assert!(state.items.contains(&"zzCushion"), "{:?}", state.items);
        Ok(())
    })
    .expect("a world with the item's model and card builds the scene and the shop and runs");
}

/// The textures the frame draws with while the shop offers `zzCushion`, for a mod that holds `rules`.
fn offer_textures(scratch: &Scratch, id: &str, rules: &str) -> BTreeSet<usize> {
    let content = openosaka_testkit::content();
    let mods = scratch.join(id).join("mods");
    modpack::add(&content, &mods, &super::rules_mod(scratch, id, "catalog", rules)).expect("install the mod");
    let store = ContentStore::open_with_mods(&content, &mods).unwrap();
    Session::with(&store, &SessionConfig::new(7), |session| {
        session.command(Command::ForceOffer("zzCushion".to_owned())).expect("offer");
        session.step(300)?;
        let frame = session.frame().expect("the scene presents");
        Ok(frame.scene.draws.iter().map(|draw| draw.texture_frame_id).collect())
    })
    .expect("the world runs")
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_card_of_a_mod_item_is_what_the_shop_draws_for_it() {
    let scratch = Scratch::new("mod-catalog-card");
    let without_card: String =
        CATALOG_RULES.lines().filter(|line| !line.contains("shop_card")).collect::<Vec<_>>().join("\n");
    let with = offer_textures(&scratch, "card", CATALOG_RULES);
    let without = offer_textures(&scratch, "nocard", &without_card);
    assert_ne!(with, without, "the card is a texture of the frame");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_mod_item_is_drawn_in_the_room_once_the_actor_owns_it() {
    let scratch = Scratch::new("mod-catalog-room");
    let content = openosaka_testkit::content();
    let mods = scratch.join("mods");
    modpack::add(&content, &mods, &super::rules_mod(&scratch, "cushions", "catalog", CATALOG_RULES))
        .expect("install the mod");
    let store = ContentStore::open_with_mods(&content, &mods).unwrap();
    let cushion = cushion_meshes(&store, "CUSHION");

    Session::with(&store, &SessionConfig::new(7), |session| {
        session.step(60)?;
        assert_eq!(cushion_draws(session, &cushion), 0, "an item the actor does not own is not drawn");
        session.command(Command::GrantItem("zzCushion".to_owned())).expect("grant");
        session.step(60)?;
        assert!(cushion_draws(session, &cushion) > 0, "the model of the owned item is drawn");
        Ok(())
    })
    .expect("the session runs");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_mod_item_can_bring_its_own_model() {
    let scratch = Scratch::new("mod-catalog-model");
    let content = openosaka_testkit::content();
    let mods = scratch.join("mods");
    let rules = r#"data:extend {
        { type = "item", name = "zzPillow", class = "room", price = 50 },
        { type = "item_model", name = "zzPillow", model = "ZZPILLOW", element = "zzPillow_root" },
        { type = "shop_card", name = "zzPillow", texture = "TV_ITEM_ZZPILLOW" },
    }"#;
    let source = super::rules_mod(&scratch, "pillows", "catalog", rules);
    // The mod's model is the game's own unused cushion under a name of its own, and its card is an image of its own.
    fs::create_dir_all(source.join("models")).unwrap();
    fs::copy(content.join("base/models/CUSHION.glb"), source.join("models/ZZPILLOW.glb")).unwrap();
    fs::create_dir_all(source.join("textures")).unwrap();
    fs::write(source.join("textures/TV_ITEM_ZZPILLOW.png"), card_image()).unwrap();
    modpack::add(&content, &mods, &source).expect("install the mod");
    let store = ContentStore::open_with_mods(&content, &mods).unwrap();
    assert_eq!(store.mods().len(), 1, "{:?}", store.warnings());
    let pillow = cushion_meshes(&store, "ZZPILLOW");

    Session::with(&store, &SessionConfig::new(7), |session| {
        session.command(Command::GrantItem("zzPillow".to_owned())).expect("grant");
        session.step(60)?;
        assert!(cushion_draws(session, &pillow) > 0, "the model of the mod is drawn");
        Ok(())
    })
    .expect("the session runs");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_model_or_an_image_the_content_lacks_keeps_the_mod_out() {
    let scratch = Scratch::new("mod-catalog-assets");
    let content = openosaka_testkit::content();
    let mods = scratch.join("mods");
    for (id, rules, named) in [
        (
            "badmodel",
            r#"data:extend { { type = "item", name = "zzToy", class = "room", price = 1 },
                              { type = "item_model", name = "zzToy", model = "NOSUCHMODEL", element = "zzToy_root" } }"#,
            "NOSUCHMODEL",
        ),
        (
            "badcard",
            r#"data:extend { { type = "item", name = "zzToy", class = "room", price = 1 },
                              { type = "shop_card", name = "zzToy", texture = "NOSUCHCARD" } }"#,
            "NOSUCHCARD",
        ),
        (
            "badsprite",
            r#"data:modify { type = "clothing_sprite", name = "swim", sprite = "NOSUCHSPRITE" }"#,
            "NOSUCHSPRITE",
        ),
        ("badend", r#"data:extend { { type = "end_texture", name = "END_NOPE" } }"#, "END_NOPE"),
        (
            "badhandle",
            r#"data:modify { type = "item_handle", name = "LIGHTSABER", group = "noSuchHandle" }"#,
            "noSuchHandle",
        ),
    ] {
        let error = modpack::add(&content, &mods, &super::rules_mod(&scratch, id, "catalog", rules))
            .expect_err("the build refuses it");
        let message = error.to_string();
        assert!(message.contains(named) && message.contains("does not hold"), "{id}: {message}");
    }
}
