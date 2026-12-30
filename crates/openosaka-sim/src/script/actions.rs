//! The run stage of scripts: the actor `a` a script function receives, and the commands it queues.
//!
//! A script lists its commands, walks and draws in the order the original performs them: `a.emit`, `a.cue`, `a.walk*` and
//! `a.at_origin` queue commands, `a.draw`, `a.rand`, `a.rolled` and the drawn walk take from the generator. Numbers become
//! binary32 float parameters (printed as the original's `%f`), strings become words.
//!
//! The table and its functions are built once per VM and kept in its application data; a call refreshes the fields and
//! installs its state in the [`Ambient`] slot the functions read, so a call allocates nothing once the VM has run one.

use super::ambient::Ambient;
use super::facts::{Shared, add_shared, scalars};
use super::fields::{Scalar, overwrite, populate, refuse_unknown_members};
use super::word::{Word, text_at};
use crate::Rng;
use crate::action::{
    Actor, Blend, Command, ExpansionError, MAX_PARAMS, Name, Params, ParamsError, ROOM_LIGHT, SCREEN, Token,
    coordinate_target, walk_commands,
};
use crate::actor::valid_face;
use crate::callbacks::CounterChange;
use crate::controller::Clip;
use crate::simulation::{ROOM_LIGHT_MAX, ROOM_LIGHT_MAX_MS, SCREEN_MAX_MS};
use mlua::state::RawLua;
use mlua::{AppDataRef, FromLua, FromLuaMulti, Function, IntoLuaMulti, Lua, MultiValue, Table, Value};
use openosaka_rules::ScriptError;
use openosaka_rules::declared::{Rules, ScriptDef};
use openosaka_rules::tokens;
use std::cell::RefCell;
use std::ffi::{CStr, c_int};
use std::rc::Rc;
use std::sync::Arc;

/// The state a script call shares between the functions of `a`.
struct ActionState<'a> {
    rules: &'a Rules,
    actor: &'a Actor<'a>,
    rng: RefCell<&'a mut Rng>,
    out: RefCell<&'a mut Vec<Command>>,
    /// Whether a mod is accountable for the script: what it queues is checked.
    from_mod: bool,
    /// The action object a script asked for that the actor has no origin for.
    missing: RefCell<Option<String>>,
}

