//! The mouse of a surface frontend: presses, drags, the wheel and the loss of the pointer, written into the camera
//! pointer by the control bindings.

use std::sync::Arc;

use openosaka_config::{Binding, CameraSensitivity, ControlSettings, Fit, MouseButton};
use openosaka_input::{Mouse, Spot};
use openosaka_runtime::CameraPointer;

const CANVAS: (u32, u32) = (1280, 1024);
/// 16:9 output: the 5:4 canvas is pillarboxed to x = 285..1635.
const WIDE: (u32, u32) = (1920, 1080);
const LEFT: MouseButton = MouseButton::Left;

fn rig_with(edit: impl FnOnce(&mut ControlSettings)) -> (Mouse, Arc<CameraPointer>) {
    let pointer = Arc::new(CameraPointer::default());
    let mut controls =
        ControlSettings { camera_sensitivity: CameraSensitivity::Original, ..ControlSettings::default() };
    edit(&mut controls);
    let mut mouse = Mouse::new(Arc::clone(&pointer), Fit::Letterbox, controls);
    mouse.set_canvas(CANVAS, CANVAS);
    (mouse, pointer)
}

fn rig() -> (Mouse, Arc<CameraPointer>) {
    rig_with(|_| {})
}

fn spot(output: usize, surface: (u32, u32), x: f64, y: f64) -> Spot {
    Spot { output, surface, position: (x, y) }
}

fn click(pointer: &CameraPointer) -> Option<(i32, i32)> {
    pointer.take_shop_input(CANVAS).click
}

/// A press holds the camera; releasing without motion clicks only inside the canvas.
#[test]
fn a_click_is_sent_on_release_inside_the_canvas() {
    let table = [
        ("centre of a wide output", spot(0, WIDE, 960.0, 540.0), Some((640, 512))),
        ("left bar of a wide output", spot(0, WIDE, 100.0, 540.0), None),
        ("first canvas pixel", spot(0, WIDE, 285.0, 0.0), Some((0, 0))),
        ("an output the size of the canvas", spot(1, CANVAS, 640.0, 512.0), Some((640, 512))),
    ];
    for (name, spot, expected) in table {
        let (mut mouse, pointer) = rig();
        mouse.press(LEFT, spot);
        assert_eq!(click(&pointer), None, "{name}: press alone does not click");
        assert!(pointer.take().left_button, "{name}: the camera is held either way");
        mouse.release(LEFT);
        assert_eq!(click(&pointer), expected, "{name}");
    }
}

#[test]
fn a_release_follows_its_press_wherever_the_pointer_is() {
    let (mut mouse, pointer) = rig();
    mouse.press(LEFT, spot(0, WIDE, 960.0, 540.0));
    mouse.at(spot(1, CANVAS, 5.0, 5.0));
    mouse.release(LEFT);
    assert!(!pointer.take().left_button);
    // A second release has no press: nothing is sent, the camera stays released.
    mouse.release(LEFT);
    assert!(!pointer.take().left_button);
}

#[test]
fn motion_counts_only_while_held_and_only_on_one_output() {
    let (mut mouse, pointer) = rig();
    mouse.at(spot(0, WIDE, 500.0, 500.0));
    mouse.at(spot(0, WIDE, 520.0, 510.0));
    assert_eq!(pointer.take().mouse_dx, 0, "no press, no motion");
    mouse.press(LEFT, spot(0, WIDE, 520.0, 510.0));
    mouse.at(spot(0, WIDE, 530.0, 500.0));
    mouse.at(spot(1, CANVAS, 900.0, 900.0));
    let input = pointer.take();
    assert_eq!((input.mouse_dx, input.mouse_dy), (10, -10), "the jump to another output is no motion");
    mouse.release(LEFT);
    mouse.at(spot(1, CANVAS, 950.0, 950.0));
    assert_eq!(pointer.take().mouse_dx, 0, "released");
}

