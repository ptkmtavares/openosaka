//! The dress audit's tests: the gate and the proof that observing changes nothing (tier 2), and the geometry, the hops, the
//! statistics and the group labels (tier 1).

use openosaka_core::math::{add, length, scale, sub};

use super::drivers::{MEDIUM, spec};
use super::geometry::{
    hit_ray, nearest_hit, point_segment_distance, ray_triangle, segment_segment_distance, segment_triangle_distance,
    triangle_boxes,
};
use super::sample::bucket;
use super::setup::{build_setup, group_label, hop_distances};
use super::stats::{pearson, stat};
use super::{Cfg, DressAuditOptions, Group, Mode, Observer, RUN_BUCKETS, V};
use crate::world::audit::with_world;
use crate::world::input::CameraPointer;
use crate::world::transition_audit::FORCED_SEED;

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT); heavy audit, see module docs"]
fn dress_audit() {
    let output =
        crate::world::audit::dress_audit(crate::world::tests::content(), &DressAuditOptions::default()).unwrap();
    crate::world::audit::finish("openosaka-dress-audit", &output);
}

/// The instrument must not be part of the experiment: the dress of a run that is observed every update ends in the very state of a
/// run nobody looks at, and the points it measures are the vertices the renderer is given.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn observing_changes_nothing_and_the_points_are_the_drawn_vertices() {
    const UPDATES: u32 = 2500;
    let content = crate::world::tests::content();
    let setup = build_setup(content).unwrap();
    let cfg = Cfg { every: 1, updates: UPDATES, ..Cfg::new(content, &DressAuditOptions::default()).unwrap() };
    let pointer = CameraPointer::default();
    for mode in [Mode::Modern, Mode::Original] {
        let plain = with_world(spec(content, mode, &pointer, FORCED_SEED, MEDIUM), |input| {
            let mut world = input.build()?;
            for _ in 0..UPDATES {
                world.pass(1, false)?;
            }
            Ok(world.scene.secondary_digest())
        })
        .expect("plain run");
        let observed = with_world(spec(content, mode, &pointer, FORCED_SEED, MEDIUM), |input| {
            let mut world = input.build()?;
            let mut observer = Observer::new(&setup, &cfg, mode, Group::Natural, FORCED_SEED);
            for _ in 0..UPDATES {
                world.pass(1, false)?;
                observer.after(&mut world);
            }
            let drawn: Vec<u8> = world.scene.cloth_outputs().nth(setup.cloth).expect("output").to_vec();
            let points: Vec<V> = world.scene.cloth_states().nth(setup.cloth).map(|(p, _)| p.to_vec()).expect("points");
            let stride = drawn.len() / points.len();
            for (i, p) in points.iter().enumerate() {
                let at = |k: usize| {
                    f32::from_le_bytes(
                        drawn[i * stride + k * 4..i * stride + k * 4 + 4].try_into().expect("four bytes"),
                    )
                };
                assert_eq!([at(0), at(1), at(2)], *p, "point {i} is not the vertex that is drawn");
            }
            assert!(
                observer.samples.len() > 100,
                "the dress was drawn too rarely to prove anything: {}",
                observer.samples.len()
            );
            Ok(world.scene.secondary_digest())
        })
        .expect("observed run");
        assert_eq!(
            plain,
            observed,
            "{}: observing every update changed the state of the hair or the dress",
            mode.name()
        );
    }
}

const A: V = [0.0, 0.0, 0.0];
const B: V = [4.0, 0.0, 0.0];
const C: V = [0.0, 4.0, 0.0];

fn near(got: f32, want: f32) {
    assert!((got - want).abs() < 1e-4, "got {got}, want {want}");
}

#[test]
fn a_segment_through_the_triangle_is_at_distance_zero() {
    near(segment_triangle_distance([1.0, 1.0, -2.0], [1.0, 1.0, 3.0], A, B, C), 0.0);
}

#[test]
fn a_segment_above_the_face_is_at_the_height() {
    near(segment_triangle_distance([0.5, 0.5, 2.0], [1.5, 0.5, 2.0], A, B, C), 2.0);
    // Parallel to the plane and wholly beside the triangle: the distance is to its edge.
    near(segment_triangle_distance([5.0, 0.0, 3.0], [8.0, 0.0, 3.0], A, B, C), (1.0_f32 + 9.0).sqrt());
}

#[test]
fn a_segment_ending_short_of_the_plane_is_at_the_distance_of_its_end() {
    near(segment_triangle_distance([1.0, 1.0, 5.0], [1.0, 1.0, 1.5], A, B, C), 1.5);
}