impl ActionState<'_> {
    /// Queues a command: the name the rules declare is shared with every other command of that name, or an owned one for a
    /// word no rule declares (the controller refuses it unless the registry knows it). Nothing is added to the declared
    /// set, so the shared names are bounded by the files of the rules, not by what scripts ask for.
    fn queue(&self, name: &str, params: Params) -> mlua::Result<()> {
        if self.from_mod {
            let object = self.actor.action_origins.iter().find(|entry| entry.action_name == name);
            check_params(name, params, object.and_then(|object| object.clip_period))?;
            // The objects without a clip period are the walks, which would go to the middle of the room.
            if object.is_some_and(|object| object.clip_period.is_none()) && params.len() < 2 {
                return Err(mlua::Error::runtime(format!("`{name}` walks to an `x` and a `z`: give both")));
            }
        }
        let name = Name::shared(self.rules.command(name).map_or_else(|| Arc::from(name), Arc::clone));
        self.out.borrow_mut().push(Command { name, params });
        Ok(())
    }

    /// Queues putting on or taking off the accessory `key`; `member` is the member of `a` that was given it.
    fn wardrobe(&self, member: &str, key: &str, wear: bool) -> mlua::Result<()> {
        if !self.rules.names_accessory(key) {
            return Err(mlua::Error::runtime(format!("`a.{member}(\"{key}\")` names no accessory")));
        }
        self.out.borrow_mut().push(Command { name: Name::wardrobe_change(key, wear), params: Params::NONE });
        Ok(())
    }

    /// Queues showing or hiding the prop `name`; `member` is the member of `a` that was given it.
    fn prop(&self, member: &str, name: &str, shown: bool) -> mlua::Result<()> {
        let Some(element) = self.rules.prop_element(name) else {
            return Err(mlua::Error::runtime(format!("`a.{member}(\"{name}\")` names no prop")));
        };
        self.out
            .borrow_mut()
            .push(Command { name: Name::prop_change(Arc::clone(element), shown), params: Params::NONE });
        Ok(())
    }

    /// Queues having the prop `name` play its clip `clip` once.
    fn play(&self, name: &str, clip: &str) -> mlua::Result<()> {
        let Some(element) = self.rules.prop_element(name) else {
            return Err(mlua::Error::runtime(format!("`a.play(\"{name}\", ..)` names no prop")));
        };
        let (moves, first) = self.rules.prop_moves(name);
        let Some(at) = moves.iter().position(|group| group == clip) else {
            let known = moves.join("`, `");
            return Err(mlua::Error::runtime(format!(
                "`a.play(\"{name}\", \"{clip}\")`: the clip is not among the prop's `moves` (`{known}`)"
            )));
        };
        let place = Params::floats(&[(first + at) as f32]);
        self.out.borrow_mut().push(Command { name: Name::prop_play(Arc::clone(element)), params: place });
        Ok(())
    }

    /// Queues showing the speech balloon `name` for `ms` milliseconds.
    fn say(&self, name: &str, ms: f64) -> mlua::Result<()> {
        const MAX_MS: f64 = 60_000.0;
        if !self.rules.names_speech(name) {
            return Err(mlua::Error::runtime(format!("`a.say(\"{name}\")` names no speech")));
        }
        if !(1.0..=MAX_MS).contains(&ms) {
            return Err(mlua::Error::runtime(format!("`a.say(\"{name}\", {ms})` shows from 1 to {MAX_MS} ms")));
        }
        self.out.borrow_mut().push(Command { name: Name::say(name), params: Params::floats(&[ms as f32]) });
        Ok(())
    }

    /// Queues showing the camera shot `name` for `ms` milliseconds.
    fn shot(&self, name: &str, ms: f64) -> mlua::Result<()> {
        const MAX_MS: f64 = 60_000.0;
        if !self.rules.names_camera_shot(name) {
            return Err(mlua::Error::runtime(format!("`a.shot(\"{name}\")` names no camera_shot")));
        }
        if !(1.0..=MAX_MS).contains(&ms) {
            return Err(mlua::Error::runtime(format!("`a.shot(\"{name}\", {ms})` shows from 1 to {MAX_MS} ms")));
        }
        self.out.borrow_mut().push(Command { name: Name::shot(name), params: Params::floats(&[ms as f32]) });
        Ok(())
    }

    /// Queues multiplying the room's own light by `color` for `ms` milliseconds.
    fn roomlight(&self, color: [f64; 3], ms: f64) -> mlua::Result<()> {
        let [r, g, b] = color;
        if !color.iter().all(|channel| (0.0..=f64::from(ROOM_LIGHT_MAX)).contains(channel)) {
            return Err(mlua::Error::runtime(format!(
                "`a.roomlight({r}, {g}, {b}, {ms})` multiplies each channel by 0 to {ROOM_LIGHT_MAX}"
            )));
        }
        if !(1.0..=f64::from(ROOM_LIGHT_MAX_MS)).contains(&ms) {
            return Err(mlua::Error::runtime(format!(
                "`a.roomlight({r}, {g}, {b}, {ms})` holds from 1 to {ROOM_LIGHT_MAX_MS} ms"
            )));
        }
        let params = Params::floats(&[r as f32, g as f32, b as f32, ms as f32]);
        self.out.borrow_mut().push(Command { name: Name::room_light(), params });
        Ok(())
    }

    /// Queues putting the room's clock on `hour`:`minute`.
    fn clock(&self, hour: f64, minute: Option<f64>) -> mlua::Result<()> {
        let minute = minute.unwrap_or(0.0);
        let whole = |value: f64, end: f64| value.fract() == 0.0 && (0.0..end).contains(&value);
        if !whole(hour, 24.0) || !whole(minute, 60.0) {
            return Err(mlua::Error::runtime(format!(
                "`a.clock({hour}, {minute})` takes a whole hour from 0 to 23 and a whole minute from 0 to 59"
            )));
        }
        let params = Params::floats(&[(hour * 3600.0 + minute * 60.0) as f32]);
        self.out.borrow_mut().push(Command { name: Name::clock(), params });
        Ok(())
    }

    /// `a.emit("roomlight", r, g, b, ms)`: the same four numbers, checked the same way.
    fn emit_roomlight(&self, arguments: &Arguments) -> mlua::Result<()> {
        match &arguments.list[..arguments.count] {
            &[Argument::Number(r), Argument::Number(g), Argument::Number(b), Argument::Number(ms)] => {
                self.roomlight([f64::from(r), f64::from(g), f64::from(b)], f64::from(ms))
            }
            _ => Err(mlua::Error::runtime(format!("`{ROOM_LIGHT}` takes four numbers: r, g, b and milliseconds"))),
        }
    }

    /// Queues running the screen effect `name` for `ms` milliseconds.
    fn screen(&self, name: &str, ms: f64) -> mlua::Result<()> {
        if self.rules.screen_shader(name).is_none() {
            return Err(mlua::Error::runtime(format!("`a.screen(\"{name}\")` names no screen_effect")));
        }
        if !(1.0..=f64::from(SCREEN_MAX_MS)).contains(&ms) {
            return Err(mlua::Error::runtime(format!(
                "`a.screen(\"{name}\", {ms})` runs from 1 to {SCREEN_MAX_MS} ms"
            )));
        }
        self.out.borrow_mut().push(Command { name: Name::screen(name), params: Params::floats(&[ms as f32]) });
        Ok(())
    }

    /// `a.emit("screen", name, ms)`: the same name and time, checked the same way.
    fn emit_screen(&self, arguments: &Arguments) -> mlua::Result<()> {
        match &arguments.list[..arguments.count] {
            &[Argument::Text(ref name), Argument::Number(ms)] => self.screen(name, f64::from(ms)),
            _ => Err(mlua::Error::runtime(format!("`{SCREEN}` takes a screen_effect name and milliseconds"))),
        }
    }

    /// Queues giving her the item `key`.
    fn give(&self, key: &str) -> mlua::Result<()> {
        // Only the item `ending` is of the class ending.
        if !self.rules.names_item(key) || key == "ending" {
            return Err(mlua::Error::runtime(format!("`a.give(\"{key}\")` names no item she can be given")));
        }
        self.out.borrow_mut().push(Command { name: Name::give(key), params: Params::NONE });
        Ok(())
    }

    /// The value of the counter `name` as it is now.
    fn counter(&self, name: &str) -> mlua::Result<u32> {
        let facts = &self.actor.facts;
        facts
            .counters
            .value(name, facts.date)
            .ok_or_else(|| mlua::Error::runtime(format!("`a.count(\"{name}\")` names no counter")))
    }

    /// Queues adding `delta` to the counter `name`.
    fn count(&self, name: &str, delta: f64) -> mlua::Result<()> {
        const MAX_DELTA: f64 = 16_777_216.0;
        self.counter(name)?;
        if delta.fract() != 0.0 || delta.abs() > MAX_DELTA {
            return Err(mlua::Error::runtime(format!("`a.count(\"{name}\", {delta})` adds a whole number")));
        }
        self.out.borrow_mut().push(Command { name: Name::count(name), params: Params::floats(&[delta as f32]) });
        Ok(())
    }

    /// Draws a way from 1 to `ways`, never the one the counter `name` holds, which it queues remembering. The counter is
    /// read past what this script already queued for it, so that two calls in a row differ too.
    fn another(&self, name: &str, ways: f64) -> mlua::Result<i64> {
        const MAX_WAYS: f64 = 32_767.0;
        let refuse = |why: String| Err(mlua::Error::runtime(format!("`a.another(\"{name}\", {ways})` {why}")));
        if ways.fract() != 0.0 || !(1.0..=MAX_WAYS).contains(&ways) {
            return refuse("draws from 1 to a whole number, at most 32767".to_owned());
        }
        let stored = self.counter(name)?;
        let max = self.actor.facts.counters.max(name).unwrap_or(0);
        if f64::from(max) < ways {
            return refuse(format!("needs a counter whose `max` is at least {ways}, and this one's is {max}"));
        }
        let last = self
            .out
            .borrow()
            .iter()
            .filter(|command| command.name.counter().is_some_and(|key| **key == *name))
            .fold(stored, |value, command| CounterChange::of(command).after(value, max));
        let (last, ways) = (i64::from(last), ways as i64);
        let draw = i64::from(self.rng.borrow_mut().next_u15());
        let way = if ways > 1 && (1..=ways).contains(&last) {
            let way = 1 + draw % (ways - 1);
            way + i64::from(way >= last)
        } else {
            1 + draw % ways
        };
        // The way itself, not what to add: another script may change the counter before this command is reached.
        self.out.borrow_mut().push(Command { name: Name::count(name), params: Params::floats(&[way as f32, 1.0]) });
        Ok(way)
    }

    /// Queues the walk group to `(x, z)`.
    fn walk(&self, x: f32, z: f32, blend: &str) -> mlua::Result<()> {
        let blend = blend_of(blend)?;
        if self.from_mod {
            check_params("walk", Params::floats(&[x, z]), None)?;
        }
        walk_commands(&mut self.out.borrow_mut(), x, z, self.actor.facts.sleeping, blend);
        Ok(())
    }

    /// Refuses a qualified name that is no action and, in a mod's script, any name that is neither an action nor a
    /// declared command: the controller drops it without a word.
    fn check_command(&self, name: &str) -> mlua::Result<()> {
        let qualified = name.contains(':');
        if (qualified || self.from_mod)
            && !self.rules.has_action(name, self.actor.facts.layers)
            && (qualified || self.rules.command(name).is_none())
        {
            return Err(mlua::Error::runtime(format!("unavailable action or command `{name}`")));
        }
        Ok(())
    }

    /// The stored origin of an action object; a missing one stops the script and is remembered.
    fn origin(&self, object: &str) -> mlua::Result<[f32; 3]> {
        self.actor
            .action_origins
            .iter()
            .find(|entry| entry.action_name == object)
            .map(|entry| entry.stored_origin)
            .ok_or_else(|| {
                *self.missing.borrow_mut() = Some(object.to_owned());
                mlua::Error::runtime(format!("missing stored action origin for `{object}`"))
            })
    }

    /// Queues the walk group to the stored origin of `object`.
    fn walk_to(&self, object: &str, blend: &str) -> mlua::Result<()> {
        let [x, _, z] = self.origin(object)?;
        self.walk(x, z, blend)
    }
}

