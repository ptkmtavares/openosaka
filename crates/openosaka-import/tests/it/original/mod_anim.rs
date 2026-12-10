//! Mod animations through `mod add` and in the scene: the tags of the base models, refused files, the base poses a
//! converted preview reproduces, and the components a clip leaves alone.
use crate::support::mod_anim::{
    angle_deg, convert_with, doc, euler_quat, pack, quat_matrix, reference_rotation, rot, runtime_rotation, trans,
};
use crate::support::modpack::{Scratch, base_bytes, write_mod};
use openosaka_content::anim::decode_glb_anim;
use openosaka_content::{ContentStore, OSAKA_ROOT_SCALE, Origin};
use serde_json::{Value, json};
use std::collections::HashMap;

/// Keys of a rotation channel: times and unit quaternions.
type Keys = (Vec<f32>, Vec<[f32; 4]>);

/// `name -> (rest scalars, record tag)` of the first catalog model with a transform of that name.
fn owners(store: &ContentStore) -> HashMap<String, ([f32; 9], u32)> {
    let mut table = HashMap::new();
    for model in openosaka_import::model_names() {
        let Ok(asset) = store.load_model(model) else { continue };
        for t in &asset.transforms {
            table.entry(t.name.clone()).or_insert((t.scalars, if t.bind_tail.is_some() { 11 } else { 4 }));
        }
    }
    table
}

fn glb_with_extension(group: &str) -> Vec<u8> {
    let json = json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["OPENOSAKA_scalar_tracks"],
        "extensions": { "OPENOSAKA_scalar_tracks": { "group": group } },
    });
    pack(&json, &[])
}

