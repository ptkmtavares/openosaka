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

/// The kind of value a field holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shape {
    /// A string.
    Text,
    /// A number.
    Number,
    /// A boolean.
    Boolean,
    /// `"original"` or `"openosaka"`.
    Layer,
    /// The name of a prototype of the type given.
    Name(&'static str),
    /// A whole number, or a function of the facts that returns one.
    Weight,
    /// A function, with its signature as Luau writes it.
    Function(&'static str),
    /// One of these strings.
    OneOf(&'static [&'static str]),
}

/// One field of a type, as a mod author reads it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Field {
    /// The name of the field.
    pub(crate) name: &'static str,
    /// What it holds.
    pub(crate) shape: Shape,
    /// Whether the prototype must have it.
    pub(crate) required: bool,
    /// What it means.
    pub(crate) doc: &'static str,
}

/// One prototype type.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Kind {
    /// The `type` of its prototypes.
    pub(crate) name: &'static str,
    /// The reader that owns it.
    pub(crate) family: Family,
    /// Whether the files of a mod may declare, change and remove prototypes of this type. A type is opened to mods by
    /// setting this and documenting `summary` and `fields`.
    pub(crate) moddable: bool,
    /// What a prototype of the type is, for the mod author. Empty while the type is closed.
    pub(crate) summary: &'static str,
    /// The fields besides `type` and `name`. Empty while the type is closed.
    pub(crate) fields: &'static [Field],
}

/// A type the mods may not use yet.
const fn closed(name: &'static str) -> Kind {
    Kind { name, family: Family::Tables, moddable: false, summary: "", fields: &[] }
}

const fn field(name: &'static str, shape: Shape, required: bool, doc: &'static str) -> Field {
    Field { name, shape, required, doc }
}

/// The condition a stage, a record or a replacement carries.
const CONDITION: Shape = Shape::Function("(f: Facts) -> boolean");

/// The effects picking a script can have on the actor. Source: `0044bf80`.
const EFFECTS: &[&str] =
    &["eat", "wakeup", "sleep", "roll", "relax", "change", "grooming", "teleporter", "doorbell", "other"];

