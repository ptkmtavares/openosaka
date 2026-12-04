//! Resolved presentation-only sound bindings. They never enter simulation state or its random stream.
use std::num::NonZeroU32;

use openosaka_content::{
    ContentStore, Origin,
    mods::{SoundEventBinding, SoundEventSelector, animation_ticket},
};
use openosaka_sim::{
    items::{ItemKind, RECEIVERS},
    registry::{ENTRIES, Kind},
    simulation::Simulation,
};

#[derive(Clone)]
enum Trigger {
    ActionStart(usize),
    ActionFrame(usize, u32),
    Offer(usize),
    Purchase(usize),
    Worn(usize),
    Shown(usize),
    Cycle { family: String, ticks: u32, total: NonZeroU32, start: u32, end: u32 },
}

struct Binding {
    id: String,
    member: String,
    trigger: Trigger,
    previous: bool,
}

pub(super) struct SoundEvents {
    bindings: Vec<Binding>,
    offer: Option<usize>,
    sampled_tick: Option<u64>,
    pending: Vec<usize>,
    pub(super) recorded: Option<Vec<(String, String)>>,
}

impl SoundEvents {
    pub(super) fn new(content: &ContentStore, sim: &mut Simulation<'_>) -> Option<Self> {
        let sources = content.sound_events();
        if sources.is_empty() {
            return None;
        }
        let mut bindings = Vec::new();
        for (position, source) in sources.iter().enumerate() {
            if sources[position + 1..].iter().any(|later| later.selector == source.selector) {
                continue;
            }
            let Some(trigger) = resolve(content, source) else {
                eprintln!("warning: sound-events/{}: unavailable or invalid selector", source.id.replace(':', "/"));
                continue;
            };
            let previous = gate(&trigger, sim);
            bindings.push(Binding { id: source.id.clone(), member: source.member.clone(), trigger, previous });
        }
        if bindings.is_empty() {
            return None;
        }
        bindings.sort_by(|a, b| a.id.cmp(&b.id));
        if bindings.iter().any(|binding| matches!(binding.trigger, Trigger::ActionStart(_) | Trigger::ActionFrame(..)))
        {
            sim.enable_action_witnesses(true);
        }
        let offer = offered(sim);
        Some(Self { pending: Vec::with_capacity(bindings.len()), bindings, offer, sampled_tick: None, recorded: None })
    }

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
                match (&binding.trigger, witness) {
                    (
                        Trigger::ActionStart(action),
                        openosaka_sim::controller::ActionWitness::Dispatch { index: current },
                    ) if *action == current => self.pending.push(index),
                    (
                        Trigger::ActionFrame(action, _),
                        openosaka_sim::controller::ActionWitness::Dispatch { index: current },
                    ) if *action == current => binding.previous = false,
                    (
                        Trigger::ActionFrame(action, frame),
                        openosaka_sim::controller::ActionWitness::Frame { index: current, from, to },
                    ) if *action == current && !binding.previous && crosses(from, to, *frame) => {
                        binding.previous = true;
                        self.pending.push(index);
                    }
                    _ => {}
                }
            }
        }
        let offer = offered(sim);
        let charge = sim.take_shop_charge().and_then(receiver);
        for (index, binding) in self.bindings.iter_mut().enumerate() {
            let fire = match &binding.trigger {
                Trigger::ActionStart(_) | Trigger::ActionFrame(..) => false,
                Trigger::Offer(item) => offer == Some(*item) && offer != self.offer,
                Trigger::Purchase(item) => charge == Some(*item),
                Trigger::Worn(_) | Trigger::Shown(_) => {
                    let current = gate(&binding.trigger, sim);
                    let rising = current && !binding.previous;
                    binding.previous = current;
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
        self.pending.sort_unstable_by_key(|&index| match &self.bindings[index].trigger {
            Trigger::ActionStart(_) => (0, 0, index),
            Trigger::ActionFrame(_, frame) => (1, *frame, index),
            Trigger::Offer(_) => (2, 0, index),
            Trigger::Purchase(_) => (3, 0, index),
            Trigger::Worn(_) => (4, 0, index),
            Trigger::Shown(_) => (5, 0, index),
            Trigger::Cycle { .. } => (6, 0, index),
        });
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

fn crosses(from: f32, to: f32, frame: u32) -> bool {
    from < frame as f32 && frame as f32 <= to
}

fn cycle_boundary(previous: Option<u64>, tick: u64, ticks: u32) -> bool {
    tick.is_multiple_of(u64::from(ticks))
        && previous.map_or(tick == 0, |previous| previous.checked_add(1) == Some(tick))
}

fn receiver(key: &str) -> Option<usize> {
    RECEIVERS.iter().position(|&(name, _, _)| name == key)
}
fn offered(sim: &Simulation<'_>) -> Option<usize> {
    let shop = sim.shop();
    shop.candidate.filter(|_| shop.open).and_then(|candidate| receiver(candidate.key))
}
fn gate(trigger: &Trigger, sim: &Simulation<'_>) -> bool {
    match *trigger {
        Trigger::Worn(index) => {
            let (key, kind, _) = RECEIVERS[index];
            match kind {
                ItemKind::Clothing => sim.clothing() == key,
                ItemKind::Accessory => sim.items().is_worn(key),
                _ => false,
            }
        }
        Trigger::Shown(index) => sim.items().scene_gate(RECEIVERS[index].0),
        _ => false,
    }
}
fn resolve(content: &ContentStore, source: &SoundEventBinding) -> Option<Trigger> {
    let owner = source.id.split_once(':')?.0;
    if content.origin(&format!("sounds/{}", source.member)) != Some(Origin::Mod(owner)) {
        return None;
    }
    let sound = content.load_sound(&source.member).ok()?;
    if sound.samples.len() / usize::from(sound.channels) > 10 * 48_000 {
        return None;
    }
    let action = |name: &str| ENTRIES.iter().position(|entry| entry.action == name);
    match &source.selector {
        SoundEventSelector::ActionStart { action: name } => action(name).map(Trigger::ActionStart),
        SoundEventSelector::ActionFrame { action: name, frame } => {
            let index = action(name)?;
            let entry = &ENTRIES[index];
            if !matches!(entry.kind, Kind::Clip { .. } | Kind::Wrapper) || *frame == 0 {
                return None;
            }
            let period = openosaka_sim::controller::content_clip_period(content, entry.group).ok()?;
            ((*frame as f32) < period.trunc()).then_some(Trigger::ActionFrame(index, *frame))
        }
        SoundEventSelector::ShopOffer { item } => receiver(item).map(Trigger::Offer),
        SoundEventSelector::ShopPurchase { item } => receiver(item).map(Trigger::Purchase),
        SoundEventSelector::ItemWorn { item } => receiver(item)
            .filter(|&i| matches!(RECEIVERS[i].1, ItemKind::Accessory | ItemKind::Clothing))
            .map(Trigger::Worn),
        SoundEventSelector::ItemShown { item } => {
            receiver(item).filter(|&i| RECEIVERS[i].1 == ItemKind::RoomItem).map(Trigger::Shown)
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
