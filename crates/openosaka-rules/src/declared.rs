//! The declaration side of the rules that carry Luau functions: gates, choices, replacements, scripts and the command
//! names the scripts queue.
//!
//! A prototype has a `type` and a `name`: `gate`, `choice`, `choice_stage`, `choice_record`, `replace`, `script` or
//! `command`. The data stage collects the prototypes of every file and lets later files change, remove and place the
//! ones before them ([`crate::stage`]); when the stage has ended, this module reads the final ones. The functions a
//! prototype carries stay in the VM as handles; everything else is read into plain Rust values once, so a bad declaration
//! fails the load. This module owns that reading and the loaded [`Rules`]; the simulation owns the run stage, which
//! calls the handles with the facts and the actor of the moment (`openosaka_sim::choice`, `openosaka_sim::action`). The
//! built-in rules are the Luau files of `rules/` (`gates`, `choices`, `scripts_original`, `scripts_openosaka`,
//! `commands`).
//!
//! - `choice`, `choice_stage`, `choice_record`: weighted choices, their stages and their candidates, and their bounds.
//! - `gate`: named probabilities and the read-only `gates` table.
//! - `replace`: keys that another key replaces, in a `group`.
//! - `script`: action scripts and the effect selecting one has on the actor.
//! - `command`: the names a script may queue.
//! - `rules`: [`Rules`], the loaded declarations and the VM they live in.

mod choice;
mod command;
mod decor;
mod gate;
mod reaction;
mod replace;
mod rules;
mod script;

pub use choice::{ChoiceDef, MAX_STAGE_RECORDS, Outcome, RecordDef, StageDef, WeightDef};
pub use decor::{AmbienceDef, DecorCondition, WindDef};
pub use reaction::ReactionDef;
pub use replace::ReplaceDef;
pub use rules::{FALLBACK, Rules, SECOND_SUPPLIER, SUPPLIER_ASLEEP, SUPPLIER_AWAKE, SUPPLIER_GUARD};
pub use script::{EventDef, ScriptDef, Selection};

use crate::layer::Layer;
use crate::read;
use crate::registry::{Family, family_of};
use crate::stage::{Prototype, Prototypes};
use crate::vm::{RuleFunction, ScriptError, Vm};
use choice::{PendingRecord, PendingStage};
use gate::GateDef;
use mlua::Table;
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

/// Longest unqualified name of a gate, choice, replacement, script or command, in bytes: an identifier, not a sentence.
/// The run stage sizes the words it reads off the Lua stack by it; a mod's `<mod>:<slug>` may be longer.
pub const MAX_NAME: usize = 48;

/// Which prototype a part of a choice is, for the tools that explain a pick.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Declaration {
    /// The prototype's name.
    pub name: String,
    /// The mods whose files declared or changed it, in order; none for the game's own.
    pub mods: Vec<String>,
}

/// What the data stage declared.
#[derive(Debug, Default)]
pub(crate) struct Declared {
    gates: BTreeMap<String, GateDef>,
    choices: BTreeMap<String, ChoiceDef>,
    /// The replacements of the timed script chosen ([`SECOND_SUPPLIER`]), in declaration order.
    replaces: Vec<ReplaceDef>,
    scripts: Vec<ScriptDef>,
    /// The conditions of room decorations, in declaration order.
    decor: Vec<DecorCondition>,
    /// The loops of the mods, in declaration order.
    ambiences: Vec<AmbienceDef>,
    /// The winds of the mods, in declaration order.
    winds: Vec<WindDef>,
    /// The reactions, in declaration order.
    reactions: Vec<ReactionDef>,
    /// The command names scripts may queue, each shared by every command queued under it.
    commands: HashSet<Arc<str>>,
    /// The choices, stages and records read so far; [`Declared::assemble_choices`] puts them together.
    choice_names: Vec<String>,
    stages: Vec<PendingStage>,
    records: Vec<PendingRecord>,
}

impl Declared {
    /// Installs the read-only `gates` table in the environment of the rules, before the first file runs.
    pub(crate) fn install(vm: &Vm) -> Result<Table, ScriptError> {
        gate::install_table(vm)
    }

