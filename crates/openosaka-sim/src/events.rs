//! What a sound or a reaction waits for: an [`EventSelector`] resolved against the rows and content of a world, and the
//! edges between updates that fire it. Watching reads the world and draws nothing.

use crate::Tables;
use crate::items::ItemKind;
use crate::simulation::{Poked, Simulation};
use openosaka_content::{ContentStore, mods::animation_ticket};
use openosaka_rules::EventSelector;
use std::num::NonZeroU32;

/// An event of one world. Actions are positions in the action table, items positions in [`Tables::receivers`].
#[derive(Debug, Clone)]
pub struct Trigger(Kind);

#[derive(Debug, Clone)]
enum Kind {
    /// The action starts.
    ActionStart(usize),
    /// The TV shop offers the item.
    Offer(usize),
    /// The item is bought.
    Purchase(usize),
    /// The clothing or accessory becomes worn.
    Worn(usize),
    /// The room item becomes shown.
    Shown(usize),
    /// This is clicked.
    Poke(Poked),
    /// A decoration's animation cycle picks the clip whose ticket range is `start..end` at a cycle boundary.
    Cycle { decor: String, family: String, ticks: u32, total: NonZeroU32, start: u32, end: u32 },
}

impl Trigger {
    /// The event `selector` names, or `None` when this game has no such action, item or cycle clip.
    pub fn resolve(tables: &Tables<'_>, content: &ContentStore, selector: &EventSelector) -> Option<Self> {
        let entries = || tables.base_entries().iter().chain(tables.hidden_entries().iter());
        let receiver = |key: &str| receiver(tables, key);
        let kind = match selector {
            EventSelector::ActionStart { action } => {
                Kind::ActionStart(entries().position(|entry| entry.action == action)?)
            }
            EventSelector::ShopOffer { item } => Kind::Offer(receiver(item)?),
            EventSelector::ShopPurchase { item } => Kind::Purchase(receiver(item)?),
            EventSelector::ItemWorn { item } => Kind::Worn(
                receiver(item)
                    .filter(|&i| matches!(tables.receivers()[i].1, ItemKind::Accessory | ItemKind::Clothing))?,
            ),
            EventSelector::ItemShown { item } => {
                Kind::Shown(receiver(item).filter(|&i| tables.receivers()[i].1 == ItemKind::RoomItem)?)
            }
            EventSelector::Poke { node } => Kind::Poke(node.clone().map_or(Poked::Actor, Poked::Node)),
            EventSelector::DecorCycle { decor, clip } => {
                let decoration = content.room_decorations().iter().find(|entry| entry.id == *decor)?;
                let cycle = decoration.animation.as_ref()?;
                let mut end = 0u32;
                let mut range = None;
                for variant in &cycle.variants {
                    let start = end;
                    end += u32::from(variant.weight.get());
                    if variant.clip.rsplit('/').next() == Some(clip.as_str()) {
                        range = Some((start, end));
                    }
                }
                let (start, selected_end) = range?;
                Kind::Cycle {
                    decor: decor.clone(),
                    family: format!("decor/{}", decor.replace(':', "/")),
                    ticks: cycle.ticks.get(),
                    total: NonZeroU32::new(end)?,
                    start,
                    end: selected_end,
                }
            }
        };
        Some(Self(kind))
    }

    /// Where events of one update stand among each other: action starts, which keep the order of the commands, then by
    /// kind.
    fn rank(&self) -> u8 {
        match self.0 {
            Kind::ActionStart(_) => 0,
            Kind::Offer(_) => 1,
            Kind::Purchase(_) => 2,
            Kind::Worn(_) => 3,
            Kind::Shown(_) => 4,
            Kind::Cycle { .. } => 5,
            Kind::Poke(_) => 6,
        }
    }
}

/// The events watched in a world, and what held at the last update so that each fires on the edge. Its users name an
/// event by its position in the list it was built from.
#[derive(Debug, Default)]
pub struct Watcher {
    watched: Vec<Watched>,
    /// The item the shop offered at the previous update.
    offer: Option<usize>,
    /// The tick of the previous update (cycle boundaries need to see every tick).
    sampled_tick: Option<u64>,
}

#[derive(Debug)]
struct Watched {
    /// `None` never fires by itself: its user decides, and it only holds the position.
    trigger: Option<Trigger>,
    /// Whether the item was worn or shown at the previous update.
    latched: bool,
}

impl Watcher {
    /// Watches `triggers`, in this order. Nothing is latched until [`Self::latch`].
    pub fn new(triggers: impl IntoIterator<Item = Option<Trigger>>) -> Self {
        Self {
            watched: triggers.into_iter().map(|trigger| Watched { trigger, latched: false }).collect(),
            offer: None,
            sampled_tick: None,
        }
    }

