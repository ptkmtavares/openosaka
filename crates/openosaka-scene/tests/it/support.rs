use std::sync::LazyLock;

use openosaka_content::ContentStore;
use openosaka_rules::Ruleset;
use openosaka_scene::Catalog;

/// The imported content (tier 2): the directory named by `OPENOSAKA_CONTENT`.
pub(crate) fn store() -> &'static ContentStore {
    static STORE: LazyLock<ContentStore> = LazyLock::new(|| {
        let dir = openosaka_testkit::content();
        ContentStore::open(&dir)
            .unwrap_or_else(|error| panic!("OPENOSAKA_CONTENT={} is not imported content: {error}", dir.display()))
    });
    &STORE
}

/// The catalogs of the built-in rules.
pub(crate) fn builtin_catalog() -> Catalog<'static> {
    Catalog::of(Ruleset::builtin())
}

pub(crate) fn item_assets() -> (&'static ContentStore, Vec<&'static str>) {
    (store(), builtin_catalog().item_models().iter().map(|&(_, model, _)| model).collect())
}
