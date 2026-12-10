//! The rules of one session as a value.
//!
//! A [`Ruleset`] holds what the data stage declared for a session: the plain tables every crate reads, and the means to
//! load the VM of the rules that carry Luau functions. It is built once and shared by reference; the rows the simulation
//! and the scene derive from it borrow it, and no crate reads rules from a process-wide global. [`Ruleset::builtin`] is
//! the built-in rules, declared once per process and the only ruleset there is.

use crate::declared::Rules;
use crate::tables::{self, TableDefs};
use crate::vm::ScriptError;
use std::sync::LazyLock;

/// The files of the built-in rules, in the order the data stage runs them: the rules that carry Luau functions, then the
/// plain tables. Each reader takes the prototypes of its own types from the one store they all declare in.
pub(crate) const BUILTIN_FILES: [(&str, &str); 14] = [
    ("gates.luau", include_str!("../rules/gates.luau")),
    ("choices.luau", include_str!("../rules/choices.luau")),
    ("scripts_original.luau", include_str!("../rules/scripts_original.luau")),
    ("scripts_openosaka.luau", include_str!("../rules/scripts_openosaka.luau")),
    ("commands.luau", include_str!("../rules/commands.luau")),
    ("items.luau", include_str!("../rules/items.luau")),
    ("registry.luau", include_str!("../rules/registry.luau")),
    ("clothing.luau", include_str!("../rules/clothing.luau")),
    ("sound.luau", include_str!("../rules/sound.luau")),
    ("shop.luau", include_str!("../rules/shop.luau")),
    ("ending.luau", include_str!("../rules/ending.luau")),
    ("catalog.luau", include_str!("../rules/catalog.luau")),
    ("world.luau", include_str!("../rules/world.luau")),
    ("overlay.luau", include_str!("../rules/overlay.luau")),
];

/// The rules of a session: the plain tables, and the files of the rules that carry Luau functions.
#[derive(Debug)]
pub struct Ruleset {
    tables: TableDefs,
    files: &'static [(&'static str, &'static str)],
}

static BUILTIN: LazyLock<Ruleset> = LazyLock::new(builtin);

#[expect(clippy::expect_used, reason = "the embedded files are checked by every run that reads them")]
fn builtin() -> Ruleset {
    Ruleset { tables: tables::load(&BUILTIN_FILES).expect("the built-in tables load"), files: &BUILTIN_FILES }
}

impl Ruleset {
    /// The built-in rules, declared once per process.
    pub fn builtin() -> &'static Self {
        &BUILTIN
    }

    /// The plain tables: items, wardrobe, registered actions, sound cues, shop and ending tuning, catalogs, lighting.
    pub fn tables(&self) -> &TableDefs {
        &self.tables
    }

    /// A VM with the rules that carry Luau functions (gates, choices, replacements, scripts). Each world has its own: a
    /// VM stays on the thread that built it.
    pub fn rules(&self) -> Result<Rules, ScriptError> {
        Rules::load(self.files)
    }
}
