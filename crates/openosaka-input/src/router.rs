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

/// An input of the game that a binding drives. The zoom is the wheel's own and is asked with [`Router::zoom`].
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
    /// Every action, in the order [`Inputs::iter`] yields them.
    const ALL: [Self; 7] = [Self::Exit, Self::Menu, Self::Camera, Self::Shop, Self::Shift, Self::Speed, Self::Report];

    /// Whether the action lasts as long as its trigger is held (and so has a release).
    const fn lasts(self) -> bool {
        matches!(self, Self::Camera | Self::Shift)
    }

    const fn bit(self) -> u8 {
        1 << self as u8
    }
}

const _: () = assert!(Action::ALL.len() <= u8::BITS as usize, "`Inputs` holds one bit per action in a `u8`");

/// Which way the wheel zooms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoomDirection {
    /// Rolling the wheel up zooms in.
    Normal,
    /// The `zoom_inverted` setting: rolling the wheel up zooms out.
    Inverted,
}

impl ZoomDirection {
    /// The factor a wheel turn is multiplied by: `1.0`, or `-1.0` when inverted.
    pub const fn sign(self) -> f64 {
        match self {
            Self::Normal => 1.0,
            Self::Inverted => -1.0,
        }
    }
}

/// A set of actions: what one trigger starts or ends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Inputs(u8);

impl Inputs {
    /// Whether `action` is in the set.
    pub const fn contains(self, action: Action) -> bool {
        self.0 & action.bit() != 0
    }

    /// The set with `action` added.
    const fn with(self, action: Action) -> Self {
        Self(self.0 | action.bit())
    }

    /// The actions of the set, in a fixed order.
    pub fn iter(self) -> impl Iterator<Item = Action> {
        Action::ALL.into_iter().filter(move |action| self.contains(*action))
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

    /// Replaces bindings and releases any remembered modifiers.
    pub fn set_controls(&mut self, controls: ControlSettings) {
        self.controls = controls;
        self.held = Modifiers::NONE;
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
    pub fn pressed(&self, trigger: Trigger) -> Inputs {
        let held = self.held_besides(trigger);
        let mut most = 0;
        let mut started = Inputs::default();
        for (action, binding) in self.bindings() {
            let Some(binding) = binding.filter(|binding| binding.trigger == trigger && binding.modifiers.within(held))
            else {
                continue;
            };
            let listed = binding.modifiers.count();
            if started == Inputs::default() || listed > most {
                most = listed;
                started = Inputs::default().with(action);
            } else if listed == most {
                started = started.with(action);
            }
        }
        started
    }

    /// The held actions that releasing `trigger` ends.
    pub fn released(&self, trigger: Trigger) -> Inputs {
        self.bindings()
            .into_iter()
            .filter(|(action, binding)| action.lasts() && binding.is_some_and(|binding| binding.trigger == trigger))
            .fold(Inputs::default(), |ended, (action, _)| ended.with(action))
    }

    /// Which way the wheel zooms now, if the zoom binding is the wheel and its modifiers are held; `None` when the wheel
    /// does nothing.
    pub fn zoom(&self) -> Option<ZoomDirection> {
        self.controls
            .zoom
            .filter(|binding| binding.trigger == Trigger::Wheel && binding.modifiers.within(self.held))
            .map(|_| if self.controls.zoom_inverted { ZoomDirection::Inverted } else { ZoomDirection::Normal })
    }
}
