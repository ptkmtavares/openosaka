//! The run stage of choices: the table of facts a `when` or a weight function receives.
//!
//! `f` carries the scalar facts as fields and the ones that need the engine as functions. A function that draws from the
//! generator draws once per pick and keeps its answer (`shop_offer`, `draw`), so the order of the calls is the order of
//! the draws and two records that ask the same question see the same answer. What draws nothing, a script's `a` has too
//! ([`Shared`]).
//!
//! The table and its functions are built once per VM and kept in its application data; a pick refreshes the fields and
//! installs its state in the [`Ambient`] slot the functions read, so a pick allocates nothing once the VM has run one.

use super::ambient::Ambient;
use super::fields::{Scalar, overwrite, populate, refuse_unknown_members};
use super::word::{INLINE_BYTES, Word};
use crate::Rng;
use crate::choice::Facts;
use crate::layer::Layer;
use crate::options::OptionValue;
use crate::supplier::pick_candidate;
use mlua::{AppDataRef, FromLuaMulti, Function, IntoLuaMulti, Lua, Table, Value};
use openosaka_content::mods::animation_ticket;
use openosaka_rules::ScriptError;
use openosaka_rules::declared::Rules;
use std::cell::{Cell, RefCell};
use std::ffi::CStr;
use std::num::NonZeroU32;
use std::rc::Rc;

/// The values a raw draw of the generator takes.
const U15_VALUES: NonZeroU32 = NonZeroU32::new(1 << 15).expect("2^15 is not zero");

/// Most distinct streams one pick, or one condition of a decoration, may draw from through `f.draw`: the rules name a
/// handful, so the memo is bounded by the rules and not by how long the game runs. A pick that needs more fails; names
/// are reused from pick to pick.
const MAX_DRAW_STREAMS: usize = 16;

/// One stream of `f.draw`: its name, and the draw it made in the pick in progress.
struct Stream {
    name: String,
    drawn: Option<f64>,
}

/// The draws of a pick, one entry per stream name the VM has seen. A pick resets the answers and keeps the names.
type DrawMemo = RefCell<Vec<Stream>>;

/// Drops the answers of the pick before, which frees every entry for a new name.
fn forget_draws(draws: &DrawMemo) {
    for stream in draws.borrow_mut().iter_mut() {
        stream.drawn = None;
    }
}

/// What `f` and `a` both read of the call in progress: the facts of the moment and the names the rules declare.
pub(super) struct Shared<'a> {
    pub(super) rules: &'a Rules,
    pub(super) facts: &'a Facts<'a>,
}

impl Shared<'_> {
    /// `key` when it names an item; `method` is the member of `table` that was given it.
    fn item<'k>(&self, table: &str, method: &str, key: &'k str) -> mlua::Result<&'k str> {
        if self.rules.names_item(key) {
            return Ok(key);
        }
        Err(mlua::Error::runtime(format!("`{table}.{method}(\"{key}\")` names no item")))
    }

    /// `key` when it names a script, which a history counts; `method` is the member of `table` that was given it.
    fn script<'k>(&self, table: &str, method: &str, key: &'k str) -> mlua::Result<&'k str> {
        if self.rules.names_script(key) {
            return Ok(key);
        }
        Err(mlua::Error::runtime(format!("`{table}.{method}(\"{key}\")` names no script")))
    }

    fn repetition(&self, table: &str, method: &str, key: &str) -> mlua::Result<f32> {
        Ok(self.facts.history.repetition(self.script(table, method, key)?))
    }
}

/// Where the draws of a call come from.
enum Source<'a> {
    /// A pick takes them from the generator, in the original's order.
    Game(&'a mut Rng),
    /// A decoration condition takes none: what a stream answers is fixed by the seed and the number of the hour.
    Held { seed: u32, hour: u64 },
}

impl Source<'_> {
    /// The next raw 15-bit draw, for `stream`.
    fn next_u15(&mut self, stream: &str) -> u16 {
        match self {
            Self::Game(rng) => rng.next_u15(),
            Self::Held { seed, hour } => animation_ticket(*seed, stream, *hour, U15_VALUES) as u16,
        }
    }
}

/// The state of a pick the functions only `f` has read: the facts, the draws and what the pick has drawn so far.
struct PickState<'a> {
    facts: &'a Facts<'a>,
    source: RefCell<Source<'a>>,
    shop: Cell<Option<Option<bool>>>,
    draws: &'a DrawMemo,
}

