//! The run stage of choices: the table of facts a `when` or a weight function receives.
//!
//! `f` carries the scalar facts as fields and the ones that need the engine as functions. A function that draws from the
//! generator draws once per pick and keeps its answer (`shop_offer`, `draw`), so the order of the calls is the order of the
//! draws and two records that ask the same question see the same answer.

use super::{ScriptError, Vm};
use crate::Rng;
use crate::choice::Facts;
use crate::supplier::pick_candidate;
use mlua::Table;
use std::cell::{Cell, RefCell};

/// The draws one pick has made so far, and the generator they come from.
struct Pick<'a> {
    rng: RefCell<&'a mut Rng>,
    shop: Cell<Option<Option<bool>>>,
    draws: RefCell<Vec<(String, f64)>>,
}

/// A pick in progress: its table of facts and the generator.
pub(crate) struct PickCall<'a, 'p> {
    pick: &'p Pick<'a>,
    table: Table,
}

impl PickCall<'_, '_> {
    /// The table of facts, the argument of every function of the pick.
    pub(crate) fn table(&self) -> &Table {
        &self.table
    }

    /// The next raw 15-bit draw, taken in the order of the pick.
    pub(crate) fn next_u15(&self) -> u16 {
        self.pick.rng.borrow_mut().next_u15()
    }
}

/// Runs `body` with the facts of the moment as a table `f` the functions of the rules can read.
pub(crate) fn with_facts<R>(
    vm: &Vm,
    facts: &Facts<'_>,
    rng: &mut Rng,
    body: impl FnOnce(&PickCall<'_, '_>) -> Result<R, ScriptError>,
) -> Result<R, ScriptError> {
    let lua = vm.lua();
    let pick = Pick { rng: RefCell::new(rng), shop: Cell::new(None), draws: RefCell::new(Vec::new()) };
    let mut outcome = None;
    let scoped = lua.scope(|scope| {
        let table = lua.create_table_with_capacity(0, 20)?;
        table.set("hour", facts.hour)?;
        table.set("hunger", facts.needs.hunger)?;
        table.set("sleepiness", facts.needs.sleepiness)?;
        table.set("restlessness", facts.needs.restlessness)?;
        table.set("sleeping", facts.sleeping)?;
        table.set("in_nightwear", facts.in_nightwear)?;
        table.set("context_flag", facts.context_flag)?;
        table.set("offers_suppressed", facts.offers_suppressed)?;
        table.set("offline", facts.offline)?;
        table.set("chiyo_mimi_worn", facts.chiyo_mimi.is_some_and(|receiver| receiver.is_accessory && receiver.v2c))?;
        table.set("latest", facts.history.latest())?;
        table.set("active", scope.create_function(|_, key: String| Ok((facts.active)(&key)))?)?;
        table.set(
            "repetition",
            scope.create_function(|_, key: String| Ok(f64::from(facts.history.repetition(&key))))?,
        )?;
        // `trunc(repetition * factor)` with the f32 product (`004abc70`).
        table.set(
            "repeated",
            scope.create_function(|_, (key, factor): (String, f64)| {
                Ok((facts.history.repetition(&key) * factor as f32).trunc() as i32)
            })?,
        )?;
        let pick = &pick;
        table.set(
            "shop_offer",
            scope.create_function(move |_, ()| {
                let offer = match pick.shop.get() {
                    Some(offer) => offer,
                    None => {
                        let mut rng = pick.rng.borrow_mut();
                        let offer = pick_candidate(facts.candidate_registry, facts.balance, &mut rng)
                            .map(|entry| entry.is_ending);
                        pick.shop.set(Some(offer));
                        offer
                    }
                };
                Ok(offer.map(|ending| if ending { "ending" } else { "regular" }))
            })?,
        )?;
        table.set(
            "draw",
            scope.create_function(move |_, stream: String| {
                if let Some((_, drawn)) = pick.draws.borrow().iter().find(|(name, _)| *name == stream) {
                    return Ok(*drawn);
                }
                let drawn = f64::from(crate::original::normalized(pick.rng.borrow_mut().next_u15()));
                pick.draws.borrow_mut().push((stream, drawn));
                Ok(drawn)
            })?,
        )?;
        table.set_readonly(true);
        outcome = Some(body(&PickCall { pick, table }));
        Ok(())
    });
    match (scoped, outcome) {
        (_, Some(outcome)) => outcome,
        (Err(error), None) => Err(ScriptError::lua("preparing the facts", error)),
        (Ok(()), None) => Err(ScriptError::invalid("the facts were never used")),
    }
}