/// Refuses parameters the controller would fail on when it reaches the command: a number that is not finite or is past
/// the largest whole number a binary32 counts exactly (the `wait` action's own limit), `face` steps that are not a face
/// cue, a `blend` without a length of at least one tick (the pose is divided by it), and, for a clip of `clip_period`
/// frames, a repeat count its frame bound cannot hold, and a way to face without its numbers.
fn check_params(name: &str, params: Params, clip_period: Option<f32>) -> mlua::Result<()> {
    const MAX_NUMBER: f32 = 16_777_216.0;
    let bad = params.iter().any(|token| {
        token.routine_float().is_some_and(|value| !value.is_finite())
            || (token.as_text() != Some(tokens::INFINITE)
                && (!token.number().is_finite() || token.number().abs() > MAX_NUMBER))
    });
    if bad
        || (name == tokens::FACE && !valid_face(params))
        || (name == tokens::BLEND && params.get(1).map_or(0.0, Token::number) < 1.0)
        || clip_period.is_some_and(|period| Clip::new(period).set_params(&params).is_err())
        || params.has_broken_facing()
    {
        return Err(mlua::Error::runtime(format!("`{name}` has a parameter the game cannot run: {params:?}")));
    }
    Ok(())
}

/// One argument of `a.emit` after its name. A text stays a word until the command says what it is: a `face` takes the
/// names of faces, which are longer than a token.
enum Argument {
    Number(f32),
    Text(Word),
}

