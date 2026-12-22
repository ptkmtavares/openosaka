//! Author projects are checked and packed without modifying installed mods.
#![cfg(feature = "mods")]

use std::{collections::HashSet, error::Error, fs, path::Path, process::Output};

use crate::support::{Scratch, stderr, stdout};
use openosaka_content::{ContentStore, Origin};
use openosaka_import::{ContentWriter, modpack};

type TestResult = Result<(), Box<dyn Error>>;

fn run(scratch: &Scratch, args: &[&str]) -> Result<Output, Box<dyn Error>> {
    Ok(scratch.command().arg("--content").arg(scratch.path().join("content")).arg("mod").args(args).output()?)
}

fn success(scratch: &Scratch, args: &[&str]) -> Result<Output, Box<dyn Error>> {
    let output = run(scratch, args)?;
    assert!(output.status.success(), "{args:?}: {}", stderr(&output));
    Ok(output)
}
fn animation(value: f32) -> Result<Vec<u8>, Box<dyn Error>> {
    let values = [0.0_f32, 1.0, 0.0, 0.0, 0.0, 0.0, value, 0.0];
    let bin: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    let json = serde_json::json!({
        "asset": {"version": "2.0"},
        "nodes": [{"name": "propRoot"}],
        "scenes": [{"nodes": [0]}],
        "animations": [{"samplers": [{"input": 0, "output": 1}],
            "channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}]}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": 8},
                        {"buffer": 0, "byteOffset": 8, "byteLength": 24}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 2, "type": "SCALAR",
                        "min": [0], "max": [1]},
                       {"bufferView": 1, "componentType": 5126, "count": 2, "type": "VEC3"}]
    });
    let mut text = serde_json::to_vec(&json)?;
    while !text.len().is_multiple_of(4) {
        text.push(b' ');
    }
    let mut glb = b"glTF".to_vec();
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&u32::try_from(28 + text.len() + bin.len())?.to_le_bytes());
    glb.extend_from_slice(&u32::try_from(text.len())?.to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(&text);
    glb.extend_from_slice(&u32::try_from(bin.len())?.to_le_bytes());
    glb.extend_from_slice(b"BIN\0");
    glb.extend_from_slice(&bin);
    Ok(modpack::convert_animation("TEST_CLIP", &glb, &|_| None)?)
}

fn wav(sample: i16) -> Vec<u8> {
    let samples = vec![sample; 480];
    let data_len = u32::try_from(samples.len() * 2).unwrap();
    let mut wav = b"RIFF".to_vec();
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&48_000u32.to_le_bytes());
    wav.extend_from_slice(&96_000u32.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    wav
}

fn base(scratch: &Scratch) -> TestResult {
    let fixture = scratch.path().join("fixture");
    fs::create_dir_all(&fixture)?;
    let vertices: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    let bytes: Vec<u8> = vertices.iter().flatten().flat_map(|n| n.to_le_bytes()).collect();
    fs::write(fixture.join("mesh.bin"), bytes)?;
    fs::write(
        fixture.join("model.gltf"),
        r#"{
      "asset":{"version":"2.0"}, "scene":0, "scenes":[{"nodes":[0]}],
      "nodes":[{"name":"propRoot","mesh":0}],
      "meshes":[{"name":"propMesh","primitives":[{"attributes":{"POSITION":0},"material":0}]}],
      "materials":[{"name":"maruKage_m0"}],
      "buffers":[{"uri":"mesh.bin","byteLength":36}],
      "bufferViews":[{"buffer":0,"byteLength":36}],
      "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}]
    }"#,
    )?;
    let glb = modpack::convert_model("TEST_PROP", &fixture.join("model.gltf"), &HashSet::new())?;
    let mut writer = ContentWriter::new(&scratch.path().join("content/base"))?;
    writer.put("models/TEST_PROP", "glb", &glb)?;
    writer.put("anims/TEST_CLIP", "glb", &animation(1.0)?)?;
    fs::write(fixture.join("base.wav"), wav(0))?;
    writer.put("sounds/tvRegi", "opus", &modpack::convert_sound("sounds/tvRegi", &fixture.join("base.wav"))?)?;
    writer.put("sounds/REGISTER", "opus", &modpack::convert_sound("sounds/REGISTER", &fixture.join("base.wav"))?)?;
    writer.finish(Vec::new(), Vec::new())?;
    Ok(())
}

