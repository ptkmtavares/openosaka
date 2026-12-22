//! Item receiver registry (actor `+9c`, also `[supplier+4]`): 85 receivers in map-key order,
//! their class virtuals and the save item-map application.
//! Receiver table and class virtuals were verified against a dump of the original's item registry.
use crate::simulation::Items;
use crate::supplier::RegistryCandidate;
use crate::tables::Tables;
use openosaka_content::native_save::{MAX_ITEMS, is_item_key};
use openosaka_content::save::{ItemKey, SavedItem};

/// Receiver behavior grouped by the item role exposed to the actor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    /// Hat, bracelet, or other accessory. Source: receiver vtable `004e5440`.
    Accessory,
    /// Clothing receiver. Source: receiver vtable `004e54c8`.
    Clothing,
    /// Room object with separate ownership and scene presence. Source: receiver vtable `004e550c`.
    RoomItem,
    /// Receiver that starts the ending. Source: receiver vtable `004e5550`.
    Ending,
}

/// Constructs receiver state first, then applies present save records as `00422bd0` does:
/// `vt+14(status == 1)` and `vt+1c(status != 0)`. Missing keys do not call either setter.
/// The actor constructor owns door, chair, tv, clothDefault, clothPink and nenekoCap; every
/// `004e550c` element starts with its scene gate at 1.0.
///
/// Records of keys no receiver has (items of mods that are off) are preserved as far as a save of
/// [`MAX_ITEMS`] records has room beside the receivers, so writing one never fails on them: owned or bought records come
/// first, then records that hold nothing. [`Items::dropped_saved`] counts the owned or bought ones left out.
pub fn from_save<'r>(tables: &Tables<'r>, items: &[SavedItem<'_>]) -> Items<'r> {
    let receivers = tables.receivers();
    let mut scene_gates = receivers.iter().map(|&(_, class, _)| class == ItemKind::RoomItem).collect::<Vec<_>>();
    let mut candidates = receivers
        .iter()
        .map(|&(key, class, price)| {
            let constructor_owned = matches!(key, "door" | "chair" | "tv" | "clothDefault" | "clothPink" | "nenekoCap");
            RegistryCandidate {
                key,
                price,
                is_accessory: class == ItemKind::Accessory,
                is_clothing: class == ItemKind::Clothing,
                is_ending: class == ItemKind::Ending,
                owned: constructor_owned,
                // Constructor-owned receivers get `vt+14(1)` (`0042f13e..00433e2a`); on `004e550c` that
                // also calls `vt+1c(1)`, so `+29` is set (`00422390`).
                present: constructor_owned,
                offered: tables.is_offered(key),
            }
        })
        .collect::<Vec<_>>();
    let mut unknown_saved: Vec<(String, u32)> = Vec::new();
    for item in items {
        if let Some(index) = receivers.iter().position(|&(key, _, _)| item.key.matches_ansi_cstr(key.as_bytes())) {
            let class = receivers[index].1;
            let owned = item.status == 1;
            candidates[index].owned = owned;
            candidates[index].present = if class == ItemKind::RoomItem { item.status != 0 } else { owned };
            if class == ItemKind::RoomItem {
                scene_gates[index] = owned;
            }
        } else if let ItemKey::Ansi(bytes) = item.key
            && is_item_key(bytes)
            && item.status <= 2
            && let Ok(key) = std::str::from_utf8(bytes)
        {
            if let Some(existing) = unknown_saved.iter_mut().find(|(k, _)| k == key) {
                existing.1 = item.status;
            } else {
                unknown_saved.push((key.to_owned(), item.status));
            }
        }
    }
    let room = MAX_ITEMS.saturating_sub(receivers.len());
    let mut dropped_saved = 0;
    if unknown_saved.len() > room {
        unknown_saved.sort_by(|a, b| (a.1 == 0, &a.0).cmp(&(b.1 == 0, &b.0)));
        dropped_saved = unknown_saved.drain(room..).filter(|&(_, status)| status != 0).count();
    }
    unknown_saved.sort_by(|a, b| a.0.cmp(&b.0));
    let worn = vec![false; receivers.len()];
    Items { candidates, worn, scene_gates, unknown_saved, dropped_saved }
}

/// Why a saved item list is not a valid native one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemsError {
    /// An item key is not an ANSI byte string.
    NotAnsi,
    /// An item key is empty, longer than 255 bytes or not printable ASCII.
    InvalidKey {
        /// The key, lossily decoded.
        key: String,
    },
    /// A receiver appears twice.
    Duplicate {
        /// The receiver key.
        key: String,
    },
    /// A receiver has a status its class cannot hold.
    UnsupportedStatus {
        /// The receiver key.
        key: String,
        /// The status word found.
        status: u32,
    },
    /// A current receiver is absent.
    Missing {
        /// The receiver key.
        key: String,
    },
}

