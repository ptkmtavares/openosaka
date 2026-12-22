use openosaka_sim::action::{Command, Params};
use openosaka_sim::actor::{ActorState, ChainPose, GroupTracks, WalkAction};
use openosaka_sim::controller::{Action, Controller, Objects, Predicate};
use openosaka_sim::layer::Layers;
use openosaka_sim::{predicate, registry};
use std::cell::RefCell;
use std::rc::Rc;

use crate::support::{synthetic, tables};

#[test]
fn all_seven_commands_return_after_actual_prior_action_completion() {
    let (store, hgm) = (synthetic::world_store(), synthetic::osaka_model());
    let hgm = &hgm;
    let cases = [
        ("walk continuation", "walk", "walk", Params::words(&["continue"])),
        ("sleep walk continuation", "walkSleep00", "walkSleep00", Params::words(&["continue"])),
        ("walk after stand", "stand", "walk", Params::words(&["continue"])),
        ("walk without parameters", "walk", "walk", Params::NONE),
        ("stand continuation", "stand", "stand", Params::words(&["continue"])),
        ("two continuation parameters", "walk", "walk", Params::words(&["continue", "continue"])),
        ("third continuation parameter", "walk", "walk", Params::words(&["200", "200", "continue"])),
    ];
    for (case, previous, name, continuation_params) in cases {
        let mut built = registry::build(&tables(), &store, hgm, &[], Layers::ORIGINAL).unwrap();
        let mut actor = ActorState::cold_start(ChainPose::rest(hgm).unwrap());
        let mut controller = Controller::default();
        let position = predicate::actor_position(&actor);
        let params = if previous == "stand" {
            Params::words(&["0"])
        } else {
            Params::copy_of(&[position[0].to_string(), position[2].to_string()]).unwrap()
        };
        assert!(controller.push(&Command { name: previous.into(), params }, &built.objects));
        let mut normal = |state: &ActorState<'_>, context: &str, input: &Command| {
            predicate::command_predicate(state, context, input, false, &[], std::iter::empty())
        };
        for _ in 0..1024 {
            controller.update(f32::from_bits(0x4185_47ae), &mut built.objects, &mut actor, &mut normal).unwrap();
            if controller.deferred().is_some() {
                break;
            }
        }
        assert_eq!(controller.deferred().map(|i| built.objects.name(i)), Some(previous), "case {case}");
        assert_eq!(controller.state(), openosaka_sim::controller::ControllerMode::Idle, "case {case}");
        assert!(controller.queue_is_empty(), "case {case}");
        let input = Command { name: name.into(), params: continuation_params };
        assert!(controller.push(&input, &built.objects));
        let mut calls = 0;
        let mut once = |state: &ActorState<'_>, context: &str, command: &Command| {
            calls += 1;
            assert_eq!(context, previous);
            assert_eq!(command.name, input.name);
            assert_eq!(command.params, input.params);
            let output = predicate::command_predicate(state, context, command, false, &[], std::iter::empty());
            // Fail at the first wrong result, never a callback9 refusal or retry cap.
            assert!(matches!(output, Predicate::Dispatch), "case {case} must dispatch the existing node");
            output
        };
        controller.update(0.0, &mut built.objects, &mut actor, &mut once).unwrap();
        assert_eq!(calls, 1, "case {case}");
        assert!(controller.queue_is_empty(), "case {case}");
    }
}

#[derive(Debug)]
struct SetReceipt {
    params: Params,
    target: [f32; 3],
    cursor: f32,
    position: [f32; 3],
    yaw: f32,
}

// Observe the real setter's results; all lifecycle hooks still execute production code.
struct ObservedWalk<'a> {
    inner: WalkAction<'a>,
    sets: Rc<RefCell<Vec<SetReceipt>>>,
}

impl Action for ObservedWalk<'_> {
    fn set(
        &mut self,
        params: &Params,
        actor: &mut ActorState<'_>,
    ) -> Result<(), openosaka_sim::controller::ControllerError> {
        self.inner.set(params, actor)?;
        let walk = &self.inner.walk;
        self.sets.borrow_mut().push(SetReceipt {
            params: *params,
            target: walk.target,
            cursor: walk.clip.cursor(),
            position: walk.position,
            yaw: walk.yaw,
        });
        Ok(())
    }
    fn prepare(&mut self, blending: bool, actor: &mut ActorState<'_>) {
        self.inner.prepare(blending, actor);
    }
    fn update(
        &mut self,
        dt: f32,
        additive: bool,
        weight: f32,
        actor: &mut ActorState<'_>,
    ) -> Result<bool, openosaka_sim::controller::ControllerError> {
        self.inner.update(dt, additive, weight, actor)
    }
    fn finish(&mut self, blending: bool, actor: &mut ActorState<'_>) {
        self.inner.finish(blending, actor);
    }
    fn words(&self) -> [u32; 7] {
        self.inner.words()
    }
}

