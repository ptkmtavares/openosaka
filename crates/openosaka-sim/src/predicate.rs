//! Original walking-command predicate `0044c330`, provider `00450060` and circle waypoint
//! helper `004155e0`, in the sampled 24-bit/nearest mode. No RNG is consumed here.
use crate::action::Command;
use crate::actor::ActorState;
use crate::controller::{Predicate, parse_float_prefix};
use crate::walk::chain_matrix;
use openosaka_core::math::{Vec3, transform_position};

fn length(vector: Vec3) -> f32 {
    ((vector[0] * vector[0] + vector[1] * vector[1]) + vector[2] * vector[2]).sqrt()
}

/// Factor by which `circle_waypoint_pc24` inflates the perpendicular waypoint past the circle
/// radius (binary32 `0x3f99999a`, 1.2), applied in both the exact-zero and nonzero separation paths.
const CIRCLE_WAYPOINT_INFLATION: f32 = 1.2;

/// `004155e0`: accepts only a strictly interior crossing and returns the perpendicular
/// waypoint inflated by literal `3f99999a`. Deliberate modern-only deviation: an exact-zero separation takes a detour
/// the original does not take; all nonzero crossings retain the original arithmetic.
#[expect(clippy::neg_cmp_op_on_partial_ord, reason = "NaN must take the negated branch, as in the source")]
pub fn circle_waypoint_pc24(start: Vec3, target: Vec3, center: Vec3, radius: f32) -> Option<Vec3> {
    let delta = [target[0] - start[0], 0.0, target[2] - start[2]];
    let distance = length(delta);
    if !(distance >= 1.0) {
        return None;
    }
    let inverse = 1.0 / distance;
    let direction = delta.map(|value| value * inverse);
    let relative = [center[0] - start[0], 0.0, center[2] - start[2]];
    let projection = (relative[2] * direction[2] + relative[1] * direction[1]) + relative[0] * direction[0];
    let perpendicular: Vec3 = core::array::from_fn(|i| direction[i] * projection - relative[i]);
    let separation = length(perpendicular);
    if separation >= radius {
        return None;
    }
    let chord = (radius * radius - separation * separation).sqrt();
    if !(projection - chord > 0.0 && projection + chord < distance) {
        return None;
    }
    if separation == 0.0 {
        let normal = [-direction[2], 0.0, direction[0]];
        let scale = radius * CIRCLE_WAYPOINT_INFLATION;
        return Some(core::array::from_fn(|i| center[i] + normal[i] * scale));
    }
    let scale = (radius / separation) * CIRCLE_WAYPOINT_INFLATION;
    Some(core::array::from_fn(|i| perpendicular[i] * scale + center[i]))
}

/// Actor virtual `+24` (`0044c2c0`): instance X/Z plus the current animated chain origin;
/// Y is explicitly zero. This is not the motion object's stored position by itself.
pub fn actor_position(actor: &ActorState<'_>) -> Vec3 {
    let chain = actor.pose.root_chain();
    let origin = transform_position([0.0; 3], &chain_matrix(chain));
    [actor.instance[0] + origin[0], 0.0, actor.instance[2] + origin[2]]
}

/// Provider `00450060`: conditional kotatsu circle, then the two unconditional circles,
/// in exact source order, returning the first accepted waypoint.
pub fn waypoint(start: Vec3, target: Vec3, kotatsu_active: bool) -> Option<Vec3> {
    if kotatsu_active && let Some(point) = circle_waypoint_pc24(start, target, [0.0; 3], 80.0) {
        return Some(point);
    }
    if let Some(point) = circle_waypoint_pc24(start, target, [-260.0, 0.0, -45.0], 40.0) {
        return Some(point);
    }
    circle_waypoint_pc24(start, target, [6.0, 0.0, -230.0], 95.0)
}

/// Owner predicate `0044c330`: mode2 inserts a waypoint command, otherwise mode0 dispatches
/// the original command. Deliberate modern-only deviation: an already-marked matching deferred walk is dispatched
/// without the original mode1 clone/append/retry defect; positional parsing is unchanged.
pub fn command_predicate(actor: &ActorState<'_>, context: &str, input: &Command, kotatsu_active: bool) -> Predicate {
    if !matches!(input.name, "walk" | "walkSleep00") {
        return Predicate::Dispatch;
    }
    if context == input.name && input.params.iter().any(|token| token == "continue") {
        return Predicate::Dispatch;
    }
    if input.params.len() < 2 {
        return Predicate::Dispatch;
    }
    let target = [parse_float_prefix(&input.params[0]), 0.0, parse_float_prefix(&input.params[1])];
    match waypoint(actor_position(actor), target, kotatsu_active) {
        Some(point) => Predicate::Insert(Command {
            name: input.name,
            params: vec![format!("{:.6}", f64::from(point[0])), format!("{:.6}", f64::from(point[2]))],
        }),
        None => Predicate::Dispatch,
    }
}
