//! Item receiver registry (actor `+9c`, also `[supplier+4]`): 85 receivers in map-key order,
//! their class virtuals and the save item-map application.
//! Receiver table and class virtuals were verified against a dump of the original's item registry.
use crate::simulation::Items;
use crate::supplier::RegistryCandidate;
use openosaka_content::save::{ItemKey, SavedItem};

/// Accessory receiver `+3c` scene nodes in the OSAKA HGM (constructor `00421420` type-4 lookup).
/// Wearing sets the node gate `+124` to 1.0.
pub const ACCESSORY_NODES: [(&str, &str); 39] = [
    ("mugiwaraCap", "cap_Mugiwara"),
    ("nurseCap", "cap_Nurse"),
    ("maidCap", "cap_Maid"),
    ("chiyoCap", "capChiyoPapa"),
    ("shampooCap", "shampooHat"),
    ("nenekoCap", "capNeneko"),
    ("helmetCap", "capHelmet"),
    ("alianCap", "capAlian"),
    ("osageCap", "osageSpin"),
    ("summerCap", "capSummer"),
    ("aoringoCap", "capAoringo"),
    ("greenCap", "capGreenBeret"),
    ("kurobuchiMegane", "glass_kurobuchi"),
    ("starMegane", "glassStar"),
    ("nekoMimi", "mimi_nekoMimi"),
    ("kumaMimi", "mimi_kumaMimi"),
    ("usaMimi", "mimi_usaMimi"),
    ("asukaMimi", "mimiAsuka"),
    ("multiMimi", "multiSensor2"),
    ("chiyoMimi", "osageChiyo"),
    ("saruMimi", "mimiSaru"),
    ("nekoShippo", "sippo_neko"),
    ("saruShippo", "sippoSaru"),
    ("haibane", "angelWing"),
    ("haibaneRing", "angelRing"),
    ("antenaCap", "capAntena"),
    ("reiMimi", "mimiRei"),
    ("witchCap", "capWitch"),
    ("akazukinCap", "capAkazukin"),
    ("henshinBelt", "henshinBelt"),
    ("ribbonDeFronCap", "capRibbonDeFron"),
    ("momoMimi", "mimiMomo"),
    ("kosmosCap", "capKosmos"),
    ("kitarouCap", "kitarou"),
    ("etonaOsage", "osageEtona"),
    ("etonaWing", "etonaWing"),
    ("etonaKubiwa", "etonaKubiwa"),
    ("etonaBraceletR", "etonaBraceletR"),
    ("etonaBraceletL", "etonaBraceletL"),
];

/// Receiver class by vtable; fixes virtuals `+04/+08/+0c` and the `+20` source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// `004e5440`: `+04` true, `+20` dispatches to `+18` (`00423db0`).
    E5440,
    /// `004e54c8`: `+08` true, `+20` dispatches to `+18`.
    E54c8,
    /// `004e550c`: `+04/+08/+0c` false (`00424130`), `+20` reads byte `+29` (`004223d0`).
    E550c,
    /// `004e5550`: `+0c` true, `+20` dispatches to `+18`.
    E5550,
}

