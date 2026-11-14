use std::sync::LazyLock;

use openosaka_content::{ContentStore, ModelAsset};

/// The parsed reverse-evidence receipt `$OPENOSAKA_REVERSE/verification/<name>.json`.
pub(crate) fn reverse_json(name: &str) -> serde_json::Value {
    let path = openosaka_testkit::reverse().join("verification").join(format!("{name}.json"));
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The imported content (tier 2): the directory named by `OPENOSAKA_CONTENT`.
pub(crate) fn store() -> &'static ContentStore {
    static STORE: LazyLock<ContentStore> =
        LazyLock::new(|| ContentStore::open(&openosaka_testkit::content()).expect("open base content"));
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
