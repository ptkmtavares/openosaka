//! The prototype types the rules have, and which reader owns each.
//!
//! A type is declared here once; the readers (`declared` for the rules that carry Luau functions, `tables` for the plain
//! tables) turn its prototypes into values. The data stage refuses a type that is not listed, and the loaders read only
//! the types of their family while the store keeps all of them, so that one file may declare, change and remove
//! prototypes of both families.

/// Which reader owns a type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Family {
    /// Read by [`crate::declared`]: gates, choices, replacements, scripts and command names.
    Rules,
    /// Read by [`crate::tables`]: the plain tables.
    Tables,
}

/// Every type, with its family, in the order the documentation lists them.
pub(crate) const KINDS: &[(&str, Family)] = &[
    ("gate", Family::Rules),
    ("choice", Family::Rules),
    ("choice_stage", Family::Rules),
    ("choice_record", Family::Rules),
    ("replace", Family::Rules),
    ("script", Family::Rules),
    ("command", Family::Rules),
    ("item", Family::Tables),
    ("accessory", Family::Tables),
    ("action", Family::Tables),
    ("garment", Family::Tables),
    ("alternative", Family::Tables),
    ("sound_cue", Family::Tables),
    ("sound_element", Family::Tables),
    ("cue", Family::Tables),
    ("shop", Family::Tables),
    ("ending", Family::Tables),
    ("model_set", Family::Tables),
    ("item_model", Family::Tables),
    ("item_handle", Family::Tables),
    ("shop_card", Family::Tables),
    ("clothing_sprite", Family::Tables),
    ("end_texture", Family::Tables),
    ("end_material", Family::Tables),
    ("world", Family::Tables),
    ("palette", Family::Tables),
    ("time_fade", Family::Tables),
    ("model_role", Family::Tables),
    ("overlay_light", Family::Tables),
    ("light_owner", Family::Tables),
    ("menu_layout", Family::Tables),
    ("menu_star", Family::Tables),
    ("menu_button", Family::Tables),
    ("menu_dialog", Family::Tables),
];

/// The family that reads `kind`, or `None` for a type the rules do not have.
pub(crate) fn family_of(kind: &str) -> Option<Family> {
    KINDS.iter().find(|(name, _)| *name == kind).map(|&(_, family)| family)
}

/// Whether the rules have the type `kind`.
pub(crate) fn is_kind(kind: &str) -> bool {
    family_of(kind).is_some()
}

/// The names of the types, for an error.
pub(crate) fn kind_names() -> String {
    KINDS.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::declared::Rules;
    use crate::tables;

    /// A type listed here must have a reader of its family, and the data stage must know every type a reader has: the list
    /// and the readers' `match` arms are one set.
    #[test]
    fn every_listed_type_has_a_reader_in_its_family() {
        for &(kind, family) in KINDS {
            let source = format!(r#"data:extend {{ {{ type = "{kind}", name = "probe" }} }}"#);
            let files = [("probe.luau", source.as_str())];
            let error = match family {
                Family::Rules => Rules::load(&files).err(),
                Family::Tables => tables::load(&files).err(),
            }
            .map(|error| error.to_string())
            .unwrap_or_default();
            assert!(!error.contains("is not read by"), "{kind}: {error}");
        }
    }

    #[test]
    fn a_type_appears_once() {
        for (at, (kind, _)) in KINDS.iter().enumerate() {
            assert!(!KINDS[..at].iter().any(|(earlier, _)| earlier == kind), "{kind} is listed twice");
        }
    }
}
