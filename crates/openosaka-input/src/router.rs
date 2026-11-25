//! Which input of the game a pressed trigger is. The bindings of `[controls]` map a trigger (a key, a mouse button) with
//! the modifiers held to an [`Action`]; this is the one place that decides it, for the window and the wallpaper alike.
//!
//! The rules:
//! - A binding matches when its trigger is the pressed one and every modifier it lists is held; other modifiers may be
//!   held too (Shift held while pressing the left button is still the camera, as in the window). When several
//!   bindings of one trigger match, the ones that list the most modifiers win, so `shift+mouse:left` takes the press
//!   from `mouse:left` while Shift is held.
//! - A modifier key does not count itself as held: pressing `Shift` is matched against the modifiers held besides it.
//! - A release ends the held actions (the camera, Shift) bound to the released trigger, whatever modifiers are held by
//!   then: the modifier may have been let go first.

use openosaka_config::{Binding, ControlSettings, Modifiers, Trigger};

/// An input of the game that a binding drives. The zoom is the wheel's own and is asked with [`Router::zooms`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Closes the window and saves.
    Exit,
    /// Opens the in-game menu.
    Menu,
    /// The camera hold: a drag turns the camera. Lasts while its trigger is held.
    Camera,
    /// The click on the TV shop offer.
    Shop,
    /// The camera's shift state. Lasts while its trigger is held.
    Shift,
    /// Jumps to the next speed preset.
    Speed,
    /// Marks a bug moment.
    Report,
}

impl Action {
    /// Whether the action lasts as long as its trigger is held (and so has a release).
    const fn lasts(self) -> bool {
        matches!(self, Self::Camera | Self::Shift)
    }
}

/// The bindings of one frontend and the modifiers held now.
#[derive(Debug)]
pub struct Router {
    controls: ControlSettings,
    held: Modifiers,
}

impl Router {
    /// A router for `controls`, with no modifier held.
    pub fn new(controls: ControlSettings) -> Self {
        Self { controls, held: Modifiers::NONE }
    }

    /// The modifiers held now, as the frontend's keyboard reports them. A frontend without a keyboard never sets any.
    pub fn set_modifiers(&mut self, held: Modifiers) {
        self.held = held;
    }

    /// The modifiers held now.
    pub fn modifiers(&self) -> Modifiers {
        self.held
    }

    fn bindings(&self) -> [(Action, Option<Binding>); 7] {
        let controls = &self.controls;
        [
            (Action::Exit, controls.exit),
            (Action::Menu, controls.menu),
            (Action::Camera, controls.camera),
            (Action::Shop, controls.shop),
            (Action::Shift, controls.shift),
            (Action::Speed, controls.speed),
            (Action::Report, controls.report),
        ]
    }

    /// The modifiers held besides the one `trigger` is.
    fn held_besides(&self, trigger: Trigger) -> Modifiers {
        match trigger {
            Trigger::Key(key) => key.modifier().map_or(self.held, |modifier| self.held.without(modifier)),
            Trigger::Button(_) | Trigger::Wheel => self.held,
        }
    }

    /// The actions that pressing `trigger` starts now.
    pub fn pressed(&self, trigger: Trigger) -> impl Iterator<Item = Action> + use<> {
        let held = self.held_besides(trigger);
        let matching: Vec<(Action, usize)> = self
            .bindings()
            .into_iter()
            .filter_map(|(action, binding)| {
                let binding = binding.filter(|binding| binding.trigger == trigger && binding.modifiers.within(held))?;
                Some((action, binding.modifiers.count()))
            })
            .collect();
        let most = matching.iter().map(|(_, count)| *count).max().unwrap_or(0);
        matching.into_iter().filter(move |(_, count)| *count == most).map(|(action, _)| action)
    }

    /// The held actions that releasing `trigger` ends.
    pub fn released(&self, trigger: Trigger) -> impl Iterator<Item = Action> + use<> {
        self.bindings().into_iter().filter_map(move |(action, binding)| {
            (action.lasts() && binding.is_some_and(|binding| binding.trigger == trigger)).then_some(action)
        })
    }

