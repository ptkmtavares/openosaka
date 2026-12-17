//! Window input for the menu: winit events into egui, egui's output back to the window, and the system clipboard.
//!
//! `egui-winit` does the pointer, keyboard, IME and cursor work. Its own clipboard would need crates the game does not
//! carry (see the workspace manifest), so the clipboard shortcuts are turned into egui's copy, cut and paste events
//! here, against `arboard`'s text clipboard. The clipboard belongs to the menu, not to the egui context, so copied text
//! outlives the context that is dropped when the menu closes.

use egui::{Event, Modifiers, OutputCommand, PlatformOutput, RawInput, ViewportId};
use egui_winit::EventResponse;
use winit::event::{ElementState, WindowEvent};
use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};
use winit::window::Window;

/// The system clipboard, opened on first use and kept for the life of the menu.
///
/// A clipboard that cannot be opened (no X server, no Xwayland) leaves copy and paste inert; [`Clipboard::take_notice`]
/// says so once.
pub(crate) struct Clipboard {
    inner: Option<arboard::Clipboard>,
    tried: bool,
    notice: Option<String>,
}

impl Clipboard {
    /// A clipboard that has not been opened.
    pub(crate) const fn new() -> Self {
        Self { inner: None, tried: false, notice: None }
    }

    fn open(&mut self) -> Option<&mut arboard::Clipboard> {
        if self.inner.is_none() && !self.tried {
            self.tried = true;
            match arboard::Clipboard::new() {
                Ok(clipboard) => self.inner = Some(clipboard),
                Err(error) => self.notice = Some(format!("The clipboard is not available: {error}.")),
            }
        }
        self.inner.as_mut()
    }

    /// The text on the clipboard; `None` when there is none or the clipboard is not available.
    pub(crate) fn text(&mut self) -> Option<String> {
        self.open()?.get_text().ok()
    }

    /// Puts `text` on the clipboard.
    pub(crate) fn set_text(&mut self, text: &str) {
        let Some(clipboard) = self.open() else { return };
        if let Err(error) = clipboard.set_text(text) {
            self.notice = Some(format!("Could not copy: {error}."));
        }
    }

    /// The sentence that says why the clipboard does not work, once.
    pub(crate) fn take_notice(&mut self) -> Option<String> {
        self.notice.take()
    }
}

/// A clipboard shortcut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shortcut {
    Copy,
    Cut,
    Paste,
}

/// The clipboard shortcut a key press is, if it is one: Ctrl (Command on macOS) with C, X or V, Ctrl+Insert, Shift+Delete
/// and Shift+Insert. The physical key stands in for the letter on layouts without Latin letters.
fn shortcut(modifiers: &Modifiers, logical: &Key, physical: &PhysicalKey) -> Option<Shortcut> {
    let letter = |wanted: &str, code: KeyCode| {
        matches!(logical, Key::Character(text) if text.eq_ignore_ascii_case(wanted))
            || *physical == PhysicalKey::Code(code)
    };
    let named = |name: NamedKey| matches!(logical, Key::Named(found) if *found == name);
    if modifiers.command && !modifiers.alt && !modifiers.shift {
        if letter("c", KeyCode::KeyC) {
            return Some(Shortcut::Copy);
        }
        if letter("x", KeyCode::KeyX) {
            return Some(Shortcut::Cut);
        }
        if letter("v", KeyCode::KeyV) {
            return Some(Shortcut::Paste);
        }
    }
    if modifiers.ctrl && !modifiers.shift && !modifiers.alt && named(NamedKey::Insert) {
        return Some(Shortcut::Copy);
    }
    if modifiers.shift && !modifiers.ctrl && !modifiers.alt {
        if named(NamedKey::Delete) {
            return Some(Shortcut::Cut);
        }
        if named(NamedKey::Insert) {
            return Some(Shortcut::Paste);
        }
    }
    None
}

/// The modifiers egui sees for a winit modifier state: Command is Ctrl, or the Super key on macOS.
fn modifiers_of(state: winit::keyboard::ModifiersState) -> Modifiers {
    let mac = cfg!(target_os = "macos");
    Modifiers {
        alt: state.alt_key(),
        ctrl: state.control_key(),
        shift: state.shift_key(),
        mac_cmd: mac && state.super_key(),
        command: if mac { state.super_key() } else { state.control_key() },
    }
}

/// The window side of the menu's egui context.
pub(crate) struct Input {
    state: egui_winit::State,
    /// The modifiers held, tracked here because the shortcut test runs before `egui-winit` sees the key.
    modifiers: Modifiers,
}

impl Input {
    /// Input for `window`, feeding `ctx`.
    pub(crate) fn new(ctx: &egui::Context, window: &Window) -> Self {
        let mut state = egui_winit::State::new(
            ctx.clone(),
            ViewportId::ROOT,
            window,
            Some(window.scale_factor() as f32),
            None,
            None,
        );
        state.set_clipboard_shortcuts(false);
        // `egui-winit` starts unfocused and waits for a `Focused` event, which never comes to a state made while the
        // window already has the focus (the menu opens again after it was released). An unfocused viewport has no
        // text field with the focus in egui, so every field would stay dead.
        state.egui_input_mut().focused = window.has_focus();
        Self { state, modifiers: Modifiers::NONE }
    }