#[test]
fn dragging_or_leaving_the_starting_output_cancels_a_shop_click() {
    for (name, end) in [
        ("drag inside canvas", spot(0, WIDE, 990.0, 540.0)),
        ("drag into bar", spot(0, WIDE, 100.0, 540.0)),
        ("another output", spot(1, CANVAS, 960.0, 540.0)),
    ] {
        let (mut mouse, pointer) = rig();
        let start = spot(0, WIDE, 960.0, 540.0);
        mouse.press(LEFT, start);
        mouse.at(end);
        mouse.at(start);
        mouse.release(LEFT);
        assert_eq!(click(&pointer), None, "{name}");
    }
}

#[test]
fn releasing_another_button_outside_keeps_the_drag() {
    let (mut mouse, pointer) = rig();
    mouse.press(LEFT, spot(0, WIDE, 960.0, 540.0));
    mouse.release_outside(MouseButton::Right);
    assert!(pointer.take().left_button);
    mouse.release_outside(LEFT);
    assert!(!pointer.take().left_button);
    assert_eq!(click(&pointer), None);
}

#[test]
fn relative_drag_tracks_the_displayed_scene_extent() {
    for (fit, surface, delta) in [
        (Fit::Letterbox, WIDE, (135.0, 108.0)),
        (Fit::Letterbox, (960, 540), (67.5, 54.0)),
        (Fit::ExpandBoth, WIDE, (192.0, 108.0)),
    ] {
        let pointer = Arc::new(CameraPointer::default());
        let mut mouse = Mouse::new(Arc::clone(&pointer), fit, ControlSettings::default());
        mouse.set_canvas(CANVAS, CANVAS);
        mouse.press(LEFT, spot(0, surface, 0.0, 0.0));
        mouse.at(spot(0, surface, delta.0, delta.1));
        let input = pointer.take();
        assert_eq!((input.mouse_dx, input.mouse_dy), (80, 60), "{fit:?} {surface:?}");
    }
}

/// The canvas region on `WIDE` is 1350 pixels for 800 camera units, so 8 units are about 13.5 pixels.
#[test]
fn a_shop_press_stays_a_click_up_to_the_slop() {
    for (name, jitter, clicks) in
        [("under the slop", 13.3, true), ("over the slop", 13.7, false), ("no jitter", 0.0, true)]
    {
        let (mut mouse, pointer) = rig();
        mouse.press(LEFT, spot(0, WIDE, 960.0, 540.0));
        mouse.at(spot(0, WIDE, 960.0 + jitter, 540.0));
        mouse.release(LEFT);
        assert_eq!(click(&pointer).is_some(), clicks, "{name}");
    }
}

#[test]
fn a_relative_drag_before_the_canvas_is_known_only_follows_the_cursor() {
    let pointer = Arc::new(CameraPointer::default());
    let mut mouse = Mouse::new(Arc::clone(&pointer), Fit::Letterbox, ControlSettings::default());
    mouse.press(LEFT, spot(0, WIDE, 0.0, 0.0));
    mouse.at(spot(0, WIDE, 135.0, 108.0));
    let input = pointer.take();
    assert_eq!((input.mouse_dx, input.mouse_dy), (0, 0));
    assert_eq!(pointer.last_position(), Some((135.0, 108.0)));
}

#[test]
fn relative_wheel_delivers_fractional_notches_and_continuous_pixels() {
    let (mut mouse, pointer) = rig_with(|controls| controls.camera_sensitivity = CameraSensitivity::Relative);
    mouse.wheel(0.25);
    assert_eq!(pointer.take().wheel, 30);
    mouse.scroll_pixels(15.0);
    assert_eq!(pointer.take().wheel, 15);
    mouse.set_active(false);
    mouse.scroll_pixels(15.0);
    assert_eq!(pointer.take().wheel, 0);
    let (mut original, pointer) = rig();
    original.scroll_pixels(120.0);
    assert_eq!(pointer.take().wheel, 120);
}

