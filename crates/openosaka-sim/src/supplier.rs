//! Chooses timed actions and shop offers from the actor's needs, action history and item registry.
//! Source: `00411210`, `0044e4b0`, `0044fd80`.
use crate::Rng;
use crate::action::weighted_index;

/// `0045bbc0` first output: `trunc(seconds * f32(1/3600))`.
pub fn hour_of_day(seconds: f32) -> i32 {
    (seconds * 0.00027777778).trunc() as i32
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
    latest: Option<&'static str>,
    counts: Vec<(&'static str, i32)>,
}

impl Default for History {
    /// Empty, with room for the count of every key a script can select: counting never allocates.
    fn default() -> Self {
        Self { latest: None, counts: Vec::with_capacity(crate::action::script_count()) }
    }
}

impl History {
    /// Most recent key, if any.
    pub fn latest(&self) -> Option<&str> {
        self.latest
    }
    /// Records one key and updates its count.
    pub fn append(&mut self, key: &'static str) {
        self.latest = Some(key);
        match self.counts.iter_mut().find(|(name, _)| *name == key) {
            Some((_, count)) => *count += 1,
            None => self.counts.push((key, 1)),
        }
    }
    /// `wakeup` reset (`00410b80`).
    pub fn clear(&mut self) {
        self.latest = None;
        self.counts.clear();
    }
    /// Repetition getter `G(k)` (`0044c1d0`).
    pub fn repetition(&self, key: &str) -> f32 {
        let Some(&(_, count)) = self.counts.iter().find(|(name, _)| *name == key) else { return 1.0 };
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
        if let Some(latest) = self.latest {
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
        input: &mut crate::simulation::routine::Reader<'_>,
    ) -> Result<(), crate::simulation::RoutineError> {
        use crate::simulation::RoutineError;
        let latest = if input.bool()? {
            Some(crate::action::script_name(input.text(256)?).ok_or(RoutineError::Invalid)?)
        } else {
            None
        };
        let count = input.len(crate::action::script_count())?;
        let mut counts = Vec::with_capacity(crate::action::script_count());
        for _ in 0..count {
            let name = crate::action::script_name(input.text(256)?).ok_or(RoutineError::Invalid)?;
            let value = input.u32()? as i32;
            if value <= 0 || counts.iter().any(|(key, _)| *key == name) {
                return Err(RoutineError::Invalid);
            }
            counts.push((name, value));
        }
        if latest.is_some_and(|key| !counts.iter().any(|(name, _)| *name == key)) {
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
}

/// Inputs read by the first supplier.
pub struct SupplierInputs<'a> {
    /// Actor needs.
    pub needs: Needs,
    /// Current hour of day.
    pub hour: i32,
    /// Actor byte `+5c`.
    pub sleeping: bool,
    /// Command queue length (actor `+24`).
    pub queue_len: usize,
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

const MAX_RECORDS: usize = 19;

struct Records {
    entries: [(&'static str, i32); MAX_RECORDS],
    len: usize,
}

impl Records {
    fn new() -> Self {
        Self { entries: [("", 0); MAX_RECORDS], len: 0 }
    }

    fn push(&mut self, key: &'static str, weight: i32) {
        self.entries[self.len] = (key, weight);
        self.len += 1;
    }

    fn as_slice(&self) -> &[(&'static str, i32)] {
        &self.entries[..self.len]
    }
}

fn weighted(records: &[(&'static str, i32)], rng: &mut Rng) -> &'static str {
    let mut weights = [0; MAX_RECORDS];
    for (weight, record) in weights.iter_mut().zip(records) {
        *weight = record.1;
    }
    records[weighted_index(&weights[..records.len()], rng.next_u15())].0
}

/// `trunc(G(k) * w)` with the f32 product (`004abc70`).
fn repeated(history: &History, key: &str, weight: f32) -> i32 {
    (history.repetition(key) * weight).trunc() as i32
}

/// Registry candidate picker `004452f0` (`00445620` thunk): the resolved receiver, if any.
/// Primary entries need `+18`/`+0c` false and `balance >= +04`, with four copies when both
/// `+04/+08` are false; a sole secondary entry (`+20` false) with `+0c` true resolves without RNG.
pub fn pick_candidate<'r, 'a>(
    candidates: &'r [RegistryCandidate<'a>],
    balance: u32,
    rng: &mut Rng,
) -> Option<&'r RegistryCandidate<'a>> {
    let primary =
        |candidate: &RegistryCandidate<'_>| !candidate.owned && !candidate.is_ending && balance >= candidate.price;
    let copies =
        |candidate: &RegistryCandidate<'_>| if !candidate.is_accessory && !candidate.is_clothing { 4 } else { 1 };
    let primary_count: usize = candidates.iter().filter(|candidate| primary(candidate)).map(copies).sum();
    let mut secondary = candidates.iter().filter(|candidate| !candidate.present);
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

fn candidate_picker(inputs: &SupplierInputs<'_>, rng: &mut Rng) -> Option<bool> {
    pick_candidate(inputs.candidate_registry, inputs.balance, rng).map(|entry| entry.is_ending)
}

/// First supplier `0044e4b0`: returns the selected script key (possibly empty).
pub fn first_supplier(inputs: &SupplierInputs<'_>, rng: &mut Rng) -> &'static str {
    first_supplier_with_policy(inputs, rng, false)
}

#[expect(clippy::neg_cmp_op_on_partial_ord, reason = "NaN must take the negated branch, as in the source")]
pub(crate) fn first_supplier_with_policy(inputs: &SupplierInputs<'_>, rng: &mut Rng, offline: bool) -> &'static str {
    if inputs.queue_len > 1 {
        return "";
    }
    if inputs.queue_len == 1 {
        let guard = f32::from(rng.next_u15()) * crate::original::RNG_SCALE;
        if !(guard >= 0.8) {
            return "";
        }
    }

    let mut records = Records::new();
    if inputs.sleeping {
        if (6..12).contains(&inputs.hour) && inputs.needs.sleepiness < 50.0 {
            if inputs.hour <= 10 {
                records.push("resleep", 10);
            }
            records.push("wakeup", 50);
            return weighted(records.as_slice(), rng);
        }

        records.push("sleeping", 100);
        if inputs.history.latest() != Some("sleeping") {
            return weighted(records.as_slice(), rng);
        }
        records.push("sleepingmove", 80);
        let nighttime = inputs.hour >= 24 || inputs.hour < 3;
        if nighttime {
            records.push("halfsleeping", 40);
        }
        if let Some(chiyo_mimi) = inputs.chiyo_mimi
            && chiyo_mimi.is_accessory
            && chiyo_mimi.v2c
        {
            let repetition = inputs.history.repetition("osageChiyo");
            if (repetition == 1.0 || repetition.is_nan()) && nighttime {
                records.push("osageChiyo", 1000);
            }
        }
        if (inputs.active)("houchou") && nighttime {
            records.push("houchou", repeated(inputs.history, "houchou", 40.0));
        }
        return weighted(records.as_slice(), rng);
    }

    let (needs, hour, active, history) = (inputs.needs, inputs.hour, inputs.active, inputs.history);
    if needs.sleepiness > 60.0 {
        if hour >= 21 {
            records.push("sleep", 50);
        } else if (0..6).contains(&hour) {
            records.push("sleep", 200);
        }
    }
    if needs.hunger > 60.0 {
        if (9..11).contains(&hour) {
            records.push("eat", 200);
        }
        if (12..15).contains(&hour) {
            records.push("eat", 50);
        }
        if (18..21).contains(&hour) {
            records.push("eat", 140);
        }
    }
    if needs.hunger < 30.0 && (19..21).contains(&hour) {
        records.push("furo", 10);
    }
    if !offline
        && !inputs.context_flag
        && hour >= 21
        && !inputs.offers_suppressed
        && let Some(is_extended) = candidate_picker(inputs, rng)
    {
        records.push(if is_extended { "japanet_ed" } else { "japanet" }, 1000);
    }
    records.push("", 15);
    if active("kotatsu") && needs.sleepiness > 20.0 && (10..20).contains(&hour) {
        records.push("kotatsu", 40);
    }
    if active("papaMakura") && active("kotatsu") && needs.sleepiness > 20.0 && (10..20).contains(&hour) {
        records.push("papaMakura", 20);
    }
    let mut add = |key: &'static str, condition: bool, weight: f32| {
        if active(key) && condition {
            records.push(key, repeated(history, key, weight));
        }
    };
    add("punchingBag", needs.hunger < 50.0 && needs.restlessness < 20.0, 30.0);
    add("bodyBlade", needs.hunger < 30.0, 20.0);
    add("lightSaber", needs.hunger < 60.0 && needs.restlessness > 10.0, 40.0);
    add("segway", needs.sleepiness > 30.0, 30.0);
    add("domohornWinkle", needs.restlessness > 20.0, 10.0);
    add("bodyVac", hour >= 20 && needs.restlessness > 10.0, 30.0);
    add("bodyVibrator", needs.hunger > 50.0, 20.0);
    add("teleporter", needs.restlessness > 20.0, 30.0);
    add("otama", active("flypanB") && (6..11).contains(&hour), 30.0);
    add("conga", needs.hunger < 50.0 && hour >= 15, 20.0);
    add("senpuki", needs.sleepiness > 30.0 && hour >= 17, 20.0);
    if !offline && active("kotatsu") && active("reizouko") {
        let split = f32::from(rng.next_u15()) * crate::original::RNG_SCALE;
        let (key, hour_ok) = if split < 0.5 { ("milk", hour < 15) } else { ("iceCream", hour >= 12) };
        if active(key) && needs.hunger < 50.0 && hour_ok {
            records.push(key, repeated(history, key, 20.0));
        }
    }
    weighted(records.as_slice(), rng)
}

/// Second supplier `0044fd80`: replacements consume one singleton weighted draw.
pub fn second_supplier(key: &'static str, hour: i32, in_nightwear: bool, rng: &mut Rng) -> &'static str {
    let replace = match key {
        "eat" => (9..15).contains(&hour) && in_nightwear,
        "sleep" => !in_nightwear,
        _ => false,
    };
    if replace { weighted(&[("change", 200)], rng) } else { key }
}
