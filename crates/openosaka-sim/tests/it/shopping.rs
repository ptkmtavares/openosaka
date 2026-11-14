use crate::common::{reverse_json, store};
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
    let mut shop = Shop::new(store()).unwrap();
    let mut items = items::from_save(&[]);
    let mut balance = 7940;
    shop.open(key, price, false, balance);
    let initial = shop.view();
    assert!(initial.open);
    assert_eq!(initial.state, 0);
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
        let al = shop.update(row.dt, input, &mut balance, &mut items);
        let view = shop.view();
        assert_eq!(captured["n"].as_u64(), Some(row.index), "{run} captured index");
        assert_eq!(captured["al"].as_u64(), Some(al as u64), "{run} captured AL at {}", row.index);
        assert_eq!(al, row.al, "{run} AL at update {}", row.index);
        assert_eq!(view.open, row.al, "{run} open at update {}", row.index);
        assert_eq!(balance, row.balance, "{run} balance at update {}", row.index);
        assert_eq!(captured["balance"].as_u64(), Some(u64::from(balance)));
        assert_eq!(view.state, row.state, "{run} state at update {}", row.index);
        assert_eq!(captured["shop_state_1c"].as_i64(), Some(i64::from(view.state)));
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

#[test]
fn hit_test_matches_the_captured_640x480_client_pixels() {
    assert!(Shop::hit_test((68, 172), (640, 480)));
    assert!(!Shop::hit_test((400, 420), (640, 480)));
    // Closed-form edges: x 16..=335, y 16..=255.
    assert!(Shop::hit_test((16, 16), (640, 480)));
    assert!(!Shop::hit_test((15, 16), (640, 480)));
    assert!(Shop::hit_test((335, 255), (640, 480)));
    assert!(!Shop::hit_test((336, 255), (640, 480)));
    assert!(!Shop::hit_test((335, 256), (640, 480)));
    assert!(!Shop::hit_test((335, 15), (640, 480)));
}

/// Live observations of `00426860` at 800x600 (AL per window pixel, x at y=150,
/// y at x=200). The x=357 hit is the root word the original reads (`0xc5865ffe`, written by the setter capture at
/// `0040372a`), not the open writer's `-4300.0`; the hit region is the live root, so 357 hits and 358 misses.
#[test]
fn hit_test_matches_the_captured_800x600_scan() {
    let viewport = (800, 600);
    let observed = [
        ((19, 150), false),
        ((20, 150), false),
        ((36, 150), false),
        ((37, 150), true),
        ((38, 37), true),
        ((38, 150), true),
        ((95, 150), true),
        ((96, 76), true),
        ((96, 150), true),
        ((116, 150), true),
        ((117, 150), true),
        ((200, 18), false),
        ((200, 19), false),
        ((200, 36), false),
        ((200, 37), true),
        ((200, 75), true),
        ((200, 76), true),
        ((200, 150), true),
        ((200, 276), true),
        ((200, 277), false),
        ((200, 315), false),
        ((200, 316), false),
        ((200, 318), false),
        ((200, 319), false),
        ((355, 150), true),
        ((356, 150), true),
        ((357, 150), true),
        ((358, 150), false),
        ((359, 150), false),
        ((400, 300), false),
        ((415, 150), false),
        ((415, 315), false),
        ((416, 150), false),
        ((419, 150), false),
        ((420, 150), false),
    ];
    for ((x, y), hit) in observed {
        assert_eq!(Shop::hit_test((x, y), viewport), hit, "800x600 pixel ({x}, {y})");
    }
}

/// Open writer `004259c1` (f32 per operation) versus the live node root at the end of a shop call. Both clip
/// controllers (`S+8c`, `S+90`) run their setter capture on the then-current root, in that order, and each call's
/// clip update rewrites the root with its own object position. Source words from live scans:
/// 800x600 open `-4300.0` -> `0xc5865ffe` after both; 1280x1024
/// open `-22000.0` -> `0xc6abdffe` after `S+8c`, `0xc6abdffc` after `S+90`; 640x480 stays an exact `1600.0`.
#[test]
fn live_tv_root_is_the_setter_capture_chain_of_the_open_root() {
    use openosaka_sim::shop::{ShopRoots, open_root, tv_root};
    assert_eq!(open_root((640, 480)), [1600.0, -1550.0]);
    assert_eq!(open_root((800, 600)), [-4300.0, 2350.0]);
    assert_eq!(open_root((1280, 1024))[0], -22000.0);
    assert_eq!(tv_root((640, 480)).map(f32::to_bits), [1600.0f32.to_bits(), (-1550.0f32).to_bits()]);
    assert_eq!(tv_root((800, 600)).map(f32::to_bits), [0xc586_5ffe, 2350.0f32.to_bits()]);
    assert_eq!(tv_root((1280, 1024))[0].to_bits(), 0xc6ab_dffc);
    let roots = ShopRoots::new((800, 600));
    assert_eq!(roots.tv(0), open_root((800, 600)));
    assert_eq!(roots.tv(1), tv_root((800, 600)));
}

