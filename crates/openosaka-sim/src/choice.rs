//! The run stage of choices: the original's weighted scan over the records a ruleset's functions let through.
//!
//! The choices and replacements are declared by `openosaka_rules::declared`; a pick calls the functions they carry in the
//! order of the ruleset (the stage's `when`, then each record's `when` and weight), so the draws they make
//! (`f.shop_offer()`, `f.draw(stream)`) happen where the original's code makes them, before the scan's own draw.
//!
//! A pick can fill a [`PickReport`] as it goes, which is how the debug tools answer why a record was or was not picked.
//! The report only writes down what the pick computed: it calls no function and takes no draw of its own.

use crate::layer::Layers;
use crate::script::{PickCall, with_facts};
use crate::supplier::{ChiyoMimiPredicates, History, Needs, RegistryCandidate};
use crate::{Rng, original};
use mlua::Value;
use openosaka_rules::declared::{
    ChoiceDef, Declaration, FALLBACK, MAX_STAGE_RECORDS, RecordDef, ReplaceDef, Rules, SECOND_SUPPLIER,
    SUPPLIER_ASLEEP, SUPPLIER_AWAKE, WeightDef,
};
use openosaka_rules::{RuleFunction, ScriptError};

/// What a pick knows of the actor and the world: the facts a function of the rules reads.
#[derive(Clone, Copy)]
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
    /// Minute of the current hour.
    pub minute: i32,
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
    /// The garment she wears, by its item key.
    pub clothing: &'a str,
    /// Whether the accessory of this item key is worn.
    pub worn: &'a dyn Fn(&str) -> bool,
}

impl<'a> Facts<'a> {
    /// The facts of an actor at rest in the original layer, for tools and tests that run a rule outside a world: awake at
    /// midnight in her default clothes, with no need, no money and no item.
    pub fn at_rest(history: &'a History) -> Self {
        Self {
            layers: Layers::ORIGINAL,
            offline: false,
            sleeping: false,
            in_nightwear: false,
            hour: 0,
            minute: 0,
            needs: Needs::default(),
            context_flag: false,
            offers_suppressed: false,
            balance: 0,
            candidate_registry: &[],
            chiyo_mimi: None,
            active: &|_| false,
            history,
            clothing: "clothDefault",
            worn: &|_| false,
        }
    }
}

/// Whether a stage of a choice was the one picked from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageState {
    /// The first stage whose condition held.
    Used,
    /// Its condition returned false.
    WhenFalse,
    /// An earlier stage was used.
    NotReached,
}

/// What a pick made of one record or replacement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// It took part, with this weight.
    Candidate {
        /// The weight compared with the draw.
        weight: i32,
    },
    /// Its condition returned false.
    WhenFalse,
    /// Its layer is not played.
    OtherLayer,
    /// A replacement of another key than the one drawn.
    OtherKey,
    /// The pick did not get to it: its stage was not used, or a record before it was already the answer.
    NotReached,
}

/// One record of a [`StageReport`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordReport {
    /// The record or replacement and the mods that declared or changed it.
    pub declaration: Declaration,
    /// The script key it answers with; empty for "no script".
    pub key: String,
    /// The key a replacement takes the place of; `None` for a record.
    pub from: Option<String>,
    /// What the pick made of it.
    pub verdict: Verdict,
}

/// One stage of a [`PickReport`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageReport {
    /// The stage and the mods that declared or changed it.
    pub declaration: Declaration,
    /// Whether it was the stage picked from.
    pub state: StageState,
    /// Whether the pick draws among the candidates; a stage that does not answers its first candidate.
    pub draws: bool,
    /// Every record of the stage, in the order it is scanned.
    pub records: Vec<RecordReport>,
}

/// Everything one pick looked at and what it answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickReport {
    /// The engine update the pick was made in.
    pub update: u64,
    /// The choice, or `second_supplier` for the replacements of the timed script.
    pub choice: &'static str,
    /// The stages in order; the replacements are one stage.
    pub stages: Vec<StageReport>,
    /// The key answered; empty for no script.
    pub picked: String,
}

