//! The frames a world publishes: the blend between consecutive frames, what a wide gap costs, and where the first walk
//! starts.

use openosaka_scene::animation::BlendPlan;
use openosaka_scene::scene::{PreparedDraw, PreparedScene, ShaderFamily};
use openosaka_testkit::Scratch;

use openosaka_runtime::{CameraPointer, MAX_BLEND_TICKS, WorldError, snapshot, with_world};

use crate::support::real_spec;

/// `to` blended with `from` at `t`, or `None` when the pair does not blend.
fn blend_at<'a, 'b>(from: &PreparedScene<'a, 'b>, to: &PreparedScene<'a, 'b>, t: f32) -> Option<PreparedScene<'a, 'b>> {
    let mut plan = BlendPlan::default();
    if !plan.fit(from, to) {
        return None;
    }
    let mut out = to.clone();
    plan.apply(from, to, t, &mut out);
    Some(out)
}

/// Presentation interpolation: two consecutive frames of a real run blend to exactly the older one at 0, the
/// newer one at 1, and a point between at 0.5; frames of one steady stretch share their drawn structure.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn consecutive_frames_blend_between_their_endpoints() {
    let scratch = Scratch::new("blend-endpoints");
    let pointer = CameraPointer::default();
    with_world::<_, WorldError>(real_spec(&scratch, &pointer, true), |input| {
        let mut world = input.build()?;
        for _ in 0..300 {
            world.pass(1, false)?;
        }
        world.pass(1, false)?;
        let mut previous = snapshot(&mut world)?;
        let (mut blendable, mut total, mut moved, mut recomposed) = (0, 0, 0, 0);
        for _ in 0..300 {
            world.pass(1, false)?;
            let next = snapshot(&mut world)?;
            total += 1;
            if let (Some(at0), Some(mid), Some(at1)) = (
                blend_at(&previous.scene, &next.scene, 0.0),
                blend_at(&previous.scene, &next.scene, 0.5),
                blend_at(&previous.scene, &next.scene, 1.0),
            ) {
                blendable += 1;
                for (((a, b), m), (z, o)) in previous
                    .scene
                    .draws
                    .iter()
                    .zip(&next.scene.draws)
                    .zip(&mid.draws)
                    .zip(at0.draws.iter().zip(&at1.draws))
                {
                    assert_eq!(z.matrix_rows, a.matrix_rows);
                    assert_eq!(o.matrix_rows, b.matrix_rows);
                    assert!(m.matrix_rows.iter().flatten().chain(&m.world).all(|v| v.is_finite()));
                    moved += usize::from(a.matrix_rows != b.matrix_rows);
                    if matches!(m.shader_family, ShaderFamily::Room | ShaderFamily::Static) {
                        // Room/static draws are rebuilt from the mixed world transform and camera.
                        let product = openosaka_core::math::multiply(
                            &openosaka_core::math::multiply(&m.world, &mid.camera.view),
                            &mid.camera.projection,
                        );
                        let rows: [[f32; 4]; 4] =
                            std::array::from_fn(|row| std::array::from_fn(|column| product[column * 4 + row]));
                        assert_eq!(m.matrix_rows, rows);
                        recomposed += 1;
                    }
                }
                // Bones keep their length: the halfway palette's basis lengths are the mix of the two ends'.
                let lengths = |rows: &[[f32; 4]; 3]| -> [f32; 3] {
                    std::array::from_fn(|j| (0..3).map(|i| rows[i][j] * rows[i][j]).sum::<f32>().sqrt())
                };
                assert_eq!(at0.palette_rows, previous.scene.palette_rows);
                assert_eq!(at1.palette_rows, next.scene.palette_rows);
                for ((a, b), m) in
                    previous.scene.palette_rows.iter().zip(&next.scene.palette_rows).zip(&mid.palette_rows)
                {
                    for ((la, lb), lm) in lengths(a).into_iter().zip(lengths(b)).zip(lengths(m)) {
                        let expected = (la + lb) / 2.0;
                        assert!((lm - expected).abs() <= 2e-3 * expected.max(1.0), "bone length {la} {lb} -> {lm}");
                    }
                }
                for (a, m) in previous.scene.cloths.iter().zip(&mid.cloths) {
                    assert_eq!(m.output_vertices().len(), a.output_vertices().len());
                }
            }
            previous = next;
        }
        println!("blendable {blendable}/{total}, moved draws {moved}, recomposed {recomposed}");
        assert!(blendable * 10 >= total * 9 && moved > 0 && recomposed > 0);
        Ok(())
    })
    .unwrap();
}

