//! Binding capture: while a key binding waits for its input, every key, mouse button and turn of the wheel is the
//! answer, and the widgets under the pointer see none of them. Only the links beside the key cap keep their clicks.

use egui::{Event, Key, Modifiers, PointerButton, Rect};
use openosaka_config::BoundKey;

/// The setting whose binding may be a modifier key alone.
const MODIFIER_BINDING: &str = "controls.shift_key";

/// What the capture remembers between frames.
#[derive(Default)]
pub(crate) struct Capture {
    /// The modifiers held when the last frame came, to tell a modifier pressed by itself.
    held: Modifiers,
    /// A mouse button whose press became the binding: its release belongs to the capture too.
    eat_release: Option<PointerButton>,
}

/// The name a binding text uses for `key`: the physical key, as `Binding::parse` reads it.
pub(crate) fn key_name(key: Key) -> Option<&'static str> {
    let named = match key {
        Key::ArrowDown => "ArrowDown",
        Key::ArrowLeft => "ArrowLeft",
        Key::ArrowRight => "ArrowRight",
        Key::ArrowUp => "ArrowUp",
        Key::Slash => "/",
        other => other.name(),
    };
    BoundKey::ALL.iter().map(|bound| bound.name()).find(|name| name.eq_ignore_ascii_case(named))
}

/// `ctrl+alt+shift+` for the modifiers held, in the order `Binding` writes them.
fn prefix(modifiers: Modifiers) -> String {
    let mut text = String::new();
    for (held, name) in [(modifiers.ctrl, "ctrl+"), (modifiers.alt, "alt+"), (modifiers.shift, "shift+")] {
        if held {
            text.push_str(name);
        }
    }
    text
}

impl Capture {
    /// Takes the input of one frame. While `capturing`, the keys, buttons and wheel are removed from `events` and the
    /// first of them is returned as the binding text; a press inside `keep` (the capture's links) goes through.
    /// `capturing` names the setting that waits; a modifier pressed alone answers only for the Shift key's binding.
    pub(crate) fn take(
        &mut self,
        events: &mut Vec<Event>,
        modifiers: Modifiers,
        capturing: Option<&str>,
        keep: &[Rect],
    ) -> Option<String> {
        let held = std::mem::replace(&mut self.held, modifiers);
        let key = capturing?;
        let mut bound: Option<String> = None;
        if key == MODIFIER_BINDING {
            for (now, before, name) in [
                (modifiers.shift, held.shift, "Shift"),
                (modifiers.ctrl, held.ctrl, "Ctrl"),
                (modifiers.alt, held.alt, "Alt"),
            ] {
                if now && !before && bound.is_none() {
                    bound = Some(name.to_owned());
                }
            }
        }
        let mut passed = Vec::with_capacity(events.len());
        for event in events.drain(..) {
            match event {
                Event::Key { key, physical_key, pressed, repeat, modifiers, .. } => {
                    if pressed
                        && !repeat
                        && bound.is_none()
                        && let Some(name) = key_name(physical_key.unwrap_or(key))
                    {
                        bound = Some(format!("{}{name}", prefix(modifiers)));
                    }
                }
                Event::Text(_) | Event::Ime(_) | Event::Copy | Event::Cut | Event::Paste(_) => {}
                Event::MouseWheel { .. } => {
                    bound.get_or_insert_with(|| "wheel".to_owned());
                }
                Event::PointerButton { pos, button, pressed: true, .. } if !keep.iter().any(|r| r.contains(pos)) => {
                    let name = match button {
                        PointerButton::Primary => Some("mouse:left"),
                        PointerButton::Middle => Some("mouse:middle"),
                        PointerButton::Secondary => Some("mouse:right"),
                        PointerButton::Extra1 | PointerButton::Extra2 => None,
                    };
                    if let Some(name) = name {
                        bound.get_or_insert_with(|| format!("{}{name}", prefix(modifiers)));
                    }
                    self.eat_release = Some(button);
                }
                Event::PointerButton { button, pressed: false, .. } if self.eat_release == Some(button) => {
                    self.eat_release = None;
                }
                other => passed.push(other),
            }
        }
        *events = passed;
        bound
    }
}