impl PickReport {
    /// The report of `choice` before anything was evaluated.
    fn of(name: &'static str, choice: &ChoiceDef) -> Self {
        let stages = choice
            .stages
            .iter()
            .map(|stage| StageReport {
                declaration: stage.declaration.clone(),
                state: StageState::NotReached,
                draws: stage.draw,
                records: stage
                    .records
                    .iter()
                    .map(|record| RecordReport {
                        declaration: record.declaration.clone(),
                        key: record.key.clone(),
                        from: None,
                        verdict: Verdict::NotReached,
                    })
                    .collect(),
            })
            .collect();
        Self { update: 0, choice: name, stages, picked: String::new() }
    }

    /// The report of the replacements in `list`, those of another key than `key` marked so; `None` names no key.
    fn of_replacements(list: &[ReplaceDef], key: Option<&str>) -> Self {
        let records = list
            .iter()
            .map(|replace| RecordReport {
                declaration: replace.declaration.clone(),
                key: replace.to.clone(),
                from: Some(replace.from.clone()),
                verdict: if key.is_some_and(|key| replace.from != key) {
                    Verdict::OtherKey
                } else {
                    Verdict::NotReached
                },
            })
            .collect();
        let stage = StageReport {
            declaration: Declaration { name: SECOND_SUPPLIER.to_owned(), mods: Vec::new() },
            state: StageState::Used,
            draws: false,
            records,
        };
        Self { update: 0, choice: SECOND_SUPPLIER, stages: vec![stage], picked: key.unwrap_or_default().to_owned() }
    }
}

/// Calls a function of the rules that must answer a boolean.
fn holds(rules: &Rules, what: &str, rule: &RuleFunction, call: &PickCall<'_, '_>) -> Result<bool, ScriptError> {
    match rules.vm().call::<Value>(what, &rule.function, call.table().clone()).map_err(|e| e.at(rule))? {
        Value::Boolean(answer) => Ok(answer),
        other => Err(ScriptError::invalid(format!("{what} returned a {}, not a boolean", other.type_name())).at(rule)),
    }
}

fn weight_of(rules: &Rules, record: &RecordDef, call: &PickCall<'_, '_>) -> Result<i32, ScriptError> {
    match &record.weight {
        WeightDef::Fixed(weight) => Ok(*weight),
        // `as` truncates toward zero and takes NaN to 0, as the original's integer conversion of the product does.
        WeightDef::Computed(rule) => {
            let weight = rules.vm().call::<f64>("a record's weight", &rule.function, call.table().clone());
            Ok(weight.map_err(|e| e.at(rule))? as i32)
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
    scan(rules, choice, facts, rng, None)
}

/// [`pick`] of the choice `name`, appending its report to `log` when there is one.
pub(crate) fn pick_logged<'r>(
    rules: &Rules,
    name: &'static str,
    choice: &'r ChoiceDef,
    facts: &Facts<'_>,
    rng: &mut Rng,
    log: Option<&mut Vec<PickReport>>,
) -> Result<&'r str, ScriptError> {
    let Some(log) = log else { return scan(rules, choice, facts, rng, None) };
    let mut report = PickReport::of(name, choice);
    let key = scan(rules, choice, facts, rng, Some(&mut report))?;
    log.push(report);
    Ok(key)
}

