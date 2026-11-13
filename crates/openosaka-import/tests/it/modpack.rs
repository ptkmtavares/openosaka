//! `mod add` / `mod build` / `mod list` against the imported base content fixture (read-only). Every test works in
//! its own scratch tree under the temp dir.
use crate::common::base_content;
use openosaka_content::{BuildRecord, ContentStore};
use openosaka_import::modpack::{self, ModManifest, ModState};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

pub(crate) struct Scratch {
    pub(crate) root: PathBuf,
}

impl Scratch {
    pub(crate) fn new(name: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "test-openosaka-modpack-{}-{name}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("create scratch");
        Self { root }
    }

    pub(crate) fn mods(&self) -> PathBuf {
        self.root.join("mods")
    }

    pub(crate) fn src(&self, name: &str) -> PathBuf {
        self.root.join("src").join(name)
    }

    pub(crate) fn store(&self) -> ContentStore {
        ContentStore::open_with_mods(base_content(), &self.mods()).expect("open store")
    }

    pub(crate) fn add(&self, source: &Path) -> openosaka_import::Result<modpack::AddReport> {
        modpack::add(base_content(), &self.mods(), source)
    }

    pub(crate) fn order(&self) -> String {
        std::fs::read_to_string(self.mods().join("order.txt")).unwrap_or_default()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

pub(crate) fn base_bytes(rel: &str) -> Vec<u8> {
    std::fs::read(base_content().join("base").join(rel)).unwrap_or_else(|e| panic!("base {rel}: {e}"))
}

pub(crate) fn mod_toml(id: &str) -> String {
    format!("api = 1\nid = \"{id}\"\nname = \"Mod {id}\"\nversion = \"1.0.0\"\n")
}

/// A mod source folder with its `mod.toml` and `files` (`(path, bytes)`).
pub(crate) fn write_mod(dir: &Path, id: &str, files: &[(&str, &[u8])]) {
    write_files(dir, &[("mod.toml", mod_toml(id).as_bytes())]);
    write_files(dir, files);
}

pub(crate) fn write_files(dir: &Path, files: &[(&str, &[u8])]) {
    for (rel, bytes) in files {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("create dirs");
        std::fs::write(path, bytes).expect("write file");
    }
}

pub(crate) fn write_zip(path: &Path, entries: &[(&str, &[u8])], method: CompressionMethod) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("create dirs");
    let mut zip = ZipWriter::new(File::create(path).expect("create zip"));
    let options = SimpleFileOptions::default().compression_method(method);
    for (name, bytes) in entries {
        zip.start_file(*name, options).unwrap_or_else(|e| panic!("zip entry {name:?}: {e}"));
        zip.write_all(bytes).expect("zip data");
    }
    zip.finish().expect("finish zip");
}

pub(crate) fn stored(path: &Path, entries: &[(&str, &[u8])]) {
    write_zip(path, entries, CompressionMethod::Stored);
}

fn assert_nothing_installed(scratch: &Scratch) {
    assert!(
        !scratch.mods().exists(),
        "a refused mod must not even create mods/ ({:?})",
        tree_of(&scratch.mods()).keys().collect::<Vec<_>>()
    );
}

/// `relative path -> bytes` of every file under `dir` (empty when it does not exist).
pub(crate) fn tree_of(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(current) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else { continue };
        for entry in entries {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let rel = path.strip_prefix(dir).expect("under dir").to_string_lossy().into_owned();
                found.insert(rel, std::fs::read(&path).expect("read"));
            }
        }
    }
    found
}

fn texture_mod(scratch: &Scratch, id: &str, texture: &str) -> PathBuf {
    let dir = scratch.src(id);
    write_mod(&dir, id, &[(&format!("textures/{texture}.ktx2"), &base_bytes("textures/WHITETEX.ktx2"))]);
    dir
}

