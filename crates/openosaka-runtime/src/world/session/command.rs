//! The inputs of a session: [`Command`] and the names and limits it accepts (registry actions, item receivers, faces,
//! speed and time ratio).

use openosaka_sim::{Date, Tables, items::ItemKind, layer::Layers, registry::Kind};

use super::Needs;
use super::error::{CommandError, Limit};
use crate::journal::{PointerInput, PokeTarget};
use crate::world::shared::MenuCommand;

/// Largest [`Command::SetSpeed`]: engine updates per tick. A tick runs them one pass each, so this bounds the work
/// one `step` call can be asked for per tick.
pub const MAX_SPEED: f32 = 64.0;

/// Largest [`Command::SetTimeRatio`]: game seconds per real second (the source's default is 120).
pub const MAX_TIME_RATIO: f32 = 100_000.0;

/// When a forced action runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Timing {
    /// Abandon the running action and the queue now ([`Controller::interrupt`](openosaka_sim::controller::Controller::interrupt)):
    /// the new one starts at the next update from wherever the pose stopped.
    Now,
    /// Queue it behind the running action and whatever is queued.
    Next,
}

/// One presentation option; they never change the simulation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Setting {
    /// Quaternion transition layer over action boundaries.
    SmoothTransitions(bool),
    /// Room-light transition.
    SmoothLighting(bool),
    /// Glide of the view after a drag or a zoom.
    SmoothCamera(bool),
    /// The modern hair and dress: one solver with weight, air drag and inertia over the analytic
    /// body and room volumes; switching it rebuilds the collider world and restarts the hair.
    SecondaryPhysics(bool),
}

/// A face as a command names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FaceRef {
    /// The value of the face selector.
    Slot(u32),
    /// The name the rules give the face: `face_4`, or a mod's `<mod>:<slug>`.
    Name(String),
}

impl From<&str> for FaceRef {
    /// A number is a slot; anything else is a name.
    fn from(text: &str) -> Self {
        text.parse().map_or_else(|_| Self::Name(text.to_owned()), Self::Slot)
    }
}

/// An input; see the module docs for when it takes effect.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Command {
    /// A left click at a canvas pixel: the open shop offer takes it, and one that falls on the actor or on a scene node
    /// the rules name pokes it.
    Click {
        /// Canvas pixel column.
        x: i32,
        /// Canvas pixel row.
        y: i32,
    },
    /// Clicks the open shop offer to buy it: [`CommandError::NoOffer`], [`CommandError::OfferNotWaiting`] or
    /// [`CommandError::Unaffordable`] when there is nothing to buy.
    BuyOffer,
    /// The player clicks the actor or a scene node without dragging: the next update carries the `poke` event of the
    /// rules. The window turns a click that falls on it into this. A node no rule waits for is
    /// [`CommandError::UnknownNode`].
    Poke(PokeTarget),
    /// The camera input and shop click one update took, as the session journal recorded them: the shop click (in UI
    /// pixels, not canvas pixels) is taken by the next update, and so is the camera input. A replay sends it at the
    /// update the journal gave.
    Pointer(PointerInput),
    /// One row of the menu (camera, hirahira, sound, cue, resolution, clip).
    Menu(MenuCommand),
    /// Runs the registry action `action` (see [`actions`]) with the source's command tokens `params` (`"300t"` for a
    /// clip that runs 300 ticks, `"x"`, `"z"` for a walk target), now or after the queue.
    ForceAction {
        /// Registry action name (see [`actions`]).
        action: String,
        /// The source's command tokens for the action.
        params: Vec<String>,
        /// Whether it runs now or after the queue.
        timing: Timing,
    },
    /// Runs the script `script` (a built-in one, or a mod's `<mod>:<slug>`) as a drawn script runs: its draws come from
    /// the game's generator, its effect on the actor applies and the history counts it. Refused, changing nothing but
    /// the generator, when the script fails or queues nothing in the current state.
    ForceScript {
        /// The script's key.
        script: String,
        /// Whether it runs now or after the queue.
        timing: Timing,
    },
    /// With `true`, each pick of the rules is reported until [`Session::drain_picks`](super::Session::drain_picks)
    /// takes it; `false` drops the reports. The game is the same either way.
    LogPicks(bool),
    /// Plays the animation clip `clip` (a clip action of [`actions`]) for `duration_ms` of animation.
    PlayClip {
        /// Clip action name (see [`actions`]).
        clip: String,
        /// Animation length to play, in milliseconds.
        duration_ms: u32,
        /// Whether it plays now or after the queue.
        timing: Timing,
    },
    /// Walks to the room position `(x, z)` with the `walk` action.
    WalkTo {
        /// Room X coordinate of the target.
        x: f32,
        /// Room Z coordinate of the target.
        z: f32,
        /// Whether the walk starts now or after the queue.
        timing: Timing,
    },
    /// Abandons the running action and the queue, which would move her again, and puts the actor at the room position
    /// `position` (`x, z`) facing `heading` radians; what is `None` stays. With autonomy on she chooses again at once.
    PlaceActor {
        /// Room X and Z.
        position: Option<[f32; 2]>,
        /// Rotation about the vertical axis, radians.
        heading: Option<f32>,
    },
    /// With `false` the actor stops choosing its own actions: only forced ones run, and it idles in between.
    SetAutonomy(bool),
    /// The three needs (sleepiness, hunger, restlessness) the supplier reads.
    SetNeeds(Needs),
    /// The sleeping flag only: it plays no transition (force `sleepIn` for that).
    SetSleeping(bool),
    /// Seconds of the game day, `0..86400` (wrapped); the lighting follows at once.
    SetClock {
        /// Game seconds since midnight; wrapped into the day.
        seconds: f32,
    },
    /// Game seconds per real second, `(0, MAX_TIME_RATIO]`.
    SetTimeRatio(f32),
    /// The calendar date the rules read, from the next update on.
    SetDate(Date),
    /// Shows a face of the rules (see [`faces`]) over whatever her clips and `face` cues select, from the next update
    /// until `None` releases it. It draws nothing from the generator, changes nothing the rules read and is not saved.
    SetFace(Option<FaceRef>),
    /// Engine updates per tick, `(0, MAX_SPEED]`.
    SetSpeed(f32),
    /// Pauses or resumes: a paused session advances no update.
    SetPaused(bool),
    /// The actor's money.
    SetMoney(u32),
    /// Owns the receiver `key` (see [`items`]) as a purchase does.
    GrantItem(String),
    /// Removes the receiver `key` the way eating or wasting does.
    RevokeItem(String),
    /// Owns the accessory `key` and wears it, taking the others off.
    WearItem(String),
    /// Opens the TV shop on the receiver `key` at its catalogue price, replacing an open offer.
    ForceOffer(String),
    /// Lets a waiting offer run out.
    ExpireOffer,
    /// Requests the ending scene as the `ending` action does; it starts at the next update.
    TriggerEnding,
    /// A presentation option.
    SetOption(Setting),
}

