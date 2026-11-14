use openosaka_content::physics::{self, CapsuleDef};

use super::volumes::{SLIDE, exit, slide};
use super::world::push_reach_of;
use super::*;
use crate::pose::{PoseNodeId, PoseState};
use crate::scene::{Asset, SceneAssets};

impl ColliderWorld {
    /// A world of the given capsules and boxes, the shapes standing still, of an actor of the reference length `reference` (the
    /// scale tests of `secondary/cloth/modern/tests.rs` build theirs here).
    pub(crate) fn synthetic(shapes: &[Shape], boxes: &[Bounds], reference: f32) -> Self {
        let mut previous = [NO_SHAPE; MAX_SHAPES];
        previous[..shapes.len()].copy_from_slice(shapes);
        let body: Vec<BodyShape> = shapes
            .iter()
            .map(|shape| BodyShape {
                from: 0,
                to: 0,
                radius: shape.radius,
                meets: Meets::HAIR.union(Meets::DRESS),
                pins: true,
            })
            .collect();
        let lengths = Lengths::of(reference);
        Self {
            nodes: Vec::new(),
            positions: Vec::new(),
            reach: push_reach_of(&body, &lengths),
            reference,
            lengths,
            derivable: (1 << body.len()) - 1,
            body,
            previous,
            current: previous,
            volumes: boxes
                .iter()
                .map(|&world| Volume { node: PoseNodeId::for_test(0), local: world, world, matrix: None, active: true })
                .collect(),
            epoch: Some(0),
            stats: SecondaryStats::default(),
            skin: None,
        }
    }
}

const GROUP: Contact = Contact::of(&ClothProfile::skirt(), BASE_GARMENT_REFERENCE);
/// The lengths of the base actor: the literals the tests were written with.
const LENGTHS: Lengths = Lengths::of(BASE_ACTOR_REFERENCE);
const SKIN: f32 = LENGTHS.skin;
const BODY_SKIN_PUSH: f32 = LENGTHS.skin_push;

/// A world of the given capsules and boxes, the shapes standing still.
fn world(shapes: &[Shape], boxes: &[Bounds]) -> ColliderWorld {
    ColliderWorld::synthetic(shapes, boxes, BASE_ACTOR_REFERENCE)
}

fn project(world: &mut ColliderWorld, point: &mut Vec3, before: &mut Vec3, radius: f32) {
    let mut garment = Garment::new();
    garment.begin(world, GROUP, None, core::slice::from_ref(point), &[radius], &[true], &[]);
    garment.project(
        world,
        Points { points: core::slice::from_mut(point), previous: core::slice::from_mut(before), radius: &[radius] },
        1.0,
    );
}

const FLOOR: Bounds = [[-100.0, -10.0, -100.0], [100.0, 0.0, 100.0]];

/// The lengths of the base actor and garments are the literals the collider world was tuned with: the
/// fractions times the measured references give back the old numbers.
#[test]
fn the_references_of_the_base_content_reproduce_the_old_literals() {
    let near = |got: f32, old: f32| (got - old).abs() <= 1e-4 * old;
    let l = Lengths::of(BASE_ACTOR_REFERENCE);
    for (got, old) in [
        (l.skin, 0.1),
        (l.travel, 4.0),
        (l.intruded_slack, 0.01),
        (l.skin_deadband, 0.1),
        (l.skin_push, 12.0),
        (l.support_reach, 3.0),
        (l.fit_reach, 10.0),
        (l.contact_reach, 6.0),
        (l.carry, 6.0),
    ] {
        assert!(near(got, old), "{got} is not {old}");
    }
    assert!(near(Contact::of(&ClothProfile::skirt(), BASE_GARMENT_REFERENCE).settled, 1e-3));
    assert!(near(Contact::hair(BASE_HAIR_REFERENCE).settled, 1e-3));
}

#[test]
fn the_push_reach_follows_the_largest_shape() {
    let big = Shape { a: [0.0; 3], b: [0.0, 10.0, 0.0], radius: 30.0 };
    assert!(world(&[big], &[]).push_reach() >= 30.0, "a body push carries a point as far as the largest shape reaches");
    let small = Shape { radius: 2.0, ..big };
    assert!(world(&[small], &[]).push_reach() >= BODY_SKIN_PUSH, "and never less than the skin pushes");
}

