//! How a prototype type is declared: its reader, its fields and the values they hold.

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
    /// A whole number.
    Whole,
    /// A list of this many numbers.
    Numbers(usize),
    /// A list of `{ material, texture }` pairs, each written as two strings.
    Pairs,
    /// The name of a scene node of the models the game loads.
    Node,
    /// The name of a clip group of the content.
    ClipGroup,
    /// One of the cue keys of the game's audio dispatch.
    CueKey,
    /// A list of this many lists of this many numbers each.
    Rows(usize, usize),
    /// A list of this many strings.
    Texts(usize),
    /// A list of strings.
    Words,
    /// The events of an action.
    Events,
    /// A boolean or a string, as the `default` of an option is.
    OptionDefault,
    /// The name of a model of the content.
    Model,
    /// The catalog name of an image of the content, in upper case.
    CatalogTexture,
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

/// A type mods may not use.
pub(super) const fn closed(name: &'static str) -> Kind {
    Kind { name, family: Family::Tables, moddable: false, summary: "", fields: &[] }
}

pub(super) const fn field(name: &'static str, shape: Shape, required: bool, doc: &'static str) -> Field {
    Field { name, shape, required, doc }
}
