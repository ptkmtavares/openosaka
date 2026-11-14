//! The visual layer across animation boundaries: koshi's shift, the boundary of a repeated clip, the hair anchors, the
//! smoothed cloth and the first walk.

use super::*;

/// A repeated clip (`A, A` with or without a blend marker) is a visible source discontinuity: the controller
/// retires the first run (current -> none) and `set` restarts the object, so `PoseBoundary` changes at the restart
/// and the layer sees a Boundary. Read-only observation of the controller: nothing in the simulation is altered.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn a_repeated_clip_is_seen_as_a_boundary_with_and_without_a_blend_marker() {
    use openosaka_sim::{
        action::Command,
        registry::{ENTRIES, Kind},
    };
    let assets = real_assets();
    let entry = ENTRIES.iter().position(|e| matches!(e.kind, Kind::Clip { .. })).expect("a clip entry");
    for blend in [false, true] {
        let pointer = super::input::CameraPointer::default();
        super::build::with_world::<_, crate::WorldError>(real_spec(&assets, &pointer, true), |input| {
            let mut world = input.build()?;
            world.sim.set_scripted_only(true);
            let name = ENTRIES[entry].action;
            let play = vec!["300t".to_string()];
            assert!(world.sim.push_command(&Command { name, params: play.clone() }));
            if blend {
                assert!(world.sim.push_command(&Command { name: "blend", params: vec!["0".into(), "30".into()] }));
            }
            assert!(world.sim.push_command(&Command { name, params: play }));
            let (mut starts, mut restart_boundary, mut gap) = (0, false, false);
            for _ in 0..600 {
                let before = super::transition::PoseBoundary::read(&world.sim);
                world.pass(1, false)?;
                let c = world.sim.controller();
                if c.state() == 0 {
                    gap = true;
                }
                if c.state() != 0 && c.current() == Some(entry) && (starts == 0 || gap) {
                    starts += 1;
                    if starts == 2 {
                        restart_boundary = before != super::transition::PoseBoundary::read(&world.sim);
                        break;
                    }
                    gap = false;
                }
            }
            assert_eq!(starts, 2, "blend {blend}: the clip must start twice");
            assert!(restart_boundary, "blend {blend}: the restart of the same clip must change PoseBoundary");
            Ok(())
        })
        .unwrap();
    }
}

/// F5: a handoff (or teleport) step is one-shot; the next boundary must not read its negative as a second
/// counter-move.
#[test]
fn koshi_shift_does_not_remember_a_one_shot_step_as_steady_motion() {
    use super::{transition::KoshiShift, visual::VisualEvent};
    let mut shift = KoshiShift::new([0.0; 3], [0.0; 3]);
    shift.advance(&[-50.0, 0.0, 0.0], &[50.0, 0.0, 0.0], VisualEvent::Boundary);
    assert_eq!(shift.offset[0], 50.0, "the handoff is followed");
    shift.advance(&[-50.0, 0.0, 0.0], &[50.0, 0.0, 0.0], VisualEvent::Boundary);
    assert_eq!(shift.offset[0], 50.0, "a following boundary without motion must not undo it");
    // Reset (teleport): koshi +100 and the instance -100 in one update, then a still boundary.
    let mut shift = KoshiShift::new([0.0; 3], [0.0; 3]);
    shift.advance(&[100.0, 0.0, 0.0], &[-100.0, 0.0, 0.0], VisualEvent::Reset);
    shift.advance(&[100.0, 0.0, 0.0], &[-100.0, 0.0, 0.0], VisualEvent::Boundary);
    assert_eq!(shift.offset, [0.0; 3], "the reset step was counted as a handoff by the next boundary");
}

