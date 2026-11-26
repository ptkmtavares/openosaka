//! How a world's pass thread ends: the shutdown save, a frontend that fails or panics, and what the runtime's own save
//! keeps.

use openosaka_content::native_save::{encode_native_save, parse_native_save};
use openosaka_content::save::{ItemKey, ProgressView, SavedItem};
use openosaka_runtime::{CameraPointer, WorldError, install_profile_image, with_world};
use openosaka_testkit::Scratch;

use crate::support::{ending_spec, reference_image, seeded};

/// The end of the pass thread, with a sabotaged profile directory: unix only, the sabotage removes write permission by
/// mode bits.
#[cfg(unix)]
mod end {
    use std::thread;
    use std::time::Instant;

    use openosaka_runtime::{
        CameraPointer, FinishOnUnwind, Shared, Wake, WorldError, end_passes, modern_passes, with_world,
    };
    use openosaka_testkit::Scratch;

    use crate::support::{ending_image, ending_spec, foreground, seeded};

    /// Runs a pass thread over a real world with a profile and ends it as a frontend does: the wake always
    /// fails (an event loop that is already gone), then `end_passes` combines the loop outcome with the join.
    /// Returns that result and the profile directory.
    fn end_with(name: &str, frontend_fails: bool, sabotage: bool) -> (Result<(), String>, Scratch) {
        let scratch = Scratch::new(name);
        let saves = scratch.join("profile");
        let profile = saves.join("default");
        let pointer = CameraPointer::default();
        let spec = ending_spec(&pointer, seeded(saves, &ending_image()));
        let result = with_world::<_, WorldError>(spec, |input| {
            let shared = Shared::new(false);
            let wake = |_: Wake| false;
            Ok(thread::scope(|scope| {
                let pass = scope.spawn(|| modern_passes(input, &shared, &wake, Instant::now(), None, foreground()));
                if sabotage {
                    // The lock is already held; the directory can no longer take a stage file.
                    std::fs::set_permissions(&profile, std::os::unix::fs::PermissionsExt::from_mode(0o500)).unwrap();
                }
                let frontend: Result<(), Box<dyn std::error::Error>> =
                    if frontend_fails { Err("frontend failed".into()) } else { Ok(()) };
                end_passes(&shared, pass, frontend).map_err(|error| error.to_string())
            }))
        })
        .unwrap();
        let _ = std::fs::set_permissions(&profile, std::os::unix::fs::PermissionsExt::from_mode(0o700));
        (result, scratch)
    }

    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn normal_end_saves_after_the_join_even_when_every_wake_failed() {
        let (result, scratch) = end_with("end-normal", false, false);
        result.unwrap();
        let primary =
            std::fs::read(scratch.join("profile/default/save.openosaka")).expect("the shutdown save was published");
        assert!(primary.starts_with(b"OPENOSV\0"));
    }

    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn a_failed_end_leaves_the_seeded_save_and_says_why() {
        let (result, scratch) = end_with("end-save-fails", false, true);
        let error = result.unwrap_err();
        assert!(error.contains("final save"), "a failed shutdown save reaches the caller through the join: {error}");
        let seeded = std::fs::read(scratch.join("profile/default/save.openosaka")).unwrap();
        assert_eq!(seeded, ending_image(), "the failed save left the seeded primary");

        let (result, scratch) = end_with("end-fatal", true, false);
        assert_eq!(result.unwrap_err(), "frontend failed", "a fatal frontend end reports its own error");
        let seeded = std::fs::read(scratch.join("profile/default/save.openosaka")).unwrap();
        assert_eq!(seeded, ending_image(), "a fatal end never saves: the seeded primary is untouched");
    }

    /// A panicking frontend loop must not leave the pass thread waiting for `finish` (the scope join would
    /// hang): the unwind guard marks the end fatal, so no save is written either.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn frontend_panic_unwinds_without_hanging_or_saving() {
        let scratch = Scratch::new("unwind");
        let profile = scratch.join("profile");
        let pointer = CameraPointer::default();
        let spec = ending_spec(&pointer, seeded(profile.clone(), &ending_image()));
        with_world::<_, WorldError>(spec, |input| {
            let shared = Shared::new(false);
            let wake = |_: Wake| true;
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                thread::scope(|scope| {
                    let _unwind = FinishOnUnwind(&shared);
                    let _pass =
                        scope.spawn(|| modern_passes(input, &shared, &wake, Instant::now(), None, foreground()));
                    panic!("frontend loop panicked");
                })
            }));
            assert!(outcome.is_err());
            Ok(())
        })
        .unwrap();
        assert_eq!(
            std::fs::read(profile.join("default/save.openosaka")).unwrap(),
            ending_image(),
            "the seeded primary is untouched"
        );
    }
}

/// The runtime's own save path keeps an unknown (mod) item: a save holding `futureModDress` = 2 (the original's
/// progression plus that record) seeds the profile, the world runs and ends, and the published native primary still
/// carries the record, installable and readable on the next load.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn runtime_save_keeps_unknown_mod_items() {
    let image = reference_image();
    let save = parse_native_save(&image).unwrap();
    let mut items = save.items;
    items.push(SavedItem { key: ItemKey::Ansi(b"futureModDress"), status: 2 });
    let with_mod_item =
        encode_native_save(&ProgressView { camera_words: save.camera_words, balance: save.balance, items: &items })
            .unwrap();

    let scratch = Scratch::new("mod-item-save");
    let profile = scratch.dir();
    let pointer = CameraPointer::default();
    let mut spec = ending_spec(&pointer, seeded(profile.clone(), &with_mod_item));
    spec.resolution = Some(1);
    with_world::<_, WorldError>(spec, |input| {
        let mut world = input.build()?;
        world.pass(1, false)?;
        world.finish().map_err(Into::into)
    })
    .unwrap();
    let image = std::fs::read(profile.join("default/save.openosaka")).expect("the shutdown save was published");
    let save = parse_native_save(&image).unwrap();
    let status = |key: &[u8]| save.items.iter().find(|item| item.key.matches_ansi_cstr(key)).map(|item| item.status);
    assert_eq!(status(b"futureModDress"), Some(2), "the mod item survives the runtime save");
    assert!(status(b"houchou").is_some(), "receivers are saved too");
    install_profile_image(&scratch.join("reinstall"), &image).expect("the published save is a valid profile image");
    let reloaded = openosaka_sim::items::from_save(&save.items);
    assert!(reloaded.unknown_saved.iter().any(|(key, status)| key == "futureModDress" && *status == 2));
}
