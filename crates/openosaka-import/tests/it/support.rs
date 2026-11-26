//! Helpers the test modules share; each child holds the helpers of one test family.
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};

/// Imported content shared by concurrent tests and removed when the last test thread finishes.
pub(crate) fn base_content() -> PathBuf {
    static CONTENT: Mutex<Weak<openosaka_testkit::FixtureScratch>> = Mutex::new(Weak::new());
    thread_local! {
        static CONTENT_FOR_TEST: Arc<openosaka_testkit::FixtureScratch> = {
            let mut cached = CONTENT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            cached.upgrade().unwrap_or_else(|| {
                let scratch = Arc::new(openosaka_testkit::Scratch::fixture("import-content"));
                let game = openosaka_import::GameSource::open(&openosaka_testkit::original())
                    .expect("open the original");
                openosaka_import::import_game(&game, scratch.as_ref().as_ref())
                    .expect("import base content fixture");
                *cached = Arc::downgrade(&scratch);
                scratch
            })
        };
    }
    CONTENT_FOR_TEST.with(|scratch| scratch.as_ref().as_ref().to_path_buf())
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
