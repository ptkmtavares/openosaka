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

fn headless(size: (u32, u32)) -> (GpuContext, Presenter) {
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
fn digest(image: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    image.hash(&mut hasher);
    hasher.finish()
}

/// Outputs of one context draw what each draws alone, whether their content rectangles match or not. Prints the digest of
/// every image (`OUTPUT <n> <digest>`), which two builds compare.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and a GPU adapter"]
fn outputs_of_one_context_draw_the_images_they_draw_alone() {
    with_prepared_scene(false, |assets, scene| {
        let expected: Vec<_> = OUTPUTS.iter().map(|&output| alone(output, assets, scene)).collect();
        let (mut context, first) = headless(OUTPUTS[0].0);
        let mut presenters = vec![first];
        presenters.extend(OUTPUTS[1..].iter().map(|&output| presenter(&context, output)));
        for presenter in &mut presenters {
            context.draw(presenter, assets, scene, None).unwrap();
        }
        for (index, (presenter, expected)) in presenters.iter_mut().zip(&expected).enumerate() {
            let image = context.readback_rgba(presenter).unwrap();
            eprintln!("OUTPUT {index} {:016x}", digest(&image));
            assert!(&image == expected, "output {index} draws another image than it does alone");
        }
        assert!(expected[0] == expected[1], "two alike outputs show the same image");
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
        for outputs in 1..=3 {
            let (mut context, first) = headless(SIZE);
            let mut presenters = vec![first];
            presenters.extend((1..outputs).map(|_| presenter(&context, (SIZE, SIZE))));
            let mut batches = Vec::with_capacity(BATCHES);
            for batch in 0..=BATCHES {
                let start = Instant::now();
                for _ in 0..FRAMES {
                    scene.revision += 1;
                    for presenter in &mut presenters {
                        context.draw(presenter, assets, scene, None).unwrap();
                    }
                }
                context.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                if batch > 0 {
                    batches.push(start.elapsed().as_secs_f64() * 1e6 / f64::from(FRAMES));
                }
            }
            batches.sort_by(f64::total_cmp);
            eprintln!(
                "BENCH {} {SIZE:?} outputs={outputs}: min {:.1} us/frame, median {:.1}",
                context.device_name(),
                batches[0],
                batches[BATCHES / 2],
            );
        }
    });
}
