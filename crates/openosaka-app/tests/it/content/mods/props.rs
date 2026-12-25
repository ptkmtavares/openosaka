//! A prop skinned to joints of its own: its project compiles a clip for them, installs and plays.
use super::{Env, join_glb};
use openosaka_content::ClipGroup;
use openosaka_content::anim::decode_glb_anim;
use openosaka_import::modpack;
use openosaka_runtime::session::{Command, Session, SessionConfig, SessionError, Timing};
use serde_json::{Value, json};

/// A strip of two quads that bends at `reedTip`, the second of its two joints.
fn reed() -> Vec<u8> {
    let mut bin = Vec::new();
    let (mut views, mut accessors) = (Vec::new(), Vec::new());
    let mut put = |bytes: Vec<u8>, count: usize, component: u32, kind: &str, more: Value| {
        views.push(json!({ "buffer": 0, "byteOffset": bin.len(), "byteLength": bytes.len() }));
        bin.extend(bytes);
        bin.resize(bin.len().next_multiple_of(4), 0);
        let mut accessor =
            json!({ "bufferView": views.len() - 1, "componentType": component, "count": count, "type": kind });
        accessor.as_object_mut().expect("an object").extend(more.as_object().expect("an object").clone());
        accessors.push(accessor);
        accessors.len() - 1
    };
    let floats = |values: &[f32]| values.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    let shorts = |values: &[u16]| values.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    let corners: Vec<[f32; 3]> =
        (0..3u8).flat_map(|row| [-5.0, 5.0].map(|x| [x, 20.0 * f32::from(row), 0.0])).collect();
    let position =
        put(floats(corners.as_flattened()), 6, 5126, "VEC3", json!({ "min": [-5, 0, 0], "max": [5, 40, 0] }));
    let normal = put(floats([[0.0, 0.0, 1.0]; 6].as_flattened()), 6, 5126, "VEC3", json!({}));
    let uv = put(floats(&[0.5; 12]), 6, 5126, "VEC2", json!({}));
    let on_tip = [[0, 0, 0, 0], [0, 0, 0, 0], [0, 1, 0, 0], [0, 1, 0, 0], [1, 0, 0, 0], [1, 0, 0, 0]];
    let joints = put(shorts(on_tip.as_flattened()), 6, 5123, "VEC4", json!({}));
    let share = [[1.0, 0.0, 0.0, 0.0], [0.5, 0.5, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0]].map(|row| [row; 2]);
    let weights = put(floats(share.as_flattened().as_flattened()), 6, 5126, "VEC4", json!({}));
    let indices = put(shorts(&[0, 1, 2, 1, 3, 2, 2, 3, 4, 3, 5, 4]), 12, 5123, "SCALAR", json!({}));
    let bind = |y: f32| [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, -y, 0.0, 1.0];
    let binds = put(floats([bind(0.0), bind(20.0)].as_flattened()), 2, 5126, "MAT4", json!({}));
    let document = json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [
            { "name": "reed", "children": [1, 3] },
            { "name": "reedFoot", "children": [2] },
            { "name": "reedTip", "translation": [0, 20, 0] },
            { "name": "reedSkin", "mesh": 0, "skin": 0 }
        ],
        "skins": [{ "joints": [1, 2], "inverseBindMatrices": binds }],
        "meshes": [{ "name": "reedSkin", "primitives": [{
            "attributes": { "POSITION": position, "NORMAL": normal, "TEXCOORD_0": uv, "JOINTS_0": joints, "WEIGHTS_0": weights },
            "indices": indices,
            "material": 0
        }] }],
        "materials": [{ "name": "reed_m0", "pbrMetallicRoughness": { "baseColorFactor": [0.3, 0.8, 0.2, 1] } }],
        "accessors": accessors,
        "bufferViews": views,
        "buffers": [{ "byteLength": bin.len() }]
    });
    join_glb(&document, &bin)
}

/// The target tag a clip records for `node`.
fn tag(clip: &ClipGroup, node: &str) -> u32 {
    clip.tracks.iter().find(|track| track.target == node).expect(node).target_type
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_skinned_prop_bends_with_the_clips_of_its_own_project() {
    let env = Env::new("skinned-prop");
    let project = env.src("reed");
    for folder in ["models", "rules", "anims"] {
        std::fs::create_dir_all(project.join(folder)).expect("a folder of the project");
    }
    let write = |file: &str, bytes: &[u8]| std::fs::write(project.join(file), bytes).expect(file);
    write("mod.toml", b"api = 5\nid = \"reed\"\nname = \"Reed\"\nversion = \"1.0.0\"\n");
    write("models/REED.glb", &reed());
    write(
        "rules/reed.luau",
        br#"data:extend {
  { type = "prop", name = "reed:reed", model = "REED", element = "reed_root" },
  { type = "action", name = "reed:bend", kind = "clip", group = "reedBend", zero_root = false },
  { type = "script", name = "reed:show", run = function(a)
    a.show("reed:reed")
    a.cue("reed:bend")
    a.hide("reed:reed")
  end },
}
"#,
    );
    let curve = json!({ "period": 60, "base": "osakaStand01@0", "nodes": {
        "reed": { "tx": 40 },
        "reedTip": { "rz": [[0, 0], [30, 60], [60, 0]] }
    } });
    write("bend.clip.json", curve.to_string().as_bytes());
    let out = project.join("anims/reedBend.glb");
    let compiled = modpack::compile_clip(&env.content(), &env.mods(), &project.join("bend.clip.json"), &out)
        .expect("the clip compiles before the mod is installed");
    assert!(compiled.warnings.is_empty(), "{:?}", compiled.warnings);

    let clip = decode_glb_anim("reedBend", &std::fs::read(&out).expect("the clip")).expect("a clip");
    assert_eq!(tag(&clip, "reedTip"), tag(&clip, "udeR1"), "a joint of the prop is driven like one of hers");
    assert_ne!(tag(&clip, "reed"), tag(&clip, "reedTip"), "a plain node is not a joint");

    env.add(&project).expect("the mod installs");
    Session::with(&env.store(), &SessionConfig::new(1), |session| -> Result<_, SessionError> {
        let script = Command::ForceScript { script: "reed:show".into(), timing: Timing::Now };
        session.command(script).expect("the script shows the prop");
        session.step(120)
    })
    .expect("the skinned prop plays");
}