/// The instance stopping while koshi's counter-move stops with it, inside a running blend, is an exchange between the
/// two, not a velocity change of the blended channel.
#[test]
fn koshi_shift_follows_an_exchange_with_the_instance_inside_a_blend() {
    use super::{transition::KoshiShift, visual::VisualEvent};
    let mut shift = KoshiShift::new([0.0; 3], [0.0; 3]);
    for k in 1..=3 {
        shift.advance(&[-2.25 * k as f32, 0.0, 0.0], &[2.25 * k as f32, 0.0, 0.0], VisualEvent::Continue);
    }
    // The start of the counter-move is the first exchange; the steady motion after it adds nothing.
    assert!((shift.offset[0] - 2.25).abs() < 1e-5, "{:?}", shift.offset);
    shift.advance(&[-6.75, 0.0, 0.0], &[6.75, 0.0, 0.0], VisualEvent::Continue);
    assert!(shift.offset[0].abs() < 1e-5, "the stop was read as koshi's own velocity change: {:?}", shift.offset);
}

/// A relocation of room size (the instance steps by hundreds of units, with koshi's pop cancelling it as at a door or adding to
/// it as into the bed) is recognised so that every bone is cut; a walk arrival's instance step (3 to 125 units in natural
/// play) and a koshi pop with the instance in place are not. A smaller relocation (a koshi pop with an instance move of 60
/// units that does not cancel it) is still followed by koshi's channel alone, as before.
#[test]
fn a_relocation_is_told_from_a_pose_pop_and_a_handoff() {
    use super::{transition::KoshiShift, visual::VisualEvent};
    let shift = KoshiShift::new([0.0; 3], [0.0; 3]);
    assert!(shift.instance_leaps(&[-210.0, 0.0, 313.0]), "into the bed or through a door");
    assert!(!shift.instance_leaps(&[0.0; 3]), "a pose pop with the instance in place stays a blend");
    assert!(!shift.instance_leaps(&[3.0, 0.0, 0.0]), "a walk arrival's handoff stays a blend");
    assert!(!shift.instance_leaps(&[96.0, 0.0, 0.0]), "the largest natural handoff (a TV chair) stays a blend");
    let mut steady = KoshiShift::new([0.0; 3], [0.0; 3]);
    steady.advance(&[0.0; 3], &[1.6, 0.0, 0.0], VisualEvent::Continue);
    steady.advance(&[0.0; 3], &[3.2, 0.0, 0.0], VisualEvent::Continue);
    assert!(!steady.instance_leaps(&[4.8, 0.0, 0.0]), "a steady walking step is not an instance leap");
    let mut moved = KoshiShift::new([0.0; 3], [0.0; 3]);
    moved.advance(&[80.0, 0.0, -20.0], &[0.0, 0.0, 60.0], VisualEvent::Boundary);
    assert_eq!(moved.offset, [-80.0, 0.0, 20.0]);
}

