use std::path::PathBuf;
use std::sync::LazyLock;

use openosaka_content::ContentStore;

/// Root of a local fixture tree (tier 2): the directory named by `var`.
pub(crate) fn fixture_root(var: &str) -> PathBuf {
    let dir = std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("{var} is not set: point it at the local fixture directory"));
    assert!(dir.is_dir(), "{var}={} is not a directory", dir.display());
    dir
}

/// The source-fixture corpus under `OPENOSAKA_RUNTIME`.
pub(crate) fn source_fixtures() -> PathBuf {
    fixture_root("OPENOSAKA_RUNTIME").join("source-fixtures")
}

/// The imported content (tier 2): the directory named by `OPENOSAKA_CONTENT`.
pub(crate) fn store() -> &'static ContentStore {
    static STORE: LazyLock<ContentStore> = LazyLock::new(|| {
        let dir = std::env::var_os("OPENOSAKA_CONTENT")
            .map(PathBuf::from)
            .unwrap_or_else(|| panic!("OPENOSAKA_CONTENT is not set: point it at the imported content directory"));
        ContentStore::open(&dir)
            .unwrap_or_else(|error| panic!("OPENOSAKA_CONTENT={} is not imported content: {error}", dir.display()))
    });
    &STORE
}
