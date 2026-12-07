//! Gates: named probabilities a script or a condition compares a draw with, declared by the data stage and read through
//! the read-only `gates` table of the environment.

use super::{Declared, check_name, layer_of, require_source};
use crate::read::{self, only_fields, required_text};
use crate::vm::{ScriptError, Vm};
use mlua::{Table, Value};

/// A named probability: the bound a normalized draw is compared with.
#[derive(Debug, Clone, Copy)]
pub(super) struct GateDef {
    pub(super) bound: f64,
}

/// Installs the `gates` table: a gate nobody declared fails with its name, not with a comparison against nil.
pub(super) fn install_table(vm: &Vm) -> Result<Table, ScriptError> {
    let lua = vm.lua();
    let setup = |e| ScriptError::lua("installing the data stage", e);
    let gates = lua.create_table().map_err(setup)?;
    let unknown = lua
        .create_function(|_, (_gates, name): (Value, String)| -> mlua::Result<()> {
            Err(mlua::Error::runtime(format!("the rules declare no gate `{name}`")))
        })
        .map_err(setup)?;
    let metatable = lua.create_table().map_err(setup)?;
    metatable.set("__index", unknown).map_err(setup)?;
    gates.set_metatable(Some(metatable)).map_err(setup)?;
    vm.env().set("gates", gates.clone()).map_err(setup)?;
    Ok(gates)
}

/// Makes `gates` read-only: a gate is declared by the data stage and read by the run stage.
pub(super) fn freeze_table(vm: &Vm) -> Result<(), ScriptError> {
    let gates: Table = vm.env().get("gates").map_err(|e| ScriptError::lua("ending the data stage", e))?;
    gates.set_readonly(true);
    Ok(())
}

impl Declared {
    pub(super) fn declare_gate(
        &mut self,
        gates: &Table,
        prototype: &Table,
        name: &str,
        what: &str,
    ) -> Result<(), ScriptError> {
        only_fields(prototype, &["type", "name", "source", "layer", "chance", "chance_f64"], what)?;
        check_name(what, name, false)?;
        require_source(prototype, what)?;
        // The layer is required: a gate says whose draw it is.
        required_text(prototype, "layer", what)?;
        layer_of(prototype, what)?;
        let single = read::number(prototype, "chance", what)?;
        let double = read::number(prototype, "chance_f64", what)?;
        // A single is read as binary32 and widened, as the original's `FCOMPS` tests compare; `chance_f64` is the one
        // bound the original compares in double precision.
        let bound = match (single, double) {
            (Some(single), None) => f64::from(single as f32),
            (None, Some(double)) => double,
            _ => return Err(ScriptError::invalid(format!("{what}: give exactly one of `chance` and `chance_f64`"))),
        };
        if !(0.0..=1.0).contains(&bound) {
            return Err(ScriptError::invalid(format!("{what}: the chance {bound} is not in 0..=1")));
        }
        if self.gates.insert(name.to_owned(), GateDef { bound }).is_some() {
            return Err(ScriptError::invalid(format!("{what} is declared twice")));
        }
        gates.set(name, bound).map_err(|e| ScriptError::lua(what, e))
    }

    /// The bound of the gate `name`.
    pub(super) fn gate_bound(&self, name: &str) -> Option<f64> {
        self.gates.get(name).map(|gate| gate.bound)
    }

    /// The name of every gate.
    pub(super) fn gate_names(&self) -> impl Iterator<Item = &str> {
        self.gates.keys().map(String::as_str)
    }
}
