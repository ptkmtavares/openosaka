//! Action-object registry built by the actor constructor `0042d8c0..00444b5b`: 184 objects in
//! construction order: 176 clip/walk/wrapper objects, `wait`, `fadeColor`, and six callbacks.
//! Entries were checked against a dump of the original's action registry.
use crate::action::ActionOrigin;
use crate::actor::{ChainPose, ClipAction, GroupTracks, WaitAction, WalkAction, WrapperAction};
use crate::callbacks::{CallbackAction, CallbackKind, FadeAction};
use crate::controller::{Action, Objects};
use crate::layer::{Layer, Layers};
use crate::tables::Tables;
use openosaka_content::{ClipGroup, ContentError, ContentStore};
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
    /// `00403e90`, vtable `004e3698`: the clip path for Osaka's pose. Its companion prop
    /// resources (`+7c/+80`) are item animation, outside the actor pose.
    Wrapper {
        /// Byte `+10`; the original's constructor always sets it.
        zero_root: bool,
    },
    /// `00404130`, vtable `004e36bc`.
    Wait,
    /// `004042c0`, vtable `004e36e0`: the `fadeColor` timer (pose-free).
    Fade,
    /// `00444b60`, vtable `004e59e8`: a callback object; its body runs after the controller update.
    Callback(CallbackKind),
}

/// Constructor entry for one registry object. Imported clips are looked up by group.
#[derive(Debug, Clone, Copy)]
pub struct Entry<'r> {
    /// Action object name.
    pub action: &'r str,
    /// Owning group name.
    pub group: &'r str,
    /// Constructor family.
    pub kind: Kind,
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
        action: String,
        /// Its animation group.
        group: String,
    },
    /// The tracks of a group do not end together, so it has no period.
    InconsistentPeriod {
        /// The animation group.
        group: String,
    },
    /// An animation could not be applied while constructing its pose.
    InvalidPose {
        /// The action being constructed.
        action: String,
        /// The application error.
        source: crate::controller::ControllerError,
    },
    /// The rules of the world could not be loaded.
    Rules(openosaka_rules::ScriptError),
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoActorChain => f.write_str("OSAKA model lacks osakaRoot/koshi"),
            Self::Clip { name, source } => write!(f, "{name}: {source}"),
            Self::Unresolved { action, group } => write!(f, "{action}: group {group} does not resolve"),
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
        Kind::Clip { .. } | Kind::Walk { .. } | Kind::Wrapper { .. } => None,
    }
}

/// The nodes of the actor that take what she holds. No clip of the original writes their position, rotation or scale.
/// Source: the parents of the original's wrapper actions (`00403e90`) and the tracks of its clips.
const HAND_NODES: [&str; 3] = ["osakaHandlingL", "osakaHandlingR", "osakaHandlingC"];

/// Threads [`decode_clips`] splits the registry's clips over; fixed, so the split does not depend on the host.
const DECODE_THREADS: usize = 6;

/// The clip of each of `entries`, in their order, `None` for a pose-free kind. Decoding is most of [`build`]'s time and
/// the clips do not depend on one another, unlike the running pose they are then applied to.
fn decode_clips(store: &ContentStore, entries: &[&Entry<'_>]) -> Vec<Option<Result<ClipGroup, ContentError>>> {
    let decode = |entry: &&Entry<'_>| match entry.kind {
        Kind::Clip { .. } | Kind::Walk { .. } | Kind::Wrapper { .. } => Some(store.load_anim(entry.group)),
        Kind::Wait | Kind::Fade | Kind::Callback(_) => None,
    };
    std::thread::scope(|scope| {
        let workers: Vec<_> = entries
            .chunks(entries.len().div_ceil(DECODE_THREADS).max(1))
            .map(|chunk| scope.spawn(move || chunk.iter().map(decode).collect::<Vec<_>>()))
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
            .collect()
    })
}

