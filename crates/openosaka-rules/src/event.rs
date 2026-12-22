//! The events of a world a prototype can wait for with `trigger`: an `audio_event` plays on one, and a `reaction` runs
//! a script after one.

use crate::read::{only_fields, required_text};
use crate::vm::ScriptError;
use mlua::Table;

/// An event and what it is about, as a prototype names it with `trigger` and the fields of that trigger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventSelector {
    /// An accepted action dispatch.
    ActionStart {
        /// Case-sensitive registry action.
        action: String,
    },
    /// A decoration selects a variant at a cycle boundary.
    DecorCycle {
        /// Qualified decoration ID.
        decor: String,
        /// Variant slug.
        clip: String,
    },
    /// A shop offer appears.
    ShopOffer {
        /// Case-sensitive receiver key.
        item: String,
    },
    /// A shop purchase is charged.
    ShopPurchase {
        /// Case-sensitive receiver key.
        item: String,
    },
    /// Clothing or an accessory becomes worn.
    ItemWorn {
        /// Case-sensitive receiver key.
        item: String,
    },
    /// A room item becomes visible.
    ItemShown {
        /// Case-sensitive receiver key.
        item: String,
    },
    /// The player clicks the actor.
    Poke,
}

/// The values of `trigger` that name an event.
pub(crate) const EVENT_TRIGGERS: [&str; 7] =
    ["action-start", "shop-offer", "shop-purchase", "item-worn", "item-shown", "decor-cycle", "poke"];

/// The event `trigger` of `prototype` names, or `None` for a value that names no event. Fails on a field the prototype
/// has besides `own`, `type`, `name`, `trigger` and the fields of that event.
pub(crate) fn read(
    prototype: &Table,
    trigger: &str,
    own: &[&str],
    what: &str,
) -> Result<Option<EventSelector>, ScriptError> {
    let fields: &[&str] = match trigger {
        "action-start" => &["action"],
        "shop-offer" | "shop-purchase" | "item-worn" | "item-shown" => &["item"],
        "decor-cycle" => &["decor", "clip"],
        "poke" => &[],
        _ => return Ok(None),
    };
    let accepted: Vec<&str> = ["type", "name", "trigger"].iter().chain(own).chain(fields).copied().collect();
    only_fields(prototype, &accepted, what)?;
    let text = |field| required_text(prototype, field, what);
    Ok(Some(match trigger {
        "action-start" => EventSelector::ActionStart { action: text("action")? },
        "shop-offer" => EventSelector::ShopOffer { item: text("item")? },
        "shop-purchase" => EventSelector::ShopPurchase { item: text("item")? },
        "item-worn" => EventSelector::ItemWorn { item: text("item")? },
        "item-shown" => EventSelector::ItemShown { item: text("item")? },
        "poke" => EventSelector::Poke,
        _ => EventSelector::DecorCycle { decor: text("decor")?, clip: text("clip")? },
    }))
}
