//! Presentation sound events declared by data-stage rules.

use super::TableDefs;
use crate::read::{only_fields, required_text, required_whole};
use crate::registry;
use crate::vm::ScriptError;
use mlua::Table;
use openosaka_content::mods::SoundEventSelector;

/// A named sound and the optional simulation event that plays it.
#[derive(Debug, Clone)]
pub struct AudioEventDef {
    /// Qualified event identity.
    pub name: String,
    /// Logical sound member, without `sounds/`.
    pub sound: String,
    /// Observer selector, or `None` for an explicitly emitted event.
    pub selector: Option<SoundEventSelector>,
}

pub(super) fn declare_audio_event(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted("audio_event"), what)?;
    let sound = required_text(prototype, "sound", what)?;
    let trigger = required_text(prototype, "trigger", what)?;
    let fields: &[&str] = match trigger.as_str() {
        "manual" => &["type", "name", "sound", "trigger"],
        "action-start" => &["type", "name", "sound", "trigger", "action"],
        "action-frame" => &["type", "name", "sound", "trigger", "action", "frame"],
        "shop-offer" | "shop-purchase" | "item-worn" | "item-shown" => &["type", "name", "sound", "trigger", "item"],
        "decor-cycle" => &["type", "name", "sound", "trigger", "decor", "clip"],
        _ => return Err(ScriptError::invalid(format!("{what}: unknown audio event trigger `{trigger}`"))),
    };
    only_fields(prototype, fields, what)?;
    let selector = match trigger.as_str() {
        "manual" => None,
        "action-start" => Some(SoundEventSelector::ActionStart { action: required_text(prototype, "action", what)? }),
        "action-frame" => {
            let frame = required_whole(prototype, "frame", u32::MAX, what)?;
            if frame == 0 {
                return Err(ScriptError::invalid(format!("{what}: `frame` must be positive")));
            }
            Some(SoundEventSelector::ActionFrame { action: required_text(prototype, "action", what)?, frame })
        }
        "shop-offer" => Some(SoundEventSelector::ShopOffer { item: required_text(prototype, "item", what)? }),
        "shop-purchase" => Some(SoundEventSelector::ShopPurchase { item: required_text(prototype, "item", what)? }),
        "item-worn" => Some(SoundEventSelector::ItemWorn { item: required_text(prototype, "item", what)? }),
        "item-shown" => Some(SoundEventSelector::ItemShown { item: required_text(prototype, "item", what)? }),
        "decor-cycle" => Some(SoundEventSelector::DecorCycle {
            decor: required_text(prototype, "decor", what)?,
            clip: required_text(prototype, "clip", what)?,
        }),
        _ => return Err(ScriptError::invalid(format!("{what}: unknown audio event trigger `{trigger}`"))),
    };
    if defs.audio_events.iter().any(|event| event.name == name) {
        return Err(ScriptError::invalid(format!("{what} is declared twice")));
    }
    defs.audio_events.push(AudioEventDef { name: name.to_owned(), sound, selector });
    Ok(())
}
