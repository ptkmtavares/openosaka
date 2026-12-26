//! The sandboxed Luau VM of a world: its environments, its budgets and the error type of everything written in it.
//!
//! The game's files share one environment. The files of a mod share one of their own, which reads the globals of the
//! game's files and keeps what the mod writes to itself, so a mod cannot change a function the game's rules call. A mod
//! hands others what it puts in its table `exports`: `require("<mod>")` answers it, frozen, to a mod whose manifest
//! requires that one. `places` holds the spots its `places.toml` names.
//!
//! The only library a file sees is a frozen copy of `math` (without `random`) and the few base functions that neither
//! reach the host nor expose an address or an iteration order: no `string`, `table`, `utf8`, `pairs`, `tostring` or
//! `pcall`, so no single call can build a large value or swallow a failure. The only source of chance is the engine's
//! draw, so the draw order is the order of the calls. Every call has a budget of interrupts, a count of calls and loop
//! iterations and not a duration, and the VM a memory limit; both end in a [`ScriptError`]. A file is Luau text, never
//! precompiled bytecode. A rule function must not keep state in a variable of its file: the facts it reads are
//! the state, and anything else is lost with the world and breaks "same seed, same result".

use mlua::chunk::ChunkMode;
use mlua::{FromLua, Function, Lua, LuaOptions, StdLib, Table, Value, VmState};
use openosaka_content::{ModRules, Places};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

/// Interrupt checks (function calls and loop iterations) one call of the run stage may take: a choice or a script is a
/// few hundred; a loop that never ends is stopped after this.
const CALL_BUDGET: u32 = 2_000_000;
/// Interrupt checks the data stage may take: it declares a few thousand prototypes, once. The bundled rules spend under
/// a hundred per file; a loop that never ends is refused after this in about half a second.
const DATA_BUDGET: u32 = 20_000_000;
/// Bytes the VM may hold: the declared prototypes are well under a megabyte.
const MEMORY_LIMIT: usize = 64 << 20;
/// The base functions a file may use; none of them reaches the host, keeps state, exposes an address or iterates in an
/// order that is not the list's.
const BASE_FUNCTIONS: [&str; 6] = ["assert", "error", "type", "tonumber", "ipairs", "select"];
/// The libraries a file may use, copied and frozen without `random`.
const LIBRARIES: [&str; 1] = ["math"];
/// Functions of the libraries that are left out: chance comes from the engine's draw only.
const WITHHELD: [(&str, &str); 2] = [("math", "random"), ("math", "randomseed")];

/// Why the rules cannot be loaded or a function of them cannot be run.
#[derive(Debug, Clone)]
pub enum ScriptError {
    /// The Luau VM refused a chunk or a call failed (an error, the budget, the memory limit).
    Lua {
        /// What was running: a file of the rules or the function called.
        context: String,
        /// The VM's error, with its traceback (the error type of the VM is not `Send`, so only its text is kept).
        message: String,
    },
    /// A declaration or a value the engine refuses, in words.
    Invalid(String),
    /// A call of a function a mod gave a prototype failed.
    Mod {
        /// The mod file that gave the prototype the function, `<mod>/<file>.luau`.
        file: Arc<str>,
        /// Where the function is written and what went wrong.
        failure: String,
    },
}

impl ScriptError {
    /// A VM error in `context`.
    pub fn lua(context: impl Into<String>, source: mlua::Error) -> Self {
        Self::Lua { context: context.into(), message: source.to_string() }
    }

    /// A declaration or value refused, in words.
    pub fn invalid(what: impl Into<String>) -> Self {
        Self::Invalid(what.into())
    }

    /// The failure of a call to `rule`, placed where the function is written: `<file>:<line>`. The failure of a mod's
    /// rule is that mod's ([`mod_id`](Self::mod_id)) and names its file, also when the function is one the mod did not
    /// write, such as `go_out` or `error`.
    pub fn at(self, rule: &RuleFunction) -> Self {
        let info = rule.function.info();
        let mut place = format!("{}:{}", info.source.unwrap_or_default(), info.line_defined.unwrap_or_default());
        if let Some(file) = &rule.mod_file
            && !place.starts_with(&**file)
        {
            place = format!("{file}: {place}");
        }
        match (self, &rule.mod_file) {
            (Self::Lua { context, message }, None) => Self::Lua { context: format!("{place}: {context}"), message },
            (Self::Invalid(what), None) => Self::Invalid(format!("{place}: {what}")),
            (Self::Lua { context, message }, Some(file)) => {
                Self::Mod { file: Arc::clone(file), failure: format!("{place}: {context}: {message}") }
            }
            (Self::Invalid(what), Some(file)) => {
                Self::Mod { file: Arc::clone(file), failure: format!("{place}: {what}") }
            }
            (placed @ Self::Mod { .. }, _) => placed,
        }
    }

    /// The mod whose rule failed, when the failure is a call of a mod's rule.
    pub fn mod_id(&self) -> Option<&str> {
        match self {
            Self::Mod { file, .. } => file.split_once('/').map(|(id, _)| id),
            Self::Lua { .. } | Self::Invalid(_) => None,
        }
    }

