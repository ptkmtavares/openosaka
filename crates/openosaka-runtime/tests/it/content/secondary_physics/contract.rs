//! What the setting promises: off is the original, on leaves the body alone, a seed gives one result, and the cost is reported.

use openosaka_runtime::session::Setting;

use super::{
    Command, REFERENCE, SEED, Session, SessionConfig, SessionError, Tick, content, options, reference_script, run,
};

/// Updates the reference scenario plays before the end state is read.
const MEASURED_TICKS: u32 = 3000;

/// The reference scenario with the setting `on`, read at the end through `read`.
fn reference_session<T>(on: bool, read: impl FnOnce(&mut Session<'_>) -> T) -> T {
    let mut config = SessionConfig::new(SEED);
    config.visual = options(on);
    Session::with(&content(), &config, |session: &mut Session<'_>| -> Result<T, SessionError> {
        session.command(Command::SetAutonomy(false)).expect("autonomy");
        for command in reference_script() {
            session.command(command).expect("script command");
        }
        session.step(MEASURED_TICKS)?;
        Ok(read(session))
    })
    .expect("the session runs")
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_original_stays_the_original_while_the_setting_is_off() {
    let (secondary, penetration) = reference_session(false, |session| {
        let physics = session.physics();
        (physics.secondary, physics.hair.penetration)
    });
    assert!(
        secondary.is_none() && penetration.is_none(),
        "the modern path left a trace: {secondary:?} {penetration:?}"
    );
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_body_is_the_same_with_and_without_the_secondary_physics() {
    let (off, on) = &*REFERENCE;
    for (tick, (a, b)) in off.iter().zip(on).enumerate() {
        assert_eq!((&a.action, a.pose_digest), (&b.action, b.pose_digest), "the body differs at update {tick}");
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_same_seed_gives_the_same_hair_and_dress() {
    let script = reference_script();
    let first = run(true, &[], &script, 900, true);
    let second = run(true, &[], &script, 900, true);
    let bits = |ticks: &[Tick]| -> Vec<u32> {
        ticks
            .iter()
            .flat_map(|tick| tick.guides.iter().chain(&tick.dress))
            .flatten()
            .map(|value| value.to_bits())
            .collect()
    };
    assert_eq!(bits(&first), bits(&second));
}

/// Every garment reports what its stages cost, and the garments' costs are part of the world's.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_cost_of_each_garment_is_reported() {
    let (stats, cloth, drawn) = reference_session(true, |session| {
        let physics = session.physics();
        let drawn: Vec<usize> =
            session.frame().expect("a frame").scene.draws.iter().filter_map(|draw| draw.cloth_index).collect();
        (physics.secondary, physics.cloth, drawn)
    });
    let stats = stats.expect("the clock runs while it is on");
    assert!(!drawn.is_empty(), "the reference scene draws no garment");
    let mut garments = 0;
    for (index, piece) in cloth.iter().enumerate() {
        let cost = piece.cost.expect("a garment reports its cost while the setting is on");
        println!(
            "garment {index} (drawn: {}): {:.1} us per update over {} updates, {} loose points, {} shape pairs, {} volumes",
            drawn.contains(&index),
            cost.nanos as f64 / cost.updates.max(1) as f64 / 1000.0,
            cost.updates,
            cost.loose,
            cost.shapes,
            cost.volumes
        );
        assert!(cost.updates > 0 || !drawn.contains(&index), "the drawn garment {index} never ran its stages");
        assert_eq!(cost.loose as usize, piece.loose, "garment {index}");
        garments += cost.nanos;
    }
    assert!(garments <= stats.nanos, "the garments cost {garments} ns of the world's {} ns", stats.nanos);
}

/// Switching the setting off and on starts the garments' cost over (it was kept, so a garment's
/// share could exceed the new world's total).
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn switching_the_secondary_physics_off_and_on_restarts_the_cost_of_each_garment() {
    let mut config = SessionConfig::new(SEED);
    config.visual = options(true);
    let (before, after) = Session::with(&content(), &config, |session: &mut Session<'_>| -> Result<_, SessionError> {
        session.command(Command::SetAutonomy(false)).expect("autonomy");
        for command in reference_script() {
            session.command(command).expect("script command");
        }
        session.step(MEASURED_TICKS)?;
        let updates = |session: &mut Session<'_>| -> Vec<u64> {
            session.physics().cloth.iter().map(|piece| piece.cost.map_or(0, |cost| cost.updates)).collect()
        };
        let before = updates(session);
        session.command(Command::SetOption(Setting::SecondaryPhysics(false))).expect("off");
        session.command(Command::SetOption(Setting::SecondaryPhysics(true))).expect("on");
        let restarted = updates(session);
        session.step(10)?;
        Ok((before, (restarted, updates(session))))
    })
    .expect("the session runs");
    assert!(before.iter().any(|&updates| updates > 100), "the garments ran before the switch: {before:?}");
    assert!(after.0.iter().all(|&updates| updates == 0), "the switch restarts the counters: {:?}", after.0);
    assert!(after.1.iter().all(|&updates| updates <= 10), "and they count from there: {:?}", after.1);
}
