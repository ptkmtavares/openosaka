//! Original action selection and script expansion.
//! Sources: weighted selector `004109d2..00410a2d`, fallback `0044b970`,
//! numeric target `0044c8b0`, action-object target `0044c840` (`00401e40`/`00402cf0`),
//! walk formatter `0044c630`, expansion `00445990`.
//! Arithmetic follows the sampled live x87 control word `007f` (24-bit, nearest).
use crate::Rng;
use crate::layer::Layers;
use crate::rules::Rules;
use crate::script::{ActionCall, ScriptError};
use std::sync::Arc;

mod name;
mod params;

pub use name::Name;
pub use params::{MAX_PARAMS, Params, ParamsError, Token};

/// X scale for a 15-bit draw when the kotatsu is inactive: binary32 0x3c7a01f4, about 0.0153.
const COORDINATE_X_SCALE: f32 = 0.015259255;
/// X scale for a 15-bit draw while the kotatsu is active: binary32 0x3bc80190, about 0.0061 (narrower span).
const COORDINATE_X_KOTATSU_SCALE: f32 = 0.006103702;
/// Z scale for a 15-bit draw: binary32 0x3b96012c, about 0.0046.
const COORDINATE_Z_SCALE: f32 = 0.0045777764;
/// Offset added to the scaled X draw while the kotatsu is active.
const COORDINATE_X_KOTATSU_OFFSET: f32 = 100.0;
/// Offset added to the scaled X draw while the kotatsu is inactive (negative: shifts left).
const COORDINATE_X_OFFSET: f32 = -200.0;
/// Offset added to the scaled Z draw.
const COORDINATE_Z_OFFSET: f32 = 100.0;
/// The hidden-content pseudo-command that shows a face for a while: its parameters are a delay in milliseconds, then
/// pairs of (face number, milliseconds). Like `blend` it is queued without a registry lookup, and the controller starts
/// it together with the next action. Not in the original.
pub(crate) const FACE_COMMAND: &str = "face";

/// One queued command: a name plus its parameters (see [`Params`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Command {
    /// Command name: a literal of the original, or a name a ruleset owns.
    pub name: Name,
    /// Parameter tokens.
    pub params: Params,
}

/// Origin extracted from one registered action object's stored construction matrix (`+18`).
///
/// Target scripts resolve these by exact command name; callers must supply the current actor's
/// source-derived object table, not a destination sampled from a previous script.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActionOrigin<'a> {
    /// Exact name used by `00401e40` to query the actor's registered action-object map.
    pub action_name: &'a str,
    /// XYZ origin of the mapped object's stored `+18` matrix via `00402cf0`.
    pub stored_origin: [f32; 3],
}

/// Why a script could not be expanded.
#[derive(Debug, Clone)]
pub enum ExpansionError {
    /// The named source action object is absent from the registry: a target arm (`0044c840`) needs it.
    MissingActionOrigin(String),
    /// The script failed: an error, its budget or the memory limit of the VM.
    Script(ScriptError),
}

impl std::fmt::Display for ExpansionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingActionOrigin(name) => write!(f, "missing stored action origin for `{name}`"),
            Self::Script(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for ExpansionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::MissingActionOrigin(_) => None,
            Self::Script(error) => Some(error),
        }
    }
}

/// Actor inputs read by the reached selection and expansion branches.
#[derive(Debug, Clone, Copy)]
pub struct Actor<'a> {
    /// Actor byte `+5c`.
    pub sleeping: bool,
    /// Actor byte `+5d`, selecting the change script variant.
    pub in_nightwear: bool,
    /// The layers played: the OpenOsaka layer also uses content the original stores and never reaches (the clips of
    /// `registry::hidden_entries()`, the rarer variants).
    pub layers: Layers,
    /// Registry `kotatsu` receiver activation (virtual `+18`).
    pub kotatsu_active: bool,
    /// Exact action-name to stored `+18` construction-matrix origin table used by `0044c840`.
    pub action_origins: &'a [ActionOrigin<'a>],
    /// The rules the scripts and choices read: their gates and weighted records.
    pub rules: &'a Rules,
}

