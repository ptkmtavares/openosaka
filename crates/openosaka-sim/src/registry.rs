//! Action-object registry built by the actor constructor `0042d8c0..00444b5b`: 184 objects in
//! construction order: 176 clip/walk/wrapper objects, `wait`, `fadeColor`, and six callbacks.
//! Entries were checked against a dump of the original's action registry.
use crate::action::ActionOrigin;
use crate::actor::{ChainPose, ClipAction, GroupTracks, WaitAction, WalkAction, WrapperAction};
use crate::callbacks::{CallbackAction, CallbackKind, FadeAction};
use crate::controller::{Action, Objects};
use openosaka_content::ContentError;
use openosaka_core::math::transform_position;
use std::fmt;

mod table;
pub use table::{Binding, ENTRIES, WRAPPERS};

/// Constructor family of one registry object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `00403040`, vtable `004e3650`; `zero_root` is byte `+10` (argument 3).
    Clip {
        /// Byte `+10`, argument 3.
        zero_root: bool,
    },
    /// `004037a0`, vtable `004e3674`; `rate` is the `+8c` word (argument 5).
    Walk {
        /// `+8c` word, argument 5.
        rate: u32,
    },
    /// `00403e90`, vtable `004e3698`: the clip path with `+10 = 1` for Osaka's pose. Its
    /// companion prop resources (`+7c/+80`) are item animation, outside the actor pose.
    Wrapper,
    /// `00404130`, vtable `004e36bc`.
    Wait,
    /// `004042c0`, vtable `004e36e0`: the `fadeColor` timer (pose-free).
    Fade,
    /// `00444b60`, vtable `004e59e8`: a callback object; its body runs after the controller update.
    Callback(CallbackKind),
}

/// Constructor entry for one registry object: action name, group, member and kind.
#[derive(Debug, Clone, Copy)]
pub struct Entry {
    /// Action object name.
    pub action: &'static str,
    /// Owning group name.
    pub group: &'static str,
    /// Member name.
    pub member: &'static str,
    /// Constructor family.
    pub kind: Kind,
}

/// The actions that take Osaka out of the scene or bring her back, or use the teleporter item: the door actions
/// (`doorOut00` leaves, `doorIn00` comes in; the `eat`, `furo` and `otama` builders queue them around `roomOut`) and the
/// clips of the teleporter item (the `teleporter` builder queues `teleporter01`, or `teleporter00`, `teleporter00`,
/// `teleporter02`, `wait` and `doorIn00`). The original's action table carries no such field; this is derived once from those
/// builders (`action::expand_script`) and from the table's own names, and is the only place that names them. The item handling
/// clips (`teleporterHandle*`, `teleporterRelease*`) carry the item, they do not relocate her. Presentation reads it to cut
/// instead of blending across the relocation; the simulation does not use it.
const TELEPORTING: [&str; 5] = ["doorOut00", "doorIn00", "teleporter00", "teleporter01", "teleporter02"];

impl Entry {
    /// Whether this action really teleports Osaka (see `TELEPORTING`).
    pub fn teleports(&self) -> bool {
        TELEPORTING.contains(&self.action)
    }
}

/// Constructed registry: objects, stored `+18` origins for `0044c840`, and the construction
/// pose (the pose before the first query, ending with `iceCreamRelease00` at time 0).
pub struct Registry<'a> {
    /// Action object map.
    pub objects: Objects<'a>,
    /// Stored `+18` origins for `0044c840`.
    pub origins: Vec<ActionOrigin<'a>>,
    /// Pose before the first query.
    pub construction_pose: ChainPose<'a>,
}

/// Why the action registry could not be built.
#[derive(Debug)]
pub enum RegistryError {
    /// The OSAKA model has no `osakaRoot`/`koshi` pose chain.
    NoActorChain,
    /// An animation group could not be read from the content.
    Clip {
        /// The action or group the clip was read for.
        name: String,
        /// Why it could not be read.
        source: ContentError,
    },
    /// A group's tracks do not resolve against the actor pose.
    Unresolved {
        /// The registry action.
        action: &'static str,
        /// Its animation group.
        group: &'static str,
    },
    /// A wrapper action has no entry in the wrapper binding table.
    NoWrapperBinding {
        /// The registry action.
        action: &'static str,
    },
    /// The tracks of a group do not end together, so it has no period.
    InconsistentPeriod {
        /// The animation group.
        group: String,
    },
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoActorChain => f.write_str("OSAKA model lacks osakaRoot/koshi"),
            Self::Clip { name, source } => write!(f, "{name}: {source}"),
            Self::Unresolved { action, group } => write!(f, "{action}: group {group} does not resolve"),
            Self::NoWrapperBinding { action } => write!(f, "{action}: no wrapper binding"),
            Self::InconsistentPeriod { group } => write!(f, "group {group} has no consistent period"),
        }
    }
}

