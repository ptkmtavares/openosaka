//! The run stage of choices: the table of facts a `when` or a weight function receives.
//!
//! `f` carries the scalar facts as fields and the ones that need the engine as functions. A function that draws from the
//! generator draws once per pick and keeps its answer (`shop_offer`, `draw`), so the order of the calls is the order of
//! the draws and two records that ask the same question see the same answer.
//!
//! The table and its functions are built once per VM and kept in its application data; a pick refreshes the fields and
//! installs its state in the [`Ambient`] slot the functions read, so a pick allocates nothing once the VM has run one.

use super::ambient::Ambient;
use super::fields::{Scalar, overwrite, populate, refuse_unknown_members};
use super::word::{INLINE_BYTES, Word};
use crate::Rng;
use crate::choice::Facts;
use crate::supplier::pick_candidate;
use mlua::{AppDataRef, FromLuaMulti, Function, IntoLuaMulti, Lua, Table};
use openosaka_rules::ScriptError;
use openosaka_rules::declared::Rules;
use std::cell::{Cell, RefCell};
use std::ffi::CStr;
use std::rc::Rc;

/// Most distinct streams one pick may draw from through `f.draw`: the rules name a handful, so the memo is bounded by the
/// rules and not by how long the game runs. A pick that needs more fails; names are reused from pick to pick.
const MAX_DRAW_STREAMS: usize = 16;

/// One stream of `f.draw`: its name, and the draw it made in the pick in progress.
struct Stream {
    name: String,
    drawn: Option<f64>,
}

/// The draws of a pick, one entry per stream name the VM has seen. A pick resets the answers and keeps the names.
type DrawMemo = RefCell<Vec<Stream>>;

/// The state of a pick the functions of `f` read: the facts, the generator and what the pick has drawn so far.
struct PickState<'a> {
    rules: &'a Rules,
    facts: &'a Facts<'a>,
    rng: RefCell<&'a mut Rng>,
    shop: Cell<Option<Option<bool>>>,
    draws: &'a DrawMemo,
}

impl PickState<'_> {
    /// `key` when it names an item; `method` is the function of `f` that was given it.
    fn item<'k>(&self, method: &str, key: &'k str) -> mlua::Result<&'k str> {
        if self.rules.names_item(key) {
            return Ok(key);
        }
        Err(mlua::Error::runtime(format!("`f.{method}(\"{key}\")` names no item")))
    }

    /// `key` when it names a script, which a history counts; `method` is the function of `f` that was given it.
    fn script<'k>(&self, method: &str, key: &'k str) -> mlua::Result<&'k str> {
        if self.rules.names_script(key) {
            return Ok(key);
        }
        Err(mlua::Error::runtime(format!("`f.{method}(\"{key}\")` names no script")))
    }

    /// The draw of `stream` in this pick: taken the first time it is asked for, then reused.
    fn draw(&self, stream: &str) -> mlua::Result<f64> {
        let mut draws = self.draws.borrow_mut();
        let index = match draws.iter().position(|known| known.name == stream) {
            Some(index) => index,
            None if draws.len() < MAX_DRAW_STREAMS => {
                let mut name = String::with_capacity(INLINE_BYTES);
                name.push_str(stream);
                draws.push(Stream { name, drawn: None });
                draws.len() - 1
            }
            // The memo is reset at every pick, so an entry that has not drawn in this one is free for the new name.
            None => {
                let Some(index) = draws.iter().position(|known| known.drawn.is_none()) else {
                    return Err(mlua::Error::runtime(format!(
                        "a pick draws from at most {MAX_DRAW_STREAMS} streams; `{stream}` is one too many"
                    )));
                };
                let name = &mut draws[index].name;
                name.clear();
                name.push_str(stream);
                index
            }
        };
        let entry = &mut draws[index];
        if let Some(drawn) = entry.drawn {
            return Ok(drawn);
        }
        let drawn = f64::from(crate::original::normalized(self.rng.borrow_mut().next_u15()));
        entry.drawn = Some(drawn);
        Ok(drawn)
    }

    /// The kind of offer the shop would make, drawn the first time it is asked for.
    fn shop_offer(&self) -> Option<&'static str> {
        let offer = match self.shop.get() {
            Some(offer) => offer,
            None => {
                let mut rng = self.rng.borrow_mut();
                let offer = pick_candidate(self.facts.candidate_registry, self.facts.balance, &mut rng)
                    .map(|entry| entry.is_ending);
                self.shop.set(Some(offer));
                offer
            }
        };
        offer.map(|ending| if ending { "ending" } else { "regular" })
    }
}

/// The table `f` and the slot its functions read, kept in the application data of the VM.
struct FactsApi {
    table: Table,
    ambient: Rc<Ambient>,
    draws: DrawMemo,
}

