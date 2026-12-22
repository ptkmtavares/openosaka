//! An item no receiver knows (one a removed mod left behind) survives the native save codec.
use openosaka_content::native_save::{encode_native_save, parse_native_save};
use openosaka_content::save::{ItemKey, ProgressView, SavedItem};
use openosaka_sim::items::{from_save, validate_native};

use crate::support::sim::tables;

#[test]
fn unknown_mod_items_survive_the_native_codec() {
    let input = [
        SavedItem { key: ItemKey::Ansi(b"futureModDress"), status: 2 },
        SavedItem { key: ItemKey::Ansi(b"houchou"), status: 1 },
    ];
    let state = from_save(tables(), &input);
    let saved = state.saved_items();
    let view = ProgressView { camera_words: [0x3f80_0000, 0, 0, 0], balance: 7940, items: &saved, counters: &[] };
    let encoded = encode_native_save(&view).unwrap();
    let parsed = parse_native_save(&encoded).unwrap();
    validate_native(tables(), &parsed.items).unwrap();
    let reloaded = from_save(tables(), &parsed.items);
    assert!(reloaded.active("houchou"));
    assert_eq!(reloaded.unknown_saved, vec![("futureModDress".to_owned(), 2)]);
    assert_eq!(reloaded.saved_items(), saved);
}
