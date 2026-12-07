//! Weighted choices over the facts of the actor: the evaluator of [`openosaka_content::ruleset`] conditions and the
//! original's weighted scan.
//!
//! A pick evaluates the conditions in the order of the ruleset, so the draws they make (the shop picker, a named
//! draw) happen where the original's code makes them, before the scan's own draw.

use crate::layer::Layers;
use crate::rules::Rules;
use crate::supplier::{ChiyoMimiPredicates, History, Needs, RegistryCandidate, pick_candidate};
use crate::{Rng, original};
use openosaka_content::ruleset::{Choice, Cond, MAX_CHOICE_RECORDS, MAX_DRAWS, Record, Replace, ShopOffer, Weight};

/// What a pick knows of the actor and the world: the facts a condition reads.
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

/// The draws one pick has made so far: the shop picker's answer and the named draws, each taken once.
struct Memo<'r> {
    shop: Option<Option<bool>>,
    draws: [Option<(&'r str, bool)>; MAX_DRAWS],
}

impl<'r> Memo<'r> {
    fn new() -> Self {
        Self { shop: None, draws: [None; MAX_DRAWS] }
    }

    /// The named draw's answer, taken from `rng` the first time it is asked for.
    fn draw(&mut self, stream: &'r str, below: impl FnOnce() -> bool) -> bool {
        if let Some((_, answer)) = self.draws.iter().flatten().find(|(name, _)| *name == stream) {
            return *answer;
        }
        let answer = below();
        // The schema bounds the draws of a file by `MAX_DRAWS`; a full memo only forgets.
        if let Some(slot) = self.draws.iter_mut().find(|slot| slot.is_none()) {
            *slot = Some((stream, answer));
        }
        answer
    }
}

struct Evaluator<'a, 'f> {
    rules: &'a Rules,
    facts: &'a Facts<'f>,
    rng: &'a mut Rng,
}

impl Evaluator<'_, '_> {
    fn holds<'r>(&mut self, cond: &'r Cond, memo: &mut Memo<'r>) -> bool {
        let facts = self.facts;
        let needs = facts.needs;
        match cond {
            Cond::Sleeping => facts.sleeping,
            Cond::InNightwear => facts.in_nightwear,
            Cond::ContextFlag => facts.context_flag,
            Cond::OffersSuppressed => facts.offers_suppressed,
            Cond::Offline => facts.offline,
            Cond::ChiyoMimiWorn => facts.chiyo_mimi.is_some_and(|receiver| receiver.is_accessory && receiver.v2c),
            Cond::Hour([from, to]) => (*from..*to).contains(&facts.hour),
            Cond::HourFrom(from) => facts.hour >= *from,
            Cond::HourBefore(to) => facts.hour < *to,
            Cond::HungerAbove(bound) => needs.hunger > *bound,
            Cond::HungerBelow(bound) => needs.hunger < *bound,
            Cond::SleepinessAbove(bound) => needs.sleepiness > *bound,
            Cond::SleepinessBelow(bound) => needs.sleepiness < *bound,
            Cond::RestlessnessAbove(bound) => needs.restlessness > *bound,
            Cond::RestlessnessBelow(bound) => needs.restlessness < *bound,
            Cond::Active(key) => (facts.active)(key),
            Cond::Latest(key) => facts.history.latest() == Some(key.as_str()),
            Cond::RepetitionIsOne(key) => {
                let repetition = facts.history.repetition(key);
                repetition == 1.0 || repetition.is_nan()
            }
            Cond::ShopOffer(kind) => {
                let rng = &mut *self.rng;
                let offer = *memo.shop.get_or_insert_with(|| {
                    pick_candidate(facts.candidate_registry, facts.balance, rng).map(|entry| entry.is_ending)
                });
                offer == Some(*kind == ShopOffer::Ending)
            }
            Cond::DrawBelow(draw) => {
                let rules = self.rules;
                let rng = &mut *self.rng;
                memo.draw(&draw.stream, || {
                    let drawn = f64::from(original::normalized(rng.next_u15()));
                    // A gate the rules lack never holds; parsing refuses a draw that names one.
                    rules.gate(&draw.gate).is_some_and(|bound| drawn < bound)
                })
            }
            Cond::All(conds) => conds.iter().all(|cond| self.holds(cond, memo)),
            Cond::Any(conds) => conds.iter().any(|cond| self.holds(cond, memo)),
            Cond::Not(cond) => !self.holds(cond, memo),
        }
    }

    fn record_holds<'r>(&mut self, record: &'r Record, memo: &mut Memo<'r>) -> bool {
        self.facts.layers.includes(record.layer) && record.when.as_ref().is_none_or(|when| self.holds(when, memo))
    }
}

/// The weight of `record`: a whole number, or the factor times the key's repetition in the history (`004abc70`).
fn weight_of(record: &Record, history: &History) -> i32 {
    match record.weight {
        Weight::Fixed(weight) => weight,
        Weight::Repeated { repeated } => (history.repetition(&record.key) * repeated).trunc() as i32,
    }
}

/// One pick of `choice`: the first stage that holds, the records of it that hold in order, and one draw among them
/// (none for a stage that does not draw). The schema guarantees a stage that holds and a record that always holds.
pub fn pick<'r>(rules: &Rules, choice: &'r Choice, facts: &Facts<'_>, rng: &mut Rng) -> &'r str {
    let mut evaluator = Evaluator { rules, facts, rng };
    let mut memo = Memo::new();
    let Some(stage) =
        choice.stages.iter().find(|stage| stage.when.as_ref().is_none_or(|when| evaluator.holds(when, &mut memo)))
    else {
        return "";
    };
    let mut eligible = [0_usize; MAX_CHOICE_RECORDS];
    let mut weights = [0_i32; MAX_CHOICE_RECORDS];
    let mut len = 0;
    for (index, record) in stage.records.iter().enumerate() {
        if evaluator.record_holds(record, &mut memo) {
            eligible[len] = index;
            weights[len] = weight_of(record, facts.history);
            len += 1;
            if !stage.draw {
                break;
            }
        }
    }
    if len == 0 {
        return "";
    }
    let picked = if stage.draw { weighted_index(&weights[..len], evaluator.rng.next_u15()) } else { 0 };
    &stage.records[eligible[picked]].key
}

/// The key that takes the place of `key`, or `key`: the first replacement of `key` whose condition holds costs one
/// draw, as a weighted pick among one record does.
pub fn replace<'r>(rules: &Rules, list: &'r [Replace], key: &'r str, facts: &Facts<'_>, rng: &mut Rng) -> &'r str {
    let mut evaluator = Evaluator { rules, facts, rng };
    let mut memo = Memo::new();
    let Some(replacement) = list.iter().find(|replace| {
        replace.from == key && replace.when.as_ref().is_none_or(|when| evaluator.holds(when, &mut memo))
    }) else {
        return key;
    };
    evaluator.rng.next_u15();
    &replacement.to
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
