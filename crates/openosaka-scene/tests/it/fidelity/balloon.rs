//! Balloon projection against the captured callback view-projection matrices.

use crate::support::builtin_catalog;
use openosaka_core::math;
use openosaka_scene::camera::{CameraController, CameraFsm, CameraInitialState, CameraMode};
use openosaka_scene::overlay::shop::{CandidateDisplay, ShopOverlay};

fn words<const N: usize>(text: &str) -> [u32; N] {
    let mut parts = text.split(',');
    let output = std::array::from_fn(|_| u32::from_str_radix(parts.next().unwrap(), 16).unwrap());
    assert!(parts.next().is_none());
    output
}

#[test]
#[ignore = "needs local fixtures (OPENOSAKA_RUNTIME)"]
fn balloon_projection_matches_captured_callback_tips() {
    let path = openosaka_testkit::runtime().join("bodyblade-balloon-20261011-01/balloon-refresh-fixture.tsv");
    let fixture = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let mut overlay = ShopOverlay {
        viewport: (640, 480),
        tv_root: [1600.0, -1550.0],
        balloon_root: [1600.0, -1550.0],
        card: None,
        price: 0,
        display: CandidateDisplay::Card,
        ending_offer: false,
        dial_positions: [0.0; 8],
        updates: 0,
        spin: 0.0,
        tv_query: 0.0,
        animate_query: 0.0,
    };
    let catalog = builtin_catalog();
    let mut tips = Vec::new();
    for line in fixture.lines().filter(|line| !line.starts_with('#') && !line.is_empty()) {
        let mut fields = line.split('\t');
        overlay.updates = fields.next().unwrap().parse().unwrap();
        let [x, y, z] = words::<3>(fields.next().unwrap());
        let scalar = u32::from_str_radix(fields.next().unwrap(), 16).unwrap();
        let expected = words::<2>(fields.next().unwrap());
        let product = words::<16>(fields.next().unwrap()).map(f32::from_bits);
        assert!(fields.next().is_none());
        assert_eq!(
            overlay.projected_balloon_tip(&catalog, &product).map(f32::to_bits),
            expected,
            "callback {}",
            overlay.updates
        );
        let initial = CameraInitialState {
            scalar: f32::from_bits(scalar),
            timer: 0.0,
            target: [x, y, z].map(f32::from_bits),
            previous_mean: [0.0; 3],
            mean: [0.0; 3],
            mode: CameraMode::Initial,
            fsm: CameraFsm::Overlook,
        };
        let mut camera = CameraController::new(super::camera_oracle::config(), initial);
        camera.load_committed([scalar, x, y, z]).unwrap();
        let matrices = camera.committed_matrices().unwrap();
        let derived = math::multiply(&matrices.view, &matrices.projection);
        assert_eq!(
            overlay.projected_balloon_tip(&catalog, &derived).map(f32::to_bits),
            expected,
            "callback {} from committed camera words",
            overlay.updates
        );
        tips.push(expected);
    }
    assert_eq!(tips.len(), 2, "the fixture contains both callbacks");
    assert_ne!(tips[0], tips[1], "captured callbacks cross an integer pixel boundary");
}
