//! `display.render_scale` and `wallpaper.share_scene`: what a presenter shows when its scene target is not as large as its
//! content rectangle.

use openosaka_scene::scene::{MENU_MODELS, MenuScene, MenuView, PreparedScene, SceneAssets, menu_source_scale};

use super::{
    content,
    outputs::{digest, headless},
    with_prepared_scene,
};
use crate::{GpuContext, Presenter, RenderOptions};

const FULL: RenderOptions = RenderOptions { scale_milli: 1000, share_scene: false };

fn scaled(scale_milli: u32) -> RenderOptions {
    RenderOptions { scale_milli, share_scene: false }
}

/// The image a presenter of `size` (surface and canvas) shows with `options`, and the extent of its scene target.
fn shown(
    size: (u32, u32),
    options: RenderOptions,
    assets: &SceneAssets,
    scene: &PreparedScene<'_, '_>,
) -> (Vec<u8>, (u32, u32)) {
    let (mut context, mut presenter) = headless(size);
    presenter.set_render_options(options).unwrap();
    context.draw(&mut presenter, assets, scene, None).unwrap();
    let key = presenter.targets.as_ref().unwrap().key;
    (context.readback_rgba(&mut presenter).unwrap(), (key.width, key.height))
}

/// Peak signal to noise ratio of two RGBA8 images of one size, in dB (colour channels only); infinite when equal.
fn psnr(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    let (mut sum, mut count) = (0.0_f64, 0.0_f64);
    for (a, b) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
        for channel in 0..3 {
            let gap = f64::from(a[channel]) - f64::from(b[channel]);
            sum += gap * gap;
            count += 1.0;
        }
    }
    if sum == 0.0 { f64::INFINITY } else { 10.0 * (255.0 * 255.0 / (sum / count)).log10() }
}

/// The view drawn at a fraction of the size is shown over the whole rectangle: the same picture, softer, and the nearer the
/// fraction is to one the nearer it is to the picture drawn in full. The default scale is the picture it always was.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and a GPU adapter"]
fn a_scaled_view_is_drawn_smaller_and_shown_over_the_whole_rectangle() {
    with_prepared_scene(false, |assets, scene| {
        let size = (1024, 768);
        let (full, extent) = shown(size, FULL, assets, scene);
        assert_eq!(extent, size, "the scene target is the rectangle at full scale");
        let (default, _) = shown(size, RenderOptions::default(), assets, scene);
        assert!(default == full, "the default options draw the picture of full scale");

        let (half, extent) = shown(size, scaled(500), assets, scene);
        assert_eq!(extent, (512, 384));
        let (three_quarters, extent) = shown(size, scaled(750), assets, scene);
        assert_eq!(extent, (768, 576));
        assert_eq!((half.len(), three_quarters.len()), (full.len(), full.len()), "the image is the surface's");
        assert!(half != full && three_quarters != full, "fewer pixels are another picture");

        let (to_half, to_three_quarters) = (psnr(&half, &full), psnr(&three_quarters, &full));
        eprintln!("SCALE psnr against full scale: 0.5 {to_half:.2} dB, 0.75 {to_three_quarters:.2} dB");
        assert!(to_half > 20.0, "the same room: {to_half} dB");
        assert!(to_three_quarters > to_half, "nearer to full: {to_three_quarters} dB against {to_half} dB");

        let (again, _) = shown(size, scaled(500), assets, scene);
        assert!(again == half, "the same scale draws the same picture");
        eprintln!("SCALE digests: full {:016x} half {:016x}", digest(&full), digest(&half));
    });
}

/// A smaller scale than the content rectangle never leaves the bars: the image is the surface's, black around the rectangle.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and a GPU adapter"]
fn a_scaled_view_keeps_the_bars_of_a_surface_of_another_shape() {
    with_prepared_scene(false, |assets, scene| {
        let (mut context, mut presenter) = headless((1024, 768));
        // A wider surface than the 4:3 canvas: bars at both sides.
        presenter.resize(1280, 768).unwrap();
        presenter.set_render_options(scaled(500)).unwrap();
        context.draw(&mut presenter, assets, scene, None).unwrap();
        let image = context.readback_rgba(&mut presenter).unwrap();
        assert_eq!(image.len(), 1280 * 768 * 4);
        let pixel = |x: usize, y: usize| &image[(y * 1280 + x) * 4..(y * 1280 + x) * 4 + 4];
        assert_eq!(pixel(0, 0), [0, 0, 0, 255]);
        assert_eq!(pixel(1279, 767), [0, 0, 0, 255]);
        assert_ne!(pixel(640, 384), [0, 0, 0, 255], "the picture is in the middle");
        assert_eq!(presenter.targets.as_ref().unwrap().rect(), (128, 0, 1024, 768));
    });
}

