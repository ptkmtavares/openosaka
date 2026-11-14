use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use openosaka_content::{ContentStore, ModelAsset};

/// Root of a local fixture tree (tier 2): the directory named by `var`.
pub(crate) fn fixture_root(var: &str) -> PathBuf {
    let dir = std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("{var} is not set: point it at the local fixture directory"));
    assert!(dir.is_dir(), "{var}={} is not a directory", dir.display());
    dir
}

#[expect(dead_code, reason = "fixture helper for other tier-2 tests")]
/// The runtime fixture tree: `OPENOSAKA_RUNTIME`.
pub(crate) fn runtime() -> PathBuf {
    fixture_root("OPENOSAKA_RUNTIME")
}

/// The parsed reverse-evidence receipt `$OPENOSAKA_REVERSE/verification/<name>.json`.
pub(crate) fn reverse_json(name: &str) -> serde_json::Value {
    let path = fixture_root("OPENOSAKA_REVERSE").join("verification").join(format!("{name}.json"));
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The imported content directory (tier 2): `OPENOSAKA_CONTENT`.
pub(crate) fn base_content() -> &'static Path {
    static CONTENT: LazyLock<PathBuf> = LazyLock::new(|| {
        let dir = std::env::var_os("OPENOSAKA_CONTENT")
            .map(PathBuf::from)
            .unwrap_or_else(|| panic!("OPENOSAKA_CONTENT is not set: point it at the imported content directory"));
        assert!(
            dir.join("base/content.toml").is_file(),
            "OPENOSAKA_CONTENT={} holds no imported base content",
            dir.display()
        );
        dir
    });
    &CONTENT
}

pub(crate) fn store() -> &'static ContentStore {
    static STORE: LazyLock<ContentStore> =
        LazyLock::new(|| ContentStore::open(base_content()).expect("open base content"));
    &STORE
}

pub(crate) fn model(name: &str) -> ModelAsset {
    store().load_model(name).unwrap_or_else(|error| panic!("model {name}: {error}"))
}

/// The OSAKA model, loaded once.
pub(crate) fn osaka() -> &'static ModelAsset {
    static OSAKA: LazyLock<ModelAsset> = LazyLock::new(|| model("OSAKA"));
    &OSAKA
}

/// The original game's `tsu_han.dat` (camera, balance 7940, item states): progression input, not game content.
pub(crate) fn legacy_save() -> Vec<u8> {
    let path = fixture_root("OPENOSAKA_ORIGINAL").join("tsu_han.dat");
    std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}
