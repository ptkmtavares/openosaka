//! What happens at frames of the clips she plays: the `marker_script` rules, which follow a clip whatever action plays it,
//! and the `events` of an action, resolved against the action objects of this world.
use super::brain::decision;
use super::{Simulation, SimulationError, World};
use crate::action::{Command, Name};
use crate::callbacks::{CallbackEvent, CounterChange};
use crate::controller::{ActionWitness, Objects};
use crate::layer::Layers;
use crate::predicate::{Circle, command_predicate};
use crate::tables::Tables;
use openosaka_rules::declared::{EventDef, Rules};
use openosaka_rules::tokens;
use std::sync::Arc;

struct Marker<S> {
    frame: u32,
    name: String,
    event: S,
}

struct Timeline<S> {
    period: f64,
    markers: Vec<Marker<S>>,
}

impl<S> Timeline<S> {
    fn crossed<E>(&self, from: f32, to: f32, mut run: impl FnMut(&S) -> Result<(), E>) -> Result<(), E> {
        if from >= to || to <= 0.0 {
            return Ok(());
        }
        let (from, to) = (f64::from(from.max(0.0)), f64::from(to));
        let first_lap = (from / self.period).floor() as u64;
        let last_lap = (to / self.period).floor() as u64;
        for lap in first_lap..=last_lap {
            let base = lap as f64 * self.period;
            let first = self.markers.partition_point(|marker| base + f64::from(marker.frame) <= from);
            for marker in &self.markers[first..] {
                if base + f64::from(marker.frame) > to {
                    break;
                }
                run(&marker.event)?;
            }
        }
        Ok(())
    }
}

pub(super) struct MarkerScripts {
    timelines: Vec<Option<Timeline<EventDef>>>,
    pub(super) commands: Vec<Command>,
}

impl MarkerScripts {
    pub(super) fn new(tables: &Tables<'_>, objects: &Objects<'_>, layers: Layers, rules: &Rules) -> Option<Self> {
        let defs = tables.ruleset().tables();
        if defs.marker_scripts.is_empty() && defs.actions.iter().all(|action| action.event_frames.is_empty()) {
            return None;
        }
        let mut timelines = Vec::new();
        for (index, entry) in tables.entries(layers).enumerate() {
            let mut markers = Vec::new();
            if let Some(period) = objects.clip_period(index).filter(|period| *period > 0.0 && period.is_finite()) {
                for binding in &defs.marker_scripts {
                    let Some(marker) = defs.animation_markers.iter().find(|marker| marker.name == binding.marker)
                    else {
                        continue;
                    };
                    if marker.clip != entry.group || f64::from(marker.frame) >= f64::from(period) {
                        continue;
                    }
                    let Some(script) = rules.script(&binding.script) else { continue };
                    markers.push(Marker {
                        frame: marker.frame,
                        name: binding.name.clone(),
                        event: EventDef::Script(script.clone()),
                    });
                }
                for (frame, event) in rules.action_events(entry.action) {
                    if f64::from(*frame) < f64::from(period) {
                        markers.push(Marker { frame: *frame, name: entry.action.to_owned(), event: event.clone() });
                    }
                }
                if !markers.is_empty() {
                    markers.sort_by(|a, b| (a.frame, &a.name).cmp(&(b.frame, &b.name)));
                    timelines.push(Some(Timeline { period: f64::from(period), markers }));
                    continue;
                }
            }
            timelines.push(None);
        }
        timelines.iter().any(Option::is_some).then(|| Self { timelines, commands: Vec::new() })
    }

    pub(super) fn crossed<E>(
        &self,
        index: usize,
        from: f32,
        to: f32,
        run: impl FnMut(&EventDef) -> Result<(), E>,
    ) -> Result<(), E> {
        if let Some(Some(timeline)) = self.timelines.get(index) {
            timeline.crossed(from, to, run)?;
        }
        Ok(())
    }
}

