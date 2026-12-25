//! Helpers the test modules share; each child holds the helpers of one test family.
use std::path::PathBuf;

/// The original game imported once for every test process of the run (nextest runs each test in its own process): the
/// first test imports it, the others reuse the directory. A rebuilt importer imports it again. Read only.
pub(crate) fn base_content() -> PathBuf {
    let original = openosaka_testkit::original();
    let key = format!("{} {}", openosaka_testkit::current_exe_key(), original.display());
    openosaka_testkit::cached("import-content", &key, |dir| {
        let game = openosaka_import::GameSource::open(&original).expect("open the original");
        openosaka_import::import_game(&game, dir, &openosaka_import::Progress::default())
            .expect("import base content fixture");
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