/// The gameplay instance translation passes through unblended and is kept out of koshi's blended frame: a stop of
/// the instance leaves nothing in the residual (blending in a frame that includes it carried its velocity on for
/// ~20 units), while a handoff (instance +D, koshi world -D) stays continuous in the composite.
#[test]
fn koshi_blend_frame_ignores_instance_stop_and_follows_handoff() {
    use super::{
        transition::KoshiShift,
        visual::{VisualEvent, VisualNode},
    };
    let pose = |x: f32| [x, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    // `include_instance`: the control that blends the composite (koshi + instance) as one channel.
    let run = |include_instance: bool, handoff: bool| {
        let mut instance = 0.0_f32;
        let mut shift = KoshiShift::new([0.0; 3], [0.0; 3]);
        let mut node = VisualNode::new(pose(0.0));
        let (mut worst_stop, mut worst_step, mut previous) = (0.0_f32, 0.0_f32, 0.0_f32);
        for update in 1..=120 {
            // The instance runs at 5 units/update, stops at update 40 (a boundary), and hands off at update 80.
            let mut event = VisualEvent::Continue;
            let mut koshi = 0.0_f32;
            if update < 40 {
                instance += 5.0;
            }
            if update == 40 {
                event = VisualEvent::Boundary;
            }
            if update >= 80 && handoff {
                koshi = -50.0;
            }
            if update == 80 && handoff {
                event = VisualEvent::Boundary;
                instance += 50.0;
            }
            shift.advance(&[koshi, 0.0, 0.0], &[instance, 0.0, 0.0], event);
            let channel = if include_instance { koshi + instance } else { koshi + shift.offset[0] };
            let presented = node.update(&pose(channel), true, event, 16.667).scalars[0];
            // World position the renderer builds: the blended channel, plus the instance when it is not in it.
            let composite = if include_instance { presented } else { presented - shift.offset[0] + instance };
            if (40..70).contains(&update) {
                worst_stop = worst_stop.max((composite - instance).abs());
            }
            if update >= 80 {
                worst_step = worst_step.max((composite - previous).abs());
            }
            previous = composite;
        }
        (worst_stop, worst_step)
    };
    let (glide, _) = run(true, false);
    assert!(glide > 5.0, "the control (instance in the blended frame) must glide, got {glide}");
    let (stop, _) = run(false, false);
    assert!(stop < 0.01, "composite strayed {stop} units from the instance after its stop");
    let (_, step) = run(false, true);
    assert!(step < 0.01, "handoff moved the composite by {step} units");
}

/// Hair-tip flicker: the smoother's Boundary window must not clear the seven hair-anchor override roots. Real
/// world through the stand->none->walk boundary near update 1047 (seed 1791895437): every update after the
/// first consumes all seven roots with their solver override still installed.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn smooth_transitions_keep_hair_anchor_overrides_through_a_boundary() {
    let assets = real_assets();
    let pointer = super::input::CameraPointer::default();
    super::build::with_world::<_, crate::WorldError>(real_spec(&assets, &pointer, true), |input| {
        let mut world = input.build()?;
        let mut boundaries = 0;
        let mut last = None;
        for update in 1..=1100_u64 {
            world.pass(1, false)?;
            let c = world.sim.controller();
            let now = (c.current(), c.pending(), c.state(), c.blending());
            if update > 1 && last != Some(now) {
                boundaries += 1;
            }
            last = Some(now);
            if update > 1 {
                assert_eq!(
                    world.scene.hair_override_at_consume(),
                    [true; 7],
                    "update {update}: a hair root lost its override"
                );
            }
        }
        assert!(boundaries > 0, "the window must contain a natural animation boundary");
        Ok(())
    })
    .unwrap();
}

