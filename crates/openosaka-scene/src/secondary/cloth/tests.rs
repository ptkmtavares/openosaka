use super::*;
use crate::secondary::DEFAULT_FORCE;
use crate::secondary::fixtures::{
    cloth_fixture, far_parents, geometry, hair_fixture, helper_parent, identity_with_x, material, vertex, vertex_bytes,
    words,
};
use crate::secondary::hair::{HAIR_ANCHORS, HAIR_DAMPING};

#[test]
fn cold_cloth_initialization_generates_output_without_advancing_history() {
    let bytes = vertex_bytes(&[
        vertex([0.0; 3], [1.0, 0.0, 0.0], [0, 1, 0]),
        vertex([1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 1, 0]),
    ]);
    let descriptor = words(&[1, u32::MAX, u32::MAX]);
    let (geometry, material) = cloth_fixture(&bytes, &descriptor);
    let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
    let mut force = DEFAULT_FORCE;
    cloth.initialize(&[identity_with_x(2.0), math::identity()]).unwrap();
    assert_eq!(cloth.current_points(), cloth.previous_points());
    let outcome = cloth
        .update(
            ClothFrame {
                palettes: &[identity_with_x(2.0), math::identity()],
                parents: far_parents(),
                elapsed_ms: 50.0,
            },
            &mut force,
        )
        .unwrap();
    assert_eq!(outcome.temporal_stage_count, 0);
}
#[test]
fn cloth_produces_shared_force_on_cold_and_reset_paths_for_later_hair() {
    let bytes = vertex_bytes(&[
        vertex([0.0; 3], [1.0, 0.0, 0.0], [1, 0, 0]),
        vertex([1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1, 0, 0]),
    ]);
    let descriptor = words(&[1, u32::MAX, u32::MAX]);
    let (geometry, material) = cloth_fixture(&bytes, &descriptor);
    let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
    let mut parents = far_parents();
    parents.leg_l1 = helper_parent(0, [3.0, 4.0, 12.0]);
    let mut force = DEFAULT_FORCE;
    let palettes = [math::identity(); 2];
    let cold = cloth.update(ClothFrame { palettes: &palettes, parents, elapsed_ms: 50.0 }, &mut force).unwrap();
    assert_eq!(cold.temporal_stage_count, 0);
    assert_ne!(force, DEFAULT_FORCE, "helper side effect precedes cold seed");
    let cold_force = force;
    parents.leg_r1 = helper_parent(1, [-12.0, 4.0, 3.0]);
    let moved = [math::identity(), identity_with_x(4.0)];
    let reset = cloth.update(ClothFrame { palettes: &moved, parents, elapsed_ms: 50.0 }, &mut force).unwrap();
    assert!(reset.reset);
    assert_eq!(reset.temporal_stage_count, 0);
    assert_ne!(force, cold_force, "reset must still run the right-leg producer");
    let produced = force;
    let mut hair = hair_fixture();
    let anchors = HAIR_ANCHORS.map(|index| hair.points()[index]);
    hair.integrate_step(anchors, force);
    let first = hair.points()[2];
    assert_eq!(first, math::add([2.0, 0.0, 0.0], produced.map(|value| value / 5.0)));
    // A subsequent nonpositive producer is not an engine flush.
    cloth.update(ClothFrame { palettes: &moved, parents: far_parents(), elapsed_ms: 0.0 }, &mut force).unwrap();
    assert_eq!(force, produced);
    hair.integrate_step(anchors, force);
    let delta =
        math::add(math::scale(math::sub(first, [2.0, 0.0, 0.0]), HAIR_DAMPING), produced.map(|value| value / 5.0));
    assert_eq!(hair.points()[2], math::add(first, delta), "later callback hair consumes the same shared force");
}

