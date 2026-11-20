//! Original CONFIGMENU panel state machine (frontend only). It owns visibility, the dialog, hover/keyboard focus and
//! the control values the panel shows; applying a control to its owner (runtime, window, settings file) is the
//! caller's job, and the menu changes a value only when told the application succeeded.
//! Layout, hit areas and drawing are `openosaka_scene::scene` (`MenuView`, `menu_hit`, `menu_targets`).
use openosaka_runtime::MenuValues;
use openosaka_scene::overlay::menu::{MenuDialog, MenuSetting, MenuTarget, MenuView, menu_hit, menu_targets};

/// Current value of each of the panel's seven settings rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Controls {
    /// `WindowConfig` 0..=2.
    pub resolution: u8,
    /// `WindowMode` 0..=2.
    pub shape: u8,
    pub fix: bool,
    pub topmost: bool,
    pub camera: bool,
    pub hirahira: bool,
    pub sound: bool,
}

impl Controls {
    fn is(&self, setting: MenuSetting) -> bool {
        match setting {
            MenuSetting::Resolution(value) => self.resolution == value,
            MenuSetting::Shape(value) => self.shape == value,
            MenuSetting::Fix(value) => self.fix == value,
            MenuSetting::Topmost(value) => self.topmost == value,
            MenuSetting::Camera(value) => self.camera == value,
            MenuSetting::Hirahira(value) => self.hirahira == value,
            MenuSetting::Sound(value) => self.sound == value,
        }
    }

    fn set(&mut self, setting: MenuSetting) {
        match setting {
            MenuSetting::Resolution(value) => self.resolution = value,
            MenuSetting::Shape(value) => self.shape = value,
            MenuSetting::Fix(value) => self.fix = value,
            MenuSetting::Topmost(value) => self.topmost = value,
            MenuSetting::Camera(value) => self.camera = value,
            MenuSetting::Hirahira(value) => self.hirahira = value,
            MenuSetting::Sound(value) => self.sound = value,
        }
    }
}

/// What the caller must do after an input. Cues are the original menu sounds (`PlayCue`, `00457fa0`): `open` when the
/// panel opens (`0042a9fc`), `kettei` on every control press and confirm (12 sites `0042ab94..0042b3bc`), `cancel`
/// when a dialog is declined (`0042ac1e`, `0042ad62`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Outcome {
    pub cue: Option<&'static str>,
    pub action: Option<Action>,
    /// The panel needs a redraw.
    pub redraw: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    /// Apply this control to its owner, then [`Menu::commit`] on success.
    Apply(MenuSetting),
    /// Decide (or Escape): close the panel and resume the game.
    Resume,
    /// Quit confirmed.
    Quit,
    /// Initialize confirmed.
    Initialize,
}

/// Keyboard commands the panel understands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    Next,
    Previous,
    Activate,
    Cancel,
}

pub(crate) struct Menu {
    pub visible: bool,
    pub controls: Controls,
    /// Balance and completion read at the last pause boundary; the panel is not drawn before they are known.
    pub values: Option<MenuValues>,
    dialog: Option<MenuDialog>,
    focus: Option<MenuTarget>,
    keyboard_focus: bool,
}

/// The UI viewport the panel is laid out in and its model-unit scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Layout {
    pub viewport: (u32, u32),
    pub scale: f32,
}

impl Menu {
    pub(crate) fn new(controls: Controls, visible: bool) -> Self {
        Self { visible, controls, values: None, dialog: None, focus: None, keyboard_focus: false }
    }

    /// Whether the panel is drawn: shown and its numbers known.
    pub(crate) fn shows(&self) -> bool {
        self.visible && self.values.is_some()
    }

    pub(crate) fn open(&mut self) -> Outcome {
        self.visible = true;
        self.dialog = None;
        self.focus = None;
        self.keyboard_focus = false;
        Outcome { cue: Some("open"), redraw: true, ..Outcome::default() }
    }

    /// Keyboard or pointer activation of `target`.
    fn activate(&mut self, target: MenuTarget) -> Outcome {
        let redraw = Outcome { redraw: true, ..Outcome::default() };
        let press = Outcome { cue: Some("kettei"), ..redraw };
        match (self.dialog, target) {
            // The sound plays for every press of a star; the setter only runs when the value differs.
            (None, MenuTarget::Setting(setting)) => {
                Outcome { action: (!self.controls.is(setting)).then_some(Action::Apply(setting)), ..press }
            }
            (None, MenuTarget::Initialize) => {
                Outcome { cue: Some("kettei"), ..self.show_dialog(MenuDialog::Initialize) }
            }
            (None, MenuTarget::Quit) => Outcome { cue: Some("kettei"), ..self.show_dialog(MenuDialog::Quit) },
            (None, MenuTarget::Decide) => Outcome { action: Some(Action::Resume), ..press },
            (Some(_), MenuTarget::DialogCancel) => self.close_dialog(),
            (Some(dialog), MenuTarget::DialogConfirm) => {
                self.dialog = None;
                self.focus = None;
                let action = match dialog {
                    MenuDialog::Quit => Action::Quit,
                    MenuDialog::Initialize => Action::Initialize,
                };
                Outcome { action: Some(action), ..press }
            }
            _ => Outcome::default(),
        }
    }