/// Builds every object in source order from `store` (`anims/<group>.glb`) on one running pose
/// (`ChainPose::construct`) of `model` (OSAKA) plus `props`, the scene models whose transforms actor groups
/// animate (see [`ChainPose::with_props`]).
pub fn build<'a>(
    tables: &Tables<'a>,
    store: &ContentStore,
    model: &'a openosaka_content::ModelAsset,
    props: &[&'a openosaka_content::ModelAsset],
    layers: Layers,
) -> Result<Registry<'a>, RegistryError> {
    let elements = tables.ruleset().tables().catalog.props.iter().map(|prop| prop.element.as_str());
    let mut pose = ChainPose::rest(model).ok_or(RegistryError::NoActorChain)?.with_props(props).with_elements(elements);
    let mod_pose = tables.entries(layers).any(|entry| entry.action.contains(':')).then(|| pose.clone());
    let hidden_count = if layers.includes(Layer::OpenOsaka) { tables.hidden_entries().len() } else { 0 };
    let mut objects: Vec<(&'a str, Box<dyn Action + 'a>)> =
        Vec::with_capacity(tables.base_entries().len() + hidden_count);
    let mut origins = Vec::with_capacity(tables.base_entries().len() + hidden_count);
    let entries: Vec<&Entry<'a>> = tables.entries(layers).collect();
    let clips = decode_clips(store, &entries);
    for (entry, clip) in entries.into_iter().zip(clips) {
        let Some(clip) = clip else {
            objects.extend(pose_free_object(entry.kind).map(|object| (entry.action, object)));
            continue;
        };
        let clip = clip.map_err(|source| RegistryError::Clip { name: entry.action.to_owned(), source })?;
        if clip.controller_period().is_none() {
            return Err(RegistryError::InconsistentPeriod { group: entry.group.to_owned() });
        }
        let tracks = GroupTracks::new(&clip, &pose).ok_or_else(|| RegistryError::Unresolved {
            action: entry.action.to_owned(),
            group: entry.group.to_owned(),
        })?;
        let stored = if let Some(mod_pose) = &mod_pose
            && entry.action.contains(':')
        {
            mod_pose.clone().construct(&tracks)
        } else {
            pose.construct(&tracks)
        }
        .map_err(|source| RegistryError::InvalidPose { action: entry.action.to_owned(), source })?;
        origins.push(ActionOrigin {
            action_name: entry.action,
            stored_origin: transform_position([0.0; 3], &stored),
            clip_period: (!matches!(entry.kind, Kind::Walk { .. })).then(|| tracks.period()),
        });
        let object: Box<dyn Action + 'a> = match entry.kind {
            Kind::Clip { zero_root } => Box::new(ClipAction::new(tracks, stored, zero_root)),
            Kind::Walk { rate } => Box::new(WalkAction::new(tracks, stored, rate)),
            Kind::Wrapper { zero_root } => {
                let clip = ClipAction::new(tracks, stored, zero_root);
                let binding = wrapper_binding(tables, entry.action);
                let bind = (pose.index_of(binding.parent), pose.index_of(binding.child));
                let grip = bind.0.filter(|_| HAND_NODES.contains(&binding.parent));
                let grip = grip.and_then(|node| Some((node, model.transforms.get(node)?.scalars)));
                Box::new(WrapperAction::new(clip, bind, binding.at_set, grip))
            }
            Kind::Wait | Kind::Fade | Kind::Callback(_) => unreachable!("pose-free kinds decode no clip"),
        };
        objects.push((entry.action, object));
    }
    Ok(Registry { objects: Objects::new(objects), origins, construction_pose: pose })
}

/// The binding of the wrapper action `action`.
#[expect(clippy::expect_used, reason = "`Tables::of` pushes one binding for every entry of kind `Wrapper`")]
fn wrapper_binding<'t, 'a>(tables: &'t Tables<'a>, action: &str) -> &'t Binding<'a> {
    tables.wrappers().iter().find(|binding| binding.action == action).expect("every wrapper entry has its binding")
}

/// One wrapper constructor call (`00403e90`): the `+7c` parent and `+80` child nodes the setter/retire hook
/// re-parents (`AddChild`, `00462fe0`) and argument 7 (`+78 == 0`: setter, else retire hook).
/// CONFIRMED live: a startup run of the original hooks the
/// constructor entry (action, arg7) and `00403f10`/`00403f58` (resolved nodes; names there carry the `::the` suffix
/// object, arg 4, stripped here). Hand sides are source data (`osakaHandling{L,R,C}`), not item-name guesses.
#[derive(Debug, Clone, Copy)]
pub struct Binding<'r> {
    /// Action object name.
    pub action: &'r str,
    /// Parent node name.
    pub parent: &'r str,
    /// Child node name.
    pub child: &'r str,
    /// Whether the binding fires at set (argument 7 `+78 == 0`) rather than at retire.
    pub at_set: bool,
}

#[cfg(test)]
mod tests {
    use super::Tables;
    use openosaka_rules::Ruleset;

    #[test]
    fn action_names_do_not_shadow_another_registered_object() {
        let tables = Tables::of(Ruleset::builtin());
        let mut names = std::collections::HashSet::new();
        for entry in tables.base_entries().iter().chain(tables.hidden_entries()) {
            assert!(names.insert(entry.action), "duplicate registered action {}", entry.action);
        }
    }

    /// The category is exactly the table's door and teleporter-clip actions: a door or `teleporter0N` action outside it, or
    /// another action in it, is a mistake in the `teleports` flags of `rules/registry.luau`.
    #[test]
    fn the_teleport_category_is_the_door_and_teleporter_clip_actions_of_the_table() {
        let tables = Tables::of(Ruleset::builtin());
        for entry in tables.base_entries() {
            let named = entry.action.starts_with("doorOut")
                || entry.action.starts_with("doorIn")
                || (entry.action.starts_with("teleporter")
                    && entry.action[10..].starts_with(|c: char| c.is_ascii_digit()));
            assert_eq!(tables.teleports(entry.action), named, "{}", entry.action);
        }
        let handle = tables.base_entries().iter().find(|entry| entry.action == "teleporterHandle00").unwrap();
        assert!(!tables.teleports(handle.action));
    }
}