fn path(path: &Path) -> &str {
    path.to_str().unwrap()
}

#[test]
fn material_project_checks_packs_and_installs() -> TestResult {
    let scratch = Scratch::new("mod-authoring")?;
    base(&scratch)?;
    let project = scratch.path().join("blue source");
    let archive = scratch.path().join("blue.zip");
    let detail = success(&scratch, &["targets", "--model", "TEST_PROP"])?;
    assert!(stdout(&detail).contains("maruKage_m0"));
    assert!(stdout(&detail).contains("propRoot"));
    let targets = success(&scratch, &["targets", "MoDeLs/"])?;
    assert!(stdout(&targets).contains("models/TEST_PROP (base)"));
    let clip = success(&scratch, &["targets", "anims/test_clip"])?;
    assert!(stdout(&clip).contains("anims/TEST_CLIP (base) 60 frames\n  nodes: propRoot\n"), "{}", stdout(&clip));
    let sounds = success(&scratch, &["targets", "sounds/"])?;
    assert!(stdout(&sounds).contains("sounds/REGISTER (base) [cue: tvRegi]"));
    assert!(stdout(&success(&scratch, &["targets", "no-such-target"])?).contains("No matching resources"));
    assert!(!run(&scratch, &["targets", "--model", "missing"])?.status.success());

    let init = success(&scratch, &["init", "blue-shadow", path(&project)])?;
    assert!(stdout(&init).contains("mod build --check"));
    assert!(fs::read_to_string(project.join("mod.toml"))?.contains("version = \"0.1.0\""));
    let patch = project.join("models/OSAKA.materials.toml");
    assert!(fs::read_to_string(&patch)?.contains("maruKage_m0"));
    fs::rename(patch, project.join("models/TEST_PROP.materials.toml"))?;
    let checked = success(&scratch, &["build", "--check", path(&project), "--pack", path(&archive)])?;
    assert!(stdout(&checked).contains("Checked blue-shadow; not installed"));
    assert!(!scratch.path().join("mods").exists());
    let prior = fs::read(&archive)?;
    assert!(!run(&scratch, &["build", "--check", path(&project), "--pack", path(&archive)])?.status.success());
    assert_eq!(fs::read(&archive)?, prior);
    assert!(!run(&scratch, &["init", "other", path(&project)])?.status.success());

    let opened = scratch
        .command()
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .arg("--content")
        .arg(scratch.path().join("content"))
        .arg(&archive)
        .output()?;
    assert!(opened.status.success(), "{}", stderr(&opened));
    let store = ContentStore::open_with_mods(&scratch.path().join("content"), &scratch.path().join("mods"))?;
    assert_eq!(store.model_origin("models/TEST_PROP"), Some(Origin::Mod("blue-shadow")));
    assert_eq!(store.load_model("TEST_PROP")?.materials[0].rgba, [0.2, 0.4, 0.6, 1.0]);
    assert!(stdout(&success(&scratch, &["targets", "models/"])?).contains("blue-shadow"));

    success(&scratch, &["remove", "blue-shadow"])?;
    success(&scratch, &["add", path(&project)])?;
    let folder_store = ContentStore::open_with_mods(&scratch.path().join("content"), &scratch.path().join("mods"))?;
    assert_eq!(folder_store.load_model("TEST_PROP")?.materials[0].rgba, [0.2, 0.4, 0.6, 1.0]);

    fs::create_dir(project.join("sound-events"))?;
    fs::write(project.join("sound-events/bad.toml"), b"event = \"unknown\"\n")?;
    assert!(!run(&scratch, &["build", "--check", path(&project)])?.status.success());
    fs::remove_dir_all(project.join("sound-events"))?;
    fs::write(
        project.join("models/TEST_PROP.materials.toml"),
        b"[[material]]\nname = \"missing\"\nrgba = [1,1,1,1]\n",
    )?;
    assert!(!run(&scratch, &["build", "--check", path(&project)])?.status.success());
    let store = ContentStore::open_with_mods(&scratch.path().join("content"), &scratch.path().join("mods"))?;
    assert_eq!(store.load_model("TEST_PROP")?.materials[0].rgba, [0.2, 0.4, 0.6, 1.0]);
    Ok(())
}

