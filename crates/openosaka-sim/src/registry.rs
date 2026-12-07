//! Action-object registry built by the actor constructor `0042d8c0..00444b5b`: 184 objects in
//! construction order: 176 clip/walk/wrapper objects, `wait`, `fadeColor`, and six callbacks.
//! Entries were checked against a dump of the original's action registry.
use crate::action::ActionOrigin;
use crate::actor::{ChainPose, ClipAction, GroupTracks, WaitAction, WalkAction, WrapperAction};
use crate::callbacks::{CallbackAction, CallbackKind, FadeAction};
use crate::controller::{Action, Objects};
use crate::layer::{Layer, Layers};
use crate::tables::tables;
use openosaka_content::ContentError;
use openosaka_core::math::transform_position;
use std::fmt;

/// Constructor family of one registry object.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    /// `00403040`, vtable `004e3650`; `zero_root` is byte `+10` (argument 3).
    Clip {
        /// Byte `+10`, argument 3.
        zero_root: bool,
    },
    /// `004037a0`, vtable `004e3674`; `rate` is the `+8c` word (argument 5).
    Walk {
        /// `+8c` word, argument 5.
        rate: f32,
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

/// Constructor entry for one registry object. Imported clips are looked up by group.
#[derive(Debug, Clone, Copy)]
pub struct Entry {
    /// Action object name.
    pub action: &'static str,
    /// Owning group name.
    pub group: &'static str,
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

/// Whether the action named `action` really teleports Osaka (see `TELEPORTING`); a name outside the registry does not.
pub fn teleports(action: &str) -> bool {
    TELEPORTING.contains(&action)
}

impl Entry {
    /// Whether this action really teleports Osaka (see `TELEPORTING`).
    pub fn teleports(&self) -> bool {
        teleports(self.action)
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
    /// An animation could not be applied while constructing its pose.
    InvalidPose {
        /// The action being constructed.
        action: &'static str,
        /// The application error.
        source: crate::controller::ControllerError,
    },
    /// The rules of the world could not be loaded.
    Rules(crate::script::ScriptError),
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoActorChain => f.write_str("OSAKA model lacks osakaRoot/koshi"),
            Self::Clip { name, source } => write!(f, "{name}: {source}"),
            Self::Unresolved { action, group } => write!(f, "{action}: group {group} does not resolve"),
            Self::NoWrapperBinding { action } => write!(f, "{action}: no wrapper binding"),
            Self::InconsistentPeriod { group } => write!(f, "group {group} has no consistent period"),
            Self::InvalidPose { action, source } => write!(f, "{action}: {source}"),
            Self::Rules(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for RegistryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Clip { source, .. } => Some(source),
            Self::InvalidPose { source, .. } => Some(source),
            Self::Rules(error) => Some(error),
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

/// The registry entries of the layers played: the original's, then the OpenOsaka layer's hidden clips.
pub fn entries(layers: Layers) -> impl Iterator<Item = &'static Entry> {
    let hidden: &'static [Entry] = if layers.includes(Layer::OpenOsaka) { hidden_entries() } else { &[] };
    base_entries().iter().chain(hidden)
}

/// Builds every object in source order from `store` (`anims/<group>.glb`) on one running pose
/// (`ChainPose::construct`) of `model` (OSAKA) plus `props`, the scene models whose transforms actor groups
/// animate (see [`ChainPose::with_props`]).
pub fn build<'a>(
    store: &openosaka_content::ContentStore,
    model: &'a openosaka_content::ModelAsset,
    props: &[&'a openosaka_content::ModelAsset],
    layers: Layers,
) -> Result<Registry<'a>, RegistryError> {
    let mut pose = ChainPose::rest(model).ok_or(RegistryError::NoActorChain)?.with_props(props);
    let hidden_count = if layers.includes(Layer::OpenOsaka) { hidden_entries().len() } else { 0 };
    let mut objects: Vec<(&'static str, Box<dyn Action + 'a>)> =
        Vec::with_capacity(base_entries().len() + hidden_count);
    let mut origins = Vec::with_capacity(base_entries().len() + hidden_count);
    for entry in entries(layers) {
        if let Some(object) = pose_free_object(entry.kind) {
            objects.push((entry.action, object));
            continue;
        }
        let clip = store
            .load_anim(entry.group)
            .map_err(|source| RegistryError::Clip { name: entry.action.to_owned(), source })?;
        if crate::controller::group_period(&clip).is_none() {
            return Err(RegistryError::InconsistentPeriod { group: entry.group.to_owned() });
        }
        let tracks = GroupTracks::new(&clip, &pose)
            .ok_or(RegistryError::Unresolved { action: entry.action, group: entry.group })?;
        let stored =
            pose.construct(&tracks).map_err(|source| RegistryError::InvalidPose { action: entry.action, source })?;
        origins.push(ActionOrigin { action_name: entry.action, stored_origin: transform_position([0.0; 3], &stored) });
        let object: Box<dyn Action + 'a> = match entry.kind {
            Kind::Clip { zero_root } => Box::new(ClipAction::new(tracks, stored, zero_root)),
            Kind::Walk { rate } => Box::new(WalkAction::new(tracks, stored, rate)),
            Kind::Wrapper => {
                let clip = ClipAction::new(tracks, stored, true);
                let binding = wrappers()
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

/// The registry in construction order (`rules/registry.luau`): `wait` (`0043ae94`), `fadeColor` (`0043aee3`),
/// `changeAcce`..`ending` (`0043af2a..0043b08f`), then `stand` (`0043b0f9`).
pub fn base_entries() -> &'static [Entry] {
    &tables().entries
}

/// Clips the pack stores and the original never registers, appended after [`base_entries`] when the OpenOsaka layer is
/// played: the crawl at the kotatsu. Source: `OSAKAKOTATSU10` in the asset catalogue.
pub fn hidden_entries() -> &'static [Entry] {
    &tables().hidden_entries
}

/// One wrapper constructor call (`00403e90`): the `+7c` parent and `+80` child nodes the setter/retire hook
/// re-parents (`AddChild`, `00462fe0`) and argument 7 (`+78 == 0`: setter, else retire hook).
/// CONFIRMED live: a startup run of the original hooks the
/// constructor entry (action, arg7) and `00403f10`/`00403f58` (resolved nodes; names there carry the `::the` suffix
/// object, arg 4, stripped here). Hand sides are source data (`osakaHandling{L,R,C}`), not item-name guesses.
#[derive(Debug, Clone, Copy)]
pub struct Binding {
    /// Action object name.
    pub action: &'static str,
    /// Parent node name.
    pub parent: &'static str,
    /// Child node name.
    pub child: &'static str,
    /// Whether the binding fires at set (argument 7 `+78 == 0`) rather than at retire.
    pub at_set: bool,
}

/// Actor wrapper bindings, one per wrapper action (`rules/registry.luau`).
pub fn wrappers() -> &'static [Binding] {
    &tables().wrappers
}

#[cfg(test)]
mod tests {
    use super::{TELEPORTING, base_entries, hidden_entries};

    #[test]
    fn action_names_do_not_shadow_another_registered_object() {
        let mut names = std::collections::HashSet::new();
        for entry in base_entries().iter().chain(hidden_entries()) {
            assert!(names.insert(entry.action), "duplicate registered action {}", entry.action);
        }
    }

    /// The category is exactly the table's door and teleporter-clip actions: a name in the category that is not an action, or a
    /// door or `teleporter0N` action outside it, is a mistake in [`TELEPORTING`].
    #[test]
    fn the_teleport_category_is_the_door_and_teleporter_clip_actions_of_the_table() {
        for name in TELEPORTING {
            assert!(base_entries().iter().any(|entry| entry.action == name), "{name} is not an action of the table");
        }
        for entry in base_entries() {
            let named = entry.action.starts_with("doorOut")
                || entry.action.starts_with("doorIn")
                || (entry.action.starts_with("teleporter")
                    && entry.action[10..].starts_with(|c: char| c.is_ascii_digit()));
            assert_eq!(entry.teleports(), named, "{}", entry.action);
        }
        assert!(!base_entries().iter().find(|entry| entry.action == "teleporterHandle00").unwrap().teleports());
    }
}
