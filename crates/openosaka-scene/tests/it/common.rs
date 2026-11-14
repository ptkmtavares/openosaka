use std::path::PathBuf;
use std::sync::LazyLock;

use openosaka_content::ContentStore;

/// The source-fixture corpus under `OPENOSAKA_RUNTIME`.
pub(crate) fn source_fixtures() -> PathBuf {
    openosaka_testkit::runtime().join("source-fixtures")
}

/// The imported content (tier 2): the directory named by `OPENOSAKA_CONTENT`.
pub(crate) fn store() -> &'static ContentStore {
    static STORE: LazyLock<ContentStore> = LazyLock::new(|| {
        let dir = openosaka_testkit::content();
        ContentStore::open(&dir)
            .unwrap_or_else(|error| panic!("OPENOSAKA_CONTENT={} is not imported content: {error}", dir.display()))
    });
    &STORE
}
