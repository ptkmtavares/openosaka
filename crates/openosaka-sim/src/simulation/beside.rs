//! Scripts that run beside what she is doing: those at frames of a clip ([`marker`](super::marker)) and those of the
//! reactions declared `at_once`. What such a script queues takes effect in the update that runs it, except an action, which
//! waits its turn in her queue.

use super::brain::decision;
use super::{Simulation, SimulationError, World};
use crate::action::Command;
use crate::callbacks::{CallbackEvent, CounterChange};
use crate::controller::ActionWitness;
use crate::script::ActionCall;
use openosaka_rules::declared::ScriptDef;
use openosaka_rules::tokens;

impl Simulation<'_> {
    /// Runs `script` now. `commands` is a scratch the caller keeps between calls.
    pub(super) fn play_beside(
        &mut self,
        script: &ScriptDef,
        commands: &mut Vec<Command>,
        offline: bool,
    ) -> Result<(), SimulationError> {
        commands.clear();
        let items = &self.items;
        let active = |key: &str| items.active(key);
        let worn = |key: &str| items.is_worn(key);
        let world = world_of!(self, active, worn);
        let actor = decision(&self.brain, &world, offline);
        ActionCall { rules: &self.rules, actor: &actor }.run(script, &mut self.rng, commands)?;
        let mut counted = false;
        for command in &*commands {
            if let Some(key) = command.name.counter() {
                // At once, for the next script of this update to read.
                if !offline {
                    counted |= self.brain.counters.change(key, CounterChange::of(command), self.date);
                }
            } else if let Some(event) = CallbackEvent::of_cue(command) {
                self.actor.callbacks.push(event);
            } else if command.name.is_audio_event() {
                if !offline && let Some(events) = &mut self.action_witnesses {
                    events.push(ActionWitness::Sound { name: command.name.clone() });
                }
            } else if command.name == tokens::FACE {
                self.actor.show_face(command.params)?;
            } else {
                self.controller.push(command, &self.objects);
            }
        }
        if counted {
            self.request_save();
        }
        Ok(())
    }

    /// Runs the scripts of the waiting reactions declared `at_once` whose `when` holds, in the order their events
    /// happened, and drops the others of them. The rest keep waiting for her.
    pub(super) fn run_reactions_at_once(&mut self) -> Result<(), SimulationError> {
        let mut commands = Vec::new();
        let mut at = 0;
        while let Some(&index) = self.brain.pending.get(at) {
            let Some(reaction) = self.rules.reactions().get(index).filter(|reaction| reaction.at_once) else {
                at += 1;
                continue;
            };
            self.brain.pending.remove(at);
            let items = &self.items;
            let active = |key: &str| items.active(key);
            let worn = |key: &str| items.is_worn(key);
            let world = world_of!(self, active, worn);
            if !self.brain.reaction_holds(reaction, &world, &mut self.rng)? {
                continue;
            }
            if let Some(script) = self.rules.script(&reaction.script).cloned() {
                self.play_beside(&script, &mut commands, false)?;
            }
        }
        Ok(())
    }
}
