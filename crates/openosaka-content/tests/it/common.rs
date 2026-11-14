use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// The imported content directory (tier 2): `OPENOSAKA_CONTENT`, read once.
pub(crate) fn base_content() -> &'static Path {
    static CONTENT: LazyLock<PathBuf> = LazyLock::new(openosaka_testkit::content);
    &CONTENT
}
