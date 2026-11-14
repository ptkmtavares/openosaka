use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use openosaka_content::{ContentStore, ModelAsset};

/// The parsed reverse-evidence receipt `$OPENOSAKA_REVERSE/verification/<name>.json`.
pub(crate) fn reverse_json(name: &str) -> serde_json::Value {
    let path = openosaka_testkit::reverse().join("verification").join(format!("{name}.json"));
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The imported content directory (tier 2), read once.
pub(crate) fn base_content() -> &'static Path {
    static CONTENT: LazyLock<PathBuf> = LazyLock::new(openosaka_testkit::content);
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
    let path = openosaka_testkit::original().join("tsu_han.dat");
    std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}
