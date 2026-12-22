//! The autonomous world: simulation, scene and the engine pass they share, plus the pass thread.

use std::sync::{Mutex, MutexGuard};

mod autonomous;
mod build;
mod canvas;
mod console;
mod diagnostics;
mod error;
mod input;
mod lighting;
mod localtime;
mod passes;
pub(crate) mod physics;
mod profile;
mod reload;
mod routine;
pub mod session;
mod shared;
mod sound_events;
mod spawn;
pub(crate) mod transition;
mod visual;

pub use autonomous::Autonomous;
#[cfg(feature = "audio")]
pub use build::AudioSetup;
pub use build::{WorldInput, WorldSpec, with_world, with_world_recovering};
pub use canvas::{CanvasError, clip_mask, window_size, window_size_for};
pub use console::Console;
pub use diagnostics::{headless, report};
pub use error::WorldError;
pub use input::CameraPointer;
pub use openosaka_content::ClipMask;
pub use passes::{Interaction, PASS_THREAD, modern_passes, snapshot};
pub use profile::{ProfileError, install_profile_image};
pub(crate) use profile::{fresh_image, validate_image};
pub use reload::{Applied, Reloaded};
pub use shared::{
    CanvasMove, CommandQueueError, FinishOnUnwind, Frame, MenuCommand, MenuValues, Shared, Wake, end_passes,
};
pub use shared::{MAX_BLEND_TICKS, PreviousFrame};
pub use spawn::spawn_passes;

/// Index of the heading (rotation about the vertical axis) in a nine-word transform
/// `[translation x3, rotation x3, scale x3]`, as `Simulation::actor().instance` and pose scalars lay it out.
const HEADING: usize = 4;

/// Locks `mutex`, which guards `what`. A poisoned lock means another thread panicked while holding it; this thread
/// then panics too, so the original panic propagates (through [`end_passes`]) instead of continuing on half-updated state.
#[expect(clippy::expect_used, reason = "a poisoned lock means another thread already panicked; propagate that panic")]
fn lock<'a, T>(mutex: &'a Mutex<T>, what: &str) -> MutexGuard<'a, T> {
    mutex.lock().expect(what)
}

/// The local calendar date, which a save command stamps a counter with.
pub(crate) fn today() -> openosaka_sim::Date {
    localtime::now().date
}

#[cfg(test)]
pub(crate) use tests::content as test_content;

#[cfg(test)]
mod tests {
    //! What the world's inline test modules share: the imported content (tier 2), synthetic native profiles and the
    //! world specs built from them. `tests/it/support.rs` keeps its own copy for the tests of the public API.

    use super::*;
    use std::path::PathBuf;
    use std::sync::LazyLock;
    use std::sync::atomic::{AtomicU32, Ordering};

    use openosaka_config::{Pacing, Persistence, SaveName, VisualOptions};
    use openosaka_content::ContentStore;
    use openosaka_content::native_save::encode_native_save;
    use openosaka_content::save::{ItemKey, ProgressView, SavedItem};
    use openosaka_rules::Ruleset;
    use openosaka_sim::Tables;
    use openosaka_testkit::Scratch;

