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

/// The rules of a session: the plain tables, and the built-in files of the rules that carry Luau functions.
#[derive(Debug)]
pub struct Ruleset {
    tables: TableDefs,
}

static BUILTIN: LazyLock<Ruleset> = LazyLock::new(builtin);

#[expect(clippy::expect_used, reason = "the embedded files are checked by every run that reads them")]
fn builtin() -> Ruleset {
    Ruleset { tables: tables::load_builtin().expect("the built-in tables load") }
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

    /// A VM with the built-in rules that carry Luau functions (gates, choices, replacements, scripts). Each world has its
    /// own: a VM stays on the thread that built it.
    pub fn rules(&self) -> Result<Rules, ScriptError> {
        Rules::load_builtin()
    }
}