    /// Reads the prototypes of the rules that carry functions, in order, and puts the choices together; the other
    /// families are left to their own reader. `gates` is what [`Declared::install`] returned: it is filled with the
    /// gates read, and the VM is frozen, so no function can add a global afterwards.
    pub(crate) fn read(vm: &Vm, gates: &Table, prototypes: &Prototypes) -> Result<Self, ScriptError> {
        let mut declared = Self::default();
        for prototype in prototypes.iter().filter(|p| family_of(&p.kind) == Some(Family::Rules)) {
            let what = format!("{} `{}`", prototype.kind, prototype.name);
            let declaration = || Declaration { name: prototype.name.clone(), mods: prototypes.mods_of(prototype) };
            declared
                .declare(gates, prototype, declaration, &what)
                .map_err(|e| e.located(&prototypes.whereabouts(prototype)))?;
        }
        declared.assemble_choices()?;
        vm.freeze();
        Ok(declared)
    }

    /// Fails on a choice record key or a replacement key that `has_script` does not know: a typo would load and play as
    /// nothing, because the original's dispatch expands an unknown key to no command.
    pub(crate) fn check_keys(&self, has_script: impl Fn(&str) -> bool) -> Result<(), ScriptError> {
        let unknown = |key: &str, whose: &str| {
            Err(ScriptError::invalid(format!("{whose} names the key `{key}`, which no script has")))
        };
        for (name, choice) in &self.choices {
            for record in choice.stages.iter().flat_map(|stage| &stage.records) {
                if let Outcome::Script(key) = &record.outcome
                    && !has_script(key)
                {
                    return unknown(key, &format!("the choice `{name}`"));
                }
            }
        }
        for replace in &self.replaces {
            for key in [&replace.from, &replace.to] {
                if !has_script(key) {
                    return unknown(key, &format!("the replacement of `{}`", replace.from));
                }
            }
        }
        Ok(())
    }

    fn declare(
        &mut self,
        gates: &Table,
        prototype: &Prototype,
        declaration: impl FnOnce() -> Declaration,
        what: &str,
    ) -> Result<(), ScriptError> {
        let (table, name) = (&prototype.table, prototype.name.as_str());
        match prototype.kind.as_str() {
            "gate" => self.declare_gate(gates, table, name, what),
            "choice" => self.declare_choice(table, name, what),
            "choice_stage" => self.declare_choice_stage(prototype, declaration(), what),
            "choice_record" => self.declare_choice_record(prototype, declaration(), what),
            "replace" => self.declare_replace(prototype, declaration(), what),
            "script" => self.declare_script(prototype, what),
            "command" => self.declare_command(table, name, what),
            "decor_visibility" => self.declare_decor_visibility(prototype, what),
            "ambience" => self.declare_ambience(prototype, what),
            "wind" => self.declare_wind(prototype, what),
            "reaction" => self.declare_reaction(prototype, what),
            kind => Err(ScriptError::invalid(format!("{what}: the type `{kind}` is not read by the rules"))),
        }
    }
}

/// The function `field` of `prototype` holds, if it holds anything, with the mod file accountable for it.
fn rule_function(prototype: &Prototype, field: &str, what: &str) -> Result<Option<RuleFunction>, ScriptError> {
    Ok(read::function(&prototype.table, field, what)?
        .map(|function| RuleFunction { function, mod_file: prototype.mod_file_of(field).cloned() }))
}

/// Fails unless `name` is a mod's `<mod>:<slug>` or an identifier of at most [`MAX_NAME`] bytes, lowercase letters,
/// digits and `_`, with capitals when `allow_capitals`: the spelling of a script or a command is the original's.
fn check_name(what: &str, name: &str, allow_capitals: bool) -> Result<(), ScriptError> {
    if let Some((namespace, slug)) = name.split_once(':') {
        if openosaka_content::is_valid_slug(namespace) && openosaka_content::is_valid_slug(slug) {
            return Ok(());
        }
        return Err(ScriptError::invalid(format!(
            "{what}: the name is not `<mod>:<slug>`, each part up to {} lowercase letters, digits, `-` and `_`",
            openosaka_content::MAX_SLUG_LEN
        )));
    }
    if name.len() > MAX_NAME {
        return Err(ScriptError::invalid(format!(
            "{what}: the name is {} bytes long, and at most {MAX_NAME} are allowed",
            name.len()
        )));
    }
    let valid = !name.is_empty()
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
