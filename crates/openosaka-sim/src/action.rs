//! Original action selection and script expansion.
//! Sources: weighted selector `004109d2..00410a2d`, fallback `0044b970`,
//! numeric target `0044c8b0`, action-object target `0044c840` (`00401e40`/`00402cf0`),
//! walk formatter `0044c630`, expansion `00445990`.
//! Arithmetic follows the sampled live x87 control word `007f` (24-bit, nearest).
use crate::Rng;
use crate::layer::{Layer, Layers};
use crate::rules::Rules;
use openosaka_content::ruleset::{Choice, MAX_CHOICE_RECORDS};
use std::collections::HashMap;
use std::num::NonZeroU16;
use std::sync::LazyLock;

mod name;
mod params;
mod table;

pub use name::Name;
pub use params::{MAX_PARAMS, Params, ParamsError, Token};

/// Timing token of the clip replay that holds the final pose of `punchingBag03` and `lightSaber02`: the literal at
/// `0x505338` that the `punchingBag` builder (`push` at `0x447702`) and the `lightSaber` builder (`0x447d7f`,
/// `0x447e54`) push before the action name. The clip setter (`004031f0`) compares it with `last` and starts on the
/// final frame. It is not `continue` (`0x50532c`), which only the walk paths push.
const LAST: &str = "last";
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

/// A source action object needed by a target arm (`0044c840`) is missing from the registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExpansionError {
    /// The named source action object is absent from the registry.
    MissingActionOrigin(&'static str),
}

impl std::fmt::Display for ExpansionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingActionOrigin(name) => write!(f, "missing stored action origin for `{name}`"),
        }
    }
}

impl std::error::Error for ExpansionError {}

/// Actor inputs read by the reached selection and expansion branches.
#[derive(Debug, Clone, Copy)]
pub struct Actor<'a> {
    /// Actor byte `+5c`.
    pub sleeping: bool,
    /// Actor float `+50`.
    pub sleepiness: f32,
    /// Actor byte `+5d`, selecting the change script variant.
    pub in_nightwear: bool,
    /// The layers played: the OpenOsaka layer also uses content the original stores and never reaches (the clips of
    /// `registry::HIDDEN_ENTRIES`, the rarer variants).
    pub layers: Layers,
    /// Latest selected-key history entry, if any.
    pub latest_history: Option<&'a str>,
    /// Registry `kotatsu` receiver activation (virtual `+18`).
    pub kotatsu_active: bool,
    /// Exact action-name to stored `+18` construction-matrix origin table used by `0044c840`.
    pub action_origins: &'a [ActionOrigin<'a>],
    /// The rules the scripts and choices read: their gates and weighted records.
    pub rules: &'a Rules,
}

/// Original weighted index for one RNG draw: `trunc(draw*total*scale)`, inclusive scan,
/// exhaustion clamps to the last record. `weights` must be nonempty.
pub fn weighted_index(weights: &[i32], draw: u16) -> usize {
    weighted_index_by(weights.len(), draw, |index| weights[index])
}

fn weighted_index_by(len: usize, draw: u16, weight_at: impl Fn(usize) -> i32) -> usize {
    assert!(len != 0, "original callers always supply at least one record");
    let total = (0..len).fold(0i32, |sum, index| sum.wrapping_add(weight_at(index)));
    // FILD/FIMUL rounds the exact product once to 24 bits; FMULS rounds again.
    let product = (f64::from(draw) * f64::from(total)) as f32;
    let mut residual = (product * crate::original::RNG_SCALE).trunc() as i32;
    for index in 0..len {
        let weight = weight_at(index);
        if residual <= weight {
            return index;
        }
        residual -= weight;
    }
    len - 1
}

/// Weight of the hidden `doorbell` among the fallback records. The inclusive scan gives this final record one fewer
/// residual than its weight; its probability also depends on the other eligible records. Not in the original.
const DOORBELL_WEIGHT: i32 = 3;

