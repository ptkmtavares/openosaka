//! The shop overlay the world builds from the shop's state (tier 2: real content).

use openosaka_sim::shop::{Shop, ShopInput, ShopRoots};

use super::*;
use crate::world::autonomous::shop_overlay;

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn shop_update_conversion_uses_current_presentation() {
    let source = shop_source();
    let mut shop = Shop::new(source).unwrap();
    let mut items = openosaka_sim::items::from_save(&[]);
    let mut balance = 7940;
    shop.open("greenCap", 5600, false, balance);
    for _ in 0..8 {
        assert!(shop.update(16.666666, ShopInput::default(), &mut balance, &mut items));
    }
    let view = shop.view();
    let overlay = shop_overlay(view, &items, (640, 480), &ShopRoots::new((640, 480))).unwrap();
    assert_eq!(overlay.tv_query, 7.0);
    assert_eq!(overlay.spin, 0.07999999);
    assert_eq!(overlay.dial_positions, view.dial_positions);
}

/// Autobuy can only buy while the offer is still waiting for a click (`state == 0`): the default windup
/// must end before the TV clip does, or the offer closes unbought.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn default_autobuy_windup_ends_before_the_normal_offer_clip_does() {
    let source = shop_source();
    let mut shop = Shop::new(source).unwrap();
    let mut items = openosaka_sim::items::from_save(&[]);
    let mut balance = 7940;
    shop.open("greenCap", 5600, false, balance);
    while shop.view().state == 0 {
        assert!(shop.update(openosaka_sim::scheduler::INTERVAL_MS, ShopInput::default(), &mut balance, &mut items));
    }
    let waited = shop.view().updates;
    let windup = (openosaka_config::Settings::default().autobuy_windup_ms as f32
        / openosaka_sim::scheduler::INTERVAL_MS)
        .ceil() as u32;
    println!("normal offer clip: {waited} updates, default windup {windup}");
    assert!(windup < waited);
}

/// Shop open -> live-root chronology at 800x600 (`root-x87` scan800-01, `shop-root-writer-01` brackets): the open
/// frame draws with the open writer's root `-4300.0`; the clip setter changes the root word to `0xc5865ffe`
/// inside the first shop call, after that call's balloon vertex stores (`00425b2d`), so the first update's
/// balloon still reads `-4300.0` while its draw root is live; every later call reads the live root.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn shop_overlay_roots_follow_the_first_pass_chronology() {
    let source = shop_source();
    let mut shop = Shop::new(source).unwrap();
    let mut items = openosaka_sim::items::from_save(&[]);
    let mut balance = 7940;
    shop.open("greenCap", 5600, false, balance);
    let viewport = (800, 600);
    let bits = |root: [f32; 2]| root.map(f32::to_bits);
    let open_words = [(-4300.0f32).to_bits(), 2350.0f32.to_bits()];
    let live_words = [0xc586_5ffe, 2350.0f32.to_bits()];
    let roots = ShopRoots::new(viewport);
    let open_frame = shop_overlay(shop.view(), &items, viewport, &roots).unwrap();
    assert_eq!(open_frame.updates, 0);
    assert_eq!((bits(open_frame.tv_root), bits(open_frame.balloon_root)), (open_words, open_words));
    assert!(shop.update(16.666666, ShopInput::default(), &mut balance, &mut items));
    let first = shop_overlay(shop.view(), &items, viewport, &roots).unwrap();
    assert_eq!(first.updates, 1);
    assert_eq!((bits(first.tv_root), bits(first.balloon_root)), (live_words, open_words));
    assert!(shop.update(16.666666, ShopInput::default(), &mut balance, &mut items));
    let second = shop_overlay(shop.view(), &items, viewport, &roots).unwrap();
    assert_eq!((bits(second.tv_root), bits(second.balloon_root)), (live_words, live_words));
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn ending_offer_variant_reaches_the_shop_overlay() {
    let source = shop_source();
    let mut shop = Shop::new(source).unwrap();
    let mut items = openosaka_sim::items::from_save(&[]);
    let mut balance = 7940;
    shop.open("ending", 0, true, balance);
    assert!(shop.update(16.666666, ShopInput::default(), &mut balance, &mut items));
    let overlay = shop_overlay(shop.view(), &items, (640, 480), &ShopRoots::new((640, 480))).unwrap();
    assert!(overlay.ending_offer);
    assert_eq!(overlay.updates, 1);
}