    /// A declaration refused, with where the prototype it is about was written
    /// ([`Prototypes::whereabouts`](crate::stage::Prototypes)).
    pub(crate) fn located(self, whereabouts: &str) -> Self {
        match self {
            Self::Invalid(what) => Self::Invalid(format!("{what} ({whereabouts})")),
            other => other,
        }
    }
}

impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Lua { context, message } => write!(f, "rules: {context}: {message}"),
            Self::Invalid(what) => write!(f, "rules: {what}"),
            Self::Mod { failure, .. } => write!(f, "rules: {failure}"),
        }
    }
}

impl std::error::Error for ScriptError {}

/// A function of the rules and the mod it is accountable to.
#[derive(Debug, Clone)]
pub struct RuleFunction {
    /// The function, a handle into the VM.
    pub function: Function,
    /// The mod file that declared the prototype or last set this function on it, `<mod>/<file>.luau`; `None` for the
    /// game's own.
    pub mod_file: Option<Arc<str>>,
}

/// The interrupts a call has left; the interrupt callback of the VM spends them.
#[derive(Default)]
struct Budget {
    left: Cell<u32>,
}

/// One sandboxed Luau VM and the environments the files of the rules run in.
pub struct Vm {
    lua: Lua,
    env: Table,
    /// The environment of each mod whose files have run, by mod id.
    mods: Rc<RefCell<Vec<(String, Table)>>>,
    /// What `require` answers for each mod asked for, by mod id.
    exports: Rc<RefCell<Vec<(String, Table)>>>,
    budget: Rc<Budget>,
}

/// A copy of `table` and of every table it holds that nothing can change. The tables themselves stay the mod's: one it
/// also declared as a rule can still be modified. A table that is read-only already is shared.
fn frozen_copy(lua: &Lua, table: &Table) -> mlua::Result<Table> {
    fn copy_of(
        lua: &Lua,
        held: Value,
        copies: &mut HashMap<*const c_void, Table>,
        open: &mut Vec<(Table, Table)>,
    ) -> mlua::Result<Value> {
        let Value::Table(table) = held else { return Ok(held) };
        if table.is_readonly() {
            return Ok(Value::Table(table));
        }
        if let Some(copy) = copies.get(&table.to_pointer()) {
            return Ok(Value::Table(copy.clone()));
        }
        let copy = lua.create_table()?;
        copies.insert(table.to_pointer(), copy.clone());
        open.push((table, copy.clone()));
        Ok(Value::Table(copy))
    }

    let (mut copies, mut open) = (HashMap::new(), Vec::new());
    let whole = copy_of(lua, Value::Table(table.clone()), &mut copies, &mut open)?;
    while let Some((table, copy)) = open.pop() {
        for pair in table.pairs::<Value, Value>() {
            let (key, value) = pair?;
            let key = copy_of(lua, key, &mut copies, &mut open)?;
            copy.raw_set(key, copy_of(lua, value, &mut copies, &mut open)?)?;
        }
        copy.set_readonly(true);
    }
    Table::from_lua(whole, lua)
}

/// A frozen table that fails with `message` and the name on the read of a field it lacks.
fn strict_table(lua: &Lua, table: Table, message: &'static str) -> mlua::Result<Table> {
    let unknown = lua.create_function(move |_, (_table, name): (Value, String)| -> mlua::Result<()> {
        Err(mlua::Error::runtime(format!("{message} `{name}`")))
    })?;
    let metatable = lua.create_table()?;
    metatable.set("__index", unknown)?;
    table.set_metatable(Some(metatable))?;
    table.set_readonly(true);
    Ok(table)
}

/// The table `places` of a mod.
fn places_table(lua: &Lua, places: &Places) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    for (name, place) in places.iter() {
        let spot = lua.create_table()?;
        for (field, value) in place.fields() {
            spot.set(field, value)?;
        }
        table.set(name, strict_table(lua, spot, "a place has x, y, z and heading, and no")?)?;
    }
    strict_table(lua, table, "places.toml names no place")
}

impl fmt::Debug for Vm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Vm").field("used_memory", &self.lua.used_memory()).finish_non_exhaustive()
    }
}

impl Vm {
    /// A VM with the sandboxed environment and its budgets.
    pub fn new() -> Result<Self, ScriptError> {
        let lua =
            Lua::new_with(StdLib::MATH, LuaOptions::default()).map_err(|e| ScriptError::lua("creating the VM", e))?;
        let setup = |e| ScriptError::lua("setting up the sandbox", e);
        lua.set_memory_limit(MEMORY_LIMIT).map_err(setup)?;
        let budget = Rc::new(Budget::default());
        let spend = Rc::clone(&budget);
        lua.set_interrupt(move |_| {
            let left = spend.left.get();
            if left == 0 {
                return Err(mlua::Error::runtime("the call spent its budget of instructions"));
            }
            spend.left.set(left - 1);
            Ok(VmState::Continue)
        });
        let env = Self::environment(&lua).map_err(setup)?;
        Ok(Self { lua, env, mods: Rc::default(), exports: Rc::default(), budget })
    }