    fn show_dialog(&mut self, dialog: MenuDialog) -> Outcome {
        self.dialog = Some(dialog);
        // The safe choice is focused first so a stray Enter never confirms.
        self.focus = Some(MenuTarget::DialogCancel);
        Outcome { redraw: true, ..Outcome::default() }
    }

    fn close_dialog(&mut self) -> Outcome {
        self.dialog = None;
        self.focus = None;
        Outcome { cue: Some("cancel"), redraw: true, ..Outcome::default() }
    }

    /// A pointer press at canvas pixel `position`. Outside every target it does nothing, except that a press
    /// outside both dialog buttons cancels the dialog (CONFIRMED original behaviour).
    pub(crate) fn press(&mut self, layout: Layout, position: Option<(i32, i32)>) -> Outcome {
        let cleared = std::mem::take(&mut self.keyboard_focus);
        let hit = position.and_then(|(x, y)| menu_hit(layout.viewport, layout.scale, self.dialog, x, y));
        let mut outcome = match hit {
            Some(target) => {
                self.focus = Some(target);
                self.activate(target)
            }
            None if self.dialog.is_some() => self.close_dialog(),
            None => Outcome::default(),
        };
        outcome.redraw |= cleared;
        outcome
    }

    /// Pointer motion over canvas pixel `position` (`None` outside the canvas); true when the highlight changed.
    pub(crate) fn hover(&mut self, layout: Layout, position: Option<(i32, i32)>) -> bool {
        let hit = position.and_then(|(x, y)| menu_hit(layout.viewport, layout.scale, self.dialog, x, y));
        let cleared = std::mem::take(&mut self.keyboard_focus);
        (std::mem::replace(&mut self.focus, hit) != hit) || cleared
    }

    pub(crate) fn key(&mut self, key: Key) -> Outcome {
        let targets = menu_targets(self.dialog);
        let keyboard = matches!(key, Key::Next | Key::Previous | Key::Activate);
        let changed = keyboard && !self.keyboard_focus;
        self.keyboard_focus |= keyboard;
        let at = self.focus.and_then(|focus| targets.iter().position(|target| *target == focus));
        let step = |forward: bool| {
            let len = targets.len();
            match (at, forward) {
                (Some(at), true) => targets[(at + 1) % len],
                (Some(at), false) => targets[(at + len - 1) % len],
                (None, true) => targets[0],
                (None, false) => targets[len - 1],
            }
        };
        let mut outcome = match key {
            Key::Next | Key::Previous => {
                self.focus = Some(step(key == Key::Next));
                Outcome { redraw: true, ..Outcome::default() }
            }
            Key::Activate => match self.focus {
                Some(target) => self.activate(target),
                None => {
                    self.focus = Some(targets[0]);
                    Outcome { redraw: true, ..Outcome::default() }
                }
            },
            // Escape backs out of a dialog first, then closes the panel.
            Key::Cancel if self.dialog.is_some() => self.close_dialog(),
            // Escape has no original sound (the original has no keyboard path); it is the panel's "back", so `cancel`.
            Key::Cancel => Outcome { cue: Some("cancel"), action: Some(Action::Resume), redraw: true },
        };
        outcome.redraw |= changed;
        outcome
    }

    /// The control was applied to its owner: the star moves.
    pub(crate) fn commit(&mut self, setting: MenuSetting) {
        self.controls.set(setting);
    }

    pub(crate) fn close(&mut self) {
        self.visible = false;
        self.dialog = None;
        self.focus = None;
        self.keyboard_focus = false;
    }

