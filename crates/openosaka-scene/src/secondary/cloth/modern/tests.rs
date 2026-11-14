use super::super::tests::update_without_contacts;
use super::*;
use crate::scene::colliders::{ColliderWorld, GarmentCost};
use crate::secondary::fixtures::{cloth_fixture, far_parents, identity_with_x, vertex, vertex_bytes, words};
use crate::secondary::helpers::source_colliders;

/// The skirt of the modern dress is driven by the pinned points' motion; a glide of the presented body (20 units in
/// one update, of which the loose points are carried along with all but what the cloth follows itself) must not kick
/// it harder than a run does.
#[test]
fn a_glide_of_the_presented_body_does_not_kick_the_skirt() {
    let rows =
        [vertex([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 0, 0]), vertex([1.0, 0.0, 0.0], [0.5, 0.5, 0.0], [0, 1, 0])];
    let bytes = vertex_bytes(&rows);
    let descriptor = words(&[1, 0xffff_ffff, 0xffff_ffff]);
    let (geometry, mut material) = cloth_fixture(&bytes, &descriptor);
    material.bone_names = vec!["koshi".into(), "DynamicsBone".into()];
    let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
    cloth.previous_baseline[0] = [0.0; 3];
    cloth.current_baseline[0] = [20.0, 0.0, 0.0];
    let mut worst = 0.0_f32;
    for _ in 0..200 {
        worst = worst.max(math::length(cloth.advance_swing()));
        cloth.previous_baseline[0] = cloth.current_baseline[0];
    }
    assert!(worst > 0.1, "a glide drives the skirt: {worst}");
    let limit = ClothProfile::skirt().swing.unwrap().limit;
    assert!(worst <= 2.0 * limit, "a 20 unit glide kicked the skirt {worst} units in one update");
    assert!(math::length(cloth.modern.swing.offset) < 0.05, "and it settles: {:?}", cloth.modern.swing.offset);
}

/// The skirt answers to the body's travel along the floor: a body that sinks as much as it moves back (onto a seat or a bed)
/// drives it much less than one that walks, and one that only sinks does not drive it at all.
#[test]
fn the_skirt_answers_to_the_level_travel_of_the_body() {
    let rows =
        [vertex([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 0, 0]), vertex([1.0, 0.0, 0.0], [0.5, 0.5, 0.0], [0, 1, 0])];
    let bytes = vertex_bytes(&rows);
    let descriptor = words(&[1, 0xffff_ffff, 0xffff_ffff]);
    let (geometry, mut material) = cloth_fixture(&bytes, &descriptor);
    material.bone_names = vec!["koshi".into(), "DynamicsBone".into()];
    let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
    let travel = |cloth: &mut DynamicCloth, step: Vec3| {
        cloth.current_baseline[0] = step;
        cloth.travel()
    };
    let walking = travel(&mut cloth, [0.5, 0.0, 0.0]);
    assert!(walking[0] > 0.0 && walking[1] == 0.0, "a walk drives the skirt along the floor: {walking:?}");
    let sinking = travel(&mut cloth, [0.0, -0.5, 0.0]);
    assert_eq!(sinking, [0.0; 3], "a body that only sinks does not");
    // A motion that sinks as much as it moves back has half of it level, to the sharpness; the same length along the floor
    // keeps all of its level part.
    let sitting = travel(&mut cloth, [0.5, -0.5, 0.0]);
    let along = travel(&mut cloth, [0.5 * 2.0_f32.sqrt(), 0.0, 0.0]);
    let expected = along[0] * 0.5_f32.powi(ClothProfile::skirt().swing.unwrap().sharpness) * 0.5_f32.sqrt();
    assert!(
        (sitting[0] - expected).abs() < 1e-4,
        "sinking as fast as it moves back drives {sitting:?}, not {expected}"
    );
}

/// The skirt takes the push out of the skin in proportion to its links from the pins: none for the row next to them, all
/// from the skin hold's `rows` rows on, and everything that no link reaches.
#[test]
fn the_rows_next_to_the_pins_take_none_of_the_skin_push() {
    let vertex = |dynamic_weight| SourceVertex {
        position: [0.0; 3],
        normal: [0.0, 1.0, 0.0],
        weights: [1.0, 0.0, 0.0],
        bones: [0; 3],
        lanes: 1,
        dynamic_weight,
    };
    let vertices: Vec<SourceVertex> = [0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0].into_iter().map(vertex).collect();
    let link = |a, b| ClothPair { a, b, weight: 0.5, rest_length: 1.0, welded: false };
    // A chain 0-1-2-3-4-5 hanging from the pin; 6 is linked to nothing.
    let pairs = [link(0, 1), link(1, 2), link(2, 3), link(3, 4), link(4, 5)];
    let rows = ClothProfile::skirt().skin.unwrap().rows;
    let shares = skin_shares(&vertices, &pairs, rows);
    let expected = [0.0, 0.0, 1.0 / rows, 2.0 / rows, 1.0, 1.0, 1.0];
    for (index, (share, expected)) in shares.iter().zip(expected).enumerate() {
        assert!((share - expected).abs() < 1e-6, "point {index} takes {share} of the push, not {expected}");
    }
}

