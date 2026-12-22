//! Chooses timed actions and shop offers from the actor's needs, action history and item registry.
//! Source: `00411210`, `0044e4b0`, `0044fd80`.
use crate::Rng;
use crate::choice::{Facts, PickReport, pick_logged, replace_logged};
use openosaka_rules::ScriptError;
use openosaka_rules::declared::{Rules, SUPPLIER_ASLEEP, SUPPLIER_AWAKE};
use std::sync::Arc;

/// `0045bbc0` first output: `trunc(seconds * f32(1/3600))`.
pub fn hour_of_day(seconds: f32) -> i32 {
    (seconds * crate::world::INV_HOUR).trunc() as i32
}

/// Actor floats `+50`, `+54`, `+58`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Needs {
    /// Rises at night, falls in the morning and during rest; can trigger sleep or rolling. Source: actor float +50.
    pub sleepiness: f32,
    /// Rises over time, resets when eating and can trigger a meal. Source: actor float +54.
    pub hunger: f32,
    /// Rises in the evening, resets at wakeup and is read by the supplier. Source: actor float +58.
    pub restlessness: f32,
}

/// `0044be00` clamp: `v > 0 ? v : 0` (unordered -> 0), then `v < 100 ? v : 100`.
fn clamp(value: f32) -> f32 {
    let positive = if value > 0.0 { value } else { 0.0 };
    if positive < 100.0 { positive } else { 100.0 }
}

impl Needs {
    /// `0044be00` (actor virtual `+30`), once per supplier preparation.
    pub fn advance(&mut self, hour: i32) {
        self.hunger = clamp(
            self.hunger
                + match hour {
                    8..=9 => 1.0,
                    10..=20 => 3.0,
                    _ => 0.2,
                },
        );
        self.sleepiness = clamp(
            self.sleepiness
                + match hour {
                    20..=21 => 3.0,
                    22..=23 | 0..=4 => 5.0,
                    5..=11 => -3.0,
                    _ => 0.6,
                },
        );
        if (20..24).contains(&hour) {
            self.restlessness += 3.0;
        }
        self.restlessness = clamp(self.restlessness);
    }
}

/// Selected-key history `+64` and counted map `+70` (appended at `004114dd`). The original's `+64` keeps every selected
/// key; only the latest is ever read, so only the latest is kept.
#[derive(Debug, Clone)]
pub struct History {
    latest: Option<Arc<str>>,
    counts: Vec<(Arc<str>, i32)>,
}

impl Default for History {
    /// Empty, with room for no key: the first of each allocates.
    fn default() -> Self {
        Self { latest: None, counts: Vec::new() }
    }
}

impl History {
    /// Empty, with room for the count of every key a script can select: counting a key a script owns never allocates.
    pub fn with_capacity(keys: usize) -> Self {
        Self { latest: None, counts: Vec::with_capacity(keys) }
    }

    /// Most recent key, if any.
    pub fn latest(&self) -> Option<&str> {
        self.latest.as_deref()
    }
    /// The keys recorded since the last reset, in the order they first were.
    pub fn counted(&self) -> impl Iterator<Item = &str> {
        self.counts.iter().map(|(name, _)| &**name)
    }
    /// Records one key and updates its count.
    pub fn append(&mut self, key: impl Into<Arc<str>>) {
        let key = key.into();
        match self.counts.iter_mut().find(|(name, _)| **name == *key) {
            Some((_, count)) => *count += 1,
            None => self.counts.push((Arc::clone(&key), 1)),
        }
        self.latest = Some(key);
    }
    /// `wakeup` reset (`00410b80`).
    pub fn clear(&mut self) {
        self.latest = None;
        self.counts.clear();
    }
    /// Repetition getter `G(k)` (`0044c1d0`).
    pub fn repetition(&self, key: &str) -> f32 {
        let Some(&(_, count)) = self.counts.iter().find(|(name, _)| &**name == key) else { return 1.0 };
        if self.latest() == Some(key) {
            return 0.0;
        }
        match count {
            c if c <= 0 => 1.0,
            1 => 0.1,
            2 => 0.05,
            _ => 0.02,
        }
    }

    pub(crate) fn write_routine(
        &self,
        out: &mut crate::simulation::routine::Writer,
    ) -> Result<(), crate::simulation::RoutineError> {
        out.bool(self.latest.is_some());
        if let Some(latest) = &self.latest {
            out.text(latest)?;
        }
        out.len(self.counts.len())?;
        for (name, count) in &self.counts {
            out.text(name)?;
            out.u32(*count as u32);
        }
        Ok(())
    }

    pub(crate) fn read_routine(
        &mut self,
        rules: &Rules,
        input: &mut crate::simulation::routine::Reader<'_>,
    ) -> Result<(), crate::simulation::RoutineError> {
        use crate::simulation::RoutineError;
        let latest =
            if input.bool()? { Some(rules.script_key(input.text(256)?).ok_or(RoutineError::Invalid)?) } else { None };
        let count = input.len(rules.script_count())?;
        let mut counts = Vec::with_capacity(rules.script_count());
        for _ in 0..count {
            let name = rules.script_key(input.text(256)?).ok_or(RoutineError::Invalid)?;
            let value = input.u32()? as i32;
            if value <= 0 || counts.iter().any(|(key, _)| *key == name) {
                return Err(RoutineError::Invalid);
            }
            counts.push((name, value));
        }
        if latest.as_ref().is_some_and(|key| !counts.iter().any(|(name, _)| name == key)) {
            return Err(RoutineError::Invalid);
        }
        self.latest = latest;
        self.counts = counts;
        Ok(())
    }
}

