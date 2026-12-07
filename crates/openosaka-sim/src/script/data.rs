//! The data stage: `data:extend{...}` declares the prototypes of the rules, and the engine validates and keeps them.
//!
//! A prototype is a table with a `type`: `gate`, `choice`, `replace` or `script` for the rules, `item`, `accessory`,
//! `action`, `garment`, `alternative`, `sound_cue`, `sound_element`, `cue`, `shop` or `ending` for the plain tables. The functions they carry stay in the VM as handles;
//! everything else is read into plain Rust values here, once, so a bad declaration fails the load.

use super::read::{self, only_fields, required_text};
use super::{ScriptError, tables};
use crate::action::Selection;
use crate::layer::Layer;
use mlua::{Function, Lua, Table, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

/// Most records one stage may hold. The engine picks among them without allocating, in a fixed array this size.
pub(crate) const MAX_STAGE_RECORDS: usize = 32;
/// Most stages one choice may hold.
const MAX_STAGES: usize = 8;
/// Largest total of the fixed weights of a stage. A weight is compared with a 15-bit draw scaled to the total, so a total
/// past the draw's range has no meaning.
const MAX_FIXED_WEIGHT: i32 = 32_767;
/// Longest name of a gate, choice, replacement or script, in bytes: an identifier, not a sentence.
const MAX_SCRIPT_NAME: usize = 48;

/// A named probability: the bound a normalized draw is compared with.
#[derive(Debug, Clone, Copy)]
pub(crate) struct GateDef {
    pub(crate) bound: f64,
}

/// The weight of a record in the scan.
#[derive(Debug, Clone)]
pub(crate) enum WeightDef {
    /// A whole number.
    Fixed(i32),
    /// A function of the facts, truncated to a whole number.
    Computed(Function),
}

/// One candidate of a stage.
#[derive(Debug, Clone)]
pub(crate) struct RecordDef {
    /// The key answered when this record is picked; empty for "no script".
    pub(crate) key: String,
    pub(crate) weight: WeightDef,
    /// The record is a candidate only while this returns true.
    pub(crate) when: Option<Function>,
    pub(crate) layer: Layer,
}

/// One stage of a choice: the first whose `when` holds is the one used.
#[derive(Debug, Clone)]
pub(crate) struct StageDef {
    pub(crate) when: Option<Function>,
    /// Whether the pick draws; a stage that does not draw answers its first candidate.
    pub(crate) draw: bool,
    pub(crate) records: Vec<RecordDef>,
}

/// A named weighted choice.
#[derive(Debug, Clone)]
pub struct ChoiceDef {
    pub(crate) stages: Vec<StageDef>,
}

/// A key that another key replaces when a condition holds; the replacement costs one draw.
#[derive(Debug, Clone)]
pub struct ReplaceDef {
    pub(crate) from: String,
    pub(crate) when: Option<Function>,
    pub(crate) to: String,
}

/// An action script: the commands of one key.
#[derive(Debug, Clone)]
pub(crate) struct ScriptDef {
    pub(crate) name: Arc<str>,
    pub(crate) run: Function,
    /// What selecting the script does to the actor.
    pub(crate) effect: Selection,
}

/// What a data stage declares: the rules of a world, or the plain tables of the process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    Rules,
    Tables,
}

/// What the data stage declared.
#[derive(Debug)]
pub(crate) struct Declared {
    scope: Scope,
    /// Set when the stage is over: a function kept from it can no longer declare.
    ended: bool,
    pub(crate) tables: super::tables::TableDefs,
    pub(crate) gates: BTreeMap<String, GateDef>,
    pub(crate) choices: BTreeMap<String, ChoiceDef>,
    pub(crate) replaces: BTreeMap<String, Vec<ReplaceDef>>,
    pub(crate) scripts: Vec<ScriptDef>,
}

