//! Scripts: the commands of one key, as a function the run stage calls with the actor, and what selecting the key does to
//! the actor.

use super::{Declared, check_name, rule_function};
use crate::action_events::{Play, events_of};
use crate::read::{self, only_fields};
use crate::registry;
use crate::stage::Prototype;
use crate::vm::{RuleFunction, ScriptError};
use std::sync::Arc;

/// Actor-side effect of successfully selecting a script. Source: `0044bf80`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selection {
    /// The actor eats.
    Eat,
    /// The actor wakes up.
    Wakeup,
    /// The actor goes to sleep.
    Sleep,
    /// The actor rolls over.
    Roll,
    /// The actor relaxes.
    Relax,
    /// The actor changes between day wear and nightwear.
    Change,
    /// The actor grooms.
    Grooming,
    /// The actor uses the teleporter.
    Teleporter,
    /// The doorbell rings.
    Doorbell,
    /// No effect.
    Other,
}

impl Selection {
    /// The effect the rules call `name`; `other` has none.
    fn from_name(name: &str) -> Option<Self> {
        match name {
            "eat" => Some(Self::Eat),
            "wakeup" => Some(Self::Wakeup),
            "sleep" => Some(Self::Sleep),
            "roll" => Some(Self::Roll),
            "relax" => Some(Self::Relax),
            "change" => Some(Self::Change),
            "grooming" => Some(Self::Grooming),
            "teleporter" => Some(Self::Teleporter),
            "doorbell" => Some(Self::Doorbell),
            "other" => Some(Self::Other),
            _ => None,
        }
    }
}

/// An action script: the commands of one key.
#[derive(Debug, Clone)]
pub struct ScriptDef {
    /// The key, as the rules spell it.
    pub name: Arc<str>,
    /// The function of the actor `a` that queues the commands. What a mod's one queues is checked, because a command the
    /// game cannot run would fail later, where no file is named.
    pub run: RuleFunction,
    /// What selecting the script does to the actor.
    pub effect: Selection,
}

/// What an event of an action does.
#[derive(Debug, Clone)]
pub enum EventDef {
    /// Plays the manual audio event of this name.
    Sound(Arc<str>),
    /// Runs the script, whose name is the action's.
    Script(ScriptDef),
}

/// The events of the action `prototype`, each with its frame, in the order declared.
pub(super) fn action_events(prototype: &Prototype) -> Result<Vec<(u32, EventDef)>, ScriptError> {
    let what = format!("action `{}`", prototype.name);
    let events = events_of(&prototype.table, &what)?.into_iter().map(|(frame, play)| {
        let event = match play {
            Play::Sound(sound) => EventDef::Sound(sound.into()),
            Play::Run(function) => EventDef::Script(ScriptDef {
                name: prototype.name.as_str().into(),
                run: RuleFunction { function, mod_file: prototype.mod_file_of("events").cloned() },
                effect: Selection::Other,
            }),
        };
        (frame, event)
    });
    Ok(events.collect())
}

impl Declared {
    pub(super) fn declare_script(&mut self, prototype: &Prototype, what: &str) -> Result<(), ScriptError> {
        let (table, name) = (&prototype.table, prototype.name.as_str());
        only_fields(table, &registry::accepted("script"), what)?;
        check_name(what, name, true)?;
        let Some(run) = rule_function(prototype, "run", what)? else {
            return Err(ScriptError::invalid(format!("{what}: `run` is missing")));
        };
        let effect = match read::text(table, "effect", what)? {
            None => Selection::Other,
            Some(effect) => Selection::from_name(&effect).ok_or_else(|| {
                ScriptError::invalid(format!("{what}: the effect `{effect}` is not one the actor has"))
            })?,
        };
        self.scripts.push(ScriptDef { name: Arc::from(name), run, effect });
        Ok(())
    }

    /// The scripts in declaration order.
    pub(super) fn scripts(&self) -> &[ScriptDef] {
        &self.scripts
    }
}
