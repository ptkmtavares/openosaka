//! Weighted choices: the stages a pick may go through, the records of a stage and the replacements of a key.

use super::{Cond, Gate, Layer, check_name};
use crate::{ContentError, Result};
use serde::Deserialize;
use std::collections::BTreeMap;

/// Most records one stage may hold. The simulation picks among them without allocating, in a fixed array this size.
pub const MAX_CHOICE_RECORDS: usize = 32;
/// Most stages one choice may hold.
pub const MAX_CHOICE_STAGES: usize = 8;
/// Largest total of the fixed weights of a stage. A weight is compared with a 15-bit draw scaled to the total
/// (`(draw * total) >> 15` for the integer tickets mods use), so a total past the draw's range has no meaning.
pub const MAX_CHOICE_WEIGHT: i32 = 32_767;

/// The weight of a record in the scan.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Weight {
    /// A whole number.
    Fixed(i32),
    /// `trunc(repetition * factor)`: the factor times how the key has been repeating in the actor's history (`004abc70`).
    /// It may come out as zero or less; the scan takes it as it is.
    Repeated {
        /// The factor, as binary32.
        repeated: f32,
    },
}

/// One candidate of a stage.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    /// The key the choice answers when this record is picked; empty for "no script".
    pub key: String,
    /// The weight in the scan.
    pub weight: Weight,
    /// The record is a candidate only while this holds.
    pub when: Option<Cond>,
    /// The layer the record belongs to; the original's when absent.
    #[serde(default = "original")]
    pub layer: Layer,
}

fn original() -> Layer {
    Layer::Original
}

fn draws() -> bool {
    true
}

/// One stage of a choice: when it holds, its records are the candidates.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stage {
    /// The stage is used when this holds; the first stage that holds wins, and the last one has no condition.
    pub when: Option<Cond>,
    /// Whether the pick draws. A stage that does not draw answers its first candidate.
    #[serde(default = "draws")]
    pub draw: bool,
    /// The records in order; the order is the order of the weighted scan.
    pub records: Vec<Record>,
}

/// A named weighted choice.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    /// The stages in order.
    #[serde(rename = "stage")]
    pub stages: Vec<Stage>,
    /// Where the choice comes from.
    pub source: String,
}

/// A key that another key replaces when a condition holds; the replacement costs one draw.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Replace {
    /// The key replaced.
    pub from: String,
    /// The replacement happens when this holds.
    pub when: Option<Cond>,
    /// The key that takes its place.
    pub to: String,
}

impl Choice {
    pub(super) fn validate(
        &self,
        name: &str,
        gates: &BTreeMap<String, Gate>,
        draws: &mut BTreeMap<String, String>,
    ) -> Result<()> {
        check_name("choice", name)?;
        let here = format!("ruleset: choice `{name}`");
        let refuse = |what: String| Err(ContentError::Contract(format!("{here}: {what}")));
        if self.stages.is_empty() || self.stages.len() > MAX_CHOICE_STAGES {
            return refuse(format!("{} stages, from 1 to {MAX_CHOICE_STAGES} are allowed", self.stages.len()));
        }
        if self.source.trim().is_empty() {
            return refuse("`source` says nothing".to_owned());
        }
        for (index, stage) in self.stages.iter().enumerate() {
            let here = format!("{here}, stage {}", index + 1);
            if let Some(when) = &stage.when {
                when.validate(&here, gates, draws, 1)?;
            } else if index + 1 != self.stages.len() {
                return Err(ContentError::Contract(format!("{here}: has no condition but is not the last stage")));
            }
            stage.validate(&here, gates, draws)?;
        }
        if self.stages.last().is_some_and(|stage| stage.when.is_some()) {
            return refuse("the last stage has a condition: some state would have no stage".to_owned());
        }
        Ok(())
    }
}

impl Stage {
    fn validate(&self, here: &str, gates: &BTreeMap<String, Gate>, draws: &mut BTreeMap<String, String>) -> Result<()> {
        let refuse = |what: String| Err(ContentError::Contract(format!("{here}: {what}")));
        if self.records.is_empty() || self.records.len() > MAX_CHOICE_RECORDS {
            return refuse(format!("{} records, from 1 to {MAX_CHOICE_RECORDS} are allowed", self.records.len()));
        }
        let mut total = 0_i32;
        for record in &self.records {
            if let Some(when) = &record.when {
                when.validate(&format!("{here}, record `{}`", record.key), gates, draws, 1)?;
            }
            match record.weight {
                Weight::Fixed(weight) if !(1..=MAX_CHOICE_WEIGHT).contains(&weight) => {
                    return refuse(format!(
                        "`{}` weighs {weight}, from 1 to {MAX_CHOICE_WEIGHT} is allowed",
                        record.key
                    ));
                }
                Weight::Fixed(weight) => total += weight,
                Weight::Repeated { repeated } if !repeated.is_finite() || repeated <= 0.0 => {
                    return refuse(format!("`{}` repeats with a factor that is not positive and finite", record.key));
                }
                Weight::Repeated { .. } => {}
            }
            if total > MAX_CHOICE_WEIGHT {
                return refuse(format!("the fixed weights add up past {MAX_CHOICE_WEIGHT}"));
            }
        }
        // A pick among no record has no answer: one record always holds, whatever the actor and the layers played.
        let always =
            |r: &Record| r.layer == Layer::Original && r.when.is_none() && matches!(r.weight, Weight::Fixed(_));
        if !self.records.iter().any(always) {
            return refuse("no record of the original layer always holds".to_owned());
        }
        Ok(())
    }
}

impl Replace {
    pub(super) fn validate(
        &self,
        name: &str,
        gates: &BTreeMap<String, Gate>,
        draws: &mut BTreeMap<String, String>,
    ) -> Result<()> {
        check_name("replacement list", name)?;
        let here = format!("ruleset: replacement list `{name}`, `{}`", self.from);
        if self.from.is_empty() || self.to.is_empty() {
            return Err(ContentError::Contract(format!("{here}: names an empty key")));
        }
        match &self.when {
            Some(when) => when.validate(&here, gates, draws, 1),
            None => Ok(()),
        }
    }
}
