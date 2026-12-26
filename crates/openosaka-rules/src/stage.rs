//! The data stage: the files of the rules declare, change and remove prototypes in a store, once, when a world's rules
//! are loaded; when the last file has run, the store is read.
//!
//! A prototype is a table with a `type` and a `name`; the pair identifies it. Three calls reach the store from a file:
//!
//! - `data:extend { prototype, ... }` adds prototypes. A name already taken by the same type is an error. A prototype may
//!   carry `after = "<name>"` or `before = "<name>"` to take the place next to a prototype of its type instead of the end.
//! - `data:modify { type = ..., name = ..., field = value, ..., unset = { "field", ... } }` sets fields of a prototype
//!   (a field is replaced as a whole) and removes the fields `unset` names.
//! - `data:remove { type = ..., name = ... }` removes a prototype.
//!
//! The store keeps the order of the declarations, which is meaning in several types (the registry's construction order,
//! the wardrobe's order, the order of the draws). Nothing is read until the stage ends: every file sees the prototypes
//! as the files before it left them, and the readers of each type (`declared`, `tables`) see the final ones. When the
//! stage ends, `data` is taken out of the environment, so a handle kept on `extend` changes nothing afterwards.

use crate::read::{only_fields, required_text, tables, text};
use crate::registry;
use crate::vm::{ScriptError, Vm};
use mlua::{Table, Value};
use openosaka_content::ModRules;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// A file of the rules: the game's or a mod's.
#[derive(Debug, Clone, Copy)]
pub struct SourceFile<'a> {
    /// The mod that owns the file, `None` for the game's own rules. A mod may only touch the types that are open to mods.
    pub owner: Option<&'a ModRules>,
    /// The name errors give the file.
    pub name: &'a str,
    /// The Luau text.
    pub source: &'a str,
}

impl<'a> SourceFile<'a> {
    /// A file of the game's own rules.
    pub const fn builtin(name: &'a str, source: &'a str) -> Self {
        Self { owner: None, name, source }
    }
}

/// What a call did to a prototype.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    /// `data:extend` added it.
    Add,
    /// `data:modify` changed it.
    Modify,
    /// `data:remove` removed it.
    Remove,
}

/// One call of a mod's file on a prototype: the record `mod list` reads to tell what a mod changes and where two mods
/// meet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Touch {
    /// The mod that made the call.
    pub owner: String,
    /// What it did.
    pub operation: Operation,
    /// The type of the prototype.
    pub kind: String,
    /// Its name.
    pub name: String,
    /// The fields a `data:modify` set or removed, in the order the call gave them; empty for an add or a remove.
    pub fields: Vec<String>,
    /// The rule file the call ran in, as the loader names it: `<mod>/<file>.luau`.
    pub file: String,
    /// The stable selector of a removed face, for checking clips that still use it.
    pub(crate) removed_face_slot: Option<u32>,
}

/// A prototype of the store, as the readers receive it.
#[derive(Debug, Clone)]
pub struct Prototype {
    /// The type of the prototype (`gate`, `item`, ...).
    pub kind: String,
    /// Its name, which identifies it among the prototypes of its type.
    pub name: String,
    /// The Luau table, in its final state.
    pub table: Table,
    /// The file that declared it.
    pub origin: Rc<str>,
    /// The file that declared it, when it is a mod's.
    declared_by: Option<Arc<str>>,
    /// The functions, and the tables that may hold some, that `data:modify` calls of mods set on it, each with its field
    /// and file, in the order of the calls.
    rewritten: Vec<(String, Arc<str>)>,
}

impl Prototype {
    /// The mod file accountable for what `field` holds: the one that last set a function there, else the one that
    /// declared the prototype; `None` for what the game's own files declared and no mod replaced.
    pub(crate) fn mod_file_of(&self, field: &str) -> Option<&Arc<str>> {
        let rewritten = self.rewritten.iter().rev().find(|(changed, _)| changed == field);
        rewritten.map(|(_, file)| file).or(self.declared_by.as_ref())
    }
}

/// The prototypes that survived the stage, in declaration order, and what the mods did to the store.
#[derive(Debug, Default)]
pub struct Prototypes {
    list: Vec<Prototype>,
    touches: Vec<Touch>,
}

impl Prototypes {
    /// Every prototype in order.
    pub fn iter(&self) -> impl Iterator<Item = &Prototype> {
        self.list.iter()
    }

    /// The calls the mods' files made, in the order they ran.
    pub fn touches(&self) -> &[Touch] {
        &self.touches
    }

