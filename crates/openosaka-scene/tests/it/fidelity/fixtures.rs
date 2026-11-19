use std::path::PathBuf;

/// The source-fixture corpus under `OPENOSAKA_RUNTIME`.
pub(super) fn source_fixtures() -> PathBuf {
    openosaka_testkit::runtime().join("source-fixtures")
}
