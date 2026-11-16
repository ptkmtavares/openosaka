//! The frames a world publishes: the callback rate, the blend between consecutive frames, the publication span, and what
//! skipping or smoothing a presentation may not change.

use super::*;

/// The modern game clock runs `60 x simulation_speed` callbacks per real second, whatever the pass cadence.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn simulation_speed_scales_the_callback_rate() {
    use std::{
        thread,
        time::{Duration, Instant},
    };
    let rate = |speed_milli: u32| {
        let pointer = super::input::CameraPointer::default();
        let assets = real_assets();
        let mut spec = real_spec(&assets, &pointer, false);
        spec.persistence = None;
        super::build::with_world::<_, crate::WorldError>(spec, |input| {
            let shared = super::shared::Shared::new(false);
            shared.set_speed_milli(speed_milli);
            let wake = |_: super::shared::Wake| true;
            thread::scope(|scope| {
                let _pass = scope
                    .spawn(|| super::passes::modern_passes(input, &shared, &wake, Instant::now(), None, foreground()));
                // The world builds on the pass thread (slow under load): measure from the first game update on.
                let latest = || loop {
                    if let Some(frame) = shared.take() {
                        break frame.updates;
                    }
                    thread::sleep(Duration::from_millis(5));
                };
                while latest() == 0 {}
                let (began, before) = (Instant::now(), latest());
                thread::sleep(Duration::from_secs(3));
                let (elapsed, after) = (began.elapsed(), latest());
                shared.stop.store(true, std::sync::atomic::Ordering::Release);
                shared.finish(false);
                let per_second = (after - before) as f64 / elapsed.as_secs_f64();
                println!("speed {speed_milli}: {per_second:.2} updates/s");
                Ok(per_second)
            })
        })
        .unwrap()
    };
    for (milli, want) in [(500, 30.0), (1000, 60.0), (2500, 150.0)] {
        let got = rate(milli);
        assert!((got / want - 1.0).abs() < 0.03, "speed {milli}: {got} updates/s, want {want}");
    }
}