pub(crate) fn error(result: openosaka_import::Result<impl std::fmt::Debug>) -> String {
    result.expect_err("expected a rejection").to_string()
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
    let again = modpack::build(base_content(), &scratch.mods(), Some("blue-dress")).expect("rebuild");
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

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn id_must_match_manifest_and_regex() {
    for bad in ["Bad", "-x", "_x", "", "a b", "a/b", "../x", &"a".repeat(65), "a\u{e7}ucar"] {
        let text = mod_toml(bad);
        let message = ModManifest::parse(&text).expect_err("bad id").to_string();
        assert!(message.contains("ID") && message.contains("invalid"), "{bad:?}: {message}");
    }
    for good in ["a", "0", "blue-dress", "x_1", &"a".repeat(64)] {
        assert_eq!(ModManifest::parse(&mod_toml(good)).expect("good id").id, good);
    }
    // A folder in mods/ whose mod.toml names another id.
    let scratch = Scratch::new("idmismatch");
    write_mod(&scratch.mods().join("foo"), "bar", &[("textures/WHITETEX.ktx2", &base_bytes("textures/WHITETEX.ktx2"))]);
    let message = error(modpack::build(base_content(), &scratch.mods(), Some("foo")));
    assert!(message.contains("does not match") && message.contains("foo") && message.contains("bar"), "{message}");
    assert!(!scratch.mods().join(".built/foo").exists());
    let message = error(modpack::build(base_content(), &scratch.mods(), Some("Foo")));
    assert!(message.contains("invalid"), "{message}");
    let message = error(modpack::build(base_content(), &scratch.mods(), Some("ghost")));
    assert!(message.contains("not found"), "{message}");
    // `add` refuses a bad id before writing anything.
    let source = scratch.src("bad");
    write_files(&source, &[("mod.toml", mod_toml("Bad Id").as_bytes())]);
    assert!(error(scratch.add(&source)).contains("invalid"));
    assert!(!scratch.mods().join(".built").exists());
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn behavior_section_and_api_2_rejected() {
    let message =
        ModManifest::parse("api = 2\nid = \"x\"\nname = \"X\"\nversion = \"1\"\n").expect_err("api 2").to_string();
    assert!(message.contains("api = 2") && message.contains("api = 1"), "{message}");
    let message = ModManifest::parse("id = \"x\"\nname = \"X\"\nversion = \"1\"\n").expect_err("no api").to_string();
    assert!(message.contains("api"), "{message}");
    let message = ModManifest::parse("api = \"1\"\nid = \"x\"\nname = \"X\"\nversion = \"1\"\n")
        .expect_err("string api")
        .to_string();
    assert!(message.contains("api"), "{message}");
    let with_behavior = format!("{}\n[behavior]\nscript = \"x.lua\"\n", mod_toml("x"));
    let message = ModManifest::parse(&with_behavior).expect_err("behavior").to_string();
    assert!(message.contains("[behavior]"), "{message}");
    assert!(
        ModManifest::parse("api = 1\nid = \"x\"\nname = \"X\"\nversion = \"1\"\nextra = 1\n").is_err(),
        "unknown key"
    );
    assert!(ModManifest::parse("api = 1\nid = \"x\"\nname = \"\"\nversion = \"1\"\n").is_err(), "empty name");
    assert!(ModManifest::parse("not toml [").is_err());

    let scratch = Scratch::new("behavior");
    let source = scratch.src("beh");
    write_files(
        &source,
        &[("mod.toml", with_behavior.as_bytes()), ("textures/WHITETEX.ktx2", &base_bytes("textures/WHITETEX.ktx2"))],
    );
    assert!(error(scratch.add(&source)).contains("[behavior]"));
    assert_nothing_installed(&scratch);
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
    let outcome = modpack::build(base_content(), &scratch.mods(), Some("twice")).expect("rebuild");
    assert_eq!(outcome.reports[0].resources, ["sounds/HELI2", "textures/WHITETEX"]);
    assert_eq!(scratch.order(), "twice\n");
    assert_eq!(scratch.store().mods().len(), 1);
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn add_keeps_an_existing_order_line_and_hand_edited_file() {
    let scratch = Scratch::new("order");
    std::fs::create_dir_all(scratch.mods()).expect("mods");
    std::fs::write(scratch.mods().join("order.txt"), "# my order\r\nfirst\r\n\r\nlisted").expect("order");
    let source = texture_mod(&scratch, "second", "WHITETEX");
    scratch.add(&source).expect("add");
    assert_eq!(scratch.order(), "# my order\r\nfirst\r\n\r\nlisted\nsecond\n");
    // `listed` is already in order.txt (without a trailing newline): no duplicate line.
    let source = texture_mod(&scratch, "listed", "WHITETEX");
    let report = scratch.add(&source).expect("add listed");
    assert!(!report.order_added);
    assert_eq!(scratch.order(), "# my order\r\nfirst\r\n\r\nlisted\nsecond\n");
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn order_txt_with_a_utf8_bom_keeps_its_first_mod() {
    let scratch = Scratch::new("order-bom");
    std::fs::create_dir_all(scratch.mods()).expect("mods");
    std::fs::write(scratch.mods().join("order.txt"), "\u{feff}first\r\nlisted\r\n").expect("order");
    let source = texture_mod(&scratch, "first", "WHITETEX");
    let report = scratch.add(&source).expect("add first");
    assert!(!report.order_added, "`first` is already listed behind the BOM");
    let listing = modpack::list(base_content(), &scratch.mods()).expect("list");
    assert_eq!(listing.mods[0].id, "first");
    assert_eq!(listing.mods[0].position, Some(1));
    assert_eq!(listing.mods[0].state, ModState::Ok);
    assert_eq!(scratch.store().mods().len(), 1);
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

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn build_rejects_model_missing_required_node_with_message() {
    let scratch = Scratch::new("hair");
    let source = scratch.src("bald");
    let osaka = rename_node(&base_bytes("models/OSAKA.glb"), "hairBackRBe", "hairBackRBX");
    write_mod(&source, "bald", &[("models/OSAKA.glb", &osaka)]);
    let message = error(scratch.add(&source));
    assert!(
        message.contains("bald") && message.contains("models/OSAKA") && message.contains("hairBackRBe"),
        "{message}"
    );
    assert_nothing_installed_built(&scratch);
    // The untouched OSAKA is accepted as a whole-model replacement.
    let source = scratch.src("same");
    write_mod(&source, "same", &[("models/OSAKA.glb", &base_bytes("models/OSAKA.glb"))]);
    scratch.add(&source).expect("OSAKA as is");
    scratch.store().load_model("OSAKA").expect("merged OSAKA");
}

fn assert_nothing_installed_built(scratch: &Scratch) {
    let tree = tree_of(&scratch.mods());
    assert!(tree.is_empty(), "a refused mod left {:?}", tree.keys().collect::<Vec<_>>());
    if let Ok(entries) = std::fs::read_dir(scratch.mods()) {
        for entry in entries.flatten() {
            assert!(entry.path().is_dir() && entry.file_name() == ".built", "{:?}", entry.path());
        }
    }
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn garment_bones_must_exist_in_the_merged_osaka_or_the_garment() {
    let scratch = Scratch::new("garment");
    // A base garment is accepted as is...
    let cloth = base_bytes("models/CLOTH.glb");
    let source = scratch.src("cloth-ok");
    write_mod(&source, "cloth-ok", &[("models/CLOTH.glb", &cloth)]);
    scratch.add(&source).expect("base garment");
    // ...and with a joint renamed to a bone OSAKA does not have it is refused, naming model, material and bone.
    let broken = rename_node(&cloth, "spine1", "spineMissing");
    let source = scratch.src("cloth-bad");
    write_mod(&source, "cloth-bad", &[("models/CLOTH.glb", &broken)]);
    let message = error(scratch.add(&source));
    assert!(
        message.contains("models/CLOTH") && message.contains("spineMissing") && message.contains("osaka_clothStandard"),
        "{message}"
    );
    assert!(!scratch.mods().join("cloth-bad").exists());
    assert!(!scratch.mods().join(".built/cloth-bad").exists());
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
    let store = ContentStore::open_with_mods(base_content(), &scratch.mods()).expect("base");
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
fn patches_are_checked_against_the_model_they_patch() {
    let scratch = Scratch::new("badpatch");
    let cases: [(&str, &str, &[u8], &str); 5] = [
        ("ghost-name", "models/OSAKA.materials.toml", b"[[material]]\nname = \"nope\"\nalpha = 0.5\n", "nope"),
        ("bad-key", "models/OSAKA.materials.toml", b"[[material]]\nname = \"x\"\ntransparency = 0.5\n", "transparency"),
        ("no-model", "models/NOSUCHMODEL.materials.toml", b"[[material]]\nname = \"x\"\nalpha = 0.5\n", "NOSUCHMODEL"),
        (
            "no-texture",
            "models/OSAKA.materials.toml",
            b"[[material]]\nname = \"MATERIAL\"\ntexture = \"textures/not_there\"\n",
            "not_there",
        ),
        ("not-a-patch", "models/OSAKA.toml", b"x = 1\n", "materials.toml"),
    ];
    let store = ContentStore::open_with_mods(base_content(), &scratch.mods()).expect("base");
    let material = store.load_model("OSAKA").expect("OSAKA").materials[0].name.clone();
    for (id, file, bytes, expect) in cases {
        let bytes = String::from_utf8_lossy(bytes).replace("MATERIAL", &material);
        let source = scratch.src(id);
        write_mod(&source, id, &[(file, bytes.as_bytes())]);
        let message = error(scratch.add(&source));
        assert!(message.contains(expect) && message.contains(id), "{id}: {message}");
        assert!(!scratch.mods().join(id).exists());
    }
    // A texture the mod itself ships is found.
    let source = scratch.src("own-texture");
    let patch = format!("[[material]]\nname = \"{material}\"\ntexture = \"textures/my_skin\"\n");
    write_mod(
        &source,
        "own-texture",
        &[
            ("models/OSAKA.materials.toml", patch.as_bytes()),
            ("textures/my_skin.ktx2", &base_bytes("textures/WHITETEX.ktx2")),
        ],
    );
    scratch.add(&source).expect("texture shipped by the mod");
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn unknown_and_corrupt_files_are_refused_naming_the_file() {
    let scratch = Scratch::new("files");
    let white = base_bytes("textures/WHITETEX.ktx2");
    let cases: [(&str, &str, &[u8]); 5] = [
        ("deep", "extras/notes.txt", b"hello"),
        ("png", "textures/skin.png", b"\x89PNG"),
        ("badktx", "textures/bad.ktx2", b"not a ktx2 file"),
        ("badopus", "sounds/bad.opus", b"OggS truncated"),
        ("badglb", "anims/bad.glb", b"glTF"),
    ];
    for (id, file, bytes) in cases {
        let source = scratch.src(id);
        write_mod(&source, id, &[(file, bytes), ("textures/WHITETEX.ktx2", &white)]);
        let message = error(scratch.add(&source));
        assert!(message.contains(file), "{id}: {message}");
        assert!(!scratch.mods().join(id).exists() && !scratch.mods().join(".built").join(id).exists(), "{id}");
    }
    // Two input files for one resource.
    let source = scratch.src("clash");
    write_mod(&source, "clash", &[("textures/A.ktx2", &white), ("textures/a.ktx2", &white)]);
    let message = error(scratch.add(&source));
    assert!(message.contains("textures/A.ktx2") && message.contains("textures/a.ktx2"), "{message}");
    // The mod folder must have a mod.toml.
    let source = scratch.src("nomanifest");
    write_files(&source, &[("textures/WHITETEX.ktx2", &white)]);
    assert!(error(scratch.add(&source)).contains("mod.toml"));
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
    let message = error(modpack::build(base_content(), &scratch.mods(), Some("atomic")));
    assert!(message.contains("sounds/bad.opus"), "{message}");
    assert_eq!(tree_of(&built), before);
    let tmp: Vec<_> = tree_of(&scratch.mods().join(".built")).into_keys().filter(|p| p.contains(".tmp-")).collect();
    assert!(tmp.is_empty(), "{tmp:?}");
    // The game keeps ignoring the now stale mod; fixing the source and rebuilding replaces the layer.
    assert!(scratch.store().mods().is_empty());
    std::fs::remove_file(scratch.mods().join("atomic/sounds/bad.opus")).expect("remove");
    modpack::build(base_content(), &scratch.mods(), Some("atomic")).expect("fixed rebuild");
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
    let outcome = modpack::build(base_content(), &scratch.mods(), None).expect("build all");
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
    let outcome = modpack::build(base_content(), &scratch.mods(), None).expect("build all");
    assert!(outcome.failures.is_empty(), "{:?}", outcome.failures);
    let built: Vec<&str> = outcome.reports.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(built, ["c-mod", "a-mod", "b-mod"]);
    assert_eq!(scratch.store().mods().len(), 3);
    let nothing = modpack::build(base_content(), &scratch.root.join("nothing"), None).expect("no mods dir");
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
    let report = modpack::list(base_content(), &scratch.mods()).expect("list");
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

fn patch_mod(scratch: &Scratch, id: &str, alpha: &str) -> PathBuf {
    let dir = scratch.src(id);
    let toml = format!("[[material]]\nname = \"maruKage_m0\"\nalpha = {alpha}\n");
    write_mod(&dir, id, &[("models/OSAKA.materials.toml", toml.as_bytes())]);
    dir
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn list_does_not_report_two_model_patches_as_a_conflict() {
    let scratch = Scratch::new("patch-no-conflict");
    scratch.add(&patch_mod(&scratch, "a", "0.25")).expect("a");
    scratch.add(&patch_mod(&scratch, "b", "0.75")).expect("b");
    let report = modpack::list(base_content(), &scratch.mods()).expect("list");
    // The runtime applies both patches in order (the last alpha wins): nothing is lost, so nothing is a conflict.
    assert!(report.conflicts.is_empty(), "{:?}", report.conflicts);
    assert!(report.mods.iter().all(|m| m.state == ModState::Ok && m.resources[0].replaces_base));
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn list_reports_a_patch_dropped_by_a_later_whole_model_replacement() {
    let scratch = Scratch::new("patch-dropped");
    scratch.add(&patch_mod(&scratch, "retint", "0.25")).expect("retint");
    let whole = scratch.src("whole");
    write_mod(&whole, "whole", &[("models/OSAKA.glb", &base_bytes("models/OSAKA.glb"))]);
    scratch.add(&whole).expect("whole");
    let report = modpack::list(base_content(), &scratch.mods()).expect("list");
    assert_eq!(report.conflicts.len(), 1, "{:?}", report.conflicts);
    assert_eq!(report.conflicts[0].resource, "models/OSAKA.materials");
    assert_eq!(report.conflicts[0].mods, ["retint", "whole"], "the replacing mod wins");

    // In the other order the patch applies on top of the replacement: no conflict.
    let scratch = Scratch::new("patch-above");
    let whole = scratch.src("whole");
    write_mod(&whole, "whole", &[("models/OSAKA.glb", &base_bytes("models/OSAKA.glb"))]);
    scratch.add(&whole).expect("whole");
    scratch.add(&patch_mod(&scratch, "retint", "0.25")).expect("retint");
    let report = modpack::list(base_content(), &scratch.mods()).expect("list");
    assert!(report.conflicts.is_empty(), "{:?}", report.conflicts);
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

    let report = modpack::list(base_content(), &scratch.mods()).expect("list");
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

#[test]
fn the_content_writer_accepts_patch_logical_names() {
    // `models/<M>.meshes` and `models/<M>.materials` have a dot in the logical name; the layer format and the
    // store carry them without any special case.
    let dir = std::env::temp_dir().join(format!("test-openosaka-modpack-writer-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut writer = openosaka_import::ContentWriter::new(&dir.join("base")).expect("writer");
    writer.put("models/OSAKA.meshes", "glb", b"glb bytes").expect("dotted logical name");
    writer.put("models/OSAKA.materials", "toml", b"toml bytes").expect("dotted logical name");
    writer.finish(Vec::new(), Vec::new()).expect("finish");
    let store = ContentStore::open_with_mods(&dir, &dir.join("none")).expect("open");
    assert_eq!(store.read_bytes("models/OSAKA.meshes", "glb").expect("read"), b"glb bytes");
    assert_eq!(store.read_bytes("models/osaka.materials", "toml").expect("read"), b"toml bytes");
    assert_eq!(store.list_prefix("models/OSAKA."), ["models/OSAKA.materials", "models/OSAKA.meshes"]);
    let _ = std::fs::remove_dir_all(&dir);
}
