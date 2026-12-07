//! The declaration side of the rules that carry Luau functions: gates, choices, replacements, scripts and the command
//! names the scripts queue.
//!
//! `data:extend{...}` declares a prototype with a `type`: `gate`, `choice`, `replace`, `script` or `command`. The
//! functions a prototype carries stay in the VM as handles; everything else is read into plain Rust values once, so a bad
//! declaration fails the load. This module owns that reading and the loaded [`Rules`]; the simulation owns the run stage,
//! which calls the handles with the facts and the actor of the moment (`openosaka_sim::choice`, `openosaka_sim::action`).
//! The built-in rules are the Luau files of `rules/` (`gates`, `choices`, `scripts_original`, `scripts_openosaka`,
//! `commands`).
//!
//! - `choice`: weighted choices and their bounds.
//! - `gate`: named probabilities and the read-only `gates` table.
//! - `replace`: keys that another key replaces.
//! - `script`: action scripts and the effect selecting one has on the actor.
//! - `command`: the names a script may queue.
//! - `ruleset`: [`Rules`], the loaded declarations and the VM they live in.

mod choice;
mod command;
mod gate;
mod replace;
mod ruleset;
mod script;

pub use choice::{ChoiceDef, MAX_STAGE_RECORDS, RecordDef, StageDef, WeightDef};
pub use replace::ReplaceDef;
pub use ruleset::{FALLBACK, Rules, SECOND_SUPPLIER, SUPPLIER_ASLEEP, SUPPLIER_AWAKE, SUPPLIER_GUARD};
pub use script::{ScriptDef, Selection};

use crate::layer::Layer;
use crate::read;
use crate::stage::{DataStage, header};
use crate::vm::{ScriptError, Vm};
use gate::GateDef;
use mlua::Table;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

/// Longest name of a gate, choice, replacement, script or command, in bytes: an identifier, not a sentence. The run stage
/// sizes the words it reads off the Lua stack by it.
pub const MAX_NAME: usize = 48;

/// What the data stage declared.
#[derive(Debug, Default)]
pub(crate) struct Declared {
    gates: BTreeMap<String, GateDef>,
    choices: BTreeMap<String, ChoiceDef>,
    replaces: BTreeMap<String, Vec<ReplaceDef>>,
    scripts: Vec<ScriptDef>,
    /// The command names scripts may queue, each shared by every command queued under it.
    commands: HashSet<Arc<str>>,
}

impl Declared {
    /// Installs `data:extend` and `gates` in the environment of the rules, before the first file runs.
    pub(crate) fn install(vm: &Vm, declared: &Rc<RefCell<Self>>) -> Result<DataStage, ScriptError> {
        let gates = gate::install_table(vm)?;
        let declared = Rc::clone(declared);
        DataStage::install(vm, move |prototype| declared.borrow_mut().declare(&gates, prototype))
    }

    /// Ends the data stage: `data` is gone and cannot declare any more, `gates` cannot change, and no function can add a
    /// global.
    pub(crate) fn finish(vm: &Vm, stage: &DataStage) -> Result<(), ScriptError> {
        gate::freeze_table(vm)?;
        stage.finish(vm)
    }

    /// Fails on a choice record key or a replacement key that `has_script` does not know: a typo would load and play as
    /// nothing, because the original's dispatch expands an unknown key to no command.
    pub(crate) fn check_keys(&self, has_script: impl Fn(&str) -> bool) -> Result<(), ScriptError> {
        let unknown = |key: &str, whose: &str| {
            Err(ScriptError::invalid(format!("{whose} names the key `{key}`, which no script has")))
        };
        for (name, choice) in &self.choices {
            for record in choice.stages.iter().flat_map(|stage| &stage.records) {
                if !has_script(&record.key) {
                    return unknown(&record.key, &format!("the choice `{name}`"));
                }
            }
        }
        for (name, replaces) in &self.replaces {
            for replace in replaces {
                for key in [&replace.from, &replace.to] {
                    if !has_script(key) {
                        return unknown(key, &format!("the replacement `{name}`"));
                    }
                }
            }
        }
        Ok(())
    }

    fn declare(&mut self, gates: &Table, prototype: &Table) -> Result<(), ScriptError> {
        let (kind, name, what) = header(prototype)?;
        match kind.as_str() {
            "gate" => self.declare_gate(gates, prototype, &name, &what),
            "choice" => self.declare_choice(prototype, &name, &what),
            "replace" => self.declare_replace(prototype, &name, &what),
            "script" => self.declare_script(prototype, &name, &what),
            "command" => self.declare_command(prototype, &name, &what),
            _ => Err(ScriptError::invalid(format!(
                "{what}: the type `{kind}` is not one of gate, choice, replace, script or command"
            ))),
        }
    }
}

/// Fails unless `name` is a lowercase identifier (digits and `_` after the first letter included), or one with capitals
/// when `allow_capitals`: the spelling of a script or a command is the original's.
fn check_name(what: &str, name: &str, allow_capitals: bool) -> Result<(), ScriptError> {
    let valid = !name.is_empty()
        && name.len() <= MAX_NAME
        && name.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || (allow_capitals && b.is_ascii_uppercase())
        });
    if valid {
        Ok(())
    } else {
        Err(ScriptError::invalid(format!("{what}: the name is not made of letters, digits and `_`")))
    }
}

/// Fails unless the prototype says, in `source`, where its values come from.
fn require_source(prototype: &Table, what: &str) -> Result<(), ScriptError> {
    let source = read::text(prototype, "source", what)?;
    if source.is_none_or(|text| text.trim().is_empty()) {
        return Err(ScriptError::invalid(format!("{what}: `source` says nothing")));
    }
    Ok(())
}

/// The layer the prototype names; the original's when it names none.
fn layer_of(prototype: &Table, what: &str) -> Result<Layer, ScriptError> {
    match read::text(prototype, "layer", what)? {
        None => Ok(Layer::Original),
        Some(name) => Layer::from_name(&name)
            .ok_or_else(|| ScriptError::invalid(format!("{what}: the layer `{name}` is not original or openosaka"))),
    }
}