/// Presentation interpolation: two consecutive frames of a real run blend to exactly the older one at 0, the
/// newer one at 1, and a point between at 0.5; frames of one steady stretch share their drawn structure.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn consecutive_frames_blend_between_their_endpoints() {
    let assets = real_assets();
    let pointer = super::input::CameraPointer::default();
    super::build::with_world::<_, crate::WorldError>(real_spec(&assets, &pointer, true), |input| {
        let mut world = input.build()?;
        for _ in 0..300 {
            world.pass(1, false)?;
        }
        world.pass(1, false)?;
        let mut previous = super::passes::snapshot(&mut world)?;
        let (mut blendable, mut total, mut moved, mut recomposed) = (0, 0, 0, 0);
        for _ in 0..300 {
            world.pass(1, false)?;
            let next = super::passes::snapshot(&mut world)?;
            total += 1;
            fn blend_at<'a, 'b>(
                from: &openosaka_scene::scene::PreparedScene<'a, 'b>,
                to: &openosaka_scene::scene::PreparedScene<'a, 'b>,
                t: f32,
            ) -> Option<openosaka_scene::scene::PreparedScene<'a, 'b>> {
                let mut plan = openosaka_scene::scene::BlendPlan::default();
                if !plan.fit(from, to) {
                    return None;
                }
                let mut out = to.clone();
                plan.apply(from, to, t, &mut out);
                Some(out)
            }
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
                    if matches!(
                        m.shader_family,
                        openosaka_scene::scene::ShaderFamily::Room | openosaka_scene::scene::ShaderFamily::Static
                    ) {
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
                for ((a, b), m) in previous.scene.cloths.iter().zip(&next.scene.cloths).zip(&mid.cloths) {
                    assert_eq!(m.output_vertices().len(), a.output_vertices().len());
                    let _ = b;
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
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn a_camera_drag_keeps_consecutive_frames_blendable() {
    let assets = real_assets();
    let pointer = super::input::CameraPointer::default();
    super::build::with_world::<_, crate::WorldError>(real_spec(&assets, &pointer, true), |input| {
        let mut world = input.build()?;
        for _ in 0..300 {
            world.pass(1, false)?;
        }
        pointer.position(10.0, 10.0);
        pointer.button(true, |_| None);
        world.pass(1, false)?;
        let mut previous = super::passes::snapshot(&mut world)?;
        let identity = |draw: &openosaka_scene::scene::PreparedDraw<'_, '_>| {
            (draw.queue_sequence, draw.material_sequence, draw.mesh_index, draw.submesh_index)
        };
        let mut reordered = 0;
        // One plan serves every pair, as the presenter's does: refitted in its own storage, it must plan what a fresh
        // one plans.
        let mut plan = openosaka_scene::scene::BlendPlan::default();
        // Back and forth, two seconds each way.
        for tick in 0..600 {
            pointer.motion(if (tick / 120) % 2 == 0 { 9.0 } else { -9.0 }, 0.0);
            world.pass(1, false)?;
            let next = super::passes::snapshot(&mut world)?;
            let (from, to) = (&previous.scene, &next.scene);
            assert!(plan.fit(from, to), "drag tick {tick}: the pair does not blend");
            let mut fresh = openosaka_scene::scene::BlendPlan::default();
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
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn blending_a_wide_gap_deforms_much_more_than_a_two_tick_gap() {
    let assets = real_assets();
    let pointer = super::input::CameraPointer::default();
    super::build::with_world::<_, crate::WorldError>(real_spec(&assets, &pointer, true), |input| {
        let mut world = input.build()?;
        for _ in 0..2000 {
            world.pass(1, false)?;
        }
        let mut frames = Vec::new();
        for _ in 0..200 {
            world.pass(1, false)?;
            frames.push(super::passes::snapshot(&mut world)?);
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
                    let mut plan = openosaka_scene::scene::BlendPlan::default();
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
        let (two, ten) = (worst(super::MAX_BLEND_TICKS as usize), worst(10));
        println!("worst palette error: gap 2 {two:.2}, gap 10 {ten:.2}");
        assert!(two * 2.5 < ten, "gap 2 {two} vs gap 10 {ten}");
        Ok(())
    })
    .unwrap();
}

/// With a publish span, a fast run publishes a real state every `MAX_BLEND_TICKS` updates or less, a slow
/// presenter (a poll every four publications) still finds the unseen frame before each one, and the update rate
/// stays `60 x speed`.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn a_fast_run_publishes_frames_at_most_two_updates_apart() {
    use std::{
        thread,
        time::{Duration, Instant},
    };
    let assets = real_assets();
    let pointer = super::input::CameraPointer::default();
    let mut spec = real_spec(&assets, &pointer, false);
    spec.persistence = None;
    spec.visual.secondary_physics = false;
    super::build::with_world::<_, crate::WorldError>(spec, |input| {
        let shared = super::shared::Shared::new(false);
        shared.set_speed_milli(3000);
        shared.set_publish_span(super::MAX_BLEND_TICKS as u32);
        let wake = |_: super::shared::Wake| true;
        thread::scope(|scope| {
            let _pass =
                scope.spawn(|| super::passes::modern_passes(input, &shared, &wake, Instant::now(), None, foreground()));
            let (mut pairs, mut widest, mut first) = (0u32, 0u64, None);
            let (mut last, began) = (0u64, Instant::now());
            while began.elapsed() < Duration::from_secs(4) {
                if let Some(frame) = shared.take() {
                    if first.is_none() && frame.updates > 0 {
                        first = Some((Instant::now(), frame.updates));
                    }
                    if let Some(previous) = frame.previous.as_ref() {
                        pairs += 1;
                        widest = widest.max(frame.updates - previous.updates);
                    }
                    last = frame.updates;
                }
                thread::sleep(Duration::from_millis(40));
            }
            shared.stop.store(true, std::sync::atomic::Ordering::Release);
            shared.finish(false);
            let (at, from) = first.expect("the run published frames");
            let rate = (last - from) as f64 / at.elapsed().as_secs_f64().max(1e-9);
            println!("pairs {pairs}, widest {widest}, rate {rate:.1}/s");
            assert!(pairs > 20 && widest <= super::MAX_BLEND_TICKS, "pairs {pairs} widest {widest}");
            Ok(())
        })
    })
    .unwrap();
}

/// Skipping the frame build of some passes (wallpaper on-demand preparation) must not touch the simulation or
/// the frames of the passes that do prepare.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn skipped_presentations_do_not_change_simulation_or_later_frames() {
    use super::diagnostics::{frame_digest, state_line};
    let assets = real_assets();
    let run = |skip: bool| {
        let pointer = super::input::CameraPointer::default();
        super::build::with_world::<_, crate::WorldError>(real_spec(&assets, &pointer, true), |input| {
            let mut world = input.build()?;
            let mut digests = Vec::new();
            for pass in 0..900_u64 {
                world.set_prepare_presentation(!skip || pass % 3 == 0);
                world.pass(1, false)?;
                if pass % 3 == 0 {
                    digests.push((pass, frame_digest(world.presentation.as_ref().unwrap())));
                }
            }
            Ok((state_line(&world.sim), digests))
        })
        .unwrap()
    };
    let (state_a, frames_a) = run(false);
    let (state_b, frames_b) = run(true);
    assert_eq!(state_a, state_b);
    assert_eq!(frames_a, frames_b);
}

/// Real autonomous chain (walk arrivals, door handoffs, actions) at one pass per update: the committed camera
/// words (what the profile save writes) and the whole sim state line are the same with smooth transitions on and
/// off, and an off/off control is identical too. Presentation may differ; authoritative state may not.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn smooth_transitions_leave_committed_camera_and_sim_state_authoritative() {
    let assets = real_assets();
    let run = |smooth: bool| {
        let pointer = super::input::CameraPointer::default();
        super::build::with_world::<_, crate::WorldError>(real_spec(&assets, &pointer, smooth), |input| {
            let mut world = input.build()?;
            let mut states = Vec::new();
            for update in 1..=700_u64 {
                world.pass(1, update % 100 == 0)?;
                if update % 100 == 0 {
                    states.push(world.presentation_state.clone().unwrap());
                }
            }
            Ok((world.scene.committed_camera_words(), states))
        })
        .unwrap()
    };
    let off = run(false);
    assert_eq!(off, run(false), "off/off control is deterministic");
    assert_eq!(off, run(true), "smooth transitions changed authoritative camera/sim state");
}

/// `smooth_transitions=off` is the Original path: every published bone is the authoritative scalar set, bit for bit,
/// the smoother's world-frame state is never touched, and the simulation (sim state line, committed camera) is
/// identical to the on-mode run, so the layer cannot change gameplay.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn smooth_transitions_off_publishes_the_authoritative_pose_bit_for_bit() {
    let assets = real_assets();
    let run = |smooth: bool| {
        let pointer = super::input::CameraPointer::default();
        super::build::with_world::<_, crate::WorldError>(real_spec(&assets, &pointer, smooth), |input| {
            let mut world = input.build()?;
            let (mut states, mut compared, mut differing) = (Vec::new(), 0, 0);
            for update in 1..=700_u64 {
                world.pass(1, update % 100 == 0)?;
                if update % 100 == 0 {
                    states.push(world.presentation_state.clone().unwrap());
                }
                let pose = world.sim.actor().pose.osaka();
                assert_eq!(world.transition.samples().len(), pose.len());
                for (sample, transform) in world.transition.samples().iter().zip(pose) {
                    compared += 1;
                    differing += usize::from(sample.scalars.map(f32::to_bits) != transform.scalars().map(f32::to_bits));
                }
                if !smooth {
                    assert!(
                        world.transition.frames_untouched(),
                        "off mode touched the smoother's frames at update {update}"
                    );
                }
            }
            Ok((world.scene.committed_camera_words(), states, compared, differing))
        })
        .unwrap()
    };
    let off = run(false);
    assert!(off.2 > 0);
    assert_eq!(off.3, 0, "off mode published {} bones that differ from the authoritative pose", off.3);
    let on = run(true);
    assert!(on.3 > 0, "the control (on) must actually present something different, else the check proves nothing");
    assert_eq!((&off.0, &off.1), (&on.0, &on.1), "the layer changed authoritative camera/sim state");
}