#[test]
fn cloth_integrates_the_force_produced_before_its_temporal_stage() {
    let bytes = vertex_bytes(&[
        vertex([0.0; 3], [1.0, 0.0, 0.0], [0, 1, 0]),
        vertex([1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 1, 0]),
    ]);
    let descriptor = words(&[1, u32::MAX, u32::MAX]);
    let (geometry, material) = cloth_fixture(&bytes, &descriptor);
    let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
    let palettes = [math::identity(); 2];
    let mut force = DEFAULT_FORCE;
    cloth.update(ClothFrame { palettes: &palettes, parents: far_parents(), elapsed_ms: 0.0 }, &mut force).unwrap();
    let mut parents = far_parents();
    parents.leg_r1 = helper_parent(1, [3.0, 4.0, 12.0]);
    let outcome = cloth.update(ClothFrame { palettes: &palettes, parents, elapsed_ms: 0.0 }, &mut force).unwrap();
    assert_eq!(outcome.temporal_stage_count, 1);
    assert_ne!(force, DEFAULT_FORCE);
    for (index, point) in cloth.current_points().iter().enumerate() {
        let expected = math::add([index as f32, 0.0, 0.0], force.map(|value| value / 5.0));
        for (actual, expected) in point.iter().zip(expected) {
            assert!((actual - expected).abs() < 0.000001, "point {index} must use the current helper force");
        }
    }
}

#[test]
fn type7_constructor_rejects_other_material_types() {
    let rows = [vertex([0.0; 3], [1.0, 0.0, 0.0], [1, 0, 0])];
    let bytes = vertex_bytes(&rows);
    let descriptor = words(&[0xffff_ffff]);
    let (geometry, _) = cloth_fixture(&bytes, &descriptor);
    let material = material(5, &descriptor);

    assert!(DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).is_err());
}

// Type6 source order is integrate -> pairs -> baseline mix -> colliders (no post-pairs);
// type7 collides before pairs. The pair pushes A into the Koshi sphere 3 only in type6 order.
#[test]
fn type6_constraints_precede_collision_and_preserve_source_attributes() {
    let (cy, cz, radius) = (f32::from_bits(0x3e21_cac1), f32::from_bits(0x3dd2_f1aa), f32::from_bits(0x3ee6_6666));
    // 56-byte rows: pos, normal, weights@24/28, selectors@32/36 (bone*3), two opaque words, UV@48.
    let bytes: Vec<u8> = [
        [0.0, 0.0, cz, 0.6, 0.0, 0.8, 0.0, 1.0, 0.0, 3.0, 7.0, 9.0, 0.25, 0.75],
        [0.0, 1.0, cz, 0.0, 0.8, 0.6, 0.0, 1.0, 0.0, 3.0, 5.0, 11.0, 0.5, 0.125],
    ]
    .iter()
    .flat_map(|row| row.iter().flat_map(|value| value.to_le_bytes()))
    .collect();
    let descriptor = words(&[1, u32::MAX, u32::MAX]);
    let geometry = geometry(&bytes, 56);
    let mut material = material(6, &descriptor);
    material.bone_names = vec!["koshi".into(), "DynamicsBone".into()];
    let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();

    let mut parents = far_parents();
    parents.koshi = math::identity();
    let palettes = [math::identity(); 2];
    let mut force = [0.0; 3];
    cloth.update(ClothFrame { palettes: &palettes, parents, elapsed_ms: 0.0 }, &mut force).unwrap();

    // Compressed pair (0.5 apart, rest 1): the pair step moves A from y=0.8 to 0.55, inside sphere 3.
    let start = vec![[0.0, 0.8, cz], [0.0, 1.3, cz]];
    cloth.points.clone_from(&start);
    cloth.previous.clone_from(&start);
    let outcome = cloth.update(ClothFrame { palettes: &palettes, parents, elapsed_ms: 0.0 }, &mut force).unwrap();
    assert_eq!((outcome.reset, outcome.temporal_stage_count), (false, 1));

    // Independent expectation: A = 0.8 - 0.25 = 0.55, then pushed to sphere centre y + radius; B = 1.3 + 0.25.
    let expected = [[0.0, cy + radius, cz], [0.0, 1.55, cz]];
    for (actual, expected) in cloth.current_points().iter().zip(expected) {
        for (a, e) in actual.iter().zip(expected) {
            assert!((a - e).abs() < 0.00001, "{actual:?} != {expected:?}");
        }
    }
    // Type7 order would leave A at the uncorrected-by-collision 0.55.
    assert!((cloth.current_points()[0][1] - 0.55).abs() > 0.05);
    assert_eq!(cloth.previous_points(), start);

    let output = cloth.output_vertices();
    assert_eq!(output.len(), 2 * 56);
    for (row, normal) in [[0.6, 0.0, 0.8], [0.0, 0.8, 0.6]].into_iter().enumerate() {
        let at = |offset: usize| f32::from_le_bytes(output[row * 56 + offset..][..4].try_into().unwrap());
        for axis in 0..3 {
            assert!((at(axis * 4) - expected[row][axis]).abs() < 0.00001);
            assert!((at(12 + axis * 4) - normal[axis]).abs() < 0.00001);
        }
        assert_eq!(output[row * 56 + 24..row * 56 + 56], bytes[row * 56 + 24..row * 56 + 56]);
    }
}