#[test]
fn a_point_in_the_floor_is_put_on_it_and_does_not_bounce() {
    let mut world = world(&[], &[FLOOR]);
    let mut before = [0.0, 1.0, 0.0];
    let mut point = [0.0, -0.5, 0.0];
    project(&mut world, &mut point, &mut before, 0.05);
    assert!((point[1] - (0.05 + SKIN)).abs() < 1e-6, "{point:?}");
    assert_eq!(point[1] - before[1], 0.0, "the speed into the floor is gone and none came back");
}

#[test]
fn a_deep_point_leaves_by_the_top_not_the_bottom() {
    let mut world = world(&[], &[FLOOR]);
    let mut before = [0.0, -6.0, 0.0];
    let mut point = [0.0, -6.0, 0.0];
    project(&mut world, &mut point, &mut before, 0.0);
    assert!(point[1] > 0.0, "{point:?}");
}

#[test]
fn a_point_resting_on_a_top_face_and_sliding_in_leaves_by_the_top_not_the_edge_it_slid_over() {
    // A mattress 100 wide, its top at 28, seen by a point of clearance 0.05 plus the skin: it rests 0.05 under the inflated top
    // and slid in 3 units from beyond the side face.
    let slab: Bounds = [[0.0, 0.0, -50.0], [100.0, 28.0, 50.0]];
    let radius = 0.05 + SKIN;
    let entered = [-radius - 0.05, 28.0 + radius - SKIN * 0.5, 0.0];
    let point = [3.0, 28.0 + radius - SKIN * 0.5, 0.0];
    let (axis, direction, distance) = exit(&slab, radius, point, entered, &LENGTHS).expect("inside the inflated slab");
    assert_eq!((axis, direction), (1, 1.0), "it leaves up, not back over the edge ({distance})");
    assert!(distance <= SKIN, "by the skin it is under the top: {distance}");
}

#[test]
fn a_point_caught_at_the_lip_of_a_slab_is_lifted_onto_it_not_thrown_over_the_edge() {
    let slab: Bounds = [[0.0, 0.0, -50.0], [100.0, 28.0, 50.0]];
    // 0.7 under the inflated top and 0.3 inside the side face, from outside it: the side is nearer, the top is the support.
    let point = [0.0, 27.4, 0.0];
    let entered = [-0.2, 27.4, 0.0];
    let (axis, direction, _) = exit(&slab, 0.1, point, entered, &LENGTHS).expect("inside");
    assert_eq!((axis, direction), (1, 1.0));
    // Deeper than the reach under the top it leaves by the side it came in by.
    let point = [0.0, 20.0, 0.0];
    let entered = [-0.2, 20.0, 0.0];
    let (axis, direction, _) = exit(&slab, 0.1, point, entered, &LENGTHS).expect("inside");
    assert_eq!((axis, direction), (0, -1.0));
}

#[test]
fn a_point_that_came_from_below_a_slab_leaves_downwards() {
    let slab: Bounds = [[-50.0, 30.0, -50.0], [50.0, 34.0, 50.0]];
    let mut world = world(&[], &[slab]);
    let mut before = [0.0, 29.0, 0.0];
    let mut point = [0.0, 30.5, 0.0];
    project(&mut world, &mut point, &mut before, 0.0);
    assert!(point[1] < 30.0, "a point under a table stays under it: {point:?}");
}

#[test]
fn a_capsule_pushes_a_point_out_to_its_radius_and_leaves_a_deep_one_alone() {
    let shape = Shape { a: [0.0, 0.0, 0.0], b: [0.0, 10.0, 0.0], radius: 3.0 };
    let mut world = world(&[shape], &[]);
    let mut before = [2.9, 5.0, 0.0];
    let mut point = [2.5, 5.0, 0.0];
    project(&mut world, &mut point, &mut before, 0.0);
    assert!((point[0] - (3.0 + SKIN)).abs() < 1e-5 && point[1] == 5.0, "{point:?}");
    // Deeper than a free point travels in a substep: already behind the shape, not yanked across it.
    let mut before = [0.5, 5.0, 0.0];
    let mut point = [0.5, 5.0, 0.0];
    project(&mut world, &mut point, &mut before, 0.0);
    assert_eq!(point, [0.5, 5.0, 0.0]);
}

