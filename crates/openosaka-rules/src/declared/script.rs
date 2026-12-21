//! Scripts: the commands of one key, as a function the run stage calls with the actor, and what selecting the key does to
//! the actor.

use super::{Declared, check_name};
use crate::read::{self, only_fields};
use crate::registry;
use crate::vm::{ScriptError, from_mod};
use mlua::{Function, Table};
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
    /// The function of the actor `a` that queues the commands.
    pub run: Function,
    /// What selecting the script does to the actor.
    pub effect: Selection,
    /// Whether a mod's file defines `run`: what it queues is checked, because a command the game cannot run would fail
    /// later, where no file is named.
    pub from_mod: bool,
}

impl Declared {
    pub(super) fn declare_script(&mut self, prototype: &Table, name: &str, what: &str) -> Result<(), ScriptError> {
        only_fields(prototype, &registry::accepted("script"), what)?;
        if let Some((namespace, slug)) = name.split_once(':') {
            if !openosaka_content::is_valid_slug(namespace) || !openosaka_content::is_valid_slug(slug) {
                return Err(ScriptError::invalid(format!("{what}: the script name must use `<mod>:<slug>`")));
            }
        } else {
            check_name(what, name, true)?;
        }
        let Some(run) = read::function(prototype, "run", what)? else {
            return Err(ScriptError::invalid(format!("{what}: `run` is missing")));
        };
        let effect = match read::text(prototype, "effect", what)? {
            None => Selection::Other,
            Some(effect) => Selection::from_name(&effect).ok_or_else(|| {
                ScriptError::invalid(format!("{what}: the effect `{effect}` is not one the actor has"))
            })?,
        };
        let from_mod = from_mod(&run);
        self.scripts.push(ScriptDef { name: Arc::from(name), run, effect, from_mod });
        Ok(())
    }

    /// The scripts in declaration order.
    pub(super) fn scripts(&self) -> &[ScriptDef] {
        &self.scripts
    }
}