impl Declared {
    pub(crate) fn new(scope: Scope) -> Self {
        Self {
            scope,
            ended: false,
            tables: super::tables::TableDefs::default(),
            gates: BTreeMap::new(),
            choices: BTreeMap::new(),
            replaces: BTreeMap::new(),
            scripts: Vec::new(),
        }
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

    /// Takes the declarations out of the cell the VM's `extend` still holds; what stays declares nothing more if the stage
    /// is over.
    pub(crate) fn take(&mut self) -> Self {
        let mut left = Self::new(self.scope);
        left.ended = self.ended;
        std::mem::replace(self, left)
    }
}

/// Installs `data` (with `extend`) and `gates` in the environment of the rules.
pub(crate) fn install(lua: &Lua, env: &Table, declared: &Rc<RefCell<Declared>>) -> Result<(), ScriptError> {
    let setup = |e| ScriptError::lua("installing the data stage", e);
    let gates = lua.create_table().map_err(setup)?;
    // A script that reads a gate nobody declared fails with its name, not with a comparison against nil.
    let unknown = lua
        .create_function(|_, (_gates, name): (Value, String)| -> mlua::Result<()> {
            Err(mlua::Error::runtime(format!("the rules declare no gate `{name}`")))
        })
        .map_err(setup)?;
    let metatable = lua.create_table().map_err(setup)?;
    metatable.set("__index", unknown).map_err(setup)?;
    gates.set_metatable(Some(metatable)).map_err(setup)?;
    env.set("gates", gates.clone()).map_err(setup)?;
    let data = lua.create_table().map_err(setup)?;
    let declared = Rc::clone(declared);
    let extend = lua
        .create_function(move |_, (_data, list): (Value, Table)| {
            let mut declared = declared.borrow_mut();
            if declared.ended {
                return Err(mlua::Error::runtime("the data stage is over: nothing can be declared"));
            }
            let mut run = || {
                for prototype in read::tables(&list, "data:extend")? {
                    declare(&mut declared, &gates, &prototype)?;
                }
                Ok::<(), ScriptError>(())
            };
            run().map_err(|e| mlua::Error::runtime(e.to_string()))
        })
        .map_err(setup)?;
    data.set("extend", extend).map_err(setup)?;
    env.set("data", data).map_err(setup)?;
    Ok(())
}

/// Ends the data stage: `data` is taken out of the environment, a handle kept on `extend` declares nothing more, and
/// `gates` cannot change.
pub(crate) fn finish(env: &Table, declared: &Rc<RefCell<Declared>>) -> Result<(), ScriptError> {
    let end = |e| ScriptError::lua("ending the data stage", e);
    declared.borrow_mut().ended = true;
    let gates: Table = env.get("gates").map_err(end)?;
    gates.set_readonly(true);
    env.set("data", Value::Nil).map_err(end)
}

fn declare(declared: &mut Declared, gates: &Table, prototype: &Table) -> Result<(), ScriptError> {
    let kind = required_text(prototype, "type", "a prototype")?;
    let name = required_text(prototype, "name", &format!("a {kind}"))?;
    if name.is_empty() {
        return Err(ScriptError::invalid(format!("a {kind} has an empty name")));
    }
    let what = format!("{kind} `{name}`");
    let Some(scope) = scope_of(&kind) else {
        return Err(ScriptError::invalid(format!(
            "{what}: the type `{kind}` is not one of gate, choice, replace, script, item, accessory, action, garment, alternative, sound_cue, sound_element, cue, shop, ending"
        )));
    };
    if scope != declared.scope {
        return Err(ScriptError::invalid(match declared.scope {
            Scope::Rules => format!("{what}: this file declares rules, and a {kind} belongs to the tables"),
            Scope::Tables => format!("{what}: this file declares tables, and a {kind} belongs to the rules"),
        }));
    }
    match kind.as_str() {
        "gate" => declare_gate(declared, gates, prototype, &name, &what),
        "choice" => declare_choice(declared, prototype, &name, &what),
        "replace" => declare_replace(declared, prototype, &name, &what),
        "script" => declare_script(declared, prototype, &name, &what),
        "item" => tables::declare_item(&mut declared.tables, prototype, &name, &what),
        "accessory" => tables::declare_accessory(&mut declared.tables, prototype, &name, &what),
        "action" => tables::declare_action(&mut declared.tables, prototype, &name, &what),
        "garment" => tables::declare_garment(&mut declared.tables, prototype, &name, &what),
        "alternative" => tables::declare_alternative(&mut declared.tables, prototype, &name, &what),
        "sound_cue" => tables::declare_sound_cue(&mut declared.tables, prototype, &name, &what),
        "sound_element" => tables::declare_sound_element(&mut declared.tables, prototype, &name, &what),
        "cue" => tables::declare_cue(&mut declared.tables, prototype, &name, &what),
        "shop" => tables::declare_shop(&mut declared.tables, prototype, &what),
        "ending" => tables::declare_ending(&mut declared.tables, prototype, &what),
        _ => Err(ScriptError::invalid(format!("{what}: the type `{kind}` has no reader"))),
    }
}

/// Which data stage declares the prototypes of `kind`.
fn scope_of(kind: &str) -> Option<Scope> {
    match kind {
        "gate" | "choice" | "replace" | "script" => Some(Scope::Rules),
        "item" | "accessory" | "action" | "garment" | "alternative" | "sound_cue" | "sound_element" | "cue"
        | "shop" | "ending" => Some(Scope::Tables),
        _ => None,
    }
}

fn check_name(what: &str, name: &str, allow_capitals: bool) -> Result<(), ScriptError> {
    let valid = !name.is_empty()
        && name.len() <= MAX_SCRIPT_NAME
        && name.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || (allow_capitals && b.is_ascii_uppercase())
        });
    if valid {
        Ok(())
    } else {
        Err(ScriptError::invalid(format!("{what}: the name is not made of letters, digits and `_`")))
    }
}

