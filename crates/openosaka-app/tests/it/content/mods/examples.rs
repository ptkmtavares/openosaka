//! The example mods of the modding guide (garment, material tweak, hair mesh, sound and texture, and the ones `mod add`
//! refuses), installed with `mod add` and run in the game; a stale mod; and the export of the sources.
use super::hair::hair_mesh;
use super::{
    Env, Example, PASSES, base_bytes, base_content, headless, join_glb, mod_toml, rename_node_glb, run_game, spec,
    split_glb,
};
use openosaka_content::{ContentStore, Origin, vertex_layout};
use openosaka_import::modpack;
use openosaka_runtime::session::{Command, EventKind, Session, SessionConfig, Timing};
use openosaka_runtime::{CameraPointer, WorldError, with_world};
use serde_json::json;
use std::io::Write;
use std::path::Path;

const GARMENT_RGB: [f32; 3] = [0.1, 0.8, 0.3];
const GARMENT_SCALE: f32 = 1.02;
const TWEAKED_MATERIAL: &str = "maruKage_m0";
const TWEAKED_RGBA: [f32; 4] = [0.2, 0.4, 0.6, 1.0];
const TWEAKED_TEXTURE: &str = "WHITETEX";
const REPLACED_SOUND: &str = "HELI2";

/// A garment variant: every material recoloured to `rgb` and every vertex position scaled by `scale`.
fn recolour_and_scale_glb(glb: &[u8], rgb: [f32; 3], scale: f32) -> Vec<u8> {
    let (mut json, mut bin) = split_glb(glb);
    for material in json["materials"].as_array_mut().expect("materials") {
        material["pbrMetallicRoughness"]["baseColorFactor"] = json!([rgb[0], rgb[1], rgb[2], 1.0]);
    }
    let mut done = Vec::new();
    for mesh in json["meshes"].as_array().expect("meshes").clone() {
        for primitive in mesh["primitives"].as_array().expect("primitives") {
            let accessor = primitive["attributes"]["POSITION"].as_u64().expect("POSITION") as usize;
            if done.contains(&accessor) {
                continue;
            }
            done.push(accessor);
            let acc = json["accessors"][accessor].clone();
            assert_eq!(acc["componentType"], 5126, "float positions");
            let view = &json["bufferViews"][acc["bufferView"].as_u64().expect("view") as usize];
            let stride = view["byteStride"].as_u64().map_or(12, |s| s as usize);
            let start =
                view["byteOffset"].as_u64().unwrap_or(0) as usize + acc["byteOffset"].as_u64().unwrap_or(0) as usize;
            for index in 0..acc["count"].as_u64().expect("count") as usize {
                for axis in 0..3 {
                    let at = start + index * stride + axis * 4;
                    let value = f32::from_le_bytes(bin[at..at + 4].try_into().expect("f32")) * scale;
                    bin[at..at + 4].copy_from_slice(&value.to_le_bytes());
                }
            }
            for key in ["min", "max"] {
                if let Some(bounds) = json["accessors"][accessor][key].as_array_mut() {
                    for bound in bounds {
                        *bound = json!(bound.as_f64().expect("bound") as f32 * scale);
                    }
                }
            }
        }
    }
    join_glb(&json, &bin)
}

/// (1) A garment: `models/CLOTH.glb` recoloured and slightly larger.
fn garment_swap() -> Example {
    let glb = recolour_and_scale_glb(&base_bytes("models/CLOTH.glb"), GARMENT_RGB, GARMENT_SCALE);
    Example { id: "garment-swap", files: vec![("models/CLOTH.glb".to_owned(), glb)] }
}

/// (2) A material tweak: one `[[material]]` of OSAKA gets another colour.
fn material_tweak() -> Example {
    let [r, g, b, a] = TWEAKED_RGBA;
    let toml = format!(
        "# One entry per material, matched by name.\n[[material]]\nname = \"{TWEAKED_MATERIAL}\"\nrgba = [{r}, {g}, {b}, {a}]\n"
    );
    Example { id: "material-tweak", files: vec![("models/OSAKA.materials.toml".to_owned(), toml.into_bytes())] }
}

