use std::path::{Path, PathBuf};
use std::sync::LazyLock;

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