    /// The imported content (tier 2): the directory named by `OPENOSAKA_CONTENT`.
    pub(crate) fn content() -> &'static ContentStore {
        static STORE: LazyLock<ContentStore> = LazyLock::new(|| {
            let dir = openosaka_testkit::content();
            ContentStore::open(&dir)
                .unwrap_or_else(|error| panic!("OPENOSAKA_CONTENT={} is not imported content: {error}", dir.display()))
        });
        &STORE
    }

    /// The committed camera of the reference save (the used `tsu_han.dat` the original's behaviour was captured with;
    /// the original ships no save): scalar, then the target.
    const CAMERA_WORDS: [u32; 4] = [0x44d6_fb8d, 0x419a_c724, 0x4234_74b1, 0x4202_e474];
    /// Its balance.
    const BALANCE: u32 = 7940;
    /// The receivers the reference save owns; every other receiver is unowned.
    const REFERENCE_OWNED: [&str; 19] = [
        "alianCap",
        "antenaCap",
        "aoringoCap",
        "chair",
        "clothDefault",
        "clothPink",
        "clothTrainingA",
        "conga",
        "domohornWinkle",
        "door",
        "iceCream",
        "kotatsu",
        "kumaMimi",
        "milk",
        "nenekoCap",
        "nurseCap",
        "pajamaOrange",
        "swimNoSholder2",
        "tv",
    ];

    /// A native profile image with the receivers `owned` accepts owned, the reference save's camera and balance.
    fn native_image(owned: impl Fn(&str) -> bool) -> Vec<u8> {
        let tables = Tables::of(Ruleset::builtin());
        let items: Vec<SavedItem<'_>> = tables
            .receivers()
            .iter()
            .map(|&(key, ..)| SavedItem { key: ItemKey::Ansi(key.as_bytes()), status: u32::from(owned(key)) })
            .collect();
        encode_native_save(&ProgressView { camera_words: CAMERA_WORDS, balance: BALANCE, items: &items, counters: &[] })
            .expect("encode the profile")
    }

    /// A profile that owns all normal receivers but not the ending.
    pub(super) fn ending_image() -> Vec<u8> {
        native_image(|key| key != "ending")
    }

    /// The progression of the reference save.
    pub(super) fn reference_image() -> Vec<u8> {
        native_image(|key| REFERENCE_OWNED.contains(&key))
    }

    /// A profile in the saves directory `root` seeded with the native `image` the way `openosaka import` does it
    /// ([`install_profile_image`]): the progression the run starts from.
    pub(super) fn seeded(root: PathBuf, image: &[u8]) -> Option<Persistence> {
        let persistence = Persistence::new(root, SaveName::default());
        install_profile_image(&Tables::of(Ruleset::builtin()), &persistence.dir(), image)
            .expect("install the profile image");
        Some(persistence)
    }

    /// A headless, silent world over the imported content, without audio.
    fn spec<'a>(
        pointer: &'a CameraPointer,
        seed: u32,
        resolution: u8,
        visual: VisualOptions,
        persistence: Option<Persistence>,
    ) -> WorldSpec<'a> {
        WorldSpec {
            content: content(),
            seed: Some(seed),
            world_seconds: None,
            date: Some(openosaka_sim::Date::FIXED),
            pacing: Pacing::Modern,
            visual,
            resolution: Some(resolution),
            camera_auto: None,
            hirahira: None,
            hidden_content: false,
            mod_options: Default::default(),
            menu: false,
            initialize: false,
            clip: false,
            audio: Some(false),
            volume: 0,
            mute_when_hidden: true,
            audio_device: None,
            headless: true,
            clicks: vec![],
            autobuy_ms: None,
            console: Console::silent(),
            journal: None,
            pointer,
            persistence,
        }
    }

    /// The ending run's world: seed 1791478514, window config 0, the original presentation.
    pub(super) fn ending_spec<'a>(pointer: &'a CameraPointer, persistence: Option<Persistence>) -> WorldSpec<'a> {
        spec(pointer, 1_791_478_514, 0, VisualOptions::original(), persistence)
    }

    /// The world of a real run: the reference save's progression in a profile of its own under `scratch` (every
    /// world gets a new one), window config 1, and the seed that diverged the committed camera from update 241 before
    /// the camera candidate consumed the authoritative pose. `smooth` turns the transition smoothing on.
    pub(super) fn real_spec<'a>(scratch: &Scratch, pointer: &'a CameraPointer, smooth: bool) -> WorldSpec<'a> {
        static WORLDS: AtomicU32 = AtomicU32::new(0);
        let profile = scratch.join(format!("profile-{}", WORLDS.fetch_add(1, Ordering::Relaxed)));
        let mut visual = VisualOptions::original();
        visual.smooth_transitions = smooth;
        spec(pointer, 1_791_895_437, 1, visual, seeded(profile, &reference_image()))
    }

    /// A command of the simulation's queue.
    pub(super) fn command(name: &'static str, params: &[&str]) -> openosaka_sim::action::Command {
        openosaka_sim::action::Command {
            name: name.into(),
            params: openosaka_sim::action::Params::copy_of(params).unwrap(),
        }
    }
}
