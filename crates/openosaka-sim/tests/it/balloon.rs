//! Balloon projection on the shop canvas.
use crate::support::tv_overlay::overlay;
use openosaka_scene::overlay::shop::CandidateDisplay;
/// The balloon tip remains attached to the projected anchor as the shop root changes between calls.
#[test]
fn balloon_tip_tracks_the_projected_anchor() {
    let viewport = (800, 600);
    let mut projection = [0.0f32; 16];
    projection[12] = 0.27375;
    projection[13] = 0.21833334;
    projection[15] = 1.0;
    let pixel_x = ((projection[12] + 1.0) * viewport.0 as f32 / 2.0).trunc();
    let pixel_y = ((1.0 - projection[13]) * viewport.1 as f32 / 2.0).trunc();
    for updates in [1, 2, 3] {
        let shop = overlay(viewport, "bodyBlade", CandidateDisplay::Item("BODYBLADE"), updates, 0.0, 0.0);
        let tip = shop.projected_balloon_tip(&crate::support::scene_catalog(), &projection);
        let x = (tip[0] + shop.balloon_root[0]) / 100.0 + viewport.0 as f32 / 2.0;
        let y = viewport.1 as f32 / 2.0 - (tip[1] + shop.balloon_root[1]) / 100.0;
        assert!((x - pixel_x).abs() < 0.001 && (y - pixel_y).abs() < 0.001, "update {updates}: {x}, {y}");
    }
}
