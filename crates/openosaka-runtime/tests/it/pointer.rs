//! The pointer the frontends feed the camera and the shop with.

use openosaka_runtime::CameraPointer;

#[test]
fn menu_focus_consumes_all_gameplay_input() {
    let pointer = CameraPointer::default();
    pointer.position(12.0, 34.0);
    pointer.hold(true);
    pointer.click(|_| Some((12, 34)));
    pointer.shift(true);
    pointer.motion(20.0, 30.0);
    pointer.wheel(3);
    pointer.drain();
    assert!(pointer.take_shop_input((640, 480)).click.is_none());
    let camera = pointer.take();
    assert!(!camera.left_button && !camera.shift);
    assert_eq!((camera.mouse_dx, camera.mouse_dy, camera.wheel), (0, 0, 0));
}