#[test]
fn a_point_the_body_drags_in_is_pushed_out_deeper_than_one_it_left_inside() {
    let shape = Shape { a: [0.0, 0.0, 0.0], b: [0.0, 10.0, 0.0], radius: 3.0 };
    let mut world = world(&[shape], &[]);
    // From `entered` to `now` in one substep, the body let push `drive` deeper than its cap: where the point ends up.
    let mut moved = |entered: f32, now: f32, drive: f32| {
        let (mut before, mut point) = ([entered, 5.0, 0.0], [now, 5.0, 0.0]);
        let mut garment = Garment::new();
        garment.begin(&world, GROUP, None, core::slice::from_ref(&point), &[0.0], &[true], &[]);
        garment.drag(drive);
        garment.project(
            &mut world,
            Points {
                points: core::slice::from_mut(&mut point),
                previous: core::slice::from_mut(&mut before),
                radius: &[0.0],
            },
            1.0,
        );
        point[0]
    };
    // Dragged 2 units in (deeper than the cap of 1.5): left alone without the allowance, pushed back with it.
    assert_eq!(moved(3.5, 1.0, 0.0), 1.0);
    assert!(moved(3.5, 1.0, 2.0) > 2.0);
    // The same depth, but already there at the start of the substep: the allowance does not pull it out.
    assert_eq!(moved(1.0, 1.0, 2.0), 1.0);
}

#[test]
fn the_dress_meets_no_arm_and_the_hair_keeps_the_upper_arms() {
    let osaka = physics::base("OSAKA").expect("the base describes OSAKA");
    let arms: Vec<&CapsuleDef> = osaka.capsules.iter().filter(|capsule| capsule.ignore_skin).collect();
    let meets = |capsule: &CapsuleDef, tag| capsule.meets.is_some_and(|meets| meets.has(tag));
    assert_eq!(arms.len(), 8, "two arms of four capsules");
    assert!(arms.iter().all(|capsule| !meets(capsule, Meets::DRESS)), "no arm capsule meets the dress");
    assert_eq!(
        arms.iter().filter(|capsule| meets(capsule, Meets::HAIR)).count(),
        4,
        "the hair keeps the shoulders and upper arms"
    );
    assert!(
        osaka.capsules.iter().filter(|capsule| !capsule.ignore_skin).any(|capsule| meets(capsule, Meets::DRESS)),
        "the torso and the legs still do"
    );
}

/// A scene of one model named like the actor (the pose needs `osakaRoot` and `osaka2002`) with the bones `a` and `b`, whose
/// own physics asks for the capsule `a`-`b` and for one to a bone it does not have; `layer` says whose file it is.
fn an_actor_with_a_missing_bone(layer: &str) -> SceneAssets {
    let capsule = |from: &str, to: &str| CapsuleDef {
        from: from.into(),
        to: to.into(),
        radius: Some(2.0),
        meets: Some(Meets::DRESS),
        ignore_skin: false,
    };
    an_actor_with(layer, vec![capsule("a", "b"), capsule("b", "gone")])
}

/// The scene of [`an_actor_with_a_missing_bone`] with the given capsules.
fn an_actor_with(layer: &str, capsules: Vec<CapsuleDef>) -> SceneAssets {
    let transform = |name: &str| openosaka_content::TransformNode {
        name: name.into(),
        attribute: 4,
        scalars: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        bind_tail: None,
    };
    let model = openosaka_content::ModelAsset {
        name: "OSAKA".into(),
        nodes: Vec::new(),
        transforms: ["osakaRoot", "osaka2002", "a", "b"].map(transform).into(),
        materials: Vec::new(),
        geometries: Vec::new(),
        meshes: Vec::new(),
        roots: Vec::new(),
        textures: Vec::new(),
        physics: Some(physics::PhysicsDef { capsules, ..physics::PhysicsDef::default() }),
    };
    SceneAssets {
        assets: vec![Asset {
            name: "OSAKA".into(),
            layer: layer.into(),
            model,
            resources: Vec::new(),
            material_bones: Vec::new(),
            material_resources: Vec::new(),
            geometry_bounds: Vec::new(),
        }],
        textures: Vec::new(),
        texture_file_indices: Default::default(),
        texture_name_indices: Default::default(),
    }
}

