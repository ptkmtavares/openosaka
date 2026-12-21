//! The run stage of choices: the original's weighted scan over the records a ruleset's functions let through.
//!
//! The choices and replacements are declared by `openosaka_rules::declared`; a pick calls the functions they carry in the
//! order of the ruleset (the stage's `when`, then each record's `when` and weight), so the draws they make
//! (`f.shop_offer()`, `f.draw(stream)`) happen where the original's code makes them, before the scan's own draw.

use crate::layer::Layers;
use crate::script::{PickCall, with_facts};
use crate::supplier::{ChiyoMimiPredicates, History, Needs, RegistryCandidate};
use crate::{Rng, original};
use mlua::{Function, Value};
use openosaka_rules::ScriptError;
use openosaka_rules::declared::{ChoiceDef, MAX_STAGE_RECORDS, RecordDef, ReplaceDef, Rules, WeightDef};

/// What a pick knows of the actor and the world: the facts a function of the rules reads.
pub struct Facts<'a> {
    /// The layers played; a record of another layer is no candidate.
    pub layers: Layers,
    /// Whether the pick is an offline one (the original makes some draws only for a live session).
    pub offline: bool,
    /// Actor byte `+5c`.
    pub sleeping: bool,
    /// Actor byte `+5d`.
    pub in_nightwear: bool,
    /// Current hour of day.
    pub hour: i32,
    /// Actor needs.
    pub needs: Needs,
    /// Provider context byte `+14` (virtual `+80`).
    pub context_flag: bool,
    /// Actor byte `+14c`.
    pub offers_suppressed: bool,
    /// Actor dword `+60`.
    pub balance: u32,
    /// Ordered actor `+9c` registry; duplicate entries remain significant.
    pub candidate_registry: &'a [RegistryCandidate<'a>],
    /// Supplier registry receiver `chiyoMimi`, if lookup succeeds.
    pub chiyo_mimi: Option<ChiyoMimiPredicates>,
    /// Supplier registry activation `P(k)` through `[supplier + 4]`.
    pub active: &'a dyn Fn(&str) -> bool,
    /// Supplier history of past keys.
    pub history: &'a History,
}

/// Calls a function of the rules that must answer a boolean.
fn holds(rules: &Rules, what: &str, function: &Function, call: &PickCall<'_, '_>) -> Result<bool, ScriptError> {
    match rules.vm().call::<Value>(what, function, call.table().clone()).map_err(|e| e.at(function))? {
        Value::Boolean(answer) => Ok(answer),
        other => {
            Err(ScriptError::invalid(format!("{what} returned a {}, not a boolean", other.type_name())).at(function))
        }
    }
}

fn weight_of(rules: &Rules, record: &RecordDef, call: &PickCall<'_, '_>) -> Result<i32, ScriptError> {
    match &record.weight {
        WeightDef::Fixed(weight) => Ok(*weight),
        // `as` truncates toward zero and takes NaN to 0, as the original's integer conversion of the product does.
        WeightDef::Computed(function) => {
            let weight = rules.vm().call::<f64>("a record's weight", function, call.table().clone());
            Ok(weight.map_err(|e| e.at(function))? as i32)
        }
    }
}

/// One pick of `choice`: the first stage that holds, the records of it that hold in order, and one draw among them
/// (none for a stage that does not draw). The data stage guarantees a stage that holds and a record that always holds.
///
/// # Errors
/// A function of the rules failed, spent its budget, or answered what it must not.
pub fn pick<'r>(
    rules: &Rules,
    choice: &'r ChoiceDef,
    facts: &Facts<'_>,
    rng: &mut Rng,
) -> Result<&'r str, ScriptError> {
    with_facts(rules.vm(), facts, rng, |call| {
        let mut chosen = None;
        for stage in &choice.stages {
            let holds = match &stage.when {
                Some(when) => holds(rules, "a stage's `when`", when, call)?,
                None => true,
            };
            if holds {
                chosen = Some(stage);
                break;
            }
        }
        let Some(stage) = chosen else { return Ok("") };
        let mut eligible = [0_usize; MAX_STAGE_RECORDS];
        let mut weights = [0_i32; MAX_STAGE_RECORDS];
        let mut len = 0;
        for (index, record) in stage.records.iter().enumerate() {
            let candidate = facts.layers.includes(record.layer)
                && match &record.when {
                    Some(when) => holds(rules, "a record's `when`", when, call)?,
                    None => true,
                };
            if candidate {
                eligible[len] = index;
                weights[len] = weight_of(rules, record, call)?;
                len += 1;
                if !stage.draw {
                    break;
                }
            }
        }
        if len == 0 {
            return Ok("");
        }
        let picked = if stage.draw { weighted_index(&weights[..len], call.next_u15()) } else { 0 };
        Ok(stage.records[eligible[picked]].key.as_str())
    })
}

/// The key that takes the place of `key`, or `key`: the first replacement of `key` whose condition holds costs one
/// draw, as a weighted pick among one record does.
///
/// # Errors
/// A function of the rules failed, spent its budget, or answered what it must not.
pub fn replace<'r>(
    rules: &Rules,
    list: &'r [ReplaceDef],
    key: &'r str,
    facts: &Facts<'_>,
    rng: &mut Rng,
) -> Result<&'r str, ScriptError> {
    with_facts(rules.vm(), facts, rng, |call| {
        for replacement in list.iter().filter(|replace| replace.from == key) {
            let holds = match &replacement.when {
                Some(when) => holds(rules, "a replacement's `when`", when, call)?,
                None => true,
            };
            if holds {
                call.next_u15();
                return Ok(replacement.to.as_str());
            }
        }
        Ok(key)
    })
}

/// Original weighted index for one RNG draw: `trunc(draw*total*scale)`, inclusive scan,
/// exhaustion clamps to the last record. `weights` must be nonempty.
pub fn weighted_index(weights: &[i32], draw: u16) -> usize {
    assert!(!weights.is_empty(), "original callers always supply at least one record");
    let total = weights.iter().fold(0i32, |sum, weight| sum.wrapping_add(*weight));
    // FILD/FIMUL rounds the exact product once to 24 bits; FMULS rounds again.
    let product = (f64::from(draw) * f64::from(total)) as f32;
    let mut residual = (product * original::RNG_SCALE).trunc() as i32;
    for (index, weight) in weights.iter().enumerate() {
        if residual <= *weight {
            return index;
        }
        residual -= weight;
    }
    weights.len() - 1
}