/// The pixels `with` shows differently from `without` (what a layer drawn over the picture covers), and the fraction of
/// them that `other` has exactly as `with` has.
fn covered_as(with: &[u8], without: &[u8], other: &[u8]) -> (usize, f64) {
    let pixel = |image: &[u8], at: usize| image[at * 4..at * 4 + 4].to_vec();
    let covered: Vec<usize> = (0..with.len() / 4).filter(|&at| pixel(with, at) != pixel(without, at)).collect();
    let same = covered.iter().filter(|&&at| pixel(other, at) == pixel(with, at)).count();
    (covered.len(), same as f64 / covered.len() as f64)
}

/// `image` with each 2x2 block of pixels replaced by its mean: what a layer drawn at half the size and stretched looks like.
fn softened(image: &[u8], width: usize, height: usize) -> Vec<u8> {
    let mut out = image.to_vec();
    for y in (0..height).step_by(2) {
        for x in (0..width).step_by(2) {
            for channel in 0..4 {
                let at = |dx: usize, dy: usize| ((y + dy) * width + x + dx) * 4 + channel;
                let block = [(0, 0), (1, 0), (0, 1), (1, 1)];
                let sum: u32 = block.iter().map(|&(dx, dy)| u32::from(image[at(dx, dy)])).sum();
                for (dx, dy) in block {
                    out[at(dx, dy)] = (sum / 4) as u8;
                }
            }
        }
    }
    out
}

/// The 2D interface is drawn at the full size over the stretched view: where the interface covers the picture the scaled
/// image is the full one, and the interface is not the softened picture that drawing it into the small target would make.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and a GPU adapter"]
fn the_interface_is_drawn_at_the_full_size_over_a_scaled_view() {
    with_prepared_scene(true, |assets, scene| {
        let size = (1024, 768);
        let start = scene.interface_start().expect("the shop overlay is up");
        let (full, _) = shown(size, FULL, assets, scene);
        let (half, extent) = shown(size, scaled(500), assets, scene);
        assert_eq!(extent, (512, 384));
        let draws = scene.draws.len();
        scene.draws.make_mut().truncate(start);
        let (view_only, _) = shown(size, FULL, assets, scene);
        assert!(draws > start && view_only != full, "the interface changes the picture");

        let (covered, sharp) = covered_as(&full, &view_only, &half);
        let (_, soft) = covered_as(&full, &view_only, &softened(&full, size.0 as usize, size.1 as usize));
        eprintln!(
            "SCALE interface: {covered} covered pixels, {sharp:.3} of them as at full scale at 0.5, {soft:.3} if softened"
        );
        assert!(covered > 10_000, "the shop panel is a large part of the picture");
        assert!(sharp > 0.99, "the interface is the full-size one, pixel for pixel: {sharp}");
        assert!(sharp > soft, "which softening the picture would not give: {sharp} against {soft}");
    });
}

/// The same for the overlay scene the window draws its menu with.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and a GPU adapter"]
fn the_menu_is_drawn_at_the_full_size_over_a_scaled_view() {
    let menu_assets = SceneAssets::resolve(content(), MENU_MODELS).unwrap();
    with_prepared_scene(false, |assets, scene| {
        let size = (1024, 768);
        let mut menu = MenuScene::new(&menu_assets).unwrap();
        let view = MenuView {
            viewport: size,
            resolution: 2,
            shape: 1,
            fix: false,
            topmost: false,
            camera: true,
            hirahira: true,
            sound: false,
            balance: 50_000,
            progress: 12.0,
            hover: None,
            keyboard_focus: false,
            dialog: None,
            scale: menu_source_scale(size),
        };
        let panel = menu.prepare(&view).unwrap();
        let overlay = Some((&menu_assets, panel));
        let draw = |options: RenderOptions, overlay| {
            let (mut context, mut presenter) = headless(size);
            presenter.set_render_options(options).unwrap();
            let drawn = context.draw(&mut presenter, assets, scene, overlay).unwrap();
            (context.readback_rgba(&mut presenter).unwrap(), drawn.source_draw_count)
        };
        let (with_menu, draws) = draw(FULL, overlay);
        let (without, view_draws) = draw(FULL, None);
        let (half, half_draws) = draw(scaled(500), overlay);
        assert_eq!(half_draws, draws, "every draw of the view and of the menu is drawn, in one size or the other");
        assert!(draws > view_draws && with_menu != without, "the menu is drawn over the picture");

        let (covered, sharp) = covered_as(&with_menu, &without, &half);
        eprintln!("SCALE menu: {covered} covered pixels, {sharp:.3} of them as at full scale at 0.5");
        assert!(covered > 10_000, "the panel is a large part of the picture");
        assert!(sharp > 0.99, "the menu is the full-size one, pixel for pixel: {sharp}");
    });
}