    /// The mods whose files declared or changed `prototype`, each once, in the order of their first call; none for one
    /// only the game's own files touch.
    pub(crate) fn mods_of(&self, prototype: &Prototype) -> Vec<String> {
        let mut mods: Vec<String> = Vec::new();
        let touched = self.touches.iter().filter(|touch| touch.kind == prototype.kind && touch.name == prototype.name);
        for touch in touched {
            if !mods.contains(&touch.owner) {
                mods.push(touch.owner.clone());
            }
        }
        mods
    }

    /// Where an error about `prototype` points: the mod file that changed it last, else the file that declared it, which
    /// for a prototype removed and declared again is the second one.
    pub(crate) fn whereabouts(&self, prototype: &Prototype) -> String {
        let last = self.touches.iter().rev().find(|touch| touch.kind == prototype.kind && touch.name == prototype.name);
        match last {
            Some(touch) if touch.operation == Operation::Modify => format!("changed in {}", touch.file),
            _ => format!("declared in {}", prototype.origin),
        }
    }
}

/// The store: entries in slots that stay put, and the order they are read in.
#[derive(Debug, Default)]
struct Store {
    slots: Vec<Option<Prototype>>,
    order: Vec<usize>,
    index: HashMap<(String, String), usize>,
    file: Rc<str>,
    /// The mod whose file is running, `None` while the game's own files run.
    owner: Option<Rc<str>>,
    touches: Vec<Touch>,
}

impl Store {
    fn find(&self, kind: &str, name: &str) -> Option<usize> {
        self.index.get(&(kind.to_owned(), name.to_owned())).copied()
    }

    fn position(&self, slot: usize) -> usize {
        self.order.iter().position(|&placed| placed == slot).unwrap_or(self.order.len())
    }

    fn missing(&self, what: &str, kind: &str, name: &str) -> mlua::Error {
        mlua::Error::runtime(format!("{what}: no {kind} `{name}` is declared"))
    }

    /// Refuses a type a mod may not use, while a mod's file runs.
    fn admit(&self, what: &str, kind: &str) -> mlua::Result<()> {
        match &self.owner {
            Some(owner) if !registry::is_moddable(kind) => Err(mlua::Error::runtime(format!(
                "{what}: the type `{kind}` is not open to mods (mod `{owner}` may use {})",
                registry::moddable_names()
            ))),
            _ => Ok(()),
        }
    }

    fn admit_field(&self, kind: &str, name: &str, field: &str) -> mlua::Result<()> {
        if self.owner.is_none() {
            return Ok(());
        }
        let protected = match kind {
            "face" => field == "slot",
            "action" if !name.contains(':') => field != "group",
            "action" => field == "kind",
            _ => false,
        };
        if protected {
            return Err(mlua::Error::runtime(format!("data:modify: `{field}` of {kind} `{name}` cannot change")));
        }
        Ok(())
    }

    /// Records a call of a mod's file; the game's own files leave no record.
    fn record(&mut self, operation: Operation, kind: &str, name: &str, fields: Vec<String>) {
        if let Some(owner) = &self.owner {
            self.touches.push(Touch {
                owner: owner.to_string(),
                operation,
                kind: kind.to_owned(),
                name: name.to_owned(),
                fields,
                file: self.file.to_string(),
                removed_face_slot: None,
            });
        }
    }