/// Where the view keeps the rectangles of the capture's links (`Turn off`, `Cancel`) for the next frame, which is where
/// a pointer press does not count as the answer.
pub(crate) const KEEP_ID: &str = "menu-capture-keep";

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    fn press(key: Key, modifiers: Modifiers) -> Event {
        Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers }
    }

    fn mouse(pos: egui::Pos2, button: PointerButton, pressed: bool) -> Event {
        Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }
    }

    fn take(capture: &mut Capture, events: &mut Vec<Event>, modifiers: Modifiers, key: &str) -> Option<String> {
        capture.take(events, modifiers, Some(key), &[Rect::from_min_max(pos2(0.0, 0.0), pos2(10.0, 10.0))])
    }

    #[test]
    fn keys_are_named_as_a_binding_reads_them() {
        for (key, shown) in [
            (Key::F9, "F9"),
            (Key::Q, "Q"),
            (Key::Num5, "5"),
            (Key::Space, "Space"),
            (Key::ArrowLeft, "ArrowLeft"),
            (Key::Escape, "Escape"),
            (Key::Slash, "/"),
            (Key::PageDown, "PageDown"),
        ] {
            assert_eq!(key_name(key), Some(shown));
            assert!(openosaka_config::Binding::parse(shown).is_ok_and(|b| b.is_some()), "{shown}");
        }
        assert_eq!(key_name(Key::Copy), None);
    }

    #[test]
    fn a_key_press_is_the_binding_and_the_widgets_see_nothing_of_it() {
        let mut capture = Capture::default();
        let mut events = vec![
            press(Key::F9, Modifiers { ctrl: true, shift: true, ..Modifiers::NONE }),
            Event::Text("x".into()),
            Event::PointerMoved(pos2(50.0, 50.0)),
        ];
        let name = take(&mut capture, &mut events, Modifiers::NONE, "controls.menu_key");
        assert_eq!(name.as_deref(), Some("ctrl+shift+F9"));
        assert!(matches!(events.as_slice(), [Event::PointerMoved(_)]), "{events:?}");
    }

    #[test]
    fn a_mouse_press_outside_the_key_cap_binds_and_its_release_is_eaten() {
        let mut capture = Capture::default();
        let mut events = vec![mouse(pos2(50.0, 50.0), PointerButton::Secondary, true)];
        assert_eq!(
            take(&mut capture, &mut events, Modifiers::NONE, "controls.menu_key").as_deref(),
            Some("mouse:right")
        );
        assert!(events.is_empty());
        let mut events = vec![mouse(pos2(50.0, 50.0), PointerButton::Secondary, false)];
        assert_eq!(take(&mut capture, &mut events, Modifiers::NONE, "controls.menu_key"), None);
        assert!(events.is_empty(), "the release belongs to the capture");
    }

    #[test]
    fn a_press_on_the_key_cap_or_its_links_goes_through() {
        let mut capture = Capture::default();
        let mut events = vec![mouse(pos2(5.0, 5.0), PointerButton::Primary, true)];
        assert_eq!(take(&mut capture, &mut events, Modifiers::NONE, "controls.menu_key"), None);
        assert_eq!(events.len(), 1);
    }

    #[test]
    fn the_wheel_binds_and_a_modifier_alone_only_for_the_shift_key() {
        let mut capture = Capture::default();
        let mut events = vec![Event::MouseWheel {
            source: egui::MouseWheelSource::Wheel,
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, 1.0),
            phase: egui::TouchPhase::Move,
            modifiers: Modifiers::NONE,
        }];
        assert_eq!(take(&mut capture, &mut events, Modifiers::NONE, "controls.zoom_key").as_deref(), Some("wheel"));
        let shift = Modifiers { shift: true, ..Modifiers::NONE };
        assert_eq!(take(&mut capture, &mut Vec::new(), shift, "controls.menu_key"), None);
        let mut capture = Capture::default();
        take(&mut capture, &mut Vec::new(), Modifiers::NONE, "controls.shift_key");
        assert_eq!(take(&mut capture, &mut Vec::new(), shift, "controls.shift_key").as_deref(), Some("Shift"));
    }
}