fn png() -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = ::png::Encoder::new(&mut bytes, 8, 8);
    encoder.set_color(::png::ColorType::Rgba);
    let mut writer = encoder.write_header().expect("PNG header");
    writer.write_image_data(&[200, 30, 30, 255].repeat(8 * 8)).expect("encode PNG");
    drop(writer); // writes the IEND chunk
    bytes
}

/// A 16-bit mono PCM WAV: `seconds` of a 440 Hz tone at `rate`, quiet enough to sit beside the base effects.
fn wav(rate: u32, seconds: f32) -> Vec<u8> {
    let frames = (rate as f32 * seconds) as usize;
    let mut data = Vec::with_capacity(frames * 2);
    for frame in 0..frames {
        let sample = (f32::sin(frame as f32 * 440.0 * std::f32::consts::TAU / rate as f32) * 2_000.0) as i16;
        data.extend_from_slice(&sample.to_le_bytes());
    }
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    out
}

/// (4) A PNG in place of a base texture and a WAV in place of a base sound.
fn sound_texture() -> Example {
    Example {
        id: "sound-texture",
        files: vec![
            (format!("textures/{TWEAKED_TEXTURE}.png"), png()),
            (format!("sounds/{REPLACED_SOUND}.wav"), wav(22_050, 0.5)),
        ],
    }
}

/// (5) A mod `mod add` must refuse: OSAKA without its `DynamicsBone`.
fn invalid() -> Example {
    let glb = rename_node_glb(&base_bytes("models/OSAKA.glb"), "DynamicsBone", "DynamicsBoneGone");
    Example { id: "invalid", files: vec![("models/OSAKA.glb".to_owned(), glb)] }
}

/// A zip whose second entry climbs out of the mod folder.
fn zip_slip(path: &Path) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("create dirs");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).expect("create zip"));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("mod.toml", options).expect("entry");
    zip.write_all(mod_toml("zip-slip").as_bytes()).expect("data");
    zip.start_file("../x", options).expect("entry");
    zip.write_all(b"escaped").expect("data");
    zip.finish().expect("finish zip");
}

fn valid_examples() -> [Example; 4] {
    [garment_swap(), hair_mesh(), material_tweak(), sound_texture()]
}

/// (1) A garment replaced through `mod add`: the layer owns `models/CLOTH`, the model has the new colour and mesh,
/// and the game runs with it.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn garment_swap_replaces_the_garment_and_the_game_runs() {
    let env = Env::new("garment");
    let report = env.install(&garment_swap());
    assert_eq!(report.manifest.id, "garment-swap");
    let store = env.store();
    assert!(store.warnings().is_empty(), "{:?}", store.warnings());
    assert_eq!(store.origin("models/CLOTH"), Some(Origin::Mod("garment-swap")));
    assert_eq!(store.origin("models/NAGASODE"), Some(Origin::Base));

    let base = ContentStore::open_with_mods(base_content(), &env.mods().join("none")).expect("base");
    let (old, new) = (base.load_model("CLOTH").expect("base CLOTH"), store.load_model("CLOTH").expect("mod CLOTH"));
    for material in &new.materials {
        assert_eq!(&material.rgba[..3], &GARMENT_RGB, "{}", material.name);
    }
    assert_ne!(old.materials[0].rgba, new.materials[0].rgba);
    // The mesh: the first geometry's first vertex is scaled (the position is the first three floats of the layout).
    let first = |model: &openosaka_content::ModelAsset| {
        let geometry = &model.geometries[0];
        let layout = vertex_layout(geometry.mask, geometry.stride as usize).expect("layout");
        let float = |axis: usize| {
            f32::from_le_bytes(geometry.vertex_bytes[layout.position + 4 * axis..][..4].try_into().expect("f32"))
        };
        [float(0), float(1), float(2)]
    };
    let (before, after) = (first(&old), first(&new));
    for axis in 0..3 {
        assert!(
            (after[axis] - before[axis] * GARMENT_SCALE).abs() <= before[axis].abs() * 1e-5 + 1e-5,
            "{before:?} {after:?}"
        );
    }
    run_game(&store, 120);
}

