use openosaka_content::save::{ItemKey, SavedItem};
use openosaka_sim::{Rng, choose_startup_clothing as choose};

use crate::support::tables;

fn choose_startup_clothing(items: &[SavedItem<'_>], hirahira: bool, rng: &mut Rng) -> &'static str {
    choose(&tables(), items, hirahira, rng)
}

#[test]
fn source_mode_filter_and_order_select_original_startup_clothing() {
    let items = ["swimNoSholder2", "clothDefault", "pajamaOrange", "clothPink", "clothTrainingA"]
        .map(|name| SavedItem { key: ItemKey::Ansi(name.as_bytes()), status: 1 });
    let mut on = Rng::new(1_791_470_144);
    assert_eq!(choose_startup_clothing(&items, true, &mut on), "clothPink");
    assert_eq!(on.state(), 3_351_814_147);
    let mut off = Rng::new(1_791_470_144);
    assert_eq!(choose_startup_clothing(&items, false, &mut off), "clothDefault");
    assert_eq!(off.state(), 3_351_814_147);
}

#[test]
fn inactive_status_fallback_and_latest_duplicate_do_not_consume_rng() {
    let mut rng = Rng::new(123);
    let items = [SavedItem { key: ItemKey::Ansi(b"clothPink"), status: 2 }];
    assert_eq!(choose_startup_clothing(&items, true, &mut rng), "clothDefault");
    assert_eq!(rng.state(), 123);
    let duplicate = [
        SavedItem { key: ItemKey::Ansi(b"clothPink"), status: 1 },
        SavedItem { key: ItemKey::Ansi(b"clothPink"), status: 0 },
    ];
    assert_eq!(choose_startup_clothing(&duplicate, true, &mut rng), "clothDefault");
    assert_eq!(rng.state(), 123);
    let default = [SavedItem { key: ItemKey::Ansi(b"clothDefault"), status: 1 }];
    assert_eq!(choose_startup_clothing(&default, true, &mut rng), "clothDefault");
    assert_eq!(rng.state(), 123);
}

#[test]
fn unproven_utf16_keys_never_select_clothing() {
    let mut rng = Rng::new(123);
    let utf16: Vec<u8> = "clothPink".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let items = [
        SavedItem { key: ItemKey::Ansi(b"notOriginalClothing"), status: 1 },
        SavedItem { key: ItemKey::Utf16Le(&utf16), status: 1 },
    ];
    assert_eq!(choose_startup_clothing(&items, true, &mut rng), "clothDefault");
    assert_eq!(rng.state(), 123, "an empty eligible set draws nothing");
}

#[test]
fn archive_key_lookup_stops_at_first_nul_like_original_c_string() {
    let items = [SavedItem { key: ItemKey::Ansi(b"clothPink\0ignored"), status: 1 }];
    let mut rng = Rng::new(123);
    assert_eq!(choose_startup_clothing(&items, true, &mut rng), "clothPink");
}
