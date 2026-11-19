use std::sync::LazyLock;

use openosaka_content::ContentStore;
use openosaka_scene::scene::ITEM_MODELS;

/// The imported content (tier 2): the directory named by `OPENOSAKA_CONTENT`.
pub(crate) fn store() -> &'static ContentStore {
    static STORE: LazyLock<ContentStore> = LazyLock::new(|| {
        let dir = openosaka_testkit::content();
        ContentStore::open(&dir)
            .unwrap_or_else(|error| panic!("OPENOSAKA_CONTENT={} is not imported content: {error}", dir.display()))
    });
    &STORE
}

pub(crate) fn item_assets() -> (&'static ContentStore, Vec<&'static str>) {
    (store(), ITEM_MODELS.iter().map(|&(_, model, _)| model).collect())
}
