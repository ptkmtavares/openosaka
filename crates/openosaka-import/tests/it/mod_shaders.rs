//! Mods' WGSL shaders through `mod build`: what is refused as text, what a material or a `screen_effect` may name, and
//! what the built layer holds.
use serde_json::json;

use crate::support::mod_models::{Gl, Prim};
use crate::support::modpack::Scratch;

const EFFECT: &[u8] = b"fn effect(in: Effect) -> vec4<f32> { return in.color; }\n";
const DECOR: &[u8] = b"position = [0.0, 0.0, 0.0]\n";

/// A quad whose material names the effect `effect`.
fn panel(effect: &str) -> Vec<u8> {
    let mut gl = Gl::new();
    let material = gl.material("glow");
    gl.materials[material]["extras"] = json!({ "openosaka": { "effect": effect } });
    let mesh = gl.mesh("Panel", &[Prim::quad(material)]);
    let node = gl.node(json!({ "name": "Panel", "mesh": mesh }));
    gl.roots = vec![node];
    gl.glb()
}

#[test]
fn a_built_mod_holds_its_shaders_and_the_effect_its_material_names() {
    let tree = Scratch::synthetic("mod-shaders-built");
    let rules = br#"data:extend { { type = "screen_effect", name = "fest:flash", shader = "fest--flash" } }"#;
    let model = panel("fest--glow");
    let added = tree
        .build_mod(
            "fest",
            &[
                ("decor/panel.toml", DECOR),
                ("models/openosaka-mod/fest/decor/panel.glb", &model),
                ("shaders/fest--glow.wgsl", EFFECT),
                ("shaders/fest--flash.wgsl", EFFECT),
                ("rules/flash.luau", rules),
            ],
        )
        .unwrap();
    assert_eq!(added.build.warnings, Vec::<String>::new(), "a material and a rule name both shaders");

    let store = tree.store();
    let shaders: Vec<_> =
        store.mod_shaders().iter().map(|shader| (shader.name.as_str(), shader.mod_id.as_str())).collect();
    assert_eq!(shaders, [("fest--flash", "fest"), ("fest--glow", "fest")]);
    let model = store.load_model("openosaka-mod/fest/decor/panel").unwrap();
    assert_eq!(model.materials[0].effect.as_deref(), Some("fest--glow"));
}

#[test]
fn a_shader_the_game_would_not_take_is_refused_with_its_file() {
    let tree = Scratch::synthetic("mod-shaders-refused");
    let binding = b"@group(0) @binding(0) var t: texture_2d<f32>;\nfn effect() {}".as_slice();
    let entry = b"@fragment fn main() {}\nfn effect() {}".as_slice();
    let big = [EFFECT, b"//", &[b'x'; 64 * 1024]].concat();
    for (name, source, said) in [
        ("shaders/glow.wgsl", EFFECT, "expected shaders/fest--<slug>.wgsl"),
        ("shaders/other--glow.wgsl", EFFECT, "expected shaders/fest--<slug>.wgsl"),
        ("shaders/fest--glow.wgsl", binding, "`@group` is not allowed"),
        ("shaders/fest--glow.wgsl", entry, "`@fragment` is not allowed"),
        ("shaders/fest--glow.wgsl", b"fn helper() {}", "no `fn effect("),
        ("shaders/fest--glow.wgsl", &big, "at most 65536 bytes"),
        ("shaders/fest--glow.wgsl", &[0xff, 0xfe], "not UTF-8"),
        ("shaders/fest--glow.glsl", EFFECT, "shaders are WGSL text"),
    ] {
        // Each case is a mod of this one file.
        std::fs::remove_dir_all(tree.src("fest")).ok();
        let message = tree.refused("fest", &[(name, source)]);
        assert!(message.contains(name) && message.contains(said), "{name}: {message}");
    }
}

#[test]
fn an_effect_that_no_shader_answers_is_refused() {
    let tree = Scratch::synthetic("mod-shaders-missing");
    let model = panel("fest--glow");
    let message =
        tree.refused("fest", &[("decor/panel.toml", DECOR), ("models/openosaka-mod/fest/decor/panel.glb", &model)]);
    assert!(message.contains("material `glow`") && message.contains("`shaders/fest--glow.wgsl`"), "{message}");

    let rules = br#"data:extend { { type = "screen_effect", name = "fest:flash", shader = "fest--flash" } }"#;
    std::fs::remove_dir_all(tree.src("fest")).unwrap();
    let message = tree.refused("fest", &[("rules/flash.luau", rules)]);
    assert!(message.contains("shader `fest--flash`"), "{message}");

    // The game looks a shader up by its exact name, so another case does not do.
    std::fs::remove_dir_all(tree.src("fest")).unwrap();
    let wrong_case = br#"data:extend { { type = "screen_effect", name = "fest:flash", shader = "fest--Flash" } }"#;
    let message = tree.refused("fest", &[("shaders/fest--flash.wgsl", EFFECT), ("rules/flash.luau", wrong_case)]);
    assert!(message.contains("shader `fest--Flash`"), "{message}");
}
