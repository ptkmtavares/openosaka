//! Secondary physics (hair and dress) on the real assets: what it may and may not change, and its independence of how the
//! callbacks are grouped into passes.

use super::*;

fn secondary_spec<'a>(
    assets: &'a RealAssets,
    pointer: &'a super::input::CameraPointer,
    secondary: bool,
) -> super::build::WorldSpec<'a> {
    let mut spec = real_spec(assets, pointer, true);
    spec.visual.secondary_physics = secondary;
    spec
}

/// Secondary physics: the collider world builds from the real scene (every bone and room mesh exists), never moves a
/// pin (pin positions are bit-identical to the off run), never touches authoritative state, and loose cloth over
/// the floor footprint never ends a tick below it.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn secondary_physics_keeps_pins_exact_and_authoritative_state_untouched() {
    let assets = real_assets();
    let run = |secondary: bool| {
        let pointer = super::input::CameraPointer::default();
        super::build::with_world::<_, crate::WorldError>(secondary_spec(&assets, &pointer, secondary), |input| {
            let mut world = input.build()?;
            let mut states = Vec::new();
            let mut pins = Vec::new();
            let mut lowest = f32::INFINITY;
            for update in 1..=700_u64 {
                world.pass(1, update % 100 == 0)?;
                if update % 100 == 0 {
                    states.push(world.presentation_state.clone().unwrap());
                }
                for (points, loose) in world.scene.cloth_states() {
                    for (point, _) in points.iter().zip(loose).filter(|(_, loose)| !**loose) {
                        pins.extend(point.map(f32::to_bits));
                    }
                    for (point, _) in points.iter().zip(loose).filter(|(_, loose)| **loose) {
                        if point[0].abs() < 4.0 && point[2].abs() < 4.0 {
                            lowest = lowest.min(point[1]);
                        }
                    }
                }
            }
            Ok((states, pins, lowest, world.scene.secondary_stats()))
        })
        .unwrap()
    };
    let (off_states, off_pins, _, off_stats) = run(false);
    let (on_states, on_pins, on_lowest, on_stats) = run(true);
    assert_eq!(off_stats, None);
    assert!(on_stats.is_some(), "secondary physics on must build the world");
    assert_eq!(on_states, off_states, "secondary physics changed authoritative simulation state");
    assert!(on_pins == off_pins, "a contact moved a pin");
    assert!(on_lowest >= -1e-4, "a loose point over the floor footprint ended a tick below it: y {on_lowest}");
    assert!(on_stats.unwrap().pushed > 0, "the window must exercise a push-out");
}

/// Secondary physics on the real assets: `on` leaves the authoritative state and every cloth pin identical (nothing
/// reads the hair or the dress back) and changes the hair and the dress themselves.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn secondary_physics_changes_only_the_hair_and_the_dress() {
    let assets = real_assets();
    let run = |secondary: bool| {
        let pointer = super::input::CameraPointer::default();
        let mut spec = real_spec(&assets, &pointer, true);
        spec.world_seconds = Some(43200.0);
        spec.visual.secondary_physics = secondary;
        super::build::with_world::<_, crate::WorldError>(spec, |input| {
            let mut world = input.build()?;
            let (mut trace, mut pins, mut states) = (Vec::new(), Vec::new(), Vec::new());
            for update in 1..=1500_u64 {
                world.pass(1, update % 100 == 0)?;
                trace.push(world.scene.secondary_digest());
                if update % 100 == 0 {
                    states.push(world.presentation_state.clone().unwrap());
                }
                for (points, loose) in world.scene.cloth_states() {
                    pins.extend(
                        points
                            .iter()
                            .zip(loose)
                            .filter(|(_, loose)| !**loose)
                            .flat_map(|(point, _)| point.map(f32::to_bits)),
                    );
                }
            }
            Ok((trace, pins, states, world.scene.secondary_stats()))
        })
        .unwrap()
    };
    let (off, off_pins, off_states, off_stats) = run(false);
    let (on, on_pins, on_states, on_stats) = run(true);
    assert_eq!(off_stats, None, "the original solvers must never count a modern contact");
    assert!(on_stats.is_some());
    assert_eq!(on_states, off_states, "the modern physics changed authoritative state");
    assert!(on_pins == off_pins, "the modern physics moved a cloth pin");
    assert!(on.iter().zip(&off).any(|(a, b)| a[0] != b[0]), "the modern hair never differed from the original");
    assert!(on.iter().zip(&off).any(|(a, b)| a[1..] != b[1..]), "the modern dress never differed from the original");
}