/// The camera and the shop are separate bindings: each button does only what it is bound to, and only the button that
/// took the hold lets it go.
#[test]
fn each_button_does_what_it_is_bound_to() {
    let camera_right = |controls: &mut ControlSettings| controls.camera = Binding::parse("mouse:right").unwrap();
    let (mut mouse, pointer) = rig_with(camera_right);
    mouse.press(LEFT, spot(0, WIDE, 960.0, 540.0));
    assert_eq!(click(&pointer), None, "shop click waits for release");
    assert!(!pointer.take().left_button, "left is not the camera");
    mouse.press(MouseButton::Right, spot(0, WIDE, 960.0, 540.0));
    assert_eq!(click(&pointer), None, "right is not the shop");
    assert!(pointer.take().left_button, "right is the camera");
    mouse.release(LEFT);
    assert_eq!(click(&pointer), Some((640, 512)), "left is the shop");
    assert!(pointer.take().left_button, "left did not take the hold");
    mouse.release(MouseButton::Right);
    assert!(!pointer.take().left_button);

    let (mut mouse, pointer) = rig_with(|controls| controls.camera = None);
    mouse.press(LEFT, spot(0, WIDE, 960.0, 540.0));
    assert_eq!(click(&pointer), None);
    assert!(!pointer.take().left_button, "no camera binding, no hold");
    mouse.at(spot(0, WIDE, 990.0, 540.0));
    assert_eq!(pointer.take().mouse_dx, 0);
    mouse.release(LEFT);
    assert_eq!(click(&pointer), None, "shop-only movement is not a click");
}

#[test]
fn the_wheel_zooms_by_its_binding() {
    let ctrl_wheel = |controls: &mut ControlSettings| controls.zoom = Binding::parse("ctrl+wheel").unwrap();
    for (name, rig, expected) in [
        ("bound to the wheel", rig(), 120),
        ("off", rig_with(|controls| controls.zoom = None), 0),
        // A modifier in the binding is never held on a surface without a keyboard.
        ("needs ctrl, which a surface never holds", rig_with(ctrl_wheel), 0),
        ("inverted", rig_with(|controls| controls.zoom_inverted = true), -120),
    ] {
        let (mut mouse, pointer) = rig;
        mouse.wheel(1.0);
        assert_eq!(pointer.take().wheel, expected, "{name}");
    }
}

#[test]
fn only_the_original_sensitivity_waits_for_whole_notches() {
    let (mut original, pointer) = rig();
    for step in [0.4, 0.4] {
        original.wheel(step);
        assert_eq!(pointer.take().wheel, 0);
    }
    original.wheel(0.4);
    assert_eq!(pointer.take().wheel, 120);

    let (mut relative, pointer) = rig_with(|controls| controls.camera_sensitivity = CameraSensitivity::Relative);
    relative.wheel(0.4);
    assert_eq!(pointer.take().wheel, 48);
}

#[test]
fn an_inactive_mouse_takes_nothing_and_going_inactive_ends_the_drag() {
    let (mut mouse, pointer) = rig();
    mouse.press(LEFT, spot(0, WIDE, 960.0, 540.0));
    mouse.set_active(false);
    assert!(!pointer.take().left_button);
    mouse.press(LEFT, spot(0, WIDE, 960.0, 540.0));
    mouse.wheel(1.0);
    let input = pointer.take();
    assert!(!input.left_button && input.wheel == 0);
    mouse.set_active(true);
    mouse.press(LEFT, spot(0, WIDE, 960.0, 540.0));
    assert!(pointer.take().left_button);
}

#[test]
fn losing_the_pointer_drops_the_drag_and_a_waiting_shop_click() {
    let (mut mouse, pointer) = rig();
    mouse.press(LEFT, spot(0, WIDE, 960.0, 540.0));
    mouse.wheel(0.5);
    mouse.lost();
    assert_eq!(click(&pointer), None);
    mouse.wheel(0.5);
    let input = pointer.take();
    assert!(!input.left_button);
    assert_eq!(input.wheel, 0, "the half notch from before is gone");
}

/// A toolkit that reports the button without a position (winit on X11) presses where the cursor last was.
#[test]
fn a_press_without_a_position_uses_the_last_cursor_spot() {
    let (mut mouse, pointer) = rig();
    mouse.press_at_cursor(LEFT);
    assert!(!pointer.take().left_button, "no cursor seen yet: nothing to press");
    mouse.at(spot(0, WIDE, 960.0, 540.0));
    mouse.press_at_cursor(LEFT);
    assert_eq!(click(&pointer), None);
    assert!(pointer.take().left_button);
    mouse.release(LEFT);
    assert_eq!(click(&pointer), Some((640, 512)));
}
