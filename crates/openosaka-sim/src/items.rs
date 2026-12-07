//! Item receiver registry (actor `+9c`, also `[supplier+4]`): 85 receivers in map-key order,
//! their class virtuals and the save item-map application.
//! Receiver table and class virtuals were verified against a dump of the original's item registry.
use crate::simulation::Items;
use crate::supplier::RegistryCandidate;
use crate::tables::tables;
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

/// The receivers as `(key, class, price)` in key-byte order (`rules/items.luau`). The price is the minimum balance for an
/// offer and the amount charged. Source: receiver `+04`, materialized by `00422f10` for the candidate picker.
pub fn receivers() -> &'static [(&'static str, ItemKind, u32)] {
    &tables().receivers
}

/// The accessories' `(key, scene node)` in constructor order: the node in the OSAKA HGM (constructor `00421420` type-4
/// lookup) whose gate `+124` wearing sets to 1.0.
pub fn accessory_nodes() -> &'static [(&'static str, &'static str)] {
    &tables().nodes
}

/// The scene node of the accessory `key` in the OSAKA HGM (constructor `00421420` type-4 lookup), or `None` for a key that
/// is no accessory. Wearing sets the node gate `+124` to 1.0.
pub fn accessory_node(key: &str) -> Option<&'static str> {
    tables().accessories.iter().find(|accessory| accessory.key == key).map(|accessory| accessory.node)
}

/// Bucket index of an accessory key (the `changeAcce` bucket: 0 caps, 1 ears, 2 glasses, 3 tails/belt, 4 sets), or `None`
/// for an unknown key. Read from the push sequences before each `call 00421420` in the actor constructor.
pub fn accessory_bucket(key: &str) -> Option<usize> {
    tables().accessories.iter().find(|accessory| accessory.key == key).map(|accessory| accessory.bucket)
}

/// Native save keys are nonempty printable ASCII and fit the one-byte length field.
fn valid_save_key(bytes: &[u8]) -> bool {
    !bytes.is_empty() && bytes.len() <= 255 && bytes.iter().all(|b| (0x20..0x7f).contains(b))
}

/// Constructs receiver state first, then applies present save records as `00422bd0` does:
/// `vt+14(status == 1)` and `vt+1c(status != 0)`. Missing keys do not call either setter.
/// The actor constructor owns door, chair, tv, clothDefault, clothPink and nenekoCap; every
/// `004e550c` element starts with its scene gate at 1.0.
pub fn from_save(items: &[SavedItem<'_>]) -> Items<'static> {
    let mut scene_gates = receivers().iter().map(|&(_, class, _)| class == ItemKind::RoomItem).collect::<Vec<_>>();
    let mut candidates = receivers()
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
            }
        })
        .collect::<Vec<_>>();
    let mut unknown_saved: Vec<(String, u32)> = Vec::new();
    for item in items {
        if let Some(index) = receivers().iter().position(|&(key, _, _)| item.key.matches_ansi_cstr(key.as_bytes())) {
            let class = receivers()[index].1;
            let owned = item.status == 1;
            candidates[index].owned = owned;
            candidates[index].present = if class == ItemKind::RoomItem { item.status != 0 } else { owned };
            if class == ItemKind::RoomItem {
                scene_gates[index] = owned;
            }
        } else if let ItemKey::Ansi(bytes) = item.key
            && valid_save_key(bytes)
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
    unknown_saved.sort_by(|a, b| a.0.cmp(&b.0));
    let worn = vec![false; receivers().len()];
    Items { candidates, worn, scene_gates, unknown_saved }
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
        key: &'static str,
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
/// classes 0/1), plus optional preserved mod items (distinct printable-ASCII keys with status 0..=2).
pub fn validate_native(items: &[SavedItem<'_>]) -> Result<(), ItemsError> {
    let mut seen = vec![false; receivers().len()];
    let mut unknown_seen: Vec<&[u8]> = Vec::new();
    for item in items {
        let ItemKey::Ansi(name) = item.key else { return Err(ItemsError::NotAnsi) };
        if !valid_save_key(name) {
            return Err(ItemsError::InvalidKey { key: String::from_utf8_lossy(name).into_owned() });
        }
        if let Some(index) = receivers().iter().position(|&(key, _, _)| key.as_bytes() == name) {
            let (key, class, _) = receivers()[index];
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
    match receivers().iter().zip(seen).find(|(_, seen)| !seen) {
        Some(((key, _, _), _)) => Err(ItemsError::Missing { key }),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::{ItemKind, accessory_bucket, accessory_node, from_save, receivers};
    use openosaka_content::save::{ItemKey, SavedItem};

    #[test]
    fn every_accessory_receiver_has_a_bucket_and_scene_node() {
        for &(key, class, _) in receivers() {
            if class == ItemKind::Accessory {
                assert!(accessory_bucket(key).is_some(), "{key} has no accessory bucket");
                assert!(accessory_node(key).is_some(), "{key} has no scene node");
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
