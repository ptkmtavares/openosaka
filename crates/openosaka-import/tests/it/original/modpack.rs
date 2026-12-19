//! `mod add`, `mod build` and `mod list` against content imported from the original game. Every test works in its own scratch tree under the temp dir.
use crate::support::base_content;
use crate::support::mod_models::prop;
use crate::support::modpack::{Scratch, base_bytes, error, mod_toml, tree_of, write_files, write_mod, write_zip};
use openosaka_content::{BuildRecord, ContentStore, Origin};
use openosaka_import::modpack::{self, ModState};
use serde_json::{Value, json};
use std::path::PathBuf;
use zip::CompressionMethod;

/// `glb` with every node called `from` renamed to `to`.
fn rename_node(glb: &[u8], from: &str, to: &str) -> Vec<u8> {
    let json_len = u32::from_le_bytes(glb[12..16].try_into().expect("len")) as usize;
    let mut json: Value = serde_json::from_slice(&glb[20..20 + json_len]).expect("GLB JSON");
    let mut renamed = 0;
    for node in json["nodes"].as_array_mut().expect("nodes") {
        if node["name"] == from {
            node["name"] = json!(to);
            renamed += 1;
        }
    }
    assert!(renamed > 0, "no node {from}");
    let mut json_bytes = serde_json::to_vec(&json).expect("serialize");
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }
    let rest = &glb[20 + json_len..];
    let mut out = b"glTF".to_vec();
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&((12 + 8 + json_bytes.len() + rest.len()) as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(rest);
    out
}