#[test]
fn third_marker_calls_real_setter_once_preserving_target_cursor_and_instance_root() {
    let (store, hgm) = (synthetic::world_store(), synthetic::osaka_model());
    let hgm = &hgm;
    let clip = store.load_anim("osakaWalk04").unwrap();
    let mut pose = ChainPose::rest(hgm).unwrap();
    let tracks = GroupTracks::new(&clip, &pose).unwrap();
    let stored = pose.construct(&tracks).unwrap();
    let sets = Rc::new(RefCell::new(Vec::new()));
    let mut objects = Objects::new(vec![(
        "walk",
        Box::new(ObservedWalk { inner: WalkAction::new(tracks, stored, 0.01), sets: sets.clone() }),
    )]);
    let mut actor = ActorState::cold_start(ChainPose::rest(hgm).unwrap());
    let position = predicate::actor_position(&actor);
    let mut controller = Controller::default();
    let at = Params::copy_of(&[position[0].to_string(), position[2].to_string()]).unwrap();
    assert!(controller.push(&Command { name: "walk".into(), params: at }, &objects));
    let mut normal = |state: &ActorState<'_>, context: &str, input: &Command| {
        predicate::command_predicate(state, context, input, false, &[], std::iter::empty())
    };
    for _ in 0..1024 {
        controller.update(f32::from_bits(0x4185_47ae), &mut objects, &mut actor, &mut normal).unwrap();
        if controller.deferred().is_some() {
            break;
        }
    }
    assert_eq!(controller.deferred(), Some(0));
    let cursor = f32::from_bits(objects.snapshot(0)[0]);
    assert!(cursor > 0.0);
    let instance = actor.instance;
    let params = Params::words(&["200", "200", "continue"]);
    sets.borrow_mut().clear();
    assert!(controller.push(&Command { name: "walk".into(), params }, &objects));
    let mut dispatch = |state: &ActorState<'_>, context: &str, input: &Command| {
        let output = predicate::command_predicate(state, context, input, false, &[], std::iter::empty());
        assert!(matches!(output, Predicate::Dispatch));
        output
    };
    controller.update(0.0, &mut objects, &mut actor, &mut dispatch).unwrap();
    let sets = sets.borrow();
    assert_eq!(sets.len(), 1);
    assert_eq!(sets[0].params, params);
    assert_eq!(sets[0].target, [200.0, 0.0, 200.0]);
    assert_eq!(sets[0].cursor.to_bits(), cursor.to_bits());
    assert_eq!(sets[0].position, [instance[0], instance[1], instance[2]]);
    assert_eq!(sets[0].yaw.to_bits(), instance[4].to_bits());
    assert!(controller.queue_is_empty());
}