/// Starting the secondary physics again starts the garment's cost, solver and side of the collider world (the pins it found)
/// over, keeping what is fixed by the garment.
#[test]
fn restarting_the_modern_physics_resets_the_cost_and_the_solver() {
    let rows =
        [vertex([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 0, 0]), vertex([1.0, 0.0, 0.0], [0.5, 0.5, 0.0], [0, 1, 0])];
    let bytes = vertex_bytes(&rows);
    let descriptor = words(&[1, 0xffff_ffff, 0xffff_ffff]);
    let (geometry, material) = cloth_fixture(&bytes, &descriptor);
    let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
    let loose = cloth.cost().loose;
    cloth.modern.cost = GarmentCost { nanos: 7, updates: 3, loose, shapes: 5, volumes: 2 };
    cloth.modern.solver = Some(cloth.build_modern());
    let world =
        crate::scene::colliders::ColliderWorld::synthetic(&[], &[], crate::scene::colliders::BASE_ACTOR_REFERENCE);
    let contact = crate::scene::colliders::Contact::of(&cloth.modern.profile, cloth.modern.reference);
    let points = [[0.0; 3]; 2];
    cloth.modern.garment.begin(&world, contact, None, &points, &[0.0; 2], &[false; 2], &[1.0; 2]);
    assert_eq!(cloth.pinned(), Some(0), "the first update found the pins");
    cloth.restart_modern();
    assert_eq!(cloth.cost(), GarmentCost { loose, ..GarmentCost::default() });
    assert!(cloth.modern.solver.is_none());
    assert_eq!(cloth.pinned(), None, "a new world finds them again");
}

/// A modern dress that stood at rest for a few updates sleeps; it wakes when the body moves, or when the pinned points
/// have crept away.
#[test]
fn a_dress_at_rest_goes_to_sleep_and_wakes_when_the_body_moves() {
    let rows =
        [vertex([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 0, 0]), vertex([1.0, 0.0, 0.0], [0.5, 0.5, 0.0], [0, 1, 0])];
    let bytes = vertex_bytes(&rows);
    let descriptor = words(&[1, 0xffff_ffff, 0xffff_ffff]);
    let (geometry, mut material) = cloth_fixture(&bytes, &descriptor);
    material.bone_names = vec!["koshi".into(), "DynamicsBone".into()];
    let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
    cloth.modern.sleep.moved = 0.0;
    let rest = ClothProfile::skirt().sleep;
    for _ in 0..rest.after {
        assert!(!cloth.sleeps(), "it takes a few quiet updates to fall asleep");
    }
    assert!(cloth.sleeps());
    // A walking body wakes it, and it has to be quiet again for as long as before.
    cloth.current_baseline[0] = [1.0, 0.0, 0.0];
    assert!(!cloth.sleeps());
    cloth.previous_baseline[0] = cloth.current_baseline[0];
    for _ in 0..rest.after {
        assert!(!cloth.sleeps());
    }
    assert!(cloth.sleeps());
    // Creeping away by less than the motion limit each update still wakes it once it has gone `rest.drift`.
    let step = rest.motion * 0.5;
    let mut updates = 0;
    while cloth.sleeps() {
        cloth.previous_baseline[0] = cloth.current_baseline[0];
        cloth.current_baseline[0][0] += step;
        updates += 1;
        assert!(updates < 100, "it never woke");
    }
    assert!(updates as f32 * step <= 2.0 * rest.drift, "woke after {updates} updates");
    // A swing that has not died down keeps it awake.
    cloth.previous_baseline[0] = cloth.current_baseline[0];
    cloth.modern.swing.offset = [1.0, 0.0, 0.0];
    assert!(!cloth.sleeps());
}

