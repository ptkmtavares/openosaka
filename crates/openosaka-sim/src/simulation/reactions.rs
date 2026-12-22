//! `reaction`: the events a world watches for the rules' reactions. What happened in an update is handed to the actor at
//! its end; she queues the scripts when nothing waits behind what she is doing ([`Brain`](super::Brain)). The catch-up
//! of the time the game was closed neither fires nor runs any.

use super::Simulation;
use crate::events::{Trigger, Watcher};
use openosaka_content::ContentStore;

/// The events of the reactions, which are watched in the order of the reactions.
#[derive(Default)]
pub(super) struct Reactions {
    pub(super) watcher: Watcher,
    /// The reactions whose event happened in the update so far, reused between updates.
    pub(super) fired: Vec<usize>,
}

impl Simulation<'_> {
    /// Starts watching the events of the reactions. One whose event this game does not have never fires.
    pub(super) fn watch_reactions(&mut self, content: &ContentStore) {
        let reactions = self.rules.reactions();
        let count = reactions.len();
        let watcher =
            Watcher::new(reactions.iter().map(|reaction| Trigger::resolve(self.tables, content, &reaction.selector)));
        self.reactions = Reactions { watcher, fired: Vec::with_capacity(count) };
        self.brain.pending.reserve(count);
        self.latch_reactions();
    }

    /// Takes what holds now as seen, so that only a later change fires.
    pub(super) fn latch_reactions(&mut self) {
        let mut watcher = std::mem::take(&mut self.reactions.watcher);
        watcher.latch(self);
        self.reactions.watcher = watcher;
    }

    /// Hands the actor the reactions whose events happened in the update just simulated; an `offline` one is dropped.
    pub(super) fn await_reactions(&mut self, offline: bool) {
        if offline {
            self.reactions.fired.clear();
            return;
        }
        if self.reactions.watcher.is_empty() {
            return;
        }
        let mut reactions = std::mem::take(&mut self.reactions);
        reactions.watcher.observe(self, self.updates, &mut reactions.fired);
        reactions.watcher.sort(&mut reactions.fired);
        for index in reactions.fired.drain(..) {
            self.brain.await_reaction(index);
        }
        self.reactions = reactions;
    }

    /// The reaction whose script is queued, and those waiting for the queue to drain, by name.
    pub fn reaction_state(&self) -> (Option<&str>, impl Iterator<Item = &str>) {
        let name = |index: usize| &*self.rules.reactions()[index].name;
        (self.brain.reacting.map(name), self.brain.pending.iter().map(move |&index| name(index)))
    }
}
