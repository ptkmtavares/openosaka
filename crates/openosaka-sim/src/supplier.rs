//! Timed supplier path of root preparation `00411210`: hour (`0045bbc0`), actor needs
//! (`0044be00`), repetition history (`0044c1d0`), first supplier (`0044e4b0`) and second
//! supplier (`0044fd80`). Arithmetic under live x87 control word `007f`.
//! Weights: lightSaber and houchou use `G*40`, verified at `0044ecd9`/`0044fae5`.
use crate::Rng;
use crate::action::weighted_index;

const RNG_SCALE: u32 = 0x3800_0100;

/// `0045bbc0` first output: `trunc(seconds * f32(1/3600))`.
pub fn hour_of_day(seconds: f32) -> i32 {
    (seconds * f32::from_bits(0x3991_a2b4)).trunc() as i32
}

/// Actor floats `+50`, `+54`, `+58`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Needs {
    /// Actor float `+50`.
    pub f50: f32,
    /// Actor float `+54`.
    pub f54: f32,
    /// Actor float `+58`.
    pub f58: f32,
}

/// `0044be00` clamp: `v > 0 ? v : 0` (unordered -> 0), then `v < 100 ? v : 100`.
fn clamp(value: f32) -> f32 {
    let positive = if value > 0.0 { value } else { 0.0 };
    if positive < 100.0 { positive } else { 100.0 }
}

impl Needs {
    /// `0044be00` (actor virtual `+30`), once per supplier preparation.
    pub fn advance(&mut self, hour: i32) {
        self.f54 = clamp(
            self.f54
                + match hour {
                    8..=9 => 1.0,
                    10..=20 => 3.0,
                    _ => f32::from_bits(0x3e4c_cccd),
                },
        );
        self.f50 = clamp(
            self.f50
                + match hour {
                    20..=21 => 3.0,
                    22..=23 | 0..=4 => 5.0,
                    5..=11 => -3.0,
                    _ => f32::from_bits(0x3f19_999a),
                },
        );
        if (20..24).contains(&hour) {
            self.f58 += 3.0;
        }
        self.f58 = clamp(self.f58);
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
            1 => f32::from_bits(0x3dcc_cccd),
            2 => f32::from_bits(0x3d4c_cccd),
            _ => f32::from_bits(0x3ca3_d70a),
        }
    }
}

/// Source-method results for the `chiyoMimi` lookup through `[supplier + 4]`.
#[derive(Debug, Clone, Copy, Default)]
pub struct ChiyoMimiPredicates {
    /// Virtual `+04` result.
    pub v04: bool,
    /// Virtual `+2c` result.
    pub v2c: bool,
}

/// One ordered entry from the actor's `+9c` registry (`004452f0`).
#[derive(Debug, Clone, Copy)]
pub struct RegistryCandidate<'a> {
    /// String at receiver `+08`, used to resolve the selected entry.
    pub key: &'a str,
    /// Unsigned dword at receiver `+04`.
    pub minimum_actor_60: u32,
    /// Results of the receiver's virtual `+04`, `+08`, `+0c`, `+18`, and `+20`.
    pub v04: bool,
    /// Result of the receiver's virtual `+08`.
    pub v08: bool,
    /// Result of the receiver's virtual `+0c`.
    pub v0c: bool,
    /// Result of the receiver's virtual `+18`.
    pub v18: bool,
    /// Result of the receiver's virtual `+20`.
    pub v20: bool,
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
    pub byte_14c: bool,
    /// Actor dword `+60`.
    pub actor_60: u32,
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
/// Primary entries need `+18`/`+0c` false and `actor_60 >= +04`, with four copies when both
/// `+04/+08` are false; a sole secondary entry (`+20` false) with `+0c` true resolves without RNG.
pub fn pick_candidate<'r, 'a>(
    candidates: &'r [RegistryCandidate<'a>],
    actor_60: u32,
    rng: &mut Rng,
) -> Option<&'r RegistryCandidate<'a>> {
    let primary =
        |candidate: &RegistryCandidate<'_>| !candidate.v18 && !candidate.v0c && actor_60 >= candidate.minimum_actor_60;
    let copies = |candidate: &RegistryCandidate<'_>| if !candidate.v04 && !candidate.v08 { 4 } else { 1 };
    let primary_count: usize = candidates.iter().filter(|candidate| primary(candidate)).map(copies).sum();
    let mut secondary = candidates.iter().filter(|candidate| !candidate.v20);
    if let (Some(sole), None) = (secondary.next(), secondary.next())
        && sole.v0c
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
    pick_candidate(inputs.candidate_registry, inputs.actor_60, rng).map(|entry| entry.v0c)
}

