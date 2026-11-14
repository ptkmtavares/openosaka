//! The canvas: window sizes, the projection of each window config, and a resolution change reprojecting the shown frame.

use super::*;
use crate::world::canvas::{projection, window_size};

#[test]
fn window_size_matches_native_windowed_selector_values() {
    assert_eq!(window_size(0).unwrap(), (640, 480));
    assert_eq!(window_size(1).unwrap(), (800, 600));
    assert_eq!(window_size(2).unwrap(), (1280, 1024));
    // `Window&Clip` (`0045a550` true) is the square table; its masks are `clipper_<n>_<n>`.
    assert_eq!(
        [0, 1, 2].map(|config| super::canvas::window_size_for(config, true).unwrap()),
        [(640, 640), (800, 800), (1200, 1200)]
    );
    assert_eq!(super::canvas::window_size_for(1, false).unwrap(), (800, 600));
    assert!(super::canvas::window_size_for(3, true).is_err());
}

/// Original `P.vt[+0x2c]() / P.vt[+0x30]()` aspect per `WindowConfig`.
#[test]
fn projection_aspect_is_the_canvas_ratio_per_window_config() {
    for (config, bits) in [(0, 0x3faa_aaab), (1, 0x3faa_aaab), (2, 0x3fa0_0000)] {
        let steady = projection(window_size(config).unwrap());
        assert_eq!(steady.aspect.to_bits(), bits, "WindowConfig {config}");
        assert_eq!(
            (steady.fov_factor.to_bits(), steady.near.to_bits(), steady.far.to_bits()),
            (0x3989_421d, 0x42c8_0000, 0x461c_4000)
        );
    }
}

/// Catch-up callbacks (several updates in one pass) then a paused Resolution change: the shown frame keeps its
/// camera view, palettes and metadata and only its projection (and revision) change; no simulation time passes.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn catch_up_then_resolution_reprojects_the_shown_frame_only() {
    let assets = real_assets();
    let pointer = super::input::CameraPointer::default();
    super::build::with_world::<_, crate::WorldError>(real_spec(&assets, &pointer, true), |input| {
        let mut world = input.build()?;
        for _ in 0..40 {
            world.pass(1, false)?;
        }
        // 55 ms of backlog: three callbacks; the shown frame is the last one.
        assert!(world.pass(3, false)? > 1);
        let mut shown = super::passes::snapshot(&mut world)?;
        let (updates_now, rng_now) = (world.sim.updates(), world.sim.rng_state());
        let (view, palette, old_projection, old_revision) = (
            shown.scene.camera.view,
            shown.scene.palette_rows.clone(),
            shown.scene.camera.projection,
            shown.scene.revision,
        );
        let shown_updates = shown.updates;
        world.apply_menu(super::shared::MenuCommand::Resolution(2))?;
        let to = world.reprojection()?;
        shown.scene.reproject(&to);
        assert_eq!((world.sim.updates(), world.sim.rng_state()), (updates_now, rng_now));
        assert_eq!(shown.updates, shown_updates);
        assert_eq!(shown.scene.camera.view, view);
        assert_eq!(shown.scene.palette_rows, palette);
        assert_ne!(shown.scene.camera.projection, old_projection);
        // Only the aspect moved: the shown frame keeps its own FOV, whatever the live zoom did after it.
        assert_eq!(shown.scene.camera.projection[5].to_bits(), old_projection[5].to_bits());
        assert_eq!(shown.scene.camera.projection[0].to_bits(), (old_projection[5] / 1.25).to_bits());
        assert!(shown.scene.revision > old_revision);
        let skin =
            shown.scene.draws.iter().find(|d| d.shader_family == openosaka_scene::scene::ShaderFamily::Skin3).unwrap();
        assert_eq!(skin.matrix_rows, shown.scene.projection_rows);
        Ok(())
    })
    .unwrap();
}

/// Startup paused, small -> big -> small (and a different aspect) without a simulation callback. The renderer
/// requires dynamic c4 rows to equal generated PV exactly, not the near-equal clip-X rescale of the old PV.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn successive_paused_resolution_changes_keep_dynamic_c4_exactly_generated_pv() {
    let assets = real_assets();
    let pointer = super::input::CameraPointer::default();
    super::build::with_world::<_, crate::WorldError>(real_spec(&assets, &pointer, true), |input| {
        let mut world = input.build()?;
        world.apply_menu(super::shared::MenuCommand::Resolution(0))?;
        let mut shown = world.initial_frame()?;
        let (updates, rng, view, fov) =
            (world.sim.updates(), world.sim.rng_state(), shown.scene.camera.view, shown.scene.camera.projection[5]);
        for resolution in [1, 0, 2, 0, 1, 0] {
            world.apply_menu(super::shared::MenuCommand::Resolution(resolution))?;
            shown.scene.reproject(&world.reprojection()?);
            assert_eq!((world.sim.updates(), world.sim.rng_state()), (updates, rng));
            assert_eq!(shown.scene.camera.view, view);
            assert_eq!(shown.scene.camera.projection[5].to_bits(), fov.to_bits());
            let dynamic: Vec<_> = shown
                .scene
                .draws
                .iter()
                .filter(|draw| draw.shader_family == openosaka_scene::scene::ShaderFamily::Dynamic)
                .collect();
            assert!(!dynamic.is_empty(), "startup fixture must exercise the renderer's dynamic c4 contract");
            for draw in dynamic {
                assert_eq!(
                    draw.matrix_rows, shown.scene.pv_rows,
                    "resolution {resolution}: dynamic c4 must equal generated PV"
                );
            }
        }
        Ok(())
    })
    .unwrap();
}