/// `(key, class, receiver +04 minimum actor +60)`, sorted by key bytes: the map comparator
/// order that `00422f10` materializes for the candidate picker.
pub const RECEIVERS: [(&str, Class, u32); 85] = [
    ("akazukinCap", Class::E5440, 1800),
    ("alianCap", Class::E5440, 6200),
    ("antenaCap", Class::E5440, 150),
    ("aoringoCap", Class::E5440, 4300),
    ("asukaMimi", Class::E5440, 7000),
    ("bodyBlade", Class::E550c, 9800),
    ("bodyVac", Class::E550c, 9800),
    ("bodyVibrator", Class::E550c, 26000),
    ("chair", Class::E550c, 0),
    ("chiyoCap", Class::E5440, 3400),
    ("chiyoMimi", Class::E5440, 2500),
    ("chuchu", Class::E54c8, 9800),
    ("clothAzmanga", Class::E54c8, 35000),
    ("clothBlue", Class::E54c8, 12800),
    ("clothCheerLeader", Class::E54c8, 8500),
    ("clothDefault", Class::E54c8, 0),
    ("clothHatan", Class::E54c8, 45300),
    ("clothPink", Class::E54c8, 0),
    ("clothPink2", Class::E54c8, 12800),
    ("clothTrainingA", Class::E54c8, 3780),
    ("clothTrainingB", Class::E54c8, 3500),
    ("clothYamayuri", Class::E54c8, 75000),
    ("conga", Class::E550c, 26000),
    ("diabolos", Class::E550c, 5300),
    ("domohornWinkle", Class::E550c, 1980),
    ("door", Class::E550c, 0),
    ("ending", Class::E5550, 0),
    ("etona", Class::E54c8, 98500),
    ("etonaBraceletL", Class::E5440, 2300),
    ("etonaBraceletR", Class::E5440, 2300),
    ("etonaKubiwa", Class::E5440, 4500),
    ("etonaOsage", Class::E5440, 3000),
    ("etonaWing", Class::E5440, 3200),
    ("flypanB", Class::E550c, 2200),
    ("furin", Class::E550c, 1200),
    ("greenCap", Class::E5440, 5600),
    ("haibane", Class::E5440, 13500),
    ("haibaneRing", Class::E5440, 14000),
    ("helmetCap", Class::E5440, 350),
    ("henshinBelt", Class::E5440, 32000),
    ("houchou", Class::E550c, 2850),
    ("iceCream", Class::E550c, 300),
    ("jazi", Class::E54c8, 4500),
    ("jaziYellow", Class::E54c8, 5600),
    ("kitarouCap", Class::E5440, 4500),
    ("kosmosCap", Class::E5440, 12500),
    ("kotatsu", Class::E550c, 15800),
    ("kumaMimi", Class::E5440, 3500),
    ("kurobuchiMegane", Class::E5440, 2400),
    ("leotard", Class::E54c8, 7500),
    ("lightSaber", Class::E550c, 7800),
    ("maidCap", Class::E5440, 5800),
    ("milk", Class::E550c, 450),
    ("momo", Class::E54c8, 67000),
    ("momoMimi", Class::E5440, 7800),
    ("mugiwaraCap", Class::E5440, 3200),
    ("multiMimi", Class::E5440, 29800),
    ("nekoMimi", Class::E5440, 3500),
    ("nekoShippo", Class::E5440, 5000),
    ("nenekoCap", Class::E5440, 0),
    ("nurseCap", Class::E5440, 4900),
    ("osageCap", Class::E5440, 2450),
    ("otama", Class::E550c, 1980),
    ("pajamaOrange", Class::E54c8, 3200),
    ("papaMakura", Class::E550c, 4800),
    ("punchingBag", Class::E550c, 19800),
    ("reiMimi", Class::E5440, 7000),
    ("reizouko", Class::E550c, 25000),
    ("ribbonDeFronCap", Class::E5440, 1600),
    ("saruMimi", Class::E5440, 3500),
    ("saruShippo", Class::E5440, 5200),
    ("segway", Class::E550c, 45000),
    ("senpuki", Class::E550c, 9800),
    ("shampooCap", Class::E5440, 1980),
    ("starMegane", Class::E5440, 2350),
    ("summerCap", Class::E5440, 1670),
    ("swim", Class::E54c8, 5600),
    ("swimNoSholder1", Class::E54c8, 5600),
    ("swimNoSholder2", Class::E54c8, 6500),
    ("swimSholder1", Class::E54c8, 6980),
    ("swimSholder2", Class::E54c8, 7500),
    ("teleporter", Class::E550c, 12500),
    ("tv", Class::E550c, 0),
    ("usaMimi", Class::E5440, 3500),
    ("witchCap", Class::E5440, 8300),
];

/// Accessory receivers (`004e5440`, ctor `00421420`) with byte argument 6 stored at `+38`: the
/// `changeAcce` bucket (0 caps, 1 ears, 2 glasses, 3 tails/belt, 4 sets). Read from the push
/// sequences before each `call 00421420` in the actor constructor.
pub const ACCESSORY_BUCKETS: [(&str, usize); 39] = [
    ("mugiwaraCap", 0),
    ("nurseCap", 0),
    ("maidCap", 0),
    ("chiyoCap", 0),
    ("shampooCap", 0),
    ("nenekoCap", 0),
    ("helmetCap", 0),
    ("alianCap", 0),
    ("osageCap", 0),
    ("summerCap", 0),
    ("aoringoCap", 0),
    ("greenCap", 0),
    ("kurobuchiMegane", 2),
    ("starMegane", 2),
    ("nekoMimi", 1),
    ("kumaMimi", 1),
    ("usaMimi", 1),
    ("asukaMimi", 1),
    ("multiMimi", 1),
    ("chiyoMimi", 1),
    ("saruMimi", 1),
    ("nekoShippo", 3),
    ("saruShippo", 3),
    ("haibane", 4),
    ("haibaneRing", 4),
    ("antenaCap", 0),
    ("reiMimi", 1),
    ("witchCap", 0),
    ("akazukinCap", 0),
    ("henshinBelt", 3),
    ("ribbonDeFronCap", 0),
    ("momoMimi", 1),
    ("kosmosCap", 0),
    ("kitarouCap", 0),
    ("etonaOsage", 4),
    ("etonaWing", 4),
    ("etonaKubiwa", 4),
    ("etonaBraceletR", 4),
    ("etonaBraceletL", 4),
];