/// The arguments of `a.emit` after its name, at most [`MAX_PARAMS`].
struct Arguments {
    list: [Argument; MAX_PARAMS],
    count: usize,
}

impl Arguments {
    /// The arguments whose `count` values `argument` reads by position.
    fn collect(count: usize, mut argument: impl FnMut(usize) -> mlua::Result<Argument>) -> mlua::Result<Self> {
        let mut list = [const { Argument::Number(0.0) }; MAX_PARAMS];
        for index in 0..count {
            let argument = argument(index)?;
            if let Some(slot) = list.get_mut(index) {
                *slot = argument;
            }
        }
        if count > MAX_PARAMS {
            return Err(mlua::Error::runtime(ParamsError::TooMany { count }.to_string()));
        }
        Ok(Self { list, count })
    }

    /// The parameters of the command `command`: a `face` names its faces where its parameters hold face numbers, after
    /// the delay and then every other place.
    fn params(&self, command: &str, rules: &Rules) -> mlua::Result<Params> {
        let mut tokens = [Token::text(""); MAX_PARAMS];
        for (index, (token, argument)) in tokens.iter_mut().zip(&self.list[..self.count]).enumerate() {
            *token = match argument {
                Argument::Number(number) => Token::float(*number),
                Argument::Text(text) if command == tokens::FACE && index % 2 == 1 => face_token(text, rules)?,
                Argument::Text(text) => Token::copy_of(text).map_err(|e| mlua::Error::runtime(e.to_string()))?,
            };
        }
        Params::from_tokens(&tokens[..self.count]).map_err(|e| mlua::Error::runtime(e.to_string()))
    }
}

