//! The natural-sequence group: the queues the action builders produce, driven whole.

use openosaka_sim::Tables;
use openosaka_sim::action::{Command, Name, Params};
use openosaka_sim::counters::Counters;
use openosaka_sim::options::ModOptions;
use openosaka_sim::registry::Kind;
use std::collections::{BTreeMap, HashMap};

use super::analysis::analyze;
use super::drivers::{bones, spec};
use super::trace::step;
use super::{Capturer, Cfg, FORCED_SEED, Output, RefStore, Script, Trace, natural_seed};
use crate::debug::audit::{AuditError, with_world};
use crate::world::Autonomous;
use crate::world::CameraPointer;

/// The script keys `expand_script` builds a queue for (the original's dispatch `00445990`): what the game queues, whole, when
/// its supplier picks one of them.
const SCRIPT_KEYS: &[&str] = &[
    "stand",
    "wash",
    "hiji",
    "hechyo",
    "senti",
    "dance",
    "box",
    "roll",
    "chair",
    "eat",
    "furo",
    "punchingBag",
    "bodyBlade",
    "lightSaber",
    "bodyVibrator",
    "bodyVac",
    "domohornWinkle",
    "teleporter",
    "senpuki",
    "milk",
    "iceCream",
    "otama",
    "segway",
    "kotatsu",
    "papaMakura",
    "japanet",
    // `japanet_ed` is left out: its tail follows the `ending` callback, which ends the game.
    "change",
    "sleep",
    "resleep",
    "wakeup",
    "sleeping",
    "sleepingmove",
    "osageChiyo",
    "halfsleeping",
    "houchou",
    "conga",
];
/// The keys the first supplier only picks while the actor sleeps (`supplier.rs`, `inputs.sleeping`): built with the sleeping
/// flag, so their walks are `walkSleep00`. Every other key is built awake.
const SLEEPING_KEYS: &[&str] =
    &["resleep", "wakeup", "sleeping", "sleepingmove", "osageChiyo", "halfsleeping", "houchou"];
/// Callback commands the audit does not queue: `japanet` opens the TV shop and `ending` starts the ending scene, which freeze
/// the actor, so the scripts are driven without them (the clips around them stay).
const FROZEN_BY: &[&str] = &["japanet", "ending"];
/// RNG draws tried per script key and per `in_nightwear` value (the branches of the builders: a variant clip, a count, the walk
/// targets). Draws that build the same command structure (names and tokens, walk targets aside) are one script
/// ([`SEQUENCE_SAMPLES`]). The kotatsu is never active here: it only moves the walk targets of a few keys.
const SEQUENCE_DRAWS: u32 = 32;
/// Scripts kept per distinct command structure: a second draw changes the walk targets, hence the walk lengths into the action.
const SEQUENCE_SAMPLES: usize = 2;
/// Idle updates before a script is queued, so the first boundary event lies past the frames the metrics need (`clusters` starts at 3).
const SEQUENCE_LEAD_FRAMES: usize = 4;
/// Updates a script may take (about 17 minutes of play): the longest builders queue under 2 minutes of clips and waits.
const SEQUENCE_MAX_FRAMES: usize = 60_000;

fn entry_of(tables: &Tables<'_>, name: &str) -> Option<usize> {
    tables.base_entries().iter().position(|entry| entry.action == name)
}

/// Registry entries that carry or hold the actor's pose: the ones a transition is judged between.
fn pose_bearing(tables: &Tables<'_>, entry: usize) -> bool {
    matches!(
        tables.base_entries()[entry].kind,
        Kind::Clip { .. } | Kind::Walk { .. } | Kind::Wrapper { .. } | Kind::Wait
    )
}

fn walks(tables: &Tables<'_>, name: &str) -> bool {
    entry_of(tables, name).is_some_and(|entry| matches!(tables.base_entries()[entry].kind, Kind::Walk { .. }))
}

