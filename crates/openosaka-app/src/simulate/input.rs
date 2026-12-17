use openosaka_config::BoundKey;
use openosaka_scene::overlay::menu::panel_contains;
use openosaka_sim::shop::Shop;
use winit::keyboard::KeyCode;

use crate::cursor::{self, Region};
use crate::menu::Key;

use super::window::App;

impl App<'_, '_> {
    /// `00459bf0` for the last known pointer position.
    pub(super) fn region(&self) -> Region {
        let (Some(window), Some(position)) = (&self.window, self.pointer.last_position()) else { return Region::Inert };
        if self.openosaka_menu_shown() {
            return Region::Inert;
        }
        let size = window.inner_size();
        let frame = self.presentation.frame.as_ref().map(|frame| frame.interaction);
        let inert = frame.is_some_and(|frame| frame.ending);
        if self.menu_visible() {
            let layout = self.layout();
            let over_panel = self
                .canvas_position(position)
                .is_some_and(|(x, y)| panel_contains(layout.viewport, layout.scale, x, y));
            return if inert
                || over_panel
                || !self.settings.drag.window_move
                || self.hud.as_ref().is_some_and(|hud| hud.quit_at.is_some())
            {
                Region::Inert
            } else {
                Region::Window
            };
        }
        let shop_hit = frame.is_some_and(|frame| frame.shop_open)
            && self.canvas_position(position).is_some_and(|click| Shop::hit_test(click, self.ui_viewport));
        cursor::region(inert, shop_hit, position, (size.width, size.height), self.settings.drag)
    }

    /// Sets the cursor of the pointer's region (only when it changed).
    pub(super) fn refresh_cursor(&mut self) {
        let shape = cursor::shape(self.region(), self.fixed.is_some(), self.cursor.rotating);
        if self.cursor.cursor_shown == Some(shape) {
            return;
        }
        if let (Some(cursors), Some(window)) = (&self.cursor.cursors, &self.window) {
            window.set_cursor(cursors.get(shape));
            self.cursor.cursor_shown = Some(shape);
        }
    }

    /// Canvas pixel of the last known cursor position.
    pub(super) fn pointer_canvas(&self) -> Option<(i32, i32)> {
        self.pointer.last_position().and_then(|position| self.canvas_position(position))
    }

    /// A key press while the menu panel is open: the fixed navigation keys. Exit and every other input go through the
    /// bindings (`App::trigger`).
    pub(super) fn menu_key_pressed(&mut self, code: KeyCode, repeat: bool) {
        let Some(key) = menu_navigation(code, self.router.modifiers().shift) else { return };
        if repeat && matches!(key, Key::Activate) {
            return;
        }
        if self.hud.as_ref().is_some_and(|hud| hud.menu.accepts_input()) {
            let catalog = self.catalog;
            let outcome = self.hud.as_mut().map(|hud| hud.menu.key(catalog, key)).unwrap_or_default();
            self.handle(outcome);
        }
    }

    /// Jumps to the first preset above the current speed, wrapping to the first preset.
    pub(super) fn cycle_speed(&mut self) {
        let presets = &self.settings.game.speed_presets;
        let current = self.shared.speed_milli();
        let Some(next) = presets.iter().copied().find(|&preset| preset > current).or(presets.first().copied()) else {
            return;
        };
        self.set_speed(next);
    }
}

/// The menu panel's reading of a key press: `None` for a key the panel does not use. These are the keys the exit
/// binding may not take (`openosaka_config::MENU_NAVIGATION_KEYS`).
fn menu_navigation(code: KeyCode, shift: bool) -> Option<Key> {
    Some(match code {
        KeyCode::Tab if shift => Key::Previous,
        KeyCode::Tab | KeyCode::ArrowRight | KeyCode::ArrowDown => Key::Next,
        KeyCode::ArrowLeft | KeyCode::ArrowUp => Key::Previous,
        KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space => Key::Activate,
        _ => return None,
    })
}

