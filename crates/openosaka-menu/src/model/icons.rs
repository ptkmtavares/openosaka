//! Which items stand for each save, and in what order: the first one is the save's icon in the list of saves, a
//! different one for every save as far as the items allow, and the following ones are the preview in its details.

use std::collections::{HashMap, HashSet};

use openosaka_config::SaveName;

/// The items one save owns, for [`assign`].
pub(crate) struct SaveItems<'a> {
    /// The save.
    pub(crate) name: &'a SaveName,
    /// The keys of the items it owns that the game sells.
    pub(crate) items: &'a [String],
}

/// FNV-1a of `bytes`, folded into `seed`: a fixed spread that does not change between runs or releases.
fn spread(seed: u64, bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(seed ^ 0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3))
}

/// Orders the items that stand for each save, the first being its icon.
///
/// An item that fewer of the other saves own says more about a save, so each save ranks its items from the rarest
/// among the saves; among equally rare ones the order is a hash of the save's name and the item's key, so that saves
/// that share their items still lean to different ones. Then the saves choose in turn, those with the fewest items
/// first (their choice is the narrowest), each taking its best item that no save took yet. A save whose items are all
/// taken keeps its best one anyway: two saves then show the same item, and only then.
///
/// The items after the icon follow the same ranking, the rarest first, so that the preview of two saves differs too. The
/// result does not depend on the order of `saves`. A save without items has no entry.
pub(crate) fn assign(saves: &[SaveItems<'_>]) -> HashMap<SaveName, Vec<String>> {
    let mut owners: HashMap<&str, usize> = HashMap::new();
    for save in saves {
        for key in save.items {
            *owners.entry(key.as_str()).or_default() += 1;
        }
    }
    let mut ranked: Vec<(&SaveName, Vec<&str>)> = saves
        .iter()
        .filter(|save| !save.items.is_empty())
        .map(|save| {
            let salt = spread(0, save.name.as_str().as_bytes());
            let mut keys: Vec<&str> = save.items.iter().map(String::as_str).collect();
            keys.sort_by_key(|key| (owners[key], spread(salt, key.as_bytes()), *key));
            keys.dedup();
            (save.name, keys)
        })
        .collect();
    ranked.sort_by(|(a, a_keys), (b, b_keys)| a_keys.len().cmp(&b_keys.len()).then_with(|| a.as_str().cmp(b.as_str())));
    let mut taken: HashSet<&str> = HashSet::new();
    let mut icons = HashMap::new();
    for (name, keys) in ranked {
        let choice = keys.iter().copied().find(|key| !taken.contains(key)).unwrap_or(keys[0]);
        taken.insert(choice);
        let order = std::iter::once(choice).chain(keys.iter().copied().filter(|key| *key != choice));
        icons.insert(name.clone(), order.map(str::to_owned).collect());
    }
    icons
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(text: &str) -> SaveName {
        SaveName::new(text).expect("a valid save name")
    }

    fn keys(items: &[&str]) -> Vec<String> {
        items.iter().map(|key| (*key).to_owned()).collect()
    }

    fn icons(saves: &[(&str, &[&str])]) -> HashMap<String, String> {
        let names: Vec<SaveName> = saves.iter().map(|(save, _)| name(save)).collect();
        let items: Vec<Vec<String>> = saves.iter().map(|(_, items)| keys(items)).collect();
        let input: Vec<SaveItems<'_>> =
            names.iter().zip(&items).map(|(name, items)| SaveItems { name, items }).collect();
        assign(&input).into_iter().map(|(save, order)| (save.as_str().to_owned(), order[0].clone())).collect()
    }

    #[test]
    fn the_preview_starts_with_the_icon_then_the_rarest_items() {
        let names = ["old", "new"].map(name);
        let old = keys(&["a", "b", "c"]);
        let new = keys(&["a", "b", "c", "rare", "rarer"]);
        let input = [SaveItems { name: &names[0], items: &old }, SaveItems { name: &names[1], items: &new }];
        let order = assign(&input);
        let new = &order[&names[1]];
        assert_eq!(new.len(), 5, "every item appears once: {new:?}");
        assert!(
            new[..2].iter().all(|key| key.starts_with("rare")),
            "the items only this save owns come first: {new:?}"
        );
        assert_eq!(order[&names[0]].len(), 3);
    }

    #[test]
    fn saves_that_own_the_same_items_get_different_ones() {
        let all = ["a", "b", "c", "d", "e"];
        let icons = icons(&[("one", &all), ("two", &all), ("three", &all), ("four", &all)]);
        let distinct: HashSet<_> = icons.values().collect();
        assert_eq!(icons.len(), 4);
        assert_eq!(distinct.len(), 4, "{icons:?}");
    }

    #[test]
    fn an_item_only_one_save_owns_stands_for_that_save() {
        let icons = icons(&[("old", &["a", "b", "c"]), ("new", &["a", "b", "c", "rare"])]);
        assert_eq!(icons["new"], "rare");
        assert_ne!(icons["old"], "rare");
    }

    #[test]
    fn a_save_with_one_item_keeps_it_and_the_others_give_way() {
        let icons = icons(&[("tiny", &["a"]), ("big", &["a", "b", "c"])]);
        assert_eq!(icons["tiny"], "a");
        assert_ne!(icons["big"], "a", "the save with more to choose from moves aside");
    }

    #[test]
    fn two_saves_with_the_only_item_show_it_both_and_an_empty_save_shows_none() {
        let icons = icons(&[("one", &["a"]), ("two", &["a"]), ("empty", &[])]);
        assert_eq!((icons["one"].as_str(), icons["two"].as_str()), ("a", "a"));
        assert!(!icons.contains_key("empty"));
    }

    #[test]
    fn the_choice_does_not_depend_on_the_order_of_the_saves() {
        let all = ["a", "b", "c", "d", "e", "f"];
        let forward = icons(&[("one", &all), ("two", &all), ("three", &all[..4])]);
        let backward = icons(&[("three", &all[..4]), ("two", &all), ("one", &all)]);
        assert_eq!(forward, backward);
    }
}