/// The builders' own queues and those of the scripts the mods add, every branch they take within [`SEQUENCE_DRAWS`] draws. A script that does not start with a walk gets
/// a walk to the origin of its first action first (the way the builders bring the actor to every action they queue; a sleeping
/// script starts where the actor lies and gets none).
pub(in crate::debug) fn scripts(
    tables: &Tables<'_>,
    origins: &[openosaka_sim::action::ActionOrigin<'_>],
    only: Option<&str>,
) -> Result<Vec<Script>, AuditError> {
    let rules = tables
        .ruleset()
        .rules()
        .map_err(|error| AuditError::World { context: "loading the rules".to_owned(), cause: error.to_string() })?;
    let declared = tables.ruleset().tables();
    let counters = Counters::from_save(&declared.counters, &[]);
    let options = ModOptions::new(&declared.options, &BTreeMap::new());
    let mut out = vec![];
    for key in SCRIPT_KEYS
        .iter()
        .copied()
        .chain(tables.mod_scripts())
        .filter(|key| only.is_none_or(|list| list.split(',').any(|k| k == *key)))
    {
        let sleeping = SLEEPING_KEYS.contains(&key);
        let mut seen: HashMap<Vec<(Name, Vec<String>)>, usize> = HashMap::new();
        for in_nightwear in [false, true] {
            for draw in 0..SEQUENCE_DRAWS {
                let history = openosaka_sim::supplier::History::default();
                let mut facts = openosaka_sim::choice::Facts::at_rest(&history);
                facts.sleeping = sleeping;
                facts.in_nightwear = in_nightwear;
                facts.counters = &counters;
                facts.options = &options;
                let actor = openosaka_sim::action::Actor { facts, rules: &rules, action_origins: origins };
                let mut rng = openosaka_sim::Rng::new(natural_seed(draw));
                let mut commands = openosaka_sim::action::expand_script(key, &actor, &mut rng).map_err(|error| {
                    AuditError::World { context: format!("expanding script {key}"), cause: error.to_string() }
                })?;
                commands.retain(|command| !FROZEN_BY.contains(&command.name.as_str()));
                let structure = commands
                    .iter()
                    .map(|c| {
                        let walk = walks(tables, &c.name);
                        let params = if walk { Vec::new() } else { c.params.iter().map(ToString::to_string).collect() };
                        (c.name.clone(), params)
                    })
                    .collect();
                let count = seen.entry(structure).or_insert(0);
                *count += 1;
                if *count > SEQUENCE_SAMPLES {
                    continue;
                }
                let first = commands
                    .iter()
                    .find(|c| entry_of(tables, &c.name).is_some_and(|entry| pose_bearing(tables, entry)));
                if let Some(first) = first
                    && !sleeping
                    && !walks(tables, &first.name)
                {
                    // The clips of the mods have no origin of their own: they start where she stands.
                    let origin = origins.iter().find(|o| first.name == o.action_name);
                    let approach =
                        origin.map_or(Command { name: Name::fixed("stand"), params: Params::NONE }, |origin| {
                            let [x, _, z] = origin.stored_origin;
                            Command { name: Name::fixed("walk"), params: Params::floats(&[x, z]) }
                        });
                    let lead = [
                        Command { name: Name::fixed("blend"), params: Params::floats(&[0.0, 30.0]) },
                        approach,
                        Command { name: Name::fixed("blend"), params: Params::floats(&[0.0, 15.0]) },
                    ];
                    commands.splice(0..0, lead);
                }
                out.push(Script { key: key.to_owned(), commands });
            }
        }
    }
    Ok(out)
}

/// The transitions a script holds: its pose-bearing commands in queue order, each with the next.
pub(super) fn script_pairs(tables: &Tables<'_>, script: &Script) -> Vec<(usize, usize)> {
    let entries: Vec<usize> = script
        .commands
        .iter()
        .filter_map(|c| entry_of(tables, &c.name))
        .filter(|&entry| pose_bearing(tables, entry))
        .collect();
    entries.windows(2).map(|w| (w[0], w[1])).collect()
}

/// Queues `script` whole, as the supplier does, and steps until the controller is idle again plus one window. `advance` steps
/// the world by one update (and may observe it).
pub(in crate::debug) fn drive_script(
    world: &mut Autonomous<'_>,
    advance: &mut dyn FnMut(&mut Autonomous<'_>) -> Result<(), AuditError>,
    script: &Script,
    cfg: &Cfg<'_>,
) -> Result<(), AuditError> {
    for _ in 0..SEQUENCE_LEAD_FRAMES {
        advance(world)?;
    }
    for command in &script.commands {
        if !world.sim.push_command(command) {
            return Err(AuditError::Rejected { script: Some(script.key.clone()), command: command.name.clone() });
        }
    }
    let (mut busy, mut tail) = (false, 0);
    for _ in 0..SEQUENCE_MAX_FRAMES {
        advance(world)?;
        let controller = world.sim.controller();
        let idle = controller.current().is_none() && controller.queue_is_empty();
        busy |= !idle;
        if busy && idle {
            tail += 1;
            if tail >= cfg.window {
                return Ok(());
            }
        }
    }
    let controller = world.sim.controller();
    Err(AuditError::Stalled {
        detail: format!(
            "script {} did not finish in {SEQUENCE_MAX_FRAMES} updates: state {} current {:?} queue {:?}",
            script.key,
            controller.state().as_u8(),
            cfg.clip_name(controller.current()),
            controller.queue_names().collect::<Vec<_>>()
        ),
    })
}

/// Every pair the builders put next to each other, driven as the builders queue them (their tokens, their blend markers, a walk
/// into each action), on one persistent world per worker: worker `w` plays scripts `w, w + workers, ...` in order.
pub(super) fn sequence(cfg: &Cfg<'_>, smooth: bool, worker: usize, workers: usize) -> Result<Output, AuditError> {
    let pointer = CameraPointer::default();
    with_world(spec(cfg, &pointer, smooth, FORCED_SEED), |input| {
        let mut world = input.build()?;
        world.sim.set_scripted_only(true);
        let bones = bones(&world, cfg)?;
        let all = scripts(world.tables, world.sim.action_origins(), cfg.scripts())?;
        let (mut trace, mut capturer) = (Trace::new(&bones, cfg, true), Capturer::new(bones.names.len()));
        let (mut refs, mut raws, mut missing, mut designated) = (RefStore::default(), vec![], 0, 0);
        for script in all.iter().skip(worker).step_by(workers.max(1)) {
            let pairs = script_pairs(world.tables, script);
            if pairs.is_empty() {
                // A script of a mod can move no more than a counter.
                continue;
            }
            trace.clear();
            drive_script(&mut world, &mut |world| step(world, &mut capturer, &mut trace), script, cfg)?;
            designated += pairs.len();
            let matched = analyze(&trace, cfg, smooth, FORCED_SEED, Some(&pairs), &mut refs, &mut raws);
            missing += pairs.len().saturating_sub(matched);
        }
        Ok(Output { raws, refs, bones: bones.names, missing, designated })
    })
    .map_err(|error| AuditError::World {
        context: format!("natural-sequence run, worker {worker}"),
        cause: error.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_script_origin_fails_instead_of_reducing_coverage() {
        let tables = Tables::of(openosaka_rules::Ruleset::builtin());
        let error = scripts(&tables, &[], Some("roll")).err().expect("roll needs its action origin");
        assert!(error.to_string().contains("roll"), "{error}");
    }
}
