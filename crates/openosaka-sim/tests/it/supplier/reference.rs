//! The original's two suppliers (`0044e4b0`, `0044fd80`) written out as code, record by record, in the order the
//! original builds them: the reference the built-in ruleset is held to.
use openosaka_sim::Rng;
use openosaka_sim::choice::{Facts, weighted_index};
use openosaka_sim::original::RNG_SCALE;
use openosaka_sim::supplier::{History, pick_candidate};

fn normalized(draw: u16) -> f32 {
    f32::from(draw) * RNG_SCALE
}

fn weighted(records: &[(&'static str, i32)], rng: &mut Rng) -> &'static str {
    let weights: Vec<i32> = records.iter().map(|record| record.1).collect();
    records[weighted_index(&weights, rng.next_u15())].0
}

/// `trunc(G(k) * w)` with the f32 product (`004abc70`).
fn repeated(history: &History, key: &str, weight: f32) -> i32 {
    (history.repetition(key) * weight).trunc() as i32
}

/// First supplier `0044e4b0`.
#[expect(clippy::neg_cmp_op_on_partial_ord, reason = "NaN must take the negated branch, as in the source")]
pub(super) fn first_supplier(facts: &Facts<'_>, queue_len: usize, rng: &mut Rng) -> &'static str {
    if queue_len > 1 {
        return "";
    }
    if queue_len == 1 {
        let guard = normalized(rng.next_u15());
        if !(guard >= 0.8) {
            return "";
        }
    }

    let mut records: Vec<(&'static str, i32)> = Vec::new();
    let (needs, hour, active, history) = (facts.needs, facts.hour, facts.active, facts.history);
    if facts.sleeping {
        if (6..12).contains(&hour) && needs.sleepiness < 50.0 {
            if hour <= 10 {
                records.push(("resleep", 10));
            }
            records.push(("wakeup", 50));
            return weighted(&records, rng);
        }

        records.push(("sleeping", 100));
        if history.latest() != Some("sleeping") {
            return weighted(&records, rng);
        }
        records.push(("sleepingmove", 80));
        let nighttime = !(3..24).contains(&hour);
        if nighttime {
            records.push(("halfsleeping", 40));
        }
        if let Some(chiyo_mimi) = facts.chiyo_mimi
            && chiyo_mimi.is_accessory
            && chiyo_mimi.v2c
        {
            let repetition = history.repetition("osageChiyo");
            if (repetition == 1.0 || repetition.is_nan()) && nighttime {
                records.push(("osageChiyo", 1000));
            }
        }
        if active("houchou") && nighttime {
            records.push(("houchou", repeated(history, "houchou", 40.0)));
        }
        return weighted(&records, rng);
    }

    if needs.sleepiness > 60.0 {
        if hour >= 21 {
            records.push(("sleep", 50));
        } else if (0..6).contains(&hour) {
            records.push(("sleep", 200));
        }
    }
    if needs.hunger > 60.0 {
        if (9..11).contains(&hour) {
            records.push(("eat", 200));
        }
        if (12..15).contains(&hour) {
            records.push(("eat", 50));
        }
        if (18..21).contains(&hour) {
            records.push(("eat", 140));
        }
    }
    if needs.hunger < 30.0 && (19..21).contains(&hour) {
        records.push(("furo", 10));
    }
    if !facts.offline
        && !facts.context_flag
        && hour >= 21
        && !facts.offers_suppressed
        && let Some(entry) = pick_candidate(facts.candidate_registry, facts.balance, rng)
    {
        records.push((if entry.is_ending { "japanet_ed" } else { "japanet" }, 1000));
    }
    records.push(("", 15));
    if active("kotatsu") && needs.sleepiness > 20.0 && (10..20).contains(&hour) {
        records.push(("kotatsu", 40));
    }
    if active("papaMakura") && active("kotatsu") && needs.sleepiness > 20.0 && (10..20).contains(&hour) {
        records.push(("papaMakura", 20));
    }
    let mut add = |key: &'static str, condition: bool, weight: f32| {
        if active(key) && condition {
            records.push((key, repeated(history, key, weight)));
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
    if !facts.offline && active("kotatsu") && active("reizouko") {
        let split = normalized(rng.next_u15());
        let (key, hour_ok) = if split < 0.5 { ("milk", hour < 15) } else { ("iceCream", hour >= 12) };
        if active(key) && needs.hunger < 50.0 && hour_ok {
            records.push((key, repeated(history, key, 20.0)));
        }
    }
    weighted(&records, rng)
}

/// Second supplier `0044fd80`: replacements consume one singleton weighted draw.
pub(super) fn second_supplier(key: &'static str, facts: &Facts<'_>, rng: &mut Rng) -> &'static str {
    let replace = match key {
        "eat" => (9..15).contains(&facts.hour) && facts.in_nightwear,
        "sleep" => !facts.in_nightwear,
        _ => false,
    };
    if replace { weighted(&[("change", 200)], rng) } else { key }
}
