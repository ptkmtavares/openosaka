//! The rules of a world as data: named probabilities ([`Gate`]), weighted choices ([`Choice`]) and replacements
//! ([`Replace`]), read from TOML.
//!
//! The engine defines the vocabulary (which conditions a record may carry, [`Cond`]); a ruleset only fills it in.
//! Parsing is strict: an unknown key or a value outside its bounds is an error that names it, never a silent default.
//! The simulation owns what the rules mean; this module owns what a file may say.

mod choice;
mod cond;

pub use choice::{Choice, MAX_CHOICE_RECORDS, MAX_CHOICE_STAGES, MAX_CHOICE_WEIGHT, Record, Replace, Stage, Weight};
pub use cond::{Cond, Draw, MAX_COND_DEPTH, MAX_COND_WIDTH, MAX_DRAWS, ShopOffer};

use crate::{ContentError, Result};
use serde::Deserialize;
use std::collections::BTreeMap;

/// A layer of rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum Layer {
    /// What the original game does. Always played.
    #[serde(rename = "original")]
    Original,
    /// What OpenOsaka adds on top of the original; `game.hidden_content` plays it.
    #[serde(rename = "openosaka")]
    OpenOsaka,
}

/// A ruleset file: the gates, choices and replacements of one layer.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ruleset {
    /// Named probabilities: a draw below (or at least) the value picks a branch of a script.
    #[serde(default)]
    pub gate: BTreeMap<String, Gate>,
    /// Named weighted choices.
    #[serde(default)]
    pub choice: BTreeMap<String, Choice>,
    /// Named lists of replacements: the first whose `from` is the key and whose condition holds takes its place.
    #[serde(default)]
    pub replace: BTreeMap<String, Vec<Replace>>,
}

/// A named probability.
///
/// The value is read as binary32 and widened, as the original's `FCOMPS` tests compare; `chance_f64` is the one spelling
/// for the bound the original compares in double precision.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gate {
    /// The bound, compared as binary32.
    pub chance: Option<f32>,
    /// The bound, compared as binary64.
    pub chance_f64: Option<f64>,
    /// The layer the draw belongs to.
    pub layer: Layer,
    /// Where the value comes from: the original's branch, or that it was chosen.
    pub source: String,
}

impl Gate {
    /// The bound a normalized draw is compared with.
    pub fn bound(&self) -> f64 {
        match (self.chance, self.chance_f64) {
            (Some(single), _) => f64::from(single),
            (None, Some(double)) => double,
            (None, None) => 0.0,
        }
    }
}

impl Ruleset {
    /// Parses and validates a ruleset file.
    pub fn parse(text: &str) -> Result<Self> {
        let ruleset: Self = toml::from_str(text).map_err(|e| ContentError::Format(format!("ruleset: {e}")))?;
        for (name, gate) in &ruleset.gate {
            gate.validate(name)?;
        }
        // Which gate each named draw is compared with: one name, one gate, across the whole file.
        let mut draws = BTreeMap::new();
        for (name, choice) in &ruleset.choice {
            choice.validate(name, &ruleset.gate, &mut draws)?;
        }
        for (name, list) in &ruleset.replace {
            for replace in list {
                replace.validate(name, &ruleset.gate, &mut draws)?;
            }
        }
        Ok(ruleset)
    }
}

fn check_name(what: &str, name: &str) -> Result<()> {
    let valid = !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if valid {
        Ok(())
    } else {
        Err(ContentError::Contract(format!(
            "ruleset: {what} `{name}` is not a name of lowercase letters, digits and `_`"
        )))
    }
}

