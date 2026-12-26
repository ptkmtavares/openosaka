//! Choices: named weighted picks over records, in stages. The functions a stage, a record or a weight carries are called by
//! the run stage of the simulation, in the order declared.
//!
//! A choice is three kinds of prototype, so that a stage or a record can be changed, removed or placed like any other
//! prototype:
//!
//! - `choice`: the name and the source of the pick.
//! - `choice_stage`: a stage of a choice (`choice`), with the condition (`when`) under which it is used and whether it
//!   draws. The stages of a choice are used in the order they are declared.
//! - `choice_record`: a candidate of a stage (`stage`), with its `key` or the `choice` it picks from, `weight`, `when` and
//!   `layer`. The records of a stage are scanned in the order they are declared, which is the order of the draws.
//!
//! A record that names a `choice` makes the pick go on in that choice, with another draw, so the records of one choice
//! never form a loop.

use super::{Declaration, Declared, check_name, layer_of, require_source, rule_function};
use crate::layer::Layer;
use crate::read::{self, only_fields, required_text};
use crate::registry;
use crate::stage::Prototype;
use crate::vm::{RuleFunction, ScriptError};
use mlua::{Table, Value};
use std::collections::HashSet;

/// Most records one stage may hold. The engine picks among them without allocating, in a fixed array this size.
pub const MAX_STAGE_RECORDS: usize = 128;
/// Most stages one choice may hold.
const MAX_STAGES: usize = 8;
/// Largest total of the fixed weights of a stage. A weight is compared with a 15-bit draw scaled to the total, so a total
/// past the draw's range has no meaning.
const MAX_FIXED_WEIGHT: i32 = 32_767;

/// The weight of a record in the scan.
#[derive(Debug, Clone)]
pub enum WeightDef {
    /// A whole number.
    Fixed(i32),
    /// A function of the facts, truncated to a whole number.
    Computed(RuleFunction),
}

/// What picking a record gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The script of this key; empty for "no script".
    Script(String),
    /// Whatever the choice of this name picks.
    Choice(String),
}

/// One candidate of a stage.
#[derive(Debug, Clone)]
pub struct RecordDef {
    /// The `choice_record` prototype.
    pub declaration: Declaration,
    /// What the pick answers when this record is picked.
    pub outcome: Outcome,
    /// The weight of the record in the scan.
    pub weight: WeightDef,
    /// The record is a candidate only while this returns true.
    pub when: Option<RuleFunction>,
    /// The layer the record belongs to: it is a candidate only while the layer is played.
    pub layer: Layer,
}

/// One stage of a choice: the first whose `when` holds is the one used.
#[derive(Debug, Clone)]
pub struct StageDef {
    /// The `choice_stage` prototype.
    pub declaration: Declaration,
    /// The stage is used while this returns true; only the last stage has none.
    pub when: Option<RuleFunction>,
    /// Whether the pick draws; a stage that does not draw answers its first candidate.
    pub draw: bool,
    /// The candidates, from 1 to [`MAX_STAGE_RECORDS`], one of which always holds.
    pub records: Vec<RecordDef>,
}

/// A named weighted choice.
#[derive(Debug, Clone)]
pub struct ChoiceDef {
    /// The stages in order, from 1 to eight; the last has no condition.
    pub stages: Vec<StageDef>,
}

/// A stage as declared, before it is put with its choice.
#[derive(Debug)]
pub(super) struct PendingStage {
    declaration: Declaration,
    choice: String,
    when: Option<RuleFunction>,
    draw: Option<bool>,
}

/// A record as declared, before it is put with its stage.
#[derive(Debug)]
pub(super) struct PendingRecord {
    stage: String,
    record: RecordDef,
}

impl Declared {
    pub(super) fn declare_choice(&mut self, prototype: &Table, name: &str, what: &str) -> Result<(), ScriptError> {
        only_fields(prototype, &registry::accepted("choice"), what)?;
        check_name(what, name, false)?;
        require_source(prototype, what)?;
        self.choice_names.push(name.to_owned());
        Ok(())
    }

