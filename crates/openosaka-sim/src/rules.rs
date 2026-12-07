//! The rules a world plays with: named probabilities and weighted choices read from a ruleset, not from constants.
//!
//! The built-in ruleset (`rules/base.toml`) holds the original's rules and OpenOsaka's; a rule says which layer it
//! belongs to, and [`crate::layer::Layers`] says which are played.
use openosaka_content::ruleset::{Choice, Gate, Replace, Ruleset};
use openosaka_content::{ContentError, Result};
use std::sync::LazyLock;

/// The name of the choice an actor with nothing queued picks its next script from.
pub const FALLBACK: &str = "fallback";
/// The name of the choice a sleeping actor's timed script comes from.
pub const SUPPLIER_ASLEEP: &str = "supplier_asleep";
/// The name of the choice an awake actor's timed script comes from.
pub const SUPPLIER_AWAKE: &str = "supplier_awake";
/// The name of the replacements applied to the timed script chosen.
pub const SECOND_SUPPLIER: &str = "second_supplier";
/// The name of the gate the first supplier compares its first draw with while a command is queued.
pub const SUPPLIER_GUARD: &str = "supplier_guard";
/// The choices the simulation always reads.
const REQUIRED_CHOICES: [&str; 3] = [FALLBACK, SUPPLIER_ASLEEP, SUPPLIER_AWAKE];

/// The rules of a world.
#[derive(Debug)]
pub struct Rules {
    base: Ruleset,
    supplier_guard: f64,
}

static BUILTIN: LazyLock<Rules> = LazyLock::new(builtin_rules);

#[expect(clippy::expect_used, reason = "the embedded file is checked by a test and by every run that reads it")]
fn builtin_rules() -> Rules {
    let ruleset = Ruleset::parse(include_str!("../rules/base.toml")).expect("the built-in ruleset parses");
    Rules::new(ruleset).expect("the built-in ruleset holds what the simulation needs")
}

impl Rules {
    /// The rules of `ruleset`, which must hold the choices and the gate the simulation always reads.
    pub fn new(ruleset: Ruleset) -> Result<Self> {
        for name in REQUIRED_CHOICES {
            if !ruleset.choice.contains_key(name) {
                return Err(ContentError::Contract(format!("ruleset: the choice `{name}` is missing")));
            }
        }
        let guard = ruleset.gate.get(SUPPLIER_GUARD).map(Gate::bound);
        let Some(supplier_guard) = guard else {
            return Err(ContentError::Contract(format!("ruleset: the gate `{SUPPLIER_GUARD}` is missing")));
        };
        Ok(Self { base: ruleset, supplier_guard })
    }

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

    #[expect(clippy::expect_used, reason = "`Rules::new` refuses a ruleset without the choices it reads")]
    fn required(&self, name: &str) -> &Choice {
        self.choice(name).expect("`Rules::new` checked the required choices")
    }

    /// The choice an actor with nothing queued picks its next script from.
    pub fn fallback(&self) -> &Choice {
        self.required(FALLBACK)
    }

    /// The choice of a sleeping actor's timed script.
    pub fn supplier_asleep(&self) -> &Choice {
        self.required(SUPPLIER_ASLEEP)
    }

    /// The choice of an awake actor's timed script.
    pub fn supplier_awake(&self) -> &Choice {
        self.required(SUPPLIER_AWAKE)
    }

    /// The replacements applied to the timed script chosen; none when the ruleset states none.
    pub fn second_supplier(&self) -> &[Replace] {
        self.base.replace.get(SECOND_SUPPLIER).map_or(&[], Vec::as_slice)
    }

    /// The bound the first supplier's first draw is compared with while a command is queued.
    pub fn supplier_guard(&self) -> f64 {
        self.supplier_guard
    }

    /// Every gate, by name.
    pub fn gates(&self) -> impl Iterator<Item = (&str, &Gate)> {
        self.base.gate.iter().map(|(name, gate)| (name.as_str(), gate))
    }
}