/// A glided body is followed on every tick of a run, however fast (the loose points are carried with the body), and a
/// relocation inside the run re-seeds (and resets) again.
#[test]
fn a_glide_keeps_carrying_and_reseeds_on_a_relocation() {
    let rows =
        [vertex([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 0, 0]), vertex([1.0, 0.0, 0.0], [0.5, 0.5, 0.0], [0, 1, 0])];
    let bytes = vertex_bytes(&rows);
    let descriptor = words(&[1, 0xffff_ffff, 0xffff_ffff]);
    let (geometry, mut material) = cloth_fixture(&bytes, &descriptor);
    material.bone_names = vec!["koshi".into(), "DynamicsBone".into()];
    let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
    let mut force = DEFAULT_FORCE;
    let colliders = source_colliders(far_parents(), &mut force, [true; 2]);
    let cold = [openosaka_core::math::identity(); 2];
    update_without_contacts(
        &mut cloth,
        ClothFrame { palettes: &cold, parents: far_parents(), elapsed_ms: 0.0 },
        BodyEvent::Authoritative,
        force,
        &colliders,
    )
    .unwrap();
    // The presentation moves 8 units per tick, then jumps 60.
    let mut resets = Vec::new();
    let mut gaps = Vec::new();
    for presented_x in [8.0_f32, 16.0, 24.0, 84.0] {
        let presented = [identity_with_x(presented_x); 2];
        let outcome = update_without_contacts(
            &mut cloth,
            ClothFrame { palettes: &presented, parents: far_parents(), elapsed_ms: 50.0 },
            BodyEvent::Glide,
            force,
            &colliders,
        )
        .unwrap();
        resets.push(outcome.reset);
        gaps.push(cloth.current_points()[1][0] - presented_x);
    }
    assert_eq!(resets, [false, false, false, true]);
    // Half-weighted points settle onto their pinned neighbour; a point left behind would trail by 8, 16, 24 units.
    assert!(gaps.iter().all(|gap| (0.0..=1.0 + 1e-3).contains(gap)), "the loose point lagged the pinned one: {gaps:?}");
}

/// A glided body that turns takes the skirt around with it: the loose point travels with its own rigid target, so it ends where
/// the body carries it, not where it was (a translation by the pins' mean step leaves it behind when the pins barely move).
#[test]
fn a_glided_turn_carries_the_loose_points_around_the_body() {
    // Vertex 0 is pinned 5 units out (the turn steps it 7 units: a glide); vertex 1, 10 units out the other way, is wholly on
    // the dynamic bone (the stages leave it alone, the link keeps it from the pin).
    let rows =
        [vertex([0.0, 0.0, 5.0], [1.0, 0.0, 0.0], [0, 0, 0]), vertex([10.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0, 1, 0])];
    let bytes = vertex_bytes(&rows);
    let descriptor = words(&[1, 0xffff_ffff, 0xffff_ffff]);
    let (geometry, mut material) = cloth_fixture(&bytes, &descriptor);
    material.bone_names = vec!["koshi".into(), "DynamicsBone".into()];
    let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
    let mut force = [0.0; 3];
    let colliders = source_colliders(far_parents(), &mut force, [false; 2]);
    let cold = [openosaka_core::math::identity(); 2];
    let frame = |palettes, elapsed_ms| ClothFrame { palettes, parents: far_parents(), elapsed_ms };
    update_without_contacts(&mut cloth, frame(&cold, 0.0), BodyEvent::Authoritative, [0.0; 3], &colliders).unwrap();
    // A quarter turn about the vertical axis, both bones.
    let mut turn = openosaka_core::math::identity();
    turn[0] = 0.0;
    turn[2] = -1.0;
    turn[8] = 1.0;
    turn[10] = 0.0;
    let turned = [turn; 2];
    let target = openosaka_core::math::transform_position([10.0, 0.0, 0.0], &turn);
    assert!(math::length(math::sub(target, [10.0, 0.0, 0.0])) > 3.0, "the turn moves the rigid target");
    // A full update of stages: by its last one the pin stands (nearly) where the turn puts it.
    let outcome =
        update_without_contacts(&mut cloth, frame(&turned, 50.0), BodyEvent::Glide, [0.0; 3], &colliders).unwrap();
    assert!(!outcome.reset, "a glided turn is carried, not re-seeded");
    let point = cloth.current_points()[1];
    assert!(
        math::length(math::sub(point, target)) < 1.0,
        "the loose point at {point:?} was left behind its target {target:?}"
    );
}
/// `profile` of a garment `factor` times as large: every length (and speed, per update) of it scaled.
fn scaled(profile: ClothProfile, factor: f32) -> ClothProfile {
    let mut profile = profile;
    profile.clearance *= factor;
    profile.max_push *= factor;
    if let Some(swing) = profile.swing.as_mut() {
        (swing.slack, swing.limit) = (swing.slack * factor, swing.limit * factor);
    }
    if let Some(hold) = profile.silhouette.as_mut() {
        (hold.distance, hold.rigid_near) = (hold.distance * factor, hold.rigid_near * factor);
    }
    if let Some(hold) = profile.skin.as_mut() {
        (hold.offset, hold.tightness) = (hold.offset * factor, hold.tightness * factor);
    }
    let rest = &mut profile.sleep;
    (rest.motion, rest.moved, rest.drift) = (rest.motion * factor, rest.moved * factor, rest.drift * factor);
    rest.swing = rest.swing.map(|value| value * factor);
    profile
}