/// Bucket index of an accessory key from `ACCESSORY_BUCKETS`, or `None` for an unknown key.
pub fn accessory_bucket(key: &str) -> Option<usize> {
    ACCESSORY_BUCKETS.iter().find(|(name, _)| *name == key).map(|&(_, bucket)| bucket)
}

/// Constructs receiver state first, then applies present save records as `00422bd0` does:
/// `vt+14(status == 1)` and `vt+1c(status != 0)`. Missing keys do not call either setter.
/// The actor constructor owns door, chair, tv, clothDefault, clothPink and nenekoCap; every
/// `004e550c` element starts with its scene gate at 1.0.
pub fn from_save(items: &[SavedItem<'_>]) -> Items<'static> {
    let mut scene_gates = RECEIVERS.iter().map(|&(_, class, _)| class == Class::E550c).collect::<Vec<_>>();
    let mut candidates = RECEIVERS
        .iter()
        .map(|&(key, class, minimum_actor_60)| {
            let constructor_owned = matches!(key, "door" | "chair" | "tv" | "clothDefault" | "clothPink" | "nenekoCap");
            RegistryCandidate {
                key,
                minimum_actor_60,
                v04: class == Class::E5440,
                v08: class == Class::E54c8,
                v0c: class == Class::E5550,
                v18: constructor_owned,
                // Constructor-owned receivers get `vt+14(1)` (`0042f13e..00433e2a`); on `004e550c` that
                // also calls `vt+1c(1)`, so `+29` is set (`00422390`).
                v20: constructor_owned,
            }
        })
        .collect::<Vec<_>>();
    let mut unknown_saved: Vec<(String, u32)> = Vec::new();
    for item in items {
        if let Some(index) = RECEIVERS.iter().position(|&(key, _, _)| item.key.matches_ansi_cstr(key.as_bytes())) {
            let class = RECEIVERS[index].1;
            let owned = item.status == 1;
            candidates[index].v18 = owned;
            candidates[index].v20 = if class == Class::E550c { item.status != 0 } else { owned };
            if class == Class::E550c {
                scene_gates[index] = owned;
            }
        } else if let ItemKey::Ansi(bytes) = item.key
            && !bytes.is_empty()
            && bytes.len() <= 255
            && bytes.iter().all(|b| (0x20..0x7f).contains(b))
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
    unknown_saved.sort_by(|(a, _), (b, _)| a.as_bytes().cmp(b.as_bytes()));
    let worn = vec![false; RECEIVERS.len()];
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
    let mut seen = [false; RECEIVERS.len()];
    let mut unknown_seen: Vec<&[u8]> = Vec::new();
    for item in items {
        let ItemKey::Ansi(name) = item.key else { return Err(ItemsError::NotAnsi) };
        if name.is_empty() || name.len() > 255 || !name.iter().all(|b| (0x20..0x7f).contains(b)) {
            return Err(ItemsError::InvalidKey { key: String::from_utf8_lossy(name).into_owned() });
        }
        if let Some(index) = RECEIVERS.iter().position(|&(key, _, _)| key.as_bytes() == name) {
            let (key, class, _) = RECEIVERS[index];
            if std::mem::replace(&mut seen[index], true) {
                return Err(ItemsError::Duplicate { key: key.to_owned() });
            }
            if item.status > if class == Class::E550c { 2 } else { 1 } {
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
    match RECEIVERS.iter().zip(seen).find(|(_, seen)| !seen) {
        Some(((key, _, _), _)) => Err(ItemsError::Missing { key }),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::{Class, RECEIVERS, accessory_bucket, from_save};
    use openosaka_content::save::{ItemKey, SavedItem};

    #[test]
    fn every_e5440_receiver_has_an_accessory_bucket() {
        for &(key, class, _) in &RECEIVERS {
            if class == Class::E5440 {
                assert!(accessory_bucket(key).is_some(), "{key} has no accessory bucket");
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
