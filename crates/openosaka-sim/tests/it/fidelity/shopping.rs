//! Comparisons of shop updates with captured original traces.
use super::support::reverse_json;
use crate::support::imported::store;
use openosaka_sim::{
    items,
    shop::{Shop, ShopInput},
};
use openosaka_testkit::runtime;
use serde_json::Value;
use std::io::{BufRead, BufReader};
struct OracleUpdate {
    index: u64,
    al: bool,
    dt: f32,
    balance: u32,
    state: i32,
    timer: f32,
    display: f32,
    status: Option<bool>,
}

fn oracle(run: &str) -> Vec<OracleUpdate> {
    let path = runtime().join(format!("shopping-live-20261010-01/extract/{run}-updates.tsv"));
    let mut updates: Vec<_> = std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .skip(1)
        .map(|line| {
            let fields: Vec<_> = line.split('\t').collect();
            OracleUpdate {
                index: fields[1].parse().unwrap(),
                al: fields[2] == "1",
                dt: fields[3].parse().unwrap(),
                balance: fields[5].parse().unwrap(),
                state: fields[6].parse().unwrap(),
                timer: fields[7].parse().unwrap(),
                display: fields[8].parse().unwrap(),
                status: (fields[10] != "None").then(|| fields[10] == "1"),
            }
        })
        .collect();
    if let Some(close) = updates.iter().position(|update| !update.al) {
        updates.truncate(close + 1);
    }
    updates
}
fn oracle_json(run: &str) -> Value {
    let path = runtime().join(format!("shopping-live-20261010-01/extract/{run}.json"));
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}
fn oracle_timer_words(run: &str) -> Vec<u32> {
    let path = runtime().join(format!("shopping-live-20261010-01/runs/{run}/events.jsonl"));
    let mut words = Vec::new();
    for line in BufReader::new(std::fs::File::open(path).unwrap()).lines() {
        let event: Value = serde_json::from_str(&line.unwrap()).unwrap();
        if event["kind"] != "shop_update" {
            continue;
        }
        words.push(event["shop_words"][5].as_u64().unwrap() as u32);
        if event["al"].as_u64() == Some(0) {
            break;
        }
    }
    words
}

