//! A resolution change reprojecting the shown frame: the camera view, the palettes and the simulation stay, the
//! projection follows the canvas.

use openosaka_runtime::{CameraPointer, MenuCommand, WorldError, snapshot, with_world};
use openosaka_scene::scene::ShaderFamily;
use openosaka_testkit::Scratch;

use crate::support::real_spec;

/// Catch-up callbacks (several updates in one pass) then a paused Resolution change: the shown frame keeps its
/// camera view, palettes and metadata and only its projection (and revision) change; no simulation time passes.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn catch_up_then_resolution_reprojects_the_shown_frame_only() {
    let scratch = Scratch::new("reproject");
    let pointer = CameraPointer::default();
    with_world::<_, WorldError>(real_spec(&scratch, &pointer, true), |input| {
        let mut world = input.build()?;
        for _ in 0..40 {
            world.pass(1, false)?;
        }
        // 55 ms of backlog: three callbacks; the shown frame is the last one.
        let before = world.sim.updates();
        world.pass(3, false)?;
        assert_eq!(world.sim.updates() - before, 3, "three callbacks are three updates");
        let mut shown = snapshot(&mut world)?;
        let (updates_now, rng_now) = (world.sim.updates(), world.sim.rng_state());
        let (view, palette, old_projection, old_revision) = (
            shown.scene.camera.view,
            shown.scene.palette_rows.clone(),
            shown.scene.camera.projection,
            shown.scene.revision,
        );
        let shown_updates = shown.updates;
        let old_canvas = shown.canvas;
        world.apply_menu(MenuCommand::Resolution(2))?;
        world.canvas_move()?.apply(&mut shown);
        assert_ne!(shown.canvas, old_canvas, "the frame moves to the canvas it was reprojected for");
        assert_eq!(shown.canvas, world.canvas());
        assert_eq!((world.sim.updates(), world.sim.rng_state()), (updates_now, rng_now));
        assert_eq!(shown.updates, shown_updates);
        assert_eq!(shown.scene.camera.view, view);
        assert_eq!(shown.scene.palette_rows, palette);
        assert_ne!(shown.scene.camera.projection, old_projection);
        // Only the aspect moved: the shown frame keeps its own FOV, whatever the live zoom did after it.
        assert_eq!(shown.scene.camera.projection[5].to_bits(), old_projection[5].to_bits());
        assert_eq!(shown.scene.camera.projection[0].to_bits(), (old_projection[5] / 1.25).to_bits());
        assert!(shown.scene.revision > old_revision);
        let skin = shown.scene.draws.iter().find(|d| d.shader_family == ShaderFamily::Skin3).unwrap();
        assert_eq!(skin.matrix_rows, shown.scene.projection_rows);
        Ok(())
    })
    .unwrap();
}

/// Startup paused, small -> big -> small (and a different aspect) without a simulation callback. The renderer
/// requires dynamic c4 rows to equal generated PV exactly, not the near-equal clip-X rescale of the old PV.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn successive_paused_resolution_changes_keep_dynamic_c4_exactly_generated_pv() {
    let scratch = Scratch::new("reproject-paused");
    let pointer = CameraPointer::default();
    with_world::<_, WorldError>(real_spec(&scratch, &pointer, true), |input| {
        let mut world = input.build()?;
        world.apply_menu(MenuCommand::Resolution(0))?;
        let mut shown = world.initial_frame()?;
        let (updates, rng, view, fov) =
            (world.sim.updates(), world.sim.rng_state(), shown.scene.camera.view, shown.scene.camera.projection[5]);
        for resolution in [1, 0, 2, 0, 1, 0] {
            world.apply_menu(MenuCommand::Resolution(resolution))?;
            shown.scene.reproject(&world.reprojection()?);
            assert_eq!((world.sim.updates(), world.sim.rng_state()), (updates, rng));
            assert_eq!(shown.scene.camera.view, view);
            assert_eq!(shown.scene.camera.projection[5].to_bits(), fov.to_bits());
            let dynamic: Vec<_> =
                shown.scene.draws.iter().filter(|draw| draw.shader_family == ShaderFamily::Dynamic).collect();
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
