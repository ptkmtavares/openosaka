//! The world's tests, by concern: each child module owns one. This file keeps what several share: the imported content, the
//! profile fixtures and the world specs. The children reach those through `use super::*` and name the world's modules as
//! `super::<module>`, which are imported here.

#[cfg(feature = "audio")]
mod audio;
mod background;
mod cadence;
mod carried;
mod frames;
mod hidden;
mod lifecycle;
mod relocation;
mod resolution;
mod secondary;
mod shop;
mod transitions;

use super::{
    MAX_BLEND_TICKS, autonomous, build, canvas, diagnostics, input, passes, profile, shared, transition, visual,
};
use crate::background::{Background, Level};
use openosaka_content::ContentStore;
use openosaka_testkit::Scratch;
use std::path::PathBuf;
use std::sync::{
    LazyLock,
    atomic::{AtomicU32, Ordering},
};

/// The pass thread of a window: foreground work, no hook called unless the presenter hides.
fn foreground() -> Background<'static> {
    Background::os(Level::Foreground)
}

/// The imported content (tier 2): the directory named by `OPENOSAKA_CONTENT`.
pub(super) fn content() -> &'static ContentStore {
    static STORE: LazyLock<ContentStore> = LazyLock::new(|| {
        let dir = openosaka_testkit::content();
        ContentStore::open(&dir)
            .unwrap_or_else(|error| panic!("OPENOSAKA_CONTENT={} is not imported content: {error}", dir.display()))
    });
    &STORE
}

fn shop_source() -> &'static ContentStore {
    content()
}

/// A native profile image generated once from a local legacy save (tier 2): `ending-profile` from the ending capture,
/// `original-profile` from the original game's `tsu_han.dat`. Generate one with `openosaka import --save <tsu_han.dat>
/// --save-dir "$OPENOSAKA_RUNTIME/native-fixtures/<name>"`, which runs the conversion `openosaka import` does on first start.
fn fixture_image(name: &str) -> Vec<u8> {
    let path = openosaka_testkit::runtime().join("native-fixtures").join(name).join("save.openosaka");
    std::fs::read(&path).unwrap_or_else(|error| {
        panic!(
            "{} is missing ({error}): generate it with `openosaka import --save <tsu_han.dat> --save-dir \"$OPENOSAKA_RUNTIME/native-fixtures/{name}\"`",
            path.display()
        )
    })
}

/// A profile under `dir` seeded with the native `image` the way `openosaka import` does it (`install_profile_image`):
/// the progression the run starts from.
fn seeded(dir: PathBuf, image: Vec<u8>) -> Option<openosaka_config::Persistence> {
    super::install_profile_image(&dir, &image).expect("install the profile image");
    Some(openosaka_config::Persistence { dir, recover: false })
}

/// The original game's native image with one extra record, `futureModDress` = 2: a mod item the game does not know.
fn original_with_mod_item() -> Vec<u8> {
    let image = fixture_image("original-profile");
    let save = openosaka_content::native_save::parse_native_save(&image).unwrap();
    let mut items = save.items;
    items.push(openosaka_content::save::SavedItem {
        key: openosaka_content::save::ItemKey::Ansi(b"futureModDress"),
        status: 2,
    });
    let view =
        openosaka_content::save::ProgressView { camera_words: save.camera_words, balance: save.balance, items: &items };
    openosaka_content::native_save::encode_native_save(&view).unwrap()
}

/// The ending run's world: content, seed 1791478514, `WindowConfig` 0 (its `tsu_han.cfg`), no audio.
fn ending_spec<'a>(
    pointer: &'a super::input::CameraPointer,
    persistence: Option<openosaka_config::Persistence>,
) -> super::build::WorldSpec<'a> {
    super::build::WorldSpec {
        content: content(),
        seed: Some(1791478514),
        world_seconds: None,
        pacing: openosaka_config::Pacing::Modern,
        visual: openosaka_config::VisualOptions::original(),
        resolution: Some(0),
        camera_auto: None,
        hirahira: None,
        menu: false,
        initialize: false,
        clip: false,
        audio: Some(false),
        volume: 0,
        mute_when_hidden: true,
        headless: true,
        clicks: vec![],
        autobuy_ms: None,
        console: super::console::Console::silent(),
        journal: None,
        pointer,
        persistence,
    }
}

/// Qualified Runtime progression (the original's distributed `tsu_han.dat`, `WindowConfig` 1 = the default) and the seed
/// that diverged the committed camera from update 241 before the camera candidate consumed the authoritative pose.
/// Every world built from it gets its own profile, seeded from that save.
struct RealAssets {
    scratch: Scratch,
}

fn real_assets() -> RealAssets {
    RealAssets { scratch: Scratch::new("real") }
}

fn real_spec<'a>(
    assets: &'a RealAssets,
    pointer: &'a super::input::CameraPointer,
    smooth: bool,
) -> super::build::WorldSpec<'a> {
    static WORLDS: AtomicU32 = AtomicU32::new(0);
    let profile = assets.scratch.join(format!("profile-{}", WORLDS.fetch_add(1, Ordering::Relaxed)));
    let mut visual = openosaka_config::VisualOptions::original();
    visual.smooth_transitions = smooth;
    super::build::WorldSpec {
        content: content(),
        seed: Some(1791895437),
        world_seconds: None,
        pacing: openosaka_config::Pacing::Modern,
        visual,
        resolution: Some(1),
        camera_auto: None,
        hirahira: None,
        menu: false,
        initialize: false,
        clip: false,
        audio: Some(false),
        volume: 0,
        mute_when_hidden: true,
        headless: true,
        clicks: vec![],
        autobuy_ms: None,
        console: super::console::Console::silent(),
        journal: None,
        pointer,
        persistence: seeded(profile, fixture_image("original-profile")),
    }
}

fn command(name: &'static str, params: &[&str]) -> openosaka_sim::action::Command {
    openosaka_sim::action::Command { name, params: openosaka_sim::action::Params::copy_of(params).unwrap() }
}