/// The face number of `text`: the slot of the face of that name, or the number it writes.
fn face_token(text: &str, rules: &Rules) -> mlua::Result<Token> {
    if let Some(slot) = rules.face_slot(text) {
        return Ok(Token::float(slot as f32));
    }
    match Token::copy_of(text) {
        Ok(token) if text.parse::<f32>().is_ok() => Ok(token),
        _ => Err(mlua::Error::runtime(format!("`{}` names no face `{text}`", tokens::FACE))),
    }
}

impl FromLuaMulti for Arguments {
    fn from_lua_multi(values: MultiValue, _: &Lua) -> mlua::Result<Self> {
        Self::collect(values.len(), |index| argument_of(&values[index]))
    }

    /// Reads the values straight off the stack: a `MultiValue` or a `Variadic` would allocate for every call, and so
    /// would a handle on each string.
    unsafe fn from_stack_multi(nvals: c_int, lua: &RawLua) -> mlua::Result<Self> {
        Self::collect(nvals.max(0) as usize, |index| {
            let idx = index as c_int - nvals;
            // SAFETY: `from_stack_multi` is called with the `nvals` values on top of the stack, so index
            // `-nvals + index` for `index < nvals` is one of them, as the provided implementation reads them.
            match unsafe { text_at(lua, idx) }.and_then(Word::from_text) {
                Some(word) => Ok(Argument::Text(word)),
                // SAFETY: the same index.
                None => argument_of(&unsafe { Value::from_stack(idx, lua) }?),
            }
        })
    }
}

fn argument_of(value: &Value) -> mlua::Result<Argument> {
    Ok(match value {
        Value::Integer(number) => Argument::Number(*number as f32),
        Value::Number(number) => Argument::Number(*number as f32),
        Value::String(text) => Argument::Text(Word::Owned(text.to_str()?.to_owned())),
        other => {
            return Err(mlua::Error::runtime(format!(
                "a parameter is a {}, not a number or a string",
                other.type_name()
            )));
        }
    })
}

fn blend_of(name: &str) -> mlua::Result<Blend> {
    Blend::from_name(name)
        .ok_or_else(|| mlua::Error::runtime(format!("the blend `{name}` is not both, before, after or neither")))
}

/// The table `a` and the slots its functions read, kept in the application data of the VM.
struct ActionApi {
    table: Table,
    /// The state of the functions that queue and draw.
    ambient: Rc<Ambient>,
    /// The [`Shared`] state of the others.
    shared: Rc<Ambient>,
}

