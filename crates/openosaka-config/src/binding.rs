//! What a binding of `[controls]` names: a keyboard key, a mouse button or the wheel, with the modifiers that must be
//! held. The text form is `[ctrl+][alt+][shift+]TRIGGER` (case-insensitive, canonical lowercase modifiers) where TRIGGER
//! is a key name (`F9`, `Q`, `Escape`, `Shift`, ...), `mouse:left`, `mouse:right`, `mouse:middle` or `wheel`; `off`
//! means no binding and is a `None` of the setting, never a `Binding`.
//!
//! Keys are physical positions (the key that is `Q` on a QWERTY keyboard), not the letters a layout prints on them.

use std::fmt;

macro_rules! bound_keys {
    ($($variant:ident = $name:literal),* $(,)?) => {
        /// A keyboard key a binding can name.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum BoundKey {
            $(
                #[doc = concat!("The `", $name, "` key.")]
                $variant,
            )*
        }

        impl BoundKey {
            /// Every key a binding can name, in the order of the documentation.
            pub const ALL: &'static [Self] = &[$(Self::$variant),*];

            /// The canonical name: what the settings file shows and `Binding::parse` accepts.
            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name),*
                }
            }
        }
    };
}

bound_keys! {
    F1 = "F1", F2 = "F2", F3 = "F3", F4 = "F4", F5 = "F5", F6 = "F6",
    F7 = "F7", F8 = "F8", F9 = "F9", F10 = "F10", F11 = "F11", F12 = "F12",
    A = "A", B = "B", C = "C", D = "D", E = "E", F = "F", G = "G", H = "H", I = "I", J = "J", K = "K", L = "L", M = "M",
    N = "N", O = "O", P = "P", Q = "Q", R = "R", S = "S", T = "T", U = "U", V = "V", W = "W", X = "X", Y = "Y", Z = "Z",
    Digit0 = "0", Digit1 = "1", Digit2 = "2", Digit3 = "3", Digit4 = "4",
    Digit5 = "5", Digit6 = "6", Digit7 = "7", Digit8 = "8", Digit9 = "9",
    Slash = "/", Escape = "Escape", Space = "Space", Enter = "Enter", Tab = "Tab", Backspace = "Backspace",
    Insert = "Insert", Delete = "Delete", Home = "Home", End = "End", PageUp = "PageUp", PageDown = "PageDown",
    ArrowUp = "ArrowUp", ArrowDown = "ArrowDown", ArrowLeft = "ArrowLeft", ArrowRight = "ArrowRight",
    Shift = "Shift", Ctrl = "Ctrl", Alt = "Alt",
}

impl BoundKey {
    fn parse(text: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|key| key.name().eq_ignore_ascii_case(text))
    }

    /// The modifier this key is, either side of the keyboard: holding it counts as holding the modifier.
    pub fn modifier(self) -> Option<Modifier> {
        match self {
            Self::Shift => Some(Modifier::Shift),
            Self::Ctrl => Some(Modifier::Ctrl),
            Self::Alt => Some(Modifier::Alt),
            _ => None,
        }
    }
}

/// A modifier that a binding can require to be held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modifier {
    /// Either Shift key.
    Shift,
    /// Either Ctrl key.
    Ctrl,
    /// Either Alt key.
    Alt,
}

impl Modifier {
    const fn name(self) -> &'static str {
        match self {
            Self::Shift => "shift",
            Self::Ctrl => "ctrl",
            Self::Alt => "alt",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        [Self::Ctrl, Self::Alt, Self::Shift].into_iter().find(|modifier| modifier.name().eq_ignore_ascii_case(text))
    }
}

/// The modifiers held at one moment, or required by one binding.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    /// A Shift key is held.
    pub shift: bool,
    /// A Ctrl key is held.
    pub ctrl: bool,
    /// An Alt key is held.
    pub alt: bool,
}

impl Modifiers {
    /// No modifier.
    pub const NONE: Self = Self { shift: false, ctrl: false, alt: false };

    /// The same modifiers without `modifier`.
    #[must_use]
    pub const fn without(mut self, modifier: Modifier) -> Self {
        match modifier {
            Modifier::Shift => self.shift = false,
            Modifier::Ctrl => self.ctrl = false,
            Modifier::Alt => self.alt = false,
        }
        self
    }