/// A body that pops is re-seeded under, and a body that the presentation glides is carried through, the 3-unit baseline step.
/// Smooth off: loose cloth is re-seeded at the snap ticks (max loose step >= 3, Original). Smooth on: the dress is carried (no
/// cloth-only pop): at each authoritative snap tick the loose cloth moves no more than the presented pins glide plus 1 unit
/// (tick 5410 is a body relocation too, but not a real teleport: it blends as before).
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn smoothed_cloth_is_carried_through_a_baseline_step_not_reseeded() {
    let assets = real_assets();
    const SNAPS: [u64; 7] = [749, 1048, 2248, 3176, 3757, 5410, 5968];
    for smooth in [false, true] {
        let pointer = super::input::CameraPointer::default();
        let mut spec = real_spec(&assets, &pointer, smooth);
        spec.world_seconds = Some(43200.0);
        let steps = super::build::with_world::<_, crate::WorldError>(spec, |input| {
            let mut world = input.build()?;
            let states = |world: &super::autonomous::Autonomous<'_>| -> Vec<([f32; 3], bool)> {
                world
                    .scene
                    .cloth_states()
                    .flat_map(|(points, mask)| points.iter().zip(mask).map(|(p, l)| (*p, *l)).collect::<Vec<_>>())
                    .collect()
            };
            let mut before = states(&world);
            let mut steps = Vec::new();
            for update in 1..=5968_u64 {
                world.pass(1, false)?;
                let after = states(&world);
                if SNAPS.contains(&update) {
                    let max_step = |loose: bool| {
                        before
                            .iter()
                            .zip(&after)
                            .filter(|(a, _)| a.1 == loose)
                            .map(|(a, b)| {
                                ((a.0[0] - b.0[0]).powi(2) + (a.0[1] - b.0[1]).powi(2) + (a.0[2] - b.0[2]).powi(2))
                                    .sqrt()
                            })
                            .fold(0.0_f32, f32::max)
                    };
                    steps.push((update, max_step(true), max_step(false)));
                }
                before = after;
            }
            Ok(steps)
        })
        .unwrap();
        for (update, loose, pins) in steps {
            if !smooth {
                if [749, 3757, 5968].contains(&update) {
                    assert!(loose >= 3.0, "off: loose step at {update} is {loose}");
                }
            } else if [1048, 2248, 3176, 5410].contains(&update) {
                assert!(loose <= pins + 1.0, "on: loose step {loose} at {update} exceeds pin glide {pins} + 1");
            }
        }
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn first_walk_does_not_extrapolate_constructor_placement_as_motion() {
    use openosaka_core::math::{bind_matrix, inverse, multiply};
    let assets = real_assets();
    let run = |smooth| {
        let pointer = super::input::CameraPointer::default();
        super::build::with_world::<_, crate::WorldError>(real_spec(&assets, &pointer, smooth), |input| {
            let source = input.assets;
            let mut world = input.build()?;
            let mut positions = Vec::new();
            for _ in 0..11 {
                world.pass(1, false)?;
                let shown = super::passes::snapshot(&mut world)?;
                let scene = &shown.scene;
                let (draw, slot, bone) = scene
                    .draws
                    .iter()
                    .find_map(|draw| {
                        (source.assets[draw.asset_index].name == "OSAKA")
                            .then(|| {
                                source.assets[draw.asset_index].material_bones[draw.material_index]
                                    .iter()
                                    .enumerate()
                                    .find_map(|(slot, bone)| {
                                        let node = &source.assets[bone.asset].model.transforms[bone.transform];
                                        (node.name == "koshi").then_some((draw, slot, node))
                                    })
                            })
                            .flatten()
                    })
                    .expect("the visible actor must contain koshi");
                let rows = scene.palette_rows[draw.palette_rows.start + slot];
                let mut palette = [0.0; 16];
                for column in 0..4 {
                    for row in 0..3 {
                        palette[column * 4 + row] = rows[row][column];
                    }
                }
                palette[15] = 1.0;
                let global = multiply(
                    &inverse(&bind_matrix(bone.bind_tail.as_ref().unwrap()))?,
                    &multiply(&palette, &inverse(&scene.camera.view)?),
                );
                positions.push([global[12], global[13], global[14]]);
            }
            Ok(positions)
        })
        .unwrap()
    };
    let distance = |a: [f32; 3], b: [f32; 3]| a.into_iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum::<f32>().sqrt();
    let source = run(false);
    let presented = run(true);
    let travel: f32 = source.windows(2).map(|pair| distance(pair[0], pair[1])).sum();
    let deviation =
        source.iter().zip(&presented).map(|(&source, &presented)| distance(source, presented)).fold(0.0, f32::max);
    assert!(
        deviation <= travel,
        "initial blend launched koshi: deviation {deviation}, whole-window source travel {travel}"
    );
}

/// A koshi pop larger than any place in the room, with the instance in place, is the clip putting the body somewhere else (the
/// teleporter clip leaves for the sky and `doorIn00` brings it back: 2993 units). Only a real teleport is tested for it (the
/// layer cuts there, see `a_teleporter_use_is_cut_for_every_bone`); a pop inside the room (770 units in the forced matrix)
/// is not it and stays a blend.
#[test]
fn a_koshi_pop_that_leaves_the_room_is_told_from_one_inside_it() {
    use super::transition::KoshiShift;
    let shift = KoshiShift::new([2003.0, 2072.0, 69.0], [0.0; 3]);
    assert!(shift.leaves_the_room(&[-210.0, 72.0, 316.0]));
    let shift = KoshiShift::new([0.0; 3], [0.0; 3]);
    assert!(!shift.leaves_the_room(&[770.0, 0.0, 0.0]));
}
