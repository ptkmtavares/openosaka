mod reference;

use openosaka_sim::Rng;
use openosaka_sim::choice::Facts;
use openosaka_sim::layer::Layers;
use openosaka_sim::supplier::{
    ChiyoMimiPredicates, History, Needs, RegistryCandidate, first_supplier, pick_candidate, second_supplier,
};

fn inactive(_: &str) -> bool {
    false
}
static INACTIVE: fn(&str) -> bool = inactive;

fn inputs<'a>(active: &'a dyn Fn(&str) -> bool, history: &'a History) -> Facts<'a> {
    Facts {
        layers: Layers::ORIGINAL,
        offline: false,
        in_nightwear: false,
        needs: Needs::default(),
        hour: 0,
        sleeping: false,
        context_flag: true,
        offers_suppressed: false,
        active,
        history,
        balance: 0,
        candidate_registry: &[],
        chiyo_mimi: None,
        ..Facts::at_rest(history)
    }
}

fn first(facts: &Facts<'_>, queue_len: usize, rng: &mut Rng) -> &'static str {
    first_supplier(crate::support::rules(), facts, queue_len, rng, None).expect("the first supplier runs")
}

fn second(key: &'static str, hour: i32, in_nightwear: bool, rng: &mut Rng) -> &'static str {
    let history = History::default();
    let facts = Facts { hour, in_nightwear, ..inputs(&INACTIVE, &history) };
    second_supplier(crate::support::rules(), key, &facts, rng, None).expect("the second supplier runs")
}

#[test]
fn sleeping_supplier_wakeup_boundary_and_weighted_choice() {
    let history = History::default();
    let mut input = inputs(&INACTIVE, &history);
    input.sleeping = true;
    input.hour = 10;
    input.needs.sleepiness = 49.0;

    // At H=10 the source appends `resleep` (0x50d180, weight 10) then `wakeup` (0x50d178,
    // weight 50); draw 0 selects the first.
    let mut low = Rng::new(0);
    assert_eq!(first(&input, 0, &mut low), "resleep");
    assert_eq!(low.state(), 0x0026_9ec3);

    // A top draw selects the later, heavier wakeup entry.
    let mut high = Rng::new(0x701b_f641); // first draw 32767
    assert_eq!(first(&input, 0, &mut high), "wakeup");

    // H=11 is in the wake branch and adds only wakeup.
    input.hour = 11;
    let mut low = Rng::new(0);
    assert_eq!(first(&input, 0, &mut low), "wakeup");
}

#[test]
fn midnight_sleep_history_and_chiyo_mimi_predicates_gate_osage_chiyo() {
    for (has_prior_osage, expected) in [(false, "osageChiyo"), (true, "sleepingmove")] {
        let mut history = History::default();
        if has_prior_osage {
            history.append("osageChiyo");
        }
        history.append("sleeping");

        let mut input = inputs(&INACTIVE, &history);
        input.sleeping = true;
        input.hour = 0;
        input.chiyo_mimi = Some(ChiyoMimiPredicates { is_accessory: true, v2c: true });
        let mut rng = Rng::new(0xb210_f641); // first draw 20000
        assert_eq!(first(&input, 0, &mut rng), expected, "prior osage={has_prior_osage}");
    }
}

#[test]
fn midnight_houchou_weight_is_g_times_40() {
    let mut history = History::default();
    history.append("sleeping");
    let houchou = |key: &str| key == "houchou";
    let mut input = inputs(&houchou, &history);
    input.sleeping = true;
    input.hour = 0;

    // With G(houchou)=1, weight 40 selects houchou.
    let mut rng = Rng::new(0xba60_f641); // first draw 30000
    assert_eq!(first(&input, 0, &mut rng), "houchou");
}

#[test]
fn singleton_queue_guard_preserves_rng_draw_order() {
    let history = History::default();
    let input = inputs(&INACTIVE, &history);
    let mut multiple = Rng::new(0);
    assert_eq!(first(&input, 2, &mut multiple), "");
    assert_eq!(multiple.state(), 0);

    let mut guarded = Rng::new(0); // normalized draw is below 0.8
    assert_eq!(first(&input, 1, &mut guarded), "");
    assert_eq!(guarded.state(), 0x0026_9ec3);

    // A permitted singleton consumes its guard draw and the final weighted draw.
    let mut permitted = Rng::new(0x701b_f641); // first draw 32767
    let mut expected = Rng::new(0x701b_f641);
    expected.next_u15();
    expected.next_u15();
    assert_eq!(first(&input, 1, &mut permitted), "");
    assert_eq!(permitted.state(), expected.state());
}

#[test]
fn candidate_picker_resolves_a_sole_secondary_without_its_own_draw() {
    let history = History::default();
    let candidate_registry = [RegistryCandidate {
        key: "japanet_ed",
        price: 0,
        is_accessory: false,
        is_clothing: false,
        is_ending: true,
        owned: false,
        present: false,
        offered: true,
    }];
    let mut input = inputs(&INACTIVE, &history);
    input.hour = 21;
    input.context_flag = false;
    input.candidate_registry = &candidate_registry;

    // The +0c sole-secondary resolution is draw-free; only final selection advances RNG.
    let mut rng = Rng::new(0);
    assert_eq!(first(&input, 0, &mut rng), "japanet_ed");
    assert_eq!(rng.state(), 0x0026_9ec3);
}

#[test]
fn an_item_the_shop_does_not_offer_is_never_picked_nor_awaited_by_the_ending() {
    let ending = RegistryCandidate {
        key: "ending",
        price: 0,
        is_accessory: false,
        is_clothing: false,
        is_ending: true,
        owned: false,
        present: false,
        offered: true,
    };
    let gift = RegistryCandidate { key: "zzGift", is_ending: false, offered: false, ..ending };
    let bought = RegistryCandidate { key: "milk", is_ending: false, owned: true, present: true, ..ending };

    let mut rng = Rng::new(0);
    let pick = pick_candidate(&[ending, bought, gift], 1_000, &mut rng).map(|candidate| candidate.key);
    assert_eq!(pick, Some("ending"), "only the ending is still missing");

    let unsold = RegistryCandidate { owned: false, present: false, ..bought };
    let mut with_gift = Rng::new(42);
    let mut without = Rng::new(42);
    for _ in 0..8 {
        let pick = pick_candidate(&[ending, unsold, gift], 1_000, &mut with_gift).map(|candidate| candidate.key);
        assert_eq!(pick, pick_candidate(&[ending, unsold], 1_000, &mut without).map(|candidate| candidate.key));
    }
    assert_eq!(with_gift.state(), without.state(), "the gift takes no draw");
}

#[test]
fn weighted_supplier_scan_keeps_pc24_inclusive_boundary() {
    let history = History::default();
    let conga = |key: &str| key == "conga";
    let mut input = inputs(&conga, &history);
    input.hour = 15;

    // Records are ""/15 then conga/20. Draw 14044 truncates to residual 15,
    // which belongs to the first record under the original inclusive scan.
    let mut rng = Rng::new(0xf47c_f641); // first draw 14044
    assert_eq!(first(&input, 0, &mut rng), "");
    assert_eq!(rng.state(), 0x36dc_0000);
}

#[test]
fn milk_split_consumes_rng_before_rejecting_both_choices() {
    let history = History::default();
    let milk_registry = |key: &str| key == "kotatsu" || key == "reizouko";
    let mut input = inputs(&milk_registry, &history);
    input.needs.hunger = 50.0; // rejects milk/iceCream after the split draw

    let mut rng = Rng::new(42);
    let mut expected = Rng::new(42);
    expected.next_u15(); // split
    expected.next_u15(); // final weighted selection
    assert_eq!(first(&input, 0, &mut rng), "");
    assert_eq!(rng.state(), expected.state());
}

#[test]
fn second_supplier_replacements_consume_one_singleton_draw() {
    let mut rng = Rng::new(42);
    assert_eq!(second("", 0, false, &mut rng), "");
    assert_eq!(rng.state(), 42);

    let mut expected = Rng::new(42);
    expected.next_u15();
    assert_eq!(second("eat", 9, true, &mut rng), "change");
    assert_eq!(rng.state(), expected.state());

    // The upper hour bound is exclusive and an unchanged command consumes no RNG.
    assert_eq!(second("eat", 15, true, &mut rng), "eat");
    assert_eq!(rng.state(), expected.state());

    assert_eq!(second("sleep", -1, false, &mut rng), "change");
    expected.next_u15();
    assert_eq!(rng.state(), expected.state());
}

/// States the sweep visits.
const CASES: usize = 20_000;

/// A small deterministic generator for the sweep (SplitMix64).
struct Stream(u64);

impl Stream {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }

    fn flag(&mut self) -> bool {
        self.next() & 1 == 1
    }

    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.below(items.len())]
    }
}