#[test]
fn a_descriptor_with_more_capsules_than_the_world_holds_does_not_panic() {
    let root = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    let capsules = || {
        vec![
            CapsuleDef {
                from: "a".into(),
                to: "b".into(),
                radius: Some(2.0),
                meets: Some(Meets::DRESS),
                ignore_skin: false
            };
            40
        ]
    };
    let assets = an_actor_with("somemod", capsules());
    let pose = PoseState::from_scene_assets(&assets, root, [1.0; 3]).expect("pose");
    let Ok((mut world, skipped)) = ColliderWorld::new(&assets, &pose, &[], 0) else {
        panic!("a mod's extra capsules do not fail the world")
    };
    assert_eq!(world.body.len(), MAX_CAPSULES, "the capsules that fit stand");
    assert_eq!(skipped.len(), 40 - MAX_CAPSULES);
    assert!(skipped.iter().all(|skip| skip.reason.contains("too many capsules")), "{skipped:?}");
    // Every step that indexes the fixed arrays by capsule works.
    world.begin_tick(&pose, 1, &mut Vec::new()).expect("tick");
    assert!(world.still(0.1));
    let penetration = world.penetration(&Garment::new(), Meets::DRESS, &[[0.0; 3]], &[0.0], &[true], &[]);
    assert_eq!(penetration.points, 1);
    assert_eq!(MAX_CAPSULES + HELPER_COUNT, MAX_SHAPES, "the dress's helpers fit beside them");
    assert_eq!(MAX_CAPSULES, openosaka_content::physics::MAX_CAPSULES, "the descriptor parser bounds the same number");
    // On a base model the descriptor must fit: an error.
    let assets = an_actor_with("base", capsules());
    let pose = PoseState::from_scene_assets(&assets, root, [1.0; 3]).expect("pose");
    let Err(error) = ColliderWorld::new(&assets, &pose, &[], 0) else { panic!("a base model must fit") };
    assert!(error.to_string().contains("too many capsules"), "{error:?}");
}

#[test]
fn a_mod_model_with_a_missing_bone_skips_only_that_capsule_and_warns() {
    let root = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    let assets = an_actor_with_a_missing_bone("somemod");
    let pose = PoseState::from_scene_assets(&assets, root, [1.0; 3]).expect("pose");
    let Ok((world, skipped)) = ColliderWorld::new(&assets, &pose, &[], 0) else {
        panic!("a mod's missing bone does not fail the world")
    };
    assert_eq!(world.body.len(), 1, "the capsule whose bones exist stands");
    let lines: Vec<String> = skipped.iter().map(ToString::to_string).collect();
    assert_eq!(lines, ["warning: somemod/OSAKA: collider capsule b->gone skipped: bone gone is missing"]);
    // The same input in the base game is a hard error: the embedded descriptor must resolve.
    let assets = an_actor_with_a_missing_bone("base");
    let pose = PoseState::from_scene_assets(&assets, root, [1.0; 3]).expect("pose");
    let Err(error) = ColliderWorld::new(&assets, &pose, &[], 0) else {
        panic!("a base model's missing bone is an error")
    };
    assert!(error.to_string().contains("gone"), "{error:?}");
}

/// A capsule with no radius whose skin cannot give one (no vertices; here no bind pose either) is skipped on a mod model, with
/// a reason (see `docs/modding/Secondary-Physics.md`), and keeps the world; the capsules that carry their own radius stand. A base model errors.
#[test]
fn a_capsule_whose_radius_cannot_be_derived_is_skipped_on_a_mod_model_and_an_error_on_a_base_one() {
    let root = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    let capsule = |from: &str, to: &str, radius| CapsuleDef {
        from: from.into(),
        to: to.into(),
        radius,
        meets: Some(Meets::DRESS),
        ignore_skin: false,
    };
    let capsules = || vec![capsule("a", "b", None), capsule("b", "a", Some(2.0))];
    let assets = an_actor_with("somemod", capsules());
    let pose = PoseState::from_scene_assets(&assets, root, [1.0; 3]).expect("pose");
    let Ok((world, skipped)) = ColliderWorld::new(&assets, &pose, &[], 0) else {
        panic!("a mod capsule with no derivable radius does not fail the world")
    };
    assert_eq!(world.body.len(), 1, "the capsule with its own radius stands");
    assert_eq!(world.body[0].radius, 2.0);
    let lines: Vec<String> = skipped.iter().map(ToString::to_string).collect();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with("warning: somemod/OSAKA: collider capsule a->b skipped: ")
            && lines[0].contains("cannot be derived"),
        "{lines:?}"
    );
    let assets = an_actor_with("base", capsules());
    let pose = PoseState::from_scene_assets(&assets, root, [1.0; 3]).expect("pose");
    let Err(error) = ColliderWorld::new(&assets, &pose, &[], 0) else { panic!("a base model must derive") };
    assert!(["capsule a->b", "cannot be derived"].iter().all(|part| error.to_string().contains(part)), "{error:?}");
}

