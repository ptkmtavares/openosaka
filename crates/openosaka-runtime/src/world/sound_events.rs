//! Resolved presentation-only sound bindings. They never enter simulation state or its random stream.
use openosaka_content::ContentStore;
use openosaka_sim::{
    Tables,
    controller::ActionWitness,
    events::{Trigger, Watcher},
    simulation::{Simulation, SimulationError},
};

/// One mod sound bound to one event.
struct Binding {
    /// `<mod id>:<binding slug>`.
    id: String,
    /// The `sounds/` member the binding plays.
    member: String,
    /// A script emits it, instead of an event of the world.
    manual: bool,
}

/// The mod sound bindings of a world and the events they watch.
pub(super) struct SoundEvents {
    /// Binding ID order breaks ties between events on the same action witness or update.
    bindings: Vec<Binding>,
    /// The event of each binding, in the same order.
    watcher: Watcher,
    /// The bindings that fire in the current dispatch, reused between calls.
    pending: Vec<usize>,
    /// Every fired `(binding id, member)`, when a test or audit asked to see them.
    pub(super) recorded: Option<Vec<(String, String)>>,
}

impl SoundEvents {
    /// Resolves the events declared by rules; `None` when there are none or none is admitted.
    pub(super) fn new(tables: &Tables<'_>, content: &ContentStore, sim: &mut Simulation<'_>) -> Option<Self> {
        let declared = &tables.ruleset().tables().audio_events;
        if declared.is_empty() {
            return None;
        }
        let mut admitted = Vec::with_capacity(declared.len());
        for source in declared {
            let trigger = match &source.selector {
                Some(selector) => match Trigger::resolve(tables, content, selector) {
                    Some(trigger) => Some(trigger),
                    None => {
                        crate::warning!("audio", "audio-event/{}: unavailable or invalid selector", source.name);
                        continue;
                    }
                },
                None => None,
            };
            let binding =
                Binding { id: source.name.clone(), member: source.sound.clone(), manual: source.selector.is_none() };
            admitted.push((binding, trigger));
        }
        if admitted.is_empty() {
            return None;
        }
        admitted.sort_unstable_by(|(a, _), (b, _)| a.id.cmp(&b.id));
        let (bindings, triggers): (Vec<_>, Vec<_>) = admitted.into_iter().unzip();
        let mut watcher = Watcher::new(triggers);
        if watcher.watches_actions() || bindings.iter().any(|binding| binding.manual) {
            sim.enable_action_witnesses(true);
        }
        watcher.latch(sim);
        Some(Self { pending: Vec::with_capacity(bindings.len()), bindings, watcher, recorded: None })
    }

    /// Fires the bindings whose event this update made happen and plays their sounds on `audio`: action starts and
    /// emitted sounds in command order, then by kind of event. `tick` is the update just simulated.
    ///
    /// # Errors
    /// The condition of a sound failed.
    pub(super) fn dispatch(
        &mut self,
        sim: &mut Simulation<'_>,
        tick: u64,
        #[cfg(feature = "audio")] audio: Option<&openosaka_audio::Audio>,
    ) -> Result<(), SimulationError> {
        self.pending.clear();
        for witness in sim.take_action_witnesses() {
            match witness {
                ActionWitness::Dispatch { index } => self.watcher.action_started(index, &mut self.pending),
                ActionWitness::Sound { name } => self.pending.extend(
                    self.bindings
                        .iter()
                        .enumerate()
                        .filter(|(_, binding)| binding.manual && binding.id == name.as_str())
                        .map(|(index, _)| index),
                ),
                ActionWitness::Frame { .. } => {}
            }
        }
        self.watcher.observe(sim, tick, &mut self.pending);
        self.watcher.sort(&mut self.pending);
        for &index in &self.pending {
            let binding = &self.bindings[index];
            if !sim.sound_plays(&binding.id)? {
                continue;
            }
            #[cfg(feature = "audio")]
            if let Some(audio) = audio {
                audio.play_mod_effect(&binding.member);
            }
            if let Some(recorded) = &mut self.recorded {
                recorded.push((binding.id.clone(), binding.member.clone()));
            }
        }
        Ok(())
    }
}