impl Gate {
    fn validate(&self, name: &str) -> Result<()> {
        check_name("gate", name)?;
        let here = format!("ruleset: gate `{name}`");
        let chance = match (self.chance, self.chance_f64) {
            (Some(single), None) => f64::from(single),
            (None, Some(double)) => double,
            _ => return Err(ContentError::Contract(format!("{here}: give exactly one of `chance` and `chance_f64`"))),
        };
        if !(0.0..=1.0).contains(&chance) {
            return Err(ContentError::Contract(format!("{here}: the chance {chance} is not in 0..=1")));
        }
        if self.source.trim().is_empty() {
            return Err(ContentError::Contract(format!("{here}: `source` says nothing")));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"
[gate.kotatsu_purr]
chance = 0.35
layer = "openosaka"
source = "Chosen."

[gate.conga_05]
chance_f64 = 0.6
layer = "original"
source = "The conga branch."

[choice.fallback]
source = "0044b970"

[[choice.fallback.stage]]
when = "sleeping"
draw = false
records = [{ key = "sleeping", weight = 1 }]

[[choice.fallback.stage]]
records = [
  { key = "stand", weight = 10 },
  { key = "roll", weight = 20, when = { all = [{ not = { latest = "roll" } }, { sleepiness_above = 10.0 }] } },
  { key = "milk", weight = { repeated = 20.0 }, when = { draw_below = { stream = "split", gate = "conga_05" } } },
  { key = "doorbell", weight = 3, layer = "openosaka" },
]

[[replace.second]]
from = "eat"
when = { all = ["in_nightwear", { hour = [9, 15] }] }
to = "change"
"#;

    fn refusal(text: &str) -> String {
        Ruleset::parse(text).expect_err("the file is refused").to_string()
    }

    #[test]
    fn a_decimal_bound_keeps_the_bits_of_the_binary32_literal() {
        let ruleset = Ruleset::parse(FILE).unwrap();
        assert_eq!(ruleset.gate["kotatsu_purr"].bound().to_bits(), f64::from(0.35_f32).to_bits());
        assert_eq!(ruleset.gate["conga_05"].bound().to_bits(), 0.6_f64.to_bits());
        let records = &ruleset.choice["fallback"].stages[1].records;
        assert_eq!(records[3].layer, Layer::OpenOsaka);
        assert_eq!(records[0].layer, Layer::Original);
        assert_eq!(records[2].weight, Weight::Repeated { repeated: 20.0 });
    }

    #[test]
    fn a_file_says_exactly_what_the_vocabulary_allows() {
        for (what, from, to, named) in [
            ("an unknown key", "chance = 0.35", "chance = 0.35\nchanse = 1", "chanse"),
            ("two bounds", "chance = 0.35", "chance = 0.35\nchance_f64 = 0.35", "exactly one"),
            ("a chance past one", "chance = 0.35", "chance = 1.5", "not in 0..=1"),
            ("an unknown layer", "layer = \"openosaka\"", "layer = \"modern\"", "modern"),
            ("an empty source", "source = \"Chosen.\"", "source = \" \"", "`source`"),
            ("a weight of zero", "weight = 10", "weight = 0", "weighs 0"),
            ("a name with capitals", "gate.kotatsu_purr", "gate.Kotatsu", "Kotatsu"),
            ("an unknown condition", "{ sleepiness_above = 10.0 }", "{ sleepy = 10.0 }", "sleepy"),
            ("an unknown gate", "gate = \"conga_05\"", "gate = \"conga_9\"", "conga_9"),
            ("an empty range of hours", "hour = [9, 15]", "hour = [15, 9]", "empty range"),
            ("a repeated factor of zero", "repeated = 20.0", "repeated = 0.0", "not positive"),
            (
                "an empty all",
                "all = [{ not = { latest = \"roll\" } }, { sleepiness_above = 10.0 }]",
                "all = []",
                "from 1 to",
            ),
        ] {
            let message = refusal(&FILE.replacen(from, to, 1));
            assert!(message.contains(named), "{what}: {message}");
        }
    }

    #[test]
    fn a_stage_that_has_no_always_candidate_is_refused() {
        let message = refusal(&FILE.replacen("{ key = \"stand\", weight = 10 },", "", 1));
        assert!(message.contains("always holds"), "{message}");
    }

    #[test]
    fn the_last_stage_has_no_condition_and_the_others_have_one() {
        let message = refusal(&FILE.replacen("when = \"sleeping\"\n", "", 1));
        assert!(message.contains("not the last stage"), "{message}");
        let message = refusal(&FILE.replacen(
            "[[choice.fallback.stage]]\nrecords",
            "[[choice.fallback.stage]]\nwhen = \"offline\"\nrecords",
            1,
        ));
        assert!(message.contains("last stage has a condition"), "{message}");
    }

    #[test]
    fn a_stage_stays_inside_its_limits() {
        let many = (0..=MAX_CHOICE_RECORDS).map(|i| format!("{{ key = \"k{i}\", weight = 1 }}")).collect::<Vec<_>>();
        let text = format!("[choice.big]\nsource = \"x\"\n[[choice.big.stage]]\nrecords = [{}]\n", many.join(", "));
        assert!(refusal(&text).contains("records"));
        let heavy = "[choice.heavy]\nsource = \"x\"\n[[choice.heavy.stage]]\nrecords = [{ key = \"a\", weight = 32767 }, { key = \"b\", weight = 1 }]\n";
        assert!(refusal(heavy).contains("add up past"));
    }

    #[test]
    fn a_draw_name_keeps_one_gate_and_conditions_do_not_nest_without_end() {
        let other = FILE.replacen(
            "[[replace.second]]",
            "[gate.other]\nchance = 0.1\nlayer = \"original\"\nsource = \"x\"\n\n[[replace.second]]\nfrom = \"a\"\nto = \"b\"\nwhen = { draw_below = { stream = \"split\", gate = \"other\" } }\n\n[[replace.second]]",
            1,
        );
        assert!(refusal(&other).contains("is compared with"));
        let deep = FILE.replacen(
            "{ sleepiness_above = 10.0 }",
            "{ not = { not = { not = { not = { not = \"offline\" } } } } }",
            1,
        );
        assert!(refusal(&deep).contains("nest past"));
    }
}
