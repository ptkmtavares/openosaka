//! Relocations of the body: which ones the layer cuts for every bone (doors, the teleporter) and which it blends (the bed),
//! and the body event the secondary physics reads.

use super::*;

/// The body event of [`super::transition::Transition::present`] is `Glide` exactly while the layer carries the body: smoothing
/// on, no reset of the layer, and a presented instance or bone that is not the authoritative one bit for bit. After every update
/// of a scripted-only run (real content) `present` is called again with no boundary and no time (a continuation), and with a
/// reset: the first must agree with the words it presented, the second must present the authoritative pose, `Authoritative`.
/// With smoothing off the event is always `Authoritative`; the run must contain updates the layer glided in.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn the_body_event_is_a_glide_exactly_while_the_layer_carries_the_body() {
    use openosaka_scene::secondary::BodyEvent;
    const UPDATES: u32 = 2400;
    let assets = real_assets();
    for smooth in [false, true] {
        let pointer = super::input::CameraPointer::default();
        let glides = super::build::with_world::<_, crate::WorldError>(real_spec(&assets, &pointer, smooth), |input| {
            let mut world = input.build()?;
            let bits = |scalars: &[f32; 9]| scalars.map(f32::to_bits);
            let mut glides = 0_u32;
            for _ in 0..UPDATES {
                world.pass(1, false)?;
                for reset_pose in [false, true] {
                    let step = super::transition::Step {
                        boundary: false,
                        reset_pose,
                        gate_changed: false,
                        teleport: false,
                        dt: 0.0,
                        smooth,
                    };
                    let presented = world.transition.present(world.sim.actor(), &step)?;
                    let actor = world.sim.actor();
                    let differing = bits(&presented.instance) != bits(&actor.instance)
                        || world
                            .transition
                            .samples()
                            .iter()
                            .zip(actor.pose.osaka())
                            .any(|(sample, transform)| bits(&sample.scalars) != bits(transform.scalars()));
                    let expected =
                        if smooth && !reset_pose && differing { BodyEvent::Glide } else { BodyEvent::Authoritative };
                    assert_eq!(presented.body, expected, "smooth {smooth}, reset {reset_pose}, differing {differing}");
                    assert!(!(reset_pose && differing), "a reset presents the authoritative pose");
                    glides += u32::from(presented.body == BodyEvent::Glide);
                }
            }
            Ok(glides)
        })
        .unwrap();
        assert_eq!(glides > 0, smooth, "smooth {smooth}: {glides} glides");
    }
}

/// Plays `commands` (scripted only, real content, smoothing on) and returns, for every update in which the gameplay instance
/// moves by more than room size, how many presented bones differ from the authoritative pose (and whether the presented
/// instance does): `(update, moved, differing)`; a cut update has `differing == 0`.
fn relocation_updates(
    commands: Vec<openosaka_sim::action::Command>,
    watch: &[&str],
    updates: u32,
) -> Vec<(u32, f32, usize)> {
    let assets = real_assets();
    let pointer = super::input::CameraPointer::default();
    super::build::with_world::<_, crate::WorldError>(real_spec(&assets, &pointer, true), |input| {
        let mut world = input.build()?;
        world.sim.set_scripted_only(true);
        for command in &commands {
            assert!(world.sim.push_command(command));
        }
        let mut instance = world.sim.actor().instance;
        let mut current = world.sim.controller().current();
        let mut found = Vec::new();
        for update in 0..updates {
            world.pass(1, false)?;
            let now = world.sim.actor().instance;
            let moved = (0..3).map(|axis| (now[axis] - instance[axis]).powi(2)).sum::<f32>().sqrt();
            instance = now;
            let started = world.sim.controller().current();
            let watched = started != current
                && started.is_some_and(|index| watch.contains(&openosaka_sim::registry::ENTRIES[index].action));
            current = started;
            if moved <= super::transition::RELOCATION_MIN && !watched {
                continue;
            }
            let bits = |scalars: &[f32; 9]| scalars.map(f32::to_bits);
            let differing = world
                .transition
                .samples()
                .iter()
                .zip(world.sim.actor().pose.osaka())
                .filter(|(sample, transform)| bits(&sample.scalars) != bits(transform.scalars()))
                .count();
            let differing = differing + usize::from(bits(&world.transition.presented_instance()) != bits(&now));
            found.push((update, moved, differing));
        }
        Ok(found)
    })
    .unwrap()
}

/// A real teleport, Osaka leaving through the door or coming back in, is a cut for every bone, prop and the instance:
/// nothing is glided or lagged across it, so at that update the presented pose is the authoritative one.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn a_door_exit_and_entry_are_cut_for_every_bone() {
    let found = relocation_updates(
        vec![
            command("stand", &["300t"]),
            command("doorOut00", &[]),
            command("roomOut", &["out"]),
            command("doorIn00", &[]),
            command("stand", &["300t"]),
        ],
        &[],
        900,
    );
    assert!(!found.is_empty(), "the door sequence must relocate the body, else the test proves nothing");
    for (update, moved, differing) in &found {
        assert_eq!(*differing, 0, "update {update}: instance moved {moved}, {differing} presented bones differ");
    }
}

/// The teleporter item: the clips that take her away and bring her back are cut the same way.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn a_teleporter_use_is_cut_for_every_bone() {
    let found = relocation_updates(
        vec![
            command("stand", &["300t"]),
            command("teleporter00", &[]),
            command("teleporter02", &[]),
            command("wait", &["300t"]),
            command("doorIn00", &[]),
            command("stand", &["300t"]),
        ],
        // `doorIn00` after the wait puts koshi 2993 units away with the instance in place: no instance leap.
        &["doorIn00"],
        1500,
    );
    assert!(!found.is_empty(), "the teleporter must relocate the body, else the test proves nothing");
    for (update, moved, differing) in &found {
        assert_eq!(*differing, 0, "update {update}: instance moved {moved}, {differing} presented bones differ");
    }
}

/// Going into the bed relocates the body too, but it is no teleport: the presentation keeps blending it as before the cut
/// existed (`317286c`; its bed digests are matched by the `secondary_physics` gate), so
/// at the update of the relocation the presented pose is not the authoritative one.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn a_bed_entry_is_not_cut() {
    let found = relocation_updates(
        vec![command("stand", &["600t"]), command("sleepIn", &["4000t"]), command("sleep", &["12000t"])],
        &[],
        400,
    );
    assert!(!found.is_empty(), "the bed entry must relocate the body, else the test proves nothing");
    for (update, moved, differing) in &found {
        assert!(*differing > 0, "update {update}: instance moved {moved} into the bed and the presentation was cut");
    }
}
