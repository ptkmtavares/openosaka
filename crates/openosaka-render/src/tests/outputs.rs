//! Presenters that share one context, as the outputs of a wallpaper do: what each of them draws, and what drawing all
//! of them costs.

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    time::Instant,
};

use openosaka_config::Backend;
use openosaka_scene::scene::{PreparedScene, SceneAssets};

use super::with_prepared_scene;
use crate::{GpuContext, GpuProfile, Presenter, TextureSampling};

/// One output: the extent of its surface and the virtual canvas whose aspect the scene keeps.
type Output = ((u32, u32), (u32, u32));

/// Four outputs: two alike, one whose surface is wider than the canvas (the same content rectangle as the first two, in
/// another surface), and a larger one (another content rectangle). The test scene is projected for a 4:3 canvas.
const OUTPUTS: [Output; 4] =
    [((640, 480), (640, 480)), ((640, 480), (640, 480)), ((800, 480), (640, 480)), ((1024, 768), (1024, 768))];

pub(super) fn headless(size: (u32, u32)) -> (GpuContext, Presenter) {
    GpuContext::headless(size, Backend::Auto, GpuProfile::Interactive, TextureSampling::LEVEL_ZERO).unwrap()
}

/// The presenter of `output` in `context`.
fn presenter(context: &GpuContext, (surface, canvas): Output) -> Presenter {
    let mut presenter = Presenter::offscreen(context, surface).unwrap();
    presenter.set_canvas(canvas).unwrap();
    presenter
}

/// The image `output` shows when it is the only one: a context of its own.
fn alone(output: Output, assets: &SceneAssets, scene: &PreparedScene<'_, '_>) -> Vec<u8> {
    let (mut context, mut presenter) = headless(output.0);
    presenter.set_canvas(output.1).unwrap();
    context.draw(&mut presenter, assets, scene, None).unwrap();
    context.readback_rgba(&mut presenter).unwrap()
}

/// A stable digest of an image, to compare runs of two builds.
pub(super) fn digest(image: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    image.hash(&mut hasher);
    hasher.finish()
}

/// Draws `scene` to every presenter in order, as a wallpaper does for the outputs of one frame; the number of source draws
/// each presenter's call issued.
fn draw_all(
    context: &mut GpuContext,
    presenters: &mut [Presenter],
    assets: &SceneAssets,
    scene: &PreparedScene<'_, '_>,
    shared: bool,
) -> Vec<usize> {
    presenters
        .iter_mut()
        .map(|presenter| {
            let drawn = if shared {
                context.draw_shared(presenter, assets, scene, None)
            } else {
                context.draw(presenter, assets, scene, None)
            };
            drawn.unwrap().source_draw_count
        })
        .collect()
}

/// The presenters of `OUTPUTS` in one context.
fn presenters(context: &GpuContext, first: Presenter) -> Vec<Presenter> {
    let mut presenters = vec![first];
    presenters.extend(OUTPUTS[1..].iter().map(|&output| presenter(context, output)));
    presenters
}

/// Outputs of one context draw what each draws alone, whether their content rectangles match or not, and whether each
/// draws the scene itself or the outputs share it. Prints the digest of every image (`OUTPUT <n> <digest>`), which two
/// builds compare.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and a GPU adapter"]
fn outputs_of_one_context_draw_the_images_they_draw_alone() {
    with_prepared_scene(false, |assets, scene| {
        let expected: Vec<_> = OUTPUTS.iter().map(|&output| alone(output, assets, scene)).collect();
        assert!(expected[0] == expected[1], "two alike outputs show the same image");
        for shared in [false, true] {
            let (mut context, first) = headless(OUTPUTS[0].0);
            let mut presenters = presenters(&context, first);
            for (index, (presenter, expected)) in presenters.iter_mut().zip(&expected).enumerate() {
                // Read right after the draw: presenters of one rectangle draw into one target, so a later draw of
                // another replaces the frame this one showed.
                if shared {
                    context.draw_shared(presenter, assets, scene, None).unwrap();
                } else {
                    context.draw(presenter, assets, scene, None).unwrap();
                }
                let image = context.readback_rgba(presenter).unwrap();
                eprintln!("OUTPUT {index} shared={shared} {:016x}", digest(&image));
                assert!(&image == expected, "output {index} (shared {shared}) draws another image than it does alone");
            }
        }
    });
}

