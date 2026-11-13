//! Presentation physics seen through the session driver: what the player sees of the dress and the hair.
//! Each test compares a run with the modern presentation on against the same run with it off (the simulation is
//! identical, only the garment differs), so the assertions are relative to the original behavior, never frozen numbers.
use openosaka_config::VisualOptions;
use openosaka_content::ContentStore;
#[cfg(feature = "modern-visuals")]
use openosaka_runtime::session::Needs;
#[cfg(feature = "modern-physics")]
use openosaka_runtime::session::Timing;
use openosaka_runtime::session::{Command, Session, SessionConfig, SessionError};

use crate::common::base_content;

fn content() -> ContentStore {
    ContentStore::open(base_content()).expect("open the base content")
}

/// Seed of the runs below; the scripted actions do not depend on it, the natural ones do.
const SEED: u32 = 7;

#[cfg(feature = "modern-physics")]
fn clip(name: &str, duration_ms: u32) -> Command {
    Command::PlayClip { clip: name.into(), duration_ms, timing: Timing::Next }
}

/// `reach.cloth` after every tick of a run that starts with `setup` commands.
fn cloth_reach(visual: VisualOptions, setup: &[Command], ticks: u32) -> Vec<f32> {
    let mut config = SessionConfig::new(SEED);
    config.visual = visual;
    Session::with(&content(), &config, |session: &mut Session<'_>| -> Result<Vec<f32>, SessionError> {
        for command in setup {
            session.command(command.clone()).expect("setup command");
        }
        let mut reach = Vec::new();
        for _ in 0..ticks {
            session.step(1)?;
            reach.push(session.state().reach.cloth);
        }
        Ok(reach)
    })
    .expect("the session runs")
}

/// The default presentation with the secondary physics switched `on` or off; everything else stays at the shipped default.
#[cfg(feature = "modern-physics")]
fn default_with_secondary(on: bool) -> VisualOptions {
    VisualOptions { secondary_physics: on, ..VisualOptions::default() }
}

/// After sleeping and getting up, the dress hangs from the body again: the collider world must not leave loose points
/// inside the bed (reach 77 against 47 with the old thin-sheet room meshes, from `sleepOut` on, for the rest of the run).
#[cfg(feature = "modern-physics")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn dress_follows_the_body_after_getting_up_from_the_bed() {
    let setup = [
        Command::SetAutonomy(false),
        clip("stand", 600),
        clip("sleepIn", 4000),
        clip("sleep", 20000),
        clip("sleepOut", 4000),
        clip("stand", 20000),
    ];
    let ticks = 3000;
    let original = cloth_reach(default_with_secondary(false), &setup, ticks);
    let modern = cloth_reach(default_with_secondary(true), &setup, ticks);
    // `sleepOut` starts around tick 1476 and she stands from 1716; judge the standing part.
    let worst = (1800..ticks as usize).map(|tick| modern[tick] - original[tick]).fold(f32::MIN, f32::max);
    assert!(worst < 10.0, "the dress stays {worst:.1} units more stretched than the original's after standing up");
}

/// The modern presentation with only the transition smoothing on (no secondary physics), against the original presentation.
#[cfg(feature = "modern-visuals")]
fn smoothing_only() -> VisualOptions {
    VisualOptions { smooth_transitions: true, ..VisualOptions::original() }
}

/// With the light saber owned and its needs set, the first natural run uses it: `wait→lightSaber02` starts a run of
/// source pose snaps and `lightSaber02→walk` ends it. The smoothed body glides through them and the dress must glide
/// with it (reach 158 against 43 before the fix: a long pink ribbon left behind in the room).
#[cfg(feature = "modern-visuals")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn dress_follows_the_smoothed_body_through_the_light_saber_transitions() {
    let setup = [Command::GrantItem("lightSaber".into()), Command::SetNeeds(Needs { f50: 50.0, f54: 10.0, f58: 80.0 })];
    let ticks = 5200;
    let original = cloth_reach(VisualOptions::original(), &setup, ticks);
    let smoothed = cloth_reach(smoothing_only(), &setup, ticks);
    let (tick, worst) = (0..ticks as usize)
        .map(|tick| (tick, smoothed[tick] - original[tick]))
        .fold((0, f32::MIN), |best, now| if now.1 > best.1 { now } else { best });
    assert!(worst < 15.0, "tick {tick}: the smoothed dress is {worst:.1} units more stretched than the original's");
    // The run really contains the saber: the original dress is calm there, so the comparison above is not vacuous.
    assert!(original.iter().cloned().fold(0.0, f32::max) < 60.0);
}

/// Runs the first natural light saber stretch of seed 7 (the saber owned, needs set) with `visual`, calling `look` with
/// the session after every tick from `from` on, until `until`.
#[cfg(feature = "modern-visuals")]
fn light_saber_run(
    visual: VisualOptions,
    from: u32,
    until: u32,
    mut look: impl FnMut(&mut Session<'_>) -> Result<(), SessionError>,
) {
    let mut config = SessionConfig::new(SEED);
    config.visual = visual;
    Session::with(&content(), &config, |session: &mut Session<'_>| -> Result<(), SessionError> {
        session.command(Command::GrantItem("lightSaber".into())).expect("grant");
        session.command(Command::SetNeeds(Needs { f50: 50.0, f54: 10.0, f58: 80.0 })).expect("needs");
        for tick in 0..until {
            session.step(1)?;
            if tick >= from {
                look(session)?;
            }
        }
        Ok(())
    })
    .expect("the session runs");
}

