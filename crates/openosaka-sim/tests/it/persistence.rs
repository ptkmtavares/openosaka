//! Progression snapshots: canonical receiver states and the native validation rules, from synthetic states.
use openosaka_content::save::{ItemKey, SavedItem};
use openosaka_sim::items::{RECEIVERS, from_save, validate_native};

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
    assert_eq!(items.len(), 85);
    assert_eq!(status_of(&items, "chair"), 2);
    assert_eq!(status_of(&items, "houchou"), 1);
    assert_eq!(status_of(&items, "haibane"), 0);
    assert_eq!(status_of(&items, "clothPink"), 1);
    assert_eq!(status_of(&items, "door"), 0);
    // Constructor-owned receivers start with `vt+14(1)`, which on `004e550c` also sets +29: status 1 without a record.
    assert_eq!(status_of(&items, "tv"), 1);
    assert_eq!(status_of(&items, "chair"), 2);
    assert_eq!(status_of(&items, "clothDefault"), 1);
    validate_native(&items).unwrap();
    // Reloading the canonical states reproduces them exactly.
    let reloaded = from_save(&items);
    assert_eq!(reloaded.saved_items(), items);
}

#[test]
fn native_validation_requires_every_receiver_once_with_a_class_valid_status() {
    let empty = from_save(&[]);
    let all = empty.saved_items();
    assert_eq!(all.len(), RECEIVERS.len());
    assert!(matches!(validate_native(&all[1..]).unwrap_err(), openosaka_sim::items::ItemsError::Missing { .. }));
    let mut duplicate = empty.saved_items();
    duplicate[1] = saved(RECEIVERS[0].0.as_bytes(), 0);
    assert!(matches!(validate_native(&duplicate).unwrap_err(), openosaka_sim::items::ItemsError::Duplicate { .. }));
    let mut with_mod = empty.saved_items();
    with_mod.push(saved(b"notAReceiver", 2));
    validate_native(&with_mod).unwrap();
    let mut bad_mod = empty.saved_items();
    bad_mod.push(saved(b"notAReceiver", 3));
    assert!(matches!(
        validate_native(&bad_mod).unwrap_err(),
        openosaka_sim::items::ItemsError::UnsupportedStatus { .. }
    ));
    let mut cstring = empty.saved_items();
    cstring[0] = saved(b"bed\0junk", 0);
    assert!(validate_native(&cstring).is_err(), "native keys are exact, never C-string truncated");
    let mut accessory = empty.saved_items();
    let index = RECEIVERS.iter().position(|receiver| receiver.0 == "haibane").unwrap();
    accessory[index].status = 2;
    assert!(matches!(
        validate_native(&accessory).unwrap_err(),
        openosaka_sim::items::ItemsError::UnsupportedStatus { .. }
    ));
    let index = RECEIVERS.iter().position(|receiver| receiver.0 == "chair").unwrap();
    let mut furniture = empty.saved_items();
    furniture[index].status = 2;
    validate_native(&furniture).unwrap();
}