/// The stage a frame with an interface was drawn into is the next frame's too: a frame without one, drawn after it, shows
/// the stretched view alone, as it does on a presenter that never had an interface.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and a GPU adapter"]
fn a_stage_that_held_an_interface_does_not_leak_into_the_next_frame() {
    with_prepared_scene(true, |assets, scene| {
        let (mut context, mut presenter) = headless((640, 480));
        presenter.set_render_options(scaled(500)).unwrap();
        let drawn = context.draw(&mut presenter, assets, scene, None).unwrap();
        assert_eq!(drawn.source_draw_count, scene.draws.len(), "the whole frame is drawn, in two sizes");
        let with_interface = context.readback_rgba(&mut presenter).unwrap();
        let start = scene.interface_start().unwrap();
        scene.draws.make_mut().truncate(start);
        scene.revision += 1;
        let drawn = context.draw(&mut presenter, assets, scene, None).unwrap();
        assert_eq!(drawn.source_draw_count, start);
        let without = context.readback_rgba(&mut presenter).unwrap();
        assert!(without != with_interface, "the frame changed");
        let (fresh, _) = shown((640, 480), scaled(500), assets, scene);
        assert!(without == fresh, "a stage that held an interface does not leak into the next frame");
    });
}

/// Presenters of one context whose scenes have the same shape share the larger one when they ask to (`share_scene`): the
/// larger draws the frame, the smaller shows it shrunk; without the option each draws its own. A presenter of another shape
/// shares nothing.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and a GPU adapter"]
fn outputs_of_the_same_shape_share_the_larger_scene_when_they_ask_to() {
    with_prepared_scene(false, |assets, scene| {
        let (small_size, large_size) = ((640, 480), (1024, 768));
        let make = |context: &GpuContext, size: (u32, u32), share: bool| {
            let mut presenter = Presenter::offscreen(context, size).unwrap();
            presenter.set_render_options(RenderOptions { scale_milli: 1000, share_scene: share }).unwrap();
            presenter
        };
        let (mut context, first) = headless(small_size);
        let mut small = first;
        small.set_render_options(RenderOptions { scale_milli: 1000, share_scene: true }).unwrap();
        let mut large = make(&context, large_size, true);

        // Both ask: the larger presents first and draws, the smaller finds the larger group at its next frame.
        let large_drawn = context.draw_shared(&mut large, assets, scene, None).unwrap();
        let small_drawn = context.draw_shared(&mut small, assets, scene, None).unwrap();
        assert!(large_drawn.source_draw_count > 0, "the larger scene is drawn");
        assert_eq!(small_drawn.source_draw_count, 0, "the smaller output only shows it");
        let image = context.readback_rgba(&mut small).unwrap();
        assert_eq!(image.len(), 640 * 480 * 4);
        let (mut alone, mut own) = headless(small_size);
        alone.draw(&mut own, assets, scene, None).unwrap();
        let native = alone.readback_rgba(&mut own).unwrap();
        let likeness = psnr(&image, &native);
        eprintln!("SHARE smaller output against its own scene: {likeness:.2} dB");
        assert!(image != native && likeness > 20.0, "the same room, shrunk: {likeness} dB");
        assert!(context.readback_rgba(&mut large).is_ok(), "the larger output is the group's frame");

        // A new revision is drawn once, whichever output presents first.
        scene.revision += 1;
        let first = context.draw_shared(&mut small, assets, scene, None).unwrap();
        let second = context.draw_shared(&mut large, assets, scene, None).unwrap();
        assert!(first.source_draw_count > 0 && second.source_draw_count == 0, "{first:?} {second:?}");

        // Without the option each size draws its own scene, and the images are what each draws alone.
        let (mut context, first) = headless(small_size);
        let mut small = first;
        let mut large = make(&context, large_size, false);
        let drawn = [
            context.draw_shared(&mut large, assets, scene, None).unwrap().source_draw_count,
            context.draw_shared(&mut small, assets, scene, None).unwrap().source_draw_count,
        ];
        assert!(drawn[0] > 0 && drawn[1] > 0, "each size draws its own scene: {drawn:?}");
        assert!(context.readback_rgba(&mut small).unwrap() == native);

        // Another shape is another scene, and so is a larger one than twice: nothing is shared with the first.
        let (mut context, first) = headless(small_size);
        let mut small = first;
        small.set_render_options(RenderOptions { scale_milli: 1000, share_scene: true }).unwrap();
        let mut wide = make(&context, (1280, 720), true);
        let mut huge = make(&context, (1400, 1050), true);
        let drawn = [
            context.draw_shared(&mut wide, assets, scene, None).unwrap().source_draw_count,
            context.draw_shared(&mut huge, assets, scene, None).unwrap().source_draw_count,
            context.draw_shared(&mut small, assets, scene, None).unwrap().source_draw_count,
        ];
        assert!(drawn.iter().all(|&count| count > 0), "other shapes and sizes draw their own: {drawn:?}");
    });
}