/// The receivers the suppliers ask about.
const RECEIVERS: [&str; 18] = [
    "kotatsu",
    "papaMakura",
    "houchou",
    "reizouko",
    "milk",
    "iceCream",
    "flypanB",
    "punchingBag",
    "bodyBlade",
    "lightSaber",
    "segway",
    "domohornWinkle",
    "bodyVac",
    "bodyVibrator",
    "teleporter",
    "otama",
    "conga",
    "senpuki",
];
/// Keys a history may hold: the ones the suppliers read and some they do not.
const HISTORY_KEYS: [&str; 9] =
    ["sleeping", "osageChiyo", "houchou", "kotatsu", "milk", "iceCream", "conga", "eat", "sleepingmove"];
/// Need values on and around every bound the suppliers compare.
const NEEDS: [f32; 16] =
    [0.0, 10.0, 10.1, 19.9, 20.0, 20.1, 29.9, 30.0, 30.1, 49.9, 50.0, 50.1, 59.9, 60.0, 60.1, 100.0];

fn random_history(stream: &mut Stream) -> History {
    let mut history = History::default();
    for _ in 0..stream.below(6) {
        history.append(stream.pick(&HISTORY_KEYS));
    }
    if stream.flag() {
        history.append("sleeping");
    }
    history
}

