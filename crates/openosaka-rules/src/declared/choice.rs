//! Choices: named weighted picks over records, in stages. The functions a stage, a record or a weight carries are called by
//! the run stage of the simulation, in the order declared.

use super::{Declared, check_name, layer_of, require_source};
use crate::layer::Layer;
use crate::read::{self, only_fields, required_text};
use crate::vm::ScriptError;
use mlua::{Function, Table, Value};

/// Most records one stage may hold. The engine picks among them without allocating, in a fixed array this size.
pub const MAX_STAGE_RECORDS: usize = 32;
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
    Computed(Function),
}

/// One candidate of a stage.
#[derive(Debug, Clone)]
pub struct RecordDef {
    /// The key answered when this record is picked; empty for "no script".
    pub key: String,
    /// The weight of the record in the scan.
    pub weight: WeightDef,
    /// The record is a candidate only while this returns true.
    pub when: Option<Function>,
    /// The layer the record belongs to: it is a candidate only while the layer is played.
    pub layer: Layer,
}

/// One stage of a choice: the first whose `when` holds is the one used.
#[derive(Debug, Clone)]
pub struct StageDef {
    /// The stage is used while this returns true; only the last stage has none.
    pub when: Option<Function>,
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

impl Declared {
    pub(super) fn declare_choice(&mut self, prototype: &Table, name: &str, what: &str) -> Result<(), ScriptError> {
        only_fields(prototype, &["type", "name", "source", "stages"], what)?;
        check_name(what, name, false)?;
        require_source(prototype, what)?;
        let stage_tables = read::required_table(prototype, "stages", what)?;
        let mut stages = Vec::new();
        for stage in read::tables(&stage_tables, what)? {
            stages.push(read_stage(&stage, &format!("{what}, stage {}", stages.len() + 1))?);
        }
        if stages.is_empty() || stages.len() > MAX_STAGES {
            return Err(ScriptError::invalid(format!(
                "{what}: {} stages, from 1 to {MAX_STAGES} are allowed",
                stages.len()
            )));
        }
        let last = stages.len() - 1;
        for (index, stage) in stages.iter().enumerate() {
            if index != last && stage.when.is_none() {
                return Err(ScriptError::invalid(format!(
                    "{what}, stage {}: has no condition but is not the last stage",
                    index + 1
                )));
            }
        }
        if stages[last].when.is_some() {
            return Err(ScriptError::invalid(format!(
                "{what}: the last stage has a condition: some state would have no stage"
            )));
        }
        if self.choices.insert(name.to_owned(), ChoiceDef { stages }).is_some() {
            return Err(ScriptError::invalid(format!("{what} is declared twice")));
        }
        Ok(())
    }

    /// The choice `name`.
    pub(super) fn choice(&self, name: &str) -> Option<&ChoiceDef> {
        self.choices.get(name)
    }
}

fn read_stage(stage: &Table, what: &str) -> Result<StageDef, ScriptError> {
    only_fields(stage, &["when", "draw", "records"], what)?;
    let when = read::function(stage, "when", what)?;
    let draw = read::flag(stage, "draw", what)?;
    let record_tables = read::required_table(stage, "records", what)?;
    let mut records = Vec::new();
    let mut total = 0_i32;
    for record in read::tables(&record_tables, what)? {
        only_fields(&record, &["key", "weight", "when", "layer"], what)?;
        let key = required_text(&record, "key", what)?;
        let here = format!("{what}, record `{key}`");
        let weight = match record.get::<Value>("weight").map_err(|e| ScriptError::lua(&here, e))? {
            Value::Function(function) => WeightDef::Computed(function),
            Value::Integer(weight) => fixed_weight(weight, &here, &mut total)?,
            Value::Number(weight) if weight.fract() == 0.0 => fixed_weight(weight as i64, &here, &mut total)?,
            other => {
                return Err(ScriptError::invalid(format!(
                    "{here}: `weight` is a {}, not a whole number or a function",
                    other.type_name()
                )));
            }
        };
        records.push(RecordDef {
            key,
            weight,
            when: read::function(&record, "when", &here)?,
            layer: layer_of(&record, &here)?,
        });
    }
    if records.is_empty() || records.len() > MAX_STAGE_RECORDS {
        return Err(ScriptError::invalid(format!(
            "{what}: {} records, from 1 to {MAX_STAGE_RECORDS} are allowed",
            records.len()
        )));
    }
    // A pick among no record has no answer: one record always holds, whatever the actor and the layers played.
    let always =
        |r: &RecordDef| r.layer == Layer::Original && r.when.is_none() && matches!(r.weight, WeightDef::Fixed(_));
    if !records.iter().any(always) {
        return Err(ScriptError::invalid(format!("{what}: no record of the original layer always holds")));
    }
    Ok(StageDef { when, draw: draw.unwrap_or(true), records })
}

fn fixed_weight(weight: i64, what: &str, total: &mut i32) -> Result<WeightDef, ScriptError> {
    let weight = i32::try_from(weight).ok().filter(|w| (1..=MAX_FIXED_WEIGHT).contains(w)).ok_or_else(|| {
        ScriptError::invalid(format!("{what}: weighs {weight}, from 1 to {MAX_FIXED_WEIGHT} is allowed"))
    })?;
    *total += weight;
    if *total > MAX_FIXED_WEIGHT {
        return Err(ScriptError::invalid(format!("{what}: the fixed weights add up past {MAX_FIXED_WEIGHT}")));
    }
    Ok(WeightDef::Fixed(weight))
}