/// A function of `a` that reads the state of the call in progress.
fn function<A, R>(
    lua: &Lua,
    ambient: &Rc<Ambient>,
    body: impl Fn(&ActionState<'_>, A) -> mlua::Result<R> + 'static,
) -> mlua::Result<Function>
where
    A: FromLuaMulti,
    R: IntoLuaMulti,
{
    let ambient = Rc::clone(ambient);
    lua.create_function(move |_, args: A| ambient.with(|state: &ActionState<'_>| body(state, args)))
}

impl ActionApi {
    /// The table `a` with its functions and, for the fields, the actor of the first call.
    fn new(lua: &Lua, actor: &Actor<'_>) -> mlua::Result<Self> {
        let ambient = Rc::new(Ambient::new("`a` can be used only during the call of the script it was given to"));
        let shared = Rc::new(Ambient::new("`a` can be used only during the call of the script it was given to"));
        let a = lua.create_table_with_capacity(0, 40)?;
        populate(&a, &scalars(&actor.facts))?;
        populate(&a, &own_scalars(actor))?;
        add_shared(lua, &shared, &a, "a")?;
        a.set(
            "emit",
            function(lua, &ambient, |state, (name, arguments): (Word, Arguments)| {
                if &*name == ROOM_LIGHT {
                    return state.emit_roomlight(&arguments);
                }
                if &*name == SCREEN {
                    return state.emit_screen(&arguments);
                }
                state.check_command(&name)?;
                state.queue(&name, arguments.params(&name, state.rules)?)
            })?,
        )?;
        a.set(
            "cue",
            function(lua, &ambient, |state, name: Word| {
                state.check_command(&name)?;
                state.queue(&name, Params::NONE)
            })?,
        )?;
        a.set(
            "sound",
            function(lua, &ambient, |state, name: Word| {
                if !state.rules.has_manual_audio_event(&name) {
                    return Err(mlua::Error::runtime(format!("unavailable manual audio event `{}`", name.as_str())));
                }
                state.out.borrow_mut().push(Command { name: Name::audio_event(name.as_str()), params: Params::NONE });
                Ok(())
            })?,
        )?;
        for (member, wear) in [("wear", true), ("unwear", false)] {
            a.set(member, function(lua, &ambient, move |state, key: Word| state.wardrobe(member, &key, wear))?)?;
        }
        for (member, shown) in [("show", true), ("hide", false)] {
            a.set(member, function(lua, &ambient, move |state, name: Word| state.prop(member, &name, shown))?)?;
        }
        a.set("play", function(lua, &ambient, |state, (name, clip): (Word, Word)| state.play(&name, &clip))?)?;
        a.set("say", function(lua, &ambient, |state, (name, ms): (Word, f64)| state.say(&name, ms))?)?;
        a.set("screen", function(lua, &ambient, |state, (name, ms): (Word, f64)| state.screen(&name, ms))?)?;
        a.set("shot", function(lua, &ambient, |state, (name, ms): (Word, f64)| state.shot(&name, ms))?)?;
        a.set(
            "roomlight",
            function(lua, &ambient, |state, (r, g, b, ms): (f64, f64, f64, f64)| state.roomlight([r, g, b], ms))?,
        )?;
        a.set("clock", function(lua, &ambient, |state, (h, m): (f64, Option<f64>)| state.clock(h, m))?)?;
        a.set(
            "count",
            function(lua, &ambient, |state, (name, delta): (Word, Option<f64>)| match delta {
                None => Ok(Some(state.counter(&name)?)),
                Some(delta) => state.count(&name, delta).map(|()| None),
            })?,
        )?;
        a.set("another", function(lua, &ambient, |state, (name, ways): (Word, f64)| state.another(&name, ways))?)?;
        a.set("give", function(lua, &ambient, |state, key: Word| state.give(&key))?)?;
        a.set(
            "walk",
            function(lua, &ambient, |state, (x, z, blend): (f64, f64, Word)| state.walk(x as f32, z as f32, &blend))?,
        )?;
        a.set(
            "walk_drawn",
            function(lua, &ambient, |state, blend: Word| {
                let blend = blend_of(&blend)?;
                let facts = &state.actor.facts;
                let (x, z) = coordinate_target((facts.active)("kotatsu"), &mut state.rng.borrow_mut());
                walk_commands(&mut state.out.borrow_mut(), x, z, facts.sleeping, blend);
                Ok(())
            })?,
        )?;
        a.set(
            "walk_to",
            function(lua, &ambient, |state, (object, blend): (Word, Word)| state.walk_to(&object, &blend))?,
        )?;
        a.set(
            "at_origin",
            function(lua, &ambient, |state, (command, object): (Word, Word)| {
                state.check_command(&command)?;
                let [x, _, z] = state.origin(&object)?;
                state.queue(&command, Params::floats(&[x, z]))
            })?,
        )?;
        a.set(
            "draw",
            function(lua, &ambient, |state, (): ()| {
                Ok(f64::from(crate::original::normalized(state.rng.borrow_mut().next_u15())))
            })?,
        )?;
        a.set("rand", function(lua, &ambient, |state, (): ()| Ok(i32::from(state.rng.borrow_mut().next_u15())))?)?;
        a.set(
            "rolled",
            function(lua, &ambient, |state, (command, modulus, offset): (Word, u16, i32)| {
                if modulus == 0 {
                    return Err(mlua::Error::runtime("a rolled step needs a nonzero modulus"));
                }
                state.check_command(&command)?;
                let value = i32::from(state.rng.borrow_mut().next_u15() % modulus) + offset;
                state.queue(&command, Params::floats(&[value as f32]))
            })?,
        )?;
        refuse_unknown_members(lua, &a, "a")?;
        Ok(Self { table: a, ambient, shared })
    }

    /// Writes the facts of the actor into the table, which scripts can only read.
    fn fill(&self, lua: &Lua, actor: &Actor<'_>) -> mlua::Result<()> {
        overwrite(lua, &self.table, &scalars(&actor.facts))?;
        overwrite(lua, &self.table, &own_scalars(actor))
    }
}

/// The fields `a` has and `f` does not.
fn own_scalars(actor: &Actor<'_>) -> [(&'static CStr, Scalar); 1] {
    [(c"kotatsu_active", Scalar::Boolean((actor.facts.active)("kotatsu")))]
}

/// The API of the VM, built by the first call.
fn api<'l>(lua: &'l Lua, actor: &Actor<'_>) -> mlua::Result<AppDataRef<'l, ActionApi>> {
    if let Some(api) = lua.app_data_ref::<ActionApi>() {
        return Ok(api);
    }
    lua.set_app_data(ActionApi::new(lua, actor)?);
    lua.app_data_ref::<ActionApi>().ok_or_else(|| mlua::Error::runtime("the actor table was not kept"))
}

/// One call of a script: the commands it queues go to `out`.
pub(crate) struct ActionCall<'a> {
    pub(crate) rules: &'a Rules,
    pub(crate) actor: &'a Actor<'a>,
}

impl ActionCall<'_> {
    /// Runs `script` for the actor, queuing its commands in `out`. A missing action origin stops the script; the draws
    /// made before it stay consumed, as in the original.
    pub(crate) fn run(&self, script: &ScriptDef, rng: &mut Rng, out: &mut Vec<Command>) -> Result<(), ExpansionError> {
        let (rules, actor) = (self.rules, self.actor);
        let vm = rules.vm();
        let preparing = |error| ExpansionError::Script(ScriptError::lua("preparing the actor", error));
        let api = api(vm.lua(), actor).map_err(preparing)?;
        api.fill(vm.lua(), actor).map_err(preparing)?;
        let state = ActionState {
            rules,
            actor,
            rng: RefCell::new(rng),
            out: RefCell::new(out),
            from_mod: script.run.mod_file.is_some(),
            missing: RefCell::new(None),
        };
        let shared = Shared { rules, facts: &actor.facts };
        let result = {
            let _shared = api.shared.install(&shared);
            let _installed = api.ambient.install(&state);
            vm.begin_call();
            script.run.function.call::<()>(api.table.clone())
        };
        let what = || format!("script `{}`", script.name);
        match (state.missing.take(), result) {
            (Some(object), _) => Err(ExpansionError::MissingActionOrigin {
                object,
                script: ScriptError::invalid(what()).at(&script.run),
            }),
            (None, Err(error)) => Err(ExpansionError::Script(ScriptError::lua(what(), error).at(&script.run))),
            (None, Ok(())) => Ok(()),
        }
    }
}