#[test]
fn type7_constructor_rejects_out_of_range_descriptor_links() {
    let rows = [vertex([0.0; 3], [1.0, 0.0, 0.0], [1, 0, 0])];
    let bytes = vertex_bytes(&rows);
    let descriptor = words(&[2, 0xffff_ffff]);
    let (geometry, material) = cloth_fixture(&bytes, &descriptor);

    assert!(DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).is_err());
}

#[test]
fn cloth_rejects_missing_dynamic_palette_even_without_dynamic_vertex_weight() {
    let bytes = vertex_bytes(&[
        vertex([0.0; 3], [1.0, 0.0, 0.0], [0, 0, 0]),
        vertex([1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 0, 0]),
    ]);
    let descriptor = words(&[1, u32::MAX, u32::MAX]);
    let (geometry, mut material) = cloth_fixture(&bytes, &descriptor);
    material.bone_names.swap(0, 1);
    let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
    let mut force = DEFAULT_FORCE;
    let incomplete = [openosaka_core::math::identity()];
    assert!(
        cloth
            .update(ClothFrame { palettes: &incomplete, parents: far_parents(), elapsed_ms: 0.0 }, &mut force)
            .is_err()
    );
    let complete = [openosaka_core::math::identity(); 2];
    cloth.update(ClothFrame { palettes: &complete, parents: far_parents(), elapsed_ms: 0.0 }, &mut force).unwrap();
    let current = cloth.current_points().to_vec();
    let previous = cloth.previous_points().to_vec();
    let output = cloth.output_vertices().to_vec();
    let incomplete_moved = [identity_with_x(4.0)];
    assert!(
        cloth
            .update(ClothFrame { palettes: &incomplete_moved, parents: far_parents(), elapsed_ms: 50.0 }, &mut force)
            .is_err()
    );
    assert_eq!(cloth.current_points(), current);
    assert_eq!(cloth.previous_points(), previous);
    assert_eq!(cloth.output_vertices(), output);
}

#[test]
fn cloth_baseline_displacement_at_least_nine_squared_resets_current_only() {
    let rows =
        [vertex([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1, 0, 0]), vertex([1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1, 0, 0])];
    let bytes = vertex_bytes(&rows);
    let descriptor = words(&[1, 0xffff_ffff, 0xffff_ffff]);
    let (geometry, material) = cloth_fixture(&bytes, &descriptor);
    let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
    let mut force = DEFAULT_FORCE;
    let initial_palettes = [openosaka_core::math::identity(), openosaka_core::math::identity()];
    cloth
        .update(ClothFrame { palettes: &initial_palettes, parents: far_parents(), elapsed_ms: 0.0 }, &mut force)
        .unwrap();
    let previous = cloth.previous_points().to_vec();
    let moved_palettes = [openosaka_core::math::identity(), identity_with_x(4.0)];

    let outcome = cloth
        .update(ClothFrame { palettes: &moved_palettes, parents: far_parents(), elapsed_ms: 50.0 }, &mut force)
        .unwrap();

    assert!(outcome.reset);
    assert_eq!(outcome.temporal_stage_count, 0);
    assert_eq!(cloth.previous_points(), previous);
    assert_eq!(cloth.output_vertices().len(), 2 * 60);
}