#[test]
fn a_resting_point_in_the_skin_band_is_held_at_the_skin() {
    let mut world = world(&[], &[FLOOR]);
    let (mut before, mut point) = ([0.0, 0.5, 0.0], [0.0, 0.1, 0.0]);
    project(&mut world, &mut point, &mut before, 0.05);
    assert!((point[1] - (0.05 + SKIN)).abs() < 1e-6, "{point:?}");
    // Again: it is already there, nothing moves and nothing is counted.
    let pushed = world.stats().pushed;
    let held = point;
    project(&mut world, &mut point, &mut before, 0.05);
    assert_eq!((point, world.stats().pushed), (held, pushed));
}

#[test]
fn the_room_wins_over_a_body_that_sank_into_it() {
    // A shin lying half in the floor: its push would drive the point down into the floor, so it is dropped.
    let shape = Shape { a: [-10.0, -0.5, 0.0], b: [10.0, -0.5, 0.0], radius: 1.0 };
    let mut world = world(&[shape], &[FLOOR]);
    let mut before = [0.0, -1.0, 0.0];
    let mut point = [0.0, -1.0, 0.0];
    project(&mut world, &mut point, &mut before, 0.05);
    assert!((point[1] - (0.05 + SKIN)).abs() < 1e-5, "the point is on the floor: {point:?}");
    assert_eq!(world.stats().dropped, 1, "the body contact was dropped");
}

#[test]
fn a_kinematic_point_is_never_touched() {
    let mut world = world(&[], &[FLOOR]);
    let mut point = [0.0, -3.0, 0.0];
    let mut before = point;
    let mut garment = Garment::new();
    garment.begin(&world, GROUP, None, core::slice::from_ref(&point), &[0.0], &[false], &[]);
    garment.project(
        &mut world,
        Points {
            points: core::slice::from_mut(&mut point),
            previous: core::slice::from_mut(&mut before),
            radius: &[0.0],
        },
        1.0,
    );
    assert_eq!(point, [0.0, -3.0, 0.0]);
}

/// The pairs `Garment::begin` finds are in point order, so the projection of the first points of the set (the hair projects its
/// guides after its guides and segment middles, with the candidates of the latter) is the projection of those points alone.
#[test]
fn a_projection_of_the_first_points_equals_one_prepared_for_them_alone() {
    let shape = Shape { a: [0.0, 5.0, 0.0], b: [0.0, 15.0, 0.0], radius: 3.0 };
    let start =
        [[2.0, 8.0, 0.0], [0.0, -0.5, 4.0], [20.0, 5.0, 0.0], [2.5, 12.0, 0.0], [-1.0, 1.0, 0.0], [0.0, 10.0, 1.0]];
    let moved = start.map(|p| [p[0] * 0.9, p[1] - 0.2, p[2]]);
    let radius = [0.05; 6];
    let run = |begun: usize| {
        let mut world = world(&[shape], &[FLOOR]);
        let (mut points, mut previous) = (moved, start);
        let mut garment = Garment::new();
        garment.begin(&world, GROUP, None, &start[..begun], &radius[..begun], &[true; 6][..begun], &[]);
        garment.project(
            &mut world,
            Points { points: &mut points[..3], previous: &mut previous[..3], radius: &radius[..3] },
            1.0,
        );
        (points, previous, world.stats().pushed)
    };
    let (whole, alone) = (run(6), run(3));
    let bits = |points: &[Vec3]| points.iter().flatten().map(|value| value.to_bits()).collect::<Vec<_>>();
    assert_ne!(bits(&whole.0[..3]), bits(&moved[..3]), "the projection moved something");
    assert_eq!(bits(&whole.0), bits(&alone.0), "the points, and those past the prefix are left alone");
    assert_eq!(bits(&whole.1), bits(&alone.1), "their velocities");
    assert_eq!(whole.2, alone.2, "what it counted");
}

