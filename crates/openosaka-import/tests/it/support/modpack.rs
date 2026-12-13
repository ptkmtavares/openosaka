//! Helpers of the `modpack` tests shared by the tier-1 and tier-2 cases.
use crate::support::base_content;
use openosaka_content::ContentStore;
use openosaka_import::modpack::{self};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// A testkit scratch tree plus the mod-pack helpers the mod tests share (`root` is the tree's directory).
pub(crate) struct Scratch {
    pub(crate) root: PathBuf,
    synthetic: bool,
    _scratch: openosaka_testkit::Scratch,
}

impl Scratch {
    pub(crate) fn new(name: &str) -> Self {
        let scratch = openosaka_testkit::Scratch::new(name);
        Self { root: scratch.to_path_buf(), synthetic: false, _scratch: scratch }
    }

    /// A mod tree with a self-contained base containing one texture and one sound.
    pub(crate) fn synthetic(name: &str) -> Self {
        let mut scratch = Self::new(name);
        scratch.synthetic = true;
        let mut writer = openosaka_import::ContentWriter::new(&scratch.root.join("content/base")).expect("writer");
        writer.put("textures/WHITETEX", "ktx2", &synthetic_texture()).expect("texture");
        writer.put("sounds/HELI2", "opus", &synthetic_sound()).expect("sound");
        writer.finish(Vec::new(), Vec::new()).expect("base");
        scratch
    }

    pub(crate) fn content(&self) -> PathBuf {
        if self.synthetic { self.root.join("content") } else { base_content() }
    }

    pub(crate) fn mods(&self) -> PathBuf {
        self.root.join("mods")
    }

    pub(crate) fn src(&self, name: &str) -> PathBuf {
        self.root.join("src").join(name)
    }

    pub(crate) fn store(&self) -> ContentStore {
        ContentStore::open_with_mods(&self.content(), &self.mods()).expect("open store")
    }

    pub(crate) fn add(&self, source: &Path) -> openosaka_import::Result<modpack::AddReport> {
        modpack::add(&self.content(), &self.mods(), source)
    }

    /// The folder mod `id` holding `files` (`(path, bytes)`; a `mod.toml` among them replaces the generated one),
    /// added to the tree: the importer's verdict.
    pub(crate) fn build_mod(&self, id: &str, files: &[(&str, &[u8])]) -> openosaka_import::Result<modpack::AddReport> {
        let source = self.src(id);
        write_mod(&source, id, files);
        self.add(&source)
    }

    /// [`Scratch::build_mod`] for a mod the importer must refuse: its message, once nothing of the mod is left
    /// installed or built.
    pub(crate) fn refused(&self, id: &str, files: &[(&str, &[u8])]) -> String {
        let message = error(self.build_mod(id, files));
        assert!(
            !self.mods().join(id).exists() && !self.mods().join(".built").join(id).exists(),
            "{id}: a refused mod stays out of mods/"
        );
        message
    }

    pub(crate) fn order(&self) -> String {
        std::fs::read_to_string(self.mods().join("order.txt")).unwrap_or_default()
    }
}

pub(crate) fn base_bytes(rel: &str) -> Vec<u8> {
    std::fs::read(base_content().join("base").join(rel)).unwrap_or_else(|e| panic!("base {rel}: {e}"))
}

pub(crate) fn synthetic_texture() -> Vec<u8> {
    openosaka_import::encode_lossless_rgba(4, 4, &[255; 4 * 4 * 4]).expect("synthetic texture")
}

pub(crate) fn synthetic_sound() -> Vec<u8> {
    let member =
        openosaka_content::Member { name: "HELI2".into(), channels: 1, sample_rate: 48_000, samples: vec![0; 480] };
    openosaka_import::encode_opus(&member).expect("synthetic sound")
}

pub(crate) fn mod_toml(id: &str) -> String {
    format!("api = 4\nid = \"{id}\"\nname = \"Mod {id}\"\nversion = \"1.0.0\"\n")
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

pub(crate) fn error(result: openosaka_import::Result<impl std::fmt::Debug>) -> String {
    result.expect_err("expected a rejection").to_string()
}