/// What kind of object a registry action is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionKind {
    /// An animation clip of the actor.
    Clip,
    /// A walk toward a target position (`x z` tokens).
    Walk,
    /// A clip with companion prop animation.
    Wrapper,
    /// Waits.
    Wait,
    /// The fade-colour timer.
    Fade,
    /// A callback whose body runs after the controller update (`changeCloth`, `eaten`, `ending`, ...).
    Callback,
}

/// One registry action a command can name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionInfo<'r> {
    /// Registry action name, as a command spells it.
    pub name: &'r str,
    /// What kind of action it is.
    pub kind: ActionKind,
    /// The animation group it plays (empty for waits, fades and callbacks).
    pub group: &'r str,
}

/// Every registry action of the original layer, in registry order.
pub fn actions<'r>(tables: &Tables<'r>) -> Vec<ActionInfo<'r>> {
    tables
        .base_entries()
        .iter()
        .map(|entry| ActionInfo {
            name: entry.action,
            kind: match entry.kind {
                Kind::Clip { .. } => ActionKind::Clip,
                Kind::Walk { .. } => ActionKind::Walk,
                Kind::Wrapper { .. } => ActionKind::Wrapper,
                Kind::Wait => ActionKind::Wait,
                Kind::Fade => ActionKind::Fade,
                Kind::Callback(_) => ActionKind::Callback,
            },
            group: entry.group,
        })
        .collect()
}

/// One item receiver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemInfo<'r> {
    /// Receiver key (`greenCap`, `ending`, ...), as a command spells it.
    pub key: &'r str,
    /// The least money the shop needs before it offers this item, which is its price.
    pub price: u32,
    /// An accessory the actor wears.
    pub wearable: bool,
    /// A set of clothes the actor changes into (`changeCloth`).
    pub clothing: bool,
    /// The ending receiver: buying it starts the ending scene.
    pub ending: bool,
    /// The name the menus show, when the rules give the item one.
    pub label: Option<&'r str>,
}

/// Every item receiver, sorted by key.
pub fn items<'r>(tables: &Tables<'r>) -> Vec<ItemInfo<'r>> {
    tables
        .receivers()
        .iter()
        .map(|&(key, class, price)| ItemInfo {
            key,
            price,
            wearable: class == ItemKind::Accessory,
            clothing: class == ItemKind::Clothing,
            ending: class == ItemKind::Ending,
            label: tables.label(key),
        })
        .collect()
}