fn measure(world: &ColliderWorld, point: &Vec3) -> Penetration {
    world.penetration(&Garment::new(), GROUP.meets, core::slice::from_ref(point), &[0.05], &[true], &[])
}

#[test]
fn penetration_counts_what_the_projection_leaves_out() {
    let mut world = world(&[], &[FLOOR]);
    let mut before = [0.0, 1.0, 0.0];
    let mut point = [0.0, -0.5, 0.0];
    let found = measure(&world, &point);
    assert!(found.environment > 0.5 && found.points == 1, "{found:?}");
    project(&mut world, &mut point, &mut before, 0.05);
    assert_eq!(measure(&world, &point), Penetration::default());
}

#[test]
fn a_point_resting_in_a_surface_slides_along_it_by_a_share_of_the_push() {
    let volume = &FLOOR;
    // Inside the skin (0.03 under the inflated top at 0.05), a push along the floor that dips a little: the dip is
    // dropped, the rest goes by `SLIDE`.
    let slid = slide(volume, 0.05, [0.0, 0.02, 0.0], [1.0, -0.02, 0.0], &LENGTHS);
    assert!((slid[0] - SLIDE).abs() < 1e-6 && slid[1] == 0.0 && slid[2] == 0.0, "{slid:?}");
    // A push out of the surface goes through whole.
    assert_eq!(slide(volume, 0.05, [0.0, 0.02, 0.0], [0.5, 1.0, 0.0], &LENGTHS), [0.5, 1.0, 0.0]);
    // Deeper than a skin the point is held.
    assert_eq!(slide(volume, 0.05, [0.0, -5.0, 0.0], [1.0, 0.0, 0.0], &LENGTHS), [0.0; 3]);
    // From outside, down onto the surface: down to it, and along it for the rest.
    let landed = slide(volume, 0.05, [0.0, 0.5, 0.0], [1.0, -1.0, 0.0], &LENGTHS);
    assert!((landed[0] - 1.0).abs() < 1e-5 && (landed[1] + 0.45).abs() < 1e-5, "{landed:?}");
    // A push that stays out of the box is not touched.
    assert_eq!(slide(volume, 0.05, [0.0, 0.5, 0.0], [1.0, 0.1, 0.0], &LENGTHS), [1.0, 0.1, 0.0]);
}

#[test]
fn a_far_point_is_tethered_to_a_shell_around_the_body_and_a_near_one_is_left() {
    let shape = Shape { a: [0.0, 5.0, 0.0], b: [0.0, 5.0, 0.0], radius: 1.0 };
    let world = world(&[shape], &[FLOOR]);
    assert_eq!(world.silhouette_shell([5.0, 5.0, 0.0], 0.05, &[], 10.0), None, "within reach of the surface");
    let shell = world.silhouette_shell([30.0, 5.0, 0.0], 0.05, &[], 10.0).expect("far from the body");
    assert!((shell[0] - 11.05).abs() < 1e-4 && shell[1] == 5.0, "{shell:?}");
    // A shell point that falls into the floor is lifted out of it, by the top.
    let low = Shape { a: [0.0, 0.5, 0.0], b: [0.0, 0.5, 0.0], radius: 1.0 };
    let world = self::world(&[low], &[FLOOR]);
    let shell = world.silhouette_shell([0.0, 20.0, 40.0], 0.05, &[], 10.0).expect("far");
    assert!(shell[1] > 0.0, "above the floor: {shell:?}");
    // Under the floor a point is brought to its underside, where it already was; from above, to the top.
    assert_eq!(world.feasible([0.0, -5.0, 0.0], [0.0, -20.0, 0.0], 0.05), [0.0, -10.15, 0.0]);
    assert_eq!(world.feasible([0.0, -5.0, 0.0], [0.0, 3.0, 0.0], 0.05), [0.0, 0.05 + SKIN, 0.0]);
}