    fn extend(&mut self, prototype: &Table) -> mlua::Result<()> {
        let invalid = |e: ScriptError| mlua::Error::runtime(e.to_string());
        let (kind, name) = identity(prototype).map_err(invalid)?;
        self.admit("data:extend", &kind)?;
        let after = text(prototype, "after", "a prototype").map_err(invalid)?;
        let before = text(prototype, "before", "a prototype").map_err(invalid)?;
        if !registry::keeps_order(&kind) && (after.is_some() || before.is_some()) {
            let word = if after.is_some() { "after" } else { "before" };
            return Err(mlua::Error::runtime(format!(
                "data:extend: {kind} `{name}`: `{word}` does nothing, as the order of `{kind}` rules has no effect"
            )));
        }
        if let Some(owner) = self.owner.as_deref()
            && registry::namespaced(&kind)
        {
            if !name
                .split_once(':')
                .is_some_and(|(namespace, slug)| namespace == owner && openosaka_content::is_valid_slug(slug))
            {
                return Err(mlua::Error::runtime(format!(
                    "data:extend: {kind} `{name}` must use `{owner}:<slug>`, the slug up to {} lowercase letters, \
                     digits, `-` and `_`",
                    openosaka_content::MAX_SLUG_LEN
                )));
            }
            if kind == "action"
                && !matches!(
                    &*required_text(prototype, "kind", "data:extend of action").map_err(invalid)?,
                    "clip" | "walk" | "wrapper"
                )
            {
                return Err(mlua::Error::runtime(format!(
                    "data:extend: action `{name}` must be a clip, a walk or a wrapper"
                )));
            }
        }
        // The position words are the store's, not a field of the type.
        prototype.set("after", Value::Nil)?;
        prototype.set("before", Value::Nil)?;
        if let Some(&slot) = self.index.get(&(kind.clone(), name.clone())) {
            let first = self.slots[slot].as_ref().map_or("?", |prototype| &*prototype.origin);
            return Err(mlua::Error::runtime(format!(
                "the {kind} `{name}` is declared twice (first in {first}, again in {})",
                self.file
            )));
        }
        let at = match (after, before) {
            (None, None) => self.order.len(),
            (Some(_), Some(_)) => {
                return Err(mlua::Error::runtime(format!("the {kind} `{name}` has both `after` and `before`")));
            }
            (Some(target), None) => {
                let slot = self.find(&kind, &target).ok_or_else(|| {
                    self.missing(&format!("the {kind} `{name}` goes after `{target}`"), &kind, &target)
                })?;
                self.position(slot) + 1
            }
            (None, Some(target)) => {
                let slot = self.find(&kind, &target).ok_or_else(|| {
                    self.missing(&format!("the {kind} `{name}` goes before `{target}`"), &kind, &target)
                })?;
                self.position(slot)
            }
        };
        self.record(Operation::Add, &kind, &name, Vec::new());
        let slot = self.slots.len();
        self.index.insert((kind.clone(), name.clone()), slot);
        self.order.insert(at, slot);
        self.slots.push(Some(Prototype {
            kind,
            name,
            table: prototype.clone(),
            origin: Rc::clone(&self.file),
            declared_by: self.owner.is_some().then(|| Arc::from(&*self.file)),
            rewritten: Vec::new(),
        }));
        Ok(())
    }

    fn modify(&mut self, change: &Table) -> mlua::Result<()> {
        let invalid = |e: ScriptError| mlua::Error::runtime(e.to_string());
        let (kind, name) = identity(change).map_err(invalid)?;
        self.admit("data:modify", &kind)?;
        let what = format!("data:modify of the {kind} `{name}`");
        let slot = self.find(&kind, &name).ok_or_else(|| self.missing(&what, &kind, &name))?;
        let Some(prototype) = self.slots[slot].as_ref() else {
            return Err(self.missing(&what, &kind, &name));
        };
        let target = prototype.table.clone();
        let mut unset = Vec::new();
        let mut changed = Vec::new();
        let mut functions = Vec::new();
        for pair in change.pairs::<Value, Value>() {
            let (key, value) = pair?;
            let Value::String(field) = &key else {
                return Err(mlua::Error::runtime(format!("{what}: a field of a prototype is named by a string")));
            };
            let field = field.to_str()?.to_owned();
            match field.as_str() {
                "type" | "name" => {}
                "after" | "before" => {
                    return Err(mlua::Error::runtime(format!(
                        "{what}: `{field}` places a new prototype, not a changed one"
                    )));
                }
                "unset" => {
                    let Value::Table(list) = &value else {
                        return Err(mlua::Error::runtime(format!("{what}: `unset` is a list of field names")));
                    };
                    for field in list.sequence_values::<String>() {
                        unset.push(field?);
                    }
                }
                _ => {
                    self.admit_field(&kind, &name, &field)?;
                    changed.push(field.clone());
                    if value.is_function() || value.is_table() {
                        functions.push(field.clone());
                    }
                    target.set(field, value)?;
                }
            }
        }
        for field in unset {
            if matches!(field.as_str(), "type" | "name") {
                return Err(mlua::Error::runtime(format!("{what}: `{field}` identifies the prototype and stays")));
            }
            self.admit_field(&kind, &name, &field)?;
            changed.push(field.clone());
            target.set(field, Value::Nil)?;
        }
        if self.owner.is_some()
            && let Some(prototype) = self.slots[slot].as_mut()
        {
            let file: Arc<str> = Arc::from(&*self.file);
            prototype.rewritten.extend(functions.into_iter().map(|field| (field, Arc::clone(&file))));
        }
        self.record(Operation::Modify, &kind, &name, changed);
        Ok(())
    }

