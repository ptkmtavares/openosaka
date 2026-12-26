//! `hands` and `feet`: the arms and legs bent so that a wrist reaches a target, or an ankle stays on the floor, while the
//! rest of the clip says what the body does.
//!
//! The pose at each frame comes from the curves built so far. A limb is solved from it and written back as rotation
//! curves of its three joints, so a clip that asks for nothing at a frame keeps the pose it had there. Stepping feet
//! also lower her hips where a straight leg would not reach the floor it stands on.

use super::keys::{Key, Reader, thin};
use super::rig::{
    Matrix, Posed, Rig, Vector, across, add, apply, dot, length, lerp, nearest, product, scale, sub, unit, yaw,
};
use super::{Curves, ROOT, map};
use openosaka_content::anim::TargetKind;
use serde_json::Value;

/// How far, in room units, a limb may miss its target before the compiler says so.
const MISS_WARNING: f64 = 0.5;
/// Largest error of a solved angle after its keys are thinned, in degrees.
const SOLVED_TOLERANCE_DEG: f64 = 0.05;
/// Frames one step of a foot takes.
const STEP_FRAMES: f64 = 20.0;
/// A foot closer than this to where it would stand stays put, in room units.
const STEP_SLACK: f64 = 1.2;
/// A foot turned less than this from where it would point stays put, in degrees.
const STEP_SLACK_DEG: f64 = 4.0;
/// How high a stepping foot rises, in room units.
const STEP_LIFT: f64 = 5.0;
/// A stepping leg keeps at least this far from fully stretched, in room units.
const STRETCH_SLACK: f64 = 0.05;
/// Largest error of the hips' thinned place, in the units of their parent: the rig is scaled 16.66.
const HIPS_TOLERANCE: f64 = 0.002;
/// The node her legs and her spine hang from.
const HIPS: &str = "koshi";
/// Where an elbow points when a target does not say: out, down and back, in her frame; `x` is mirrored for the right arm.
const ELBOW: Vector = [0.9, -0.6, -0.3];
/// Where a knee points, in her frame: forwards and a little out; `x` is mirrored for the right leg.
const KNEE: Vector = [0.35, 0.0, 1.0];
/// A joint bent by this share of its upper bone off the straight line says by itself which way it bends.
const BENT: f64 = 0.1;

/// Which of her sides, and the sign of `x` there.
const SIDES: [(&str, f64); 2] = [("left", 1.0), ("right", -1.0)];
/// The joints of each arm and each leg, left before right.
const ARMS: [[&str; 3]; 2] = [["udeL1", "udeL2", "teL"], ["udeR1", "udeR2", "teR"]];
const LEGS: [[&str; 3]; 2] = [["legL1", "LegL2", "ashiL1"], ["legR1", "LegR2", "ashiR1"]];
/// The palm of a hand faces its own `z`.
const PALM: Vector = [0.0, 0.0, 1.0];

/// The frame a target is given in.
#[derive(Debug, Clone, Copy)]
enum Frame {
    Room,
    /// From where she stands, turned as she is: `x` to her left, `y` up, `z` ahead.
    Her,
}

/// Where a hand is asked to be.
#[derive(Debug, Clone, Copy)]
struct Target {
    frame: Frame,
    at: Vector,
    palm: Option<Vector>,
    elbow: Option<Vector>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Feet {
    /// Both stay where the first frame has them.
    Planted,
    /// They take turns to follow her place.
    Step,
}

impl Feet {
    pub(super) fn parse(value: &Value) -> Result<Self, String> {
        match value.as_str() {
            Some("planted") => Ok(Self::Planted),
            Some("step") => Ok(Self::Step),
            _ => Err(format!("feet: \"planted\" or \"step\", not {value}")),
        }
    }
}

/// The joints whose angles `feet` sets.
pub(super) fn leg_joints() -> impl Iterator<Item = &'static str> {
    LEGS.into_iter().flatten()
}