    pub(super) fn declare_choice_stage(
        &mut self,
        prototype: &Prototype,
        declaration: Declaration,
        what: &str,
    ) -> Result<(), ScriptError> {
        let table = &prototype.table;
        only_fields(table, &registry::accepted("choice_stage"), what)?;
        check_name(what, &prototype.name, true)?;
        self.stages.push(PendingStage {
            declaration,
            choice: required_text(table, "choice", what)?,
            when: rule_function(prototype, "when", what)?,
            draw: read::flag(table, "draw", what)?,
        });
        Ok(())
    }

    pub(super) fn declare_choice_record(
        &mut self,
        prototype: &Prototype,
        declaration: Declaration,
        what: &str,
    ) -> Result<(), ScriptError> {
        let table = &prototype.table;
        only_fields(table, &registry::accepted("choice_record"), what)?;
        check_name(what, &prototype.name, true)?;
        let weight = match table.get::<Value>("weight").map_err(|e| ScriptError::lua(what, e))? {
            Value::Function(function) => {
                WeightDef::Computed(RuleFunction { function, mod_file: prototype.mod_file_of("weight").cloned() })
            }
            Value::Integer(weight) => fixed_weight(weight, what)?,
            Value::Number(weight) if weight.fract() == 0.0 => fixed_weight(weight as i64, what)?,
            other => {
                return Err(ScriptError::invalid(format!(
                    "{what}: `weight` is a {}, not a whole number or a function",
                    other.type_name()
                )));
            }
        };
        let outcome = match (read::text(table, "key", what)?, read::text(table, "choice", what)?) {
            (Some(key), None) => Outcome::Script(key),
            (None, Some(choice)) => Outcome::Choice(choice),
            _ => return Err(ScriptError::invalid(format!("{what}: give `key` or `choice`, and not both"))),
        };
        self.records.push(PendingRecord {
            stage: required_text(table, "stage", what)?,
            record: RecordDef {
                declaration,
                outcome,
                weight,
                when: rule_function(prototype, "when", what)?,
                layer: layer_of(table, what)?,
            },
        });
        Ok(())
    }

    /// Puts the stages and the records declared with their choices and checks each choice as a whole: once every file has
    /// run, so that a stage or a record may belong to a choice another file declared.
    pub(super) fn assemble_choices(&mut self) -> Result<(), ScriptError> {
        let stages = std::mem::take(&mut self.stages);
        let mut records = std::mem::take(&mut self.records);
        for stage in &stages {
            if !self.choice_names.contains(&stage.choice) {
                return Err(ScriptError::invalid(format!(
                    "the stage `{}` belongs to the choice `{}`, which is not declared",
                    stage.declaration.name, stage.choice
                )));
            }
        }
        for record in &records {
            if !stages.iter().any(|stage| stage.declaration.name == record.stage) {
                return Err(ScriptError::invalid(format!(
                    "the record `{}` belongs to the stage `{}`, which is not declared",
                    record.record.declaration.name, record.stage
                )));
            }
        }
        for choice in std::mem::take(&mut self.choice_names) {
            let what = format!("choice `{choice}`");
            let mut defs = Vec::new();
            for stage in stages.iter().filter(|stage| stage.choice == choice) {
                let here = format!("{what}, stage `{}`", stage.declaration.name);
                let list: Vec<RecordDef> = extract(&mut records, &stage.declaration.name);
                defs.push(read_stage(stage, list, &here)?);
            }
            if defs.is_empty() || defs.len() > MAX_STAGES {
                return Err(ScriptError::invalid(format!(
                    "{what}: {} stages, from 1 to {MAX_STAGES} are allowed",
                    defs.len()
                )));
            }
            let last = defs.len() - 1;
            for (index, stage) in defs.iter().enumerate() {
                if index != last && stage.when.is_none() {
                    return Err(ScriptError::invalid(format!(
                        "{what}, stage {}: has no condition but is not the last stage",
                        index + 1
                    )));
                }
            }
            if defs[last].when.is_some() {
                return Err(ScriptError::invalid(format!(
                    "{what}: the last stage has a condition: some state would have no stage"
                )));
            }
            self.choices.insert(choice, ChoiceDef { stages: defs });
        }
        self.check_nesting()
    }