    /// The environment of the rules: the allowed base functions, the frozen libraries and `f32`.
    fn environment(lua: &Lua) -> mlua::Result<Table> {
        let globals = lua.globals();
        let env = lua.create_table()?;
        for name in BASE_FUNCTIONS {
            env.set(name, globals.get::<Value>(name)?)?;
        }
        for library in LIBRARIES {
            let source: Table = globals.get(library)?;
            let copy = lua.create_table()?;
            for pair in source.pairs::<Value, Value>() {
                let (key, value) = pair?;
                let withheld = matches!(&key, Value::String(name)
                    if WITHHELD.iter().any(|&(lib, function)| lib == library && name.to_str().is_ok_and(|n| n == function)));
                if !withheld {
                    copy.set(key, value)?;
                }
            }
            copy.set_readonly(true);
            env.set(library, copy)?;
        }
        // `f32(x)`: x rounded to binary32, as a double: the value a normalized draw is compared with.
        env.set("f32", lua.create_function(|_, x: f64| Ok(f64::from(x as f32)))?)?;
        Ok(env)
    }

    /// The VM, to create the functions and tables a stage installs.
    pub fn lua(&self) -> &Lua {
        &self.lua
    }

    /// The environment of the game's files, which the environment of every mod reads.
    pub fn env(&self) -> &Table {
        &self.env
    }

    /// Runs one file of the data stage: in the environment of the mod `owner`, or the game's when there is none.
    pub fn run_file(&self, owner: Option<&ModRules>, name: &str, source: &str) -> Result<(), ScriptError> {
        let env = match owner {
            Some(owner) => self.environment_of(owner).map_err(|e| ScriptError::lua(name, e))?,
            None => self.env.clone(),
        };
        self.start(DATA_BUDGET);
        self.lua
            .load(source)
            .set_name(name)
            .set_mode(ChunkMode::Text)
            .set_environment(env)
            .exec()
            .map_err(|e| ScriptError::lua(name, e))
    }

    /// The environment of the mod `owner`, made for its first file.
    fn environment_of(&self, owner: &ModRules) -> mlua::Result<Table> {
        if let Some((_, env)) = self.mods.borrow().iter().find(|(id, _)| *id == owner.id) {
            return Ok(env.clone());
        }
        let env = self.lua.create_table()?;
        env.set("places", places_table(&self.lua, &owner.places)?)?;
        env.set("exports", self.lua.create_table()?)?;
        env.set("require", self.require_for(owner)?)?;
        let metatable = self.lua.create_table()?;
        metatable.set("__index", self.env.clone())?;
        env.set_metatable(Some(metatable))?;
        self.mods.borrow_mut().push((owner.id.clone(), env.clone()));
        Ok(env)
    }

    /// The function `require` of the mod `owner`. The mods it requires come before it, so their files have all run.
    fn require_for(&self, owner: &ModRules) -> mlua::Result<Function> {
        let (mods, answers) = (Rc::clone(&self.mods), Rc::clone(&self.exports));
        let (reader, allowed) = (owner.id.clone(), owner.requires.clone());
        self.lua.create_function(move |lua, wanted: String| {
            if !allowed.contains(&wanted) {
                return Err(mlua::Error::runtime(format!(
                    "require(\"{wanted}\"): the mod.toml of `{reader}` does not require `{wanted}`: add `[[requires]]` \
                     with `id = \"{wanted}\"`"
                )));
            }
            if let Some((_, answer)) = answers.borrow().iter().find(|(id, _)| *id == wanted) {
                return Ok(answer.clone());
            }
            let provider = mods.borrow().iter().find(|(id, _)| *id == wanted).map(|(_, env)| env.clone());
            let exports = provider.map(|env| env.raw_get::<Value>("exports")).transpose()?;
            let Some(Value::Table(exports)) = exports else {
                return Err(mlua::Error::runtime(format!("require(\"{wanted}\"): the mod `{wanted}` exports nothing")));
            };
            let answer = frozen_copy(lua, &exports)?;
            answers.borrow_mut().push((wanted, answer.clone()));
            Ok(answer)
        })
    }

    /// Gives the next call, or the data stage, its budget of interrupts.
    fn start(&self, budget: u32) {
        self.budget.left.set(budget);
    }

    /// Gives the call about to be made the budget of one call of the run stage.
    pub fn begin_call(&self) {
        self.start(CALL_BUDGET);
    }

    /// Calls `function` with the budget of one call of the run stage.
    pub fn call<R: mlua::FromLuaMulti>(
        &self,
        what: &str,
        function: &Function,
        args: impl mlua::IntoLuaMulti,
    ) -> Result<R, ScriptError> {
        self.begin_call();
        function.call(args).map_err(|e| ScriptError::lua(what, e))
    }

    /// Freezes the environments the files ran in: no function can add a global afterwards.
    pub fn freeze(&self) {
        self.env.set_readonly(true);
        for (_, env) in self.mods.borrow().iter() {
            env.set_readonly(true);
        }
    }
}