fn patch_mod(scratch: &Scratch, id: &str, alpha: &str) -> PathBuf {
    let dir = scratch.src(id);
    let toml = format!("[[material]]\nname = \"maruKage_m0\"\nalpha = {alpha}\n");
    write_mod(&dir, id, &[("models/OSAKA.materials.toml", toml.as_bytes())]);
    dir
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn add_folder_installs_builds_and_appends_order() {
    let scratch = Scratch::new("folder");
    let source = scratch.src("pack");
    write_mod(
        &source,
        "swap-test",
        &[
            ("textures/WHITETEX.ktx2", &base_bytes("textures/WHITETEX.ktx2")),
            ("sounds/HELI2.opus", &base_bytes("sounds/HELI2.opus")),
            ("anims/osakaFuro01.glb", &base_bytes("anims/osakaFuro01.glb")),
            ("models/CLOTH.glb", &base_bytes("models/CLOTH.glb")),
        ],
    );
    let report = scratch.add(&source).expect("add");
    assert_eq!(report.manifest.id, "swap-test");
    assert_eq!(report.installed, scratch.mods().join("swap-test"));
    assert!(report.order_added);
    assert_eq!(report.build.resources, ["anims/osakaFuro01", "models/CLOTH", "sounds/HELI2", "textures/WHITETEX"]);
    assert_eq!(scratch.order(), "swap-test\n");
    assert!(scratch.mods().join("swap-test/textures/WHITETEX.ktx2").is_file());
    let built = scratch.mods().join(".built/swap-test");
    for file in ["content.toml", "build.toml", "mod.toml", "textures/WHITETEX.ktx2", "models/CLOTH.glb"] {
        assert!(built.join(file).is_file(), "{file} missing in the built layer");
    }
    assert_eq!(std::fs::read(built.join("mod.toml")).expect("mod.toml"), mod_toml("swap-test").as_bytes());
    let record = BuildRecord::read(&built).expect("build.toml");
    assert_eq!(record.api, openosaka_content::BUILD_API);
    assert!(record.sources.iter().any(|s| s.path == "textures/WHITETEX.ktx2"));
    assert!(record.is_fresh(&scratch.mods().join("swap-test")).expect("fresh check"));

    let store = scratch.store();
    assert!(store.warnings().is_empty(), "{:?}", store.warnings());
    assert_eq!(store.mods().len(), 1);
    assert_eq!(store.origin("textures/WHITETEX"), Some(Origin::Mod("swap-test")));
    assert_eq!(store.origin("textures/OSAKA_SKINLEG"), Some(Origin::Base));
    store.load_texture("WHITETEX").expect("mod texture decodes");
    store.load_model("CLOTH").expect("mod model loads");
    let leftovers: Vec<_> =
        tree_of(&scratch.mods()).into_keys().filter(|p| p.contains(".tmp-") || p.contains(".old-")).collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn add_zip_installs_zip_and_builds() {
    let scratch = Scratch::new("zip");
    let source = scratch.root.join("src/blue-dress.zip");
    write_zip(
        &source,
        &[
            ("mod.toml", mod_toml("blue-dress").as_bytes()),
            ("textures/WHITETEX.ktx2", &base_bytes("textures/WHITETEX.ktx2")),
            ("sounds/HELI2.opus", &base_bytes("sounds/HELI2.opus")),
        ],
        CompressionMethod::Deflated,
    );
    let report = scratch.add(&source).expect("add zip");
    assert_eq!(report.installed, scratch.mods().join("blue-dress.zip"));
    assert!(!scratch.mods().join("blue-dress").exists(), "a zip stays a zip");
    assert_eq!(scratch.order(), "blue-dress\n");
    let record = BuildRecord::read(&scratch.mods().join(".built/blue-dress")).expect("build.toml");
    assert_eq!(record.sources.len(), 1);
    assert_eq!(record.sources[0].path, "blue-dress.zip");
    let store = scratch.store();
    assert!(store.warnings().is_empty(), "{:?}", store.warnings());
    assert_eq!(store.origin("sounds/HELI2"), Some(Origin::Mod("blue-dress")));
    store.load_sound("HELI2").expect("sound decodes");
    // The zip rebuilds from mods/ too.
    let again = modpack::build(&base_content(), &scratch.mods(), Some("blue-dress")).expect("rebuild");
    assert_eq!(again.reports[0].resources, ["sounds/HELI2", "textures/WHITETEX"]);
}

/// A mod the importer is asked to take: its files, and what the refusal message must name or the resources it builds.
struct Case {
    id: String,
    files: Vec<(String, Vec<u8>)>,
    names: Vec<String>,
}

fn case(id: &str, files: &[(&str, &[u8])], names: &[&str]) -> Case {
    Case {
        id: id.into(),
        files: files.iter().map(|(path, bytes)| ((*path).into(), bytes.to_vec())).collect(),
        names: names.iter().map(|name| (*name).into()).collect(),
    }
}

impl Case {
    fn files(&self) -> Vec<(&str, &[u8])> {
        self.files.iter().map(|(path, bytes)| (path.as_str(), bytes.as_slice())).collect()
    }
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn refused_mods_name_what_is_wrong() {
    let scratch = Scratch::new("refused");
    let white = base_bytes("textures/WHITETEX.ktx2");
    let material = scratch.store().load_model("OSAKA").expect("OSAKA").materials[0].name.clone();
    let cloth = base_bytes("models/CLOTH.glb");
    let with_white =
        |id: &str, file: &str, bytes: &[u8]| case(id, &[(file, bytes), ("textures/WHITETEX.ktx2", &white)], &[file]);
    let patch = |id: &str, file: &str, body: &str, name: &str| {
        let body = body.replace("MATERIAL", &material);
        case(id, &[(file, body.as_bytes())], &[name, id])
    };
    let behavior = format!("{}\n[behavior]\nscript = \"x.lua\"\n", mod_toml("behavior"));
    let mut cases = vec![
        with_white("deep", "extras/notes.txt", b"hello"),
        with_white("png", "textures/skin.png", b"\x89PNG"),
        with_white("badktx", "textures/bad.ktx2", b"not a ktx2 file"),
        with_white("badopus", "sounds/bad.opus", b"OggS truncated"),
        with_white("badglb", "anims/bad.glb", b"glTF"),
        // Two input files for one resource.
        case(
            "clash",
            &[("textures/A.ktx2", &white), ("textures/a.ktx2", &white)],
            &["textures/A.ktx2", "textures/a.ktx2"],
        ),
        case(
            "behavior",
            &[("mod.toml", behavior.as_bytes()), ("textures/WHITETEX.ktx2", &white)],
            &["unknown field", "behavior"],
        ),
        case("bad-id", &[("mod.toml", mod_toml("Bad Id").as_bytes())], &["invalid"]),
        patch("ghost-name", "models/OSAKA.materials.toml", "[[material]]\nname = \"nope\"\nalpha = 0.5\n", "nope"),
        patch(
            "bad-key",
            "models/OSAKA.materials.toml",
            "[[material]]\nname = \"x\"\ntransparency = 0.5\n",
            "transparency",
        ),
        patch(
            "no-model",
            "models/NOSUCHMODEL.materials.toml",
            "[[material]]\nname = \"x\"\nalpha = 0.5\n",
            "NOSUCHMODEL",
        ),
        patch(
            "no-texture",
            "models/OSAKA.materials.toml",
            "[[material]]\nname = \"MATERIAL\"\ntexture = \"textures/not_there\"\n",
            "not_there",
        ),
        patch("not-a-patch", "models/OSAKA.toml", "x = 1\n", "materials.toml"),
        // A model whose nodes the game needs by name.
        case(
            "bald",
            &[("models/OSAKA.glb", &rename_node(&base_bytes("models/OSAKA.glb"), "hairBackRBe", "hairBackRBX"))],
            &["bald", "models/OSAKA", "hairBackRBe"],
        ),
        case("no-osaka", &[("models/OSAKA.glb", &prop().glb())], &["models/OSAKA", "osakaRoot"]),
        // A garment bone OSAKA does not have is named with the model and its material.
        case(
            "cloth-bad",
            &[("models/CLOTH.glb", &rename_node(&cloth, "spine1", "spineMissing"))],
            &["models/CLOTH", "spineMissing", "osaka_clothStandard"],
        ),
    ];
    for file in ["models/PROP.fbx", "models/PROP.blend", "models/PROP.txt", "models/PROP.json"] {
        let id = format!("format-{}", file.rsplit('.').next().expect("extension"));
        cases.push(case(&id, &[(file, b"x")], &[file, "unrecognized", "glTF"]));
    }
    for case in &cases {
        let message = scratch.refused(&case.id, &case.files());
        for name in &case.names {
            assert!(message.contains(name.as_str()), "{}: {name:?} is not named in {message}", case.id);
        }
    }
    // The mod folder must have a mod.toml.
    let source = scratch.src("nomanifest");
    write_files(&source, &[("textures/WHITETEX.ktx2", &white)]);
    assert!(error(scratch.add(&source)).contains("mod.toml"));
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn accepted_mods_install_and_load() {
    let cloth = base_bytes("models/CLOTH.glb");
    let osaka = base_bytes("models/OSAKA.glb");
    let white = base_bytes("textures/WHITETEX.ktx2");
    let material =
        Scratch::new("accepted-material").store().load_model("OSAKA").expect("OSAKA").materials[0].name.clone();
    let tint = format!("[[material]]\nname = \"{material}\"\ntexture = \"textures/my_skin\"\n");
    let cases = [
        // The untouched base models are accepted as whole-model replacements.
        case("osaka-as-is", &[("models/OSAKA.glb", &osaka)], &["models/OSAKA"]),
        case("cloth-as-is", &[("models/CLOTH.glb", &cloth)], &["models/CLOTH"]),
        // A texture the mod itself ships is found by its patch.
        case(
            "own-texture",
            &[("models/OSAKA.materials.toml", tint.as_bytes()), ("textures/my_skin.ktx2", &white)],
            &["models/OSAKA.materials", "textures/my_skin"],
        ),
    ];
    for case in &cases {
        let scratch = Scratch::new("accepted");
        let report = scratch.build_mod(&case.id, &case.files()).unwrap_or_else(|e| panic!("{}: {e}", case.id));
        assert_eq!(report.build.resources, case.names, "{}", case.id);
        let store = scratch.store();
        for model in
            case.names.iter().filter_map(|name| name.strip_prefix("models/")).filter(|name| !name.contains('.'))
        {
            store.load_model(model).unwrap_or_else(|e| panic!("{}: {model}: {e}", case.id));
        }
    }
}

/// One of the mods `check_conflicts` adds in order.
enum Spec {
    /// Retints a material of OSAKA (`models/OSAKA.materials.toml`).
    Patch(&'static str),
    /// Replaces OSAKA as a whole.
    Whole(&'static str),
}

/// `mod list` after adding `specs` in order: the conflicts it reports as `(resource, mods)`.
fn check_conflicts(case: &str, specs: &[Spec], conflicts: &[(&str, &[&str])]) {
    let scratch = Scratch::new("conflicts");
    for spec in specs {
        match spec {
            Spec::Patch(id) => scratch.add(&patch_mod(&scratch, id, "0.25")),
            Spec::Whole(id) => scratch.build_mod(id, &[("models/OSAKA.glb", &base_bytes("models/OSAKA.glb"))]),
        }
        .unwrap_or_else(|e| panic!("{case}: {e}"));
    }
    let report = modpack::list(&base_content(), &scratch.mods()).expect("list");
    let found: Vec<(&str, Vec<&str>)> =
        report.conflicts.iter().map(|c| (c.resource.as_str(), c.mods.iter().map(String::as_str).collect())).collect();
    let expected: Vec<(&str, Vec<&str>)> =
        conflicts.iter().map(|(resource, mods)| (*resource, mods.to_vec())).collect();
    assert_eq!(found, expected, "{case}");
    assert!(report.mods.iter().all(|m| m.state == ModState::Ok && m.resources[0].replaces_base), "{case}");
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn list_reports_only_what_a_later_mod_makes_the_runtime_lose() {
    // The runtime applies both patches in order (the last alpha wins): nothing is lost, so nothing is a conflict.
    check_conflicts("two patches", &[Spec::Patch("a"), Spec::Patch("b")], &[]);
    // A whole-model replacement drops the patch under it, and the replacing mod wins.
    check_conflicts(
        "patch dropped",
        &[Spec::Patch("retint"), Spec::Whole("whole")],
        &[("models/OSAKA.materials", &["retint", "whole"])],
    );
    // In the other order the patch applies on top of the replacement.
    check_conflicts("patch above", &[Spec::Whole("whole"), Spec::Patch("retint")], &[]);
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn every_base_model_survives_a_whole_model_replacement() {
    // Every model of the base content passes the contract and garment checks when a mod re-supplies it.
    let scratch = Scratch::new("allmodels");
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for entry in std::fs::read_dir(base_content().join("base/models")).expect("models") {
        let path = entry.expect("entry").path();
        let name = path.file_name().expect("name").to_string_lossy().into_owned();
        files.push((format!("models/{name}"), std::fs::read(&path).expect("read")));
    }
    let source = scratch.src("all");
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    write_mod(&source, "all", &refs);
    let report = scratch.add(&source).expect("all base models");
    assert_eq!(report.build.resources.len(), files.len());
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn patch_names_with_a_dot_round_trip_through_the_store() {
    let scratch = Scratch::new("patch");
    let store = ContentStore::open_with_mods(&base_content(), &scratch.mods()).expect("base");
    let material = store.load_model("OSAKA").expect("OSAKA").materials[0].name.clone();
    let patch = format!("[[material]]\nname = \"{material}\"\nalpha = 0.5\n");
    let source = scratch.src("tint");
    write_mod(&source, "tint", &[("models/OSAKA.materials.toml", patch.as_bytes())]);
    let report = scratch.add(&source).expect("materials patch");
    assert_eq!(report.build.resources, ["models/OSAKA.materials"]);
    let store = scratch.store();
    assert_eq!(store.origin("models/OSAKA.materials"), Some(Origin::Mod("tint")));
    assert_eq!(store.origin("models/OSAKA"), Some(Origin::Base));
    let model = store.load_model("OSAKA").expect("patched OSAKA");
    assert!(model.materials.iter().filter(|m| m.name == material).all(|m| (m.rgba[3] - 0.5).abs() < 1e-6));

    // A mesh patch that names OSAKA's own meshes replaces them with themselves.
    let source = scratch.src("meshes");
    write_mod(&source, "meshes", &[("models/OSAKA.meshes.glb", &base_bytes("models/OSAKA.glb"))]);
    scratch.add(&source).expect("meshes patch");
    let store = scratch.store();
    assert_eq!(store.origin("models/OSAKA.meshes"), Some(Origin::Mod("meshes")));
    store.load_model("OSAKA").expect("OSAKA with both patches");
}
