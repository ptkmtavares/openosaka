//! The conditions read outside her choices: what the rules show, loop and blow now (`decor_visibility`, `ambience`,
//! `wind`), and whether a sound plays on its event (`audio_event`). A condition draws nothing from the game, so it cannot
//! change what the actor does.

use super::{Simulation, SimulationError, World};
use crate::choice::holds;
use crate::script::with_condition_facts;
use crate::supplier::hour_of_day;
use openosaka_rules::declared::{Rules, WindDef};

/// What the conditions answered last.
pub(super) struct Decor {
    /// The seed of the world: with the number of the hour it fixes what `f.draw` answers.
    pub(super) seed: u32,
    /// The hour of day last read, and how many times it has changed.
    hour: i32,
    hours: u64,
    /// The answer of each condition, in declaration order.
    shown: Vec<bool>,
    /// Whether each loop plays, in declaration order.
    playing: Vec<bool>,
    /// Whether each wind blows, in declaration order.
    blowing: Vec<bool>,
}

impl Decor {
    /// No condition of `rules` read yet.
    pub(super) fn new(seed: u32, rules: &Rules) -> Self {
        Self {
            seed,
            hour: -1,
            hours: 0,
            shown: vec![false; rules.decor_conditions().len()],
            playing: vec![false; rules.ambiences().len()],
            blowing: vec![false; rules.winds().len()],
        }
    }
}

impl Simulation<'_> {
    /// Reads every decoration's condition against the facts as they are now. An update ends with it; the frame of a
    /// world that no update precedes asks for it.
    ///
    /// # Errors
    /// A condition failed or answered something else than a boolean.
    pub fn evaluate_decorations(&mut self) -> Result<(), SimulationError> {
        if self.decor.shown.is_empty() && self.decor.playing.is_empty() && self.decor.blowing.is_empty() {
            return Ok(());
        }
        let hour = self.count_hour();
        let items = &self.items;
        let active = |key: &str| items.active(key);
        let worn = |key: &str| items.is_worn(key);
        let world = world_of!(self, active, worn);
        let facts = self.brain.facts(&world, hour, false);
        let (rules, decor) = (&self.rules, &mut self.decor);
        with_condition_facts(rules, &facts, decor.seed, decor.hours, |call| {
            for (condition, shown) in rules.decor_conditions().iter().zip(&mut decor.shown) {
                *shown = holds(rules, "a decoration's `when`", &condition.when, call.next_table())?;
            }
            for (ambience, playing) in rules.ambiences().iter().zip(&mut decor.playing) {
                *playing = match &ambience.when {
                    Some(when) => holds(rules, "an ambience's `when`", when, call.next_table())?,
                    None => true,
                };
            }
            for (wind, blowing) in rules.winds().iter().zip(&mut decor.blowing) {
                *blowing = match &wind.when {
                    Some(when) => holds(rules, "a wind's `when`", when, call.next_table())?,
                    None => true,
                };
            }
            Ok(())
        })
        .map_err(SimulationError::Condition)
    }

    /// Whether the `audio_event` of this name plays on an event that happens now.
    ///
    /// # Errors
    /// Its condition failed or answered something else than a boolean.
    pub fn sound_plays(&mut self, name: &str) -> Result<bool, SimulationError> {
        if self.rules.sound_condition(name).is_none() {
            return Ok(true);
        }
        let hour = self.count_hour();
        let items = &self.items;
        let active = |key: &str| items.active(key);
        let worn = |key: &str| items.is_worn(key);
        let world = world_of!(self, active, worn);
        let facts = self.brain.facts(&world, hour, false);
        let rules = &self.rules;
        with_condition_facts(rules, &facts, self.decor.seed, self.decor.hours, |call| {
            rules
                .sound_condition(name)
                .map_or(Ok(true), |when| holds(rules, "a sound's `when`", when, call.next_table()))
        })
        .map_err(SimulationError::Condition)
    }

    /// The hour of day now, counting its changes.
    fn count_hour(&mut self) -> i32 {
        let hour = hour_of_day(self.clock.seconds);
        if hour != self.decor.hour {
            self.decor.hour = hour;
            self.decor.hours += 1;
        }
        hour
    }

    /// Each wind of the mods with whether it blows now, in declaration order.
    pub fn winds(&self) -> impl Iterator<Item = (&WindDef, bool)> {
        self.rules.winds().iter().zip(self.decor.blowing.iter().copied())
    }

    /// Each loop of the mods as `(name, sound, whether it plays)`, in declaration order.
    pub fn ambiences(&self) -> impl Iterator<Item = (&str, &str, bool)> {
        let declared = self.rules.ambiences().iter().zip(&self.decor.playing);
        declared.map(|(ambience, &playing)| (ambience.name.as_str(), ambience.sound.as_str(), playing))
    }

    /// Whether the decoration `<mod>:<slug>` is shown: what its condition answered last, or `true` when it has none.
    pub fn decor_shown(&self, id: &str) -> bool {
        let conditions = self.rules.decor_conditions();
        conditions.iter().position(|condition| condition.name == id).is_none_or(|index| self.decor.shown[index])
    }
}
