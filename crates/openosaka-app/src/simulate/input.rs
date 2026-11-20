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
        let size = window.inner_size();
        let frame = self.presentation.frame.as_ref().map(|frame| frame.interaction);
        let inert = frame.is_some_and(|frame| frame.ending);
        if self.menu_visible() {
            let layout = self.layout();
            let over_panel = self
                .canvas_position(position)
                .is_some_and(|(x, y)| panel_contains(layout.viewport, layout.scale, x, y));
            return if inert || over_panel || self.hud.as_ref().is_some_and(|hud| hud.quit_at.is_some()) {
                Region::Inert
            } else {
                Region::Window
            };
        }
        let shop_hit = frame.is_some_and(|frame| frame.shop_open)
            && self.canvas_position(position).is_some_and(|click| Shop::hit_test(click, self.ui_viewport));
        cursor::region(inert, shop_hit, position, (size.width, size.height))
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

    /// A key press routed here after the global Escape binding.
    pub(super) fn key_pressed(&mut self, code: KeyCode, repeat: bool, menu_visible: bool) {
        if menu_visible {
            let key = match code {
                KeyCode::Tab if self.shift => Key::Previous,
                KeyCode::Tab | KeyCode::ArrowRight | KeyCode::ArrowDown => Key::Next,
                KeyCode::ArrowLeft | KeyCode::ArrowUp => Key::Previous,
                KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space if !repeat => Key::Activate,
                _ => return,
            };
            if self.hud.as_ref().is_some_and(|hud| hud.menu.accepts_input()) {
                let outcome = self.hud.as_mut().map(|hud| hud.menu.key(key)).unwrap_or_default();
                self.handle(outcome);
            }
        } else if repeat {
            // The speed key and the bug-mark key act once per press.
        } else if self.world.is_none() && self.settings.speed_key.as_deref().and_then(key_code) == Some(code) {
            self.cycle_speed();
        } else if self.journal.is_some() && self.settings.report_key.as_deref().and_then(key_code) == Some(code) {
            self.pending_mark = true;
            // The mark is taken by the next present, which must not wait for the next game update.
            self.redraw_now();
        }
    }

    /// Jumps to the first preset above the current speed, wrapping to the first preset.
    pub(super) fn cycle_speed(&mut self) {
        let presets = &self.settings.speed_presets;
        let current = self.shared.speed_milli();
        let Some(next) = presets.iter().copied().find(|&preset| preset > current).or(presets.first().copied()) else {
            return;
        };
        self.shared.set_speed_milli(next);
        println!("speed x{}", f64::from(next) / 1000.0);
    }
}

/// Settings key name (`F1`..`F12`, `A`..`Z`, `0`..`9`) to its physical key.
pub(super) fn key_code(name: &str) -> Option<KeyCode> {
    const FUNCTION: [KeyCode; 12] = [
        KeyCode::F1,
        KeyCode::F2,
        KeyCode::F3,
        KeyCode::F4,
        KeyCode::F5,
        KeyCode::F6,
        KeyCode::F7,
        KeyCode::F8,
        KeyCode::F9,
        KeyCode::F10,
        KeyCode::F11,
        KeyCode::F12,
    ];
    const LETTERS: [KeyCode; 26] = [
        KeyCode::KeyA,
        KeyCode::KeyB,
        KeyCode::KeyC,
        KeyCode::KeyD,
        KeyCode::KeyE,
        KeyCode::KeyF,
        KeyCode::KeyG,
        KeyCode::KeyH,
        KeyCode::KeyI,
        KeyCode::KeyJ,
        KeyCode::KeyK,
        KeyCode::KeyL,
        KeyCode::KeyM,
        KeyCode::KeyN,
        KeyCode::KeyO,
        KeyCode::KeyP,
        KeyCode::KeyQ,
        KeyCode::KeyR,
        KeyCode::KeyS,
        KeyCode::KeyT,
        KeyCode::KeyU,
        KeyCode::KeyV,
        KeyCode::KeyW,
        KeyCode::KeyX,
        KeyCode::KeyY,
        KeyCode::KeyZ,
    ];
    const DIGITS: [KeyCode; 10] = [
        KeyCode::Digit0,
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
        KeyCode::Digit8,
        KeyCode::Digit9,
    ];
    let bytes = name.as_bytes();
    match bytes {
        [b'F', _, ..] => FUNCTION.get(name[1..].parse::<usize>().ok()?.checked_sub(1)?).copied(),
        [c @ b'A'..=b'Z'] => Some(LETTERS[usize::from(c - b'A')]),
        [c @ b'0'..=b'9'] => Some(DIGITS[usize::from(c - b'0')]),
        _ => None,
    }
}
