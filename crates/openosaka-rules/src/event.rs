//! The events of a world a prototype can wait for with `trigger`: an `audio_event` plays on one, and a `reaction` runs
//! a script after one.

use crate::assets::node_lookup_name;
use crate::read::{only_fields, required_text, text};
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
    /// The player clicks the actor, or an object of the room.
    Poke {
        /// The scene node clicked, by the name the scene looks it up; `None` is the actor.
        node: Option<String>,
    },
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
        "poke" => &["node"],
        _ => return Ok(None),
    };
    let accepted: Vec<&str> = ["type", "name", "trigger"].iter().chain(own).chain(fields).copied().collect();
    only_fields(prototype, &accepted, what)?;
    let required = |field| required_text(prototype, field, what);
    Ok(Some(match trigger {
        "action-start" => EventSelector::ActionStart { action: required("action")? },
        "shop-offer" => EventSelector::ShopOffer { item: required("item")? },
        "shop-purchase" => EventSelector::ShopPurchase { item: required("item")? },
        "item-worn" => EventSelector::ItemWorn { item: required("item")? },
        "item-shown" => EventSelector::ItemShown { item: required("item")? },
        "poke" => {
            let node = text(prototype, "node", what)?;
            if node.as_deref() == Some("") {
                return Err(ScriptError::invalid(format!("{what}: `node` is empty")));
            }
            EventSelector::Poke { node: node.map(|node| node_lookup_name(&node).to_owned()) }
        }
        _ => EventSelector::DecorCycle { decor: required("decor")?, clip: required("clip")? },
    }))
}
