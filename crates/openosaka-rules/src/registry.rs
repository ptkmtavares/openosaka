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

/// One prototype type.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Kind {
    /// The `type` of its prototypes.
    pub(crate) name: &'static str,
    /// The reader that owns it.
    pub(crate) family: Family,
    /// Whether the files of a mod may declare, change and remove prototypes of this type. A type is opened to mods by
    /// setting this, once its prototypes are documented for mod authors.
    pub(crate) moddable: bool,
}

/// Every type, in the order the documentation lists them.
pub(crate) const KINDS: &[Kind] = &[
    Kind { name: "gate", family: Family::Rules, moddable: true },
    Kind { name: "choice", family: Family::Rules, moddable: true },
    Kind { name: "choice_stage", family: Family::Rules, moddable: true },
    Kind { name: "choice_record", family: Family::Rules, moddable: true },
    Kind { name: "replace", family: Family::Rules, moddable: true },
    Kind { name: "script", family: Family::Rules, moddable: true },
    Kind { name: "command", family: Family::Rules, moddable: true },
    Kind { name: "item", family: Family::Tables, moddable: false },
    Kind { name: "accessory", family: Family::Tables, moddable: false },
    Kind { name: "action", family: Family::Tables, moddable: false },
    Kind { name: "garment", family: Family::Tables, moddable: false },
    Kind { name: "alternative", family: Family::Tables, moddable: false },
    Kind { name: "sound_cue", family: Family::Tables, moddable: false },
    Kind { name: "sound_element", family: Family::Tables, moddable: false },
    Kind { name: "cue", family: Family::Tables, moddable: false },
    Kind { name: "shop", family: Family::Tables, moddable: false },
    Kind { name: "ending", family: Family::Tables, moddable: false },
    Kind { name: "model_set", family: Family::Tables, moddable: false },
    Kind { name: "item_model", family: Family::Tables, moddable: false },
    Kind { name: "item_handle", family: Family::Tables, moddable: false },
    Kind { name: "shop_card", family: Family::Tables, moddable: false },
    Kind { name: "clothing_sprite", family: Family::Tables, moddable: false },
    Kind { name: "end_texture", family: Family::Tables, moddable: false },
    Kind { name: "end_material", family: Family::Tables, moddable: false },
    Kind { name: "world", family: Family::Tables, moddable: false },
    Kind { name: "palette", family: Family::Tables, moddable: false },
    Kind { name: "time_fade", family: Family::Tables, moddable: false },
    Kind { name: "model_role", family: Family::Tables, moddable: false },
    Kind { name: "overlay_light", family: Family::Tables, moddable: false },
    Kind { name: "light_owner", family: Family::Tables, moddable: false },
    Kind { name: "menu_layout", family: Family::Tables, moddable: false },
    Kind { name: "menu_star", family: Family::Tables, moddable: false },
    Kind { name: "menu_button", family: Family::Tables, moddable: false },
    Kind { name: "menu_dialog", family: Family::Tables, moddable: false },
];

/// The type `kind`, or `None` for a type the rules do not have.
pub(crate) fn kind(name: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|kind| kind.name == name)
}

/// The family that reads `kind`, or `None` for a type the rules do not have.
pub(crate) fn family_of(name: &str) -> Option<Family> {
    kind(name).map(|kind| kind.family)
}

/// Whether the rules have the type `name`.
pub(crate) fn is_kind(name: &str) -> bool {
    kind(name).is_some()
}

/// Whether a mod may declare, change and remove prototypes of the type `name`.
pub(crate) fn is_moddable(name: &str) -> bool {
    kind(name).is_some_and(|kind| kind.moddable)
}

/// The names of the types, for an error.
pub(crate) fn kind_names() -> String {
    KINDS.iter().map(|kind| kind.name).collect::<Vec<_>>().join(", ")
}

/// The names of the types a mod may use, for an error.
pub(crate) fn moddable_names() -> String {
    KINDS.iter().filter(|kind| kind.moddable).map(|kind| kind.name).collect::<Vec<_>>().join(", ")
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
        for &Kind { name: kind, family, .. } in KINDS {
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
        for (at, kind) in KINDS.iter().enumerate() {
            assert!(!KINDS[..at].iter().any(|earlier| earlier.name == kind.name), "{} is listed twice", kind.name);
        }
    }
}
