//! How a world's pass thread starts, pauses and ends: the shutdown save, the pause protocol, menu commands, a panicking frontend.

use super::*;

/// Runs a pass thread over a real world with a profile and ends it as a frontend does: the wake always
/// fails (an event loop that is already gone), then `end_passes` combines the loop outcome with the join.
/// Returns that result and the profile directory. Unix only: the sabotage removes write permission by mode bits.
#[cfg(unix)]
fn end_with(name: &str, frontend_fails: bool, sabotage: bool) -> (Result<(), String>, Scratch) {
    use std::{thread, time::Instant};
    let scratch = Scratch::new(name);
    let profile = scratch.join("profile");
    let pointer = super::input::CameraPointer::default();
    let spec = ending_spec(&pointer, seeded(profile.clone(), fixture_image("ending-profile")));
    let result = super::build::with_world::<_, crate::WorldError>(spec, |input| {
        let shared = super::shared::Shared::new(false);
        let wake = |_: super::shared::Wake| false;
        Ok(thread::scope(|scope| {
            let pass =
                scope.spawn(|| super::passes::modern_passes(input, &shared, &wake, Instant::now(), None, foreground()));
            if sabotage {
                // The lock is already held; the directory can no longer take a stage file.
                std::fs::set_permissions(&profile, std::os::unix::fs::PermissionsExt::from_mode(0o500)).unwrap();
            }
            let frontend: Result<(), Box<dyn std::error::Error>> =
                if frontend_fails { Err("frontend failed".into()) } else { Ok(()) };
            super::shared::end_passes(&shared, pass, frontend).map_err(|error| error.to_string())
        }))
    })
    .unwrap();
    let _ = std::fs::set_permissions(&profile, std::os::unix::fs::PermissionsExt::from_mode(0o700));
    (result, scratch)
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
#[cfg(unix)]
fn normal_end_saves_after_the_join_even_when_every_wake_failed() {
    let (result, scratch) = end_with("end-normal", false, false);
    result.unwrap();
    let primary = std::fs::read(scratch.join("profile/save.openosaka")).expect("the shutdown save was published");
    assert!(primary.starts_with(b"OPENOSV\0"));
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
#[cfg(unix)]
fn failed_shutdown_save_reaches_the_caller_through_the_join() {
    let (result, scratch) = end_with("end-save-fails", false, true);
    let error = result.unwrap_err();
    assert!(error.contains("final save"), "{error}");
    assert_eq!(
        std::fs::read(scratch.join("profile/save.openosaka")).unwrap(),
        fixture_image("ending-profile"),
        "the failed save left the seeded primary"
    );
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
#[cfg(unix)]
fn fatal_frontend_end_skips_the_save_and_reports_its_own_error() {
    let (result, scratch) = end_with("end-fatal", true, false);
    assert_eq!(result.unwrap_err(), "frontend failed");
    assert_eq!(
        std::fs::read(scratch.join("profile/save.openosaka")).unwrap(),
        fixture_image("ending-profile"),
        "a fatal end never saves: the seeded primary is untouched"
    );
}

/// The runtime's own save path (`Autonomous::finish` -> `write` -> `SavedProgress::all_items`) keeps an unknown (mod)
/// item: a save holding `futureModDress` = 2 (the original's native image plus that record) seeds the profile, the world runs and ends, and the published
/// native primary still carries the record, readable on the next load.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn runtime_save_keeps_unknown_mod_items() {
    let scratch = Scratch::new("mod-item-save");
    let profile = scratch.dir();
    let pointer = super::input::CameraPointer::default();
    let mut spec = ending_spec(&pointer, seeded(profile.clone(), original_with_mod_item()));
    spec.resolution = Some(1);
    super::build::with_world::<_, crate::WorldError>(spec, |input| {
        let mut world = input.build()?;
        world.pass(1, false)?;
        world.finish().map_err(Into::into)
    })
    .unwrap();
    let image = std::fs::read(profile.join("save.openosaka")).expect("the shutdown save was published");
    let save = openosaka_content::native_save::parse_native_save(&image).unwrap();
    let status = |key: &[u8]| save.items.iter().find(|item| item.key.matches_ansi_cstr(key)).map(|item| item.status);
    assert_eq!(status(b"futureModDress"), Some(2), "the mod item survives the runtime save");
    assert!(status(b"houchou").is_some(), "receivers are saved too");
    super::profile::validate_image(&image, &openosaka_scene::scene::SceneSetup::source().with_camera_aspect(4.0 / 3.0))
        .unwrap();
    let reloaded = openosaka_sim::items::from_save(&save.items);
    assert!(reloaded.unknown_saved.iter().any(|(key, status)| key == "futureModDress" && *status == 2));
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn cold_frame_and_acknowledged_pause_do_not_advance_the_world() {
    let scratch = Scratch::new("cold-frame");
    let pointer = super::input::CameraPointer::default();
    let spec = ending_spec(&pointer, seeded(scratch.dir(), fixture_image("ending-profile")));
    super::build::with_world::<_, crate::WorldError>(spec, |input| {
        let mut world = input.build()?;
        let before = super::diagnostics::state_line(&world.sim);
        let frame = world.initial_frame()?;
        assert_eq!(frame.updates, 0);
        assert!(!frame.scene.draws.is_empty());
        assert_eq!(super::diagnostics::state_line(&world.sim), before);
        let shared = super::shared::Shared::new(true);
        let seen = std::sync::Mutex::new(Vec::new());
        let wake = |event| {
            if let super::shared::Wake::PauseApplied { request, paused } = event {
                seen.lock().unwrap().push((request, paused));
                if paused {
                    shared.request_pause(false);
                }
            }
            true
        };
        assert_eq!(shared.apply_pause(&mut world, &wake)?, Some(true));
        assert_eq!(*seen.lock().unwrap(), vec![(0, true), (1, false)]);
        assert_eq!(super::diagnostics::state_line(&world.sim), before);
        assert_eq!(world.pass(1, false)?, 1);
        shared.request_pause(true);
        let finish = |event| {
            if matches!(event, super::shared::Wake::PauseApplied { paused: true, .. }) {
                shared.finish(true);
            }
            true
        };
        assert_eq!(shared.apply_pause(&mut world, &finish)?, Some(false));
        assert!(shared.fatal.load(std::sync::atomic::Ordering::Acquire));
        Ok(())
    })
    .unwrap();
}

/// A paused pass thread still applies queued menu commands, answers each with its own result (a headless world
/// has no audio engine, so Sound fails visibly), publishes the balance and completion, and advances nothing.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn paused_worker_applies_menu_commands_and_reports_values() {
    let scratch = Scratch::new("paused-worker");
    let pointer = super::input::CameraPointer::default();
    let spec = ending_spec(&pointer, seeded(scratch.dir(), fixture_image("ending-profile")));
    super::build::with_world::<_, crate::WorldError>(spec, |input| {
        let mut world = input.build()?;
        let before = super::diagnostics::state_line(&world.sim);
        let shared = super::shared::Shared::new(true);
        let camera = shared.send_command(super::shared::MenuCommand::Camera(false)).unwrap();
        let sound = shared.send_command(super::shared::MenuCommand::Sound(true)).unwrap();
        let seen = std::sync::Mutex::new(Vec::new());
        let wake = |event| {
            match event {
                super::shared::Wake::CommandApplied { id, error } => seen.lock().unwrap().push((id, error.is_some())),
                super::shared::Wake::PauseApplied { paused: true, .. } => shared.finish(false),
                _ => {}
            }
            true
        };
        assert_eq!(shared.apply_pause(&mut world, &wake)?, Some(false));
        assert_eq!(*seen.lock().unwrap(), vec![(camera, false), (sound, true)]);
        let values = shared.menu_values().expect("values are published at the pause boundary");
        assert_eq!(values.balance, world.sim.balance());
        assert!((0.0..=100.0).contains(&values.progress), "{}", values.progress);
        assert_eq!(super::diagnostics::state_line(&world.sim), before);
        Ok(())
    })
    .unwrap();
}

#[test]
fn menu_focus_consumes_all_gameplay_input() {
    let pointer = super::input::CameraPointer::default();
    pointer.position(12.0, 34.0);
    pointer.button(true, |_| Some((12, 34)));
    pointer.shift(true);
    pointer.motion(20.0, 30.0);
    pointer.wheel(3);
    pointer.drain();
    assert!(pointer.take_shop_input((640, 480)).click.is_none());
    let camera = pointer.take();
    assert!(!camera.left_button && !camera.shift);
    assert_eq!((camera.mouse_dx, camera.mouse_dy, camera.wheel), (0, 0, 0));
}

/// A panicking frontend loop must not leave the pass thread waiting for `finish` (the scope join would
/// hang): the unwind guard marks the end fatal, so no save is written either.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
#[cfg(unix)]
fn frontend_panic_unwinds_without_hanging_or_saving() {
    use std::{thread, time::Instant};
    let scratch = Scratch::new("unwind");
    let profile = scratch.join("profile");
    let pointer = super::input::CameraPointer::default();
    let spec = ending_spec(&pointer, seeded(profile.clone(), fixture_image("ending-profile")));
    super::build::with_world::<_, crate::WorldError>(spec, |input| {
        let shared = super::shared::Shared::new(false);
        let wake = |_: super::shared::Wake| true;
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            thread::scope(|scope| {
                let _unwind = crate::world::FinishOnUnwind(&shared);
                let _pass = scope
                    .spawn(|| super::passes::modern_passes(input, &shared, &wake, Instant::now(), None, foreground()));
                panic!("frontend loop panicked");
            })
        }));
        assert!(outcome.is_err());
        Ok(())
    })
    .unwrap();
    assert_eq!(
        std::fs::read(profile.join("save.openosaka")).unwrap(),
        fixture_image("ending-profile"),
        "the seeded primary is untouched"
    );
}
