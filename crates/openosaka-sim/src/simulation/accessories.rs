//! The accessory nodes of the actor's model: the pose gates that follow what is worn. An accessory with a model of its own
//! has no node; the scene shows it from the worn flags.

use super::Simulation;

impl Simulation<'_> {
    /// Writes the gate of every accessory node from what is worn. An update writes only what it changes itself, so
    /// whatever changes the worn accessories outside one calls this.
    pub(super) fn sync_accessory_gates(&mut self) {
        for &(key, node) in self.tables.accessory_nodes() {
            self.actor.pose.set_gate(node, if self.items.is_worn(key) { 1.0 } else { 0.0 });
        }
    }

    /// Records what is worn before an update changes it.
    pub(super) fn remember_worn(&mut self) {
        let mut before = std::mem::take(&mut self.worn_before);
        before.clear();
        before.extend((0..self.accessory_slots.len()).map(|index| self.accessory_worn(index)));
        self.worn_before = before;
    }

    /// Writes the gates of the accessories the update put on or took off since [`Self::remember_worn`].
    pub(super) fn sync_changed_accessories(&mut self) {
        for (index, &(_, node)) in self.tables.accessory_nodes().iter().enumerate() {
            let worn = self.accessory_worn(index);
            if worn != self.worn_before[index] {
                self.actor.pose.set_gate(node, if worn { 1.0 } else { 0.0 });
            }
        }
    }

    /// Whether the accessory at `index` in constructor order is worn. Candidates are built in receiver order, so a
    /// receiver position indexes `worn`.
    fn accessory_worn(&self, index: usize) -> bool {
        self.accessory_slots[index].is_some_and(|slot| self.items.worn[slot])
    }
}