impl PickState<'_> {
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
        let drawn = f64::from(crate::original::normalized(self.source.borrow_mut().next_u15(stream)));
        entry.drawn = Some(drawn);
        Ok(drawn)
    }

    /// The value of the counter `name`.
    fn counter(&self, name: &str) -> mlua::Result<u32> {
        self.facts
            .counters
            .value(name, self.facts.date)
            .ok_or_else(|| mlua::Error::runtime(format!("`f.count(\"{name}\")` names no counter")))
    }

    /// The kind of offer the shop would make, drawn the first time it is asked for.
    fn shop_offer(&self) -> mlua::Result<Option<&'static str>> {
        let offer = match self.shop.get() {
            Some(offer) => offer,
            None => {
                let mut source = self.source.borrow_mut();
                let Source::Game(rng) = &mut *source else {
                    return Err(mlua::Error::runtime("`f.shop_offer` draws from the game, which a condition cannot"));
                };
                let offer =
                    pick_candidate(self.facts.candidate_registry, self.facts.balance, rng).map(|entry| entry.is_ending);
                self.shop.set(Some(offer));
                offer
            }
        };
        Ok(offer.map(|ending| if ending { "ending" } else { "regular" }))
    }
}

/// The table `f` and the slots its functions read, kept in the application data of the VM.
struct FactsApi {
    table: Table,
    /// The state of the functions that draw.
    ambient: Rc<Ambient>,
    /// The [`Shared`] state of the others.
    shared: Rc<Ambient>,
    draws: DrawMemo,
}

/// A function of `f` that draws, which reads the state of the pick in progress.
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

