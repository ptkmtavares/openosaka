//! The rules of a world in the Luau VM of `openosaka-rules`: the data stage that declares gates, choices, replacements and
//! scripts ([`data`]), and the run stage that calls the functions they carry with the facts of the moment ([`facts`] for
//! choices, [`actions`] for scripts).

mod actions;
mod data;
mod facts;

pub(crate) use actions::ActionCall;
pub use data::{ChoiceDef, ReplaceDef};
pub(crate) use data::{Declared, MAX_STAGE_RECORDS, RecordDef, ScriptDef, WeightDef};
pub(crate) use facts::{PickCall, with_facts};
pub use openosaka_rules::ScriptError;
pub(crate) use openosaka_rules::Vm;

use openosaka_rules::stage::DataStage;
use std::cell::RefCell;
use std::rc::Rc;

/// Installs `data` and `gates` in the environment of the rules, before the first file runs.
pub(crate) fn install_data_stage(vm: &Vm, declared: &Rc<RefCell<Declared>>) -> Result<DataStage, ScriptError> {
    data::install(vm, declared)
}

/// Ends the data stage: `data` is gone and cannot declare any more, `gates` cannot change, and no function can add a global.
pub(crate) fn finish_data_stage(vm: &Vm, stage: &DataStage) -> Result<(), ScriptError> {
    data::freeze_gates(vm)?;
    stage.finish(vm)
}