/// `update_source` (the original dress, which has no collider world), whichever features are compiled.
pub(super) fn update_without_contacts(
    cloth: &mut DynamicCloth,
    frame: ClothFrame<'_>,
    body: BodyEvent,
    force: Vec3,
    colliders: &[Collider; 6],
) -> Result<ClothUpdate, SceneError> {
    cloth.update_source(frame, body, force, colliders, true)
}

/// A body that steps 3+ units popped when it is the authoritative pose: every such tick re-seeds the cloth. A presentation
/// that glides the body (`BodyEvent::Glide`) is continuous at any speed: nothing resets below a relocation (20+ units).
#[test]
fn a_stepped_body_resets_the_cloth_unless_the_presentation_glides_it() {
    let rows =
        [vertex([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1, 0, 0]), vertex([1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1, 0, 0])];
    let bytes = vertex_bytes(&rows);
    let descriptor = words(&[1, 0xffff_ffff, 0xffff_ffff]);
    let (geometry, material) = cloth_fixture(&bytes, &descriptor);
    for (body, expected) in
        [(BodyEvent::Authoritative, [true, true, true, true]), (BodyEvent::Glide, [false, false, false, true])]
    {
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
        let mut resets = Vec::new();
        for x in [4.0_f32, 8.0, 12.0, 72.0] {
            let palettes = [openosaka_core::math::identity(), identity_with_x(x)];
            let outcome = update_without_contacts(
                &mut cloth,
                ClothFrame { palettes: &palettes, parents: far_parents(), elapsed_ms: 50.0 },
                body,
                force,
                &colliders,
            )
            .unwrap();
            resets.push(outcome.reset);
        }
        assert_eq!(resets, expected, "{body:?}");
    }
}

/// A garment goes where its presented body goes: the presented body is relocated (the dress is re-seeded on it), glides
/// (the loose points are carried with the body, however fast) or crawls
/// (below the 3 unit step, nothing special), or it is the authoritative pose that popped (re-seeded). Left where the body
/// was, the loose points stretched the garment across the room.
#[test]
fn a_garment_goes_where_its_presented_body_goes() {
    // Vertex 0 is pinned to the body bone; vertex 1 is half on the dynamic bone: a loose point, at x = 1 at rest.
    let rows =
        [vertex([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 0, 0]), vertex([1.0, 0.0, 0.0], [0.5, 0.5, 0.0], [0, 1, 0])];
    let bytes = vertex_bytes(&rows);
    let descriptor = words(&[1, 0xffff_ffff, 0xffff_ffff]);
    let (geometry, mut material) = cloth_fixture(&bytes, &descriptor);
    material.bone_names = vec!["koshi".into(), "DynamicsBone".into()];
    for (body, presented_x, reset) in [
        (BodyEvent::Glide, 98.0, true),
        (BodyEvent::Glide, 10.0, false),
        (BodyEvent::Glide, 0.5, false),
        (BodyEvent::Authoritative, 10.0, true),
    ] {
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
        let presented = [identity_with_x(presented_x); 2];
        let outcome = update_without_contacts(
            &mut cloth,
            ClothFrame { palettes: &presented, parents: far_parents(), elapsed_ms: 50.0 },
            body,
            force,
            &colliders,
        )
        .unwrap();
        assert_eq!(outcome.reset, reset, "{body:?} at {presented_x}");
        let points = cloth.current_points();
        assert!(cloth.loose()[1], "the fixture's second point is the loose one");
        assert!(
            (points[1][0] - (presented_x + 1.0)).abs() < 1.0,
            "{body:?} at {presented_x}: loose point at {} not beside the pinned one",
            points[1][0]
        );
    }
}