    /// How many modifiers are set.
    pub fn count(self) -> usize {
        usize::from(self.shift) + usize::from(self.ctrl) + usize::from(self.alt)
    }

    /// Whether every modifier set here is also held in `held` (a modifier that is held and not set here is allowed).
    pub fn within(self, held: Self) -> bool {
        (!self.shift || held.shift) && (!self.ctrl || held.ctrl) && (!self.alt || held.alt)
    }

    fn contains(self, modifier: Modifier) -> bool {
        match modifier {
            Modifier::Shift => self.shift,
            Modifier::Ctrl => self.ctrl,
            Modifier::Alt => self.alt,
        }
    }

    fn set(&mut self, modifier: Modifier) {
        match modifier {
            Modifier::Shift => self.shift = true,
            Modifier::Ctrl => self.ctrl = true,
            Modifier::Alt => self.alt = true,
        }
    }
}

/// A mouse button a binding can name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MouseButton {
    /// The left button (the primary one of a right-handed mouse).
    Left,
    /// The right button.
    Right,
    /// The middle button, the wheel's click.
    Middle,
}

impl MouseButton {
    /// Every button a binding can name.
    pub const ALL: &'static [Self] = &[Self::Left, Self::Right, Self::Middle];

    const fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Middle => "middle",
        }
    }
}

/// What is pressed or turned.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Trigger {
    /// A keyboard key.
    Key(BoundKey),
    /// A mouse button.
    Button(MouseButton),
    /// The mouse wheel.
    Wheel,
}

/// One binding: a trigger and the modifiers that must be held with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    /// The modifiers that must be held; others may be held too (see the router of `openosaka-input`).
    pub modifiers: Modifiers,
    /// What is pressed or turned.
    pub trigger: Trigger,
}

impl Binding {
    /// A key with no modifier.
    pub const fn key(key: BoundKey) -> Self {
        Self { modifiers: Modifiers::NONE, trigger: Trigger::Key(key) }
    }

    /// A mouse button with no modifier.
    pub const fn button(button: MouseButton) -> Self {
        Self { modifiers: Modifiers::NONE, trigger: Trigger::Button(button) }
    }

    /// The wheel with no modifier.
    pub const fn wheel() -> Self {
        Self { modifiers: Modifiers::NONE, trigger: Trigger::Wheel }
    }

    /// The binding a setting text names; `Ok(None)` is `off`.
    pub fn parse(text: &str) -> Result<Option<Self>, BindingError> {
        let text = text.trim();
        if text.eq_ignore_ascii_case("off") {
            return Ok(None);
        }
        let mut parts = text.split('+').map(str::trim);
        let trigger_text = parts.next_back().filter(|part| !part.is_empty()).ok_or(BindingError::Empty)?;
        let mut modifiers = Modifiers::NONE;
        for part in parts {
            let modifier = Modifier::parse(part).ok_or_else(|| BindingError::UnknownModifier(part.to_owned()))?;
            if modifiers.contains(modifier) {
                return Err(BindingError::RepeatedModifier(modifier));
            }
            modifiers.set(modifier);
        }
        let trigger = parse_trigger(trigger_text)?;
        if let Trigger::Key(key) = trigger
            && let Some(modifier) = key.modifier()
            && modifiers.contains(modifier)
        {
            return Err(BindingError::RepeatedModifier(modifier));
        }
        Ok(Some(Self { modifiers, trigger }))
    }
}

fn parse_trigger(text: &str) -> Result<Trigger, BindingError> {
    if text.eq_ignore_ascii_case("wheel") {
        return Ok(Trigger::Wheel);
    }
    if let Some((scheme, button)) = text.split_once(':')
        && scheme.eq_ignore_ascii_case("mouse")
    {
        return MouseButton::ALL
            .iter()
            .copied()
            .find(|candidate| candidate.name().eq_ignore_ascii_case(button))
            .map(Trigger::Button)
            .ok_or_else(|| BindingError::UnknownTrigger(text.to_owned()));
    }
    BoundKey::parse(text).map(Trigger::Key).ok_or_else(|| BindingError::UnknownTrigger(text.to_owned()))
}