/// With secondary physics on, a pass of several callbacks presents its last callback: the shown cloth bytes equal those of
/// the same number of single-callback passes, and stay the solver's own allocation.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn secondary_physics_catch_up_keeps_the_shown_cloth_frame_and_allocation() {
    let assets = real_assets();
    let shown_after = |schedule: &[f32]| {
        let pointer = super::input::CameraPointer::default();
        super::build::with_world::<_, crate::WorldError>(secondary_spec(&assets, &pointer, true), |input| {
            let mut world = input.build()?;
            let mut callbacks = 0;
            let mut engine = openosaka_sim::scheduler::EnginePass::default();
            for &elapsed in schedule {
                callbacks = world.pass(engine.run(elapsed, openosaka_sim::scheduler::INTERVAL_MS), false)?;
            }
            let presentation = world.presentation.as_ref().unwrap();
            let shown: Vec<Vec<u8>> =
                presentation.cloths.iter().map(|cloth| cloth.output_vertices().to_vec()).collect();
            let same_allocation = presentation
                .cloths
                .iter()
                .zip(world.scene.cloth_outputs())
                .all(|(shown, solver)| shown.output_vertices().as_ptr() == solver.as_ptr());
            Ok((callbacks, shown, same_allocation))
        })
        .unwrap()
    };
    let (_, canonical, _) = shown_after(&[openosaka_sim::scheduler::INTERVAL_MS; 43]);
    let mut grouped = vec![openosaka_sim::scheduler::INTERVAL_MS; 40];
    grouped.push(55.0);
    let (callbacks, shown, same_allocation) = shown_after(&grouped);
    assert!(callbacks > 1);
    assert_eq!(shown, canonical, "the grouped pass did not present its last callback");
    assert!(same_allocation, "catch-up callbacks reallocated the shown cloth");
}

/// Secondary digests (Hair/force, then each cloth) keyed by `sim.updates()` after every pass of `schedule`.
fn secondary_trace(
    pacing: openosaka_config::Pacing,
    ticks: u64,
    schedule: &[f32],
) -> std::collections::BTreeMap<u64, Vec<u64>> {
    secondary_trace_with(pacing, ticks, schedule, false)
}

/// `secondary` turns on `secondary_physics` (a natural run, world seconds 43200).
fn secondary_trace_with(
    pacing: openosaka_config::Pacing,
    ticks: u64,
    schedule: &[f32],
    secondary: bool,
) -> std::collections::BTreeMap<u64, Vec<u64>> {
    let assets = real_assets();
    let pointer = super::input::CameraPointer::default();
    let mut spec = real_spec(&assets, &pointer, true);
    spec.pacing = pacing;
    if secondary {
        spec.world_seconds = Some(43200.0);
        spec.visual.secondary_physics = true;
    }
    super::build::with_world::<_, crate::WorldError>(spec, |input| {
        let mut world = input.build()?;
        let mut trace = std::collections::BTreeMap::new();
        let mut pass = 0;
        let mut engine = openosaka_sim::scheduler::EnginePass::default();
        while world.sim.updates() < ticks {
            world.pass(engine.run(schedule[pass % schedule.len()], openosaka_sim::scheduler::INTERVAL_MS), false)?;
            pass += 1;
            trace.insert(world.sim.updates(), world.scene.secondary_digest());
        }
        Ok(trace)
    })
    .unwrap()
}

const GROUPINGS: [&[f32]; 3] = [&[33.4], &[50.1], &[16.0, 17.0, 17.0]];

