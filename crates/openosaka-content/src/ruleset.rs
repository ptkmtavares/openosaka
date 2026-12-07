//! The rules of a world as data: named probabilities ([`Gate`]) and weighted choices ([`Choice`]), read from TOML.
//!
//! The engine defines the vocabulary (which conditions a record may carry); a ruleset only fills it in. Parsing is
//! strict: an unknown key or a value outside its bounds is an error that names it, never a silent default.
//! The simulation owns what the rules mean; this module owns what a file may say.

use crate::{ContentError, Result};
use serde::Deserialize;
use std::collections::{BTreeMap, HashSet};

/// Most records one choice may hold. The simulation picks among them without allocating, in a fixed array this size.
pub const MAX_CHOICE_RECORDS: usize = 32;
/// Largest total weight of a choice. A weight is compared with a 15-bit draw scaled to the total
/// (`(draw * total) >> 15` for the integer tickets mods use), so a total past the draw's range has no meaning.
pub const MAX_CHOICE_WEIGHT: i32 = 32_767;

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

/// A ruleset file: the gates and choices of one layer.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ruleset {
    /// Named probabilities: a draw below (or at least) the value picks a branch of a script.
    #[serde(default)]
    pub gate: BTreeMap<String, Gate>,
    /// Named weighted choices.
    #[serde(default)]
    pub choice: BTreeMap<String, Choice>,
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

/// A named weighted choice: the records that hold for the actor, in order, and one draw among them.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    /// The key answered, without a draw, while the actor sleeps.
    pub when_sleeping: Option<String>,
    /// The candidates in order; the order is the order of the weighted scan.
    pub records: Vec<Record>,
    /// Where the choice comes from.
    pub source: String,
}

/// One candidate of a [`Choice`].
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    /// The key the choice answers when this record is picked.
    pub key: String,
    /// The weight in the scan.
    pub weight: i32,
    /// The record is left out while the actor's latest history entry is this key.
    pub unless_history: Option<String>,
    /// The record is left out unless the actor's sleepiness is strictly above this.
    pub sleepiness_above: Option<f32>,
    /// The layer the record belongs to; the original's when absent.
    #[serde(default = "original")]
    pub layer: Layer,
}

fn original() -> Layer {
    Layer::Original
}

impl Ruleset {
    /// Parses and validates a ruleset file.
    pub fn parse(text: &str) -> Result<Self> {
        let ruleset: Self = toml::from_str(text).map_err(|e| ContentError::Format(format!("ruleset: {e}")))?;
        for (name, gate) in &ruleset.gate {
            gate.validate(name)?;
        }
        for (name, choice) in &ruleset.choice {
            choice.validate(name)?;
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

impl Choice {
    fn validate(&self, name: &str) -> Result<()> {
        check_name("choice", name)?;
        let here = format!("ruleset: choice `{name}`");
        if self.records.is_empty() || self.records.len() > MAX_CHOICE_RECORDS {
            return Err(ContentError::Contract(format!(
                "{here}: {} records, from 1 to {MAX_CHOICE_RECORDS} are allowed",
                self.records.len()
            )));
        }
        if self.source.trim().is_empty() {
            return Err(ContentError::Contract(format!("{here}: `source` says nothing")));
        }
        let mut keys = HashSet::new();
        let mut total = 0_i32;
        for record in &self.records {
            if record.key.is_empty() || !keys.insert(record.key.as_str()) {
                return Err(ContentError::Contract(format!("{here}: the key `{}` is empty or repeated", record.key)));
            }
            if !(1..=MAX_CHOICE_WEIGHT).contains(&record.weight) {
                return Err(ContentError::Contract(format!(
                    "{here}: `{}` weighs {}, from 1 to {MAX_CHOICE_WEIGHT} is allowed",
                    record.key, record.weight
                )));
            }
            if record.sleepiness_above.is_some_and(|bound| !bound.is_finite()) {
                return Err(ContentError::Contract(format!(
                    "{here}: `{}` has a sleepiness bound that is not finite",
                    record.key
                )));
            }
            total += record.weight;
            if total > MAX_CHOICE_WEIGHT {
                return Err(ContentError::Contract(format!("{here}: the weights add up past {MAX_CHOICE_WEIGHT}")));
            }
        }
        if self.when_sleeping.as_deref().is_some_and(str::is_empty) {
            return Err(ContentError::Contract(format!("{here}: `when_sleeping` is empty")));
        }
        // A pick among no record has no answer: one record always holds, whatever the actor and the layers played.
        let always =
            |r: &Record| r.layer == Layer::Original && r.unless_history.is_none() && r.sleepiness_above.is_none();
        if !self.records.iter().any(always) {
            return Err(ContentError::Contract(format!("{here}: no record of the original layer always holds")));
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
when_sleeping = "sleeping"
source = "0044b970"
records = [
  { key = "stand", weight = 10 },
  { key = "roll", weight = 20, unless_history = "roll", sleepiness_above = 10.0 },
  { key = "doorbell", weight = 3, layer = "openosaka" },
]
"#;

    fn refusal(text: &str) -> String {
        Ruleset::parse(text).expect_err("the file is refused").to_string()
    }

    #[test]
    fn a_decimal_bound_keeps_the_bits_of_the_binary32_literal() {
        let ruleset = Ruleset::parse(FILE).unwrap();
        assert_eq!(ruleset.gate["kotatsu_purr"].bound().to_bits(), f64::from(0.35_f32).to_bits());
        assert_eq!(ruleset.gate["conga_05"].bound().to_bits(), 0.6_f64.to_bits());
        let fallback = &ruleset.choice["fallback"];
        assert_eq!(fallback.records[2].layer, Layer::OpenOsaka);
        assert_eq!(fallback.records[0].layer, Layer::Original);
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
            ("a repeated key", "key = \"roll\"", "key = \"stand\"", "repeated"),
            ("a name with capitals", "gate.kotatsu_purr", "gate.Kotatsu", "Kotatsu"),
        ] {
            let message = refusal(&FILE.replacen(from, to, 1));
            assert!(message.contains(named), "{what}: {message}");
        }
    }

    #[test]
    fn a_choice_stays_inside_its_limits() {
        let many = (0..=MAX_CHOICE_RECORDS).map(|i| format!("{{ key = \"k{i}\", weight = 1 }}")).collect::<Vec<_>>();
        let text = format!("[choice.big]\nsource = \"x\"\nrecords = [{}]\n", many.join(", "));
        assert!(refusal(&text).contains("records"));
        let heavy = "[choice.heavy]\nsource = \"x\"\nrecords = [{ key = \"a\", weight = 32767 }, { key = \"b\", weight = 1 }]\n";
        assert!(refusal(heavy).contains("add up past"));
    }
}