/// Outputs with the same content rectangle (the first three: the third has a wider surface) draw a frame once between
/// them, the larger fourth draws it for itself, and a new revision is drawn again, once. A frame is readable from its
/// presenter only while the group's target still holds it, and a plain `draw` leaves nothing for the others to reuse.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and a GPU adapter"]
fn outputs_with_one_content_rectangle_draw_a_frame_once() {
    with_prepared_scene(false, |assets, scene| {
        let expected: Vec<_> = OUTPUTS.iter().map(|&output| alone(output, assets, scene)).collect();
        let (mut context, first) = headless(OUTPUTS[0].0);
        let mut presenters = presenters(&context, first);
        let drawn = draw_all(&mut context, &mut presenters, assets, scene, true);
        assert!(drawn[0] > 0 && drawn[3] > 0, "the first of each group draws the scene: {drawn:?}");
        assert_eq!((drawn[1], drawn[2]), (0, 0), "the others of the group only present it: {drawn:?}");

        scene.revision += 1;
        let order = [2, 0, 3, 1];
        let drawn: Vec<_> = order
            .map(|index| context.draw_shared(&mut presenters[index], assets, scene, None).unwrap().source_draw_count)
            .to_vec();
        assert!(
            drawn[0] > 0 && drawn[2] > 0 && drawn[1] == 0 && drawn[3] == 0,
            "a new revision is drawn once: {drawn:?}"
        );
        for (index, presenter) in presenters.iter_mut().enumerate() {
            assert!(context.readback_rgba(presenter).unwrap() == expected[index], "output {index}");
        }

        scene.revision += 1;
        context.draw_shared(&mut presenters[0], assets, scene, None).unwrap();
        assert!(
            context.readback_rgba(&mut presenters[1]).is_err(),
            "output 1's frame is no longer in the group's target"
        );
        assert!(context.readback_rgba(&mut presenters[0]).unwrap() == expected[0]);
        assert_eq!(context.draw_shared(&mut presenters[1], assets, scene, None).unwrap().source_draw_count, 0);
        assert!(context.readback_rgba(&mut presenters[1]).unwrap() == expected[1]);

        let plain = context.draw(&mut presenters[0], assets, scene, None).unwrap().source_draw_count;
        let after = context.draw_shared(&mut presenters[1], assets, scene, None).unwrap().source_draw_count;
        assert!(plain > 0 && after > 0, "a plain draw is not a frame to reuse: {plain} {after}");
    });
}

/// The CPU and GPU cost of drawing a play frame (73 submeshes) to several outputs of the same content rectangle, a fresh
/// revision each frame as every blended present has: the time per frame of whole batches, the GPU drained at the end of
/// each, the fastest and the median batch. Run with `cargo nextest run -p openosaka-render --release --profile tier2
/// --run-ignored all --no-capture outputs_draw_cost`.
#[test]
#[ignore = "bench: needs imported content (OPENOSAKA_CONTENT) and a GPU adapter"]
fn outputs_draw_cost_is_reported() {
    const BATCHES: usize = 25;
    const FRAMES: u32 = 100;
    const SIZE: (u32, u32) = (1440, 1080);
    with_prepared_scene(false, |assets, scene| {
        scene.draws.make_mut().truncate(73);
        for (outputs, shared) in (1..=3).flat_map(|outputs| [(outputs, false), (outputs, true)]) {
            let (mut context, first) = headless(SIZE);
            let mut presenters = vec![first];
            presenters.extend((1..outputs).map(|_| presenter(&context, (SIZE, SIZE))));
            let mut batches = Vec::with_capacity(BATCHES);
            for batch in 0..=BATCHES {
                let start = Instant::now();
                for _ in 0..FRAMES {
                    scene.revision += 1;
                    for presenter in &mut presenters {
                        let drawn = if shared {
                            context.draw_shared(presenter, assets, scene, None)
                        } else {
                            context.draw(presenter, assets, scene, None)
                        };
                        drawn.unwrap();
                    }
                }
                context.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                if batch > 0 {
                    batches.push(start.elapsed().as_secs_f64() * 1e6 / f64::from(FRAMES));
                }
            }
            batches.sort_by(f64::total_cmp);
            eprintln!(
                "BENCH {} {SIZE:?} outputs={outputs} shared={shared}: min {:.1} us/frame, median {:.1}",
                context.device_name(),
                batches[0],
                batches[BATCHES / 2],
            );
        }
    });
}
