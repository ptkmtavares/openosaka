//! Action-object registry built by the actor constructor `0042d8c0..00444b5b`: 184 objects in
//! construction order: 176 clip/walk/wrapper objects, `wait`, `fadeColor`, and six callbacks.
//! Entries were checked against a dump of the original's action registry.
use crate::action::ActionOrigin;
use crate::actor::{ChainPose, ClipAction, GroupTracks, WaitAction, WalkAction, WrapperAction};
use crate::callbacks::{CallbackAction, CallbackKind, FadeAction};
use crate::controller::{Action, Objects};
use crate::layer::{Layer, Layers};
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
    let hidden: &'static [Entry] = if layers.includes(Layer::OpenOsaka) { &HIDDEN_ENTRIES } else { &[] };
    ENTRIES.iter().chain(hidden)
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
    let hidden_count = if layers.includes(Layer::OpenOsaka) { HIDDEN_ENTRIES.len() } else { 0 };
    let mut objects: Vec<(&'static str, Box<dyn Action + 'a>)> = Vec::with_capacity(ENTRIES.len() + hidden_count);
    let mut origins = Vec::with_capacity(ENTRIES.len() + hidden_count);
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

/// Construction order: `wait` (`0043ae94`), `fadeColor` (`0043aee3`), `changeAcce`..`ending`
/// (`0043af2a..0043b08f`), then `stand` (`0043b0f9`).
pub const ENTRIES: [Entry; 184] = [
    Entry { action: "wait", group: "", kind: Kind::Wait },
    Entry { action: "fadeColor", group: "", kind: Kind::Fade },
    Entry { action: "changeAcce", group: "", kind: Kind::Callback(CallbackKind::ChangeAcce) },
    Entry { action: "changeCloth", group: "", kind: Kind::Callback(CallbackKind::ChangeCloth) },
    Entry { action: "roomOut", group: "", kind: Kind::Callback(CallbackKind::RoomOut) },
    Entry { action: "eaten", group: "", kind: Kind::Callback(CallbackKind::Eaten) },
    Entry { action: "japanet", group: "", kind: Kind::Callback(CallbackKind::Japanet) },
    Entry { action: "ending", group: "", kind: Kind::Callback(CallbackKind::Ending) },
    Entry { action: "stand", group: "osakaStand01", kind: Kind::Clip { zero_root: false } },
    Entry { action: "walk", group: "osakaWalk04", kind: Kind::Walk { rate: 0.936292 } },
    Entry { action: "walkSleep00", group: "osakaWalk03", kind: Kind::Walk { rate: 0.4355638 } },
    Entry { action: "sleepIn", group: "osakaSleepIn00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "sleepInSleep00", group: "osakaSleepIn01", kind: Kind::Clip { zero_root: true } },
    Entry { action: "sleepOut", group: "osakaSleepOut00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "sleepOut01", group: "osakaSleepOut01", kind: Kind::Clip { zero_root: true } },
    Entry { action: "sleepOut02", group: "osakaSleepOut02", kind: Kind::Clip { zero_root: true } },
    Entry { action: "sleepOut03", group: "osakaSleepOut03", kind: Kind::Clip { zero_root: true } },
    Entry { action: "sleepOut05", group: "osakaSleepOut05", kind: Kind::Clip { zero_root: true } },
    Entry { action: "sleepOut06", group: "osakaSleepOut06", kind: Kind::Clip { zero_root: true } },
    Entry { action: "sleepOut07", group: "osakaSleepOut07", kind: Kind::Clip { zero_root: true } },
    Entry { action: "sleepOutL07", group: "osakaSleepOutL07", kind: Kind::Clip { zero_root: true } },
    Entry { action: "sleepOut08", group: "osakaSleepOut08", kind: Kind::Clip { zero_root: true } },
    Entry { action: "sleepOut09", group: "osakaSleepOut09", kind: Kind::Clip { zero_root: true } },
    Entry { action: "sleepOutL09", group: "osakaSleepOutL09", kind: Kind::Clip { zero_root: true } },
    Entry { action: "sleep", group: "osakaSleep00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "sleep01", group: "osakaSleep01", kind: Kind::Clip { zero_root: true } },
    Entry { action: "sleep02", group: "osakaSleep02", kind: Kind::Clip { zero_root: true } },
    Entry { action: "sleep03", group: "osakaSleep03", kind: Kind::Clip { zero_root: true } },
    Entry { action: "sleep04", group: "osakaSleep04", kind: Kind::Clip { zero_root: true } },
    Entry { action: "sleepUp00", group: "osakaSleepUp00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "sleepUp01", group: "osakaSleepUp01", kind: Kind::Clip { zero_root: true } },
    Entry { action: "doorIn00", group: "osakaDoorIn00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "doorOut00", group: "osakaDoorOut00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "tvDown00", group: "osakaTVDown00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "tvUp00", group: "osakaTVUp00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "tvBroken00", group: "osakaTVBroken00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "tvNew00", group: "osakaTVNew00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "monkey", group: "osakaMonkey01", kind: Kind::Clip { zero_root: false } },
    Entry { action: "monkeySleep00", group: "osakaMonkey02", kind: Kind::Clip { zero_root: false } },
    Entry { action: "teijin00", group: "osakaTeijin00", kind: Kind::Clip { zero_root: false } },
    Entry { action: "washHands00", group: "osakaWashHand00", kind: Kind::Clip { zero_root: false } },
    Entry { action: "washHands01", group: "osakaWashHand01", kind: Kind::Clip { zero_root: false } },
    Entry { action: "hechyo01", group: "osakaHechyo01", kind: Kind::Clip { zero_root: false } },
    Entry { action: "hiji00", group: "osakaHiji00", kind: Kind::Clip { zero_root: false } },
    Entry { action: "roll00", group: "osakaRoll00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "roll01", group: "osakaRoll01", kind: Kind::Clip { zero_root: true } },
    Entry { action: "roll03", group: "osakaRoll03", kind: Kind::Clip { zero_root: true } },
    Entry { action: "roll04", group: "osakaRoll04", kind: Kind::Clip { zero_root: true } },
    Entry { action: "roll05", group: "osakaRoll05", kind: Kind::Clip { zero_root: true } },
    Entry { action: "chair00", group: "osakaChair00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "chair01", group: "osakaChair01", kind: Kind::Clip { zero_root: true } },
    Entry { action: "chair02", group: "osakaChair02", kind: Kind::Clip { zero_root: true } },
    Entry { action: "chair03", group: "osakaChair03", kind: Kind::Clip { zero_root: true } },
    Entry { action: "chair04", group: "osakaChair04", kind: Kind::Clip { zero_root: true } },
    Entry { action: "chairRide00", group: "osakaChairRide00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "chairRide01", group: "osakaChairRide01", kind: Kind::Clip { zero_root: true } },
    Entry { action: "chairRideOn00", group: "osakaChairRideOn00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "chairRideOff00", group: "osakaChairRideOff00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "chairUp00", group: "osakaChairUp00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "chairDown00", group: "osakaChairDown00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "box00", group: "osakaBox00", kind: Kind::Clip { zero_root: false } },
    Entry { action: "box01", group: "osakaBox01", kind: Kind::Clip { zero_root: false } },
    Entry { action: "box02", group: "osakaBox02", kind: Kind::Clip { zero_root: false } },
    Entry { action: "box03", group: "osakaBox03", kind: Kind::Clip { zero_root: false } },
    Entry { action: "senti00", group: "osakaSenti00", kind: Kind::Clip { zero_root: false } },
    Entry { action: "senti01", group: "osakaSenti01", kind: Kind::Clip { zero_root: false } },
    Entry { action: "furo00", group: "osakaFuro00", kind: Kind::Clip { zero_root: false } },
    Entry { action: "furo01", group: "osakaFuro01", kind: Kind::Clip { zero_root: false } },
    Entry { action: "furo02", group: "osakaFuro02", kind: Kind::Clip { zero_root: false } },
    Entry { action: "furo03", group: "osakaFuro03", kind: Kind::Clip { zero_root: false } },
    Entry { action: "kotatsuIn00", group: "osakaKotatsuIn00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "kotatsuOut00", group: "osakaKotatsuOut00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "kotatsu00", group: "osakaKotatsu00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "kotatsu01", group: "osakaKotatsu01", kind: Kind::Clip { zero_root: true } },
    Entry { action: "kotatsu02", group: "osakaKotatsu02", kind: Kind::Clip { zero_root: true } },
    Entry { action: "kotatsu03", group: "osakaKotatsu03", kind: Kind::Clip { zero_root: true } },
    Entry { action: "kotatsu04", group: "osakaKotatsu04", kind: Kind::Clip { zero_root: true } },
    Entry { action: "kotatsu05", group: "osakaKotatsu05", kind: Kind::Clip { zero_root: true } },
    Entry { action: "kotatsu06", group: "osakaKotatsu06", kind: Kind::Clip { zero_root: true } },
    Entry { action: "kotatsu07", group: "osakaKotatsu07", kind: Kind::Clip { zero_root: true } },
    Entry { action: "kotatsu09", group: "osakaKotatsu09", kind: Kind::Wrapper },
    Entry { action: "kotatsu08", group: "osakaKotatsu08", kind: Kind::Wrapper },
    Entry {
        action: "domohornReleaseP00",
        group: "osakaDomohornWinkleReleaseP00",
        kind: Kind::Clip { zero_root: true },
    },
    Entry { action: "domohornRelease00", group: "osakaDomohornWinkleRelease00", kind: Kind::Wrapper },
    Entry { action: "domohornHandleL00", group: "osakaDomohornWinkleHandleL00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "domohornHandle00", group: "osakaDomohornWinkleHandle00", kind: Kind::Wrapper },
    Entry { action: "punchingBagP03", group: "osakaPunchingBagP03", kind: Kind::Clip { zero_root: true } },
    Entry { action: "punchingBag03", group: "osakaPunchingBag03", kind: Kind::Clip { zero_root: true } },
    Entry { action: "punchingBag04", group: "osakaPunchingBag04", kind: Kind::Clip { zero_root: true } },
    Entry { action: "punchingBag05", group: "osakaPunchingBag05", kind: Kind::Clip { zero_root: true } },
    Entry { action: "bodyBlade00", group: "osakaBodyBlade00", kind: Kind::Clip { zero_root: false } },
    Entry { action: "bodyBlade01", group: "osakaBodyBlade01", kind: Kind::Clip { zero_root: false } },
    Entry { action: "bodyBlade02", group: "osakaBodyBlade02", kind: Kind::Clip { zero_root: false } },
    Entry { action: "bodyBlade03", group: "osakaBodyBlade03", kind: Kind::Walk { rate: 1.5 } },
    Entry { action: "bodyBlade04", group: "osakaBodyBlade04", kind: Kind::Clip { zero_root: false } },
    Entry { action: "bodyBladeReleaseP00", group: "osakaBodyBladeReleaseP00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "bodyBladeRelease00", group: "osakaBodyBladeRelease00", kind: Kind::Wrapper },
    Entry { action: "bodyBladeHandleP01", group: "osakaBodyBladeHandleP01", kind: Kind::Clip { zero_root: true } },
    Entry { action: "bodyBladeHandleL01", group: "osakaBodyBladeHandleL01", kind: Kind::Clip { zero_root: true } },
    Entry { action: "bodyBladeHandle01", group: "osakaBodyBladeHandle01", kind: Kind::Wrapper },
    Entry { action: "lightSaber00", group: "osakaLightSaber00", kind: Kind::Clip { zero_root: false } },
    Entry { action: "lightSaber01", group: "osakaLightSaber01", kind: Kind::Clip { zero_root: false } },
    Entry { action: "lightSaber02", group: "osakaLightSaber02", kind: Kind::Clip { zero_root: false } },
    Entry { action: "lightSaberReleaseP00", group: "osakaLightSaberReleaseP00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "lightSaberRelease00", group: "osakaLightSaberRelease00", kind: Kind::Wrapper },
    Entry { action: "lightSaberHandleL00", group: "osakaLightSaberHandleL00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "lightSaberHandle00", group: "osakaLightSaberHandle00", kind: Kind::Wrapper },
    Entry { action: "segway00", group: "osakaSegway00", kind: Kind::Clip { zero_root: false } },
    Entry { action: "segway01", group: "osakaSegway01", kind: Kind::Walk { rate: 4.0 } },
    Entry { action: "segway02", group: "osakaSegway02", kind: Kind::Walk { rate: 4.0 } },
    Entry { action: "segway03", group: "osakaSegway03", kind: Kind::Walk { rate: 4.0 } },
    Entry { action: "segway04", group: "osakaSegway04", kind: Kind::Clip { zero_root: false } },
    Entry { action: "segway05", group: "osakaSegway05", kind: Kind::Walk { rate: 4.0 } },
    Entry { action: "segway06", group: "osakaSegway06", kind: Kind::Clip { zero_root: false } },
    Entry { action: "segwayOffP03", group: "osakaSegwayOffP03", kind: Kind::Clip { zero_root: true } },
    Entry { action: "segwayOff03", group: "osakaSegwayOff03", kind: Kind::Wrapper },
    Entry { action: "segwayOnL01", group: "osakaSegwayOnL01", kind: Kind::Clip { zero_root: true } },
    Entry { action: "segwayOn01", group: "osakaSegwayOn01", kind: Kind::Wrapper },
    Entry { action: "segwayOffPP02", group: "osakaSegwayOffPP02", kind: Kind::Clip { zero_root: true } },
    Entry { action: "segwayOffP02", group: "osakaSegwayOffP02", kind: Kind::Clip { zero_root: true } },
    Entry { action: "segwayOff02", group: "osakaSegwayOff02", kind: Kind::Wrapper },
    Entry { action: "segwayOnL00", group: "osakaSegwayOnL00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "segwayOnLL00", group: "osakaSegwayOnLL00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "segwayOn00", group: "osakaSegwayOn00", kind: Kind::Wrapper },
    Entry { action: "bodyVac00", group: "osakaBodyVac00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "bodyVac01", group: "osakaBodyVac01", kind: Kind::Clip { zero_root: true } },
    Entry { action: "bodyVac02", group: "osakaBodyVac02", kind: Kind::Clip { zero_root: true } },
    Entry { action: "bodyVacReleaseP00", group: "osakaBodyVacReleaseP00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "bodyVacRelease00", group: "osakaBodyVacRelease00", kind: Kind::Wrapper },
    Entry { action: "bodyVacHandleL00", group: "osakaBodyVacHandleL00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "bodyVacHandle00", group: "osakaBodyVacHandle00", kind: Kind::Wrapper },
    Entry { action: "papaMakura01", group: "osakaPapaMakura01", kind: Kind::Clip { zero_root: true } },
    Entry { action: "papaMakura02", group: "osakaPapaMakura02", kind: Kind::Clip { zero_root: true } },
    Entry { action: "papaMakura03", group: "osakaPapaMakura03", kind: Kind::Clip { zero_root: true } },
    Entry { action: "papaMakura04", group: "osakaPapaMakura04", kind: Kind::Clip { zero_root: true } },
    Entry { action: "papaMakura00", group: "osakaPapaMakura00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "bodyVibrator00", group: "osakaBeltVibrator00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "bodyVibrator01", group: "osakaBeltVibrator01", kind: Kind::Clip { zero_root: true } },
    Entry { action: "bodyVibratorOff00", group: "osakaBeltVibratorOff00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "bodyVibratorOn00", group: "osakaBeltVibratorOn00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "teleporter00", group: "osakaTeleporter00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "teleporter01", group: "osakaTeleporter01", kind: Kind::Clip { zero_root: true } },
    Entry { action: "teleporter02", group: "osakaTeleporter02", kind: Kind::Clip { zero_root: true } },
    Entry { action: "teleporterReleaseP00", group: "osakaTeleporterReleaseP00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "teleporterRelease00", group: "osakaTeleporterRelease00", kind: Kind::Wrapper },
    Entry { action: "teleporterHandleL00", group: "osakaTeleporterHandleL00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "teleporterHandle00", group: "osakaTeleporterHandle00", kind: Kind::Wrapper },
    Entry { action: "conga00", group: "osakaConga00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "conga01", group: "osakaConga01", kind: Kind::Clip { zero_root: true } },
    Entry { action: "conga02", group: "osakaConga02", kind: Kind::Clip { zero_root: true } },
    Entry { action: "conga03", group: "osakaConga03", kind: Kind::Clip { zero_root: true } },
    Entry { action: "conga05", group: "osakaConga05", kind: Kind::Clip { zero_root: true } },
    Entry { action: "conga06", group: "osakaConga06", kind: Kind::Clip { zero_root: true } },
    Entry { action: "congaOff00", group: "osakaCongaOff00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "congaOn00", group: "osakaCongaOn00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "osageChiyo00", group: "osakaOsageChiyo00", kind: Kind::Walk { rate: 0.5 } },
    Entry { action: "osageChiyoOff00", group: "osakaOsageChiyoOff00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "osageChiyoOn00", group: "osakaOsageChiyoOn00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "houchouHandle00", group: "osakaHouchouHandle00", kind: Kind::Wrapper },
    Entry { action: "houchouRelease00", group: "osakaHouchouRelease00", kind: Kind::Wrapper },
    Entry { action: "otama00", group: "osakaOtama00", kind: Kind::Clip { zero_root: false } },
    Entry { action: "otama01", group: "osakaOtama01", kind: Kind::Clip { zero_root: false } },
    Entry { action: "otamaHandle00", group: "osakaOtamaHandle00", kind: Kind::Wrapper },
    Entry { action: "otamaRelease00", group: "osakaOtamaRelease00", kind: Kind::Wrapper },
    Entry { action: "flypanBHandle00", group: "osakaFlypanBHandle00", kind: Kind::Wrapper },
    Entry { action: "flypanBRelease00", group: "osakaFlypanBRelease00", kind: Kind::Wrapper },
    Entry { action: "senpukiOff00", group: "osakaSenpukiOff00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "senpukiOn00", group: "osakaSenpukiOn00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "senpuki00", group: "osakaSenpuki00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "senpuki01", group: "osakaSenpuki01", kind: Kind::Clip { zero_root: true } },
    Entry { action: "reizoukoOn01", group: "osakaReizoukoOn01", kind: Kind::Clip { zero_root: true } },
    Entry { action: "reizoukoOn00", group: "osakaReizoukoOn00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "eatUp00", group: "osakaEatUp00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "eatUp01", group: "osakaEatUp01", kind: Kind::Clip { zero_root: true } },
    Entry { action: "eatDown00", group: "osakaEatDown00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "milk01", group: "osakaMilk01", kind: Kind::Clip { zero_root: true } },
    Entry { action: "milk02", group: "osakaMilk02", kind: Kind::Clip { zero_root: true } },
    Entry { action: "milk00", group: "osakaMilk00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "milkHandle00", group: "osakaMilkHandle00", kind: Kind::Wrapper },
    Entry { action: "milkRelease00", group: "osakaMilkRelease00", kind: Kind::Wrapper },
    Entry { action: "iceCream00", group: "osakaIceCream00", kind: Kind::Clip { zero_root: true } },
    Entry { action: "iceCream02", group: "osakaIceCream02", kind: Kind::Clip { zero_root: true } },
    Entry { action: "iceCreamHandle00", group: "osakaIceCreamHandle00", kind: Kind::Wrapper },
    Entry { action: "iceCreamRelease00", group: "osakaIceCreamRelease00", kind: Kind::Wrapper },
];

/// Clips the pack stores and the original never registers, appended after [`ENTRIES`] when the OpenOsaka layer is played:
/// the crawl at the kotatsu. Source: `OSAKAKOTATSU10` in the asset catalogue.
pub const HIDDEN_ENTRIES: [Entry; 1] =
    [Entry { action: "kotatsu10", group: "osakaKotatsu10", kind: Kind::Clip { zero_root: true } }];

/// One wrapper constructor call (`00403e90`): the `+7c` parent and `+80` child nodes the setter/retire hook
/// re-parents (`AddChild`, `00462fe0`) and argument 7 (`+78 == 0`: setter, else retire hook).
/// CONFIRMED live: a startup run of the original hooks the
/// constructor entry (action, arg7) and `00403f10`/`00403f58` (resolved nodes; names there carry the `::the` suffix
/// object, arg 4, stripped here). Hand sides are source data (`osakaHandling{L,R,C}`), not item-name guesses.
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

/// Actor wrapper bindings, one per wrapper action.
pub const WRAPPERS: [Binding; 26] = [
    Binding { action: "kotatsu09", parent: "kotatsu", child: "kotatsuBody", at_set: true },
    Binding { action: "kotatsu08", parent: "osaka_mdl_root", child: "kotatsuBody", at_set: false },
    Binding {
        action: "domohornRelease00",
        parent: "domohornWinkleInit",
        child: "domohornWinkleHandling",
        at_set: true,
    },
    Binding { action: "domohornHandle00", parent: "osakaHandlingR", child: "domohornWinkleHandling", at_set: false },
    Binding { action: "bodyBladeRelease00", parent: "bodyBladeInit", child: "bodyBladeHandling", at_set: true },
    Binding { action: "bodyBladeHandle01", parent: "osakaHandlingR", child: "bodyBladeHandling", at_set: false },
    Binding { action: "lightSaberRelease00", parent: "lightSaberInit", child: "lightSaberHandling", at_set: true },
    Binding { action: "lightSaberHandle00", parent: "osakaHandlingL", child: "lightSaberHandling", at_set: false },
    Binding { action: "segwayOff03", parent: "segwayInit", child: "segwayHandling", at_set: true },
    Binding { action: "segwayOn01", parent: "osakaHandlingL", child: "segwayHandling", at_set: false },
    Binding { action: "segwayOff02", parent: "segwayInit", child: "segwayHandling", at_set: true },
    Binding { action: "segwayOn00", parent: "osakaHandlingC", child: "segwayHandling", at_set: false },
    Binding { action: "bodyVacRelease00", parent: "bodyVacInit", child: "bodyVacHandling", at_set: true },
    Binding { action: "bodyVacHandle00", parent: "osakaHandlingR", child: "bodyVacHandling", at_set: false },
    Binding { action: "teleporterRelease00", parent: "teleporterInit", child: "teleporterHandling", at_set: true },
    Binding { action: "teleporterHandle00", parent: "osakaHandlingR", child: "teleporterHandling", at_set: false },
    Binding { action: "houchouHandle00", parent: "osakaHandlingR", child: "houchouHandling", at_set: false },
    Binding { action: "houchouRelease00", parent: "houchouInit", child: "houchouHandling", at_set: false },
    Binding { action: "otamaHandle00", parent: "osakaHandlingR", child: "otamaHandling", at_set: false },
    Binding { action: "otamaRelease00", parent: "otamaInit", child: "otamaHandling", at_set: false },
    Binding { action: "flypanBHandle00", parent: "osakaHandlingL", child: "flypanBHandling", at_set: false },
    Binding { action: "flypanBRelease00", parent: "flypanBInit", child: "flypanBHandling", at_set: false },
    Binding { action: "milkHandle00", parent: "osakaHandlingL", child: "milkHandling", at_set: false },
    Binding { action: "milkRelease00", parent: "milkInit", child: "milkHandling", at_set: true },
    Binding { action: "iceCreamHandle00", parent: "osakaHandlingL", child: "iceCreamHandling", at_set: false },
    Binding { action: "iceCreamRelease00", parent: "iceCreamInit", child: "iceCreamHandling", at_set: true },
];
#[cfg(test)]
mod tests {
    use super::{ENTRIES, HIDDEN_ENTRIES, TELEPORTING};

    #[test]
    fn action_names_do_not_shadow_another_registered_object() {
        let mut names = std::collections::HashSet::new();
        for entry in ENTRIES.iter().chain(&HIDDEN_ENTRIES) {
            assert!(names.insert(entry.action), "duplicate registered action {}", entry.action);
        }
    }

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
