//! Helpers the test modules share; each child holds the helpers of one test family.
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Base content imported from the original game, for the `content_*` and mod tests. It is cached in the temp dir,
/// keyed by the size and mtime of this test executable so an importer change re-imports; the import goes to a
/// private directory first and is renamed into place, so concurrent test processes never see a partial tree.
pub(crate) fn base_content() -> &'static Path {
    static CONTENT: OnceLock<PathBuf> = OnceLock::new();
    CONTENT.get_or_init(|| {
        let exe = std::fs::metadata(std::env::current_exe().expect("current exe")).expect("exe metadata");
        let stamp =
            exe.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        let dir = std::env::temp_dir().join(format!("openosaka-import-tests-content-{}-{stamp}", exe.len()));
        if !dir.join("base/content.toml").is_file() {
            let tmp = std::env::temp_dir().join(format!("openosaka-import-tests-content-{}-wip", std::process::id()));
            let _ = std::fs::remove_dir_all(&tmp);
            let game = openosaka_import::GameSource::open(&openosaka_testkit::original()).expect("open the original");
            openosaka_import::import_game(&game, &tmp).expect("import base content fixture");
            if std::fs::rename(&tmp, &dir).is_err() {
                // Another process won the race (its tree is complete); drop ours.
                let _ = std::fs::remove_dir_all(&tmp);
            }
        }
        dir
    })
}

pub(crate) mod anim;
pub(crate) mod legacy_save;
#[cfg(feature = "mods")]
pub(crate) mod mod_anim;
#[cfg(feature = "mods")]
pub(crate) mod mod_inputs;
#[cfg(feature = "mods")]
pub(crate) mod mod_models;
#[cfg(feature = "mods")]
pub(crate) mod modpack;
pub(crate) mod sound;