/// Modern pacing: Hair, force and every cloth are bit-identical at each logical tick to the exact-interval
/// single-callback run, whatever the grouping or millisecond rounding.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn modern_secondary_state_is_independent_of_pass_grouping() {
    let canonical = secondary_trace(openosaka_config::Pacing::Modern, 610, &[openosaka_sim::scheduler::INTERVAL_MS]);
    for schedule in GROUPINGS {
        let grouped = secondary_trace(openosaka_config::Pacing::Modern, 600, schedule);
        assert!(
            schedule[0] < 20.0 || grouped.len() < canonical.len() * 3 / 4,
            "{schedule:?} must actually group callbacks"
        );
        for (updates, digest) in &grouped {
            assert_eq!(digest, &canonical[updates], "{schedule:?} at update {updates}");
        }
    }
}

/// The same Modern grouping contract with the secondary physics on, through the first walk and the hands-up
/// window: the modern solver must not make the secondary state depend on callback grouping.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn modern_secondary_state_with_secondary_physics_is_independent_of_pass_grouping() {
    let canonical =
        secondary_trace_with(openosaka_config::Pacing::Modern, 1410, &[openosaka_sim::scheduler::INTERVAL_MS], true);
    for schedule in GROUPINGS {
        let grouped = secondary_trace_with(openosaka_config::Pacing::Modern, 1400, schedule, true);
        for (updates, digest) in &grouped {
            assert_eq!(digest, &canonical[updates], "{schedule:?} at update {updates}");
        }
    }
}

/// Original pacing keeps today's per-pass contract: exact-interval passes match the canonical run, while a
/// catch-up pass (cloth once per pass with the pass's elapsed time, force shared with catch-up Hair) does not.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn original_pacing_keeps_the_per_pass_secondary_contract() {
    let canonical = secondary_trace(openosaka_config::Pacing::Modern, 600, &[openosaka_sim::scheduler::INTERVAL_MS]);
    assert_eq!(
        secondary_trace(openosaka_config::Pacing::Original, 600, &[openosaka_sim::scheduler::INTERVAL_MS]),
        canonical
    );
    let grouped = secondary_trace(openosaka_config::Pacing::Original, 600, &[50.1]);
    assert!(grouped.iter().any(|(updates, digest)| digest != &canonical[updates]));
}

/// Callbacks before the last of a Modern pass advance state only: the shown frame's cloth bytes are the last
/// callback's canonical bytes and stay the solver's own allocation (no copy-on-write).
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn modern_catch_up_keeps_the_shown_cloth_frame_and_allocation() {
    let assets = real_assets();
    let shown_after = |schedule: &[f32]| {
        let pointer = super::input::CameraPointer::default();
        super::build::with_world::<_, crate::WorldError>(real_spec(&assets, &pointer, true), |input| {
            let mut world = input.build()?;
            let mut callbacks = 0;
            let mut engine = openosaka_sim::scheduler::EnginePass::default();
            for &elapsed in schedule {
                callbacks = world.pass(engine.run(elapsed, openosaka_sim::scheduler::INTERVAL_MS), false)?;
            }
            let presentation = world.presentation.as_ref().unwrap();
            assert!(!presentation.cloths.is_empty());
            let shown: Vec<Vec<u8>> =
                presentation.cloths.iter().map(|cloth| cloth.output_vertices().to_vec()).collect();
            let same_allocation = presentation
                .cloths
                .iter()
                .zip(world.scene.cloth_outputs())
                .all(|(shown, solver)| shown.output_vertices().as_ptr() == solver.as_ptr());
            Ok((callbacks, shown, same_allocation))
        })
        .unwrap()
    };
    let (_, canonical, _) = shown_after(&[openosaka_sim::scheduler::INTERVAL_MS; 43]);
    let mut grouped = vec![openosaka_sim::scheduler::INTERVAL_MS; 40];
    grouped.push(55.0);
    let (callbacks, shown, same_allocation) = shown_after(&grouped);
    assert!(callbacks > 1);
    assert_eq!(shown, canonical, "the grouped pass did not present its last callback");
    assert!(same_allocation, "catch-up callbacks reallocated the shown cloth");
}
