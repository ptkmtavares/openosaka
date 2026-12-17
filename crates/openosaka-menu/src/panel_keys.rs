//! The keys of the menu panel that the settings name (`controls.back_key`, `controls.peek_key`,
//! `controls.search_key`): what they are now, and whether the frame's input presses or holds them.

use egui::{Context, Event, Id, InputState, Key};
use openosaka_config::{Binding, BoundKey, Modifiers, Trigger};

use crate::{capture, model::State};

/// Where the frame leaves the keys for the widgets that read them.
const STORE: &str = "menu-panel-keys";

/// The panel's keys; `None` is a key that is off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PanelKeys {
    /// Goes back: closes a bubble, the sheet or the shelf, then the menu.
    pub(crate) back: Option<Binding>,
    /// Held, fades the panel.
    pub(crate) peek: Option<Binding>,
    /// Moves the focus to the search field.
    pub(crate) search: Option<Binding>,
}

impl Default for PanelKeys {
    /// The keys the game ships with.
    fn default() -> Self {
        Self {
            back: Some(Binding::key(BoundKey::Escape)),
            peek: Some(Binding::key(BoundKey::P)),
            search: Some(Binding::key(BoundKey::Slash)),
        }
    }
}

impl PanelKeys {
    /// The keys the settings in `state` name now.
    pub(crate) fn of(state: &State) -> Self {
        let binding = |name: &str, shipped: Option<Binding>| match state
            .values
            .get(name)
            .and_then(Option::as_ref)
            .and_then(toml::Value::as_str)
        {
            Some(text) => Binding::parse(text).ok().flatten(),
            None => shipped,
        };
        let shipped = Self::default();
        Self {
            back: binding("controls.back_key", shipped.back),
            peek: binding("controls.peek_key", shipped.peek),
            search: binding("controls.search_key", shipped.search),
        }
    }

    /// Leaves the keys for the widgets of this frame.
    pub(crate) fn publish(self, context: &Context) {
        context.data_mut(|data| data.insert_temp(Id::unique(STORE), self));
    }

    /// The keys the frame published, or the shipped ones before the first.
    pub(crate) fn current(context: &Context) -> Self {
        context.data(|data| data.get_temp(Id::unique(STORE))).unwrap_or_default()
    }
}

/// Whether the key `key` is the key of `binding`, whatever the modifiers.
pub(crate) fn is_key(binding: Binding, key: Key) -> bool {
    matches!(binding.trigger, Trigger::Key(bound) if capture::key_name(key) == Some(bound.name()))
}

fn held(modifiers: egui::Modifiers) -> Modifiers {
    Modifiers { shift: modifiers.shift, ctrl: modifiers.ctrl, alt: modifiers.alt }
}

/// Whether `events` press `binding`'s key, with its modifiers held.
pub(crate) fn pressed_in(events: &[Event], binding: Option<Binding>) -> bool {
    binding.is_some_and(|binding| {
        events.iter().any(|event| {
            matches!(event, Event::Key { key, pressed: true, modifiers, .. }
                if is_key(binding, *key) && binding.modifiers.within(held(*modifiers)))
        })
    })
}

/// Whether the frame's input pressed `binding`'s key, with its modifiers held.
pub(crate) fn pressed(input: &InputState, binding: Option<Binding>) -> bool {
    pressed_in(&input.events, binding)
}

/// The character a key types, when it types one: the key name of a single character (`/`, `P`).
pub(crate) fn typed(binding: Binding) -> Option<char> {
    let Trigger::Key(bound) = binding.trigger else { return None };
    let mut chars = bound.name().chars();
    chars.next().filter(|_| chars.next().is_none())
}

/// Whether `binding`'s key is held down, with its modifiers.
pub(crate) fn down(input: &InputState, binding: Option<Binding>) -> bool {
    binding.is_some_and(|binding| {
        binding.modifiers.within(held(input.modifiers))
            && Key::ALL.iter().any(|key| is_key(binding, *key) && input.key_down(*key))
    })
}

/// Whether the key can be pressed while text is being typed without being a letter of it: Escape and the function keys.
pub(crate) fn typing_safe(binding: Binding) -> bool {
    matches!(binding.trigger, Trigger::Key(bound) if {
        let name = bound.name();
        name == "Escape" || name.strip_prefix('F').is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit()) && !rest.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: Key, modifiers: egui::Modifiers) -> InputState {
        let mut input = InputState::default();
        input.events.push(Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers });
        input.modifiers = modifiers;
        input
    }

    #[test]
    fn the_shipped_keys_are_escape_p_and_slash() {
        let keys = PanelKeys::default();
        assert!(pressed(&press(Key::Escape, egui::Modifiers::NONE), keys.back));
        assert!(pressed(&press(Key::P, egui::Modifiers::NONE), keys.peek));
        assert!(pressed(&press(Key::Slash, egui::Modifiers::NONE), keys.search));
        assert!(!pressed(&press(Key::O, egui::Modifiers::NONE), keys.peek));
    }

    #[test]
    fn a_binding_with_modifiers_needs_them_and_another_key_does_not_answer_it() {
        let binding = Binding::parse("shift+O").expect("a binding");
        let shift = egui::Modifiers { shift: true, ..egui::Modifiers::NONE };
        assert!(pressed(&press(Key::O, shift), binding));
        assert!(!pressed(&press(Key::O, egui::Modifiers::NONE), binding));
        assert!(!pressed(&press(Key::P, shift), binding));
        assert!(!pressed(&press(Key::O, shift), None), "an off key answers nothing");
    }

    #[test]
    fn a_key_typed_into_a_field_is_not_a_back_key_unless_it_is_not_a_letter() {
        let parsed = |text: &str| Binding::parse(text).ok().flatten().expect("a binding");
        assert!(typing_safe(parsed("Escape")) && typing_safe(parsed("F8")));
        assert!(!typing_safe(parsed("B")) && !typing_safe(parsed("Delete")));
    }
}