/// One face the rules declare.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaceInfo<'r> {
    /// The value of the face selector.
    pub slot: u32,
    /// The name of its `face` rule.
    pub name: &'r str,
}

/// Every face of the rules, mods included, in slot order.
pub fn faces<'r>(tables: &Tables<'r>) -> Vec<FaceInfo<'r>> {
    let mut faces: Vec<FaceInfo<'r>> = tables
        .ruleset()
        .tables()
        .faces
        .iter()
        .map(|face| FaceInfo { slot: face.slot, name: face.name.as_str() })
        .collect();
    faces.sort_unstable_by_key(|face| face.slot);
    faces
}

/// The slot of `face`, or the error that lists every declared face.
pub(super) fn known_face(tables: &Tables<'_>, face: &FaceRef) -> Result<u32, CommandError> {
    let declared = &tables.ruleset().tables().faces;
    declared
        .iter()
        .find(|def| match face {
            FaceRef::Slot(slot) => def.slot == *slot,
            FaceRef::Name(name) => def.name == *name,
        })
        .map(|def| def.slot)
        .ok_or_else(|| CommandError::UnknownFace {
            face: match face {
                FaceRef::Slot(slot) => slot.to_string(),
                FaceRef::Name(name) => name.clone(),
            },
            valid: faces(tables).iter().map(|face| format!("{} ({})", face.name, face.slot)).collect(),
        })
}

/// Whether the registry action `name` is an animation clip (a clip, or a wrapper that plays one).
pub(super) fn is_clip(tables: &Tables<'_>, name: &str, layers: Layers) -> bool {
    tables
        .entries(layers)
        .any(|entry| entry.action == name && matches!(entry.kind, Kind::Clip { .. } | Kind::Wrapper { .. }))
}

/// Every clip action name, for the error that lists the valid ones.
pub(super) fn clip_names(tables: &Tables<'_>, layers: Layers) -> Vec<String> {
    tables
        .entries(layers)
        .filter(|entry| matches!(entry.kind, Kind::Clip { .. } | Kind::Wrapper { .. }))
        .map(|entry| entry.action.to_owned())
        .collect()
}

/// The registry's own spelling of the action `name`, or the error that lists every valid action.
pub(super) fn known_action<'r>(tables: &Tables<'r>, name: &str, layers: Layers) -> Result<&'r str, CommandError> {
    tables.entries(layers).find(|entry| entry.action == name).map(|entry| entry.action).ok_or_else(|| {
        CommandError::UnknownAction {
            name: name.to_owned(),
            valid: tables.entries(layers).map(|entry| entry.action.to_owned()).collect(),
        }
    })
}

/// The registry's own spelling of the receiver `key`, or the error that lists every valid receiver.
pub(super) fn known_item<'r>(tables: &Tables<'r>, key: &str) -> Result<&'r str, CommandError> {
    tables.receivers().iter().find(|&&(candidate, ..)| candidate == key).map(|&(candidate, ..)| candidate).ok_or_else(
        || CommandError::UnknownItem {
            key: key.to_owned(),
            valid: tables.receivers().iter().map(|&(candidate, ..)| candidate.to_owned()).collect(),
        },
    )
}

/// Refuses a non-finite number for the argument `what`.
pub(super) fn finite(what: &'static str, value: f32) -> Result<(), CommandError> {
    if value.is_finite() { Ok(()) } else { Err(CommandError::OutOfRange { what, value, allowed: Limit::Finite }) }
}

/// Refuses a number outside `(0, max]` for the argument `what`.
pub(super) fn ranged(what: &'static str, value: f32, max: f32) -> Result<(), CommandError> {
    if value > 0.0 && value <= max {
        Ok(())
    } else {
        Err(CommandError::OutOfRange { what, value, allowed: Limit::UpTo(max) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_face_is_named_by_number_or_by_rules_name() {
        let tables = Tables::of(openosaka_rules::Ruleset::builtin());
        for (text, slot) in [("4", Some(4)), ("face_12", Some(12)), ("13", None), ("face_0", None), ("smug", None)] {
            let found = known_face(&tables, &FaceRef::from(text));
            match slot {
                Some(slot) => assert_eq!(found, Ok(slot), "{text}"),
                None => assert!(
                    matches!(&found, Err(CommandError::UnknownFace { face, valid }) if face == text && valid.len() == 12),
                    "{text}: {found:?}"
                ),
            }
        }
        assert_eq!(faces(&tables).iter().map(|face| face.slot).collect::<Vec<_>>(), (1..=12).collect::<Vec<_>>());
    }
}