/// First supplier `0044e4b0`: returns the selected script key (possibly empty).
#[expect(clippy::neg_cmp_op_on_partial_ord, reason = "NaN must take the negated branch, as in the source")]
pub fn first_supplier(inputs: &SupplierInputs<'_>, rng: &mut Rng) -> &'static str {
    if inputs.queue_len > 1 {
        return "";
    }
    if inputs.queue_len == 1 {
        let guard = f32::from(rng.next_u15()) * f32::from_bits(RNG_SCALE);
        if !(guard >= 0.8) {
            return "";
        }
    }

    let mut records = Records::new();
    if inputs.sleeping {
        if (6..12).contains(&inputs.hour) && inputs.needs.f50 < 50.0 {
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
            && chiyo_mimi.v04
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
    if needs.f50 > 60.0 {
        if hour >= 21 {
            records.push("sleep", 50);
        } else if (0..6).contains(&hour) {
            records.push("sleep", 200);
        }
    }
    if needs.f54 > 60.0 {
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
    if needs.f54 < 30.0 && (19..21).contains(&hour) {
        records.push("furo", 10);
    }
    if !inputs.context_flag
        && hour >= 21
        && !inputs.byte_14c
        && let Some(is_extended) = candidate_picker(inputs, rng)
    {
        records.push(if is_extended { "japanet_ed" } else { "japanet" }, 1000);
    }
    records.push("", 15);
    if active("kotatsu") && needs.f50 > 20.0 && (10..20).contains(&hour) {
        records.push("kotatsu", 40);
    }
    if active("papaMakura") && active("kotatsu") && needs.f50 > 20.0 && (10..20).contains(&hour) {
        records.push("papaMakura", 20);
    }
    let mut add = |key: &'static str, condition: bool, weight: f32| {
        if active(key) && condition {
            records.push(key, repeated(history, key, weight));
        }
    };
    add("punchingBag", needs.f54 < 50.0 && needs.f58 < 20.0, 30.0);
    add("bodyBlade", needs.f54 < 30.0, 20.0);
    add("lightSaber", needs.f54 < 60.0 && needs.f58 > 10.0, 40.0);
    add("segway", needs.f50 > 30.0, 30.0);
    add("domohornWinkle", needs.f58 > 20.0, 10.0);
    add("bodyVac", hour >= 20 && needs.f58 > 10.0, 30.0);
    add("bodyVibrator", needs.f54 > 50.0, 20.0);
    add("teleporter", needs.f58 > 20.0, 30.0);
    add("otama", active("flypanB") && (6..11).contains(&hour), 30.0);
    add("conga", needs.f54 < 50.0 && hour >= 15, 20.0);
    add("senpuki", needs.f50 > 30.0 && hour >= 17, 20.0);
    if active("kotatsu") && active("reizouko") {
        let split = f32::from(rng.next_u15()) * f32::from_bits(RNG_SCALE);
        let (key, hour_ok) = if split < 0.5 { ("milk", hour < 15) } else { ("iceCream", hour >= 12) };
        if active(key) && needs.f54 < 50.0 && hour_ok {
            records.push(key, repeated(history, key, 20.0));
        }
    }
    weighted(records.as_slice(), rng)
}

/// Second supplier `0044fd80`: replacements consume one singleton weighted draw.
pub fn second_supplier(key: &'static str, hour: i32, byte_5d: bool, rng: &mut Rng) -> &'static str {
    let replace = match key {
        "eat" => (9..15).contains(&hour) && byte_5d,
        "sleep" => !byte_5d,
        _ => false,
    };
    if replace { weighted(&[("change", 200)], rng) } else { key }
}