/// The rotation channels of a GLB (`node name -> (times, unit quaternions)`), read the plain glTF way.
fn preview_rotations(json: &Value, bin: &[u8]) -> HashMap<String, Keys> {
    let floats = |accessor: usize| -> Vec<f32> {
        let a = &json["accessors"][accessor];
        let view = &json["bufferViews"][a["bufferView"].as_u64().unwrap() as usize];
        let start = view["byteOffset"].as_u64().unwrap_or(0) as usize + a["byteOffset"].as_u64().unwrap_or(0) as usize;
        let width = match a["type"].as_str().unwrap() {
            "SCALAR" => 1,
            "VEC3" => 3,
            _ => 4,
        };
        let count = a["count"].as_u64().unwrap() as usize;
        bin[start..start + count * width * 4].as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect()
    };
    let animation = &json["animations"][0];
    let mut out = HashMap::new();
    for channel in animation["channels"].as_array().unwrap() {
        if channel["target"]["path"] != "rotation" {
            continue;
        }
        let name =
            json["nodes"][channel["target"]["node"].as_u64().unwrap() as usize]["name"].as_str().unwrap().to_owned();
        let sampler = &animation["samplers"][channel["sampler"].as_u64().unwrap() as usize];
        let times = floats(sampler["input"].as_u64().unwrap() as usize);
        let quats = floats(sampler["output"].as_u64().unwrap() as usize)
            .as_chunks::<4>()
            .0
            .iter()
            .map(|q| [q[0], q[1], q[2], q[3]])
            .collect();
        out.insert(name, (times, quats));
    }
    out
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn build_converts_gltf_animations_with_the_tags_of_the_base_models_and_validates_the_rest() {
    let scratch = Scratch::new("anim-build");
    let store = scratch.store();
    let owners = owners(&store);
    let osaka = store.load_model("OSAKA").expect("OSAKA");
    let by_tag = |tag: u32| {
        osaka
            .transforms
            .iter()
            .find(|t| owners[&t.name].1 == tag)
            .unwrap_or_else(|| panic!("a tag {tag} node"))
            .name
            .clone()
    };
    let (joint, plain) = (
        by_tag(11),
        osaka
            .transforms
            .iter()
            .find(|t| owners[&t.name].1 == 4 && t.name != "osakaRoot")
            .expect("a plain node")
            .name
            .clone(),
    );
    let times = [0.0f32, 1.0, 2.0];
    let quats = [euler_quat(0.0, 0.0, 0.0), euler_quat(0.5, 0.2, 1.0), euler_quat(0.0, 0.0, 0.0)];
    let walk = doc(&[
        rot(&joint, &times, &quats),
        trans(&plain, &times, &[[0.0; 3], [1.0; 3], [0.0; 3]]),
        trans("osakaRoot", &times, &[[0.0; 3], [5.0; 3], [0.0; 3]]),
    ]);
    let fresh = doc(&[trans("someNewNode", &[0.0, 3.0], &[[0.0; 3], [1.0; 3]])]);
    let furo = base_bytes("anims/osakaFuro01.glb");
    scratch
        .build_mod(
            "anim-mod",
            &[
                ("anims/osakawalk04.glb", &walk.glb()),
                ("anims/BrandNew.glb", &fresh.glb()),
                ("anims/osakaFuro01.glb", &furo),
            ],
        )
        .expect("add");
    let store = scratch.store();

    // The base spelling wins and is the group the runtime asks for; the tags follow the base model.
    assert_eq!(store.origin("anims/osakaWalk04"), Some(Origin::Mod("anim-mod")));
    let clip = store.load_anim("osakaWalk04").expect("converted clip loads under the base spelling");
    assert_eq!(clip.name, "osakaWalk04");
    assert_eq!(clip.period, 120.0);
    let tracks_of = |node: &str| -> Vec<(u32, u32)> {
        clip.tracks.iter().filter(|t| t.target == node).map(|t| (t.component, t.target_type)).collect()
    };
    // Only the components of the channels the file has: rotation (3-5) of the joint, translation (0-2) of the others.
    assert_eq!(tracks_of(&joint), [(3, 11), (4, 11), (5, 11)]);
    assert_eq!(tracks_of(&plain), [(0, 4), (1, 4), (2, 4)]);
    assert_eq!(tracks_of("osakaRoot"), [(0, 4), (1, 4), (2, 4)], "no scale track: the actor's instance scale stays");
    assert_eq!(store.load_anim("BrandNew").expect("new group keeps the modder's spelling").period, 180.0);
    // A file that already carries OPENOSAKA_scalar_tracks is validated and kept as is.
    assert_eq!(store.read_bytes("anims/osakaFuro01", "glb").unwrap(), furo);
    assert_eq!(store.load_anim("osakaFuro01").unwrap().period, decode_glb_anim("osakaFuro01", &furo).unwrap().period);
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn build_refuses_bad_animations_naming_the_file() {
    let broken_extension = glb_with_extension("x");
    let cubic = {
        let mut c = trans("n", &[0.0, 1.0], &[[0.0; 3], [1.0; 3]]);
        c.interpolation = "CUBICSPLINE";
        doc(&[c]).glb()
    };
    // The stem differs from the group the file declares.
    let other_group = base_bytes("anims/osakaFuro01.glb");
    for (name, bytes, wants) in [
        ("anims/x.glb", broken_extension, "tracks"),
        ("anims/cube.glb", cubic, "CUBICSPLINE"),
        ("anims/notglb.glb", b"not a glb at all".to_vec(), "GLB"),
        ("anims/osakaFuro02.glb", other_group, "osakaFuro01"),
    ] {
        let scratch = Scratch::new("anim-refused");
        let message = scratch.refused("bad-anim", &[(name, &bytes)]);
        assert!(message.contains(name) && message.contains(wants), "{name}: {message}");
    }
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn converted_preview_of_a_base_clip_reproduces_the_base_pose() {
    use openosaka_scene::animation::{CachedClip, PoseState};
    use openosaka_scene::scene::SceneAssets;
    const IDENTITY: [f32; 9] = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];

    let scratch = Scratch::new("anim-smoke");
    let base_store = scratch.store();
    // Every base clip that has glTF preview channels, minus its exact tracks: what a modder would export from Blender.
    let groups: Vec<String> =
        base_store.list_prefix("anims/").iter().map(|name| name.trim_start_matches("anims/").to_owned()).collect();
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut previews: HashMap<String, HashMap<String, Keys>> = HashMap::new();
    for group in &groups {
        let original = base_bytes(&format!("anims/{group}.glb"));
        let json_len = u32::from_le_bytes(original[12..16].try_into().unwrap()) as usize;
        let mut json: Value = serde_json::from_slice(&original[20..20 + json_len]).unwrap();
        let Some(bin) = original.get(20 + json_len + 8..) else { continue };
        if json.get("animations").is_none() {
            continue;
        }
        json.as_object_mut().unwrap().remove("extensions");
        json.as_object_mut().unwrap().remove("extensionsUsed");
        previews.insert(group.clone(), preview_rotations(&json, bin));
        files.push((format!("anims/{group}.glb"), pack(&json, bin)));
    }
    assert!(files.len() > 20, "{} clips with a preview", files.len());
    let source = scratch.src("preview");
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    write_mod(&source, "preview", &refs);
    scratch.add(&source).expect("`mod build` converts every preview");
    let mod_store = scratch.store();

    let assets = SceneAssets::resolve(
        &base_store,
        &openosaka_scene::Catalog::of(openosaka_rules::Ruleset::builtin()),
        &["OSAKA"],
    )
    .expect("scene assets");
    let osaka = assets.assets.iter().position(|a| a.name == "OSAKA").expect("OSAKA asset");
    let model = &assets.assets[osaka].model;
    let (mut clips, mut compared) = (0usize, 0usize);
    let (mut worst_rotation, mut worst_other, mut worst_preview) =
        ((0.0f64, String::new()), (0.0f32, String::new()), (0.0f64, String::new()));
    let first = owners(&base_store);
    let mut skipped = 0usize;
    for (name, _) in &files {
        let group = name.trim_start_matches("anims/").trim_end_matches(".glb");
        assert_eq!(mod_store.origin(&format!("anims/{group}")), Some(Origin::Mod("preview")));
        let base_clip = base_store.load_anim(group).expect("base clip");
        let new_clip = mod_store.load_anim(group).expect("converted clip");
        assert!(
            (new_clip.period - base_clip.period).abs() <= 1e-5 * base_clip.period,
            "{group}: period {} vs {}",
            new_clip.period,
            base_clip.period
        );
        let mut animated: Vec<&str> = new_clip.tracks.iter().map(|t| t.target.as_str()).collect();
        animated.sort_unstable();
        animated.dedup();

        let mut base_pose = PoseState::from_scene_assets(&assets, IDENTITY, OSAKA_ROOT_SCALE).unwrap();
        let mut new_pose = PoseState::from_scene_assets(&assets, IDENTITY, OSAKA_ROOT_SCALE).unwrap();
        let base_cached = CachedClip::new_supported(&base_clip, &base_pose, osaka).unwrap();
        let new_cached = CachedClip::new_supported(&new_clip, &new_pose, osaka).unwrap();
        clips += 1;
        for i in 0..=300 {
            let t = base_clip.period * i as f32 / 300.0;
            base_cached.apply_supported_group(&mut base_pose, group, t).unwrap();
            new_cached.apply_supported_group(&mut new_pose, group, t).unwrap();
            for name in &animated {
                let Some(index) = model.transforms.iter().position(|tr| tr.name == *name) else { continue };
                // The conversion binds a node name to the rest of the first catalog model that has it; a node whose
                // rest differs in OSAKA is out of scope here (it is the documented binding, not an error).
                if first.get(*name).map(|o| o.0) != Some(model.transforms[index].scalars) {
                    skipped += 1;
                    continue;
                }
                let a = base_pose.local_scalars(base_pose.node_for_transform(osaka, index).unwrap()).unwrap();
                let b = new_pose.local_scalars(new_pose.node_for_transform(osaka, index).unwrap()).unwrap();
                if let Some((times, quats)) = previews[group].get(*name) {
                    let error =
                        angle_deg(&quat_matrix(reference_rotation(times, quats, t / 60.0)), &runtime_rotation(&b));
                    if error > worst_preview.0 {
                        worst_preview = (error, format!("{group}/{name} t={t}"));
                    }
                }
                let error = angle_deg(&runtime_rotation(&a), &runtime_rotation(&b));
                if error > worst_rotation.0 {
                    worst_rotation = (error, format!("{group}/{name} t={t}"));
                }
                for c in [0, 1, 2, 6, 7, 8] {
                    let other = (a[c] - b[c]).abs() / (1.0 + a[c].abs());
                    if other > worst_other.0 {
                        worst_other = (other, format!("{group}/{name} c{c} t={t}: {} vs {}", a[c], b[c]));
                    }
                }
                compared += 1;
            }
        }
    }
    assert!(compared > 0, "no node compared");
    eprintln!(
        "{clips} clips, {compared} node poses ({skipped} skipped); vs the preview input: worst rotation {:.5} degrees at {}; vs the base pose: worst rotation {:.5} degrees at {}, worst translation/scale {:e} at {}",
        worst_preview.0, worst_preview.1, worst_rotation.0, worst_rotation.1, worst_other.0, worst_other.1
    );
    // Against what it was given, the conversion keeps its 0.05 degrees.
    assert!(worst_preview.0 <= 0.05, "{} degrees at {}", worst_preview.0, worst_preview.1);
    // Against the base's exact pose it adds to the preview's own error (its tolerance is 0.05 degrees between the
    // quaternions as 4-vectors, i.e. up to 0.1 degrees of rotation).
    assert!(worst_rotation.0 <= 0.15, "{} degrees at {}", worst_rotation.0, worst_rotation.1);
    assert!(worst_other.0 <= 1e-4, "{} at {}", worst_other.0, worst_other.1);
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn clips_leave_the_components_they_do_not_have_untouched_in_the_scene() {
    use openosaka_scene::animation::{CachedClip, PoseState};
    use openosaka_scene::scene::SceneAssets;
    const IDENTITY: [f32; 9] = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];

    let scratch = Scratch::new("anim-untouched");
    let store = scratch.store();
    let assets =
        SceneAssets::resolve(&store, &openosaka_scene::Catalog::of(openosaka_rules::Ruleset::builtin()), &["OSAKA"])
            .expect("scene assets");
    let osaka = assets.assets.iter().position(|a| a.name == "OSAKA").expect("OSAKA asset");
    let index = assets.assets[osaka].model.transforms.iter().position(|t| t.name == "osakaRoot").expect("osakaRoot");

    let translation = decode_glb_anim(
        "clip",
        &convert_with(&doc(&[trans("osakaRoot", &[0.0, 1.0], &[[0.0; 3], [10.0, 20.0, 30.0]])]), &|_| None).unwrap(),
    )
    .unwrap();
    let q = euler_quat(0.3, -0.2, 0.9);
    let rotation =
        decode_glb_anim("clip", &convert_with(&doc(&[rot("osakaRoot", &[0.0, 1.0], &[q, q])]), &|_| None).unwrap())
            .unwrap();
    for (clip, driven, what) in [(&translation, 0..3, "translation"), (&rotation, 3..6, "rotation")] {
        // Both ways the scene binds a clip: strict and supported.
        for supported in [false, true] {
            let mut pose = PoseState::from_scene_assets(&assets, IDENTITY, OSAKA_ROOT_SCALE).unwrap();
            let node = pose.node_for_transform(osaka, index).unwrap();
            let before = pose.local_scalars(node).unwrap();
            assert_eq!(&before[6..], &OSAKA_ROOT_SCALE, "the actor's instance scale");
            let cached = if supported {
                CachedClip::new_supported(clip, &pose, osaka)
            } else {
                CachedClip::new(clip, &pose, osaka)
            }
            .unwrap();
            if supported {
                cached.apply_supported_group(&mut pose, "clip", 30.0).unwrap();
            } else {
                cached.apply_group(&mut pose, "clip", 30.0).unwrap();
            }
            let after = pose.local_scalars(node).unwrap();
            for c in 0..9 {
                if driven.contains(&c) {
                    assert_ne!(after[c].to_bits(), before[c].to_bits(), "{what}: component {c} should move");
                } else {
                    assert_eq!(
                        after[c].to_bits(),
                        before[c].to_bits(),
                        "{what}: component {c} must stay as the target has it"
                    );
                }
            }
        }
    }
}