fn require_source(prototype: &Table, what: &str) -> Result<(), ScriptError> {
    let source = read::text(prototype, "source", what)?;
    if source.is_none_or(|text| text.trim().is_empty()) {
        return Err(ScriptError::invalid(format!("{what}: `source` says nothing")));
    }
    Ok(())
}

fn layer_of(prototype: &Table, what: &str) -> Result<Layer, ScriptError> {
    match read::text(prototype, "layer", what)? {
        None => Ok(Layer::Original),
        Some(name) => Layer::from_name(&name)
            .ok_or_else(|| ScriptError::invalid(format!("{what}: the layer `{name}` is not original or openosaka"))),
    }
}

fn declare_gate(
    declared: &mut Declared,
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
    // A single is read as binary32 and widened, as the original's `FCOMPS` tests compare; `chance_f64` is the one bound
    // the original compares in double precision.
    let bound = match (single, double) {
        (Some(single), None) => f64::from(single as f32),
        (None, Some(double)) => double,
        _ => return Err(ScriptError::invalid(format!("{what}: give exactly one of `chance` and `chance_f64`"))),
    };
    if !(0.0..=1.0).contains(&bound) {
        return Err(ScriptError::invalid(format!("{what}: the chance {bound} is not in 0..=1")));
    }
    if declared.gates.insert(name.to_owned(), GateDef { bound }).is_some() {
        return Err(ScriptError::invalid(format!("{what} is declared twice")));
    }
    gates.set(name, bound).map_err(|e| ScriptError::lua(what, e))
}

fn declare_choice(declared: &mut Declared, prototype: &Table, name: &str, what: &str) -> Result<(), ScriptError> {
    only_fields(prototype, &["type", "name", "source", "stages"], what)?;
    check_name(what, name, false)?;
    require_source(prototype, what)?;
    let stage_tables = read::required_table(prototype, "stages", what)?;
    let mut stages = Vec::new();
    for stage in read::tables(&stage_tables, what)? {
        stages.push(read_stage(&stage, &format!("{what}, stage {}", stages.len() + 1))?);
    }
    if stages.is_empty() || stages.len() > MAX_STAGES {
        return Err(ScriptError::invalid(format!(
            "{what}: {} stages, from 1 to {MAX_STAGES} are allowed",
            stages.len()
        )));
    }
    let last = stages.len() - 1;
    for (index, stage) in stages.iter().enumerate() {
        if index != last && stage.when.is_none() {
            return Err(ScriptError::invalid(format!(
                "{what}, stage {}: has no condition but is not the last stage",
                index + 1
            )));
        }
    }
    if stages[last].when.is_some() {
        return Err(ScriptError::invalid(format!(
            "{what}: the last stage has a condition: some state would have no stage"
        )));
    }
    if declared.choices.insert(name.to_owned(), ChoiceDef { stages }).is_some() {
        return Err(ScriptError::invalid(format!("{what} is declared twice")));
    }
    Ok(())
}

