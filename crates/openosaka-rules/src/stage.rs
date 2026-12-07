//! The data stage: `data:extend{...}` declares the prototypes of the rules, once, when a file of them is loaded.
//!
//! A prototype is a table with a `type` and a `name`. The stage hands each one to the declarer of its owner, which
//! validates it and keeps what it needs; the functions a prototype carries stay in the VM as handles. When the stage
//! ends, `data` is taken out of the environment, a handle kept on `extend` declares nothing more, and no function can
//! add a global.

use crate::read::{required_text, tables};
use crate::vm::{ScriptError, Vm};
use mlua::{Table, Value};
use std::cell::Cell;
use std::rc::Rc;

/// The `data` table of the environment of the rules, and whether the stage is still open.
#[derive(Debug)]
pub struct DataStage {
    ended: Rc<Cell<bool>>,
}

impl DataStage {
    /// Installs `data:extend` in the environment of `vm`: each prototype of a list is handed to `declare`, and the first
    /// error ends the file that declared it.
    pub fn install(
        vm: &Vm,
        mut declare: impl FnMut(&Table) -> Result<(), ScriptError> + 'static,
    ) -> Result<Self, ScriptError> {
        let setup = |e| ScriptError::lua("installing the data stage", e);
        let ended = Rc::new(Cell::new(false));
        let over = Rc::clone(&ended);
        let extend = vm
            .lua()
            .create_function_mut(move |_, (_data, list): (Value, Table)| {
                if over.get() {
                    return Err(mlua::Error::runtime("the data stage is over: nothing can be declared"));
                }
                let mut run = || {
                    for prototype in tables(&list, "data:extend")? {
                        declare(&prototype)?;
                    }
                    Ok::<(), ScriptError>(())
                };
                run().map_err(|e| mlua::Error::runtime(e.to_string()))
            })
            .map_err(setup)?;
        let data = vm.lua().create_table().map_err(setup)?;
        data.set("extend", extend).map_err(setup)?;
        vm.env().set("data", data).map_err(setup)?;
        Ok(Self { ended })
    }

    /// Ends the stage: `data` leaves the environment, `extend` refuses any further call and the environment is frozen.
    pub fn finish(&self, vm: &Vm) -> Result<(), ScriptError> {
        self.ended.set(true);
        vm.env().set("data", Value::Nil).map_err(|e| ScriptError::lua("ending the data stage", e))?;
        vm.freeze();
        Ok(())
    }
}

/// What every prototype starts with: its `type`, its non-empty `name`, and the words that name it in an error.
pub fn header(prototype: &Table) -> Result<(String, String, String), ScriptError> {
    let kind = required_text(prototype, "type", "a prototype")?;
    let name = required_text(prototype, "name", &format!("a {kind}"))?;
    if name.is_empty() {
        return Err(ScriptError::invalid(format!("a {kind} has an empty name")));
    }
    let what = format!("{kind} `{name}`");
    Ok((kind, name, what))
}