fn target(reader: &Reader<'_>, value: &Value, here: &str) -> Result<Option<Target>, String> {
    if value.is_null() {
        return Ok(None);
    }
    let object = map(value, here)?;
    if let Some(key) =
        object.keys().find(|key| !matches!(key.as_str(), "room" | "her" | "place" | "offset" | "palm" | "elbow"))
    {
        return Err(format!(
            "{here}: unknown value `{key}` (a target has room, her or place with offset, palm, elbow)"
        ));
    }
    let direction = |key: &str| object.get(key).map(|value| reader.vector(value, &format!("{here}.{key}"))).transpose();
    let (frame, at) = match (object.get("room"), object.get("her"), object.get("place")) {
        (Some(at), None, None) => (Frame::Room, reader.vector(at, &format!("{here}.room"))?),
        (None, Some(at), None) => (Frame::Her, reader.vector(at, &format!("{here}.her"))?),
        (None, None, Some(name)) => {
            let place = name
                .as_str()
                .and_then(|name| reader.places.get(name))
                .ok_or_else(|| format!("{here}.place: {name} is no place of places.toml"))?;
            (Frame::Room, add(place.position.map(f64::from), direction("offset")?.unwrap_or_default()))
        }
        _ => return Err(format!("{here}: a target is one of room, her and place")),
    };
    if object.contains_key("offset") && !object.contains_key("place") {
        return Err(format!("{here}: `offset` goes with `place`"));
    }
    Ok(Some(Target { frame, at, palm: direction("palm")?, elbow: direction("elbow")? }))
}

/// The keys of one hand.
struct Hand {
    side: usize,
    keys: Vec<Key<Option<Target>>>,
}

/// What a hand does at a frame, in room coordinates.
struct Ask {
    /// How far from the pose towards the target.
    weight: f64,
    at: Vector,
    elbow: Vector,
    /// Where the palm faces and how much that counts.
    palm: (Vector, f64),
}

impl Hand {
    /// What the keys ask at `frame` of her, who stands at `origin` turned by `turned`.
    fn ask(&self, frame: f64, origin: Vector, turned: &Matrix) -> Option<Ask> {
        let after = self.keys.partition_point(|key| key.frame <= frame);
        let first = after.checked_sub(1).and_then(|i| self.keys.get(i));
        let (a, b) = (first.or_else(|| self.keys.get(after))?, self.keys.get(after).or(first)?);
        let share =
            if first.is_some() && b.frame > a.frame { b.ease.at((frame - a.frame) / (b.frame - a.frame)) } else { 0.0 };
        let mirror = SIDES[self.side].1;
        let direction = |target: &Target, value: Vector| match target.frame {
            Frame::Room => value,
            Frame::Her => apply(turned, value),
        };
        let place = |target: &Target| match target.frame {
            Frame::Room => target.at,
            Frame::Her => add(origin, apply(turned, target.at)),
        };
        let elbow = |target: &Target| match target.elbow {
            Some(elbow) => unit(direction(target, elbow)),
            None => unit(apply(turned, [ELBOW[0] * mirror, ELBOW[1], ELBOW[2]])),
        };
        let palm = |target: &Target| target.palm.map(|palm| unit(direction(target, palm)));
        let (weight, from, to) = match (&a.value, &b.value) {
            (None, None) => return None,
            (None, Some(to)) => (share, to, to),
            (Some(from), None) => (1.0 - share, from, from),
            (Some(from), Some(to)) => (1.0, from, to),
        };
        // Only one of two targets may ask for a palm: it fades in or out.
        let palm = match (palm(from), palm(to)) {
            (Some(a), Some(b)) => (lerp(a, b, share), weight),
            (Some(a), None) => (a, weight * (1.0 - share)),
            (None, Some(b)) => (b, weight * share),
            (None, None) => ([0.0; 3], 0.0),
        };
        (weight > 0.0).then(|| Ask {
            weight,
            at: lerp(place(from), place(to), share),
            elbow: lerp(elbow(from), elbow(to), share),
            palm,
        })
    }
}

/// The pose of the chains the solved limbs hang from, read from the curves.
struct Body<'a> {
    rig: &'a Rig,
    /// Rig nodes, parents first.
    nodes: Vec<usize>,
    /// The curve of each component of each node.
    curves: Vec<[Option<usize>; 9]>,
    posed: Posed,
}

impl<'a> Body<'a> {
    fn new(rig: &'a Rig, curves: &Curves, ends: &[&str]) -> Result<Self, String> {
        let mut nodes: Vec<usize> = Vec::new();
        let mut parents = Vec::new();
        for end in ends.iter().copied().chain([ROOT]) {
            let end = rig.find(end).ok_or_else(|| format!("the model OSAKA has no node `{end}`"))?;
            let mut parent = None;
            for node in rig.chain(end) {
                let at = nodes.iter().position(|&known| known == node).unwrap_or_else(|| {
                    nodes.push(node);
                    parents.push(parent);
                    nodes.len() - 1
                });
                parent = Some(at);
            }
        }
        let tracks = nodes
            .iter()
            .map(|&node| std::array::from_fn(|c| curves.find(TargetKind::Node, rig.name(node), c as u32)))
            .collect();
        Ok(Self { rig, nodes, curves: tracks, posed: Posed::new(parents) })
    }

