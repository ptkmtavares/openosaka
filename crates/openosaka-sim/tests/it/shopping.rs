use crate::support::{synthetic, tables};
use openosaka_sim::{
    items,
    shop::{Shop, ShopInput},
};
use openosaka_testkit::assert_words_close_to_original;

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

/// Live observations of `00426860` at 800x600 (AL per window pixel, x at y=150, y at x=200). The pixel x=357 is not among
/// them: the original read it as a hit through the last bit of its reciprocal estimate, which differs between CPUs; the
/// region is exact here, so 356 hits and 357 misses.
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
        ((357, 150), false),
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

/// 640x480 and 800x600 neighbouring pixels of every edge of the hit region (`x 37..=356, y 37..=276` at 800x600,
/// `x 16..=335, y 16..=255` at 640x480).
#[test]
fn hit_region_edges_match_the_source_at_640_and_800() {
    for (viewport, left, right, top, bottom) in [((640, 480), 16, 335, 16, 255), ((800, 600), 37, 356, 37, 276)] {
        let (mid_x, mid_y) = ((left + right) / 2, (top + bottom) / 2);
        for (px, hit) in [(left - 1, false), (left, true), (right, true), (right + 1, false)] {
            assert_eq!(Shop::hit_test((px, mid_y), viewport), hit, "{viewport:?} x={px}");
        }
        for (py, hit) in [(top - 1, false), (top, true), (bottom, true), (bottom + 1, false)] {
            assert_eq!(Shop::hit_test((mid_x, py), viewport), hit, "{viewport:?} y={py}");
        }
    }
}

/// The clipped window has its own TV places, or its speech-bubble mask cuts the TV. The TV is 320x240 pixels around its root
/// `(-160, 120)`, and its frame and money box reach 20 pixels left and right, 7 above and 70 below. The mask is the disc
/// that fills the square canvas.
#[test]
fn the_whole_tv_is_inside_the_bubble_of_a_clipped_window() {
    use openosaka_sim::shop::open_root;
    for (side, open) in [(640, [15_000.0, 50.0]), (800, [2_400.0, -1_150.0]), (1200, [0.0, 5_050.0])] {
        let viewport = (side, side);
        assert_eq!(open_root(viewport), open, "{viewport:?}");
        let [(left, right), (top, bottom)] = extent(viewport);
        let half = side as i32 / 2;
        // The frame's corners, then those of the narrower money box below it.
        for (x, y) in [(left - 20, top - 7), (right + 20, top - 7), (right + 20, bottom + 10), (left - 20, bottom + 70)]
        {
            let (dx, dy) = (x - half, y - half);
            assert!(dx * dx + dy * dy < half * half, "{viewport:?}: ({x}, {y}) is cut away");
        }
    }
}

/// The pixels of a viewport the region holds along the row and the column through its centre: `(first, last)` of each.
fn extent(viewport: (u32, u32)) -> [(i32, i32); 2] {
    let (cx, cy) = Shop::centre_click(viewport);
    let span = |hit: &dyn Fn(i32) -> bool, around: i32| {
        let (mut first, mut last) = (around, around);
        while hit(first - 1) {
            first -= 1;
        }
        while hit(last + 1) {
            last += 1;
        }
        (first, last)
    };
    [span(&|x| Shop::hit_test((x, cy), viewport), cx), span(&|y| Shop::hit_test((cx, y), viewport), cy)]
}

/// Whatever the window size: the region is 320x240 pixels, holds its centre click, and sits where the TV is drawn
/// (`tv_root`, in `f32`) to within a hundredth of a pixel, clipped windows (640, 800 and 1200 square) included. Widths that
/// are multiples of 160 put the left and right edges on pixel boundaries: the left pixel is in and the right one out, on
/// every CPU.
#[test]
fn hit_region_is_the_drawn_tv_at_any_viewport() {
    use openosaka_sim::shop::tv_root;
    const TOLERANCE: f64 = 0.01;
    for width in [320, 640, 641, 800, 801, 960, 1024, 1200, 1280, 1366, 1600, 1920, 2560, 3840, 7680] {
        for height in [240, 480, 600, 640, 768, 800, 1024, 1080, 1200, 2160] {
            let viewport = (width, height);
            let [(left, right), (top, bottom)] = extent(viewport);
            assert_eq!((right - left + 1, bottom - top + 1), (320, 240), "{viewport:?} size");
            let [root_x, root_y] = tv_root(viewport).map(f64::from);
            let drawn_left = f64::from(width / 2) + root_x / 100.0 - 320.0;
            let drawn_bottom = f64::from(height / 2) - root_y / 100.0;
            assert_eq!(left, (drawn_left - TOLERANCE).ceil() as i32, "{viewport:?} left");
            assert_eq!(bottom, (drawn_bottom + TOLERANCE).floor() as i32, "{viewport:?} bottom");
        }
    }
}

#[test]
fn purchase_applies_receiver_class_side_effects() {
    let store = synthetic::world_store();
    let mut accessory_shop = Shop::new(&store, &tables()).unwrap();
    let mut accessory = items::from_save(&tables(), &[]);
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

    let mut item_shop = Shop::new(&store, &tables()).unwrap();
    let mut item = items::from_save(&tables(), &[]);
    let mut balance = openosaka_sim::Money::new(0);
    item_shop.open("chair", 0, false, balance.get());
    assert_eq!(item_shop.update(16.666666, click, &mut balance, &mut item), openosaka_sim::shop::ShopTick::Active);
    assert!(item.active("chair"));
    assert!(item.candidates.iter().find(|candidate| candidate.key == "chair").unwrap().present);
    assert!(item.scene_gate("chair"));
}

#[test]
fn buying_reduces_the_balance_and_the_display_settles_on_it() {
    let store = synthetic::world_store();
    let mut shop = Shop::new(&store, &tables()).unwrap();
    let mut items = items::from_save(&tables(), &[]);
    let mut balance = openosaka_sim::Money::new(7940);
    let price = 5600;
    shop.open("greenCap", price, false, balance.get());
    let viewport = (640, 480);
    let input = ShopInput { click: Some(Shop::centre_click(viewport)), viewport };
    assert_eq!(shop.update(16.666_666, input, &mut balance, &mut items), openosaka_sim::shop::ShopTick::Active);
    assert_eq!(balance.get(), 7940 - price);
    for _ in 0..200 {
        shop.update(16.666_666, ShopInput::default(), &mut balance, &mut items);
        if shop.view().state == openosaka_sim::shop::ShopStage::Paid {
            // The dial samples the displayed balance before the countdown update.
            shop.update(16.666_666, ShopInput::default(), &mut balance, &mut items);
            let view = shop.view();
            assert_eq!(view.displayed_money, balance.get() as f32);
            assert_eq!(view.dial_targets, [0, 0, 0, 0, 2, 3, 4, 0]);
            return;
        }
    }
    panic!("the money display did not settle on the balance {balance}");
}