#[test]
fn finite_diameter_insertions_keep_requested_destination_through_real_controller() {
    let store = synthetic::world_store();
    let mut hgm = synthetic::osaka_model();
    // Keep the root and pelvis finite and unrotated for the detour cases.
    for transform in &mut hgm.transforms {
        if matches!(transform.name.as_str(), "osakaRoot" | "koshi") {
            transform.scalars[..6].fill(0.0);
        }
    }
    let clip = store.load_anim("osakaWalk04").unwrap();
    // Use the captured source rate used by registry construction.
    let rate = f32::from_bits(0x3f6f_b0d5);
    let dt = f32::from_bits(0x4185_47ae);
    for (case, (start, target, kotatsu, expected_tokens)) in [
        ([0.0, 0.0, -200.0], [0.0, 0.0, 200.0], true, ["-96.000000", "0.000000"]),
        ([-360.0, 0.0, -45.0], [-160.0, 0.0, -45.0], false, ["-260.000000", "3.000000"]),
        ([-114.0, 0.0, -230.0], [126.0, 0.0, -230.0], false, ["6.000000", "-115.999992"]),
    ]
    .into_iter()
    .enumerate()
    {
        let mut pose = ChainPose::rest(&hgm).unwrap();
        let tracks = GroupTracks::new(&clip, &pose).unwrap();
        let stored = pose.construct(&tracks).unwrap();
        let sets = Rc::new(RefCell::new(Vec::new()));
        let mut objects = Objects::new(vec![(
            "walk",
            Box::new(ObservedWalk { inner: WalkAction::new(tracks, stored, rate), sets: sets.clone() }),
        )]);
        let mut actor = ActorState::cold_start(ChainPose::rest(&hgm).unwrap());
        actor.instance[0] = start[0];
        actor.instance[2] = start[2];
        assert_eq!(predicate::actor_position(&actor), start);
        let params = Params::copy_of(&[target[0].to_string(), target[2].to_string()]).unwrap();
        let input = Command { name: "walk".into(), params };
        let Predicate::Insert(inserted) =
            predicate::command_predicate(&actor, "", &input, kotatsu, &[], std::iter::empty())
        else {
            panic!("diameter must insert the approved detour");
        };
        assert_eq!(inserted.params.iter().map(ToString::to_string).collect::<Vec<_>>(), expected_tokens);
        let mut controller = Controller::default();
        assert!(controller.push(&input, &objects));
        let mut normal = |state: &ActorState<'_>, context: &str, command: &Command| {
            predicate::command_predicate(state, context, command, kotatsu, &[], std::iter::empty())
        };
        controller.update(dt, &mut objects, &mut actor, &mut normal).unwrap();
        for _ in 0..10000 {
            controller.update(dt, &mut objects, &mut actor, &mut normal).unwrap();
            if controller.queue_is_empty() && controller.deferred().is_some() {
                break;
            }
        }
        let sets = sets.borrow();
        assert!(
            controller.queue_is_empty(),
            "case {case}: controller={controller:?}, words={:08x?}, sets={sets:?}",
            objects.snapshot(0)
        );
        assert_eq!(
            controller.state(),
            openosaka_sim::controller::ControllerMode::Idle,
            "case {case}: route must complete; sets={sets:?}"
        );
        assert!(sets.len() >= 2);
        assert_eq!(sets.last().unwrap().params, input.params);
        assert_eq!(sets.last().unwrap().target, target);
        assert!(sets.iter().all(|set| set.target.into_iter().all(f32::is_finite)));
        // Source Walk::update ends motion only when twice the step strictly exceeds
        // the prepared residual projection; animated root motion is not a distance tolerance.
        let terminal = objects.snapshot(0);
        assert_eq!(controller.deferred(), Some(0), "case {case}");
        assert_eq!(terminal[5], 1, "case {case}: final destination walk must stop");
        let remaining = f32::from_bits(terminal[6]);
        let step = (dt * f32::from_bits(0x3d75_c28f)) * rate;
        assert!(
            remaining.is_finite() && step + step > remaining,
            "case {case}: source arrival comparison failed, remaining={remaining}, step={step}"
        );
    }
}

#[test]
fn a_walk_goes_past_a_mods_obstacle_once() {
    let hgm = synthetic::osaka_model();
    let mut actor = ActorState::cold_start(ChainPose::rest(&hgm).unwrap());
    actor.instance[0] = -100.0;
    actor.instance[2] = 150.0;
    let mine = predicate::Circle { center: [0.0, 0.0, 150.0], radius: 30.0 };
    let insert = |command: &Command| predicate::command_predicate(&actor, "", command, false, &[], [mine].into_iter());
    let walk = |x: &str| Command { name: "walk".into(), params: Params::copy_of(&[x, "150"]).unwrap() };
    let Predicate::Insert(detour) = insert(&walk("100")) else { panic!("the walk crosses the circle") };
    let [x, z] = [detour.params[0].number(), detour.params[1].number()];
    assert!((x - mine.center[0]).hypot(z - mine.center[2]) > mine.radius, "beside the circle: {x} {z}");
    assert!(matches!(insert(&detour), Predicate::Dispatch), "a detour is not turned aside again");
    assert!(matches!(insert(&walk("-50")), Predicate::Dispatch), "a walk that stops short goes straight");
    assert!(matches!(insert(&walk("0")), Predicate::Dispatch), "a walk into the circle goes there");
}