    fn slot(&self, name: &str) -> Result<usize, String> {
        let node = self.rig.find(name);
        self.nodes
            .iter()
            .position(|&known| Some(known) == node)
            .ok_or_else(|| format!("the model OSAKA has no node `{name}`"))
    }

    fn limb(&self, joints: [&str; 3]) -> Result<[usize; 3], String> {
        Ok([self.slot(joints[0])?, self.slot(joints[1])?, self.slot(joints[2])?])
    }

    fn pose(&mut self, curves: &Curves, frame: f64) {
        for (slot, &node) in self.nodes.iter().enumerate() {
            let rest = self.rig.rest(node);
            self.posed.values[slot] =
                std::array::from_fn(|c| self.curves[slot][c].map_or(rest[c], |curve| curves.sample(curve, frame)));
        }
        self.posed.update();
    }

    fn angles(&self, slot: usize) -> Vector {
        let v = &self.posed.values[slot];
        [v[3], v[4], v[5]]
    }
}

/// Where a foot belongs: the ankle's place, the way she faces there and its height above her floor.
#[derive(Debug, Clone, Copy)]
struct Stance {
    at: Vector,
    heading: f64,
}

#[derive(Debug, Clone, Copy)]
struct Swing {
    start: f64,
    end: f64,
    from: Stance,
    to: Stance,
}

/// One leg's plan: where its foot is at every frame.
struct Foot {
    joints: [usize; 3],
    side: usize,
    /// The ankle from her place and its rotation, both in her frame, as the first frame has them.
    offset: Vector,
    turned: Matrix,
    /// `(frame it lands on, where)`, in order.
    plants: Vec<(f64, Stance)>,
    swings: Vec<Swing>,
}

impl Foot {
    fn at(&self, frame: f64) -> Stance {
        if let Some(swing) = self.swings.iter().find(|s| (s.start..s.end).contains(&frame)) {
            let u = (frame - swing.start) / (swing.end - swing.start);
            let share = u * u * (3.0 - 2.0 * u);
            let mut at = lerp(swing.from.at, swing.to.at, share);
            at[1] += STEP_LIFT * (std::f64::consts::PI * u).sin();
            let heading = swing.from.heading + (swing.to.heading - swing.from.heading) * share;
            return Stance { at, heading };
        }
        let landed = self.plants.partition_point(|&(at, _)| at <= frame).saturating_sub(1);
        self.plants[landed].1
    }
}

/// Her place and heading at the frame `body` is posed at.
fn standing(body: &Body<'_>, root: usize) -> (Vector, f64) {
    let v = &body.posed.values[root];
    ([v[0], v[1], v[2]], v[4])
}

/// The plan of both feet. Planted feet have no swings; stepping ones take turns to move to where they would be under her
/// half a step later.
fn feet(body: &mut Body<'_>, curves: &Curves, mode: Feet, root: usize, period: f64) -> Result<[Foot; 2], String> {
    body.pose(curves, 0.0);
    let (origin, heading) = standing(body, root);
    let back = yaw(-heading);
    let mut feet = Vec::with_capacity(2);
    for (side, joints) in LEGS.into_iter().enumerate() {
        let joints = body.limb(joints)?;
        let ankle = body.posed.position(joints[2]);
        let turned = product(&back, &body.posed.rotation(joints[2]));
        feet.push(Foot {
            joints,
            side,
            offset: apply(&back, sub(ankle, origin)),
            turned,
            plants: vec![(0.0, Stance { at: ankle, heading })],
            swings: Vec::new(),
        });
    }
    let mut feet: [Foot; 2] = feet.try_into().map_err(|_| "she has two feet".to_owned())?;
    if mode == Feet::Planted {
        return Ok(feet);
    }
    let (mut turn, mut start) = (0, 0.0);
    while start < period {
        // What is left at the end and is no whole step goes into the last one: a leg does not swing in a frame or two.
        let end = if period - start < 1.5 * STEP_FRAMES { period } else { start + STEP_FRAMES };
        body.pose(curves, (end + STEP_FRAMES / 2.0).min(period));
        let (origin, heading) = standing(body, root);
        let foot = &mut feet[turn];
        let to = Stance { at: add(origin, apply(&yaw(heading), foot.offset)), heading };
        let from = foot.plants.last().map_or(to, |plant| plant.1);
        if length(sub(to.at, from.at)) > STEP_SLACK || (to.heading - from.heading).abs() > STEP_SLACK_DEG.to_radians() {
            foot.swings.push(Swing { start, end, from, to });
            foot.plants.push((end, to));
        }
        turn = 1 - turn;
        start = end;
    }
    Ok(feet)
}