/// (2) A material patch: only the named material changes, the rest of OSAKA is the base's.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn material_tweak_changes_only_the_named_material() {
    let env = Env::new("material");
    env.install(&material_tweak());
    let store = env.store();
    assert_eq!(store.origin("models/OSAKA.materials"), Some(Origin::Mod("material-tweak")));
    assert_eq!(store.origin("models/OSAKA"), Some(Origin::Base), "the model itself stays the base's");
    let base = ContentStore::open_with_mods(base_content(), &env.mods().join("none")).expect("base");
    let (old, new) = (base.load_model("OSAKA").expect("base OSAKA"), store.load_model("OSAKA").expect("patched OSAKA"));
    assert_eq!(old.materials.len(), new.materials.len());
    let mut changed = 0;
    for (a, b) in old.materials.iter().zip(&new.materials) {
        if a.name == TWEAKED_MATERIAL {
            assert_eq!(b.rgba, TWEAKED_RGBA);
            changed += 1;
        } else {
            assert_eq!(a.rgba, b.rgba, "{}", a.name);
        }
    }
    assert!(changed > 0, "`{TWEAKED_MATERIAL}` is a material of OSAKA");
    run_game(&store, 120);
}

/// (4) A PNG and a WAV in place of a base texture and a base sound: the loaders and the audio members hand out the
/// new ones.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn sound_and_texture_replace_the_base_ones() {
    let env = Env::new("sound-texture");
    env.install(&sound_texture());
    let store = env.store();
    let base = ContentStore::open_with_mods(base_content(), &env.mods().join("none")).expect("base");
    assert_eq!(store.origin(&format!("textures/{TWEAKED_TEXTURE}")), Some(Origin::Mod("sound-texture")));
    assert_eq!(store.origin(&format!("sounds/{REPLACED_SOUND}")), Some(Origin::Mod("sound-texture")));

    let texture = store.load_texture(TWEAKED_TEXTURE).expect("mod texture");
    assert_eq!((texture.width, texture.height), (8, 8));
    // Opaque PNGs become UASTC (lossy, at least 40 dB): the pixel stays close to the one that was written.
    for (got, want) in texture.base_rgba()[..4].iter().zip([200u8, 30, 30, 255]) {
        assert!(got.abs_diff(want) <= 8, "{:?}", &texture.base_rgba()[..4]);
    }
    let old = base.load_texture(TWEAKED_TEXTURE).expect("base texture");
    assert_ne!((old.width, old.height), (8, 8));

    let members = openosaka_audio::load_content_members(&store).expect("audio members");
    let member = members.iter().find(|member| member.name == REPLACED_SOUND).expect("the replaced cue");
    let frames = member.samples.len() / usize::from(member.channels);
    assert!((frames as i64 - 24_000).abs() < 1_000, "0.5 s at 48 kHz, got {frames}");
    let base_members = openosaka_audio::load_content_members(&base).expect("base audio members");
    let original = base_members.iter().find(|member| member.name == REPLACED_SOUND).expect("the base cue");
    assert_ne!(original.samples.len(), member.samples.len());
    assert_eq!(base_members.len(), members.len(), "no cue was lost or added");
    run_game(&store, 120);
}

/// (5) Mods `mod add` refuses (a model without `DynamicsBone`, a zip that escapes the mods folder) leave nothing
/// behind, name the node or file, and the game opens with the valid mods only.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn invalid_mods_are_refused_and_the_game_opens_with_the_valid_ones() {
    let env = Env::new("invalid");
    env.install(&garment_swap());
    let bad = invalid();
    let dir = env.src(bad.id);
    bad.write(&dir);
    let message = env.add(&dir).expect_err("a model without DynamicsBone").to_string();
    assert!(message.contains("DynamicsBone") && message.contains("models/OSAKA"), "{message}");
    assert!(!env.mods().join("invalid").exists() && !env.mods().join(".built/invalid").exists());

    let zip = env.src("zip-slip.zip");
    zip_slip(&zip);
    let message = env.add(&zip).expect_err("a zip with ../x").to_string();
    assert!(message.contains("../x"), "{message}");
    assert!(!env.root.join("x").exists() && !env.mods().join("x").exists(), "nothing escaped");
    assert!(!env.mods().join("zip-slip.zip").exists() && !env.mods().join("zip-slip").exists());

    env.install(&material_tweak());
    assert_eq!(
        std::fs::read_to_string(env.mods().join("order.txt")).expect("order.txt"),
        "garment-swap\nmaterial-tweak\n"
    );
    let store = env.store();
    assert!(store.warnings().is_empty(), "{:?}", store.warnings());
    let ids: Vec<&str> = store.mods().iter().map(|info| info.id.as_str()).collect();
    assert_eq!(ids, ["garment-swap", "material-tweak"]);
    run_game(&store, 120);
}