#[test]
fn sound_event_starter_checks_and_packs() -> TestResult {
    let scratch = Scratch::new("mod-sound-starter")?;
    base(&scratch)?;
    let project = scratch.path().join("sound-source");
    let archive = scratch.path().join("sound.zip");
    success(&scratch, &["init", "sound-pack", path(&project), "--template", "sound-event"])?;
    let manifest = fs::read_to_string(project.join("mod.toml"))?;
    assert!(manifest.contains("api = 5"));
    let event = fs::read_to_string(project.join("rules/sound.luau"))?;
    assert!(event.contains("action = \"stand\""));
    assert!(project.join("sounds/openosaka-mod/sound-pack/tap.wav").is_file());
    success(&scratch, &["build", "--check", path(&project), "--pack", path(&archive)])?;
    success(&scratch, &["add", path(&archive)])?;
    Ok(())
}

/// The rules starter is checked and installed, and `debug rules diff` then names the weight it changes.
#[cfg(feature = "debug")]
#[test]
fn rules_starter_installs_and_the_diff_shows_its_change() -> TestResult {
    let scratch = Scratch::new("mod-rules-starter")?;
    base(&scratch)?;
    let project = scratch.path().join("rules-source");
    success(&scratch, &["init", "fewer", path(&project), "--template", "rules"])?;
    assert!(fs::read_to_string(project.join("mod.toml"))?.contains("api = 5"));
    assert!(project.join("rules/10-fewer-dances.luau").is_file());
    success(&scratch, &["build", "--check", path(&project)])?;
    let diff = |scratch: &Scratch| -> Result<String, Box<dyn Error>> {
        let output = scratch
            .command()
            .arg("--content")
            .arg(scratch.path().join("content"))
            .args(["debug", "rules", "diff"])
            .output()?;
        assert!(output.status.success(), "{}", stderr(&output));
        Ok(stdout(&output))
    };
    assert!(diff(&scratch)?.contains("built-in rules"));
    success(&scratch, &["add", path(&project)])?;
    let changes = diff(&scratch)?;
    assert!(changes.contains("~ choice_record fallback_dance: weight 50 -> 25"), "{changes}");
    Ok(())
}

