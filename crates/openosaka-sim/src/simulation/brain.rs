//! The actor's decisions: what she needs and remembers, how root preparation (`00411210`) picks a script and how a
//! script is expanded into the controller's queue.
use super::COMMANDS_HINT;
use crate::Rng;
use crate::action::{ActionOrigin, Actor, Command, ExpansionError, expand_selection};
use crate::choice::{Facts, PickReport, holds, pick_logged};
use crate::controller::{Controller, Objects};
use crate::counters::Counters;
use crate::date::Date;
use crate::layer::Layers;
use crate::options::ModOptions;
use crate::script::with_facts;
use crate::supplier::{
    ChiyoMimiPredicates, History, Needs, RegistryCandidate, first_supplier, hour_of_day, second_supplier,
};
use crate::world::minute_of_hour;
use openosaka_rules::declared::{FALLBACK, ReactionDef, Rules, Selection};

/// Actor `+80`: the Osaka constructor passes `[4e59a0]` = 600.0f (`0042da1f`) to `00410e20`.
const SUPPLIER_INTERVAL_SECONDS: f32 = 600.0;

/// What selects a script.
pub(super) enum Origin {
    /// The game asked for it: a choice drew it or a reaction waited for it; `offline` while the catch-up of the time the
    /// game was closed runs.
    Game { offline: bool },
    /// A debug tool asked for it: with `interrupt`, the running action and the queue are abandoned first, once the
    /// script has expanded.
    Debug { interrupt: bool },
}

/// Actor-owned decision state read and written by root preparation.
#[derive(Debug, Clone, Default)]
pub struct Brain {
    /// Actor needs.
    pub needs: Needs,
    /// Past keys.
    pub history: History,
    /// Byte `+5c`.
    pub sleeping: bool,
    /// Whether the actor is wearing nightwear; change toggles it. Source: actor byte +5d.
    pub in_nightwear: bool,
    /// Blocks TV offers until wakeup clears it. Source: actor byte +14c.
    pub offers_suppressed: bool,
    /// Queues the TV shop for the next eligible update. Source: actor byte +14d, written at `0044dda0`.
    pub shop_shown: bool,
    /// Queues the ending for the next update. Source: actor byte +14e, written at `0044ddb0`.
    pub ending_started: bool,
    /// Balance credited on wakeup and debited on purchase. Source: actor dword +60, initialized at `0042dcb9`.
    pub balance: crate::Money,
    /// Pending `0045bc40` write to world byte `+14` (`wakeup` 1, `sleep` 0), applied to the
    /// world clock by [`Simulation::step`](super::Simulation::step); it selects the tick's night palette.
    pub world_flag_write: Option<bool>,
    /// Saved world seconds `+84`.
    pub(super) saved_seconds: Option<f32>,
    /// Scratch of the script expansion: the commands of the script just selected.
    commands: Vec<Command>,
    /// The hidden `doorbell` script was just selected; the update rings the bell and clears it.
    pub(super) doorbell_rung: bool,
    /// The reactions whose events happened, in that order, waiting for the queue to drain: positions in
    /// [`Rules::reactions`].
    pub(super) pending: Vec<usize>,
    /// The reaction whose script is queued, until the queue drains again.
    pub(super) reacting: Option<usize>,
    /// The counters of the mods, which the save keeps.
    pub counters: Counters,
    /// What is in effect for the options of the mods.
    pub options: ModOptions,
}

/// Inputs that are part of the world/save state rather than the actor.
pub struct World<'a> {
    /// Seconds of day.
    pub seconds: f32,
    /// The calendar date of the session.
    pub date: Date,
    /// Provider byte `+14` read through context virtual `+80`.
    pub context_flag: bool,
    /// Registry activation `P(k)` (receiver virtual `+18`).
    pub active: &'a dyn Fn(&str) -> bool,
    /// Registry candidates.
    pub candidate_registry: &'a [RegistryCandidate<'a>],
    /// `chiyoMimi` predicates, if the lookup succeeds.
    pub chiyo_mimi: Option<ChiyoMimiPredicates>,
    /// Whether the accessory of this item key is worn.
    pub worn: &'a dyn Fn(&str) -> bool,
    /// The garment she wears, by its item key.
    pub clothing: &'a str,
    /// Stored action origins.
    pub action_origins: &'a [ActionOrigin<'a>],
    /// The layers played.
    pub layers: Layers,
    /// The rules the scripts and choices read.
    pub rules: &'a Rules,
}