/// Destination X/Z (`0044c96b..0044c9ef`): X draw then Z draw.
pub fn coordinate_target(kotatsu_active: bool, rng: &mut Rng) -> (f32, f32) {
    let x_draw = f32::from(rng.next_u15());
    let x = if kotatsu_active {
        x_draw * COORDINATE_X_KOTATSU_SCALE + COORDINATE_X_KOTATSU_OFFSET
    } else {
        x_draw * COORDINATE_X_SCALE + COORDINATE_X_OFFSET
    };
    let z = f32::from(rng.next_u15()) * COORDINATE_Z_SCALE + COORDINATE_Z_OFFSET;
    (x, z)
}

/// Walk command group (`0044c630`).
pub(crate) fn walk_commands(out: &mut Vec<Command>, x: f32, z: f32, sleeping: bool, blend: Blend) {
    if blend.before() {
        out.push(Command { name: Name::fixed("blend"), params: Params::floats(&[0.0, 30.0]) });
    }
    out.push(Command {
        name: Name::fixed(if sleeping { "walkSleep00" } else { "walk" }),
        params: Params::floats(&[x, z]),
    });
    if blend.after() {
        out.push(Command { name: Name::fixed("blend"), params: Params::floats(&[0.0, 15.0]) });
    }
}

/// Blend commands around a walk group (`0044c630`): `before` is the `blend 0 30` ahead of the walk, `after` the
/// `blend 0 15` behind it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Blend {
    /// Blend before and after the walk.
    Both,
    /// Blend before the walk only.
    Before,
    /// Blend after the walk only.
    After,
    /// The bare walk.
    Neither,
}

impl Blend {
    /// The blend the rules call `name` (`both`, `before`, `after` or `neither`).
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        match name {
            "both" => Some(Self::Both),
            "before" => Some(Self::Before),
            "after" => Some(Self::After),
            "neither" => Some(Self::Neither),
            _ => None,
        }
    }

    const fn before(self) -> bool {
        matches!(self, Self::Both | Self::Before)
    }

    const fn after(self) -> bool {
        matches!(self, Self::Both | Self::After)
    }
}

/// Actor-side effect of successfully selecting a script. Source: `0044bf80`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Selection {
    Eat,
    Wakeup,
    Sleep,
    Roll,
    Relax,
    Change,
    Grooming,
    Teleporter,
    Doorbell,
    Other,
}

impl Selection {
    /// The effect the rules call `name`; `other` has none.
    pub(crate) fn from_name(name: &str) -> Option<Self> {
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

pub(crate) fn expand_selection(
    key: &str,
    actor: &Actor<'_>,
    rng: &mut Rng,
    out: &mut Vec<Command>,
) -> Result<Option<(Arc<str>, Selection)>, ExpansionError> {
    let Some(script) = actor.rules.script(key) else { return Ok(None) };
    ActionCall { rules: actor.rules, actor }.run(script, rng, out)?;
    Ok(Some((Arc::clone(&script.name), script.effect)))
}

/// Script expansion (`00445990`) for one selected key: the script of the actor's rules, run, its commands appended to
/// `out`. Answers the key as the rules spell it, or `None` for a key the original's dispatch does not know, which expands
/// to the source's empty vector.
///
/// Every source-recognized supplier key is expanded.
pub fn expand_script_into(
    key: &str,
    actor: &Actor<'_>,
    rng: &mut Rng,
    out: &mut Vec<Command>,
) -> Result<Option<Arc<str>>, ExpansionError> {
    expand_selection(key, actor, rng, out).map(|expanded| expanded.map(|(name, _)| name))
}

/// [`expand_script_into`] into a new vector.
pub fn expand_script(key: &str, actor: &Actor<'_>, rng: &mut Rng) -> Result<Vec<Command>, ExpansionError> {
    let mut out = Vec::new();
    expand_script_into(key, actor, rng, &mut out)?;
    Ok(out)
}