impl std::error::Error for RegistryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Clip { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Pose-free registry objects (no HGA group, no `+18` origin): `wait`, `fadeColor`, callbacks.
fn pose_free_object<'a>(kind: Kind) -> Option<Box<dyn Action + 'a>> {
    match kind {
        Kind::Wait => Some(Box::new(WaitAction::default())),
        Kind::Fade => Some(Box::new(FadeAction::new())),
        Kind::Callback(callback) => Some(Box::new(CallbackAction::new(callback))),
        Kind::Clip { .. } | Kind::Walk { .. } | Kind::Wrapper => None,
    }
}

/// Builds every object in source order from `store` (`anims/<group>.glb`) on one running pose
/// (`ChainPose::construct`) of `model` (OSAKA) plus `props`, the scene models whose transforms actor groups
/// animate (see [`ChainPose::with_props`]).
pub fn build<'a>(
    store: &openosaka_content::ContentStore,
    model: &'a openosaka_content::ModelAsset,
    props: &[&'a openosaka_content::ModelAsset],
) -> Result<Registry<'a>, RegistryError> {
    let mut pose = ChainPose::rest(model).ok_or(RegistryError::NoActorChain)?.with_props(props);
    let mut objects: Vec<(&'static str, Box<dyn Action + 'a>)> = Vec::with_capacity(ENTRIES.len());
    let mut origins = Vec::with_capacity(ENTRIES.len());
    for entry in &ENTRIES {
        if let Some(object) = pose_free_object(entry.kind) {
            objects.push((entry.action, object));
            continue;
        }
        let clip = store
            .load_anim(entry.group)
            .map_err(|source| RegistryError::Clip { name: entry.action.to_owned(), source })?;
        let tracks = GroupTracks::new(&clip, &pose)
            .ok_or(RegistryError::Unresolved { action: entry.action, group: entry.group })?;
        let stored = pose.construct(&tracks);
        origins.push(ActionOrigin { action_name: entry.action, stored_origin: transform_position([0.0; 3], &stored) });
        let object: Box<dyn Action + 'a> = match entry.kind {
            Kind::Clip { zero_root } => Box::new(ClipAction::new(tracks, stored, zero_root)),
            Kind::Walk { rate } => Box::new(WalkAction::new(tracks, stored, f32::from_bits(rate))),
            Kind::Wrapper => {
                let clip = ClipAction::new(tracks, stored, true);
                let binding = WRAPPERS
                    .iter()
                    .find(|binding| binding.action == entry.action)
                    .ok_or(RegistryError::NoWrapperBinding { action: entry.action })?;
                let bind = (pose.index_of(binding.parent), pose.index_of(binding.child));
                Box::new(WrapperAction::new(clip, bind, binding.at_set))
            }
            Kind::Wait | Kind::Fade | Kind::Callback(_) => unreachable!("pose-free kinds return above"),
        };
        objects.push((entry.action, object));
    }
    Ok(Registry { objects: Objects::new(objects), origins, construction_pose: pose })
}

#[cfg(test)]
mod tests {
    use super::{ENTRIES, TELEPORTING};

    /// The category is exactly the table's door and teleporter-clip actions: a name in the category that is not an action, or a
    /// door or `teleporter0N` action outside it, is a mistake in [`TELEPORTING`].
    #[test]
    fn the_teleport_category_is_the_door_and_teleporter_clip_actions_of_the_table() {
        for name in TELEPORTING {
            assert!(ENTRIES.iter().any(|entry| entry.action == name), "{name} is not an action of the table");
        }
        for entry in &ENTRIES {
            let named = entry.action.starts_with("doorOut")
                || entry.action.starts_with("doorIn")
                || (entry.action.starts_with("teleporter")
                    && entry.action[10..].starts_with(|c: char| c.is_ascii_digit()));
            assert_eq!(entry.teleports(), named, "{}", entry.action);
        }
        assert!(!ENTRIES.iter().find(|entry| entry.action == "teleporterHandle00").unwrap().teleports());
    }
}