/// A 2 x 3 ribbon hanging from two pins, 2 units between its columns and rows, beside a body capsule and over a floor, all
/// `factor` times as large as at 1, with gravity `factor` times as strong; the pins walk 30 updates and stand 30 more. Returns
/// the points after each of 60 updates and how many contact rounds the world moved a point in.
fn ribbon_beside_a_body(factor: f32) -> (Vec<Vec<Vec3>>, u64) {
    use crate::scene::colliders::{BASE_ACTOR_REFERENCE, Shape};
    let at = |x: f32, y: f32| [x * factor, y * factor, 0.0];
    let pin = |x: f32| vertex(at(x, 0.0), [1.0, 0.0, 0.0], [0, 0, 0]);
    let loose = |x: f32, y: f32| vertex(at(x, y), [0.5, 0.5, 0.0], [0, 1, 0]);
    let rows = [pin(-1.0), pin(1.0), loose(-1.0, -2.0), loose(1.0, -2.0), loose(-1.0, -4.0), loose(1.0, -4.0)];
    let end = 0xffff_ffff;
    let descriptor = words(&[end, end, 0, 3, end, 1, end, 2, 5, end, 3, end]);
    let (geometry, mut material) = cloth_fixture(&vertex_bytes(&rows), &descriptor);
    material.bone_names = vec!["koshi".into(), "DynamicsBone".into()];
    let profile = scaled(ClothProfile::skirt(), factor);
    let mut cloth = DynamicCloth::new(&geometry, &material, &profile).unwrap();
    // A capsule the middle row brushes against, a floor the bottom row rests on; both clear of the pins.
    let capsule = Shape { a: [0.0, -6.0 * factor, -factor], b: [0.0, -2.5 * factor, -factor], radius: 1.5 * factor };
    let floor = [[-50.0 * factor, -10.0 * factor, -50.0 * factor], [50.0 * factor, -3.8 * factor, 50.0 * factor]];
    let mut world = ColliderWorld::synthetic(&[capsule], &[floor], BASE_ACTOR_REFERENCE * factor);
    let mut scratch = DEFAULT_FORCE;
    let colliders = source_colliders(far_parents(), &mut scratch, [true; 2]);
    let force = math::scale(DEFAULT_FORCE, factor);
    let mut history = Vec::new();
    for update in 0..60_u8 {
        let walked = f32::from(update.min(30)) * 0.1 * factor;
        let palettes = [identity_with_x(walked), math::identity()];
        let frame = ClothFrame { palettes: &palettes, parents: far_parents(), elapsed_ms: 50.0 };
        cloth.update_modern(frame, BodyEvent::Authoritative, force, &colliders, true, &mut world).unwrap();
        history.push(cloth.current_points().to_vec());
    }
    (history, world.stats().pushed)
}

/// A world, a body and a garment `k` times as large, with `k` times the gravity, move `k` times as far (the relative lengths
/// of the collider world and the garment: contact skin, travel, settling, reaches).
#[test]
fn a_scaled_world_and_garment_move_in_proportion() {
    let (small, pushed) = ribbon_beside_a_body(1.0);
    assert!(pushed > 20, "the fixture must touch the body and the floor, or the test proves nothing: {pushed}");
    let (large, _) = ribbon_beside_a_body(2.0);
    for (update, (small, large)) in small.iter().zip(&large).enumerate() {
        for (point, (small, large)) in small.iter().zip(large).enumerate() {
            for axis in 0..3 {
                let expected = 2.0 * small[axis];
                assert!(
                    (large[axis] - expected).abs() <= 1e-4 * expected.abs().max(1.0),
                    "update {update} point {point} axis {axis}: {} is not twice {}",
                    large[axis],
                    small[axis]
                );
            }
        }
    }
}
