//! Progression snapshots: canonical receiver states and the native validation rules, from synthetic states.
use openosaka_content::save::{ItemKey, SavedItem};
use openosaka_sim::items::ItemsError;
use openosaka_sim::simulation::Items;

use crate::support::tables;

fn from_save(items: &[SavedItem<'_>]) -> Items<'static> {
    openosaka_sim::items::from_save(&tables(), items)
}

fn validate_native(items: &[SavedItem<'_>]) -> Result<(), ItemsError> {
    openosaka_sim::items::validate_native(&tables(), items)
}

fn saved(key: &'static [u8], status: u32) -> SavedItem<'static> {
    SavedItem { key: ItemKey::Ansi(key), status }
}

fn status_of(items: &[SavedItem<'_>], key: &str) -> u32 {
    items.iter().find(|item| item.key == ItemKey::Ansi(key.as_bytes())).unwrap().status
}

#[test]
fn canonical_states_keep_the_source_distinction_between_owned_and_second_flag() {
    // `chair`/`houchou` are `004e550c` receivers: status 2 is "+29 set, +28 clear". `haibane` (accessory) and
    // `clothPink` (clothing) have no independent +20: a raw 2 reads as not owned.
    let state = from_save(&[
        saved(b"chair", 2),
        saved(b"houchou", 1),
        saved(b"haibane", 2),
        saved(b"clothPink", 1),
        saved(b"door", 0),
    ]);
    let items = state.saved_items();
    assert_eq!(items.len(), tables().receivers().len());
    assert_eq!(status_of(&items, "chair"), 2);
    assert_eq!(status_of(&items, "houchou"), 1);
    assert_eq!(status_of(&items, "haibane"), 0);
    assert_eq!(status_of(&items, "clothPink"), 1);
    assert_eq!(status_of(&items, "door"), 0);
    // Constructor-owned receivers start with `vt+14(1)`, which on `004e550c` also sets +29: status 1 without a record.
    assert_eq!(status_of(&items, "tv"), 1);
    assert_eq!(status_of(&items, "clothDefault"), 1);
    validate_native(&items).unwrap();
    // Reloading the canonical states reproduces them exactly.
    let reloaded = from_save(&items);
    assert_eq!(reloaded.saved_items(), items);
}

#[test]
fn native_validation_requires_every_receiver_once_with_a_class_valid_status() {
    let tables = tables();
    let receivers = || tables.receivers();
    let empty = from_save(&[]);
    let all = empty.saved_items();
    assert_eq!(all.len(), receivers().len());
    assert_eq!(validate_native(&all[1..]), Err(ItemsError::Missing { key: receivers()[0].0.into() }));
    let mut duplicate = empty.saved_items();
    duplicate[1] = saved(receivers()[0].0.as_bytes(), 0);
    assert_eq!(validate_native(&duplicate), Err(ItemsError::Duplicate { key: receivers()[0].0.into() }));
    let mut with_mod = empty.saved_items();
    with_mod.push(saved(b"notAReceiver", 2));
    validate_native(&with_mod).unwrap();
    let mut bad_mod = empty.saved_items();
    bad_mod.push(saved(b"notAReceiver", 3));
    assert_eq!(validate_native(&bad_mod), Err(ItemsError::UnsupportedStatus { key: "notAReceiver".into(), status: 3 }));
    let mut cstring = empty.saved_items();
    let index = receivers().iter().position(|receiver| receiver.0 == "akazukinCap").unwrap();
    cstring[index] = saved(b"akazukinCap\0junk", 0);
    assert_eq!(
        validate_native(&cstring),
        Err(ItemsError::InvalidKey { key: "akazukinCap\0junk".into() }),
        "native keys are exact, never C-string truncated"
    );
    let mut accessory = empty.saved_items();
    let index = receivers().iter().position(|receiver| receiver.0 == "haibane").unwrap();
    accessory[index].status = 2;
    assert_eq!(validate_native(&accessory), Err(ItemsError::UnsupportedStatus { key: "haibane".into(), status: 2 }));
    let index = receivers().iter().position(|receiver| receiver.0 == "chair").unwrap();
    let mut furniture = empty.saved_items();
    furniture[index].status = 2;
    validate_native(&furniture).unwrap();

    let mut non_ansi = empty.saved_items();
    non_ansi.push(SavedItem { key: ItemKey::Utf16Le(b"a\0"), status: 0 });
    assert_eq!(validate_native(&non_ansi), Err(ItemsError::NotAnsi));

    for key in [&b""[..], &b"\x1f"[..], &[b'a'; 256][..]] {
        let mut invalid = empty.saved_items();
        invalid.push(SavedItem { key: ItemKey::Ansi(key), status: 0 });
        assert!(matches!(validate_native(&invalid), Err(ItemsError::InvalidKey { .. })), "invalid key {key:?}");
    }
    let mut duplicate_mod = empty.saved_items();
    duplicate_mod.extend([saved(b"notAReceiver", 0), saved(b"notAReceiver", 1)]);
    assert_eq!(validate_native(&duplicate_mod), Err(ItemsError::Duplicate { key: "notAReceiver".into() }));
}

/// A mod that adds the item `coupon`.
fn coupon_rules() -> openosaka_rules::Ruleset {
    let rules = openosaka_content::ModRules {
        id: "coupons".to_owned(),
        api: openosaka_content::RULES_MANIFEST_API,
        files: vec![openosaka_content::RuleFile {
            name: "coupons/items.luau".to_owned(),
            source: r#"data:extend { { type = "item", name = "coupon", class = "room", price = 40 } }"#.to_owned(),
        }],
    };
    openosaka_rules::Ruleset::with_mods(&[rules]).expect("the rules load")
}

#[test]
fn a_save_follows_a_mod_item_when_the_mod_is_turned_on_and_off() {
    let with_mod = coupon_rules();
    let modded = openosaka_sim::Tables::of(&with_mod);
    let plain = tables();
    // A save written before the mod was installed has no record of the item: it loads, as not owned.
    let plain_state = openosaka_sim::items::from_save(&plain, &[]);
    let before = plain_state.saved_items();
    openosaka_sim::items::validate_native(&modded, &before).expect("a save from before the mod is valid");
    assert!(!openosaka_sim::items::from_save(&modded, &before).active("coupon"));
    // With the mod on, the item is owned and saved.
    let owned = openosaka_sim::items::from_save(&modded, &[saved(b"coupon", 1)]);
    assert!(owned.active("coupon"));
    let written = owned.saved_items();
    assert_eq!(status_of(&written, "coupon"), 1);
    openosaka_sim::items::validate_native(&modded, &written).unwrap();
    // With the mod off, the record is kept as an unknown item and written back untouched.
    openosaka_sim::items::validate_native(&plain, &written).expect("a save with a mod item is valid without the mod");
    let without = openosaka_sim::items::from_save(&plain, &written);
    assert!(!without.active("coupon"));
    let kept = without.saved_items();
    assert_eq!(status_of(&kept, "coupon"), 1);
    // Turned on again, the item is still owned.
    assert!(openosaka_sim::items::from_save(&modded, &kept).active("coupon"));
}