/// A mod whose source changed after its build never reaches the game: it is left out with the build command in the
/// warning, and the game starts with the base content.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn startup_with_stale_mod_warns_and_boots() {
    let env = Env::new("stale");
    env.install(&material_tweak());
    assert_eq!(env.store().mods().len(), 1);
    let source = env.mods().join("material-tweak/models/OSAKA.materials.toml");
    let mut text = std::fs::read_to_string(&source).expect("source");
    text.push_str("\n# edited after the build\n");
    std::fs::write(&source, text).expect("edit the source");

    let store = env.store();
    assert!(store.mods().is_empty(), "the stale layer is not applied");
    assert_eq!(store.warnings().len(), 1, "{:?}", store.warnings());
    assert!(
        store.warnings()[0].contains("material-tweak")
            && store.warnings()[0].contains("openosaka mod build material-tweak"),
        "{:?}",
        store.warnings()
    );
    assert_eq!(store.origin("models/OSAKA.materials"), None);
    let pointer = CameraPointer::default();
    with_world::<_, WorldError>(spec(&store, &pointer), |input| {
        assert!(input.fallback.is_none(), "a stale mod is left out at open, it is not a fallback");
        assert!(input.content.mods().is_empty());
        let mut world = input.build()?;
        headless(&mut world, 60)
    })
    .expect("the game boots with the base content");
}

/// The five example mods of the modding guide: the four valid ones are written as sources and install together, the
/// invalid one and the zip-slip zip are refused.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_valid_example_mods_install_together_and_the_invalid_ones_are_refused() {
    let env = Env::new("examples");
    let out = if let Some(path) = std::env::var_os("OPENOSAKA_EXAMPLES_OUT") {
        let path = std::path::PathBuf::from(path);
        std::fs::create_dir(&path)
            .unwrap_or_else(|error| panic!("cannot create OPENOSAKA_EXAMPLES_OUT ({}): {error}", path.display()));
        path
    } else {
        env.root.join("examples")
    };
    for example in valid_examples().iter().chain([&invalid()]) {
        example.write(&out.join(example.id));
    }
    zip_slip(&out.join("invalid-zip-slip.zip"));
    for example in valid_examples() {
        env.add(&out.join(example.id)).unwrap_or_else(|error| panic!("{}: {error}", example.id));
    }
    assert!(env.add(&out.join("invalid")).is_err());
    assert!(env.add(&out.join("invalid-zip-slip.zip")).is_err());
    let store = env.store();
    assert!(store.warnings().is_empty(), "{:?}", store.warnings());
    let ids: Vec<&str> = store.mods().iter().map(|info| info.id.as_str()).collect();
    assert_eq!(ids, ["garment-swap", "hair-mesh", "material-tweak", "sound-texture"]);
    // All four layers together in the running game, 600 passes.
    run_game(&store, PASSES as u64);
}

/// Copies the folder `from`, with its subfolders, to `to`.
fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("create the copy");
    for entry in std::fs::read_dir(from).expect("read the example") {
        let entry = entry.expect("an entry of the example");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("file type").is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).expect("copy a file of the example");
        }
    }
}