/// Source-method results for the `chiyoMimi` lookup through `[supplier + 4]`.
#[derive(Debug, Clone, Copy, Default)]
pub struct ChiyoMimiPredicates {
    /// Whether the receiver is an accessory. Source: virtual +04.
    pub is_accessory: bool,
    /// Role unknown. Source: virtual +2c.
    pub v2c: bool,
}

/// One ordered entry from the actor's `+9c` registry (`004452f0`).
#[derive(Debug, Clone, Copy)]
pub struct RegistryCandidate<'a> {
    /// String at receiver `+08`, used to resolve the selected entry.
    pub key: &'a str,
    /// Minimum balance for the offer, also charged on purchase. Source: receiver dword +04.
    pub price: u32,
    /// Whether the receiver is an accessory. Source: virtual +04.
    pub is_accessory: bool,
    /// Whether the receiver is clothing. Source: virtual +08.
    pub is_clothing: bool,
    /// Whether the receiver starts the ending. Source: virtual +0c.
    pub is_ending: bool,
    /// Whether the actor owns the receiver. Source: virtual +18.
    pub owned: bool,
    /// Whether the receiver is present for the supplier or scene gate. Source: virtual +20.
    pub present: bool,
    /// Whether the shop offers it; the ending does not wait for one it does not. Every receiver of the original is
    /// offered.
    pub offered: bool,
}

impl RegistryCandidate<'_> {
    /// A `004e550c` receiver: neither an accessory, clothing nor the ending.
    pub(crate) fn is_room_item(&self) -> bool {
        !self.is_accessory && !self.is_clothing && !self.is_ending
    }
}

/// Registry candidate picker `004452f0` (`00445620` thunk): the resolved receiver, if any.
/// Primary entries need `+18`/`+0c` false and `balance >= +04`, with four copies when both
/// `+04/+08` are false; a sole secondary entry (`+20` false) with `+0c` true resolves without RNG.
pub fn pick_candidate<'r, 'a>(
    candidates: &'r [RegistryCandidate<'a>],
    balance: u32,
    rng: &mut Rng,
) -> Option<&'r RegistryCandidate<'a>> {
    let primary = |candidate: &RegistryCandidate<'_>| {
        candidate.offered && !candidate.owned && !candidate.is_ending && balance >= candidate.price
    };
    let copies =
        |candidate: &RegistryCandidate<'_>| if !candidate.is_accessory && !candidate.is_clothing { 4 } else { 1 };
    let primary_count: usize = candidates.iter().filter(|candidate| primary(candidate)).map(copies).sum();
    let mut secondary = candidates.iter().filter(|candidate| candidate.offered && !candidate.present);
    if let (Some(sole), None) = (secondary.next(), secondary.next())
        && sole.is_ending
    {
        return candidates.iter().find(|entry| entry.key == sole.key);
    }
    if primary_count == 0 {
        return None;
    }
    let mut selected = usize::from(rng.next_u15()) % primary_count;
    for candidate in candidates.iter().filter(|candidate| primary(candidate)) {
        if selected < copies(candidate) {
            return candidates.iter().find(|entry| entry.key == candidate.key);
        }
        selected -= copies(candidate);
    }
    None
}

/// First supplier `0044e4b0`: the selected script key, possibly empty. A busy queue answers nothing, or after a draw
/// of the guard gate when one command is queued; otherwise the sleeping or the awake choice of the rules picks, and
/// reports the pick to `log` when there is one.
#[expect(clippy::neg_cmp_op_on_partial_ord, reason = "NaN must take the negated branch, as in the source")]
pub fn first_supplier<'r>(
    rules: &'r Rules,
    facts: &Facts<'_>,
    queue_len: usize,
    rng: &mut Rng,
    log: Option<&mut Vec<PickReport>>,
) -> Result<&'r str, ScriptError> {
    if queue_len > 1 {
        return Ok("");
    }
    if queue_len == 1 {
        let guard = f64::from(crate::original::normalized(rng.next_u15()));
        if !(guard >= rules.supplier_guard()) {
            return Ok("");
        }
    }
    let (name, choice) = if facts.sleeping {
        (SUPPLIER_ASLEEP, rules.supplier_asleep())
    } else {
        (SUPPLIER_AWAKE, rules.supplier_awake())
    };
    pick_logged(rules, name, choice, facts, rng, log)
}

/// Second supplier `0044fd80`: the replacements of the rules; one replaced key costs one draw. Reports to `log` when
/// there is one.
pub fn second_supplier<'r>(
    rules: &'r Rules,
    key: &'r str,
    facts: &Facts<'_>,
    rng: &mut Rng,
    log: Option<&mut Vec<PickReport>>,
) -> Result<&'r str, ScriptError> {
    replace_logged(rules, rules.second_supplier(), key, facts, rng, log)
}