    /// Whether the wheel zooms now: the zoom binding is the wheel and its modifiers are held.
    pub fn zooms(&self) -> bool {
        self.controls
            .zoom
            .is_some_and(|binding| binding.trigger == Trigger::Wheel && binding.modifiers.within(self.held))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_config::{BoundKey, MouseButton};

    const SHIFT: Modifiers = Modifiers { shift: true, ctrl: false, alt: false };
    const CTRL: Modifiers = Modifiers { shift: false, ctrl: true, alt: false };

    fn key(key: BoundKey) -> Trigger {
        Trigger::Key(key)
    }

    fn button(button: MouseButton) -> Trigger {
        Trigger::Button(button)
    }

    fn router(held: Modifiers, edit: impl FnOnce(&mut ControlSettings)) -> Router {
        let mut controls = ControlSettings::default();
        edit(&mut controls);
        let mut router = Router::new(controls);
        router.set_modifiers(held);
        router
    }

    fn pressed(router: &Router, trigger: Trigger) -> Vec<Action> {
        router.pressed(trigger).collect()
    }

    /// With the shipped bindings every trigger is what the window always did; Shift held does not take the camera
    /// away from the left button.
    #[test]
    fn the_shipped_bindings_are_the_windows_inputs() {
        use Action::*;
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
            ("shift key (held besides itself: nothing)", &shifted, key(BoundKey::Shift), vec![Shift]),
            ("a key nothing is bound to", &plain, key(BoundKey::Q), vec![]),
        ] {
            assert_eq!(pressed(router, trigger), expected, "{name}");
        }
    }

    #[test]
    fn a_modifier_in_a_binding_must_be_held_and_the_most_specific_binding_wins() {
        use Action::*;
        let bind = |controls: &mut ControlSettings| {
            controls.menu = Binding::parse("shift+mouse:left").unwrap();
            controls.exit = Binding::parse("ctrl+Q").unwrap();
        };
        for (name, held, trigger, expected) in [
            ("shift+left without shift", Modifiers::NONE, button(MouseButton::Left), vec![Camera, Shop]),
            ("shift+left with shift", SHIFT, button(MouseButton::Left), vec![Menu]),
            ("ctrl+Q without ctrl", Modifiers::NONE, key(BoundKey::Q), vec![]),
            ("ctrl+Q with ctrl", CTRL, key(BoundKey::Q), vec![Exit]),
            (
                "ctrl+Q with ctrl and shift",
                Modifiers { shift: true, ctrl: true, alt: false },
                key(BoundKey::Q),
                vec![Exit],
            ),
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
        assert_eq!(with(SHIFT, |_| {}), [Action::Shift]);
        assert_eq!(with(ctrl_shift, |_| {}), [Action::Shift]);
        let bound = |controls: &mut ControlSettings| controls.shift = Binding::parse("ctrl+Shift").unwrap();
        assert_eq!(with(SHIFT, bound), []);
        assert_eq!(with(ctrl_shift, bound), [Action::Shift]);
    }

    #[test]
    fn a_release_ends_the_held_actions_whatever_modifiers_are_held_by_then() {
        let router = router(Modifiers::NONE, |controls| {
            controls.camera = Binding::parse("shift+mouse:left").unwrap();
        });
        assert_eq!(router.released(button(MouseButton::Left)).collect::<Vec<_>>(), [Action::Camera]);
        // The shop click, the menu and the one-shot keys have no release.
        let defaults = Router::new(ControlSettings::default());
        assert_eq!(defaults.released(button(MouseButton::Left)).collect::<Vec<_>>(), [Action::Camera]);
        assert_eq!(defaults.released(button(MouseButton::Right)).count(), 0);
        assert_eq!(defaults.released(key(BoundKey::Escape)).count(), 0);
        assert_eq!(defaults.released(key(BoundKey::Shift)).collect::<Vec<_>>(), [Action::Shift]);
    }

    #[test]
    fn an_input_that_is_off_never_fires() {
        let off = router(Modifiers::NONE, |controls| {
            controls.exit = None;
            controls.camera = None;
            controls.zoom = None;
        });
        assert_eq!(pressed(&off, key(BoundKey::Escape)), []);
        assert_eq!(pressed(&off, button(MouseButton::Left)), [Action::Shop]);
        assert_eq!(off.released(button(MouseButton::Left)).count(), 0);
        assert!(!off.zooms());
    }

    #[test]
    fn the_wheel_zooms_when_its_modifiers_are_held() {
        let ctrl_wheel = |controls: &mut ControlSettings| controls.zoom = Binding::parse("ctrl+wheel").unwrap();
        assert!(router(Modifiers::NONE, |_| {}).zooms());
        assert!(router(SHIFT, |_| {}).zooms(), "a plain wheel binding zooms with a modifier held too");
        assert!(!router(Modifiers::NONE, ctrl_wheel).zooms());
        assert!(router(CTRL, ctrl_wheel).zooms());
    }
}
