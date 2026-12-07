//! The run stage of scripts: the actor `a` a script function receives, and the commands it queues.
//!
//! A script lists its commands, walks and draws in the order the original performs them: `a.emit`, `a.cue`, `a.walk*` and
//! `a.at_origin` queue commands, `a.draw`, `a.rand`, `a.rolled` and the drawn walk take from the generator. Numbers become
//! binary32 float parameters (printed as the original's `%f`), strings become words.

use super::ScriptDef;
use crate::Rng;
use crate::action::{Actor, Blend, Command, ExpansionError, Params, Token, coordinate_target, walk_commands};
use crate::layer::Layer;
use crate::rules::Rules;
use mlua::{Value, Variadic};
use std::cell::RefCell;

/// The state a script call shares between the functions of `a`.
struct State<'a> {
    rng: RefCell<&'a mut Rng>,
    out: RefCell<&'a mut Vec<Command>>,
    /// The action object a script asked for that the actor has no origin for.
    missing: RefCell<Option<String>>,
}

/// One call of a script: the commands it queues go to `out`.
pub(crate) struct ActionCall<'a> {
    pub(crate) rules: &'a Rules,
    pub(crate) actor: &'a Actor<'a>,
}

fn params_of(values: &[Value]) -> mlua::Result<Params> {
    let mut tokens = Vec::with_capacity(values.len());
    for value in values {
        tokens.push(match value {
            Value::Integer(number) => Token::float(*number as f32),
            Value::Number(number) => Token::float(*number as f32),
            Value::String(text) => {
                let text = text.to_str()?;
                Token::copy_of(&text).map_err(|e| mlua::Error::runtime(e.to_string()))?
            }
            other => {
                return Err(mlua::Error::runtime(format!(
                    "a parameter is a {}, not a number or a string",
                    other.type_name()
                )));
            }
        });
    }
    Params::from_tokens(&tokens).map_err(|e| mlua::Error::runtime(e.to_string()))
}

fn blend_of(name: &str) -> mlua::Result<Blend> {
    Blend::from_name(name)
        .ok_or_else(|| mlua::Error::runtime(format!("the blend `{name}` is not both, before, after or neither")))
}

impl ActionCall<'_> {
    /// Runs `script` for the actor, queuing its commands in `out`. A missing action origin stops the script; the draws
    /// made before it stay consumed, as in the original.
    pub(crate) fn run(&self, script: &ScriptDef, rng: &mut Rng, out: &mut Vec<Command>) -> Result<(), ExpansionError> {
        let (rules, actor) = (self.rules, self.actor);
        let vm = rules.vm();
        let lua = vm.lua();
        let state = State { rng: RefCell::new(rng), out: RefCell::new(out), missing: RefCell::new(None) };
        let state = &state;
        let origin = |object: &str| -> mlua::Result<[f32; 3]> {
            actor
                .action_origins
                .iter()
                .find(|entry| entry.action_name == object)
                .map(|entry| entry.stored_origin)
                .ok_or_else(|| {
                    *state.missing.borrow_mut() = Some(object.to_owned());
                    mlua::Error::runtime(format!("missing stored action origin for `{object}`"))
                })
        };
        let result = lua.scope(|scope| {
            let a = lua.create_table_with_capacity(0, 16)?;
            a.set("sleeping", actor.sleeping)?;
            a.set("in_nightwear", actor.in_nightwear)?;
            a.set("kotatsu_active", actor.kotatsu_active)?;
            a.set(
                "layer",
                scope.create_function(|_, name: String| {
                    Layer::from_name(&name)
                        .map(|layer| actor.layers.includes(layer))
                        .ok_or_else(|| mlua::Error::runtime(format!("`{name}` is not a layer")))
                })?,
            )?;
            a.set(
                "emit",
                scope.create_function(|_, (name, params): (String, Variadic<Value>)| {
                    let params = params_of(&params)?;
                    state.out.borrow_mut().push(Command { name: rules.name(&name), params });
                    Ok(())
                })?,
            )?;
            a.set(
                "cue",
                scope.create_function(|_, name: String| {
                    state.out.borrow_mut().push(Command { name: rules.name(&name), params: Params::NONE });
                    Ok(())
                })?,
            )?;
            a.set(
                "walk",
                scope.create_function(|_, (x, z, blend): (f64, f64, String)| {
                    walk_commands(&mut state.out.borrow_mut(), x as f32, z as f32, actor.sleeping, blend_of(&blend)?);
                    Ok(())
                })?,
            )?;
            a.set(
                "walk_drawn",
                scope.create_function(|_, blend: String| {
                    let blend = blend_of(&blend)?;
                    let (x, z) = coordinate_target(actor.kotatsu_active, &mut state.rng.borrow_mut());
                    walk_commands(&mut state.out.borrow_mut(), x, z, actor.sleeping, blend);
                    Ok(())
                })?,
            )?;
            a.set(
                "walk_to",
                scope.create_function(|_, (object, blend): (String, String)| {
                    let [x, _, z] = origin(&object)?;
                    walk_commands(&mut state.out.borrow_mut(), x, z, actor.sleeping, blend_of(&blend)?);
                    Ok(())
                })?,
            )?;
            a.set(
                "at_origin",
                scope.create_function(|_, (command, object): (String, String)| {
                    let [x, _, z] = origin(&object)?;
                    state
                        .out
                        .borrow_mut()
                        .push(Command { name: rules.name(&command), params: Params::floats(&[x, z]) });
                    Ok(())
                })?,
            )?;
            a.set(
                "draw",
                scope.create_function(|_, ()| {
                    Ok(f64::from(crate::original::normalized(state.rng.borrow_mut().next_u15())))
                })?,
            )?;
            a.set("rand", scope.create_function(|_, ()| Ok(i32::from(state.rng.borrow_mut().next_u15())))?)?;
            a.set(
                "rolled",
                scope.create_function(|_, (command, modulus, offset): (String, u16, i32)| {
                    if modulus == 0 {
                        return Err(mlua::Error::runtime("a rolled step needs a nonzero modulus"));
                    }
                    let value = i32::from(state.rng.borrow_mut().next_u15() % modulus) + offset;
                    state
                        .out
                        .borrow_mut()
                        .push(Command { name: rules.name(&command), params: Params::floats(&[value as f32]) });
                    Ok(())
                })?,
            )?;
            a.set_readonly(true);
            vm.begin_call();
            script.run.call::<()>(a)
        });
        match (state.missing.take(), result) {
            (Some(object), _) => Err(ExpansionError::MissingActionOrigin(object)),
            (None, Err(error)) => Err(ExpansionError::Script(super::ScriptError::lua(&*script.name, error))),
            (None, Ok(())) => Ok(()),
        }
    }
}
