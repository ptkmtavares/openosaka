//! What the integration tests share: the imported content, synthetic native profiles and the worlds built from them.

use std::path::PathBuf;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU32, Ordering};

use openosaka_config::{Pacing, Persistence, SaveName, VisualOptions};
use openosaka_content::ContentStore;
use openosaka_content::native_save::encode_native_save;
use openosaka_content::save::{ItemKey, ProgressView, SavedItem};
use openosaka_rules::Ruleset;
use openosaka_runtime::background::{Background, Level};
use openosaka_runtime::{CameraPointer, Console, WorldSpec, install_profile_image};
use openosaka_sim::Tables;
use openosaka_testkit::Scratch;

/// The rows of the built-in rules, which every test session plays.
pub(crate) fn tables() -> &'static Tables<'static> {
    static TABLES: LazyLock<Tables<'static>> = LazyLock::new(|| Tables::of(Ruleset::builtin()));
    &TABLES
}

/// The imported content (tier 2): the directory named by `OPENOSAKA_CONTENT`.
pub(crate) fn content() -> &'static ContentStore {
    static STORE: LazyLock<ContentStore> = LazyLock::new(|| {
        let dir = openosaka_testkit::content();
        ContentStore::open(&dir)
            .unwrap_or_else(|error| panic!("OPENOSAKA_CONTENT={} is not imported content: {error}", dir.display()))
    });
    &STORE
}

/// The committed camera of the reference save (the used `tsu_han.dat` the original's behaviour was captured with; the
/// original ships no save): scalar, then the target.
const PROFILE_CAMERA: [u32; 4] = [0x44d6_fb8d, 0x419a_c724, 0x4234_74b1, 0x4202_e474];
/// Its balance.
const PROFILE_BALANCE: u32 = 7940;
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

/// A native profile image with the camera `camera_words`, the `balance` and every receiver `owned` accepts owned.
pub(crate) fn native_image(camera_words: [u32; 4], balance: u32, owned: impl Fn(&str) -> bool) -> Vec<u8> {
    let items: Vec<SavedItem<'_>> = tables()
        .receivers()
        .iter()
        .map(|&(key, ..)| SavedItem { key: ItemKey::Ansi(key.as_bytes()), status: u32::from(owned(key)) })
        .collect();
    encode_native_save(&ProgressView { camera_words, balance, items: &items, counters: &[] })
        .expect("encode the profile")
}

/// The progression of the reference save.
pub(crate) fn reference_image() -> Vec<u8> {
    native_image(PROFILE_CAMERA, PROFILE_BALANCE, |key| REFERENCE_OWNED.contains(&key))
}

/// A profile in the saves directory `root` seeded with the native `image` the way `openosaka import` does it: the
/// progression a run starts from.
pub(crate) fn seeded(root: PathBuf, image: &[u8]) -> Persistence {
    let persistence = Persistence::new(root, SaveName::default());
    install_profile_image(tables(), &persistence.dir(), image).expect("install the profile image");
    persistence
}

/// The pass thread of a window: foreground work, no hook called unless the presenter hides.
pub(crate) fn foreground() -> Background<'static> {
    Background::os(Level::Foreground)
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
pub(crate) fn ending_spec<'a>(pointer: &'a CameraPointer, profile: Persistence) -> WorldSpec<'a> {
    spec(pointer, 1_791_478_514, 0, VisualOptions::original(), Some(profile))
}

/// A profile that owns all normal receivers but not the ending.
#[cfg(unix)]
pub(crate) fn ending_image() -> Vec<u8> {
    native_image(PROFILE_CAMERA, PROFILE_BALANCE, |key| key != "ending")
}

/// The world of a real run: the reference save's progression in a profile of its own under `scratch` (every world
/// gets a new one), window config 1 and a seed whose run walks, uses the doors and the TV. `smooth` turns the
/// transition smoothing on.
pub(crate) fn real_spec<'a>(scratch: &Scratch, pointer: &'a CameraPointer, smooth: bool) -> WorldSpec<'a> {
    static WORLDS: AtomicU32 = AtomicU32::new(0);
    let profile = scratch.join(format!("profile-{}", WORLDS.fetch_add(1, Ordering::Relaxed)));
    real_world(pointer, smooth, Some(seeded(profile, &reference_image())))
}

/// [`real_spec`] without a profile: the run starts from the original's fresh state and writes nothing.
pub(crate) fn stateless_spec(pointer: &CameraPointer, smooth: bool) -> WorldSpec<'_> {
    real_world(pointer, smooth, None)
}

fn real_world(pointer: &CameraPointer, smooth: bool, persistence: Option<Persistence>) -> WorldSpec<'_> {
    let mut visual = VisualOptions::original();
    visual.smooth_transitions = smooth;
    spec(pointer, 1_791_895_437, 1, visual, persistence)
}