/// A function of both tables, which reads the [`Shared`] state of the call in progress.
fn shared_function<A, R>(
    lua: &Lua,
    ambient: &Rc<Ambient>,
    body: impl Fn(&Shared<'_>, A) -> mlua::Result<R> + 'static,
) -> mlua::Result<Function>
where
    A: FromLuaMulti,
    R: IntoLuaMulti,
{
    let ambient = Rc::clone(ambient);
    lua.create_function(move |_, args: A| ambient.with(|state: &Shared<'_>| body(state, args)))
}

/// Gives `table`, named `name` in the errors, the functions `f` and `a` both have; they read what `ambient` holds.
pub(super) fn add_shared(lua: &Lua, ambient: &Rc<Ambient>, table: &Table, name: &'static str) -> mlua::Result<()> {
    table.set(
        "active",
        shared_function(lua, ambient, move |state, key: Word| {
            Ok((state.facts.active)(state.item(name, "active", &key)?))
        })?,
    )?;
    table.set(
        "worn",
        shared_function(lua, ambient, move |state, key: Word| {
            let key = state.item(name, "worn", &key)?;
            Ok(state.facts.clothing == key || (state.facts.worn)(key))
        })?,
    )?;
    // The string is borrowed from the call, so it is made a Lua value inside it.
    let worn_now = Rc::clone(ambient);
    table.set(
        "clothing",
        lua.create_function(move |lua, (): ()| {
            worn_now.with(|state: &Shared<'_>| lua.create_string(state.facts.clothing))
        })?,
    )?;
    table.set(
        "layer",
        shared_function(lua, ambient, |state, layer: Word| {
            Layer::from_name(&layer)
                .map(|layer| state.facts.layers.includes(layer))
                .ok_or_else(|| mlua::Error::runtime(format!("`{}` is not a layer", layer.as_str())))
        })?,
    )?;
    table.set(
        "repetition",
        shared_function(lua, ambient, move |state, key: Word| {
            Ok(f64::from(state.repetition(name, "repetition", &key)?))
        })?,
    )?;
    let chosen = Rc::clone(ambient);
    table.set(
        "option",
        lua.create_function(move |lua, key: Word| {
            chosen.with(|state: &Shared<'_>| match state.facts.options.value(&key) {
                Some(OptionValue::Toggle(on)) => Ok(Value::Boolean(*on)),
                Some(OptionValue::Word(word)) => lua.create_string(word.as_ref()).map(Value::String),
                None => Err(mlua::Error::runtime(format!("`{name}.option(\"{}\")` names no option", key.as_str()))),
            })
        })?,
    )?;
    // `trunc(repetition * factor)` with the f32 product (`004abc70`).
    table.set(
        "repeated",
        shared_function(lua, ambient, move |state, (key, factor): (Word, f64)| {
            Ok((state.repetition(name, "repeated", &key)? * factor as f32).trunc() as i32)
        })?,
    )?;
    // Whether the key of the latest action is `key`; false when there is none.
    table.set(
        "latest_is",
        shared_function(lua, ambient, move |state, key: Word| {
            Ok(state.facts.history.latest() == Some(state.script(name, "latest_is", &key)?))
        })?,
    )?;
    Ok(())
}

/// The numbers and booleans among the facts of the moment, in the order the tables are given them.
pub(crate) fn scalars(facts: &Facts<'_>) -> [(&'static CStr, Scalar); 15] {
    [
        (c"hour", Scalar::Number(f64::from(facts.hour))),
        (c"minute", Scalar::Number(f64::from(facts.minute))),
        (c"month", Scalar::Number(f64::from(facts.date.month()))),
        (c"day", Scalar::Number(f64::from(facts.date.day()))),
        (c"weekday", Scalar::Number(f64::from(facts.date.weekday()))),
        (c"money", Scalar::Number(f64::from(facts.balance))),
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
        let shared = Rc::new(Ambient::new("`f` can be used only during the pick it was given for"));
        let table = lua.create_table_with_capacity(0, 27)?;
        populate(&table, &scalars(facts))?;
        add_shared(lua, &shared, &table, "f")?;
        table.set("shop_offer", function(lua, &ambient, |state, (): ()| state.shop_offer())?)?;
        table.set("count", function(lua, &ambient, |state, name: Word| state.counter(&name))?)?;
        table.set("draw", function(lua, &ambient, |state, stream: Word| state.draw(&stream))?)?;
        refuse_unknown_members(lua, &table, "f")?;
        Ok(Self { table, ambient, shared, draws: RefCell::new(Vec::with_capacity(MAX_DRAW_STREAMS)) })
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
        self.state.source.borrow_mut().next_u15("")
    }
}

/// Runs `body` with the facts of the moment as a table `f` the functions of the rules can read.
pub(crate) fn with_facts<R>(
    rules: &Rules,
    facts: &Facts<'_>,
    rng: &mut Rng,
    body: impl FnOnce(&PickCall<'_, '_>) -> Result<R, ScriptError>,
) -> Result<R, ScriptError> {
    install(rules, facts, Source::Game(rng), |state, table| body(&PickCall { state, table }))
}

/// The conditions in progress: their table of facts, which they share.
pub(crate) struct ConditionCall<'a, 'p> {
    state: &'p PickState<'a>,
    table: &'p Table,
}

impl ConditionCall<'_, '_> {
    /// The table of facts for the next condition, which starts with no stream drawn: the limit on streams is each
    /// condition's own. What a stream answers is held, so another condition reads the same.
    pub(crate) fn next_table(&self) -> &Table {
        forget_draws(self.state.draws);
        self.table
    }
}

/// Runs `body` with the facts as a table `f` that draws nothing from the game, for the conditions of the decorations:
/// `f.draw` answers the same for the same `seed` and `hour`, the number of the hour the world is in.
pub(crate) fn with_condition_facts<R>(
    rules: &Rules,
    facts: &Facts<'_>,
    seed: u32,
    hour: u64,
    body: impl FnOnce(&ConditionCall<'_, '_>) -> Result<R, ScriptError>,
) -> Result<R, ScriptError> {
    install(rules, facts, Source::Held { seed, hour }, |state, table| body(&ConditionCall { state, table }))
}

/// Installs the facts and the draws of one call for `body`.
fn install<R>(
    rules: &Rules,
    facts: &Facts<'_>,
    source: Source<'_>,
    body: impl FnOnce(&PickState<'_>, &Table) -> Result<R, ScriptError>,
) -> Result<R, ScriptError> {
    let vm = rules.vm();
    let preparing = |error| ScriptError::lua("preparing the facts", error);
    let api = api(vm.lua(), facts).map_err(preparing)?;
    api.fill(vm.lua(), facts).map_err(preparing)?;
    forget_draws(&api.draws);
    let shared = Shared { rules, facts };
    let state = PickState { facts, source: RefCell::new(source), shop: Cell::new(None), draws: &api.draws };
    let _shared = api.shared.install(&shared);
    let _installed = api.ambient.install(&state);
    body(&state, &api.table)
}