fn assert_trace(run: &str, key: &'static str, price: u32, click_at: Option<u64>, updates: u64) {
    let mut shop = Shop::new(store(), &crate::support::tables()).unwrap();
    let mut items = items::from_save(&crate::support::tables(), &[]);
    let mut balance = openosaka_sim::Money::new(7940);
    shop.open(key, price, false, balance.get());
    let initial = shop.view();
    assert!(initial.open);
    assert_eq!(initial.state, openosaka_sim::shop::ShopStage::Offering);
    assert_eq!(initial.displayed_money, 7940.0);
    assert_eq!(initial.dial_targets, [0, 0, 0, 0, 7, 9, 4, 0]);
    let candidate = initial.candidate.unwrap();
    assert_eq!(candidate.key, key);
    assert_eq!(candidate.price, price);

    let rows = oracle(run);
    assert_eq!(rows.len(), updates as usize);
    let capture = oracle_json(run);
    let captured_updates = capture["updates"].as_array().unwrap();
    assert!(captured_updates.len() >= rows.len());
    let timer_words = oracle_timer_words(run);
    assert_eq!(timer_words.len(), rows.len());

    for (index, row) in rows.into_iter().enumerate() {
        assert_eq!(row.index, index as u64 + 1, "{run} oracle update index");
        let captured = &captured_updates[index];
        let input = if Some(row.index) == click_at {
            // Captured 640x480 client pixel of the visible "Click me to Buy" sign.
            ShopInput { click: Some((68, 172)), viewport: (640, 480) }
        } else {
            ShopInput::default()
        };
        let al = shop.update(row.dt, input, &mut balance, &mut items) == openosaka_sim::shop::ShopTick::Active;
        let view = shop.view();
        assert_eq!(captured["n"].as_u64(), Some(row.index), "{run} captured index");
        assert_eq!(captured["al"].as_u64(), Some(al as u64), "{run} captured AL at {}", row.index);
        assert_eq!(al, row.al, "{run} AL at update {}", row.index);
        assert_eq!(view.open, row.al, "{run} open at update {}", row.index);
        assert_eq!(balance.get(), row.balance, "{run} balance at update {}", row.index);
        assert_eq!(captured["balance"].as_u64(), Some(u64::from(balance.get())));
        assert_eq!(view.state as i32, row.state, "{run} state at update {}", row.index);
        assert_eq!(captured["shop_state_1c"].as_i64(), Some(i64::from(view.state as i32)));
        assert_eq!(view.timer_ms.to_bits(), timer_words[index], "{run} raw S+14 word at update {}", row.index);
        assert_eq!(format!("{:.3}", view.timer_ms), format!("{:.3}", row.timer), "{run} S+14 at update {}", row.index);
        assert_eq!(
            u64::from(view.displayed_money.to_bits()),
            captured["shop_plus20_dword"].as_u64().unwrap(),
            "{run} S+20 word at update {}",
            row.index
        );
        assert_eq!(
            format!("{:.3}", view.displayed_money),
            format!("{:.3}", row.display),
            "{run} S+20 at update {}",
            row.index
        );
        if row.index == 2 {
            assert_eq!(captured["price_plus04"].as_u64(), Some(u64::from(price)));
        }
        if let Some(status) = row.status {
            assert_eq!(items.active(key), status, "{run} receiver status at update {}", row.index);
            assert_eq!(captured["plus28"].as_u64(), Some(status as u64));
        }
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn timeout_matches_extracted_live_updates() {
    // Live receiver key is not mapped; this registry candidate matches the captured 5800 price.
    assert_trace("timeout-02", "maidCap", 5800, None, 2119);
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn purchase_matches_extracted_live_updates() {
    // Live receiver key is not mapped; this registry candidate matches the captured 5600 price.
    assert_trace("purchase-01", "greenCap", 5600, Some(168), 312);
}
/// The live frame labels end four-callback batches: frame 20 pairs with update 17, and frame 32 with update 29.
/// Compare the controller outputs at those pass starts rather than encoding a native presentation delay.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_REVERSE)"]
fn dial_positions_match_pre_countdown_input_and_captured_matrix() {
    let mut shop = Shop::new(store(), &crate::support::tables()).unwrap();
    let mut items = items::from_save(&crate::support::tables(), &[]);
    let mut balance = openosaka_sim::Money::new(7940);
    shop.open("lightSaber", 7800, false, balance.get());
    let capture = reverse_json("shop-draws-live");
    let wheel_samples =
        capture["money_dial"]["submission_lag_search_controlled_06"]["wheel3_at_best_lag"].as_array().unwrap();

    for update in 1..=29 {
        let input = if update == 17 {
            ShopInput { click: Some((68, 172)), viewport: (640, 480) }
        } else {
            ShopInput::default()
        };
        assert_eq!(shop.update(16.666666, input, &mut balance, &mut items), openosaka_sim::shop::ShopTick::Active);
        let view = shop.view();
        if update == 17 {
            assert_eq!(balance.get(), 140);
            let wheel = wheel_samples.iter().find(|row| row["update"] == 20).unwrap();
            assert_eq!(wheel["controller_update"], 17);
            assert_eq!(wheel["controller_value"], 7.0);
            assert_eq!(wheel["controller_rate"], 1000.0);
            assert!((f64::from(view.dial_positions[3]) - wheel["angle_digits"].as_f64().unwrap()).abs() < 0.00001);
        } else if update == 29 {
            let wheel = wheel_samples.iter().find(|row| row["update"] == 32).unwrap();
            assert_eq!(wheel["controller_update"], 29);
            assert_eq!(wheel["controller_value"], 5.0);
            assert_eq!(wheel["controller_rate"], 50.0);
            assert!((f64::from(view.dial_positions[3]) - wheel["angle_digits"].as_f64().unwrap()).abs() < 0.00001);
        }
    }
}
