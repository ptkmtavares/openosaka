//! Resolved presentation-only sound bindings. They never enter simulation state or its random stream.
use std::num::NonZeroU32;

use openosaka_content::{
    ContentStore,
    mods::{SoundEventSelector, animation_ticket},
};
use openosaka_sim::{Tables, items::ItemKind, registry::Kind, simulation::Simulation};

/// The simulation condition that plays a mod's sound. Indices are positions in `Tables::base_entries()` (actions) or
/// `Tables::receivers()` (items).
#[derive(Clone)]
enum Trigger {
    /// A script explicitly emits this event.
    Manual,
    /// The action starts.
    ActionStart(usize),
    /// The action's clip crosses the frame.
    ActionFrame(usize, u32),
    /// The TV shop offers the item.
    Offer(usize),
    /// The item is bought.
    Purchase(usize),
    /// The clothing or accessory becomes worn.
    Worn(usize),
    /// The room item becomes shown.
    Shown(usize),
    /// A decoration's animation cycle picks the clip whose ticket range is `start..end` at a cycle boundary.
    Cycle { family: String, ticks: u32, total: NonZeroU32, start: u32, end: u32 },
}

impl Trigger {
    /// The order same-update triggers play in. Action-queue triggers keep command order; the others follow by kind.
    fn rank(&self) -> (u8, u32) {
        match self {
            Self::Manual | Self::ActionStart(_) => (0, 0),
            Self::ActionFrame(_, frame) => (1, *frame),
            Self::Offer(_) => (2, 0),
            Self::Purchase(_) => (3, 0),
            Self::Worn(_) => (4, 0),
            Self::Shown(_) => (5, 0),
            Self::Cycle { .. } => (6, 0),
        }
    }
}

/// One mod sound bound to one trigger.
struct Binding {
    /// `<mod id>:<binding slug>`.
    id: String,
    /// The `sounds/` member the binding plays.
    member: String,
    trigger: Trigger,
    /// The edge detector of the trigger: for `ActionFrame`, whether the frame was already crossed since the action's
    /// last dispatch; for `Worn` and `Shown`, the gate value of the previous update (initially that of the start).
    latched: bool,
}

/// The mod sound bindings of a world and the state that detects their edges between updates.
pub(super) struct SoundEvents<'r> {
    /// The rows of the rules the indices of the bindings refer to.
    tables: &'r Tables<'r>,
    /// Binding ID order breaks ties between triggers on the same action witness or update.
    bindings: Vec<Binding>,
    /// The item the shop offered at the previous dispatch.
    offer: Option<usize>,
    /// The tick of the previous dispatch (cycle boundaries need to see every tick).
    sampled_tick: Option<u64>,
    /// The bindings that fire in the current dispatch, reused between calls.
    pending: Vec<usize>,
    /// Every fired `(binding id, member)`, when a test or audit asked to see them.
    pub(super) recorded: Option<Vec<(String, String)>>,
}

impl<'r> SoundEvents<'r> {
    /// Resolves the events declared by rules; `None` when there are none or none is admitted.
    pub(super) fn new(tables: &'r Tables<'r>, content: &ContentStore, sim: &mut Simulation<'_>) -> Option<Self> {
        let declared = &tables.ruleset().tables().audio_events;
        if declared.is_empty() {
            return None;
        }
        let mut bindings = Vec::with_capacity(declared.len());
        for source in declared {
            let trigger = match &source.selector {
                Some(selector) => match trigger_of(tables, content, selector) {
                    Some(trigger) => trigger,
                    None => {
                        crate::warning!("audio", "audio-event/{}: unavailable or invalid selector", source.name);
                        continue;
                    }
                },
                None => Trigger::Manual,
            };
            let latched = gate(tables, &trigger, sim);
            bindings.push(Binding { id: source.name.clone(), member: source.sound.clone(), trigger, latched });
        }
        if bindings.is_empty() {
            return None;
        }
        bindings.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        if bindings.iter().any(|binding| {
            matches!(binding.trigger, Trigger::Manual | Trigger::ActionStart(_) | Trigger::ActionFrame(..))
        }) {
            sim.enable_action_witnesses(true);
        }
        let offer = offered(tables, sim);
        Some(Self {
            tables,
            pending: Vec::with_capacity(bindings.len()),
            bindings,
            offer,
            sampled_tick: None,
            recorded: None,
        })
    }