    /// Draw state; `None` until the balance and completion are known.
    pub(crate) fn view(&self, layout: Layout) -> Option<MenuView> {
        let values = self.values?;
        Some(MenuView {
            viewport: layout.viewport,
            scale: layout.scale,
            resolution: self.controls.resolution,
            shape: self.controls.shape,
            fix: self.controls.fix,
            topmost: self.controls.topmost,
            camera: self.controls.camera,
            hirahira: self.controls.hirahira,
            sound: self.controls.sound,
            balance: values.balance,
            progress: values.progress,
            hover: self.focus,
            keyboard_focus: self.keyboard_focus,
            dialog: self.dialog,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu() -> Menu {
        let controls = Controls {
            resolution: 0,
            shape: 1,
            fix: false,
            topmost: false,
            camera: true,
            hirahira: true,
            sound: false,
        };
        let mut menu = Menu::new(controls, true);
        menu.values = Some(MenuValues { balance: 7940, progress: 100.0 * 13.0 / 78.0 });
        menu
    }

    fn focus(menu: &mut Menu, target: MenuTarget) -> Outcome {
        while menu.focus != Some(target) {
            menu.key(Key::Next);
        }
        menu.key(Key::Activate)
    }

    /// Quit and Initialize act only after their confirm dialog; cancel and Escape back out without acting, and
    /// Escape closes the panel only when no dialog is up.
    #[test]
    fn destructive_actions_need_their_confirmation() {
        let mut menu = menu();
        for (target, action) in [(MenuTarget::Quit, Action::Quit), (MenuTarget::Initialize, Action::Initialize)] {
            let opened = focus(&mut menu, target);
            assert_eq!(opened.action, None);
            // Enter on the freshly opened dialog is the safe choice.
            let safe = menu.key(Key::Activate);
            assert_eq!((safe.action, safe.cue), (None, Some("cancel")));
            focus(&mut menu, target);
            assert_eq!(menu.key(Key::Cancel).action, None);
            assert!(menu.visible, "Escape inside a dialog leaves the panel open");
            focus(&mut menu, target);
            let confirm = focus(&mut menu, MenuTarget::DialogConfirm);
            assert_eq!(confirm.action, Some(action));
        }
        assert_eq!(menu.key(Key::Cancel).action, Some(Action::Resume));
    }

    /// A star moves only after the owner accepted the change; selecting the current value asks for nothing.
    #[test]
    fn controls_change_only_on_commit() {
        let mut menu = menu();
        assert_eq!(focus(&mut menu, MenuTarget::Setting(MenuSetting::Sound(false))).action, None);
        let asked = focus(&mut menu, MenuTarget::Setting(MenuSetting::Sound(true)));
        assert_eq!(asked.action, Some(Action::Apply(MenuSetting::Sound(true))));
        assert!(!menu.controls.sound, "a pending or failed application must not move the star");
        menu.commit(MenuSetting::Sound(true));
        assert!(menu.controls.sound);
    }

    #[test]
    fn pointer_input_clears_keyboard_preview_without_changing_values() {
        let mut menu = menu();
        let layout = Layout { viewport: (640, 480), scale: 1.0 };
        assert!(menu.key(Key::Next).redraw);
        assert!(menu.view(layout).unwrap().keyboard_focus);
        let target = menu.focus;
        // Motion over the same target must redraw too: only the keyboard preview changed.
        assert!(menu.hover(layout, Some((314, 131))));
        assert_eq!(menu.focus, target);
        assert!(!menu.view(layout).unwrap().keyboard_focus);
        assert_eq!(menu.controls.resolution, 0);
        menu.key(Key::Next);
        assert!(menu.press(layout, None).redraw);
        assert!(!menu.view(layout).unwrap().keyboard_focus);
        assert_eq!(menu.controls.resolution, 0);
        menu.key(Key::Activate);
        assert!(menu.view(layout).unwrap().keyboard_focus);
    }

    /// `open` on opening, `kettei` on every control press and confirm, `cancel` when a dialog is declined or backed out of.
    #[test]
    fn controls_play_their_original_sounds() {
        let mut menu = menu();
        let layout = Layout { viewport: (640, 480), scale: 1.0 };
        menu.close();
        assert_eq!(menu.open().cue, Some("open"));
        // A star already selected still clicks; only a different value asks for the owner.
        let same = focus(&mut menu, MenuTarget::Setting(MenuSetting::Sound(false)));
        assert_eq!((same.cue, same.action), (Some("kettei"), None));
        let other = focus(&mut menu, MenuTarget::Setting(MenuSetting::Sound(true)));
        assert_eq!((other.cue, other.action), (Some("kettei"), Some(Action::Apply(MenuSetting::Sound(true)))));
        for target in [MenuTarget::Quit, MenuTarget::Initialize] {
            assert_eq!(focus(&mut menu, target).cue, Some("kettei"));
            assert_eq!(menu.key(Key::Cancel).cue, Some("cancel"));
            focus(&mut menu, target);
            assert_eq!(focus(&mut menu, MenuTarget::DialogConfirm).cue, Some("kettei"));
        }
        assert_eq!(focus(&mut menu, MenuTarget::Decide).cue, Some("kettei"));
        // A press outside both dialog buttons declines the dialog (`cancel`).
        focus(&mut menu, MenuTarget::Quit);
        assert_eq!(menu.press(layout, None).cue, Some("cancel"));
    }

    /// The panel is not drawn with unread numbers.
    #[test]
    fn panel_waits_for_real_values() {
        let mut menu = Menu::new(menu().controls, true);
        assert!(!menu.shows() && menu.view(Layout { viewport: (640, 480), scale: 1.0 }).is_none());
        menu.values = Some(MenuValues { balance: 1, progress: 0.0 });
        assert!(menu.shows());
    }
}
