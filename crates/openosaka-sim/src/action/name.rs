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
}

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

    /// The text of the name.
    pub fn as_str(&self) -> &str {
        match &self.0 {
            Repr::Fixed(text) => text,
            Repr::Shared(text) | Repr::AudioEvent(text) => text,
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
        self.is_audio_event() == other.is_audio_event() && self.as_str() == other.as_str()
    }
}

impl Eq for Name {}

impl PartialEq<str> for Name {
    fn eq(&self, other: &str) -> bool {
        !self.is_audio_event() && self.as_str() == other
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