/// The physical keys a binding can name, each with the key it is. A key not listed here is no binding's.
const KEYS: [(KeyCode, BoundKey); 70] = [
    (KeyCode::Slash, BoundKey::Slash),
    (KeyCode::F1, BoundKey::F1),
    (KeyCode::F2, BoundKey::F2),
    (KeyCode::F3, BoundKey::F3),
    (KeyCode::F4, BoundKey::F4),
    (KeyCode::F5, BoundKey::F5),
    (KeyCode::F6, BoundKey::F6),
    (KeyCode::F7, BoundKey::F7),
    (KeyCode::F8, BoundKey::F8),
    (KeyCode::F9, BoundKey::F9),
    (KeyCode::F10, BoundKey::F10),
    (KeyCode::F11, BoundKey::F11),
    (KeyCode::F12, BoundKey::F12),
    (KeyCode::KeyA, BoundKey::A),
    (KeyCode::KeyB, BoundKey::B),
    (KeyCode::KeyC, BoundKey::C),
    (KeyCode::KeyD, BoundKey::D),
    (KeyCode::KeyE, BoundKey::E),
    (KeyCode::KeyF, BoundKey::F),
    (KeyCode::KeyG, BoundKey::G),
    (KeyCode::KeyH, BoundKey::H),
    (KeyCode::KeyI, BoundKey::I),
    (KeyCode::KeyJ, BoundKey::J),
    (KeyCode::KeyK, BoundKey::K),
    (KeyCode::KeyL, BoundKey::L),
    (KeyCode::KeyM, BoundKey::M),
    (KeyCode::KeyN, BoundKey::N),
    (KeyCode::KeyO, BoundKey::O),
    (KeyCode::KeyP, BoundKey::P),
    (KeyCode::KeyQ, BoundKey::Q),
    (KeyCode::KeyR, BoundKey::R),
    (KeyCode::KeyS, BoundKey::S),
    (KeyCode::KeyT, BoundKey::T),
    (KeyCode::KeyU, BoundKey::U),
    (KeyCode::KeyV, BoundKey::V),
    (KeyCode::KeyW, BoundKey::W),
    (KeyCode::KeyX, BoundKey::X),
    (KeyCode::KeyY, BoundKey::Y),
    (KeyCode::KeyZ, BoundKey::Z),
    (KeyCode::Digit0, BoundKey::Digit0),
    (KeyCode::Digit1, BoundKey::Digit1),
    (KeyCode::Digit2, BoundKey::Digit2),
    (KeyCode::Digit3, BoundKey::Digit3),
    (KeyCode::Digit4, BoundKey::Digit4),
    (KeyCode::Digit5, BoundKey::Digit5),
    (KeyCode::Digit6, BoundKey::Digit6),
    (KeyCode::Digit7, BoundKey::Digit7),
    (KeyCode::Digit8, BoundKey::Digit8),
    (KeyCode::Digit9, BoundKey::Digit9),
    (KeyCode::Escape, BoundKey::Escape),
    (KeyCode::Space, BoundKey::Space),
    (KeyCode::Enter, BoundKey::Enter),
    (KeyCode::Tab, BoundKey::Tab),
    (KeyCode::Backspace, BoundKey::Backspace),
    (KeyCode::Insert, BoundKey::Insert),
    (KeyCode::Delete, BoundKey::Delete),
    (KeyCode::Home, BoundKey::Home),
    (KeyCode::End, BoundKey::End),
    (KeyCode::PageUp, BoundKey::PageUp),
    (KeyCode::PageDown, BoundKey::PageDown),
    (KeyCode::ArrowUp, BoundKey::ArrowUp),
    (KeyCode::ArrowDown, BoundKey::ArrowDown),
    (KeyCode::ArrowLeft, BoundKey::ArrowLeft),
    (KeyCode::ArrowRight, BoundKey::ArrowRight),
    (KeyCode::ShiftLeft, BoundKey::Shift),
    (KeyCode::ShiftRight, BoundKey::Shift),
    (KeyCode::ControlLeft, BoundKey::Ctrl),
    (KeyCode::ControlRight, BoundKey::Ctrl),
    (KeyCode::AltLeft, BoundKey::Alt),
    (KeyCode::AltRight, BoundKey::Alt),
];

/// The key a binding names for the physical key `code`; `None` for a key no binding can name.
pub(super) fn bound_key(code: KeyCode) -> Option<BoundKey> {
    KEYS.iter().find(|(candidate, _)| *candidate == code).map(|(_, key)| *key)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key a binding can name is a key the window can hear, and a physical key is one binding key only.
    #[test]
    fn every_bindable_key_is_a_physical_key_and_no_physical_key_is_two() {
        for key in BoundKey::ALL {
            assert!(KEYS.iter().any(|(_, bound)| bound == key), "{} has no physical key", key.name());
        }
        for (index, (code, key)) in KEYS.iter().enumerate() {
            assert_eq!(bound_key(*code), Some(*key));
            assert!(KEYS[..index].iter().all(|(earlier, _)| earlier != code), "{code:?} is listed twice");
        }
        assert_eq!(bound_key(KeyCode::NumpadEnter), None);
    }

    /// The keys the menu panel navigates with are exactly the keys the exit binding may not take.
    #[test]
    fn the_menu_navigation_keys_are_the_ones_the_exit_binding_refuses() {
        for (code, key) in KEYS {
            assert_eq!(
                menu_navigation(code, false).is_some(),
                openosaka_config::MENU_NAVIGATION_KEYS.contains(&key),
                "{code:?}"
            );
        }
    }
}