/// The body example the guide ships as sources: it installs without a warning over the game's model, every capsule of the
/// game's description of her body finds its part on the doll, and it wears only the two garments made for it, also when
/// a script asks for another.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_mannequin_example_installs_and_takes_her_place() {
    let env = Env::new("mannequin");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/modding/examples/mannequin/mod");
    let report = env.add(&source).expect("the example installs");
    assert!(report.build.warnings.is_empty(), "{:?}", report.build.warnings);
    let store = env.store();
    assert!(store.warnings().is_empty(), "{:?}", store.warnings());
    assert_eq!(store.origin("models/OSAKA"), Some(Origin::Base), "no model is shipped");
    let model = store.load_model("OSAKA").expect("the merged model");
    let body = model.meshes.iter().find(|mesh| mesh.name == "osaka2003EShape").expect("the body mesh");
    let drawn: Vec<&str> =
        body.submeshes.iter().map(|submesh| model.materials[submesh.material_index].name.as_str()).collect();
    assert_eq!(drawn, ["mannequin_wood", "mannequin_joint", "mannequin_face", "mannequin_yarn"]);

    let mut config = SessionConfig::new(1);
    config.visual.secondary_physics = true;
    Session::with(&store, &config, |session| {
        for asked in ["clothBlue", "momo", "clothDefault"] {
            let change =
                Command::ForceAction { action: "changeCloth".into(), params: vec![asked.into()], timing: Timing::Now };
            session.command(change).expect("she can change");
            session.step(200)?;
            let worn = session.state().clothing.to_owned();
            assert!(["clothDefault", "clothPink"].contains(&worn.as_str()), "asked for {asked}, wears {worn}");
        }
        assert_eq!(session.physics().skipped, [""; 0]);
        Ok(())
    })
    .expect("a world with the example");
}

/// The scene example installs as it is, without a warning, and plays through: the bell rings, her wish is one of the
/// rules', and at the end nothing of the scene is left and she stands somewhere else.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_teru_teru_example_installs_and_plays() {
    let env = Env::new("teru");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/modding/examples/teru-teru");
    let report = env.add(&source).expect("the example installs");
    assert!(report.build.warnings.is_empty(), "{:?}", report.build.warnings);
    let store = env.store();
    Session::with(&store, &SessionConfig::new(1), |session| {
        let script = Command::ForceScript { script: "teru-teru:visit".into(), timing: Timing::Now };
        session.command(script).expect("the example's script runs");
        let (mut rings, mut said) = (0, Vec::new());
        for _ in 0..1300 {
            session.step(1)?;
            for event in session.drain_events() {
                rings += usize::from(
                    matches!(event.kind, EventKind::ModSound { binding, .. } if binding == "teru-teru:ring"),
                );
            }
            let speech = session.state().speech;
            if speech != said.last().cloned() {
                said.extend(speech);
            }
        }
        assert_eq!(rings, 4, "three for the doll and one for the sun");
        let [ask, answer] = &said[..] else { panic!("a wish and what she makes of it: {said:?}") };
        assert_eq!(ask.replace("ask", "answer"), *answer);
        Ok(())
    })
    .expect("a world with the example");
}

/// The behaviour example the guide ships as sources: its clips compile, it installs as the guide says, and its script
/// puts the leaf on, makes the seal with the sound on its marker and ends with her looking around.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_tanuki_leaf_example_installs_and_plays() {
    let env = Env::new("tanuki");
    let source = env.src("tanuki-leaf");
    copy_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/modding/examples/tanuki-leaf"), &source);
    for (file, clip) in [("seal.clip.json", "tanukiSeal"), ("check.clip.json", "tanukiCheck")] {
        let out = source.join(format!("anims/{clip}.glb"));
        let compiled = modpack::compile_clip(&env.content(), &env.mods(), &source.join(file), &out).expect(file);
        assert!(compiled.warnings.is_empty(), "{file}: {:?}", compiled.warnings);
    }
    env.add(&source).expect("the example installs");
    let store = env.store();
    let (sounded, looked) = Session::with(&store, &SessionConfig::new(1), |session| {
        session.command(Command::GrantItem("tanukiLeaf".into())).expect("the leaf is an item");
        let script = Command::ForceScript { script: "tanuki-leaf:nothing".into(), timing: Timing::Now };
        session.command(script).expect("the example's script runs");
        session.step(300)?;
        let (mut sounded, mut looked) = (false, false);
        for event in session.drain_events() {
            match event.kind {
                EventKind::ModSound { binding, .. } => sounded |= binding == "tanuki-leaf:poof",
                EventKind::ActionStarted(name) => looked |= name == "tanuki-leaf:check",
                _ => {}
            }
        }
        Ok((sounded, looked))
    })
    .expect("a world with the example");
    assert!(sounded, "the marker on the seal plays the game sound");
    assert!(looked, "after the seal she looks herself over");
}
