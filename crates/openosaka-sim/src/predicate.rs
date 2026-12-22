//! Original walking-command predicate `0044c330`, provider `00450060` and circle waypoint
//! helper `004155e0`, in the sampled 24-bit/nearest mode. No RNG is consumed here.
use crate::action::{Command, Params, Token};
use crate::actor::ActorState;
use crate::controller::Predicate;
use crate::walk::chain_matrix;
use openosaka_core::math::{self, Vec3, transform_position};
use openosaka_rules::tokens;

/// Factor by which `circle_waypoint_pc24` inflates the perpendicular waypoint past the circle
/// radius (binary32 `0x3f99999a`, 1.2), applied in both the exact-zero and nonzero separation paths.
const CIRCLE_WAYPOINT_INFLATION: f32 = 1.2;
/// The last word of a walk to a point beside a mod's obstacle: no circle turns it aside again.
const DETOUR: &str = "detour";

/// A circle of the room floor a walk goes around.
#[derive(Debug, Clone, Copy)]
pub struct Circle {
    /// Room position of its middle; Y is not used.
    pub center: Vec3,
    /// Radius in room units.
    pub radius: f32,
}

/// The kotatsu, while it is out.
const KOTATSU: Circle = Circle { center: [0.0; 3], radius: 80.0 };
/// The two circles every room has, in the order the provider visits them.
const ROOM_CIRCLES: [Circle; 2] =
    [Circle { center: [-260.0, 0.0, -45.0], radius: 40.0 }, Circle { center: [6.0, 0.0, -230.0], radius: 95.0 }];

/// `004155e0`: accepts only a strictly interior crossing and returns the perpendicular
/// waypoint inflated by literal `3f99999a`. Deliberate modern-only deviation: an exact-zero separation takes a detour
/// the original does not take; all nonzero crossings retain the original arithmetic.
#[expect(clippy::neg_cmp_op_on_partial_ord, reason = "NaN must take the negated branch, as in the source")]
pub fn circle_waypoint_pc24(start: Vec3, target: Vec3, center: Vec3, radius: f32) -> Option<Vec3> {
    let delta = [target[0] - start[0], 0.0, target[2] - start[2]];
    let distance = math::length(delta);
    if !(distance >= 1.0) {
        return None;
    }
    let inverse = 1.0 / distance;
    let direction = delta.map(|value| value * inverse);
    let relative = [center[0] - start[0], 0.0, center[2] - start[2]];
    let projection = (relative[2] * direction[2] + relative[1] * direction[1]) + relative[0] * direction[0];
    let perpendicular: Vec3 = core::array::from_fn(|i| direction[i] * projection - relative[i]);
    let separation = math::length(perpendicular);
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
    kotatsu_active
        .then_some(KOTATSU)
        .into_iter()
        .chain(ROOM_CIRCLES)
        .find_map(|circle| circle_waypoint_pc24(start, target, circle.center, circle.radius))
}

/// The point beside the first of the mods' `obstacles` the walk from `start` to `target` crosses, asked for after the
/// room's own circles let it pass. A point inside any circle, or one no nearer `target` than `start` is, is no way past:
/// the walk goes straight then. So each detour brings her nearer, and the walk ends.
fn detour(
    start: Vec3,
    target: Vec3,
    kotatsu_active: bool,
    obstacles: impl Iterator<Item = Circle> + Clone,
) -> Option<Vec3> {
    let away = |from: Vec3| math::length([target[0] - from[0], 0.0, target[2] - from[2]]);
    let clear = |point: Vec3| {
        let room = kotatsu_active.then_some(KOTATSU).into_iter().chain(ROOM_CIRCLES);
        room.chain(obstacles.clone()).all(|circle| {
            math::length([point[0] - circle.center[0], 0.0, point[2] - circle.center[2]]) >= circle.radius
        })
    };
    obstacles
        .clone()
        .filter_map(|circle| circle_waypoint_pc24(start, target, circle.center, circle.radius))
        .find(|&point| away(point) < away(start) && clear(point))
}

/// Owner predicate `0044c330`: mode2 inserts a waypoint command, otherwise mode0 dispatches
/// the original command. Deliberate modern-only deviation: an already-marked matching deferred walk is dispatched
/// without the original mode1 clone/append/retry defect; positional parsing is unchanged. The walks the mods add
/// (`mod_walks`, by action name) go around like the original's two.
pub fn command_predicate(
    actor: &ActorState<'_>,
    context: &str,
    input: &Command,
    kotatsu_active: bool,
    mod_walks: &[&str],
    obstacles: impl Iterator<Item = Circle> + Clone,
) -> Predicate {
    let name = input.name.as_str();
    if !(matches!(name, "walk" | "walkSleep00") || mod_walks.contains(&name)) {
        return Predicate::Dispatch;
    }
    if input.name == context && input.params.iter().any(|token| token.as_text() == Some(tokens::CONTINUE)) {
        return Predicate::Dispatch;
    }
    if input.params.len() < 2 || input.params.iter().any(|token| token.as_text() == Some(DETOUR)) {
        return Predicate::Dispatch;
    }
    let target = [input.params[0].number(), 0.0, input.params[1].number()];
    let start = actor_position(actor);
    let params = match waypoint(start, target, kotatsu_active) {
        Some(point) => Some(Params::floats(&[point[0], point[2]])),
        None => detour(start, target, kotatsu_active, obstacles).and_then(|point| {
            Params::from_tokens(&[Token::float(point[0]), Token::float(point[2]), Token::text(DETOUR)]).ok()
        }),
    };
    match params {
        Some(params) => Predicate::Insert(Command { name: input.name.clone(), params }),
        None => Predicate::Dispatch,
    }
}
