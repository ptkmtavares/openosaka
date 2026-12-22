//! How a world's pass thread ends: the shutdown save, a frontend that fails or panics, and what the runtime's own save
//! keeps.

use openosaka_config::{Pacing, Persistence, SaveName};
use openosaka_content::native_save::{encode_native_save, parse_native_save};
use openosaka_content::save::{ItemKey, ProgressView, SavedCounter, SavedItem};
use openosaka_runtime::{CameraPointer, WorldError, install_profile_image, with_world};
use openosaka_testkit::Scratch;

use crate::support::{ending_spec, reference_image, seeded, tables};

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn headless_zero_passes_finishes_without_advancing_progress() {
    let scratch = Scratch::new("headless-zero");
    let image = reference_image();
    let profile = seeded(scratch.dir(), &image);
    let pointer = CameraPointer::default();
    let spec = ending_spec(&pointer, profile.clone());
    with_world::<_, WorldError>(spec, |input| openosaka_runtime::headless(&mut input.build()?, 0))
        .expect("zero passes must finish normally");
    let published = std::fs::read(profile.dir().join("save.openosaka")).expect("the shutdown save was published");
    let before = parse_native_save(&image).unwrap();
    let after = parse_native_save(&published).unwrap();
    assert_eq!(before.balance, after.balance);
    assert_eq!(before.camera_words, after.camera_words);
    assert_eq!(before.items, after.items);
}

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
        if sabotage {
            // Mode bits stop an ordinary user only: say so instead of failing later for an unrelated reason.
            let probe = scratch.join("probe");
            std::fs::create_dir_all(&probe).unwrap();
            std::fs::set_permissions(&probe, std::os::unix::fs::PermissionsExt::from_mode(0o500)).unwrap();
            let stops = std::fs::File::create(probe.join("file")).is_err();
            std::fs::set_permissions(&probe, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
            assert!(
                stops,
                "removing write permission does not stop this user (root?): run the tests as an ordinary user"
            );
        }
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

/// The runtime's own save path keeps the counters of a mod that is off: the save stays schema 2 with the record as it was.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn runtime_save_keeps_the_counters_of_mods_that_are_off() {
    let image = reference_image();
    let save = parse_native_save(&image).unwrap();
    let counters = [SavedCounter { name: "tea:days", value: 2, day: 20_010_604 }];
    let with_counter = encode_native_save(&ProgressView { counters: &counters, ..save.progress() }).unwrap();

    let scratch = Scratch::new("mod-counter-save");
    let profile = scratch.dir();
    let pointer = CameraPointer::default();
    let mut spec = ending_spec(&pointer, seeded(profile.clone(), &with_counter));
    spec.resolution = Some(1);
    with_world::<_, WorldError>(spec, |input| {
        let mut world = input.build()?;
        world.pass(1, false)?;
        world.finish().map_err(Into::into)
    })
    .unwrap();
    let published = std::fs::read(profile.join("default/save.openosaka")).expect("the shutdown save was published");
    assert_eq!(parse_native_save(&published).unwrap().counters, counters);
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
    let with_mod_item = encode_native_save(&ProgressView {
        camera_words: save.camera_words,
        balance: save.balance,
        items: &items,
        counters: &[],
    })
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
    install_profile_image(tables(), &scratch.join("reinstall"), &image)
        .expect("the published save is a valid profile image");
    let reloaded = openosaka_sim::items::from_save(tables(), &save.items);
    assert!(reloaded.unknown_saved.iter().any(|(key, status)| key == "futureModDress" && *status == 2));
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn initialize_publishes_before_a_world_can_end_without_saving() {
    for (version, preserve) in [(1_u32, false), (5, false), (6, true)] {
        let scratch = Scratch::new("initialize-startup");
        let previous = reference_image();
        let persistence = seeded(scratch.dir(), &previous);
        let dir = persistence.dir();
        let mut routine = b"OSAKART\0".to_vec();
        routine.extend(version.to_le_bytes());
        std::fs::write(dir.join("routine.openosaka"), &routine).unwrap();
        let pointer = CameraPointer::default();
        let mut spec = ending_spec(&pointer, persistence);
        spec.initialize = true;
        with_world::<_, WorldError>(spec, |input| {
            input.build()?;
            Ok(())
        })
        .unwrap();

        let fresh = std::fs::read(dir.join("save.openosaka")).unwrap();
        assert_eq!(parse_native_save(&fresh).unwrap().balance, 50_000);
        assert_eq!(std::fs::read(dir.join("save.openosaka.bak")).unwrap(), previous);
        let saved_routine = std::fs::read(dir.join("routine.openosaka")).ok();
        assert_eq!(saved_routine, preserve.then_some(routine), "routine version {version}");
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn initialize_does_not_publish_when_prepared_world_is_not_built() {
    let scratch = Scratch::new("initialize-unbuilt");
    let previous = reference_image();
    let persistence = seeded(scratch.dir(), &previous);
    let dir = persistence.dir();
    let routine = b"OSAKART\0\x02\0\0\0";
    std::fs::write(dir.join("routine.openosaka"), routine).unwrap();
    let pointer = CameraPointer::default();
    let mut spec = ending_spec(&pointer, persistence);
    spec.initialize = true;
    with_world::<_, WorldError>(spec, |_input| Ok(())).unwrap();

    assert_eq!(std::fs::read(dir.join("save.openosaka")).unwrap(), previous);
    assert_eq!(std::fs::read(dir.join("routine.openosaka")).unwrap(), routine);
    assert!(!dir.join("save.openosaka.bak").exists());
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn initialize_preserves_previous_save_after_normal_close_and_retry() {
    for restart in [None, Some(true), Some(false)] {
        let scratch = Scratch::new("initialize-close");
        let previous = reference_image();
        let persistence = seeded(scratch.dir(), &previous);
        let dir = persistence.dir();
        let pointer = CameraPointer::default();
        if restart.is_some() {
            let mut spec = ending_spec(&pointer, persistence.clone());
            spec.initialize = true;
            with_world::<_, WorldError>(spec, |input| {
                input.build()?;
                Ok(())
            })
            .unwrap();
        }
        let mut spec = ending_spec(&pointer, persistence);
        spec.initialize = restart.unwrap_or(true);
        with_world::<_, WorldError>(spec, |input| {
            let mut world = input.build()?;
            world.finish().map_err(Into::into)
        })
        .unwrap();
        let fresh = std::fs::read(dir.join("save.openosaka")).unwrap();
        assert_eq!(parse_native_save(&fresh).unwrap().balance, 50_000, "restart {restart:?}");
        assert_eq!(std::fs::read(dir.join("save.openosaka.bak")).unwrap(), previous, "restart {restart:?}");
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn modern_live_profile_reopens_and_controlled_starts_leave_its_routine_untouched() {
    let scratch = Scratch::new("modern-routine-continuity");
    let profile = scratch.dir();
    seeded(profile.clone(), &reference_image());
    let pointer = CameraPointer::default();
    let routine_path = profile.join("default/routine.openosaka");
    let save_path = profile.join("default/save.openosaka");

    let run = |seed, world_seconds, pacing, headless, initialize| {
        let persistence = Persistence::new(profile.clone(), SaveName::default());
        let mut spec = ending_spec(&pointer, persistence);
        spec.seed = seed;
        spec.world_seconds = world_seconds;
        spec.pacing = pacing;
        spec.headless = headless;
        spec.initialize = initialize;
        spec.resolution = Some(1);
        with_world::<_, WorldError>(spec, |input| {
            let mut world = input.build()?;
            world.finish().map_err(Into::into)
        })
        .expect("world opens and closes cleanly");
    };

    let initial_balance = parse_native_save(&reference_image()).unwrap().balance;
    run(None, None, Pacing::Modern, false, false);
    assert!(routine_path.is_file(), "a live modern run publishes its routine");
    run(None, None, Pacing::Modern, false, false);
    let saved_routine = std::fs::read(&routine_path).expect("reopening preserves a resumable routine");
    let saved_progress = std::fs::read(&save_path).expect("progress survives reopening");
    assert_eq!(parse_native_save(&saved_progress).unwrap().balance, initial_balance);

    for (name, seed, seconds, pacing, headless) in [
        ("seed", Some(42), None, Pacing::Modern, false),
        ("time", None, Some(3600.0), Pacing::Modern, false),
        ("original", None, None, Pacing::Original, false),
        ("headless", None, None, Pacing::Modern, true),
    ] {
        run(seed, seconds, pacing, headless, false);
        assert_eq!(std::fs::read(&routine_path).unwrap(), saved_routine, "{name} must not overwrite the routine");
    }

    let oversized = 3 * 1024 * 1024;
    for (version, preserve) in [(1_u32, false), (5, false), (6, true)] {
        let mut image = b"OSAKART\0".to_vec();
        image.extend(version.to_le_bytes());
        image.resize(oversized, 0);
        std::fs::write(&routine_path, image).unwrap();
        run(None, None, Pacing::Modern, false, false);
        let len = std::fs::metadata(&routine_path).unwrap().len();
        assert_eq!(len == oversized as u64, preserve, "only an unsupported version must be left untouched");
    }
    std::fs::write(&routine_path, saved_routine).unwrap();
    run(Some(42), None, Pacing::Original, false, true);
    assert!(!routine_path.exists(), "Initialize invalidates the old routine even in original pacing");
}
