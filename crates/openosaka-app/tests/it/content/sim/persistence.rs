//! Progression snapshots: canonical receiver states and the source save-request boundary
//! (`0045a2f0` after a shop close; `0045a30b..0045a310` suppresses it with `context_flag`).
use crate::support::sim::{Progression, osaka, store, tables};
use openosaka_content::native_save::{encode_native_save, parse_native_save};
use openosaka_content::save::{ItemKey, ProgressView, SavedItem};
use openosaka_sim::layer::Layers;
use openosaka_sim::{
    items::{from_save, validate_native},
    scheduler::INTERVAL_MS,
    shop::ShopInput,
    simulation::{SavedProgress, Simulation, Start},
    world::WorldClock,
};

fn status_of(items: &[SavedItem<'_>], key: &str) -> u32 {
    items.iter().find(|item| item.key == ItemKey::Ansi(key.as_bytes())).unwrap().status
}

/// What a seed-1 `houchou` purchase shows at its later shop close (the source save-request boundary).
struct Close {
    wallet_before: u32,
    calls: u64,
    request: Option<SavedProgress<'static>>,
    after: Option<SavedProgress<'static>>,
}

/// Seed 1 opens the TV shop on `houchou` (price 2850) at update 6350 (`openosaka-sim/tests/it/shopping.rs`); the accepted click
/// buys it and the later close is the request boundary. Steps without a close must carry no request.
fn buy_and_close(progression: &Progression) -> Close {
    let start = Start {
        seed: 1,
        clock: WorldClock::of(tables()),
        date: openosaka_sim::Date::FIXED,
        hirahira: true,
        context_flag: false,
        layers: Layers::ORIGINAL,
    };
    let mut sim = Simulation::new(tables(), store(), osaka(), &[], &progression.view(), start).unwrap();
    let mut wallet_before = None;
    for _ in 0..9000 {
        let click = wallet_before.is_none() && {
            let shop = sim.shop();
            shop.open
                && shop.state == openosaka_sim::shop::ShopStage::Offering
                && shop.candidate.as_ref().is_some_and(|candidate| candidate.key == "houchou")
        };
        if click {
            wallet_before = Some(sim.brain().balance.get());
        }
        let input =
            if click { ShopInput { click: Some((68, 172)), viewport: (640, 480) } } else { ShopInput::default() };
        let calls = sim.save_writer_calls();
        sim.step(INTERVAL_MS, input).unwrap();
        let request = sim.take_save_request();
        if sim.save_writer_calls() == calls {
            assert!(request.is_none(), "no request outside a shop close");
            continue;
        }
        let wallet_before = wallet_before.expect("the close follows the purchase");
        return Close { wallet_before, calls: sim.save_writer_calls(), request, after: sim.saved_progress() };
    }
    panic!("the shop never closed");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn shop_close_captures_the_purchase_once_at_the_source_boundary() {
    let close = buy_and_close(&Progression::reference());
    assert_eq!(close.calls, 1);
    let request = close.request.expect("a close requests a save");
    assert_eq!(request.balance, close.wallet_before - 2850);
    assert_eq!(status_of(&request.items, "houchou"), 1);
    validate_native(tables(), &request.items).unwrap();
    // The graceful-shutdown snapshot is the same state until something later changes it.
    assert_eq!(close.after.as_ref(), Some(&request));
}

/// A preserved unknown (mod) item survives the runtime's native save path: load -> shop-close save request ->
/// native image (`all_items`, as `openosaka-runtime` writes it) -> reload.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn unknown_mod_item_survives_a_shop_close_save_and_reload() {
    let close = buy_and_close(&Progression::reference().with_unknown(b"futureModDress", 2));
    let request = close.request.expect("a close requests a save");
    assert_eq!(request.unknown, vec![("futureModDress".to_owned(), 2)]);
    let items = request.all_items();
    let image = encode_native_save(&ProgressView {
        camera_words: [0x4496_0000, 0, 0, 0],
        balance: request.balance,
        items: &items,
        counters: &[],
    })
    .unwrap();
    let parsed = parse_native_save(&image).unwrap();
    validate_native(tables(), &parsed.items).unwrap();
    assert_eq!(status_of(&parsed.items, "futureModDress"), 2);
    assert_eq!(status_of(&parsed.items, "houchou"), 1);
    let reloaded = from_save(tables(), &parsed.items);
    assert_eq!(reloaded.unknown_saved, vec![("futureModDress".to_owned(), 2)]);
    // The graceful-shutdown snapshot keeps it too.
    assert_eq!(close.after.expect("shutdown snapshot").unknown, request.unknown);
}
