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
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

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
}

/// The prototypes that survived the stage, in declaration order.
#[derive(Debug, Default)]
pub struct Prototypes {
    list: Vec<Prototype>,
}

impl Prototypes {
    /// Every prototype in order.
    pub fn iter(&self) -> impl Iterator<Item = &Prototype> {
        self.list.iter()
    }
}

/// The store: entries in slots that stay put, and the order they are read in.
#[derive(Debug, Default)]
struct Store {
    slots: Vec<Option<Prototype>>,
    order: Vec<usize>,
    index: HashMap<(String, String), usize>,
    file: Rc<str>,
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

    fn extend(&mut self, prototype: &Table) -> mlua::Result<()> {
        let invalid = |e: ScriptError| mlua::Error::runtime(e.to_string());
        let (kind, name) = identity(prototype).map_err(invalid)?;
        let after = text(prototype, "after", "a prototype").map_err(invalid)?;
        let before = text(prototype, "before", "a prototype").map_err(invalid)?;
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
        let slot = self.slots.len();
        self.index.insert((kind.clone(), name.clone()), slot);
        self.order.insert(at, slot);
        self.slots.push(Some(Prototype { kind, name, table: prototype.clone(), origin: Rc::clone(&self.file) }));
        Ok(())
    }

    fn modify(&mut self, change: &Table) -> mlua::Result<()> {
        let invalid = |e: ScriptError| mlua::Error::runtime(e.to_string());
        let (kind, name) = identity(change).map_err(invalid)?;
        let what = format!("data:modify of the {kind} `{name}`");
        let slot = self.find(&kind, &name).ok_or_else(|| self.missing(&what, &kind, &name))?;
        let Some(prototype) = self.slots[slot].as_ref() else {
            return Err(self.missing(&what, &kind, &name));
        };
        let target = &prototype.table;
        let mut unset = Vec::new();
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
                _ => target.set(field, value)?,
            }
        }
        for field in unset {
            if matches!(field.as_str(), "type" | "name") {
                return Err(mlua::Error::runtime(format!("{what}: `{field}` identifies the prototype and stays")));
            }
            target.set(field, Value::Nil)?;
        }
        Ok(())
    }

    fn remove(&mut self, which: &Table) -> mlua::Result<()> {
        let invalid = |e: ScriptError| mlua::Error::runtime(e.to_string());
        only_fields(which, &["type", "name"], "data:remove").map_err(invalid)?;
        let (kind, name) = identity(which).map_err(invalid)?;
        let slot = self
            .index
            .remove(&(kind.clone(), name.clone()))
            .ok_or_else(|| self.missing("data:remove", &kind, &name))?;
        self.slots[slot] = None;
        self.order.retain(|&placed| placed != slot);
        Ok(())
    }
}

/// The type and the name of a prototype, the type being one the rules have.
fn identity(prototype: &Table) -> Result<(String, String), ScriptError> {
    let kind = required_text(prototype, "type", "a prototype")?;
    if !registry::is_kind(&kind) {
        return Err(ScriptError::invalid(format!(
            "a prototype has the type `{kind}`, which is not one of {}",
            registry::kind_names()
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
                .create_function(move |_, (_data, argument): (Value, Table)| {
                    if over.get() {
                        return Err(mlua::Error::runtime("the data stage is over: nothing can be declared"));
                    }
                    let mut store = store.borrow_mut();
                    if list {
                        for prototype in
                            tables(&argument, operation).map_err(|e| mlua::Error::runtime(e.to_string()))?
                        {
                            run(&mut store, &prototype)?;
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
        vm.env().set("data", data).map_err(setup)?;
        Ok(Self { store, ended })
    }

    /// Runs `files` in order, each one seeing what the files before it declared, then ends the stage: `data` leaves the
    /// environment, its functions refuse any further call, and the prototypes that survived are handed over in order.
    /// The caller freezes the VM once it has read them.
    pub fn run(&self, vm: &Vm, files: &[(&str, &str)]) -> Result<Prototypes, ScriptError> {
        for (name, source) in files {
            self.store.borrow_mut().file = Rc::from(*name);
            vm.run_file(name, source)?;
        }
        self.ended.set(true);
        vm.env().set("data", Value::Nil).map_err(|e| ScriptError::lua("ending the data stage", e))?;
        let store = self.store.take();
        let mut slots = store.slots;
        let list = store.order.into_iter().filter_map(|slot| slots[slot].take()).collect();
        Ok(Prototypes { list })
    }
}
