//! Debug hooks of a running [`Simulation`]. Each change goes through a mechanism the simulation already has (the
//! controller queue, the item setters, the shop open, the `ending` callback's flag), so a changed state evolves by the
//! normal rules; the queries change nothing.
use super::brain::Origin;
use super::{Simulation, World};
use crate::FactValue;
use crate::action::ExpansionError;
use crate::callbacks;
use crate::choice::{self, PickReport};
use crate::original::TAU;
use crate::script::scalars;
use crate::supplier::hour_of_day;
use openosaka_rules::ScriptError;

impl Simulation<'_> {
    /// Abandons the running action and the queue; with root preparation on, the actor then
    /// chooses its next action as usual.
    pub fn interrupt_action(&mut self) {
        self.controller.interrupt();
    }
    /// Actor money (`+60`).
    pub fn set_balance(&mut self, money: u32) {
        self.brain.balance = crate::Money::new(money);
    }
    /// The need words the supplier reads (`+50`, `+54`, `+58`).
    pub fn set_needs(&mut self, needs: crate::supplier::Needs) {
        self.brain.needs = needs;
    }
    /// Actor byte `+5c`. Only the flag: it plays no sleep transition (queue `sleepIn` for that).
    pub fn set_sleeping(&mut self, sleeping: bool) {
        self.brain.sleeping = sleeping;
    }
    /// Seconds of the game day (wrapped into one day); the lighting follows at once.
    pub fn set_world_seconds(&mut self, seconds: f32) {
        self.clock.seconds = seconds.rem_euclid(crate::original::DAY_SECONDS);
        self.lighting = self.clock.lighting(self.tables);
    }
    /// Game seconds per real second (the clock's ratio, constructor default 120).
    pub fn set_time_ratio(&mut self, ratio: f32) {
        self.clock.ratio = ratio;
    }
    /// Grants an item on the running progression. An accessory granted again comes off.
    pub fn grant_item(&mut self, key: &str) -> bool {
        let known = self.items.grant(key);
        self.sync_accessory_gates();
        known
    }
    /// Owns the accessory `key` and wears it alone, as `changeAcce` would had it drawn that one.
    pub fn wear_accessory(&mut self, key: &str) {
        self.items.grant(key);
        callbacks::unwear_active(&mut self.items);
        self.items.set_worn(key, true);
        self.sync_accessory_gates();
    }
    /// Receiver `vt+14(0)` for a known key; `false` for an unknown one.
    pub fn revoke_item(&mut self, key: &str) -> bool {
        let known = self.items.candidates.iter().any(|candidate| candidate.key == key);
        if known {
            self.items.deactivate(key);
            self.sync_accessory_gates();
        }
        known
    }
    /// Opens the TV shop on receiver `key` at its catalogue price (`004257a0`), replacing an open offer; `false` for
    /// an unknown key.
    pub fn force_offer(&mut self, key: &str) -> bool {
        let Some(candidate) = self.items.candidates.iter().find(|candidate| candidate.key == key) else { return false };
        self.shop.open(candidate.key, candidate.price, candidate.is_ending, self.brain.balance.get());
        true
    }
    /// Lets a waiting offer run out; `false` when none is waiting.
    pub fn expire_offer(&mut self) -> bool {
        self.shop.expire()
    }
    /// Requests the ending scene as the `ending` callback does; it starts in the next update.
    pub fn start_ending(&mut self) {
        callbacks::ending(&mut self.brain);
    }
    /// Debug hook: with `true`, each pick of the rules is reported until [`Self::take_picks`] takes it; `false` drops
    /// the reports. The reports change nothing in the game.
    pub fn log_picks(&mut self, on: bool) {
        if on {
            self.picks.get_or_insert_with(Vec::new);
        } else {
            self.picks = None;
        }
    }
    /// The reports of the picks made since the last call, in order; empty while picks are not logged.
    pub fn take_picks(&mut self) -> Vec<PickReport> {
        self.picks.as_mut().map(std::mem::take).unwrap_or_default()
    }
    /// What each choice would answer if the actor drew from it now, then each replacement's condition: the facts as
    /// they are, and copies of the generator, so that the game's draws are not touched.
    ///
    /// # Errors
    /// A function of the rules failed.
    pub fn explain_choices(&self) -> Result<Vec<PickReport>, ScriptError> {
        let items = &self.items;
        let active = |key: &str| items.active(key);
        let worn = |key: &str| items.is_worn(key);
        let world = world_of!(self, active, worn);
        let facts = self.brain.facts(&world, hour_of_day(self.clock.seconds), false);
        let mut reports = choice::explain(&self.rules, &facts, &self.rng)?;
        for report in &mut reports {
            report.update = self.updates;
        }
        Ok(reports)
    }
    /// Each value the rules read now as a field of `f`, then `a.kotatsu_active`.
    pub fn rule_facts(&self) -> Vec<(&'static str, FactValue)> {
        let items = &self.items;
        let active = |key: &str| items.active(key);
        let worn = |key: &str| items.is_worn(key);
        let world = world_of!(self, active, worn);
        let facts = self.brain.facts(&world, hour_of_day(self.clock.seconds), false);
        scalars(&facts)
            .into_iter()
            .map(|(name, value)| (name.to_str().unwrap_or_default(), value))
            .chain([("kotatsu_active", FactValue::Boolean(active("kotatsu")))])
            .collect()
    }
    /// What `f.repetition` answers for each script selected since the actor woke.
    pub fn repetitions(&self) -> impl Iterator<Item = (&str, f32)> {
        let history = &self.brain.history;
        history.counted().map(|key| (key, history.repetition(key)))
    }
    /// The script selected last, which `f.latest_is` asks about; `None` since the actor woke without one.
    pub fn latest_script(&self) -> Option<&str> {
        self.brain.history.latest()
    }
    /// The face she shows: its selector value and, when the rules declare a face there, its name.
    pub fn face(&self) -> Option<(u32, Option<&str>)> {
        // The selector of the face texture. Source: the `osaka_face` track target of the clips.
        let (_, value) = self.actor.shown_texture_selectors().find(|(target, _)| *target == "osaka_face")?;
        let slot = value as u32;
        Some((slot, self.rules.face_name(slot)))
    }
    /// Debug hook: shows the face of selector `slot` whatever her clips and `face` cues select, until `None` releases it.
    /// It draws nothing from the generator, changes nothing the rules read and is not saved.
    pub fn hold_face(&mut self, slot: Option<u32>) {
        self.actor.hold_face(slot);
    }
    /// Debug hook: abandons the running action and the queue, which would move her again, and puts the actor at the room
    /// position `position` (`x, z`) facing `heading` radians; what is `None` stays.
    pub fn place_actor(&mut self, position: Option<[f32; 2]>, heading: Option<f32>) {
        self.interrupt_action();
        if let Some([x, z]) = position {
            self.actor.instance[0] = x;
            self.actor.instance[2] = z;
        }
        if let Some(heading) = heading {
            let turned = heading.rem_euclid(TAU);
            self.actor.instance[4] = if turned > TAU / 2.0 { turned - TAU } else { turned };
        }
    }
    /// The key of every script of the rules, in the order declared.
    pub fn script_names(&self) -> impl Iterator<Item = &str> {
        self.rules.script_names()
    }
    /// Debug hook: runs the script `key` as a drawn key runs. It reads the actor as she is, its draws come from the
    /// game's generator, its effect on her applies, the history counts it and its commands join the queue. With
    /// `interrupt`, the running action and the queue are abandoned first. `false` when the script queues nothing now,
    /// or no script has the key.
    ///
    /// # Errors
    /// The script failed, or asked for an action object the actor has no origin for.
    pub fn run_script(&mut self, key: &str, interrupt: bool) -> Result<bool, ExpansionError> {
        let items = &self.items;
        let active = |key: &str| items.active(key);
        let worn = |key: &str| items.is_worn(key);
        let world = world_of!(self, active, worn);
        let origin = Origin::Debug { interrupt };
        self.brain.select(key, &world, &mut self.controller, &self.objects, &mut self.rng, origin)
    }
}