/// The views a tool measures a garment with: its links at their derived rest lengths, and where the body carries every point
/// (a pinned point at its baseline, a loose one on its baseline plus the dynamic bone's share of the palette).
#[test]
fn the_links_and_the_rigid_carry_are_observable() {
    let rows =
        [vertex([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 0, 0]), vertex([1.0, 0.0, 0.0], [0.5, 0.5, 0.0], [0, 1, 0])];
    let bytes = vertex_bytes(&rows);
    let descriptor = words(&[1, 0xffff_ffff, 0xffff_ffff]);
    let (geometry, mut material) = cloth_fixture(&bytes, &descriptor);
    material.bone_names = vec!["koshi".into(), "DynamicsBone".into()];
    let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
    let mut force = DEFAULT_FORCE;
    let colliders = source_colliders(far_parents(), &mut force, [true; 2]);
    let moved = [identity_with_x(7.0); 2];
    update_without_contacts(
        &mut cloth,
        ClothFrame { palettes: &moved, parents: far_parents(), elapsed_ms: 0.0 },
        BodyEvent::Authoritative,
        force,
        &colliders,
    )
    .unwrap();
    assert_eq!(cloth.links().count(), 1);
    let (a, b, rest) = cloth.links().next().unwrap();
    assert_eq!((a, b), (0, 1));
    assert!((rest - 1.0).abs() < 1e-5, "rest length {rest}");
    let carried = cloth.carried_points(&moved);
    assert_eq!(carried.len(), 2);
    assert!((carried[0][0] - 7.0).abs() < 1e-5, "the pinned point is at its baseline: {:?}", carried[0]);
    assert!((carried[1][0] - 8.0).abs() < 1e-5, "the loose point rides with the body: {:?}", carried[1]);
}
#[test]
fn baseline_reset_includes_exact_three_unit_displacement() {
    assert!(baseline_reset(&[[0.0, 0.0, 0.0]], &[[3.0, 0.0, 0.0]]));
}

#[test]
fn type7_stage_count_uses_one_plus_floor_and_caps_at_three_frames() {
    assert_eq!(type7_stage_count(0.0), 1);
    assert_eq!(type7_stage_count(50.0), 3 * TYPE7_SUBSTEPS as usize);
}

#[test]
fn an_output_a_frame_holds_is_never_written_and_a_released_one_is_reused() {
    let bytes = vertex_bytes(&[
        vertex([0.0; 3], [1.0, 0.0, 0.0], [0, 1, 0]),
        vertex([1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 1, 0]),
    ]);
    let descriptor = words(&[1, u32::MAX, u32::MAX]);
    let (geometry, material) = cloth_fixture(&bytes, &descriptor);
    let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
    let mut force = DEFAULT_FORCE;
    let mut update = |cloth: &mut DynamicCloth, shift: f32| {
        let palettes = [math::identity(), identity_with_x(shift)];
        cloth.update(ClothFrame { palettes: &palettes, parents: far_parents(), elapsed_ms: 50.0 }, &mut force).unwrap();
    };
    update(&mut cloth, 0.0);
    let first = cloth.output_vertices().as_ptr();

    // A frame holds the output: the next update writes another buffer and leaves the held one as it was.
    let shown = cloth.prepared_output();
    let held = shown.output_vertices().to_vec();
    update(&mut cloth, 4.0);
    assert_eq!(shown.output_vertices(), held, "a held output does not change");
    assert_ne!(cloth.output_vertices(), held, "the garment moved");
    assert_ne!(cloth.output_vertices().as_ptr(), first);

    // Frames come and go: the buffers rotate among the ones the garment made when it was built (the current output and its
    // spares), and none is allocated or copied.
    drop(shown);
    let mut seen: std::collections::HashSet<*const u8> = [first, cloth.output_vertices().as_ptr()].into();
    for step in 0..32 {
        let shown = cloth.prepared_output();
        update(&mut cloth, 8.0 + step as f32);
        seen.insert(cloth.output_vertices().as_ptr());
        drop(shown);
    }
    assert!(
        seen.len() <= 1 + PREPARED_SPARES,
        "{} buffers for a garment made with {PREPARED_SPARES} spares",
        seen.len()
    );
}