/// Every type, in the order the documentation lists them.
pub(crate) const KINDS: &[Kind] = &[
    Kind {
        name: "gate",
        family: Family::Rules,
        moddable: true,
        summary: "A named probability. A draw is compared with its bound, and a function reads it as `gates.<name>`. \
                  The game reads the gate `supplier_guard`, which must exist.",
        fields: &[
            field(
                "chance",
                Shape::Number,
                false,
                "The bound, read as a 32-bit float, from 0 to 1. Give exactly one of `chance` and `chance_f64`.",
            ),
            field(
                "chance_f64",
                Shape::Number,
                false,
                "The bound as a double, from 0 to 1, for the comparisons the original makes in double precision.",
            ),
            field("layer", Shape::Layer, true, "Whose draw it is."),
            field("source", Shape::Text, true, "Where the value comes from, in words."),
        ],
    },
    Kind {
        name: "choice",
        family: Family::Rules,
        moddable: true,
        summary: "A weighted pick made of stages. The game reads the choices `fallback`, `supplier_asleep` and \
                  `supplier_awake`, which must exist.",
        fields: &[field("source", Shape::Text, true, "Where the pick comes from, in words.")],
    },
    Kind {
        name: "choice_stage",
        family: Family::Rules,
        moddable: true,
        summary: "A stage of a choice. The first stage, in declaration order, whose `when` returns true is the one \
                  used. A choice has 1 to 8 stages.",
        fields: &[
            field("choice", Shape::Name("choice"), true, "The choice the stage belongs to."),
            field(
                "when",
                CONDITION,
                false,
                "The stage is used while this returns true. Every stage except the last has one, and the last has none.",
            ),
            field(
                "draw",
                Shape::Boolean,
                false,
                "Whether the pick draws. A stage that does not draw answers its first candidate. The default is true.",
            ),
        ],
    },
    Kind {
        name: "choice_record",
        family: Family::Rules,
        moddable: true,
        summary: "A candidate of a stage, scanned in declaration order. A stage has 1 to 32 records, the fixed \
                  weights add up to at most 32767, and one record of the original layer has no `when` and a fixed \
                  weight.",
        fields: &[
            field("stage", Shape::Name("choice_stage"), true, "The stage the record belongs to."),
            field("key", Shape::Name("script"), true, "The script picked, or an empty string for none."),
            field(
                "weight",
                Shape::Weight,
                true,
                "A whole number from 1 to 32767, or a function of the facts that returns one.",
            ),
            field("when", CONDITION, false, "The record is a candidate only while this returns true."),
            field("layer", Shape::Layer, false, "The layer the record is played in. The default is `original`."),
        ],
    },
    Kind {
        name: "replace",
        family: Family::Rules,
        moddable: true,
        summary: "A script that takes the place of another while a condition holds. The replacement costs one draw.",
        fields: &[
            field(
                "group",
                Shape::Text,
                true,
                "The set the replacement belongs to. The game applies the group `second_supplier`.",
            ),
            field("from", Shape::Name("script"), true, "The script that is replaced."),
            field("to", Shape::Name("script"), true, "The script that takes its place."),
            field("when", CONDITION, false, "The replacement applies only while this returns true."),
        ],
    },
    Kind {
        name: "script",
        family: Family::Rules,
        moddable: true,
        summary: "The commands one key queues, and what picking the key does to the actor. The name may have capitals.",
        fields: &[
            field("run", Shape::Function("(a: Actor) -> ()"), true, "Queues the commands of the script."),
            field(
                "effect",
                Shape::OneOf(EFFECTS),
                false,
                "What picking the script does to the actor. The default is `other`.",
            ),
        ],
    },
    Kind {
        name: "command",
        family: Family::Rules,
        moddable: true,
        summary: "A command name a script may queue. The name may have capitals.",
        fields: &[],
    },
    closed("item"),
    closed("accessory"),
    closed("action"),
    closed("garment"),
    closed("alternative"),
    closed("sound_cue"),
    closed("sound_element"),
    closed("cue"),
    closed("shop"),
    closed("ending"),
    closed("model_set"),
    closed("item_model"),
    closed("item_handle"),
    closed("shop_card"),
    closed("clothing_sprite"),
    closed("end_texture"),
    closed("end_material"),
    closed("world"),
    closed("palette"),
    closed("time_fade"),
    closed("model_role"),
    closed("overlay_light"),
    closed("light_owner"),
    closed("menu_layout"),
    closed("menu_star"),
    closed("menu_button"),
    closed("menu_dialog"),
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

/// The fields a prototype of the type `name` may have: `type`, `name` and the documented ones. The readers of the types
/// that are open to mods check against this, so the documentation and what is accepted are one list.
pub(crate) fn accepted(name: &str) -> Vec<&'static str> {
    let documented = kind(name).map_or(&[][..], |kind| kind.fields);
    ["type", "name"].into_iter().chain(documented.iter().map(|field| field.name)).collect()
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

    /// A type is open to mods only when it documents itself and each of its fields; a closed type documents nothing.
    #[test]
    fn a_type_open_to_mods_is_documented() {
        for kind in KINDS {
            if kind.moddable {
                assert!(!kind.summary.is_empty(), "{} has no summary", kind.name);
                for field in kind.fields {
                    assert!(!field.doc.is_empty(), "{}.{} has no documentation", kind.name, field.name);
                }
            } else {
                assert!(kind.summary.is_empty() && kind.fields.is_empty(), "{} is closed but documented", kind.name);
            }
        }
    }

    /// The readers accept the documented fields and refuse any other: the documentation is what the readers check.
    #[test]
    fn the_readers_of_open_types_accept_exactly_the_documented_fields() {
        for kind in KINDS.iter().filter(|kind| kind.moddable) {
            let probe = |field: &str| {
                let source = format!(r#"data:extend {{ {{ type = "{}", name = "probe", {field} = 1 }} }}"#, kind.name);
                Rules::load(&[("probe.luau", source.as_str())]).err().map(|error| error.to_string()).unwrap_or_default()
            };
            let refusal = "is not a field here";
            let error = probe("undocumented_field");
            assert!(error.contains(refusal), "{}: {error}", kind.name);
            for field in kind.fields {
                let error = probe(field.name);
                assert!(!error.contains(refusal), "{}.{}: {error}", kind.name, field.name);
            }
        }
    }
}