/// The scan of [`pick`], writing what it computes into `report`.
fn scan<'r>(
    rules: &Rules,
    choice: &'r ChoiceDef,
    facts: &Facts<'_>,
    rng: &mut Rng,
    mut report: Option<&mut PickReport>,
) -> Result<&'r str, ScriptError> {
    with_facts(rules, facts, rng, |call| {
        let mut chosen = None;
        for (at, stage) in choice.stages.iter().enumerate() {
            let holds = match &stage.when {
                Some(when) => holds(rules, "a stage's `when`", when, call)?,
                None => true,
            };
            if let Some(report) = report.as_deref_mut() {
                report.stages[at].state = if holds { StageState::Used } else { StageState::WhenFalse };
            }
            if holds {
                chosen = Some((at, stage));
                break;
            }
        }
        let Some((at, stage)) = chosen else { return Ok("") };
        let mut eligible = [0_usize; MAX_STAGE_RECORDS];
        let mut weights = [0_i32; MAX_STAGE_RECORDS];
        let mut len = 0;
        for (index, record) in stage.records.iter().enumerate() {
            let played = facts.layers.includes(record.layer);
            let candidate = played
                && match &record.when {
                    Some(when) => holds(rules, "a record's `when`", when, call)?,
                    None => true,
                };
            let weight = if candidate { Some(weight_of(rules, record, call)?) } else { None };
            if let Some(report) = report.as_deref_mut() {
                report.stages[at].records[index].verdict = match weight {
                    Some(weight) => Verdict::Candidate { weight },
                    None if played => Verdict::WhenFalse,
                    None => Verdict::OtherLayer,
                };
            }
            if let Some(weight) = weight {
                eligible[len] = index;
                weights[len] = weight;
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
        let key = stage.records[eligible[picked]].key.as_str();
        if let Some(report) = report {
            key.clone_into(&mut report.picked);
        }
        Ok(key)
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
    swap(rules, list, key, facts, rng, None)
}

/// [`replace`], appending its report to `log` when there is one and a key was drawn.
pub(crate) fn replace_logged<'r>(
    rules: &Rules,
    list: &'r [ReplaceDef],
    key: &'r str,
    facts: &Facts<'_>,
    rng: &mut Rng,
    log: Option<&mut Vec<PickReport>>,
) -> Result<&'r str, ScriptError> {
    let Some(log) = log.filter(|_| !key.is_empty() && !list.is_empty()) else {
        return swap(rules, list, key, facts, rng, None);
    };
    let mut report = PickReport::of_replacements(list, Some(key));
    let swapped = swap(rules, list, key, facts, rng, Some(&mut report))?;
    log.push(report);
    Ok(swapped)
}

/// The scan of [`replace`], writing what it computes into `report`.
fn swap<'r>(
    rules: &Rules,
    list: &'r [ReplaceDef],
    key: &'r str,
    facts: &Facts<'_>,
    rng: &mut Rng,
    mut report: Option<&mut PickReport>,
) -> Result<&'r str, ScriptError> {
    with_facts(rules, facts, rng, |call| {
        for (index, replacement) in list.iter().enumerate().filter(|(_, replace)| replace.from == key) {
            let holds = match &replacement.when {
                Some(when) => holds(rules, "a replacement's `when`", when, call)?,
                None => true,
            };
            if let Some(report) = report.as_deref_mut() {
                report.stages[0].records[index].verdict =
                    if holds { Verdict::Candidate { weight: 1 } } else { Verdict::WhenFalse };
            }
            if holds {
                call.next_u15();
                if let Some(report) = report.as_deref_mut() {
                    replacement.to.clone_into(&mut report.picked);
                }
                return Ok(replacement.to.as_str());
            }
        }
        Ok(key)
    })
}

/// What every choice would answer for `facts`, then every replacement's condition: each on its own copy of `rng`, so the
/// generator of the game is not touched. The replacements answer no key of their own (`picked` is empty).
pub(crate) fn explain(rules: &Rules, facts: &Facts<'_>, rng: &Rng) -> Result<Vec<PickReport>, ScriptError> {
    let choices = [
        (FALLBACK, rules.fallback()),
        (SUPPLIER_ASLEEP, rules.supplier_asleep()),
        (SUPPLIER_AWAKE, rules.supplier_awake()),
    ];
    let mut reports = Vec::with_capacity(choices.len() + 1);
    for (name, choice) in choices {
        pick_logged(rules, name, choice, facts, &mut Rng::new(rng.state()), Some(&mut reports))?;
    }
    let list = rules.second_supplier();
    let mut report = PickReport::of_replacements(list, None);
    with_facts(rules, facts, &mut Rng::new(rng.state()), |call| {
        for (replacement, record) in list.iter().zip(&mut report.stages[0].records) {
            let holds = match &replacement.when {
                Some(when) => holds(rules, "a replacement's `when`", when, call)?,
                None => true,
            };
            record.verdict = if holds { Verdict::Candidate { weight: 1 } } else { Verdict::WhenFalse };
        }
        Ok(())
    })?;
    reports.push(report);
    Ok(reports)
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
