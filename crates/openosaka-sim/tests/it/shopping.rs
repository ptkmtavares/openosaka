use crate::support::synthetic;
use openosaka_sim::{
    items,
    shop::{Shop, ShopInput},
};
use openosaka_testkit::assert_words_close_to_original;

/// The pixel whose click is decided by the last bits of the live TV root: at 800x600 the root is within two units in
/// the last place of `-4300.0`, and pixel 357 is `-4300.0` from it. The original's words leave the root closer to zero
/// than `-4300.0` (357 hits); the exact reciprocal gives exactly `-4300.0` (357 misses).
const EDGE_PIXEL: ((u32, u32), i32) = ((800, 600), 357);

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
/// `0040372a`), not the open writer's `-4300.0`; the region's right edge is 357 or 356 (`EDGE_PIXEL`), so 357 is not
/// asserted, and 356 hits and 358 misses.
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
    let words = |viewport| tv_root(viewport).map(f32::to_bits);
    assert_words_close_to_original(&words((800, 600)), &[0xc586_5ffe, 2350.0f32.to_bits()], "tv_root 800x600");
    assert_words_close_to_original(&words((1280, 1024))[..1], &[0xc6ab_dffc], "tv_root 1280x1024");
    let roots = ShopRoots::new((800, 600));
    assert_eq!(roots.tv(0), open_root((800, 600)));
    assert_eq!(roots.tv(1), tv_root((800, 600)));
}

/// 640x480 and 800x600 neighbouring pixels of every edge of the hit region (`x 37..=357, y 37..=276` at
/// 800x600, `x 16..=335, y 16..=255` at 640x480), tolerance-free except the pixel of `EDGE_PIXEL`.
#[test]
fn hit_region_edges_match_the_source_at_640_and_800() {
    for (viewport, left, right, top, bottom) in [((640, 480), 16, 335, 16, 255), ((800, 600), 37, 357, 37, 276)] {
        let (mid_x, mid_y) = ((left + right) / 2, (top + bottom) / 2);
        for (px, hit) in [(left - 1, false), (left, true), (right, true), (right + 1, false)] {
            if (viewport, px) != EDGE_PIXEL {
                assert_eq!(Shop::hit_test((px, mid_y), viewport), hit, "{viewport:?} x={px}");
            }
        }
        for (py, hit) in [(top - 1, false), (top, true), (bottom, true), (bottom + 1, false)] {
            assert_eq!(Shop::hit_test((mid_x, py), viewport), hit, "{viewport:?} y={py}");
        }
    }
}

#[test]
fn purchase_applies_receiver_class_side_effects() {
    let store = synthetic::world_store();
    let mut accessory_shop = Shop::new(&store).unwrap();
    let mut accessory = items::from_save(&[]);
    accessory.set_worn("greenCap", true);
    let mut balance = openosaka_sim::Money::new(7940);
    accessory_shop.open("greenCap", 5600, false, balance.get());
    let click = ShopInput { click: Some((68, 172)), viewport: (640, 480) };
    assert!(
        accessory_shop.update(16.666666, click, &mut balance, &mut accessory) == openosaka_sim::shop::ShopTick::Active
    );
    assert_eq!(balance.get(), 2340);
    assert!(accessory.active("greenCap"));
    assert!(!accessory.is_worn("greenCap"));

    let mut item_shop = Shop::new(&store).unwrap();
    let mut item = items::from_save(&[]);
    let mut balance = openosaka_sim::Money::new(0);
    item_shop.open("chair", 0, false, balance.get());
    assert!(item_shop.update(16.666666, click, &mut balance, &mut item) == openosaka_sim::shop::ShopTick::Active);
    assert!(item.active("chair"));
    assert!(item.candidates.iter().find(|candidate| candidate.key == "chair").unwrap().present);
    assert!(item.scene_gate("chair"));
}

#[test]
fn buying_reduces_the_balance_and_the_display_settles_on_it() {
    let store = synthetic::world_store();
    let mut shop = Shop::new(&store).unwrap();
    let mut items = items::from_save(&[]);
    let mut balance = openosaka_sim::Money::new(7940);
    let price = 5600;
    shop.open("greenCap", price, false, balance.get());
    let viewport = (640, 480);
    let input = ShopInput { click: Some(Shop::centre_click(viewport)), viewport };
    assert!(shop.update(16.666_666, input, &mut balance, &mut items) == openosaka_sim::shop::ShopTick::Active);
    assert_eq!(balance.get(), 7940 - price);
    for _ in 0..200 {
        shop.update(16.666_666, ShopInput::default(), &mut balance, &mut items);
        let view = shop.view();
        if view.displayed_money == balance.get() as f32
            && view.dial_targets.iter().fold(0u32, |number, digit| number * 10 + u32::from(*digit)) == balance.get()
        {
            return;
        }
    }
    panic!("the money display did not settle on the balance {balance}");
}