#[test]
fn mod_profile_round_trip_and_refuses_changed_sources() -> TestResult {
    let first = Scratch::new("mod-profile-export")?;
    let second = Scratch::new("mod-profile-apply")?;
    base(&first)?;
    base(&second)?;
    let source = first.path().join("source");
    let archive = first.path().join("source.zip");
    let profile = first.path().join("profile.toml");
    success(&first, &["init", "blue", path(&source)])?;
    fs::rename(source.join("models/OSAKA.materials.toml"), source.join("models/TEST_PROP.materials.toml"))?;
    success(&first, &["build", "--check", path(&source), "--pack", path(&archive)])?;
    success(&first, &["add", path(&source)])?;
    success(&first, &["profile", "export", path(&profile)])?;
    assert!(!run(&first, &["profile", "export", path(&profile)])?.status.success());

    success(&second, &["add", path(&archive)])?;
    success(&second, &["disable", "blue"])?;
    success(&second, &["profile", "apply", path(&profile)])?;
    let store = ContentStore::open_with_mods(&second.path().join("content"), &second.path().join("mods"))?;
    assert_eq!(store.model_origin("models/TEST_PROP"), Some(Origin::Mod("blue")));
    let order = second.path().join("mods/order.txt");
    let before = fs::read(&order)?;
    let invalid = first.path().join("invalid.toml");
    let text = fs::read_to_string(&profile)?.replace("version = \"0.1.0\"", "version = \"wrong\"");
    fs::write(&invalid, text)?;
    assert!(!run(&second, &["profile", "apply", path(&invalid)])?.status.success());
    assert_eq!(fs::read(&order)?, before);

    let empty = first.path().join("empty.toml");
    fs::write(&empty, "format = 1\nmods = []\n")?;
    success(&second, &["profile", "apply", path(&empty)])?;
    let store = ContentStore::open_with_mods(&second.path().join("content"), &second.path().join("mods"))?;
    assert_eq!(store.model_origin("models/TEST_PROP"), Some(Origin::Base));
    Ok(())
}

#[test]
fn whole_model_clip_and_sound_replacements_resolve_from_folder_and_pack() -> TestResult {
    let scratch = Scratch::new("mod-authoring-replacements")?;
    base(&scratch)?;
    let project = scratch.path().join("replacements");
    let archive = scratch.path().join("replacements.zip");
    fs::create_dir_all(project.join("models"))?;
    fs::create_dir_all(project.join("anims"))?;
    fs::create_dir_all(project.join("sounds"))?;
    fs::write(project.join("mod.toml"), "api = 5\nid = \"replacements\"\nname = \"replacements\"\nversion = \"1\"\n")?;
    let model =
        fs::read_to_string(scratch.path().join("fixture/model.gltf"))?.replace("maruKage_m0", "replacementMaterial");
    fs::write(project.join("models/TEST_PROP.gltf"), model)?;
    fs::copy(scratch.path().join("fixture/mesh.bin"), project.join("models/mesh.bin"))?;
    let clip = animation(4.0)?;
    fs::write(project.join("anims/TEST_CLIP.glb"), &clip)?;
    fs::write(project.join("sounds/tvRegi.wav"), wav(12_000))?;
    let content = scratch.path().join("content");
    let mods = scratch.path().join("mods");
    let base = ContentStore::open_with_mods(&content, &mods)?;
    let old_clip = base.read_bytes("anims/TEST_CLIP", "glb")?;
    let old_sound = base.read_bytes("sounds/tvRegi", "opus")?;
    success(&scratch, &["build", "--check", path(&project), "--pack", path(&archive)])?;
    success(&scratch, &["add", path(&archive)])?;
    let packed = ContentStore::open_with_mods(&content, &mods)?;
    assert_eq!(packed.load_model("TEST_PROP")?.materials[0].name, "replacementMaterial");
    assert_eq!(packed.read_bytes("anims/TEST_CLIP", "glb")?, clip);
    assert_ne!(packed.read_bytes("anims/TEST_CLIP", "glb")?, old_clip);
    let sound = packed.read_bytes("sounds/tvRegi", "opus")?;
    assert_ne!(sound, old_sound);
    for prefix in ["models/", "anims/", "sounds/"] {
        assert!(stdout(&success(&scratch, &["targets", prefix])?).contains("replacements"));
    }
    success(&scratch, &["remove", "replacements"])?;
    success(&scratch, &["add", path(&project)])?;
    let folder = ContentStore::open_with_mods(&content, &mods)?;
    assert_eq!(folder.load_model("TEST_PROP")?.materials[0].name, "replacementMaterial");
    assert_eq!(folder.read_bytes("anims/TEST_CLIP", "glb")?, clip);
    assert_eq!(folder.read_bytes("sounds/tvRegi", "opus")?, sound);
    Ok(())
}
