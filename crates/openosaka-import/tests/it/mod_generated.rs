//! Models written as text and particle files: what `mod build` makes of them, and what it refuses.
use crate::support::modpack::{Scratch, tree_of};
use openosaka_content::model::NO_TEXTURE;

const PLACES: &[u8] = b"[tree]\nposition = [100, 0, 50]\n";
const LAMP: &[u8] = br#"
[material.wrap]
image = "stripes"
[[node]]
name = "lamp"
position = "tree"
light = { colour = [1, 0.8, 0.4], radius = 90 }
[[node.shape]]
kind = "box"
size = [10, 20, 10]
material = "wrap"
"#;
const SNOW: &[u8] = b"position = \"tree\"\narea = [200, 300, 200]\ncount = 64\nvelocity = [0, -50, 0]\n";
const POP: &[u8] = b"count = 4\nlifetime = 1\nvelocity = [0, 50, 0]\nimage = \"stripes\"\n";

fn stripes() -> Vec<u8> {
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, 4, 4);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header().unwrap().write_image_data(&[200; 64]).unwrap();
    png
}

#[test]
fn text_models_and_particles_become_models_and_decorations_that_load() {
    let scratch = Scratch::synthetic("mod-generated");
    let stripes = stripes();
    let files: &[(&str, &[u8])] = &[
        ("places.toml", PLACES),
        ("textures/stripes.png", &stripes),
        ("models/THING.shapes.toml", LAMP),
        ("models/POP.particles.toml", POP),
        ("decor/snow.particles.toml", SNOW),
        ("decor/lamp.toml", b"position = [1, 2, 3]\n"),
        ("models/openosaka-mod/gen/decor/lamp.shapes.toml", LAMP),
    ];
    let report = scratch.build_mod("gen", files).unwrap();
    assert!(!report.build.warnings.iter().any(|w| w.contains("textures/stripes")), "{:?}", report.build.warnings);

    let store = scratch.store();
    assert!(store.warnings().is_empty(), "{:?}", store.warnings());
    // A node with a mesh keeps a transform of its own, which a clip can move.
    let thing = store.load_model("THING").unwrap();
    assert_eq!(thing.transforms.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["lamp"]);
    assert_eq!(thing.transforms[0].scalars[..3], [100.0, 0.0, 50.0]);
    assert_eq!(thing.lights.iter().map(|light| light.radius).collect::<Vec<_>>(), [90.0]);
    assert!(store.load_model("POP").unwrap().transforms.iter().any(|t| t.name == "POPP3"));
    // Each decoration loads with textures of its own.
    let decorations = store.room_decorations();
    assert_eq!(decorations.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(), ["gen:lamp", "gen:snow"]);
    for decoration in decorations {
        let (model, clips) = store.load_decoration(decoration).unwrap();
        assert!(model.materials.iter().all(|m| m.source_resource != NO_TEXTURE), "{}", decoration.id);
        assert_eq!(clips.len(), usize::from(decoration.animation.is_some()), "{}", decoration.id);
    }
    assert_eq!(decorations[1].position, [100.0, 0.0, 50.0]);

    // The same files give the same layer.
    let built = tree_of(&scratch.mods().join(".built/gen"));
    openosaka_import::modpack::build(&scratch.content(), &scratch.mods(), Some("gen")).unwrap();
    assert_eq!(tree_of(&scratch.mods().join(".built/gen")), built);
}

#[test]
fn a_text_model_that_does_not_fit_the_mod_is_refused_by_file() {
    let scratch = Scratch::synthetic("mod-generated-refused");
    let missing = String::from_utf8_lossy(LAMP).replace("stripes", "stripe");
    let nowhere = String::from_utf8_lossy(SNOW).replace("\"tree\"", "\"bush\"");
    for (id, files, named) in [
        (
            "image",
            vec![("places.toml", PLACES), ("models/THING.shapes.toml", missing.as_bytes())],
            "models/THING.shapes.toml: material `wrap`: `image`",
        ),
        ("place", vec![("decor/snow.particles.toml", nowhere.as_bytes())], "decor/snow.particles.toml: `position`"),
        (
            "twice",
            vec![("decor/snow.particles.toml", SNOW), ("decor/snow.toml", b"position = [0, 0, 0]".as_slice())],
            "`twice:snow`",
        ),
    ] {
        let message = scratch.refused(id, &files);
        assert!(message.contains(named), "{id}: {message}");
    }
}

/// A clip file plays a burst at a place: its nodes get tracks, and an effect it cannot play is refused by its field.
#[test]
fn a_clip_file_plays_the_bursts_of_its_mod() {
    let scratch = Scratch::synthetic("mod-effects");
    let stripes = stripes();
    let build = |id: &str, clip: &str| {
        let files: &[(&str, &[u8])] = &[
            ("places.toml", PLACES),
            ("textures/stripes.png", &stripes),
            ("models/POP.particles.toml", POP),
            ("anims/party.json", clip.as_bytes()),
        ];
        scratch.build_mod(id, files)
    };
    let report =
        build("party", r#"{ "period": 90, "effects": [{ "particles": "POP", "frame": 20, "at": "tree" }] }"#).unwrap();
    assert!(!report.build.warnings.iter().any(|w| w.contains("does nothing")), "{:?}", report.build.warnings);
    let clip = scratch.store().load_anim("party").unwrap();
    let held = |node: &str, component| {
        let track = clip.tracks.iter().find(|track| track.target == node && track.component == component);
        track.unwrap().segments[0].base
    };
    assert_eq!([held("POP", 0), held("POP", 2), held("POP", 13)], [100.0, 50.0, 1.0]);
    assert!(clip.tracks.iter().any(|track| track.target == "POPP3" && track.segments.len() > 3));

    for (effects, named) in [
        (r#"[{ "particles": "PUP", "at": "tree" }]"#, "effects[0]: the mod has no models/PUP.particles.toml"),
        (r#"[{ "particles": "POP", "at": "bush" }]"#, "effects[0].at: no place `bush`"),
        (r#"[{ "particles": "POP" }]"#, "`at` is missing"),
        (r#"[{ "particles": "POP", "at": [0, 0, 0] }, { "particles": "POP", "at": "tree" }]"#, "played twice"),
        (r#"[{ "particles": "POP", "at": "tree", "size": 2 }]"#, "unknown value `size`"),
    ] {
        let message = build("bad", &format!(r#"{{ "period": 90, "effects": {effects} }}"#)).unwrap_err().to_string();
        assert!(message.contains(named), "{effects}: {message}");
    }
}