/// A camera drag reorders the draws by depth from one update to the next; every consecutive pair still blends, and
/// the blend starts each draw from that same draw of the older frame.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_camera_drag_keeps_consecutive_frames_blendable() {
    let scratch = Scratch::new("blend-drag");
    let pointer = CameraPointer::default();
    with_world::<_, WorldError>(real_spec(&scratch, &pointer, true), |input| {
        let mut world = input.build()?;
        for _ in 0..300 {
            world.pass(1, false)?;
        }
        pointer.position(10.0, 10.0);
        pointer.button(true, |_| None);
        world.pass(1, false)?;
        let mut previous = snapshot(&mut world)?;
        let identity = |draw: &PreparedDraw<'_, '_>| {
            (draw.queue_sequence, draw.material_sequence, draw.mesh_index, draw.submesh_index)
        };
        let mut reordered = 0;
        // One plan serves every pair, as the presenter's does: refitted in its own storage, it must plan what a fresh
        // one plans.
        let mut plan = BlendPlan::default();
        // Back and forth, two seconds each way.
        for tick in 0..600 {
            pointer.motion(if (tick / 120) % 2 == 0 { 9.0 } else { -9.0 }, 0.0);
            world.pass(1, false)?;
            let next = snapshot(&mut world)?;
            let (from, to) = (&previous.scene, &next.scene);
            assert!(plan.fit(from, to), "drag tick {tick}: the pair does not blend");
            let mut fresh = BlendPlan::default();
            assert!(fresh.fit(from, to));
            if from.draws.iter().zip(&to.draws).any(|(a, b)| identity(a) != identity(b)) {
                reordered += 1;
            }
            let mut start = to.clone();
            plan.apply(from, to, 0.0, &mut start);
            let mut middle = to.clone();
            plan.apply(from, to, 0.5, &mut middle);
            let mut middle_fresh = to.clone();
            fresh.apply(from, to, 0.5, &mut middle_fresh);
            for (a, b) in middle.draws.iter().zip(&middle_fresh.draws) {
                assert_eq!(
                    (a.matrix_rows, a.world, a.material_rgba),
                    (b.matrix_rows, b.world, b.material_rgba),
                    "drag tick {tick}: a refitted plan blends another way than a fresh one"
                );
            }
            assert_eq!(middle.palette_rows, middle_fresh.palette_rows);
            for draw in &start.draws {
                let source = from.draws.iter().find(|a| identity(a) == identity(draw)).expect("the same draw");
                assert_eq!(draw.matrix_rows, source.matrix_rows, "drag tick {tick}: a draw starts from another draw");
            }
            previous = next;
        }
        assert!(reordered > 0, "the drag never reordered the draws");
        Ok(())
    })
    .unwrap();
}

/// Blending two skin palettes misses the arc the bones follow by about the square of the turn between them, so
/// the error against the real intermediate tick grows quickly with the gap: that is why a blend never spans more
/// than `MAX_BLEND_TICKS` updates.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn blending_a_wide_gap_deforms_much_more_than_a_two_tick_gap() {
    let scratch = Scratch::new("blend-gap");
    let pointer = CameraPointer::default();
    with_world::<_, WorldError>(real_spec(&scratch, &pointer, true), |input| {
        let mut world = input.build()?;
        for _ in 0..2000 {
            world.pass(1, false)?;
        }
        let mut frames = Vec::new();
        for _ in 0..200 {
            world.pass(1, false)?;
            frames.push(snapshot(&mut world)?);
        }
        let probes = [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let apply = |m: &[[f32; 4]; 3], p: &[f32; 3]| -> [f32; 3] {
            std::array::from_fn(|i| m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2] + m[i][3])
        };
        let dist =
            |a: [f32; 3], b: [f32; 3]| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
        let worst = |gap: usize| {
            let mut worst = 0.0f32;
            for k in 0..frames.len() - gap {
                for j in 1..gap {
                    let (from, to) = (&frames[k].scene, &frames[k + gap].scene);
                    let mut plan = BlendPlan::default();
                    assert!(plan.fit(from, to));
                    let mut blend = to.clone();
                    plan.apply(from, to, j as f32 / gap as f32, &mut blend);
                    for (m, truth) in blend.palette_rows.iter().zip(&frames[k + j].scene.palette_rows) {
                        for p in &probes {
                            worst = worst.max(dist(apply(m, p), apply(truth, p)));
                        }
                    }
                }
            }
            worst
        };
        let (two, ten) = (worst(MAX_BLEND_TICKS as usize), worst(10));
        println!("worst palette error: gap 2 {two:.2}, gap 10 {ten:.2}");
        assert!(two * 2.5 < ten, "gap 2 {two} vs gap 10 {ten}");
        Ok(())
    })
    .unwrap();
}

/// Where Osaka's body starts is not motion: the first updates of the world, with smoothing on, never launch koshi
/// farther than the source's own travel over the same window.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn first_walk_does_not_extrapolate_constructor_placement_as_motion() {
    use openosaka_core::math::{bind_matrix, inverse, multiply};
    let scratch = Scratch::new("first-walk");
    let run = |smooth| {
        let pointer = CameraPointer::default();
        with_world::<_, WorldError>(real_spec(&scratch, &pointer, smooth), |input| {
            let source = input.assets;
            let mut world = input.build()?;
            let mut positions = Vec::new();
            for _ in 0..11 {
                world.pass(1, false)?;
                let shown = snapshot(&mut world)?;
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