    /// How many events are watched.
    pub fn len(&self) -> usize {
        self.watched.len()
    }

    /// Whether nothing is watched.
    pub fn is_empty(&self) -> bool {
        self.watched.is_empty()
    }

    /// Whether [`Self::action_started`] has to be told of the actions that start.
    pub fn watches_actions(&self) -> bool {
        self.watched.iter().any(|entry| matches!(entry.trigger, Some(Trigger(Kind::ActionStart(_)))))
    }

    /// Takes what holds in `sim` now as seen: it does not fire until it stops holding and holds again.
    pub fn latch(&mut self, sim: &Simulation<'_>) {
        for entry in &mut self.watched {
            entry.latched = entry.trigger.as_ref().is_some_and(|trigger| holds(trigger, sim));
        }
        self.offer = offered(sim);
        self.sampled_tick = None;
    }

    /// Adds to `fired` the events that are the start of the action at `action`.
    pub fn action_started(&self, action: usize, fired: &mut Vec<usize>) {
        for (index, entry) in self.watched.iter().enumerate() {
            if matches!(entry.trigger, Some(Trigger(Kind::ActionStart(watched))) if watched == action) {
                fired.push(index);
            }
        }
    }

    /// Adds to `fired` the events that the update of `sim` just simulated, `tick`, made happen, besides the action
    /// starts.
    pub fn observe(&mut self, sim: &Simulation<'_>, tick: u64, fired: &mut Vec<usize>) {
        let offer = offered(sim);
        let charge = sim.shop_charge().and_then(|key| receiver(sim.tables(), key));
        for (index, entry) in self.watched.iter_mut().enumerate() {
            let Some(trigger) = &entry.trigger else { continue };
            let fire = match &trigger.0 {
                Kind::ActionStart(_) => false,
                Kind::Offer(item) => offer == Some(*item) && offer != self.offer,
                Kind::Purchase(item) => charge == Some(*item),
                Kind::Poke(target) => sim.poked() == Some(target),
                Kind::Worn(_) | Kind::Shown(_) => {
                    let current = holds(trigger, sim);
                    let rising = current && !entry.latched;
                    entry.latched = current;
                    rising
                }
                Kind::Cycle { decor, family, ticks, total, start, end } => {
                    cycle_boundary(self.sampled_tick, tick, *ticks) && sim.decor_shown(decor) && {
                        let ticket = animation_ticket(sim.seed(), family, tick / u64::from(*ticks), *total);
                        *start <= ticket && ticket < *end
                    }
                }
            };
            if fire {
                fired.push(index);
            }
        }
        self.offer = offer;
        self.sampled_tick = Some(tick);
    }

    /// Orders events of one update by kind, keeping the order they were added in within a kind.
    pub fn sort(&self, fired: &mut [usize]) {
        fired.sort_by_key(|&index| self.watched[index].trigger.as_ref().map_or(0, Trigger::rank));
    }
}

/// Whether `tick` is a cycle boundary of a cycle of `ticks` ticks that the previous update (`previous`) reached without
/// skipping a tick.
fn cycle_boundary(previous: Option<u64>, tick: u64, ticks: u32) -> bool {
    tick.is_multiple_of(u64::from(ticks))
        && previous.map_or(tick == 0, |previous| previous.checked_add(1) == Some(tick))
}

/// The position of the item `key` in [`Tables::receivers`].
fn receiver(tables: &Tables<'_>, key: &str) -> Option<usize> {
    tables.receivers().iter().position(|&(name, _, _)| name == key)
}

/// The item the open shop offer shows, if any.
fn offered(sim: &Simulation<'_>) -> Option<usize> {
    let shop = sim.shop();
    shop.candidate.filter(|_| shop.open).and_then(|candidate| receiver(sim.tables(), candidate.key))
}

/// The condition a `Worn` or `Shown` trigger watches; every other trigger has none.
fn holds(trigger: &Trigger, sim: &Simulation<'_>) -> bool {
    match trigger.0 {
        Kind::Worn(index) => {
            let (key, kind, _) = sim.tables().receivers()[index];
            match kind {
                ItemKind::Clothing => sim.clothing() == key,
                ItemKind::Accessory => sim.items().is_worn(key),
                _ => false,
            }
        }
        Kind::Shown(index) => sim.items().scene_gate(sim.tables().receivers()[index].0),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_decoration_cycle_fires_only_on_a_traversed_boundary() {
        assert!(cycle_boundary(None, 0, 10));
        assert!(cycle_boundary(Some(9), 10, 10));
        assert!(!cycle_boundary(Some(8), 10, 10));
        assert!(!cycle_boundary(None, 10, 10));
        assert!(!cycle_boundary(Some(10), 10, 10));
    }
}
