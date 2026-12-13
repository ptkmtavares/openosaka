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
/// A named point on a character animation clip.
#[derive(Debug, Clone)]
pub struct MarkerDef {
    /// Qualified marker identity.
    pub name: String,
    /// Exact animation clip group.
    pub clip: String,
    /// Positive frame below the clip period.
    pub frame: u32,
}

/// A script bound to an animation marker.
#[derive(Debug, Clone)]
pub struct MarkerScriptDef {
    /// Qualified binding identity.
    pub name: String,
    /// Qualified marker identity.
    pub marker: String,
    /// Qualified script identity.
    pub script: String,
}

pub(super) fn declare_marker(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted("animation_marker"), what)?;
    let frame = required_whole(prototype, "frame", u32::MAX, what)?;
    if frame == 0 {
        return Err(ScriptError::invalid(format!("{what}: `frame` must be positive")));
    }
    defs.animation_markers.push(MarkerDef {
        name: name.to_owned(),
        clip: required_text(prototype, "clip", what)?,
        frame,
    });
    Ok(())
}

pub(super) fn declare_marker_script(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted("marker_script"), what)?;
    let marker = required_text(prototype, "marker", what)?;
    let script = required_text(prototype, "script", what)?;
    for (field, value) in [("marker", &marker), ("script", &script)] {
        if !value.split_once(':').is_some_and(|(namespace, slug)| {
            openosaka_content::is_valid_slug(namespace) && openosaka_content::is_valid_slug(slug)
        }) {
            return Err(ScriptError::invalid(format!("{what}: `{field}` must be qualified as `<mod>:<slug>`")));
        }
    }
    defs.marker_scripts.push(MarkerScriptDef { name: name.to_owned(), marker, script });
    Ok(())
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
        "shop-offer" | "shop-purchase" | "item-worn" | "item-shown" => &["type", "name", "sound", "trigger", "item"],
        "decor-cycle" => &["type", "name", "sound", "trigger", "decor", "clip"],
        _ => return Err(ScriptError::invalid(format!("{what}: unknown audio event trigger `{trigger}`"))),
    };
    only_fields(prototype, fields, what)?;
    let selector = match trigger.as_str() {
        "manual" => None,
        "action-start" => Some(SoundEventSelector::ActionStart { action: required_text(prototype, "action", what)? }),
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