fn read_stage(stage: &Table, what: &str) -> Result<StageDef, ScriptError> {
    only_fields(stage, &["when", "draw", "records"], what)?;
    let when = read::function(stage, "when", what)?;
    let draw = read::flag(stage, "draw", what)?;
    let record_tables = read::required_table(stage, "records", what)?;
    let mut records = Vec::new();
    let mut total = 0_i32;
    for record in read::tables(&record_tables, what)? {
        only_fields(&record, &["key", "weight", "when", "layer"], what)?;
        let key = required_text(&record, "key", what)?;
        let here = format!("{what}, record `{key}`");
        let weight = match record.get::<Value>("weight").map_err(|e| ScriptError::lua(&here, e))? {
            Value::Function(function) => WeightDef::Computed(function),
            Value::Integer(weight) => fixed_weight(weight, &here, &mut total)?,
            Value::Number(weight) if weight.fract() == 0.0 => fixed_weight(weight as i64, &here, &mut total)?,
            other => {
                return Err(ScriptError::invalid(format!(
                    "{here}: `weight` is a {}, not a whole number or a function",
                    other.type_name()
                )));
            }
        };
        records.push(RecordDef {
            key,
            weight,
            when: read::function(&record, "when", &here)?,
            layer: layer_of(&record, &here)?,
        });
    }
    if records.is_empty() || records.len() > MAX_STAGE_RECORDS {
        return Err(ScriptError::invalid(format!(
            "{what}: {} records, from 1 to {MAX_STAGE_RECORDS} are allowed",
            records.len()
        )));
    }
    // A pick among no record has no answer: one record always holds, whatever the actor and the layers played.
    let always =
        |r: &RecordDef| r.layer == Layer::Original && r.when.is_none() && matches!(r.weight, WeightDef::Fixed(_));
    if !records.iter().any(always) {
        return Err(ScriptError::invalid(format!("{what}: no record of the original layer always holds")));
    }
    Ok(StageDef { when, draw: draw.unwrap_or(true), records })
}

fn fixed_weight(weight: i64, what: &str, total: &mut i32) -> Result<WeightDef, ScriptError> {
    let weight = i32::try_from(weight).ok().filter(|w| (1..=MAX_FIXED_WEIGHT).contains(w)).ok_or_else(|| {
        ScriptError::invalid(format!("{what}: weighs {weight}, from 1 to {MAX_FIXED_WEIGHT} is allowed"))
    })?;
    *total += weight;
    if *total > MAX_FIXED_WEIGHT {
        return Err(ScriptError::invalid(format!("{what}: the fixed weights add up past {MAX_FIXED_WEIGHT}")));
    }
    Ok(WeightDef::Fixed(weight))
}

fn declare_replace(declared: &mut Declared, prototype: &Table, name: &str, what: &str) -> Result<(), ScriptError> {
    only_fields(prototype, &["type", "name", "from", "to", "when"], what)?;
    check_name(what, name, false)?;
    let from = required_text(prototype, "from", what)?;
    let to = required_text(prototype, "to", what)?;
    if from.is_empty() || to.is_empty() {
        return Err(ScriptError::invalid(format!("{what}: names an empty key")));
    }
    let when = read::function(prototype, "when", what)?;
    declared.replaces.entry(name.to_owned()).or_default().push(ReplaceDef { from, when, to });
    Ok(())
}

fn declare_script(declared: &mut Declared, prototype: &Table, name: &str, what: &str) -> Result<(), ScriptError> {
    only_fields(prototype, &["type", "name", "run", "effect"], what)?;
    check_name(what, name, true)?;
    let Some(run) = read::function(prototype, "run", what)? else {
        return Err(ScriptError::invalid(format!("{what}: `run` is missing")));
    };
    let effect = match read::text(prototype, "effect", what)? {
        None => Selection::Other,
        Some(effect) => Selection::from_name(&effect)
            .ok_or_else(|| ScriptError::invalid(format!("{what}: the effect `{effect}` is not one the actor has")))?,
    };
    let known: HashSet<&str> = declared.scripts.iter().map(|script| &*script.name).collect();
    if known.contains(name) {
        return Err(ScriptError::invalid(format!("{what} is declared twice")));
    }
    declared.scripts.push(ScriptDef { name: Arc::from(name), run, effect });
    Ok(())
}