#[test]
fn two_skew_edges_are_at_the_distance_between_the_lines() {
    // The segment runs under the hypotenuse, crossing its line at a height of 1.
    near(
        segment_triangle_distance(
            [3.0, 3.0, 1.0],
            [-1.0, -1.0, 1.0],
            [0.0, 0.0, 0.0],
            [4.0, 0.0, 0.0],
            [4.0, 4.0, 0.0],
        ),
        1.0,
    );
    near(segment_segment_distance([0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [1.0, -1.0, 3.0], [1.0, 1.0, 3.0]), 3.0);
}

#[test]
fn a_point_is_a_segment_and_a_sphere_is_a_capsule_without_length() {
    near(segment_triangle_distance([1.0, 1.0, 2.0], [1.0, 1.0, 2.0], A, B, C), 2.0);
    near(segment_segment_distance([0.0; 3], [0.0; 3], [3.0, 4.0, 0.0], [3.0, 4.0, 0.0]), 5.0);
    near(point_segment_distance([0.0, 3.0, 0.0], [-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]), 3.0);
    near(point_segment_distance([5.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]), 4.0);
}

#[test]
fn the_exact_distance_matches_a_brute_force_sampling() {
    // A deterministic pseudo-random set of segments and triangles: the sampled distance can only be larger than the exact one,
    // and close to it.
    let mut state = 0x2545_F491_u32;
    let mut next = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 8) as f32 / (1 << 24) as f32 * 10.0 - 5.0
    };
    for _ in 0..200 {
        let mut v = || [next(), next(), next()];
        let (p, q, a, b, c) = (v(), v(), v(), v(), v());
        let exact = segment_triangle_distance(p, q, a, b, c);
        let mut brute = f32::INFINITY;
        const STEPS: usize = 60;
        for i in 0..=STEPS {
            let s = add(p, scale(sub(q, p), i as f32 / STEPS as f32));
            for j in 0..=STEPS {
                for k in 0..=STEPS - j {
                    let (u, w) = (j as f32 / STEPS as f32, k as f32 / STEPS as f32);
                    let t = add(add(scale(a, 1.0 - u - w), scale(b, u)), scale(c, w));
                    brute = brute.min(length(sub(s, t)));
                }
            }
        }
        assert!(exact <= brute + 1e-3, "exact {exact} above the sampled {brute}");
        assert!(brute - exact < 0.4, "exact {exact} far below the sampled {brute}");
    }
}

#[test]
fn a_ray_hits_a_triangle_from_either_side_and_never_behind_it() {
    near(ray_triangle([1.0, 1.0, 5.0], [0.0, 0.0, -1.0], A, B, C).expect("front"), 5.0);
    near(ray_triangle([1.0, 1.0, -5.0], [0.0, 0.0, 1.0], A, B, C).expect("back"), 5.0);
    assert_eq!(ray_triangle([1.0, 1.0, 5.0], [0.0, 0.0, 1.0], A, B, C), None, "the triangle is behind the origin");
    assert_eq!(ray_triangle([3.5, 3.5, 5.0], [0.0, 0.0, -1.0], A, B, C), None, "beside the triangle");
    assert_eq!(ray_triangle([1.0, 1.0, 5.0], [1.0, 0.0, 0.0], A, B, C), None, "parallel to the plane");
}

#[test]
fn a_hit_is_within_the_ray_only() {
    let points = [A, B, C];
    let triangles = [[0, 1, 2]];
    let boxes = triangle_boxes(&points, &triangles);
    assert!(hit_ray([1.0, 1.0, 5.0], [0.0, 0.0, -1.0], 6.0, &points, &triangles, &boxes));
    assert!(!hit_ray([1.0, 1.0, 5.0], [0.0, 0.0, -1.0], 4.0, &points, &triangles, &boxes));
    near(nearest_hit([1.0, 1.0, 5.0], [0.0, 0.0, -1.0], 6.0, &points, &triangles, &boxes).expect("within"), 5.0);
    assert_eq!(nearest_hit([1.0, 1.0, 5.0], [0.0, 0.0, -1.0], 4.0, &points, &triangles, &boxes), None);
}

#[test]
fn the_hops_count_links_from_the_pins() {
    // 0 pinned, 0-1-2-3 a chain, 4 alone.
    let links = [(0, 1, 1.0), (1, 2, 1.0), (2, 3, 1.0)];
    let hops = hop_distances(5, &links, &[false, true, true, true, true]);
    assert_eq!(hops, [0, 1, 2, 3, u32::MAX]);
}

#[test]
fn the_statistics_of_a_sample_set() {
    let s = stat((1..=100).map(|v| v as f32).collect());
    near(s.mean, 50.5);
    near(s.max, 100.0);
    near(s.p99, 99.0);
    assert_eq!(stat(vec![]).max, 0.0);
    near(pearson(&[(1.0, 2.0), (2.0, 4.0), (3.0, 6.0)]), 1.0);
    assert_eq!(bucket(1), 0);
    assert_eq!(bucket(4), 2);
    assert_eq!(bucket(500), RUN_BUCKETS - 1);
}

#[test]
fn a_point_in_a_capsule_is_deeper_by_the_radius_less_its_distance() {
    near(3.0 - point_segment_distance([1.0, 2.0, 0.0], [0.0; 3], [0.0, 10.0, 0.0]), 2.0);
    assert_eq!(group_label("koshi", [0.0, 0.0, 1.0], [0.0, 0.0, 1.0]), "hips: front");
    assert_eq!(group_label("koshi", [0.0, 0.0, -1.0], [0.0, 0.0, 1.0]), "hips: back");
    assert_eq!(group_label("koshi", [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]), "hips: side");
    assert_eq!(group_label("koshi", [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]), "hips: crotch (underside)");
    assert_eq!(group_label("spine1", [0.0, 0.0, -1.0], [0.0, 0.0, 1.0]), "back");
    assert_eq!(group_label("legL1", [0.0, 0.0, 1.0], [0.0, 0.0, 1.0]), "thigh L");
}

#[test]
fn a_triangle_between_the_vertices_of_a_capsule_is_pierced_with_every_vertex_outside() {
    // A thin capsule (radius 1) along the y axis through the middle of a wide triangle: no vertex is inside, the face is.
    let (a, b, radius) = ([0.0, -3.0, 0.0], [0.0, 3.0, 0.0], 1.0_f32);
    let (pa, pb, pc) = ([-6.0, 0.0, -2.0], [6.0, 0.0, -2.0], [0.0, 0.0, 6.0]);
    let depth = radius - segment_triangle_distance(a, b, pa, pb, pc);
    near(depth, 1.0);
    for v in [pa, pb, pc] {
        assert!(radius - point_segment_distance(v, a, b) <= 0.0);
    }
}