    fn remove(&mut self, which: &Table) -> mlua::Result<()> {
        let invalid = |e: ScriptError| mlua::Error::runtime(e.to_string());
        only_fields(which, &["type", "name"], "data:remove").map_err(invalid)?;
        let (kind, name) = identity(which).map_err(invalid)?;
        self.admit("data:remove", &kind)?;
        let slot = self
            .index
            .remove(&(kind.clone(), name.clone()))
            .ok_or_else(|| self.missing("data:remove", &kind, &name))?;
        let face_slot = if kind == "face" {
            self.slots[slot].as_ref().and_then(|prototype| prototype.table.get::<u32>("slot").ok())
        } else {
            None
        };
        self.slots[slot] = None;
        self.order.retain(|&placed| placed != slot);
        self.record(Operation::Remove, &kind, &name, Vec::new());
        if let Some(slot) = face_slot
            && let Some(touch) = self.touches.last_mut()
        {
            touch.removed_face_slot = Some(slot);
        }
        Ok(())
    }
}

/// The type and the name of a prototype, the type being one the rules have.
fn identity(prototype: &Table) -> Result<(String, String), ScriptError> {
    let kind = required_text(prototype, "type", "a prototype")?;
    if !registry::is_kind(&kind) {
        return Err(ScriptError::invalid(format!(
            "a prototype has the type `{kind}`, which is not one of {}",
            registry::moddable_names()
        )));
    }
    let name = required_text(prototype, "name", &format!("a {kind}"))?;
    if name.is_empty() {
        return Err(ScriptError::invalid(format!("a {kind} has an empty name")));
    }
    Ok((kind, name))
}

/// The `data` table of the environment of the rules, and whether the stage is still open.
#[derive(Debug)]
pub struct DataStage {
    store: Rc<RefCell<Store>>,
    ended: Rc<Cell<bool>>,
}

impl DataStage {
    /// Installs `data` in the environment of `vm`, before the first file runs.
    pub fn install(vm: &Vm) -> Result<Self, ScriptError> {
        let setup = |e| ScriptError::lua("installing the data stage", e);
        let store = Rc::new(RefCell::new(Store::default()));
        let ended = Rc::new(Cell::new(false));
        let data = vm.lua().create_table().map_err(setup)?;
        // `data:extend { ... }`: the handle is the table, its first argument.
        let call = |operation: &'static str,
                    run: fn(&mut Store, &Table) -> mlua::Result<()>,
                    list: bool|
         -> Result<mlua::Function, ScriptError> {
            let store = Rc::clone(&store);
            let over = Rc::clone(&ended);
            vm.lua()
                .create_function(move |lua, (_data, argument): (Value, Table)| {
                    if over.get() {
                        return Err(mlua::Error::runtime("the data stage is over: nothing can be declared"));
                    }
                    let mut store = store.borrow_mut();
                    if list {
                        for prototype in
                            tables(&argument, operation).map_err(|e| mlua::Error::runtime(e.to_string()))?
                        {
                            // What another mod exports is read-only, and a rule made of it can change.
                            let copy = prototype
                                .is_readonly()
                                .then(|| lua.create_table_from(prototype.pairs::<Value, Value>().flatten()))
                                .transpose()?;
                            run(&mut store, copy.as_ref().unwrap_or(&prototype))?;
                        }
                        Ok(())
                    } else {
                        run(&mut store, &argument)
                    }
                })
                .map_err(setup)
        };
        data.set("extend", call("data:extend", Store::extend, true)?).map_err(setup)?;
        data.set("modify", call("data:modify", Store::modify, false)?).map_err(setup)?;
        data.set("remove", call("data:remove", Store::remove, false)?).map_err(setup)?;
        // Every file shares the table: a mod that replaced a call would change it for the mods after it.
        data.set_readonly(true);
        vm.env().set("data", data).map_err(setup)?;
        Ok(Self { store, ended })
    }

    /// Runs `files` in order, each one seeing what the files before it declared, then ends the stage: `data` leaves the
    /// environment, its functions refuse any further call, and the prototypes that survived are handed over in order.
    /// The caller freezes the VM once it has read them.
    pub fn run(&self, vm: &Vm, files: &[SourceFile<'_>]) -> Result<Prototypes, ScriptError> {
        for file in files {
            {
                let mut store = self.store.borrow_mut();
                store.file = Rc::from(file.name);
                store.owner = file.owner.map(|owner| Rc::from(owner.id.as_str()));
            }
            vm.run_file(file.owner, file.name, file.source)?;
        }
        self.ended.set(true);
        vm.env().set("data", Value::Nil).map_err(|e| ScriptError::lua("ending the data stage", e))?;
        let store = self.store.take();
        let mut slots = store.slots;
        let list = store.order.into_iter().filter_map(|slot| slots[slot].take()).collect();
        Ok(Prototypes { list, touches: store.touches })
    }
}