    /// Fires the bindings whose condition this update made true and plays their sounds on `audio`, in the order of
    /// [`Trigger::rank`]. `tick` is the update just simulated and `seed` the run's seed (cycle tickets draw from it).
    pub(super) fn dispatch(
        &mut self,
        sim: &mut Simulation<'_>,
        seed: u32,
        tick: u64,
        #[cfg(feature = "audio")] audio: Option<&openosaka_audio::Audio>,
    ) {
        self.pending.clear();
        for witness in sim.take_action_witnesses() {
            for (index, binding) in self.bindings.iter_mut().enumerate() {
                match (&binding.trigger, &witness) {
                    (
                        Trigger::ActionStart(action),
                        openosaka_sim::controller::ActionWitness::Dispatch { index: current },
                    ) if action == current => self.pending.push(index),
                    (
                        Trigger::ActionFrame(action, _),
                        openosaka_sim::controller::ActionWitness::Dispatch { index: current },
                    ) if action == current => binding.latched = false,
                    (
                        Trigger::ActionFrame(action, frame),
                        openosaka_sim::controller::ActionWitness::Frame { index: current, from, to },
                    ) if action == current && !binding.latched && crosses(*from, *to, *frame) => {
                        binding.latched = true;
                        self.pending.push(index);
                    }
                    (Trigger::Manual, openosaka_sim::controller::ActionWitness::Sound { name })
                        if name.as_str() == binding.id =>
                    {
                        self.pending.push(index);
                    }
                    _ => {}
                }
            }
        }
        let offer = offered(self.tables, sim);
        let charge = sim.take_shop_charge().and_then(|key| receiver(self.tables, key));
        for (index, binding) in self.bindings.iter_mut().enumerate() {
            let fire = match &binding.trigger {
                Trigger::Manual | Trigger::ActionStart(_) | Trigger::ActionFrame(..) => false,
                Trigger::Offer(item) => offer == Some(*item) && offer != self.offer,
                Trigger::Purchase(item) => charge == Some(*item),
                Trigger::Worn(_) | Trigger::Shown(_) => {
                    let current = gate(self.tables, &binding.trigger, sim);
                    let rising = current && !binding.latched;
                    binding.latched = current;
                    rising
                }
                Trigger::Cycle { family, ticks, total, start, end } => {
                    cycle_boundary(self.sampled_tick, tick, *ticks) && {
                        let ticket = animation_ticket(seed, family, tick / u64::from(*ticks), *total);
                        *start <= ticket && ticket < *end
                    }
                }
            };
            if fire {
                self.pending.push(index);
            }
        }
        self.offer = offer;
        self.sampled_tick = Some(tick);
        self.pending.sort_by_key(|&index| self.bindings[index].trigger.rank());
        for &index in &self.pending {
            let binding = &self.bindings[index];
            #[cfg(feature = "audio")]
            if let Some(audio) = audio {
                audio.play_mod_effect(&binding.member);
            }
            if let Some(recorded) = &mut self.recorded {
                recorded.push((binding.id.clone(), binding.member.clone()));
            }
        }
    }
}

/// Whether the frame `frame` lies in `(from, to]`: a clip that rewinds, or starts on the frame, does not cross it.
fn crosses(from: f32, to: f32, frame: u32) -> bool {
    from < frame as f32 && frame as f32 <= to
}

/// Whether `tick` is a cycle boundary of a cycle of `ticks` ticks that the previous dispatch (`previous`) reached
/// without skipping a tick.
fn cycle_boundary(previous: Option<u64>, tick: u64, ticks: u32) -> bool {
    tick.is_multiple_of(u64::from(ticks))
        && previous.map_or(tick == 0, |previous| previous.checked_add(1) == Some(tick))
}

