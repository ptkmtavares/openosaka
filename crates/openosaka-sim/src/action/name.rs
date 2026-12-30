//! The name of a queued command.
use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

/// The name of a [`Command`](super::Command): a literal of the built-in tables, or text a ruleset owns.
///
/// Cloning never allocates: a literal is a pointer and an owned name is a reference count.
#[derive(Clone)]
pub struct Name(Repr);

#[derive(Clone)]
enum Repr {
    Fixed(&'static str),
    Shared(Arc<str>),
    AudioEvent(Arc<str>),
    /// An accessory key to put on (`true`) or take off.
    Wardrobe(Arc<str>, bool),
    /// The element of a prop to show (`true`) or hide.
    Prop(Arc<str>, bool),
    /// The element of a prop that plays the one of its clips the command's one parameter counts to.
    PropPlay(Arc<str>),
    /// The speech whose balloon shows for the command's one parameter, in milliseconds.
    Speech(Arc<str>),
    /// A camera shot to show for the command's one parameter, in milliseconds.
    Shot(Arc<str>),
    /// An item key she is given.
    Gift(Arc<str>),
    /// A counter that changes by the command's one parameter.
    Count(Arc<str>),
    /// The room's own light multiplied by the command's parameters: red, green, blue and the milliseconds.
    RoomLight,
    /// A screen effect to run for the command's one parameter, in milliseconds.
    Screen(Arc<str>),
    /// The room's clock put on the command's one parameter, in seconds of the day.
    Clock,
}

/// The name of the command that multiplies the room's own light, which `a.emit` takes too.
pub(crate) const ROOM_LIGHT: &str = "roomlight";
/// The name of the command that runs a screen effect, which `a.emit` takes too.
pub(crate) const SCREEN: &str = "screen";
/// The text of the command that moves the room's clock, for errors and traces.
const CLOCK: &str = "clock";

impl Name {
    /// A literal, usable in a `const` table.
    pub const fn fixed(text: &'static str) -> Self {
        Self(Repr::Fixed(text))
    }

    /// A name that does not outlive a literal: the first clone shares it afterwards.
    pub fn shared(text: impl Into<Arc<str>>) -> Self {
        Self(Repr::Shared(text.into()))
    }

    pub(crate) fn audio_event(text: impl Into<Arc<str>>) -> Self {
        Self(Repr::AudioEvent(text.into()))
    }

    pub(crate) fn is_audio_event(&self) -> bool {
        matches!(self.0, Repr::AudioEvent(_))
    }

    /// Puts the accessory `key` on (`wear`) or takes it off.
    pub(crate) fn wardrobe_change(key: impl Into<Arc<str>>, wear: bool) -> Self {
        Self(Repr::Wardrobe(key.into(), wear))
    }

    /// The accessory and whether it goes on, when the name is a wardrobe change.
    pub(crate) fn wardrobe(&self) -> Option<(&Arc<str>, bool)> {
        match &self.0 {
            Repr::Wardrobe(key, wear) => Some((key, *wear)),
            _ => None,
        }
    }

    /// Shows or hides the prop that hangs under `element`.
    pub(crate) fn prop_change(element: impl Into<Arc<str>>, shown: bool) -> Self {
        Self(Repr::Prop(element.into(), shown))
    }

    /// The prop's element and whether it shows, when the name is a prop change.
    pub(crate) fn prop(&self) -> Option<(&Arc<str>, bool)> {
        match &self.0 {
            Repr::Prop(element, shown) => Some((element, *shown)),
            _ => None,
        }
    }

    /// Has the prop that hangs under `element` play the one of its clips the command's parameter counts to.
    pub(crate) fn prop_play(element: impl Into<Arc<str>>) -> Self {
        Self(Repr::PropPlay(element.into()))
    }

    /// The prop's element, when the name has one play a clip.
    pub(crate) fn played_prop(&self) -> Option<&Arc<str>> {
        match &self.0 {
            Repr::PropPlay(element) => Some(element),
            _ => None,
        }
    }

    /// Shows the balloon of the speech `name` for the command's parameter.
    pub(crate) fn say(name: impl Into<Arc<str>>) -> Self {
        Self(Repr::Speech(name.into()))
    }

    /// The speech, when the name shows a balloon.
    pub(crate) fn speech(&self) -> Option<&Arc<str>> {
        match &self.0 {
            Repr::Speech(name) => Some(name),
            _ => None,
        }
    }

    /// Shows the camera shot `name` for the command's parameter.
    pub(crate) fn shot(name: impl Into<Arc<str>>) -> Self {
        Self(Repr::Shot(name.into()))
    }

    /// The shot's name, when the name shows a camera shot.
    pub(crate) fn camera_shot(&self) -> Option<&Arc<str>> {
        match &self.0 {
            Repr::Shot(name) => Some(name),
            _ => None,
        }
    }

    /// Multiplies the room's own light by the command's parameters.
    pub(crate) const fn room_light() -> Self {
        Self(Repr::RoomLight)
    }

