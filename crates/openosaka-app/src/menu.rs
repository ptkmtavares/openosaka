//! Original CONFIGMENU panel state machine (frontend only). It owns visibility, the dialog, hover/keyboard focus and
//! the control values the panel shows; applying a control to its owner (runtime, window, settings file) is the
//! caller's job, and the menu changes a value only when told the application succeeded.
//! Layout, hit areas and drawing are `openosaka_scene::scene` (`MenuView`, `menu_hit`, `menu_targets`).
use std::time::{Duration, Instant};

use openosaka_runtime::MenuValues;
use openosaka_scene::Catalog;
use openosaka_scene::overlay::menu::{MenuDialog, MenuSetting, MenuTarget, MenuView, menu_hit, menu_targets};

/// Time before the panel settles and starts accepting input. Source: `0042aa1e..0042aa7b`.
const SLIDE_DURATION: Duration = Duration::from_millis(100);
/// Starting X at the reference size (root translation of -64000 at 0.01 pixels/unit). Source: `0042aa35..0042aa57`.
const SLIDE_START_X: f32 = -640.0;

/// Entrance phase controlling when panel input is accepted.
enum Slide {
    /// The first presented panel frame has not started the entrance.
    Waiting,
    /// The panel is sliding in from its starting position.
    Entering(Instant),
    /// The panel is in place.
    Settled,
}

/// Current value of each of the panel's seven settings rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Controls {
    /// `WindowConfig` 0..=2.
    pub resolution: u8,
    /// `WindowMode` 0..=2.
    pub shape: u8,
    /// Whether the window position is fixed.
    pub fix: bool,
    /// Whether the window stays above other windows.
    pub topmost: bool,
    /// Whether the camera moves automatically.
    pub camera: bool,
    /// Whether cloth simulation is enabled.
    pub hirahira: bool,
    /// Whether sound is enabled.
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

/// What the caller must do after an input, including the original menu sound cue.
/// Source: 00457fa0, 0042a9fc, 0042ab94..0042b3bc, 0042ac1e, 0042ad62.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Outcome {
    /// Sound cue to play, if any.
    pub cue: Option<&'static str>,
    /// Action to apply, if any.
    pub action: Option<Action>,
    /// The panel needs a redraw.
    pub redraw: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    /// Apply this control to its owner, then [`Menu::commit`] on success.
    Apply(MenuSetting),
    /// Decide: close the panel and resume the game.
    Resume,
    /// Quit confirmed.
    Quit,
    /// Initialize confirmed.
    Initialize,
}

/// Keyboard commands the panel understands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    /// Move focus forwards.
    Next,
    /// Move focus backwards.
    Previous,
    /// Activate the focused control.
    Activate,
}

/// Panel visibility, focus, controls and entrance state.
pub(crate) struct Menu {
    /// Whether the panel is open.
    pub visible: bool,
    /// Current control values.
    pub controls: Controls,
    /// Balance and completion read at the last pause boundary; the panel is not drawn before they are known.
    pub values: Option<MenuValues>,
    dialog: Option<MenuDialog>,
    focus: Option<MenuTarget>,
    keyboard_focus: bool,
    slide: Slide,
}

/// The UI viewport the panel is laid out in and its model-unit scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Layout {
    pub viewport: (u32, u32),
    pub scale: f32,
}

impl Menu {
    pub(crate) fn new(controls: Controls, visible: bool) -> Self {
        Self {
            visible,
            controls,
            values: None,
            dialog: None,
            focus: None,
            keyboard_focus: false,
            slide: Slide::Settled,
        }
    }

    /// Whether the panel is drawn: shown and its numbers known.
    pub(crate) fn shows(&self) -> bool {
        self.visible && self.values.is_some()
    }

    pub(crate) fn open(&mut self) -> Outcome {
        self.visible = true;
        self.slide = Slide::Waiting;
        self.dialog = None;
        self.focus = None;
        self.keyboard_focus = false;
        Outcome { cue: Some("open"), redraw: true, ..Outcome::default() }
    }

    pub(crate) fn accepts_input(&self) -> bool {
        self.shows() && matches!(self.slide, Slide::Settled)
    }