impl Simulation<'_> {
    pub(super) fn update_actor_and_markers(
        &mut self,
        actor_dt: f32,
        kotatsu: bool,
        offline: bool,
    ) -> Result<(), SimulationError> {
        // The mods' obstacles that stand now: those of no item, and those of a room item the room shows.
        let obstacles = &self.tables.ruleset().tables().obstacles;
        let items = &self.items;
        let mod_walks = self.tables.mod_walks();
        let mut predicate = |state: &crate::actor::ActorState<'_>, context: &str, command: &Command| {
            let standing =
                obstacles.iter().filter(|obstacle| obstacle.item.as_deref().is_none_or(|key| items.scene_gate(key)));
            let circles = standing.map(|obstacle| {
                let [x, z] = obstacle.center;
                Circle { center: [x, 0.0, z], radius: obstacle.radius }
            });
            command_predicate(state, context, command, kotatsu, mod_walks, circles)
        };
        let mut frame = None;
        let has_markers = self.marker_scripts.is_some();
        let reacts_to_actions = self.reactions.watcher.watches_actions();
        if self.action_witnesses.is_some() || has_markers || reacts_to_actions {
            let events = &mut self.action_witnesses;
            let reactions = &mut self.reactions;
            let mut observe = |event| {
                if has_markers && let ActionWitness::Frame { index, from, to } = &event {
                    frame = Some((*index, *from, *to));
                }
                if let ActionWitness::Dispatch { index } = &event {
                    reactions.watcher.action_started(*index, &mut reactions.fired);
                }
                if let Some(events) = events {
                    events.push(event);
                }
            };
            self.controller.update_with_witness(
                actor_dt,
                &mut self.objects,
                &mut self.actor,
                &mut predicate,
                Some(&mut observe),
            )?;
        } else {
            self.controller.update(actor_dt, &mut self.objects, &mut self.actor, &mut predicate)?;
        }
        if let Some((index, from, to)) = frame
            && let Some(mut markers) = self.marker_scripts.take()
        {
            let items = &self.items;
            let world = World {
                seconds: self.clock.seconds,
                date: self.date,
                context_flag: self.context_flag,
                active: &|key| items.active(key),
                candidate_registry: &items.candidates,
                chiyo_mimi: items.chiyo_mimi(),
                worn: &|key| items.is_worn(key),
                clothing: self.clothing,
                action_origins: &self.origins,
                layers: self.layers,
                rules: &self.rules,
            };
            let mut commands = std::mem::take(&mut markers.commands);
            let mut counted = false;
            markers.crossed(index, from, to, |event| {
                let script = match event {
                    EventDef::Script(script) => script,
                    EventDef::Sound(name) => {
                        if !offline && let Some(events) = &mut self.action_witnesses {
                            events.push(ActionWitness::Sound { name: Name::audio_event(Arc::clone(name)) });
                        }
                        return Ok(());
                    }
                };
                commands.clear();
                let actor = decision(&self.brain, &world, offline);
                crate::script::ActionCall { rules: &self.rules, actor: &actor }.run(
                    script,
                    &mut self.rng,
                    &mut commands,
                )?;
                for command in &commands {
                    if let Some(key) = command.name.counter() {
                        // At once, for the next event of this update to read.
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
                Ok::<(), SimulationError>(())
            })?;
            markers.commands = commands;
            self.marker_scripts = Some(markers);
            if counted {
                self.request_save();
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_scripts_follow_crossings_and_laps() {
        let timeline = Timeline {
            period: 10.5,
            markers: vec![
                Marker { frame: 2, name: "a".into(), event: "a" },
                Marker { frame: 2, name: "b".into(), event: "b" },
                Marker { frame: 8, name: "c".into(), event: "c" },
            ],
        };
        for (from, to, expected) in [
            (0.0, 2.0, &["a", "b"][..]),
            (2.0, 2.0, &[]),
            (8.0, 2.0, &[]),
            (2.0, 8.0, &["c"]),
            (8.0, 12.4, &[]),
            (8.0, 12.5, &["a", "b"]),
            (7.0, 23.0, &["c", "a", "b", "c", "a", "b"]),
        ] {
            let mut visited = Vec::new();
            let result: Result<(), ()> = timeline.crossed(from, to, |script| {
                visited.push(*script);
                Ok(())
            });
            assert!(result.is_ok());
            assert_eq!(visited, expected, "{from} -> {to}");
        }
    }
}