/// A function of `f` that reads the state of the pick in progress.
fn function<A, R>(
    lua: &Lua,
    ambient: &Rc<Ambient>,
    body: impl Fn(&PickState<'_>, A) -> mlua::Result<R> + 'static,
) -> mlua::Result<Function>
where
    A: FromLuaMulti,
    R: IntoLuaMulti,
{
    let ambient = Rc::clone(ambient);
    lua.create_function(move |_, args: A| ambient.with(|state: &PickState<'_>| body(state, args)))
}

/// The numbers and booleans among the facts of the moment, in the order the table is given them.
pub(crate) fn scalars(facts: &Facts<'_>) -> [(&'static CStr, Scalar); 10] {
    [
        (c"hour", Scalar::Number(f64::from(facts.hour))),
        (c"hunger", Scalar::Number(f64::from(facts.needs.hunger))),
        (c"sleepiness", Scalar::Number(f64::from(facts.needs.sleepiness))),
        (c"restlessness", Scalar::Number(f64::from(facts.needs.restlessness))),
        (c"sleeping", Scalar::Boolean(facts.sleeping)),
        (c"in_nightwear", Scalar::Boolean(facts.in_nightwear)),
        (c"context_flag", Scalar::Boolean(facts.context_flag)),
        (c"offers_suppressed", Scalar::Boolean(facts.offers_suppressed)),
        (c"offline", Scalar::Boolean(facts.offline)),
        (
            c"chiyo_mimi_worn",
            Scalar::Boolean(facts.chiyo_mimi.is_some_and(|receiver| receiver.is_accessory && receiver.v2c)),
        ),
    ]
}

impl FactsApi {
    /// The table `f` with its functions and, for the fields, the facts of the first pick.
    fn new(lua: &Lua, facts: &Facts<'_>) -> mlua::Result<Self> {
        let ambient = Rc::new(Ambient::new("`f` can be used only during the pick it was given for"));
        let table = lua.create_table_with_capacity(0, 20)?;
        populate(&table, &scalars(facts))?;
        table.set(
            "active",
            function(lua, &ambient, |state, key: Word| Ok((state.facts.active)(state.item("active", &key)?)))?,
        )?;
        table.set(
            "repetition",
            function(lua, &ambient, |state, key: Word| {
                Ok(f64::from(state.facts.history.repetition(state.script("repetition", &key)?)))
            })?,
        )?;
        // `trunc(repetition * factor)` with the f32 product (`004abc70`).
        table.set(
            "repeated",
            function(lua, &ambient, |state, (key, factor): (Word, f64)| {
                let key = state.script("repeated", &key)?;
                Ok((state.facts.history.repetition(key) * factor as f32).trunc() as i32)
            })?,
        )?;
        table.set("shop_offer", function(lua, &ambient, |state, (): ()| Ok(state.shop_offer()))?)?;
        // Whether the key of the latest action is `key`; false when there is none.
        table.set(
            "latest_is",
            function(lua, &ambient, |state, key: Word| {
                Ok(state.facts.history.latest() == Some(state.script("latest_is", &key)?))
            })?,
        )?;
        table.set("draw", function(lua, &ambient, |state, stream: Word| state.draw(&stream))?)?;
        refuse_unknown_members(lua, &table, "f")?;
        Ok(Self { table, ambient, draws: RefCell::new(Vec::with_capacity(MAX_DRAW_STREAMS)) })
    }

    /// Writes the facts of the moment into the table, which scripts can only read.
    fn fill(&self, lua: &Lua, facts: &Facts<'_>) -> mlua::Result<()> {
        overwrite(lua, &self.table, &scalars(facts))?;
        Ok(())
    }
}

/// The API of the VM, built by the first pick.
fn api<'l>(lua: &'l Lua, facts: &Facts<'_>) -> mlua::Result<AppDataRef<'l, FactsApi>> {
    if let Some(api) = lua.app_data_ref::<FactsApi>() {
        return Ok(api);
    }
    lua.set_app_data(FactsApi::new(lua, facts)?);
    lua.app_data_ref::<FactsApi>().ok_or_else(|| mlua::Error::runtime("the table of facts was not kept"))
}

/// A pick in progress: its table of facts and the generator.
pub(crate) struct PickCall<'a, 'p> {
    state: &'p PickState<'a>,
    table: &'p Table,
}

impl PickCall<'_, '_> {
    /// The table of facts, the argument of every function of the pick.
    pub(crate) fn table(&self) -> &Table {
        self.table
    }

    /// The next raw 15-bit draw, taken in the order of the pick.
    pub(crate) fn next_u15(&self) -> u16 {
        self.state.rng.borrow_mut().next_u15()
    }
}

/// Runs `body` with the facts of the moment as a table `f` the functions of the rules can read.
pub(crate) fn with_facts<R>(
    rules: &Rules,
    facts: &Facts<'_>,
    rng: &mut Rng,
    body: impl FnOnce(&PickCall<'_, '_>) -> Result<R, ScriptError>,
) -> Result<R, ScriptError> {
    let vm = rules.vm();
    let preparing = |error| ScriptError::lua("preparing the facts", error);
    let api = api(vm.lua(), facts).map_err(preparing)?;
    api.fill(vm.lua(), facts).map_err(preparing)?;
    for stream in api.draws.borrow_mut().iter_mut() {
        stream.drawn = None;
    }
    let state = PickState { rules, facts, rng: RefCell::new(rng), shop: Cell::new(None), draws: &api.draws };
    let _installed = api.ambient.install(&state);
    body(&PickCall { state: &state, table: &api.table })
}
