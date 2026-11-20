use openosaka_sim::Rng;
use openosaka_sim::supplier::{
    ChiyoMimiPredicates, History, Needs, RegistryCandidate, SupplierInputs, first_supplier, second_supplier,
};

fn inactive(_: &str) -> bool {
    false
}
static INACTIVE: fn(&str) -> bool = inactive;

fn inputs<'a>(active: &'a dyn Fn(&str) -> bool, history: &'a History) -> SupplierInputs<'a> {
    SupplierInputs {
        needs: Needs::default(),
        hour: 0,
        sleeping: false,
        queue_len: 0,
        context_flag: true,
        offers_suppressed: false,
        active,
        history,
        balance: 0,
        candidate_registry: &[],
        chiyo_mimi: None,
    }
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
    assert_eq!(first_supplier(&input, &mut low), "resleep");
    assert_eq!(low.state(), 0x0026_9ec3);

    // A top draw selects the later, heavier wakeup entry.
    let mut high = Rng::new(0x701b_f641); // first draw 32767
    assert_eq!(first_supplier(&input, &mut high), "wakeup");

    // H=11 is still in the wake branch but no longer adds resleep.
    input.hour = 11;
    let mut low = Rng::new(0);
    assert_eq!(first_supplier(&input, &mut low), "wakeup");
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
        assert_eq!(first_supplier(&input, &mut rng), expected);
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

    // With G(houchou)=1, weight 40 selects houchou; the old 1.5 multiplier would not.
    let mut rng = Rng::new(0xba60_f641); // first draw 30000
    assert_eq!(first_supplier(&input, &mut rng), "houchou");
}

#[test]
fn singleton_queue_guard_preserves_rng_draw_order() {
    let history = History::default();
    let mut input = inputs(&INACTIVE, &history);
    input.queue_len = 2;
    let mut multiple = Rng::new(0);
    assert_eq!(first_supplier(&input, &mut multiple), "");
    assert_eq!(multiple.state(), 0);

    input.queue_len = 1;
    let mut guarded = Rng::new(0); // normalized draw is below 0.8
    assert_eq!(first_supplier(&input, &mut guarded), "");
    assert_eq!(guarded.state(), 0x0026_9ec3);

    // A permitted singleton consumes its guard draw and the final weighted draw.
    let mut permitted = Rng::new(0x701b_f641); // first draw 32767
    let mut expected = Rng::new(0x701b_f641);
    expected.next_u15();
    expected.next_u15();
    assert_eq!(first_supplier(&input, &mut permitted), "");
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
    }];
    let mut input = inputs(&INACTIVE, &history);
    input.hour = 21;
    input.context_flag = false;
    input.candidate_registry = &candidate_registry;

    // The +0c sole-secondary resolution is draw-free; only final selection advances RNG.
    let mut rng = Rng::new(0);
    assert_eq!(first_supplier(&input, &mut rng), "japanet_ed");
    assert_eq!(rng.state(), 0x0026_9ec3);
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
    assert_eq!(first_supplier(&input, &mut rng), "");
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
    assert_eq!(first_supplier(&input, &mut rng), "");
    assert_eq!(rng.state(), expected.state());
}

#[test]
fn second_supplier_replacements_consume_one_singleton_draw() {
    let mut rng = Rng::new(42);
    assert_eq!(second_supplier("", 0, false, &mut rng), "");
    assert_eq!(rng.state(), 42);

    let mut expected = Rng::new(42);
    expected.next_u15();
    assert_eq!(second_supplier("eat", 9, true, &mut rng), "change");
    assert_eq!(rng.state(), expected.state());

    // The upper hour bound is exclusive and an unchanged command consumes no RNG.
    assert_eq!(second_supplier("eat", 15, true, &mut rng), "eat");
    assert_eq!(rng.state(), expected.state());

    assert_eq!(second_supplier("sleep", -1, false, &mut rng), "change");
    expected.next_u15();
    assert_eq!(rng.state(), expected.state());
}