/// The furthest a limb missed its target, and when.
#[derive(Default, Clone, Copy)]
struct Miss {
    by: f64,
    frame: f64,
}

impl Miss {
    fn take(&mut self, by: f64, frame: f64) {
        if by > self.by {
            *self = Self { by, frame };
        }
    }

    fn warning(self, what: &str) -> Option<String> {
        (self.by > MISS_WARNING)
            .then(|| format!("{what} is out of reach, missed by {:.1} units at frame {}", self.by, self.frame))
    }
}

/// Bends the arm towards what is asked and turns the hand; returns how far the wrist missed.
fn reach_hand(body: &mut Body<'_>, arm: [usize; 3], ask: &Ask) -> f64 {
    let [shoulder, elbow, wrist] = arm;
    let posed = &mut body.posed;
    let (top, bend, end) = (posed.position(shoulder), posed.position(elbow), posed.position(wrist));
    // The elbow keeps the side the pose has it on while the hand leaves the pose.
    let side = across(sub(bend, top), unit(sub(end, top)));
    let bent = (length(side) / (BENT * length(sub(bend, top)))).min(1.0);
    let pole = add(scale(unit(side), bent * (1.0 - ask.weight)), scale(ask.elbow, ask.weight));
    let miss = posed.reach(arm, lerp(end, ask.at, ask.weight), pole);
    let (palm, share) = ask.palm;
    if share > 0.0 {
        let forearm = unit(sub(posed.position(wrist), posed.position(elbow)));
        let now = unit(across(apply(&posed.rotation(wrist), PALM), forearm));
        let wanted = unit(across(palm, forearm));
        let turn = [
            now[1] * wanted[2] - now[2] * wanted[1],
            now[2] * wanted[0] - now[0] * wanted[2],
            now[0] * wanted[1] - now[1] * wanted[0],
        ];
        let angle = dot(forearm, turn).atan2(dot(now, wanted));
        // Shared between the hand and the forearm, as a wrist turns.
        posed.twist(wrist, forearm, angle * share / 2.0);
        posed.twist(elbow, forearm, angle * share / 2.0);
    }
    miss
}

/// Lowers the hips until both legs reach the floor where their feet are asked to be.
fn crouch(body: &mut Body<'_>, hips: usize, legs: &[Foot; 2], stances: [Stance; 2]) {
    let posed = &mut body.posed;
    let drop = legs.iter().zip(stances).fold(0.0f64, |drop, (foot, stance)| {
        let [hip, knee, ankle] = foot.joints;
        let long = length(sub(posed.position(knee), posed.position(hip)))
            + length(sub(posed.position(ankle), posed.position(knee)))
            - STRETCH_SLACK;
        let [x, y, z] = sub(posed.position(hip), stance.at);
        let level = x.hypot(z);
        // A foot further off than the leg is long is left to the warning.
        if level < long { drop.max(y - (long * long - level * level).sqrt()) } else { drop }
    });
    if drop > 0.0 {
        posed.shift(hips, [0.0, -drop, 0.0]);
    }
}

/// Bends the leg so the ankle is at `stance`; returns how far it missed.
fn reach_foot(body: &mut Body<'_>, foot: &Foot, stance: Stance) -> f64 {
    let [hip, knee, ankle] = foot.joints;
    let posed = &mut body.posed;
    let turned = yaw(stance.heading);
    let wanted = product(&turned, &foot.turned);
    let now = posed.rotation(ankle);
    let still =
        length(sub(posed.position(ankle), stance.at)) < 1e-6 && (0..3).all(|r| length(sub(now[r], wanted[r])) < 1e-6);
    if still {
        return 0.0;
    }
    let (top, bend, end) = (posed.position(hip), posed.position(knee), posed.position(ankle));
    let forward = unit(apply(&turned, [KNEE[0] * SIDES[foot.side].1, KNEE[1], KNEE[2]]));
    let pole = add(across(sub(bend, top), unit(sub(end, top))), scale(forward, BENT * length(sub(bend, top))));
    let miss = posed.reach(foot.joints, stance.at, pole);
    posed.set_rotation(ankle, &wanted);
    miss
}

