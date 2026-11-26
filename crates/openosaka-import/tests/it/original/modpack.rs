//! `mod add`, `mod build` and `mod list` against content imported from the original game. Every test works in its own scratch tree under the temp dir.
use crate::support::base_content;
use crate::support::mod_models::prop;
use crate::support::modpack::{
    Scratch, base_bytes, error, mod_toml, stored, tree_of, write_files, write_mod, write_zip,
};
use openosaka_content::{BuildRecord, ContentStore};
use openosaka_import::modpack::{self, ModState};
use serde_json::{Value, json};
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

fn assert_nothing_installed(scratch: &Scratch) {
    assert!(
        !scratch.mods().exists(),
        "a refused mod must not even create mods/ ({:?})",
        tree_of(&scratch.mods()).keys().collect::<Vec<_>>()
    );
}

fn texture_mod(scratch: &Scratch, id: &str, texture: &str) -> PathBuf {
    let dir = scratch.src(id);
    write_mod(&dir, id, &[(&format!("textures/{texture}.ktx2"), &base_bytes("textures/WHITETEX.ktx2"))]);
    dir
}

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
    assert_eq!(record.api, 1);
    assert!(record.sources.iter().any(|s| s.path == "textures/WHITETEX.ktx2"));
    assert!(record.is_fresh(&scratch.mods().join("swap-test")).expect("fresh check"));

    let store = scratch.store();
    assert!(store.warnings().is_empty(), "{:?}", store.warnings());
    assert_eq!(store.mods().len(), 1);
    assert_eq!(store.origin("textures/WHITETEX"), Some("swap-test"));
    assert_eq!(store.origin("textures/OSAKA_SKINLEG"), Some("base"));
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
    assert_eq!(store.origin("sounds/HELI2"), Some("blue-dress"));
    store.load_sound("HELI2").expect("sound decodes");
    // The zip rebuilds from mods/ too.
    let again = modpack::build(&base_content(), &scratch.mods(), Some("blue-dress")).expect("rebuild");
    assert_eq!(again.reports[0].resources, ["sounds/HELI2", "textures/WHITETEX"]);
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn zip_slip_absolute_backslash_and_symlink_are_rejected_before_writing() {
    let bytes = base_bytes("textures/WHITETEX.ktx2");
    let manifest = mod_toml("evil");
    let cases: [(&str, &str); 6] = [
        ("../escape.ktx2", "zip-slip"),
        ("textures/../../escape.ktx2", "zip-slip"),
        ("/tmp/escape.ktx2", "absolute path"),
        ("textures\\escape.ktx2", "\\"),
        ("C:escape.ktx2", "Windows drive path"),
        ("textures//escape.ktx2", "empty path component"),
    ];
    for (name, why) in cases {
        let scratch = Scratch::new("slip");
        let source = scratch.root.join("src/evil.zip");
        stored(&source, &[("mod.toml", manifest.as_bytes()), (name, &bytes)]);
        let message = error(scratch.add(&source));
        assert!(message.contains(why), "{name:?}: {message}");
        assert_nothing_installed(&scratch);
        assert!(!scratch.root.join("escape.ktx2").exists());
    }

    let scratch = Scratch::new("symlink");
    let source = scratch.root.join("src/evil.zip");
    {
        let mut zip = ZipWriter::new(
            File::create({
                std::fs::create_dir_all(source.parent().expect("parent")).expect("dirs");
                &source
            })
            .expect("create"),
        );
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        zip.start_file("mod.toml", options).expect("entry");
        zip.write_all(manifest.as_bytes()).expect("data");
        zip.add_symlink("textures/link.ktx2", "/etc/passwd", options).expect("symlink");
        zip.finish().expect("finish");
    }
    let message = error(scratch.add(&source));
    assert!(message.contains("symbolic link"), "{message}");
    assert_nothing_installed(&scratch);

    // A folder with a symbolic link is refused the same way.
    #[cfg(unix)]
    {
        let folder = scratch.src("linked");
        write_mod(&folder, "evil", &[]);
        std::fs::create_dir_all(folder.join("textures")).expect("dirs");
        std::os::unix::fs::symlink("/etc/passwd", folder.join("textures/link.ktx2")).expect("symlink");
        let message = error(scratch.add(&folder));
        assert!(message.contains("symbolic link"), "{message}");
        assert_nothing_installed(&scratch);
    }

    // Not a zip, not a folder.
    let text = scratch.root.join("src/readme.txt");
    write_files(&scratch.root.join("src"), &[("readme.txt", b"hello")]);
    assert!(error(scratch.add(&text)).contains("folder or a .zip file"));
    let truncated = scratch.root.join("src/broken.zip");
    std::fs::write(&truncated, b"PK\x03\x04 not really").expect("write");
    assert!(error(scratch.add(&truncated)).contains("invalid zip"));
    assert_nothing_installed(&scratch);
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn zip_bomb_and_entry_count_limits() {
    let scratch = Scratch::new("bomb");
    let source = scratch.root.join("src/bomb.zip");
    let zeros = vec![0u8; 16 << 20];
    write_zip(
        &source,
        &[("mod.toml", mod_toml("bomb").as_bytes()), ("textures/zeros.ktx2", &zeros)],
        CompressionMethod::Deflated,
    );
    let message = error(scratch.add(&source));
    assert!(message.contains("decompression ratio") && message.contains("textures/zeros.ktx2"), "{message}");
    assert_nothing_installed(&scratch);

    let source = scratch.root.join("src/many.zip");
    let names: Vec<String> = (0..=20_000).map(|n| format!("textures/n{n}.ktx2")).collect();
    let manifest = mod_toml("many");
    let mut entries: Vec<(&str, &[u8])> = vec![("mod.toml", manifest.as_bytes())];
    entries.extend(names.iter().map(|name| (name.as_str(), &b""[..])));
    stored(&source, &entries);
    let message = error(scratch.add(&source));
    assert!(message.contains("entries") && message.contains("20000"), "{message}");
    assert_nothing_installed(&scratch);
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn duplicate_zip_entries_rejected() {
    let bytes = base_bytes("textures/WHITETEX.ktx2");
    let manifest = mod_toml("dup");
    // Names that differ only by case collide on case-insensitive file systems and in the store.
    let scratch = Scratch::new("dupcase");
    let source = scratch.root.join("src/dup.zip");
    stored(&source, &[("mod.toml", manifest.as_bytes()), ("textures/A.ktx2", &bytes), ("textures/a.ktx2", &bytes)]);
    let message = error(scratch.add(&source));
    assert!(message.contains("duplicate entries") && message.contains("textures/A.ktx2"), "{message}");
    assert_nothing_installed(&scratch);

    // The very same name twice: the zip writer refuses to write it, so a second name of the same length is
    // renamed in the finished archive (central directory and local header).
    let source = scratch.root.join("src/exact.zip");
    stored(&source, &[("mod.toml", manifest.as_bytes()), ("textures/AAA.ktx2", &bytes), ("textures/AAB.ktx2", &bytes)]);
    let mut raw = std::fs::read(&source).expect("read zip");
    let from = b"textures/AAB.ktx2";
    let mut renamed = 0;
    for at in 0..raw.len() - from.len() {
        if &raw[at..at + from.len()] == from {
            raw[at..at + from.len()].copy_from_slice(b"textures/AAA.ktx2");
            renamed += 1;
        }
    }
    assert_eq!(renamed, 2, "local header and central directory");
    std::fs::write(&source, raw).expect("write zip");
    let message = error(scratch.add(&source));
    assert!(message.contains("duplicate entries"), "{message}");
    assert_nothing_installed(&scratch);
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
        case("behavior", &[("mod.toml", behavior.as_bytes()), ("textures/WHITETEX.ktx2", &white)], &["[behavior]"]),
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

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn build_checks_the_mod_id_against_its_folder() {
    let scratch = Scratch::new("idmismatch");
    write_mod(&scratch.mods().join("foo"), "bar", &[("textures/WHITETEX.ktx2", &base_bytes("textures/WHITETEX.ktx2"))]);
    let message = error(modpack::build(&base_content(), &scratch.mods(), Some("foo")));
    assert!(message.contains("does not match") && message.contains("foo") && message.contains("bar"), "{message}");
    assert!(!scratch.mods().join(".built/foo").exists());
    let message = error(modpack::build(&base_content(), &scratch.mods(), Some("Foo")));
    assert!(message.contains("invalid"), "{message}");
    let message = error(modpack::build(&base_content(), &scratch.mods(), Some("ghost")));
    assert!(message.contains("not found"), "{message}");
}

/// `order.txt` after adding `adds` (`(id, already listed)`) to a tree whose `order.txt` held `initial`, and where
/// `mod list` puts the last mod added.
fn check_order(case: &str, initial: &str, adds: &[(&str, bool)], expected: &str, position: usize) {
    let scratch = Scratch::new("order");
    std::fs::create_dir_all(scratch.mods()).expect("mods");
    std::fs::write(scratch.mods().join("order.txt"), initial).expect("order");
    for (id, listed) in adds {
        let report =
            scratch.add(&texture_mod(&scratch, id, "WHITETEX")).unwrap_or_else(|e| panic!("{case}: add {id}: {e}"));
        assert_eq!(report.order_added, !listed, "{case}: `{id}` listed before adding it: {listed}");
    }
    assert_eq!(scratch.order(), expected, "{case}");
    let last = adds.last().expect("a mod was added").0;
    let listing = modpack::list(&base_content(), &scratch.mods()).expect("list");
    let entry = listing.mods.iter().find(|m| m.id == last).unwrap_or_else(|| panic!("{case}: {last} not listed"));
    assert_eq!((entry.position, &entry.state), (Some(position), &ModState::Ok), "{case}");
    assert_eq!(scratch.store().mods().len(), adds.len(), "{case}");
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn add_keeps_the_order_file_as_the_user_wrote_it() {
    // `listed` is already in order.txt (without a trailing newline): no duplicate line.
    check_order(
        "hand-edited",
        "# my order\r\nfirst\r\n\r\nlisted",
        &[("second", false), ("listed", true)],
        "# my order\r\nfirst\r\n\r\nlisted\nsecond\n",
        2,
    );
    // A UTF-8 BOM before the first line does not hide the mod listed there.
    check_order("bom", "\u{feff}first\r\nlisted\r\n", &[("first", true)], "\u{feff}first\r\nlisted\r\n", 1);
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
fn add_twice_requires_rebuild_not_duplicate_order_line() {
    let scratch = Scratch::new("twice");
    let source = texture_mod(&scratch, "twice", "WHITETEX");
    scratch.add(&source).expect("first add");
    let message = error(scratch.add(&source));
    assert!(message.contains("is already installed") && message.contains("openosaka mod build twice"), "{message}");
    assert_eq!(scratch.order(), "twice\n");
    // The installed copy is edited in mods/ and rebuilt; the order line stays single.
    write_files(&scratch.mods().join("twice"), &[("sounds/HELI2.opus", &base_bytes("sounds/HELI2.opus"))]);
    assert!(scratch.store().mods().is_empty(), "the edited source is stale until it is rebuilt");
    let outcome = modpack::build(&base_content(), &scratch.mods(), Some("twice")).expect("rebuild");
    assert_eq!(outcome.reports[0].resources, ["sounds/HELI2", "textures/WHITETEX"]);
    assert_eq!(scratch.order(), "twice\n");
    assert_eq!(scratch.store().mods().len(), 1);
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
    assert_eq!(store.origin("models/OSAKA.materials"), Some("tint"));
    assert_eq!(store.origin("models/OSAKA"), Some("base"));
    let model = store.load_model("OSAKA").expect("patched OSAKA");
    assert!(model.materials.iter().filter(|m| m.name == material).all(|m| (m.rgba[3] - 0.5).abs() < 1e-6));

    // A mesh patch that names OSAKA's own meshes replaces them with themselves.
    let source = scratch.src("meshes");
    write_mod(&source, "meshes", &[("models/OSAKA.meshes.glb", &base_bytes("models/OSAKA.glb"))]);
    scratch.add(&source).expect("meshes patch");
    let store = scratch.store();
    assert_eq!(store.origin("models/OSAKA.meshes"), Some("meshes"));
    store.load_model("OSAKA").expect("OSAKA with both patches");
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn build_failure_leaves_previous_built_dir_untouched() {
    let scratch = Scratch::new("atomic");
    let source = texture_mod(&scratch, "atomic", "WHITETEX");
    scratch.add(&source).expect("add");
    let built = scratch.mods().join(".built/atomic");
    let before = tree_of(&built);
    assert!(before.contains_key("content.toml"), "{:?}", before.keys().collect::<Vec<_>>());
    // The source gains a corrupt file: the rebuild fails and the layer on disk is the one built before.
    write_files(&scratch.mods().join("atomic"), &[("sounds/bad.opus", b"not opus")]);
    let message = error(modpack::build(&base_content(), &scratch.mods(), Some("atomic")));
    assert!(message.contains("sounds/bad.opus"), "{message}");
    assert_eq!(tree_of(&built), before);
    let tmp: Vec<_> = tree_of(&scratch.mods().join(".built")).into_keys().filter(|p| p.contains(".tmp-")).collect();
    assert!(tmp.is_empty(), "{tmp:?}");
    // The game keeps ignoring the now stale mod; fixing the source and rebuilding replaces the layer.
    assert!(scratch.store().mods().is_empty());
    std::fs::remove_file(scratch.mods().join("atomic/sounds/bad.opus")).expect("remove");
    modpack::build(&base_content(), &scratch.mods(), Some("atomic")).expect("fixed rebuild");
    assert_eq!(tree_of(&built), before);
    assert_eq!(scratch.store().mods().len(), 1);
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn build_all_builds_in_order_and_reports_every_refused_mod() {
    let scratch = Scratch::new("all");
    std::fs::create_dir_all(scratch.mods()).expect("mods");
    for id in ["a-mod", "b-mod", "c-mod"] {
        let files: Vec<(&str, Vec<u8>)> = match id {
            "b-mod" => vec![("sounds/bad.opus", b"junk".to_vec())],
            _ => vec![("textures/WHITETEX.ktx2", base_bytes("textures/WHITETEX.ktx2"))],
        };
        let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (*n, b.as_slice())).collect();
        write_mod(&scratch.mods().join(id), id, &refs);
    }
    std::fs::write(scratch.mods().join("order.txt"), "c-mod\na-mod\nb-mod\n").expect("order");
    let outcome = modpack::build(&base_content(), &scratch.mods(), None).expect("build all");
    let message = outcome.failures.join("\n");
    assert!(
        message.contains("b-mod") && message.contains("sounds/bad.opus") && !message.contains("a-mod"),
        "{message}"
    );
    assert_eq!(outcome.failures.len(), 1, "{:?}", outcome.failures);
    // The mods that passed are in the outcome even though another one failed.
    let passed: Vec<&str> = outcome.reports.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(passed, ["c-mod", "a-mod"]);
    let store = scratch.store();
    let ids: Vec<&str> = store.mods().iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["c-mod", "a-mod"], "the good mods were built in load order");
    assert!(store.warnings().iter().any(|w| w.contains("b-mod")), "{:?}", store.warnings());
    // Fix it and build everything.
    std::fs::remove_file(scratch.mods().join("b-mod/sounds/bad.opus")).expect("remove");
    write_files(&scratch.mods().join("b-mod"), &[("textures/WHITETEX.ktx2", &base_bytes("textures/WHITETEX.ktx2"))]);
    let outcome = modpack::build(&base_content(), &scratch.mods(), None).expect("build all");
    assert!(outcome.failures.is_empty(), "{:?}", outcome.failures);
    let built: Vec<&str> = outcome.reports.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(built, ["c-mod", "a-mod", "b-mod"]);
    assert_eq!(scratch.store().mods().len(), 3);
    let nothing = modpack::build(&base_content(), &scratch.root.join("nothing"), None).expect("no mods dir");
    assert!(nothing.reports.is_empty() && nothing.failures.is_empty());
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn list_reports_conflict_between_two_mods() {
    let scratch = Scratch::new("conflict");
    // The same texture twice, the second spelling it in another case: one resource, base spelling, last mod wins.
    scratch.add(&texture_mod(&scratch, "first", "WHITETEX")).expect("first");
    scratch.add(&texture_mod(&scratch, "second", "whitetex")).expect("second");
    scratch.add(&texture_mod(&scratch, "third", "my_own_texture")).expect("third");
    let store = scratch.store();
    assert_eq!(store.origin("textures/WHITETEX"), Some("second"));
    let report = modpack::list(&base_content(), &scratch.mods()).expect("list");
    let ids: Vec<&str> = report.mods.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["first", "second", "third"]);
    assert!(report.mods.iter().all(|m| m.state == ModState::Ok));
    assert_eq!(report.mods[1].position, Some(2));
    assert_eq!(report.mods[0].name.as_deref(), Some("Mod first"));
    assert_eq!(report.mods[0].version.as_deref(), Some("1.0.0"));
    assert_eq!(report.conflicts.len(), 1, "{:?}", report.conflicts);
    assert_eq!(report.conflicts[0].resource.to_ascii_lowercase(), "textures/whitetex");
    assert_eq!(report.conflicts[0].mods, ["first", "second"]);
    assert!(report.mods[0].resources[0].replaces_base, "WHITETEX exists in the base");
    assert!(!report.mods[2].resources[0].replaces_base, "a new texture adds, it does not replace");
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn list_flags_stale_mod() {
    let scratch = Scratch::new("stale");
    scratch.add(&texture_mod(&scratch, "fresh", "WHITETEX")).expect("fresh");
    scratch.add(&texture_mod(&scratch, "edited", "my_texture")).expect("edited");
    scratch.add(&texture_mod(&scratch, "gone", "other_texture")).expect("gone");
    write_files(&scratch.mods().join("edited"), &[("textures/second.ktx2", &base_bytes("textures/WHITETEX.ktx2"))]);
    std::fs::remove_dir_all(scratch.mods().join("gone")).expect("delete source");
    // Installed by hand, listed nowhere.
    write_mod(&scratch.mods().join("unlisted"), "unlisted", &[]);
    // Listed, never built.
    write_mod(
        &scratch.mods().join("unbuilt"),
        "unbuilt",
        &[("textures/x.ktx2", &base_bytes("textures/WHITETEX.ktx2"))],
    );
    std::fs::write(scratch.mods().join("order.txt"), "fresh\nedited\ngone\nunbuilt\n").expect("order");

    let report = modpack::list(&base_content(), &scratch.mods()).expect("list");
    let state =
        |id: &str| report.mods.iter().find(|m| m.id == id).unwrap_or_else(|| panic!("{id} not listed")).state.clone();
    assert_eq!(state("fresh"), ModState::Ok);
    assert_eq!(state("edited"), ModState::Stale);
    assert_eq!(state("unbuilt"), ModState::Stale);
    assert!(matches!(state("gone"), ModState::Ignored(reason) if reason.contains("gone")), "source deleted");
    assert!(matches!(state("unlisted"), ModState::Ignored(reason) if reason.contains("order.txt")));
    let order: Vec<&str> = report.mods.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(order, ["fresh", "edited", "gone", "unbuilt", "unlisted"]);
    assert_eq!(report.mods[1].resources.len(), 1, "a stale mod still lists what its layer holds");
    assert!(report.warnings.iter().any(|w| w.contains("mod build edited")), "{:?}", report.warnings);
    assert!(report.conflicts.is_empty());
}