/// Fallback script choice (`0044b970`); asleep returns `sleeping` without RNG.
pub fn fallback_script(actor: &Actor<'_>, rng: &mut Rng) -> &'static str {
    if actor.sleeping {
        return "sleeping";
    }
    let mut records = [("", 0); 10];
    records[..5].copy_from_slice(&[("stand", 10), ("dance", 50), ("wash", 30), ("box", 30), ("senti", 20)]);
    let mut len = 5;
    for (key, weight) in [("chair", 30), ("hechyo", 20), ("hiji", 30)] {
        if actor.latest_history != Some(key) {
            records[len] = (key, weight);
            len += 1;
        }
    }
    // FCOMPS 10.0 with TEST AH,41: append only when strictly greater and ordered.
    if actor.latest_history != Some("roll") && actor.sleepiness > 10.0 {
        records[len] = ("roll", 20);
        len += 1;
    }
    if actor.layers.includes(Layer::OpenOsaka) {
        records[len] = ("doorbell", DOORBELL_WEIGHT);
        len += 1;
    }
    let index = weighted_index_by(len, rng.next_u15(), |index| records[index].1);
    records[index].0
}

/// One pick of `choice`: the records that hold for `actor` in order (its layers, its latest history entry, its
/// sleepiness), and the weighted scan of one draw among them. The schema guarantees a record that always holds.
pub fn pick<'r>(choice: &'r Choice, actor: &Actor<'_>, draw: u16) -> &'r str {
    let mut eligible = [0_usize; MAX_CHOICE_RECORDS];
    let mut len = 0;
    for (index, record) in choice.records.iter().enumerate() {
        if actor.layers.includes(record.layer)
            && record.unless_history.as_deref().is_none_or(|key| actor.latest_history != Some(key))
            // FCOMPS with TEST AH,41: the record is appended only when strictly greater and ordered.
            && record.sleepiness_above.is_none_or(|bound| actor.sleepiness > bound)
        {
            eligible[len] = index;
            len += 1;
        }
    }
    let records = &choice.records;
    let picked = weighted_index_by(len, draw, |index| records[eligible[index]].weight);
    &records[eligible[picked]].key
}

/// [`pick`] with the draw taken from `rng`; a choice that names a key for a sleeping actor answers it without a draw.
pub fn choose<'r>(choice: &'r Choice, actor: &Actor<'_>, rng: &mut Rng) -> &'r str {
    match &choice.when_sleeping {
        Some(key) if actor.sleeping => key,
        _ => pick(choice, actor, rng.next_u15()),
    }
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
fn walk_commands(out: &mut Vec<Command>, x: f32, z: f32, sleeping: bool, blend: Blend) {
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

/// Finds the stored origin in the bounded action-object table.
fn action_origin(actor: &Actor<'_>, action_name: &'static str) -> Result<[f32; 3], ExpansionError> {
    actor
        .action_origins
        .iter()
        .find(|entry| entry.action_name == action_name)
        .map(|entry| entry.stored_origin)
        .ok_or(ExpansionError::MissingActionOrigin(action_name))
}

/// Blend commands around a walk group (`0044c630`): `before` is the `blend 0 30` ahead of the walk, `after` the
/// `blend 0 15` behind it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Blend {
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
    const fn before(self) -> bool {
        matches!(self, Self::Both | Self::Before)
    }

    const fn after(self) -> bool {
        matches!(self, Self::Both | Self::After)
    }
}

/// Where a walk step goes.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Target {
    /// A literal room position (X, Z).
    At(f32, f32),
    /// A fresh destination: the X draw, then the Z draw (`coordinate_target`).
    Drawn,
    /// The stored origin of the named registered action object (`0044c840`); a missing one fails the script.
    Origin(&'static str),
}

/// Condition of one [`Arm`] on the normalized draw (`normalized`) of its [`Step::Draw`].
///
/// The bound is stored widened to `f64`: the comparison `f64::from(draw) < f64::from(bound)` is the binary32
/// comparison of the original's `FCOMPS` tests, and it also expresses the one test the original does in double
/// precision (the conga branch, `CONGA_05_CHANCE`).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Cond {
    /// The draw is below the bound.
    Below(f64),
    /// The draw is at or above the bound.
    AtLeast(f64),
    /// Always (the last arm of a choice, or a draw that is consumed and ignored).
    Always,
}

impl Cond {
    fn holds(self, draw: f32) -> bool {
        match self {
            Self::Below(bound) => f64::from(draw) < bound,
            Self::AtLeast(bound) => f64::from(draw) >= bound,
            Self::Always => true,
        }
    }
}

/// One branch of a [`Step::Draw`]: the steps that run when `when` holds.
#[derive(Debug, Clone, Copy)]
struct Arm {
    when: Cond,
    then: &'static [Step],
}

/// One step of an action script (`table::SCRIPTS`). A script is plain data: [`run`] interprets the steps in order,
/// and only [`Step::Draw`], [`Step::Rolled`] and a drawn [`Target`] consume RNG, so the draw order of a script is the
/// order of its steps.
#[derive(Debug, Clone, Copy)]
#[expect(
    clippy::large_enum_variant,
    reason = "a static table of plain data: the parameters are built at compile time, so that running a step copies them \
              and allocates nothing"
)]
enum Step {
    /// A command with literal parameters, tokens (`table::emit`) or floats (`table::floats`), typed when the table is
    /// built.
    Emit(&'static str, Params),
    /// A command whose two float parameters are the X and Z of the stored origin of the named registered action
    /// object: (command, action object).
    AtOrigin(&'static str, &'static str),
    /// A walk group (`walk_commands`) to a target.
    Walk(Target, Blend),
    /// One normalized draw; the first arm whose condition holds runs, none runs when no arm holds.
    Draw(&'static [Arm]),
    /// A command whose single float parameter is a raw 15-bit draw reduced modulo `modulus`, plus `offset`.
    /// A named step because the raw draw is not a normalized one: (command, modulus, offset).
    Rolled(&'static str, NonZeroU16, i32),
    /// Actor byte `+5d` selects the steps (`change`): (set, clear). The only actor flag a script reads besides the
    /// ones the walk groups read themselves (`sleeping`, `kotatsu_active`).
    IfInNightwear(&'static [Step], &'static [Step]),
    /// The steps of a layer when it is played, or the steps otherwise: (layer, played, not played).
    IfLayer(Layer, &'static [Step], &'static [Step]),
    /// A shared run of steps (a prefix or suffix two scripts have in common).
    Seq(&'static [Step]),
}

/// Interprets `steps` in order, appending the commands to `out`. A missing action origin stops the script; the draws
/// made before it stay consumed, as in the original.
fn run(steps: &[Step], actor: &Actor<'_>, rng: &mut Rng, out: &mut Vec<Command>) -> Result<(), ExpansionError> {
    for step in steps {
        match *step {
            Step::Emit(name, params) => out.push(Command { name: Name::fixed(name), params }),
            Step::AtOrigin(name, object) => {
                let [x, _, z] = action_origin(actor, object)?;
                out.push(Command { name: Name::fixed(name), params: Params::floats(&[x, z]) });
            }
            Step::Walk(target, blend) => {
                let (x, z) = match target {
                    Target::At(x, z) => (x, z),
                    Target::Drawn => coordinate_target(actor.kotatsu_active, rng),
                    Target::Origin(object) => {
                        let [x, _, z] = action_origin(actor, object)?;
                        (x, z)
                    }
                };
                walk_commands(out, x, z, actor.sleeping, blend);
            }
            Step::Draw(arms) => {
                let draw = crate::original::normalized(rng.next_u15());
                if let Some(arm) = arms.iter().find(|arm| arm.when.holds(draw)) {
                    run(arm.then, actor, rng, out)?;
                }
            }
            Step::Rolled(name, modulus, offset) => {
                let value = i32::from(rng.next_u15() % modulus) + offset;
                out.push(Command { name: Name::fixed(name), params: Params::floats(&[value as f32]) });
            }
            Step::IfInNightwear(set, clear) => run(if actor.in_nightwear { set } else { clear }, actor, rng, out)?,
            Step::IfLayer(layer, played, otherwise) => {
                run(if actor.layers.includes(layer) { played } else { otherwise }, actor, rng, out)?
            }
            Step::Seq(steps) => run(steps, actor, rng, out)?,
        }
    }
    Ok(())
}

/// How many keys have a script: the most distinct keys a history can count.
pub(crate) fn script_count() -> usize {
    table::SCRIPTS.len()
}

pub(crate) fn script_name(name: &str) -> Option<&'static str> {
    SCRIPT_INDEX.get_key_value(name).map(|(&name, _)| name)
}

/// Actor-side effect of successfully selecting a script. Source: `0044bf80`.
#[derive(Clone, Copy)]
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
    fn for_key(key: &str) -> Self {
        match key {
            "eat" => Self::Eat,
            "wakeup" => Self::Wakeup,
            "sleep" => Self::Sleep,
            "roll" => Self::Roll,
            "kotatsu" | "papaMakura" | "otama" => Self::Relax,
            "change" => Self::Change,
            "domohornWinkle" | "bodyVac" => Self::Grooming,
            "teleporter" => Self::Teleporter,
            "doorbell" => Self::Doorbell,
            _ => Self::Other,
        }
    }
}

static SCRIPT_INDEX: LazyLock<HashMap<&'static str, (&'static [Step], Selection)>> = LazyLock::new(|| {
    let mut index = HashMap::with_capacity(table::SCRIPTS.len());
    for &(key, steps) in table::SCRIPTS {
        index.entry(key).or_insert_with(|| (steps, Selection::for_key(key)));
    }
    index
});

pub(crate) fn initialise_scripts() {
    LazyLock::force(&SCRIPT_INDEX);
}

pub(crate) fn expand_selection(
    key: &str,
    actor: &Actor<'_>,
    rng: &mut Rng,
    out: &mut Vec<Command>,
) -> Result<Option<(&'static str, Selection)>, ExpansionError> {
    let Some((&name, &(steps, selection))) = SCRIPT_INDEX.get_key_value(key) else { return Ok(None) };
    run(steps, actor, rng, out)?;
    Ok(Some((name, selection)))
}

/// Script expansion (`00445990`) for one selected key: the steps of its entry in `table::SCRIPTS`, run by `run`, appended
/// to `out`. Answers the key as the table spells it, or `None` for a key the original's dispatch does not know, which
/// expands to the source's empty vector.
///
/// Every source-recognized supplier key is expanded.
pub fn expand_script_into(
    key: &str,
    actor: &Actor<'_>,
    rng: &mut Rng,
    out: &mut Vec<Command>,
) -> Result<Option<&'static str>, ExpansionError> {
    expand_selection(key, actor, rng, out).map(|expanded| expanded.map(|(name, _)| name))
}

/// [`expand_script_into`] into a new vector.
pub fn expand_script(key: &str, actor: &Actor<'_>, rng: &mut Rng) -> Result<Vec<Command>, ExpansionError> {
    let mut out = Vec::new();
    expand_script_into(key, actor, rng, &mut out)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_names_do_not_shadow_another_script() {
        let mut names = std::collections::HashSet::new();
        for &(name, _) in table::SCRIPTS {
            assert!(names.insert(name), "duplicate script name {name}");
        }
    }
}