fn random_candidates(stream: &mut Stream) -> Vec<RegistryCandidate<'static>> {
    (0..stream.below(4))
        .map(|_| RegistryCandidate {
            key: stream.pick(&["a", "b", "c"]),
            price: stream.pick(&[0, 100, 1000]),
            is_accessory: stream.flag(),
            is_clothing: stream.flag(),
            is_ending: stream.flag(),
            owned: stream.flag(),
            present: stream.flag(),
            offered: true,
        })
        .collect()
}

/// The built-in suppliers pick what the original's code picks, and leave the generator where it leaves it, over a
/// seeded sweep of states that sits on the bounds the suppliers compare: needs, hours (24 and 25 included), the
/// receivers they ask about, the history, the shop candidates and the queue.
#[test]
fn the_built_in_suppliers_match_the_original_over_a_sweep_of_states() {
    let histories_stream = &mut Stream(7);
    let histories: Vec<History> = (0..64).map(|_| random_history(histories_stream)).collect();
    let mut stream = Stream(20_240_601);
    let mut keys = std::collections::BTreeSet::new();
    for case in 0..CASES {
        let mask = match stream.below(4) {
            0 => stream.next() | stream.next(),
            1 => stream.next() & stream.next(),
            2 => u64::MAX,
            _ => stream.next(),
        };
        let active =
            move |key: &str| RECEIVERS.iter().position(|name| *name == key).is_some_and(|i| mask >> i & 1 == 1);
        let history = &histories[stream.below(histories.len())];
        let candidates = random_candidates(&mut stream);
        let facts = Facts {
            layers: if stream.flag() { Layers::ORIGINAL } else { Layers::ALL },
            offline: stream.below(4) == 0,
            sleeping: stream.flag(),
            in_nightwear: stream.flag(),
            hour: stream.below(28) as i32 - 2,
            needs: Needs {
                hunger: stream.pick(&NEEDS),
                sleepiness: stream.pick(&NEEDS),
                restlessness: stream.pick(&NEEDS),
            },
            context_flag: stream.below(4) == 0,
            offers_suppressed: stream.below(4) == 0,
            balance: stream.pick(&[0, 100, 5000]),
            candidate_registry: &candidates,
            chiyo_mimi: stream.pick(&[
                None,
                Some(ChiyoMimiPredicates { is_accessory: true, v2c: true }),
                Some(ChiyoMimiPredicates { is_accessory: true, v2c: false }),
                Some(ChiyoMimiPredicates { is_accessory: false, v2c: true }),
            ]),
            active: &active,
            history,
            ..Facts::at_rest(history)
        };
        let queue_len = [0, 0, 0, 0, 0, 0, 1, 2][stream.below(8)];
        let seed = stream.next() as u32;
        let (mut data, mut code) = (Rng::new(seed), Rng::new(seed));
        let rules = crate::support::rules();
        let from_data = second_supplier(
            rules,
            first_supplier(rules, &facts, queue_len, &mut data, None).unwrap(),
            &facts,
            &mut data,
            None,
        )
        .unwrap();
        let from_code =
            reference::second_supplier(reference::first_supplier(&facts, queue_len, &mut code), &facts, &mut code);
        assert_eq!(from_data, from_code, "case {case}");
        assert_eq!(data.state(), code.state(), "case {case}: generator after `{from_code}`");
        keys.insert(from_code);
    }
    // The sweep reaches every record of both choices and the replacement: a record it never picks is not held to
    // the original.
    let reached: Vec<&str> = keys.into_iter().collect();
    for key in [
        "",
        "resleep",
        "wakeup",
        "sleeping",
        "sleepingmove",
        "halfsleeping",
        "osageChiyo",
        "houchou",
        "sleep",
        "eat",
        "furo",
        "japanet",
        "japanet_ed",
        "kotatsu",
        "papaMakura",
        "punchingBag",
        "bodyBlade",
        "lightSaber",
        "segway",
        "domohornWinkle",
        "bodyVac",
        "bodyVibrator",
        "teleporter",
        "otama",
        "conga",
        "senpuki",
        "milk",
        "iceCream",
        "change",
    ] {
        assert!(reached.contains(&key), "the sweep never picks `{key}`");
    }
}