/// 640x480 and 800x600 neighbouring pixels of every edge of the hit region (`x 37..=357, y 37..=276` at
/// 800x600, `x 16..=335, y 16..=255` at 640x480), tolerance-free.
#[test]
fn hit_region_edges_match_the_source_at_640_and_800() {
    for (viewport, left, right, top, bottom) in [((640, 480), 16, 335, 16, 255), ((800, 600), 37, 357, 37, 276)] {
        let (mid_x, mid_y) = ((left + right) / 2, (top + bottom) / 2);
        for (px, hit) in [(left - 1, false), (left, true), (right, true), (right + 1, false)] {
            assert_eq!(Shop::hit_test((px, mid_y), viewport), hit, "{viewport:?} x={px}");
        }
        for (py, hit) in [(top - 1, false), (top, true), (bottom, true), (bottom + 1, false)] {
            assert_eq!(Shop::hit_test((mid_x, py), viewport), hit, "{viewport:?} y={py}");
        }
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn purchase_applies_receiver_class_side_effects() {
    let mut accessory_shop = Shop::new(store()).unwrap();
    let mut accessory = items::from_save(&[]);
    accessory.set_worn("greenCap", true);
    let mut balance = 7940;
    accessory_shop.open("greenCap", 5600, false, balance);
    let click = ShopInput { click: Some((68, 172)), viewport: (640, 480) };
    assert!(accessory_shop.update(16.666666, click, &mut balance, &mut accessory));
    assert_eq!(balance, 2340);
    assert!(accessory.active("greenCap"));
    assert!(!accessory.is_worn("greenCap"));

    let mut item_shop = Shop::new(store()).unwrap();
    let mut item = items::from_save(&[]);
    let mut balance = 0;
    item_shop.open("chair", 0, false, balance);
    assert!(item_shop.update(16.666666, click, &mut balance, &mut item));
    assert!(item.active("chair"));
    assert!(item.candidates.iter().find(|candidate| candidate.key == "chair").unwrap().v20);
    assert!(item.scene_gate("chair"));
}

/// The live frame labels end four-callback batches: frame 20 pairs with update 17, and frame 32 with update 29.
/// Compare the controller outputs at those pass starts rather than encoding a native presentation delay.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_REVERSE)"]
fn dial_positions_match_pre_countdown_input_and_captured_matrix() {
    let mut shop = Shop::new(store()).unwrap();
    let mut items = items::from_save(&[]);
    let mut balance = 7940;
    shop.open("lightSaber", 7800, false, balance);
    let capture = reverse_json("shop-draws-live");
    let wheel_samples =
        capture["money_dial"]["submission_lag_search_controlled_06"]["wheel3_at_best_lag"].as_array().unwrap();

    for update in 1..=29 {
        let input = if update == 17 {
            ShopInput { click: Some((68, 172)), viewport: (640, 480) }
        } else {
            ShopInput::default()
        };
        assert!(shop.update(16.666666, input, &mut balance, &mut items));
        let view = shop.view();
        if update == 17 {
            assert_eq!(view.displayed_money, 7702.505);
            assert_eq!(balance, 140);
            assert_eq!(view.dial_positions[3], 7.0);
            let wheel = wheel_samples.iter().find(|row| row["update"] == 20).unwrap();
            assert_eq!(wheel["controller_update"], 17);
            assert_eq!(wheel["controller_value"], 7.0);
            assert_eq!(wheel["controller_rate"], 1000.0);
            assert_eq!(wheel["angle_digits"], 6.99999983);
        } else if update == 29 {
            assert_eq!(view.dial_positions[3], 5.2499948);
            let wheel = wheel_samples.iter().find(|row| row["update"] == 32).unwrap();
            assert_eq!(wheel["controller_update"], 29);
            assert_eq!(wheel["controller_value"], 5.0);
            assert_eq!(wheel["controller_rate"], 50.0);
            assert_eq!(wheel["angle_digits"], 5.24999454);
        }
    }
}