    fn slide_offset(
        &mut self,
        catalog: &Catalog<'_>,
        layout: Layout,
        pointer: Option<(i32, i32)>,
        now: Instant,
    ) -> f32 {
        let start = match self.slide {
            Slide::Settled => return 0.0,
            Slide::Entering(start) => start,
            Slide::Waiting => {
                self.slide = Slide::Entering(now);
                now
            }
        };
        let elapsed = now.saturating_duration_since(start);
        if elapsed >= SLIDE_DURATION {
            self.slide = Slide::Settled;
            self.hover(catalog, layout, pointer);
            return 0.0;
        }
        let remaining = 1.0 - elapsed.as_secs_f32() / SLIDE_DURATION.as_secs_f32();
        // Keep the authored entrance offscreen on wider canvases too.
        let start_x = (SLIDE_START_X * layout.scale).min(-(layout.viewport.0 as f32));
        start_x * remaining * remaining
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
                self.show_dialog(MenuDialog::Initialize);
                press
            }
            (None, MenuTarget::Quit) => {
                self.show_dialog(MenuDialog::Quit);
                press
            }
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
    pub(crate) fn press(&mut self, catalog: &Catalog<'_>, layout: Layout, position: Option<(i32, i32)>) -> Outcome {
        let cleared = std::mem::take(&mut self.keyboard_focus);
        let hit = position.and_then(|(x, y)| menu_hit(catalog, layout.viewport, layout.scale, self.dialog, x, y));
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
    pub(crate) fn hover(&mut self, catalog: &Catalog<'_>, layout: Layout, position: Option<(i32, i32)>) -> bool {
        let hit = position.and_then(|(x, y)| menu_hit(catalog, layout.viewport, layout.scale, self.dialog, x, y));
        let cleared = std::mem::take(&mut self.keyboard_focus);
        (std::mem::replace(&mut self.focus, hit) != hit) || cleared
    }

    pub(crate) fn key(&mut self, catalog: &Catalog<'_>, key: Key) -> Outcome {
        let targets = menu_targets(catalog, self.dialog);
        let changed = !std::mem::replace(&mut self.keyboard_focus, true);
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
    pub(crate) fn view(
        &mut self,
        catalog: &Catalog<'_>,
        layout: Layout,
        pointer: Option<(i32, i32)>,
        now: Instant,
    ) -> Option<MenuView> {
        let values = self.values?;
        Some(MenuView {
            viewport: layout.viewport,
            scale: layout.scale,
            offset_x: self.slide_offset(catalog, layout, pointer, now),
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
    use openosaka_rules::Ruleset;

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
        menu.values = Some(MenuValues { balance: 7940, progress: 100.0 * 13.0 / 78.0, day_seconds: 0.0 });
        menu
    }

    fn focus(catalog: &Catalog<'_>, menu: &mut Menu, target: MenuTarget) -> Outcome {
        for _ in 0..=menu_targets(catalog, menu.dialog).len() {
            if menu.focus == Some(target) {
                return menu.key(catalog, Key::Activate);
            }
            menu.key(catalog, Key::Next);
        }
        panic!("menu target {target:?} is not reachable");
    }

    /// Quit and Initialize act only after their confirm dialog; the safe choice backs out without acting.
    #[test]
    fn destructive_actions_need_their_confirmation() {
        let catalog = Catalog::of(Ruleset::builtin());
        let mut menu = menu();
        for (target, action) in [(MenuTarget::Quit, Action::Quit), (MenuTarget::Initialize, Action::Initialize)] {
            let opened = focus(&catalog, &mut menu, target);
            assert_eq!(opened.action, None);
            // Enter on the freshly opened dialog is the safe choice.
            let safe = menu.key(&catalog, Key::Activate);
            assert_eq!((safe.action, safe.cue), (None, Some("cancel")));
            focus(&catalog, &mut menu, target);
            let confirm = focus(&catalog, &mut menu, MenuTarget::DialogConfirm);
            assert_eq!(confirm.action, Some(action));
        }
    }

    /// A star moves only after the owner accepted the change; selecting the current value asks for nothing.
    #[test]
    fn controls_change_only_on_commit() {
        let catalog = Catalog::of(Ruleset::builtin());
        let mut menu = menu();
        assert_eq!(focus(&catalog, &mut menu, MenuTarget::Setting(MenuSetting::Sound(false))).action, None);
        let asked = focus(&catalog, &mut menu, MenuTarget::Setting(MenuSetting::Sound(true)));
        assert_eq!(asked.action, Some(Action::Apply(MenuSetting::Sound(true))));
        assert!(!menu.controls.sound, "a pending or failed application must not move the star");
        menu.commit(MenuSetting::Sound(true));
        assert!(menu.controls.sound);
    }

    #[test]
    fn reopening_with_the_mouse_preserves_the_muted_setting() {
        let catalog = Catalog::of(Ruleset::builtin());
        let mut menu = menu();
        let layout = Layout { viewport: (640, 480), scale: 1.0 };
        let now = Instant::now();
        let mute = Some((458, 279));
        let decide = Some((444, 376));
        menu.commit(MenuSetting::Sound(true));
        menu.close();
        menu.open();
        menu.view(&catalog, layout, mute, now);
        assert!(menu.view(&catalog, layout, mute, now + SLIDE_DURATION).unwrap().sound);
        let muted = MenuSetting::Sound(false);
        assert_eq!(menu.press(&catalog, layout, mute).action, Some(Action::Apply(muted)));
        menu.commit(muted);
        assert_eq!(menu.press(&catalog, layout, decide).action, Some(Action::Resume));
        menu.close();
        assert!(!menu.shows());

        menu.open();
        menu.view(&catalog, layout, mute, now + SLIDE_DURATION);
        let reopened = menu.view(&catalog, layout, mute, now + 2 * SLIDE_DURATION).unwrap();
        assert!(!reopened.sound && menu.accepts_input());
        assert_eq!(menu.press(&catalog, layout, mute).action, None, "reopening did not reactivate sound");
    }

    #[test]
    fn pointer_input_clears_keyboard_preview_without_changing_values() {
        let catalog = Catalog::of(Ruleset::builtin());
        let mut menu = menu();
        let layout = Layout { viewport: (640, 480), scale: 1.0 };
        assert!(menu.key(&catalog, Key::Next).redraw);
        assert!(menu.view(&catalog, layout, None, Instant::now()).unwrap().keyboard_focus);
        let target = menu.focus;
        // Motion over the same target must redraw too: only the keyboard preview changed.
        assert!(menu.hover(&catalog, layout, Some((314, 131))));
        assert_eq!(menu.focus, target);
        assert!(!menu.view(&catalog, layout, None, Instant::now()).unwrap().keyboard_focus);
        assert_eq!(menu.controls.resolution, 0);
        menu.key(&catalog, Key::Next);
        assert!(menu.press(&catalog, layout, None).redraw);
        assert!(!menu.view(&catalog, layout, None, Instant::now()).unwrap().keyboard_focus);
        assert_eq!(menu.controls.resolution, 0);
        menu.key(&catalog, Key::Activate);
        assert!(menu.view(&catalog, layout, None, Instant::now()).unwrap().keyboard_focus);
    }

    /// `open` on opening, `kettei` on every control press and confirm, `cancel` when a dialog is declined or backed out of.
    #[test]
    fn controls_play_their_original_sounds() {
        let catalog = Catalog::of(Ruleset::builtin());
        let mut menu = menu();
        let layout = Layout { viewport: (640, 480), scale: 1.0 };
        menu.close();
        assert_eq!(menu.open().cue, Some("open"));
        // A star already selected still clicks; only a different value asks for the owner.
        let same = focus(&catalog, &mut menu, MenuTarget::Setting(MenuSetting::Sound(false)));
        assert_eq!((same.cue, same.action), (Some("kettei"), None));
        let other = focus(&catalog, &mut menu, MenuTarget::Setting(MenuSetting::Sound(true)));
        assert_eq!((other.cue, other.action), (Some("kettei"), Some(Action::Apply(MenuSetting::Sound(true)))));
        for target in [MenuTarget::Quit, MenuTarget::Initialize] {
            assert_eq!(focus(&catalog, &mut menu, target).cue, Some("kettei"));
            assert_eq!(menu.key(&catalog, Key::Activate).cue, Some("cancel"));
            focus(&catalog, &mut menu, target);
            assert_eq!(focus(&catalog, &mut menu, MenuTarget::DialogConfirm).cue, Some("kettei"));
        }
        assert_eq!(focus(&catalog, &mut menu, MenuTarget::Decide).cue, Some("kettei"));
        // A press outside both dialog buttons declines the dialog (`cancel`).
        focus(&catalog, &mut menu, MenuTarget::Quit);
        assert_eq!(menu.press(&catalog, layout, None).cue, Some("cancel"));
    }

    #[test]
    fn each_open_slides_in_before_the_panel_accepts_input() {
        let catalog = Catalog::of(Ruleset::builtin());
        let mut menu = menu();
        let layout = Layout { viewport: (1280, 960), scale: 2.0 };
        let pointer = Some((656, 752));
        let mut start = Instant::now();
        for _ in 0..2 {
            menu.open();
            let initial = menu.view(&catalog, layout, pointer, start).unwrap();
            assert!(initial.offset_x + 0.5 * layout.viewport.0 as f32 + 192.0 * layout.scale <= 0.0);
            let middle = menu.view(&catalog, layout, pointer, start + Duration::from_millis(50)).unwrap();
            assert_eq!(middle.offset_x, initial.offset_x * 0.25);
            assert!(!menu.accepts_input());
            start += Duration::from_millis(100);
            let settled = menu.view(&catalog, layout, pointer, start).unwrap();
            assert_eq!(settled.offset_x, 0.0);
            assert_eq!(settled.hover, Some(MenuTarget::Quit));
            assert!(menu.accepts_input());
            menu.close();
        }
    }

    /// The panel is not drawn with unread numbers.
    #[test]
    fn panel_waits_for_real_values() {
        let catalog = Catalog::of(Ruleset::builtin());
        let mut menu = Menu::new(menu().controls, true);
        let layout = Layout { viewport: (640, 480), scale: 1.0 };
        assert!(!menu.shows() && menu.view(&catalog, layout, None, Instant::now()).is_none());
        menu.values = Some(MenuValues { balance: 1, progress: 0.0, day_seconds: 0.0 });
        assert!(menu.shows());
    }
}
