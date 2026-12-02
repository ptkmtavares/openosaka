//! Which input a trigger is, from the bindings and the modifiers held.

use openosaka_config::{Binding, BoundKey, ControlSettings, Modifiers, MouseButton, Trigger};
use openosaka_input::Action::{Camera, Exit, Menu, Report, Shift, Shop, Speed};
use openosaka_input::{Action, Router, ZoomDirection};

const SHIFT: Modifiers = Modifiers { shift: true, ctrl: false, alt: false };
const CTRL: Modifiers = Modifiers { shift: false, ctrl: true, alt: false };

fn key(key: BoundKey) -> Trigger {
    Trigger::Key(key)
}

fn button(button: MouseButton) -> Trigger {
    Trigger::Button(button)
}

fn bound(text: &str) -> Option<Binding> {
    Binding::parse(text).unwrap()
}

fn router(held: Modifiers, edit: impl FnOnce(&mut ControlSettings)) -> Router {
    let mut controls = ControlSettings::default();
    edit(&mut controls);
    let mut router = Router::new(controls);
    router.set_modifiers(held);
    router
}

fn pressed(router: &Router, trigger: Trigger) -> Vec<Action> {
    router.pressed(trigger).iter().collect()
}

fn released(router: &Router, trigger: Trigger) -> Vec<Action> {
    router.released(trigger).iter().collect()
}

/// With the shipped bindings every trigger is what the window always did; Shift held does not take the camera away
/// from the left button.
#[test]
fn the_shipped_bindings_are_the_windows_inputs() {
    let plain = router(Modifiers::NONE, |_| {});
    let shifted = router(SHIFT, |_| {});
    for (name, router, trigger, expected) in [
        ("left button", &plain, button(MouseButton::Left), vec![Camera, Shop]),
        ("left button with shift held", &shifted, button(MouseButton::Left), vec![Camera, Shop]),
        ("right button", &plain, button(MouseButton::Right), vec![Menu]),
        ("middle button", &plain, button(MouseButton::Middle), vec![]),
        ("escape", &plain, key(BoundKey::Escape), vec![Exit]),
        ("speed key", &plain, key(BoundKey::F9), vec![Speed]),
        ("report key", &plain, key(BoundKey::F12), vec![Report]),
        ("shift key with shift held still fires its plain binding", &shifted, key(BoundKey::Shift), vec![Shift]),
        ("a key nothing is bound to", &plain, key(BoundKey::Q), vec![]),
    ] {
        assert_eq!(pressed(router, trigger), expected, "{name}");
    }
}

#[test]
fn a_modifier_in_a_binding_must_be_held_and_the_most_specific_binding_wins() {
    let bind = |controls: &mut ControlSettings| {
        controls.menu = bound("shift+mouse:left");
        controls.exit = bound("ctrl+Q");
    };
    let ctrl_shift = Modifiers { shift: true, ctrl: true, alt: false };
    for (name, held, trigger, expected) in [
        ("shift+left without shift", Modifiers::NONE, button(MouseButton::Left), vec![Camera, Shop]),
        ("shift+left with shift", SHIFT, button(MouseButton::Left), vec![Menu]),
        ("ctrl+Q without ctrl", Modifiers::NONE, key(BoundKey::Q), vec![]),
        ("ctrl+Q with ctrl", CTRL, key(BoundKey::Q), vec![Exit]),
        ("ctrl+Q with ctrl and shift", ctrl_shift, key(BoundKey::Q), vec![Exit]),
    ] {
        assert_eq!(pressed(&router(held, bind), trigger), expected, "{name}");
    }
}

/// A modifier key bound alone is matched against the modifiers held besides it, so Ctrl held does not stop a plain
/// Shift binding, and `ctrl+Shift` needs Ctrl.
#[test]
fn a_modifier_key_does_not_count_itself() {
    let ctrl_shift = Modifiers { shift: true, ctrl: true, alt: false };
    let with = |held, edit: fn(&mut ControlSettings)| pressed(&router(held, edit), key(BoundKey::Shift));
    assert_eq!(with(SHIFT, |_| {}), [Shift]);
    assert_eq!(with(ctrl_shift, |_| {}), [Shift]);
    let ctrl_and_shift = |controls: &mut ControlSettings| controls.shift = bound("ctrl+Shift");
    assert_eq!(with(SHIFT, ctrl_and_shift), []);
    assert_eq!(with(ctrl_shift, ctrl_and_shift), [Shift]);
}

#[test]
fn a_release_ends_the_held_inputs_whatever_modifiers_are_held_by_then() {
    let shifted_camera = router(Modifiers::NONE, |controls| controls.camera = bound("shift+mouse:left"));
    assert_eq!(released(&shifted_camera, button(MouseButton::Left)), [Camera]);
    // The shop click, the menu and the one-shot keys have no release.
    let defaults = Router::new(ControlSettings::default());
    assert_eq!(released(&defaults, button(MouseButton::Left)), [Camera]);
    assert_eq!(released(&defaults, button(MouseButton::Right)), []);
    assert_eq!(released(&defaults, key(BoundKey::Escape)), []);
    assert_eq!(released(&defaults, key(BoundKey::Shift)), [Shift]);
}

#[test]
fn an_input_that_is_off_never_fires() {
    let off = router(Modifiers::NONE, |controls| {
        controls.exit = None;
        controls.camera = None;
        controls.zoom = None;
    });
    assert_eq!(pressed(&off, key(BoundKey::Escape)), []);
    assert_eq!(pressed(&off, button(MouseButton::Left)), [Shop]);
    assert_eq!(released(&off, button(MouseButton::Left)), []);
    assert_eq!(off.zoom(), None);
}

/// The wheel zooms when its modifiers are held, and the other way when inverted.
#[test]
fn the_wheel_zooms_when_its_modifiers_are_held() {
    let ctrl_wheel = |controls: &mut ControlSettings| controls.zoom = bound("ctrl+wheel");
    let inverted = |controls: &mut ControlSettings| controls.zoom_inverted = true;
    for (name, router, expected) in [
        ("plain", router(Modifiers::NONE, |_| {}), Some(ZoomDirection::Normal)),
        ("plain with a modifier held too", router(SHIFT, |_| {}), Some(ZoomDirection::Normal)),
        ("ctrl+wheel without ctrl", router(Modifiers::NONE, ctrl_wheel), None),
        ("ctrl+wheel with ctrl", router(CTRL, ctrl_wheel), Some(ZoomDirection::Normal)),
        ("inverted", router(Modifiers::NONE, inverted), Some(ZoomDirection::Inverted)),
    ] {
        assert_eq!(router.zoom(), expected, "{name}");
    }
}