/// Solves `hands` and `feet` over the clip and replaces the angles of the joints they move. A limb that cannot reach
/// adds one line to `notes`.
pub(super) fn solve(
    reader: &Reader<'_>,
    rig: &Rig,
    hands: Option<&Value>,
    mode: Option<Feet>,
    root_given: bool,
    curves: &mut Curves,
    notes: &mut Vec<String>,
) -> Result<(), String> {
    let mut held = Vec::new();
    if let Some(hands) = hands {
        for (name, keys) in map(hands, "hands")? {
            let side = SIDES
                .iter()
                .position(|(side, _)| side == name)
                .ok_or_else(|| format!("hands: unknown hand `{name}` (left or right)"))?;
            let keys = reader.keyed(keys, &format!("hands.{name}"), |value, here| target(reader, value, here))?;
            let in_room = keys.iter().any(|key| matches!(key.value, Some(Target { frame: Frame::Room, .. })));
            if in_room && !root_given {
                return Err(format!(
                    "hands.{name}: a room position or a place needs `root`, which says where she stands"
                ));
            }
            held.push(Hand { side, keys });
        }
    }
    if held.is_empty() && mode.is_none() {
        return Ok(());
    }
    let ends: Vec<&str> =
        held.iter().map(|hand| ARMS[hand.side][2]).chain(mode.iter().flat_map(|_| LEGS.map(|leg| leg[2]))).collect();
    let mut body = Body::new(rig, curves, &ends)?;
    let root = body.slot(ROOT)?;
    let legs = match mode {
        Some(mode) => Some(feet(&mut body, curves, mode, root, reader.period)?),
        None => None,
    };
    let arms: Vec<[usize; 3]> = held.iter().map(|hand| body.limb(ARMS[hand.side])).collect::<Result<_, _>>()?;
    let hips = if mode == Some(Feet::Step) { Some(body.slot(HIPS)?) } else { None };
    let mut lowered: [Vec<(f64, f64)>; 3] = Default::default();

    let mut frames: Vec<f64> = (0..=reader.period as u32)
        .map(f64::from)
        .chain(held.iter().flat_map(|hand| hand.keys.iter().map(|key| key.frame)))
        .chain([reader.period])
        .collect();
    frames.sort_by(f64::total_cmp);
    frames.dedup();

    let joints: Vec<usize> =
        arms.iter().copied().chain(legs.iter().flatten().map(|foot| foot.joints)).flatten().collect();
    // The angles written so far for each solved joint: each frame is written the way nearest to the one before.
    let mut solved: Vec<[Vec<(f64, f64)>; 3]> = joints.iter().map(|_| Default::default()).collect();
    let mut misses = [Miss::default(); 4];
    for &frame in &frames {
        body.pose(curves, frame);
        let (origin, heading) = standing(&body, root);
        if let Some(legs) = &legs {
            let stances = [legs[0].at(frame), legs[1].at(frame)];
            if let Some(hips) = hips {
                crouch(&mut body, hips, legs, stances);
                for (track, &value) in lowered.iter_mut().zip(&body.posed.values[hips]) {
                    track.push((frame, value));
                }
            }
            for (k, (foot, stance)) in legs.iter().zip(stances).enumerate() {
                let miss = reach_foot(&mut body, foot, stance);
                misses[2 + k].take(miss, frame);
            }
        }
        for (hand, &arm) in held.iter().zip(&arms) {
            if let Some(ask) = hand.ask(frame, origin, &yaw(heading)) {
                let miss = reach_hand(&mut body, arm, &ask);
                // On the way to a target the straight line may leave her reach; only the target itself counts.
                if ask.weight >= 1.0 {
                    misses[hand.side].take(miss, frame);
                }
            }
        }
        for (&joint, tracks) in joints.iter().zip(&mut solved) {
            let angles = body.angles(joint);
            let before = tracks.each_ref().map(|track| track.last().map(|&(_, value)| value));
            let angles = match before {
                [Some(x), Some(y), Some(z)] => nearest(angles, [x, y, z]),
                _ => angles,
            };
            for (track, angle) in tracks.iter_mut().zip(angles) {
                track.push((frame, angle));
            }
        }
    }
    for (&joint, tracks) in joints.iter().zip(solved) {
        let name = rig.name(body.nodes[joint]);
        for (component, samples) in (3..6).zip(tracks) {
            curves.set(TargetKind::Node, name, component, thin(&samples, SOLVED_TOLERANCE_DEG.to_radians()));
        }
    }
    if hips.is_some() {
        for (component, samples) in (0..3).zip(lowered) {
            curves.set(TargetKind::Node, HIPS, component, thin(&samples, HIPS_TOLERANCE));
        }
    }
    let names = [
        "hands.left: the target",
        "hands.right: the target",
        "feet: the left foot's place",
        "feet: the right foot's place",
    ];
    notes.extend(misses.iter().zip(names).filter_map(|(miss, name)| miss.warning(name)));
    Ok(())
}