    /// Fails on a record that names a choice no file declared, or one that leads back to itself.
    fn check_nesting(&self) -> Result<(), ScriptError> {
        let mut checked = HashSet::new();
        self.choices.keys().try_for_each(|name| self.descend(name, &mut Vec::new(), &mut checked))
    }

    /// Follows the choices that `name` picks from; `path` holds the ones that led to it.
    fn descend<'a>(
        &'a self,
        name: &'a str,
        path: &mut Vec<&'a str>,
        checked: &mut HashSet<&'a str>,
    ) -> Result<(), ScriptError> {
        if checked.contains(name) {
            return Ok(());
        }
        if let Some(at) = path.iter().position(|&earlier| earlier == name) {
            let lap: Vec<String> = path[at..].iter().chain([&name]).map(|choice| format!("`{choice}`")).collect();
            return Err(ScriptError::invalid(format!(
                "the choices pick from each other: {}",
                lap.join(" picks from ")
            )));
        }
        path.push(name);
        for next in self.picks_from(name) {
            if !self.choices.contains_key(next) {
                return Err(ScriptError::invalid(format!(
                    "a record of the choice `{name}` picks from the choice `{next}`, which is not declared"
                )));
            }
            self.descend(next, path, checked)?;
        }
        path.pop();
        checked.insert(name);
        Ok(())
    }

    /// The choices that a record of `choice` picks from.
    pub(super) fn picks_from(&self, choice: &str) -> impl Iterator<Item = &str> {
        let stages = self.choices.get(choice).map_or(&[][..], |choice| &choice.stages);
        stages.iter().flat_map(|stage| &stage.records).filter_map(|record| match &record.outcome {
            Outcome::Choice(next) => Some(next.as_str()),
            Outcome::Script(_) => None,
        })
    }

    /// Every choice by name, in name order.
    pub(super) fn choices(&self) -> impl Iterator<Item = (&str, &ChoiceDef)> {
        self.choices.iter().map(|(name, choice)| (name.as_str(), choice))
    }

    /// The choice `name`.
    pub(super) fn choice(&self, name: &str) -> Option<&ChoiceDef> {
        self.choices.get(name)
    }
}

/// The records of the stage `stage`, in order, taken out of `records`.
fn extract(records: &mut Vec<PendingRecord>, stage: &str) -> Vec<RecordDef> {
    let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(records).into_iter().partition(|record| record.stage == stage);
    *records = rest;
    mine.into_iter().map(|record| record.record).collect()
}

fn read_stage(stage: &PendingStage, records: Vec<RecordDef>, what: &str) -> Result<StageDef, ScriptError> {
    if records.is_empty() || records.len() > MAX_STAGE_RECORDS {
        return Err(ScriptError::invalid(format!(
            "{what}: {} records, from 1 to {MAX_STAGE_RECORDS} are allowed",
            records.len()
        )));
    }
    let total: i64 = records
        .iter()
        .map(|record| match record.weight {
            WeightDef::Fixed(weight) => i64::from(weight),
            WeightDef::Computed(_) => 0,
        })
        .sum();
    if total > i64::from(MAX_FIXED_WEIGHT) {
        return Err(ScriptError::invalid(format!("{what}: the fixed weights add up past {MAX_FIXED_WEIGHT}")));
    }
    // A pick among no record has no answer: one record always holds, whatever the actor and the layers played.
    let always =
        |r: &RecordDef| r.layer == Layer::Original && r.when.is_none() && matches!(r.weight, WeightDef::Fixed(_));
    if !records.iter().any(always) {
        return Err(ScriptError::invalid(format!("{what}: no record of the original layer always holds")));
    }
    Ok(StageDef {
        declaration: stage.declaration.clone(),
        when: stage.when.clone(),
        draw: stage.draw.unwrap_or(true),
        records,
    })
}

fn fixed_weight(weight: i64, what: &str) -> Result<WeightDef, ScriptError> {
    let weight = i32::try_from(weight).ok().filter(|w| (1..=MAX_FIXED_WEIGHT).contains(w)).ok_or_else(|| {
        ScriptError::invalid(format!("{what}: weighs {weight}, from 1 to {MAX_FIXED_WEIGHT} is allowed"))
    })?;
    Ok(WeightDef::Fixed(weight))
}