    /// Whether the name multiplies the room's light.
    pub(crate) fn is_room_light(&self) -> bool {
        matches!(self.0, Repr::RoomLight)
    }

    /// Runs the screen effect `name` for the command's parameter.
    pub(crate) fn screen(name: impl Into<Arc<str>>) -> Self {
        Self(Repr::Screen(name.into()))
    }

    /// The effect's name, when the name runs a screen effect.
    pub(crate) fn screen_effect(&self) -> Option<&Arc<str>> {
        match &self.0 {
            Repr::Screen(name) => Some(name),
            _ => None,
        }
    }

    /// Puts the room's clock on the command's parameter.
    pub(crate) const fn clock() -> Self {
        Self(Repr::Clock)
    }

    /// Whether the name moves the clock.
    pub(crate) fn is_clock(&self) -> bool {
        matches!(self.0, Repr::Clock)
    }

    /// Gives her the item `key`.
    pub(crate) fn give(key: impl Into<Arc<str>>) -> Self {
        Self(Repr::Gift(key.into()))
    }

    /// The item, when the name is a gift.
    pub(crate) fn gift(&self) -> Option<&Arc<str>> {
        match &self.0 {
            Repr::Gift(key) => Some(key),
            _ => None,
        }
    }

    /// Whether the name gives or counts, which changes what the save keeps.
    pub(crate) fn changes_progression(&self) -> bool {
        matches!(self.0, Repr::Gift(_) | Repr::Count(_))
    }

    /// Changes the counter `key` by the command's parameter.
    pub(crate) fn count(key: impl Into<Arc<str>>) -> Self {
        Self(Repr::Count(key.into()))
    }

    /// The counter, when the name changes one.
    pub(crate) fn counter(&self) -> Option<&Arc<str>> {
        match &self.0 {
            Repr::Count(key) => Some(key),
            _ => None,
        }
    }

    /// Whether the name is no action but a cue a script leaves in the queue: a sound, a wardrobe or prop change, a
    /// speech balloon, a gift or a count. It takes effect when the queue reaches it and takes no part in a blend.
    pub(crate) fn is_cue(&self) -> bool {
        matches!(
            self.0,
            Repr::AudioEvent(_)
                | Repr::Wardrobe(..)
                | Repr::Prop(..)
                | Repr::PropPlay(_)
                | Repr::Speech(_)
                | Repr::Shot(_)
                | Repr::Gift(_)
                | Repr::Count(_)
                | Repr::RoomLight
                | Repr::Screen(_)
                | Repr::Clock
        )
    }

    /// Which kind of thing the text names; names of different kinds are never equal.
    fn kind(&self) -> u8 {
        match &self.0 {
            Repr::Fixed(_) | Repr::Shared(_) => 0,
            Repr::AudioEvent(_) => 1,
            Repr::Wardrobe(_, false) => 2,
            Repr::Wardrobe(_, true) => 3,
            Repr::Gift(_) => 4,
            Repr::Count(_) => 5,
            Repr::Prop(_, false) => 6,
            Repr::Prop(_, true) => 7,
            Repr::Speech(_) => 8,
            Repr::Shot(_) => 9,
            Repr::RoomLight => 10,
            Repr::Screen(_) => 11,
            Repr::PropPlay(_) => 12,
            Repr::Clock => 13,
        }
    }

    /// The text of the name.
    pub fn as_str(&self) -> &str {
        match &self.0 {
            Repr::Fixed(text) => text,
            Repr::Shared(text)
            | Repr::AudioEvent(text)
            | Repr::Wardrobe(text, _)
            | Repr::Prop(text, _)
            | Repr::PropPlay(text)
            | Repr::Speech(text)
            | Repr::Shot(text)
            | Repr::Gift(text)
            | Repr::Count(text)
            | Repr::Screen(text) => text,
            Repr::RoomLight => ROOM_LIGHT,
            Repr::Clock => CLOCK,
        }
    }
}

impl Deref for Name {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl AsRef<str> for Name {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Debug for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::hash::Hash for Name {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

impl PartialEq for Name {
    fn eq(&self, other: &Self) -> bool {
        self.kind() == other.kind() && self.as_str() == other.as_str()
    }
}

impl Eq for Name {}

impl PartialEq<str> for Name {
    fn eq(&self, other: &str) -> bool {
        !self.is_cue() && self.as_str() == other
    }
}

impl PartialEq<&str> for Name {
    fn eq(&self, other: &&str) -> bool {
        self == *other
    }
}

impl From<&'static str> for Name {
    fn from(text: &'static str) -> Self {
        Self::fixed(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_literal_and_an_owned_name_with_the_same_text_are_equal() {
        let owned = Name::shared("blend");
        assert_eq!(owned, Name::fixed("blend"));
        assert_eq!(owned, "blend");
        assert_eq!(owned.clone().as_str(), "blend");
        assert_eq!(format!("{owned} {owned:?}"), "blend \"blend\"");
    }
}