impl Brain {
    /// Construction state: `+60 = 50000`, scalars/bytes zero, history empty.
    pub fn new() -> Self {
        Self { balance: crate::Money::new(50_000), ..Self::default() }
    }

    /// Applies the selected script's effect without clamping. Source: `0044bf80`.
    fn selected(&mut self, selection: Selection, offline: bool) {
        match selection {
            Selection::Eat => {
                self.needs.sleepiness += 10.0;
                self.needs.hunger = 0.0;
            }
            Selection::Wakeup => {
                self.history.clear();
                self.counters.wake();
                if !offline {
                    self.balance = self.balance.wrapping_add(5000);
                }
                self.needs.restlessness = 0.0;
                self.needs.sleepiness = 0.0;
                self.sleeping = false;
                self.offers_suppressed = false;
                self.world_flag_write = Some(true);
            }
            Selection::Sleep => {
                self.sleeping = true;
                self.world_flag_write = Some(false);
            }
            Selection::Roll => self.needs.sleepiness -= 10.0,
            Selection::Relax => self.needs.sleepiness -= 20.0,
            Selection::Change => self.in_nightwear = !self.in_nightwear,
            Selection::Grooming => self.needs.restlessness -= 10.0,
            Selection::Teleporter => self.needs.sleepiness += 10.0,
            Selection::Doorbell => self.doorbell_rung = true,
            Selection::Other => {}
        }
    }

    /// Root preparation `00411210` up to (not including) the controller update.
    pub fn prepare(
        &mut self,
        world: &World<'_>,
        controller: &mut Controller,
        objects: &Objects<'_>,
        rng: &mut Rng,
    ) -> Result<(), ExpansionError> {
        self.prepare_with_policy(world, controller, objects, rng, false, None)
    }

    /// An error of the rules is a defect of the rules, not a state to recover from: the needs advanced and the draws
    /// taken before it stay applied, and a retry would advance them again.
    #[expect(clippy::neg_cmp_op_on_partial_ord, reason = "NaN must take the negated branch, as in the source")]
    pub(super) fn prepare_with_policy(
        &mut self,
        world: &World<'_>,
        controller: &mut Controller,
        objects: &Objects<'_>,
        rng: &mut Rng,
        offline: bool,
        mut picks: Option<&mut Vec<PickReport>>,
    ) -> Result<(), ExpansionError> {
        let rules = world.rules;
        let hour = hour_of_day(world.seconds);
        let mut key = "";
        // Nothing waits behind the action she is doing, if any: a waiting reaction goes next, ahead of the fallback and
        // of a timed script, which would otherwise keep the queue from draining.
        let drained = controller.queue_is_empty();
        if drained {
            self.reacting = None;
        }
        // What waits is for the player to see: the catch-up of the time the game was closed leaves it waiting.
        let reacted = drained && !offline && self.react(world, controller, objects, rng)?;
        if drained && !reacted && controller.current().is_none() {
            let facts = self.facts(world, hour, offline);
            key = pick_logged(rules, FALLBACK, rules.fallback(), &facts, rng, picks.as_deref_mut())
                .map_err(ExpansionError::Script)?;
        }
        let saved = *self.saved_seconds.get_or_insert(world.seconds);
        if reacted {
            return Ok(());
        }
        if key.is_empty() {
            let elapsed = world.seconds - saved;
            if elapsed < 0.0 || !(elapsed < SUPPLIER_INTERVAL_SECONDS) {
                self.needs.advance(hour);
                let facts = self.facts(world, hour, offline);
                let first = first_supplier(rules, &facts, controller.queue_len(), rng, picks.as_deref_mut())
                    .map_err(ExpansionError::Script)?;
                key = second_supplier(rules, first, &facts, rng, picks).map_err(ExpansionError::Script)?;
                self.saved_seconds = Some(world.seconds);
            }
        }
        if key.is_empty() {
            return Ok(());
        }
        self.select(key, world, controller, objects, rng, Origin::Game { offline }).map(drop)
    }