/// The position of the item `key` in `Tables::receivers()`.
fn receiver(tables: &Tables<'_>, key: &str) -> Option<usize> {
    tables.receivers().iter().position(|&(name, _, _)| name == key)
}

/// The item the open shop offer shows, if any.
fn offered(tables: &Tables<'_>, sim: &Simulation<'_>) -> Option<usize> {
    let shop = sim.shop();
    shop.candidate.filter(|_| shop.open).and_then(|candidate| receiver(tables, candidate.key))
}

/// The condition a `Worn` or `Shown` trigger watches; every other trigger has none.
fn gate(tables: &Tables<'_>, trigger: &Trigger, sim: &Simulation<'_>) -> bool {
    match *trigger {
        Trigger::Worn(index) => {
            let (key, kind, _) = tables.receivers()[index];
            match kind {
                ItemKind::Clothing => sim.clothing() == key,
                ItemKind::Accessory => sim.items().is_worn(key),
                _ => false,
            }
        }
        Trigger::Shown(index) => sim.items().scene_gate(tables.receivers()[index].0),
        _ => false,
    }
}

/// The trigger a selector names, or `None` when this game has no such action, item or cycle clip.
fn trigger_of(tables: &Tables<'_>, content: &ContentStore, selector: &SoundEventSelector) -> Option<Trigger> {
    let entries = || tables.base_entries().iter().chain(tables.hidden_entries().iter());
    let action = |name: &str| entries().position(|entry| entry.action == name);
    match selector {
        SoundEventSelector::ActionStart { action: name } => action(name).map(Trigger::ActionStart),
        SoundEventSelector::ActionFrame { action: name, frame } => {
            let index = action(name)?;
            let entry = entries().nth(index)?;
            if !matches!(entry.kind, Kind::Clip { .. } | Kind::Wrapper) || *frame == 0 {
                return None;
            }
            let period = openosaka_sim::controller::content_clip_period(content, entry.group).ok()?;
            ((*frame as f32) < period.trunc()).then_some(Trigger::ActionFrame(index, *frame))
        }
        SoundEventSelector::ShopOffer { item } => receiver(tables, item).map(Trigger::Offer),
        SoundEventSelector::ShopPurchase { item } => receiver(tables, item).map(Trigger::Purchase),
        SoundEventSelector::ItemWorn { item } => receiver(tables, item)
            .filter(|&i| matches!(tables.receivers()[i].1, ItemKind::Accessory | ItemKind::Clothing))
            .map(Trigger::Worn),
        SoundEventSelector::ItemShown { item } => {
            receiver(tables, item).filter(|&i| tables.receivers()[i].1 == ItemKind::RoomItem).map(Trigger::Shown)
        }
        SoundEventSelector::DecorCycle { decor, clip } => {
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
            Some(Trigger::Cycle {
                family: format!("decor/{}", decor.replace(':', "/")),
                ticks: cycle.ticks.get(),
                total: NonZeroU32::new(end)?,
                start,
                end: selected_end,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mod_sound_event_frame_crossings_ignore_rewinds_and_start_boundaries() {
        for (from, to, expected) in [
            (0.0, 5.0, true),
            (4.0, 8.0, true),
            (5.0, 8.0, false),
            (5.0, 5.0, false),
            (8.0, 4.0, false),
            (6.0, 9.0, false),
        ] {
            assert_eq!(crosses(from, to, 5), expected, "{from} -> {to}");
        }
    }

    #[test]
    fn mod_sound_event_cycle_requires_a_traversed_boundary() {
        assert!(cycle_boundary(None, 0, 10));
        assert!(cycle_boundary(Some(9), 10, 10));
        assert!(!cycle_boundary(Some(8), 10, 10));
        assert!(!cycle_boundary(None, 10, 10));
        assert!(!cycle_boundary(Some(10), 10, 10));
    }
}