/// Two capsules side by side, `waist` around x = 0 and `leg` around x = 20, and four points: two pins in the waist, a loose
/// point just inside the surface of each (a skirt's push is capped, so a deeper point is left, see `SKIRT_MAX_PUSH`).
fn pins_in_the_waist() -> (ColliderWorld, [Vec3; 4], [bool; 4]) {
    let waist = Shape { a: [0.0, 0.0, 0.0], b: [0.0, 10.0, 0.0], radius: 5.0 };
    let leg = Shape { a: [20.0, 0.0, 0.0], b: [20.0, 10.0, 0.0], radius: 5.0 };
    let points = [[2.0, 5.0, 0.0], [3.0, 8.0, 0.0], [-4.5, 5.0, 0.0], [24.5, 5.0, 0.0]];
    (world(&[waist, leg], &[]), points, [false, false, true, true])
}

#[test]
fn a_capsule_that_holds_a_pinned_point_is_not_a_collider_of_that_garment() {
    let (mut world, points, loose) = pins_in_the_waist();
    let mut garment = Garment::new();
    assert_eq!(garment.pinned(), None, "nothing is known before the garment's first update");
    garment.begin(&world, GROUP, None, &points, &[0.05; 4], &loose, &[]);
    assert_eq!(garment.pinned(), Some(0b01), "the waist holds the pins, the leg none");
    // The loose point in the waist is left where it is, the one in the leg is pushed out of it.
    let (mut moved, mut before) = (points, points);
    garment.project(&mut world, Points { points: &mut moved, previous: &mut before, radius: &[0.05; 4] }, 1.0);
    assert_eq!(moved[2], points[2], "the waist is not a collider of this garment");
    assert!(moved[3][0] > points[3][0] + 0.3, "the leg still is: {:?}", moved[3]);
    let found = world.penetration(&garment, GROUP.meets, &moved, &[0.05; 4], &loose, &[]);
    assert!(found.body < 0.1, "the measure leaves the excluded capsule out too: {found:?}");
    // Where the pins are found is fixed by the first update: later pins elsewhere change nothing.
    let elsewhere = [[20.0, 5.0, 0.0], [20.0, 8.0, 0.0], points[2], points[3]];
    garment.begin(&world, GROUP, None, &elsewhere, &[0.05; 4], &loose, &[]);
    assert_eq!(garment.pinned(), Some(0b01));
}

#[test]
fn the_hair_and_a_garment_of_another_slot_keep_every_capsule_their_tags_name() {
    let (mut world, points, loose) = pins_in_the_waist();
    let mut dress = Garment::new();
    dress.begin(&world, GROUP, None, &points, &[0.05; 4], &loose, &[]);
    // The hair's roots are carried by the head, so what they sit in is not derived: no exclusion at all.
    let mut hair = Garment::new();
    hair.begin(&world, Contact::hair(BASE_HAIR_REFERENCE), None, &points, &[0.05; 4], &loose, &[]);
    assert_eq!(hair.pinned(), None);
    let (mut moved, mut before) = (points, points);
    hair.project(&mut world, Points { points: &mut moved, previous: &mut before, radius: &[0.05; 4] }, 1.0);
    assert!(moved[2][0] != points[2][0], "the hair is still pushed out of the waist: {:?}", moved[2]);
    // A second dress with its pins in the leg meets the waist.
    let free = [[20.0, 5.0, 0.0], [20.0, 8.0, 0.0], points[2], points[3]];
    let mut second = Garment::new();
    second.begin(&world, GROUP, None, &free, &[0.05; 4], &loose, &[]);
    assert_eq!(second.pinned(), Some(0b10), "its pins are in the leg");
    assert_eq!(dress.pinned(), Some(0b01), "the first garment's set is its own");
}

#[test]
fn a_capsule_with_an_explicit_meets_stays_a_collider_where_the_pins_are() {
    let (mut world, points, loose) = pins_in_the_waist();
    // The waist's descriptor gave `meets`, the leg's did not: only the leg derives the exclusion.
    world.derivable = 0b10;
    let mut garment = Garment::new();
    garment.begin(&world, GROUP, None, &points, &[0.05; 4], &loose, &[]);
    assert_eq!(garment.pinned(), Some(0b01), "the pins are still found in the waist");
    let (mut moved, mut before) = (points, points);
    garment.project(&mut world, Points { points: &mut moved, previous: &mut before, radius: &[0.05; 4] }, 1.0);
    assert!(moved[2][0] < points[2][0] - 0.3, "the waist pushes the loose point out: {:?}", moved[2]);
}