    /// The modifiers held now.
    pub(crate) fn modifiers(&self) -> Modifiers {
        self.modifiers
    }

    /// Lets egui read `event`. `consumed` says egui used it; `repaint` says a new frame is due. While a binding is
    /// `capturing`, the clipboard shortcuts are keys like any other: the binding may be Ctrl+C.
    pub(crate) fn on_window_event(
        &mut self,
        window: &Window,
        event: &WindowEvent,
        clipboard: &mut Clipboard,
        capturing: bool,
    ) -> EventResponse {
        match event {
            WindowEvent::ModifiersChanged(state) => self.modifiers = modifiers_of(state.state()),
            WindowEvent::Focused(false) => self.modifiers = Modifiers::NONE,
            _ => {}
        }
        if !capturing
            && let WindowEvent::KeyboardInput { event: key, .. } = event
            && key.state == ElementState::Pressed
            && let Some(shortcut) = shortcut(&self.modifiers, &key.logical_key, &key.physical_key)
        {
            let pasted = match shortcut {
                Shortcut::Copy => Some(Event::Copy),
                Shortcut::Cut => Some(Event::Cut),
                Shortcut::Paste => clipboard
                    .text()
                    .filter(|text| !text.is_empty())
                    .map(|text| Event::Paste(text.replace("\r\n", "\n"))),
            };
            if let Some(event) = pasted {
                self.state.egui_input_mut().events.push(event);
            }
            return EventResponse { repaint: true, consumed: true };
        }
        self.state.on_window_event(window, event)
    }

    /// The input gathered since the last frame, for `Context::run`.
    pub(crate) fn take(&mut self, window: &Window) -> RawInput {
        self.state.take_egui_input(window)
    }

    /// Applies what the frame asked of the window: the cursor, the IME, and text to copy.
    pub(crate) fn finish(&mut self, window: &Window, mut output: PlatformOutput, clipboard: &mut Clipboard) {
        output.commands.retain(|command| match command {
            OutputCommand::CopyText(text) => {
                clipboard.set_text(text);
                false
            }
            _ => true,
        });
        self.state.handle_platform_output(window, output);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn character(text: &str) -> Key {
        Key::Character(text.into())
    }

    fn ctrl() -> Modifiers {
        Modifiers { ctrl: true, command: true, ..Modifiers::NONE }
    }

    fn check(modifiers: Modifiers, logical: Key, physical: KeyCode, expected: Option<Shortcut>) {
        assert_eq!(shortcut(&modifiers, &logical, &PhysicalKey::Code(physical)), expected, "{modifiers:?} {logical:?}");
    }

    #[test]
    fn control_with_c_x_or_v_is_a_clipboard_shortcut() {
        check(ctrl(), character("c"), KeyCode::KeyC, Some(Shortcut::Copy));
        check(ctrl(), character("X"), KeyCode::KeyX, Some(Shortcut::Cut));
        check(ctrl(), character("v"), KeyCode::KeyV, Some(Shortcut::Paste));
    }

    #[test]
    fn a_layout_without_latin_letters_is_read_by_the_physical_key() {
        check(ctrl(), character("\u{441}"), KeyCode::KeyC, Some(Shortcut::Copy));
        check(
            ctrl(),
            Key::Unidentified(winit::keyboard::NativeKey::Unidentified),
            KeyCode::KeyV,
            Some(Shortcut::Paste),
        );
    }

    #[test]
    fn insert_and_delete_have_their_classic_shortcuts() {
        check(ctrl(), Key::Named(NamedKey::Insert), KeyCode::Insert, Some(Shortcut::Copy));
        let shift = Modifiers { shift: true, ..Modifiers::NONE };
        check(shift, Key::Named(NamedKey::Insert), KeyCode::Insert, Some(Shortcut::Paste));
        check(shift, Key::Named(NamedKey::Delete), KeyCode::Delete, Some(Shortcut::Cut));
    }

    #[test]
    fn other_presses_are_not_shortcuts() {
        check(Modifiers::NONE, character("c"), KeyCode::KeyC, None);
        check(Modifiers { shift: true, ..ctrl() }, character("c"), KeyCode::KeyC, None);
        check(Modifiers { alt: true, ..ctrl() }, character("v"), KeyCode::KeyV, None);
        check(ctrl(), character("a"), KeyCode::KeyA, None);
        check(Modifiers { shift: true, ..Modifiers::NONE }, character("v"), KeyCode::KeyV, None);
    }

    #[test]
    fn an_unopened_clipboard_costs_nothing_and_says_nothing() {
        let mut clipboard = Clipboard::new();
        assert!(clipboard.take_notice().is_none());
    }
}