impl std::fmt::Display for ItemsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAnsi => f.write_str("native item key is not ANSI"),
            Self::InvalidKey { key } => write!(f, "invalid native item key {key:?}"),
            Self::Duplicate { key } => write!(f, "duplicate receiver {key}"),
            Self::UnsupportedStatus { key, status } => write!(f, "receiver {key} has unsupported status {status}"),
            Self::Missing { key } => write!(f, "receiver {key} is missing"),
        }
    }
}

impl std::error::Error for ItemsError {}

/// Native v1 game validation: every current receiver exactly once (exact ANSI key bytes, no
/// C-string truncation) with a status its class can hold (`004e550c` receivers 0/1/2, the other
/// classes 0/1), plus optional preserved mod items (distinct printable-ASCII keys with status 0..=2). A receiver a mod
/// added may be absent: a save written before the mod was installed does not hold it.
pub fn validate_native(tables: &Tables<'_>, items: &[SavedItem<'_>]) -> Result<(), ItemsError> {
    let receivers = tables.receivers();
    let mut seen = vec![false; receivers.len()];
    let mut unknown_seen: Vec<&[u8]> = Vec::new();
    for item in items {
        let ItemKey::Ansi(name) = item.key else { return Err(ItemsError::NotAnsi) };
        if !is_item_key(name) {
            return Err(ItemsError::InvalidKey { key: String::from_utf8_lossy(name).into_owned() });
        }
        if let Some(index) = receivers.iter().position(|&(key, _, _)| key.as_bytes() == name) {
            let (key, class, _) = receivers[index];
            if std::mem::replace(&mut seen[index], true) {
                return Err(ItemsError::Duplicate { key: key.to_owned() });
            }
            if item.status > if class == ItemKind::RoomItem { 2 } else { 1 } {
                return Err(ItemsError::UnsupportedStatus { key: key.to_owned(), status: item.status });
            }
        } else {
            if unknown_seen.contains(&name) {
                return Err(ItemsError::Duplicate { key: String::from_utf8_lossy(name).into_owned() });
            }
            if item.status > 2 {
                return Err(ItemsError::UnsupportedStatus {
                    key: String::from_utf8_lossy(name).into_owned(),
                    status: item.status,
                });
            }
            unknown_seen.push(name);
        }
    }
    match receivers.iter().zip(seen).find(|((key, _, _), seen)| !seen && !tables.is_mod_item(key)) {
        Some(((key, _, _), _)) => Err(ItemsError::Missing { key: (*key).to_owned() }),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::{ItemKind, MAX_ITEMS, Tables};
    use crate::simulation::Items;
    use openosaka_content::save::{ItemKey, SavedItem};
    use openosaka_rules::Ruleset;

    fn from_save(items: &[SavedItem<'_>]) -> Items<'static> {
        super::from_save(&Tables::of(Ruleset::builtin()), items)
    }

    #[test]
    fn every_accessory_receiver_has_a_bucket_and_scene_node() {
        let tables = Tables::of(Ruleset::builtin());
        for &(key, class, _) in tables.receivers() {
            if class == ItemKind::Accessory {
                assert!(tables.accessory_bucket(key).is_some(), "{key} has no accessory bucket");
                assert!(tables.accessory_node(key).is_some(), "{key} has no scene node");
            }
        }
    }

    #[test]
    fn sparse_save_preserves_constructor_state_unless_record_exists() {
        let missing = from_save(&[]);
        for key in ["door", "chair", "tv", "clothDefault", "clothPink", "nenekoCap"] {
            assert!(missing.active(key), "{key} should start owned");
        }
        assert!(missing.scene_element_gates().all(|(_, gate)| gate));

        let zero = from_save(&[SavedItem { key: ItemKey::Ansi(b"door"), status: 0 }]);
        assert!(!zero.active("door"));
        assert!(!zero.scene_gate("door"));
        assert!(zero.active("chair"));
        assert!(zero.scene_gate("chair"));
    }

    #[test]
    fn legacy_keys_end_at_the_first_nul_and_recognized_duplicates_apply_in_order() {
        let nul = from_save(&[SavedItem { key: ItemKey::Ansi(b"houchou\0junk"), status: 1 }]);
        assert!(nul.active("houchou"));
        let later_wins = from_save(&[
            SavedItem { key: ItemKey::Ansi(b"houchou"), status: 1 },
            SavedItem { key: ItemKey::Ansi(b"houchou\0x"), status: 0 },
        ]);
        assert!(!later_wins.active("houchou"));
        let unknown = from_save(&[SavedItem { key: ItemKey::Ansi(b"nope\0houchou"), status: 1 }]);
        assert!(!unknown.active("houchou"));
    }

    /// However many records removed mods left, the next save still encodes, and owned ones outlast empty ones.
    #[test]
    fn preserved_records_never_outgrow_the_save() {
        let receivers = Tables::of(Ruleset::builtin()).receivers().len();
        let room = MAX_ITEMS - receivers;
        let names: Vec<String> = (0..MAX_ITEMS).map(|index| format!("gone{index:03}")).collect();
        for (owned, dropped) in [(0, 0), (1, 0), (room + 2, 2)] {
            let input: Vec<SavedItem<'_>> = names
                .iter()
                .enumerate()
                .map(|(index, name)| SavedItem {
                    key: ItemKey::Ansi(name.as_bytes()),
                    status: u32::from(index >= MAX_ITEMS - owned),
                })
                .collect();
            let items = from_save(&input);
            assert_eq!(items.saved_items().len(), MAX_ITEMS, "{owned} owned");
            assert_eq!(items.dropped_saved, dropped, "{owned} owned");
            let kept = items.unknown_saved.iter().filter(|(_, status)| *status != 0).count();
            assert_eq!(kept, owned.min(room), "{owned} owned");
        }
    }

    #[test]
    fn unproven_utf16_keys_never_match_a_receiver() {
        let utf16: Vec<u8> = "houchou".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(!from_save(&[SavedItem { key: ItemKey::Utf16Le(&utf16), status: 1 }]).active("houchou"));
    }

    #[test]
    fn unknown_mod_items_are_preserved_across_save_round_trip() {
        let input = [
            SavedItem { key: ItemKey::Ansi(b"futureModDress"), status: 2 },
            SavedItem { key: ItemKey::Ansi(b"houchou"), status: 1 },
        ];
        let items = from_save(&input);
        assert!(items.active("houchou"));
        assert!(!items.active("futureModDress"));
        assert_eq!(items.unknown_saved, vec![("futureModDress".to_owned(), 2)]);
        let saved = items.saved_items();
        assert!(saved.contains(&SavedItem { key: ItemKey::Ansi(b"futureModDress"), status: 2 }));
        assert!(saved.contains(&SavedItem { key: ItemKey::Ansi(b"houchou"), status: 1 }));
    }
}