/// The summary names every garment piece and the collider world's counters, and agrees with `WorldState::reach`.
#[cfg(feature = "modern-physics")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn physics_summary_reports_the_pieces_and_the_secondary_counters() {
    let cycle = [
        Command::SetAutonomy(false),
        clip("stand", 600),
        clip("sleepIn", 4000),
        clip("sleep", 20000),
        clip("sleepOut", 4000),
        clip("stand", 20000),
    ];
    for secondary in [true, false] {
        let mut config = SessionConfig::new(SEED);
        config.visual = default_with_secondary(secondary);
        Session::with(&content(), &config, |session: &mut Session<'_>| -> Result<(), SessionError> {
            for command in &cycle {
                session.command(command.clone()).expect("command");
            }
            session.step(1900)?;
            let physics = session.physics();
            assert!(physics.cloth.iter().any(|piece| piece.pinned > 0 && piece.loose > 0), "no garment piece");
            assert_eq!(physics.cloth_reach(), session.state().reach.cloth);
            match physics.secondary {
                Some(stats) => {
                    assert!(secondary, "counters reported while off");
                    assert!(stats.pushed > 0 && stats.updates > 0, "the bed cycle touched nothing: {stats:?}");
                }
                None => assert!(!secondary, "secondary physics on but no counters"),
            }
            Ok(())
        })
        .expect("the session runs");
    }
}

/// Consecutive `frame()` calls chain through `previous`, so the interpolation the window runs over them can be driven
/// headless: the plan exists for almost every pair, reproduces both ends, and the blended cloth keeps its size.
#[cfg(feature = "modern-visuals")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn session_frames_chain_and_blend_through_a_transition() {
    use openosaka_scene::scene::BlendPlan;

    let (mut pairs, mut planned) = (0, 0);
    light_saber_run(VisualOptions::default(), 3850, 3900, |session| {
        let frame = session.frame()?;
        let Some(previous) = frame.previous.as_ref() else {
            assert_eq!(pairs, 0, "only the first frame has no predecessor");
            return Ok(());
        };
        assert_eq!(previous.updates + 1, frame.updates);
        pairs += 1;
        if let Some(plan) = BlendPlan::new(&previous.scene, &frame.scene) {
            planned += 1;
            let mut mixed = frame.scene.clone();
            plan.apply(&previous.scene, &frame.scene, 0.0, &mut mixed);
            assert_eq!(mixed.palette_rows, previous.scene.palette_rows);
            plan.apply(&previous.scene, &frame.scene, 1.0, &mut mixed);
            assert_eq!(mixed.palette_rows, frame.scene.palette_rows);
            plan.apply(&previous.scene, &frame.scene, 0.5, &mut mixed);
            assert!(
                mixed
                    .cloths
                    .iter()
                    .zip(&frame.scene.cloths)
                    .all(|(a, b)| a.output_vertices().len() == b.output_vertices().len())
            );
        }
        Ok(())
    });
    assert!(pairs >= 45, "{pairs} chained frames");
    assert!(planned * 10 >= pairs * 9, "{planned} of {pairs} pairs blend");
}

/// The presented body is the authoritative one without smoothing and glides away from it at a boundary with it.
#[cfg(feature = "modern-visuals")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn body_deviation_is_zero_unsmoothed_and_shows_at_a_boundary() {
    let mut off = 0.0_f32;
    light_saber_run(VisualOptions::original(), 3850, 3900, |session| {
        off = off.max(session.physics().body.max);
        Ok(())
    });
    assert_eq!(off, 0.0);
    let mut on = 0.0_f32;
    light_saber_run(smoothing_only(), 3850, 3900, |session| {
        on = on.max(session.physics().body.max);
        Ok(())
    });
    assert!(on > 0.0, "the smoothed body never differed from the authoritative one");
}

/// Limits of the presented body's distance from the authoritative one (world units; the body is 147 tall) after a
/// controller blend into `walk`: a glide of the authoritative pose that is smooth, however fast it ends.
#[cfg(feature = "modern-visuals")]
const BODY_MEAN_LIMIT: f32 = 6.0;
#[cfg(feature = "modern-visuals")]
const BODY_MAX_LIMIT: f32 = 20.0;

/// `lightSaber02→walk` of seed 7 (updates 3884-3900): the presented body stays near the authoritative one. The
/// authoritative pose of the second `lightSaber02` used to alternate between two poses every update (a clip started on
/// `continue` instead of `last`, the token the original pushes), so the smoothed body was up to 92 units (mean 50)
/// from it here. The wait before it is left out: the gameplay moves the actor 38 units there and the layer glides it.
#[cfg(feature = "modern-visuals")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn smoothed_body_stays_near_the_authoritative_pose_after_the_light_saber_blend() {
    let (mut mean, mut max) = (0.0_f32, 0.0_f32);
    light_saber_run(smoothing_only(), 3884, 3900, |session| {
        let body = session.physics().body;
        mean = mean.max(body.mean);
        max = max.max(body.max);
        Ok(())
    });
    assert!(mean < BODY_MEAN_LIMIT && max < BODY_MAX_LIMIT, "presented body strayed: mean {mean:.1}, max {max:.1}");
}