    /// Queues the script of the first waiting reaction whose `when` holds and whose script queues something; the ones
    /// before it are dropped. `false` when none does.
    fn react(
        &mut self,
        world: &World<'_>,
        controller: &mut Controller,
        objects: &Objects<'_>,
        rng: &mut Rng,
    ) -> Result<bool, ExpansionError> {
        let rules = world.rules;
        while !self.pending.is_empty() {
            let index = self.pending.remove(0);
            let Some(reaction) = rules.reactions().get(index) else { continue };
            if !self.reaction_holds(reaction, world, rng)? {
                continue;
            }
            if self.select(&reaction.script, world, controller, objects, rng, Origin::Game { offline: false })? {
                self.reacting = Some(index);
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether the `when` of `reaction` holds now.
    pub(super) fn reaction_holds(
        &self,
        reaction: &ReactionDef,
        world: &World<'_>,
        rng: &mut Rng,
    ) -> Result<bool, ExpansionError> {
        let Some(when) = &reaction.when else { return Ok(true) };
        let (rules, facts) = (world.rules, self.facts(world, hour_of_day(world.seconds), false));
        with_facts(rules, &facts, rng, |call| holds(rules, "a reaction's `when`", when, call.table()))
            .map_err(ExpansionError::Script)
    }

    /// The event of the reaction at `index` happened: it waits for the queue to drain, once however often its event
    /// happens, and not while its own script is queued.
    pub(super) fn await_reaction(&mut self, index: usize) {
        if self.reacting != Some(index) && !self.pending.contains(&index) {
            self.pending.push(index);
        }
    }

    /// Expands the script of `key` for the actor and queues its commands: the effect of selecting it applies and the
    /// history counts it. `false` when no script has the key or it queues nothing, which changes only the generator.
    pub(super) fn select(
        &mut self,
        key: &str,
        world: &World<'_>,
        controller: &mut Controller,
        objects: &Objects<'_>,
        rng: &mut Rng,
        origin: Origin,
    ) -> Result<bool, ExpansionError> {
        let (offline, interrupt) = match origin {
            Origin::Game { offline } => (offline, false),
            Origin::Debug { interrupt } => (false, interrupt),
        };
        // The expansion works in a scratch the brain keeps, taken out so that the actor inputs can borrow the brain.
        let mut commands = std::mem::take(&mut self.commands);
        commands.clear();
        commands.reserve(COMMANDS_HINT);
        let expanded = expand_selection(key, &decision(self, world, offline), rng, &mut commands);
        let result = expanded.map(|selected| {
            let Some((key, selection)) = selected.filter(|_| !commands.is_empty()) else { return false };
            if interrupt {
                controller.interrupt();
            }
            self.selected(selection, offline);
            for command in &commands {
                // `004114c6` ignores the insertion result; unregistered names are dropped there.
                controller.push(command, objects);
            }
            self.history.append(key);
            true
        });
        self.commands = commands;
        result
    }
}

impl Brain {
    /// What the rules read of the actor and the world at this moment.
    pub(super) fn facts<'a>(&'a self, world: &'a World<'a>, hour: i32, offline: bool) -> Facts<'a> {
        Facts {
            layers: world.layers,
            offline,
            sleeping: self.sleeping,
            in_nightwear: self.in_nightwear,
            hour,
            minute: minute_of_hour(world.seconds),
            date: world.date,
            needs: self.needs,
            context_flag: world.context_flag,
            offers_suppressed: self.offers_suppressed,
            balance: self.balance.get(),
            candidate_registry: world.candidate_registry,
            chiyo_mimi: world.chiyo_mimi,
            active: world.active,
            history: &self.history,
            clothing: world.clothing,
            worn: world.worn,
            counters: &self.counters,
            options: &self.options,
        }
    }
}

/// Actor inputs for script expansion at this moment.
pub(super) fn decision<'a>(brain: &'a Brain, world: &'a World<'a>, offline: bool) -> Actor<'a> {
    Actor {
        facts: brain.facts(world, hour_of_day(world.seconds), offline),
        action_origins: world.action_origins,
        rules: world.rules,
    }
}