impl fmt::Display for Binding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for modifier in [Modifier::Ctrl, Modifier::Alt, Modifier::Shift] {
            if self.modifiers.contains(modifier) {
                write!(f, "{}+", modifier.name())?;
            }
        }
        match self.trigger {
            Trigger::Key(key) => f.write_str(key.name()),
            Trigger::Button(button) => write!(f, "mouse:{}", button.name()),
            Trigger::Wheel => f.write_str("wheel"),
        }
    }
}

/// Why a binding text is refused.
#[derive(Debug, PartialEq, Eq)]
pub enum BindingError {
    /// No trigger: the text is empty or ends in `+`.
    Empty,
    /// A part before the last `+` that is not `ctrl`, `alt` or `shift`.
    UnknownModifier(String),
    /// The last part is no key name, `mouse:left|right|middle` or `wheel`.
    UnknownTrigger(String),
    /// A modifier named twice, or named with the key that is that modifier.
    RepeatedModifier(Modifier),
}

impl fmt::Display for BindingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("a binding names a key, a mouse button or the wheel"),
            Self::UnknownModifier(text) => write!(f, "`{text}` is not a modifier (ctrl, alt, shift)"),
            Self::UnknownTrigger(text) => write!(f, "`{text}` is no key, `mouse:left|right|middle` or `wheel`"),
            Self::RepeatedModifier(modifier) => write!(f, "the modifier {} is named twice", modifier.name()),
        }
    }
}

impl std::error::Error for BindingError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn bound(text: &str) -> Option<Binding> {
        Binding::parse(text).unwrap()
    }

    /// Every text a binding accepts reads back as its canonical form; case does not matter.
    #[test]
    fn a_binding_text_reads_back_as_its_canonical_form() {
        for (text, canonical) in [
            ("F9", "F9"),
            ("f11", "F11"),
            ("q", "Q"),
            ("5", "5"),
            ("escape", "Escape"),
            ("SHIFT", "Shift"),
            ("wheel", "wheel"),
            ("Mouse:Left", "mouse:left"),
            ("mouse:right", "mouse:right"),
            ("shift+mouse:left", "shift+mouse:left"),
            ("Shift+Ctrl+F1", "ctrl+shift+F1"),
            (" shift + ctrl + F1 ", "ctrl+shift+F1"),
            ("alt+wheel", "alt+wheel"),
        ] {
            let binding = bound(text).unwrap_or_else(|| panic!("{text} is off"));
            assert_eq!(binding.to_string(), canonical, "{text}");
            assert_eq!(bound(canonical), Some(binding), "{canonical} is stable");
        }
        assert_eq!(bound("off"), None);
        assert_eq!(bound("OFF"), None);
        assert_eq!(bound(" off "), None);
    }

    #[test]
    fn what_is_no_binding_is_refused() {
        for (text, error) in [
            ("", BindingError::Empty),
            ("shift+", BindingError::Empty),
            ("shift+  ", BindingError::Empty),
            ("F13", BindingError::UnknownTrigger("F13".into())),
            ("F0", BindingError::UnknownTrigger("F0".into())),
            ("ab", BindingError::UnknownTrigger("ab".into())),
            ("mouse:x1", BindingError::UnknownTrigger("mouse:x1".into())),
            ("mouse", BindingError::UnknownTrigger("mouse".into())),
            ("F+1", BindingError::UnknownModifier("F".into())),
            ("meta+A", BindingError::UnknownModifier("meta".into())),
            ("shift+shift+A", BindingError::RepeatedModifier(Modifier::Shift)),
            ("shift+Shift", BindingError::RepeatedModifier(Modifier::Shift)),
        ] {
            assert_eq!(Binding::parse(text), Err(error), "{text:?}");
        }
    }

    #[test]
    fn a_modifier_key_is_its_modifier() {
        assert_eq!(BoundKey::Shift.modifier(), Some(Modifier::Shift));
        assert_eq!(BoundKey::Q.modifier(), None);
        assert!(!Modifiers { shift: true, ctrl: true, alt: false }.without(Modifier::Shift).shift);
    }
}
