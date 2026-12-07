//! The rules a world plays with: named probabilities and weighted choices read from a ruleset, not from constants.
//!
//! The built-in ruleset (`rules/base.toml`) holds the original's rules and OpenOsaka's; a rule says which layer it
//! belongs to, and [`crate::layer::Layers`] says which are played.
use openosaka_content::ruleset::{Choice, Gate, Ruleset};
use std::sync::LazyLock;

/// The name of the choice an actor with nothing queued picks its next script from.
pub const FALLBACK: &str = "fallback";

/// The rules of a world.
#[derive(Debug)]
pub struct Rules {
    base: Ruleset,
}

static BUILTIN: LazyLock<Rules> = LazyLock::new(|| Rules { base: builtin_ruleset() });

#[expect(clippy::expect_used, reason = "the embedded file is checked by a test and by every run that reads it")]
fn builtin_ruleset() -> Ruleset {
    Ruleset::parse(include_str!("../rules/base.toml")).expect("the built-in ruleset parses")
}

impl Rules {
    /// The built-in rules.
    pub fn builtin() -> &'static Self {
        &BUILTIN
    }

    /// The bound of the gate `name`, as a draw is compared with it.
    pub fn gate(&self, name: &str) -> Option<f64> {
        self.base.gate.get(name).map(Gate::bound)
    }

    /// The choice `name`.
    pub fn choice(&self, name: &str) -> Option<&Choice> {
        self.base.choice.get(name)
    }

    /// Every gate, by name.
    pub fn gates(&self) -> impl Iterator<Item = (&str, &Gate)> {
        self.base.gate.iter().map(|(name, gate)| (name.as_str(), gate))
    }
}
