//! The actor's skeleton for the clip compiler: forward kinematics of the chains a hand or a foot hangs from, the
//! analytic two-bone solve that puts an end where a clip file asks, and the Euler angles the game stores.
//!
//! A node's local transform is translation, then `Rz * Ry * Rx`, then scale, on column vectors: the same matrix
//! `openosaka_core::math::local_matrix` builds on row vectors.

use openosaka_content::OSAKA_ROOT_SCALE;
use openosaka_content::model::{ModelAsset, NodeReference};
use std::collections::HashMap;
use std::f64::consts::{PI, TAU};

/// A limb never folds further than to this angle between its two bones, in degrees.
const MIN_LIMB_ANGLE_DEG: f64 = 30.0;
/// Below this, `cos(ry)` cannot tell `rx` from `rz`.
const GIMBAL: f64 = 1.0 - 1e-9;

pub(super) type Vector = [f64; 3];
/// Row-major 3x3 matrix acting on column vectors.
pub(super) type Matrix = [[f64; 3]; 3];

pub(super) fn add(a: Vector, b: Vector) -> Vector {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(super) fn sub(a: Vector, b: Vector) -> Vector {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(super) fn scale(a: Vector, factor: f64) -> Vector {
    a.map(|v| v * factor)
}

pub(super) fn lerp(a: Vector, b: Vector, t: f64) -> Vector {
    add(a, scale(sub(b, a), t))
}

pub(super) fn dot(a: Vector, b: Vector) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Vector, b: Vector) -> Vector {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub(super) fn length(a: Vector) -> f64 {
    dot(a, a).sqrt()
}

/// `a` with length 1, or zero when it has none.
pub(super) fn unit(a: Vector) -> Vector {
    let length = length(a);
    if length > 1e-9 { scale(a, 1.0 / length) } else { [0.0; 3] }
}

/// The part of `a` across the unit direction `axis`.
pub(super) fn across(a: Vector, axis: Vector) -> Vector {
    sub(a, scale(axis, dot(a, axis)))
}

pub(super) fn apply(m: &Matrix, v: Vector) -> Vector {
    [dot(m[0], v), dot(m[1], v), dot(m[2], v)]
}

pub(super) fn product(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|row| std::array::from_fn(|column| (0..3).map(|k| a[row][k] * b[k][column]).sum()))
}

fn transpose(m: &Matrix) -> Matrix {
    std::array::from_fn(|row| std::array::from_fn(|column| m[column][row]))
}

/// The rotation about the unit `axis` by `angle` radians.
fn turn(axis: Vector, angle: f64) -> Matrix {
    let (sin, cos) = angle.sin_cos();
    let [x, y, z] = axis;
    let c = 1.0 - cos;
    [
        [cos + x * x * c, x * y * c - z * sin, x * z * c + y * sin],
        [y * x * c + z * sin, cos + y * y * c, y * z * c - x * sin],
        [z * x * c - y * sin, z * y * c + x * sin, cos + z * z * c],
    ]
}

/// The turn about the vertical that faces a heading of `angle` radians: 0 looks along `z`, a quarter turn along `x`.
pub(super) fn yaw(angle: f64) -> Matrix {
    turn([0.0, 1.0, 0.0], angle)
}

/// The shortest rotation that takes the direction `from` to `to`.
fn swing(from: Vector, to: Vector) -> Matrix {
    let (a, b) = (unit(from), unit(to));
    let axis = cross(a, b);
    let sin = length(axis);
    let cos = dot(a, b).clamp(-1.0, 1.0);
    if sin > 1e-9 {
        turn(unit(axis), sin.atan2(cos))
    } else if cos >= 0.0 {
        turn([1.0, 0.0, 0.0], 0.0)
    } else {
        let side = across([1.0, 0.0, 0.0], a);
        let side = if length(side) > 1e-6 { side } else { across([0.0, 1.0, 0.0], a) };
        turn(unit(side), PI)
    }
}

/// `Rz * Ry * Rx`.
pub(super) fn rotation([rx, ry, rz]: Vector) -> Matrix {
    product(&turn([0.0, 0.0, 1.0], rz), &product(&turn([0.0, 1.0, 0.0], ry), &turn([1.0, 0.0, 0.0], rx)))
}

/// The angles of a rotation matrix, with `ry` from a quarter turn down to a quarter turn up.
fn angles(m: &Matrix) -> Vector {
    let sin = -m[2][0];
    let ry = sin.clamp(-1.0, 1.0).asin();
    if sin.abs() < GIMBAL {
        [m[2][1].atan2(m[2][2]), ry, m[1][0].atan2(m[0][0])]
    } else {
        [(-m[1][2]).atan2(m[1][1]), ry, 0.0]
    }
}

/// `angle` turned by whole turns until it is within half a turn of `near`.
pub(super) fn wrap(angle: f64, near: f64) -> f64 {
    angle - TAU * ((angle - near) / TAU).round()
}

/// The way of writing the rotation `[rx, ry, rz]` that is nearest to `near`, so that a curve through it does not spin.
pub(super) fn nearest(angles: Vector, near: Vector) -> Vector {
    let [rx, ry, rz] = angles;
    let [plain, twin] = [angles, [rx + PI, PI - ry, rz + PI]].map(|way| std::array::from_fn(|k| wrap(way[k], near[k])));
    let distance = |way: Vector| way.iter().zip(near).map(|(a, b)| (a - b).abs()).sum::<f64>();
    if distance(twin) + 1e-9 < distance(plain) { twin } else { plain }
}

/// The transforms of the actor model: names, parents and where they rest.
pub(super) struct Rig {
    names: Vec<String>,
    parents: Vec<Option<usize>>,
    rest: Vec<[f64; 9]>,
    index: HashMap<String, usize>,
}

impl Rig {
    /// The transform tree of `model`, with the scale the game gives `osakaRoot`.
    pub(super) fn new(model: &ModelAsset) -> Self {
        let names: Vec<String> = model.transforms.iter().map(|transform| transform.name.clone()).collect();
        let mut rest: Vec<[f64; 9]> = model.transforms.iter().map(|t| t.scalars.map(f64::from)).collect();
        let mut index = HashMap::with_capacity(names.len());
        for (i, name) in names.iter().enumerate() {
            index.entry(name.clone()).or_insert(i);
        }
        if let Some(&root) = index.get("osakaRoot") {
            rest[root][6..9].copy_from_slice(&OSAKA_ROOT_SCALE.map(f64::from));
        }
        let mut parents = vec![None; names.len()];
        for node in &model.nodes {
            let NodeReference::Transform(transform) = node.reference else { continue };
            let parent =
                node.parent.and_then(|parent| model.nodes.get(parent)).and_then(|parent| match parent.reference {
                    NodeReference::Transform(parent) => Some(parent),
                    NodeReference::Mesh(_) => None,
                });
            if let Some(slot) = parents.get_mut(transform) {
                *slot = parent;
            }
        }
        Self { names, parents, rest, index }
    }

    pub(super) fn find(&self, name: &str) -> Option<usize> {
        self.index.get(name).copied()
    }

    pub(super) fn name(&self, node: usize) -> &str {
        &self.names[node]
    }

    pub(super) fn rest(&self, node: usize) -> &[f64; 9] {
        &self.rest[node]
    }

    /// The nodes from the root down to `node`.
    pub(super) fn chain(&self, node: usize) -> Vec<usize> {
        let mut chain = vec![node];
        while let Some(parent) = chain.last().and_then(|&node| self.parents[node]) {
            // The model loader refuses a parent cycle.
            chain.push(parent);
        }
        chain.reverse();
        chain
    }
}

#[derive(Debug, Clone, Copy)]
struct Placed {
    linear: Matrix,
    at: Vector,
}

/// Some nodes of a skeleton in one pose, every parent before its children. A node is named by its place in that list.
pub(super) struct Posed {
    parents: Vec<Option<usize>>,
    /// The nine values of each node: translation, angles in radians, scale.
    pub(super) values: Vec<[f64; 9]>,
    world: Vec<Placed>,
}

impl Posed {
    pub(super) fn new(parents: Vec<Option<usize>>) -> Self {
        let count = parents.len();
        let world = vec![Placed { linear: rotation([0.0; 3]), at: [0.0; 3] }; count];
        Self { parents, values: vec![[0.0; 9]; count], world }
    }

    /// Recomputes every world transform from [`Posed::values`].
    pub(super) fn update(&mut self) {
        for node in 0..self.values.len() {
            let v = &self.values[node];
            let mut linear = rotation([v[3], v[4], v[5]]);
            for row in &mut linear {
                *row = [row[0] * v[6], row[1] * v[7], row[2] * v[8]];
            }
            let at = [v[0], v[1], v[2]];
            self.world[node] = match self.parents[node] {
                Some(parent) => {
                    let above = self.world[parent];
                    Placed { linear: product(&above.linear, &linear), at: add(above.at, apply(&above.linear, at)) }
                }
                None => Placed { linear, at },
            };
        }
    }

    pub(super) fn position(&self, node: usize) -> Vector {
        self.world[node].at
    }

    /// Moves a node by `offset` in the world, for parents scaled alike on every axis.
    pub(super) fn shift(&mut self, node: usize, offset: Vector) {
        let local = match self.parents[node] {
            Some(parent) => {
                let linear = &self.world[parent].linear;
                let axis = [linear[0][0], linear[1][0], linear[2][0]];
                scale(apply(&transpose(linear), offset), 1.0 / dot(axis, axis))
            }
            None => offset,
        };
        for (value, step) in self.values[node].iter_mut().zip(local) {
            *value += step;
        }
        self.update();
    }

    /// The world rotation of a node, the scales above it removed.
    pub(super) fn rotation(&self, node: usize) -> Matrix {
        let m = &self.world[node].linear;
        let columns: Matrix = std::array::from_fn(|column| unit([m[0][column], m[1][column], m[2][column]]));
        transpose(&columns)
    }

    /// Turns a node so that its world rotation is `world`, keeping its angles near the ones it has.
    pub(super) fn set_rotation(&mut self, node: usize, world: &Matrix) {
        let above = self.parents[node].map(|parent| self.rotation(parent));
        let local = above.map_or(*world, |above| product(&transpose(&above), world));
        let v = &mut self.values[node];
        let turned = nearest(angles(&local), [v[3], v[4], v[5]]);
        v[3..6].copy_from_slice(&turned);
        self.update();
    }

    /// Turns a node about the world direction `axis` through it.
    pub(super) fn twist(&mut self, node: usize, axis: Vector, angle: f64) {
        let turned = product(&turn(unit(axis), angle), &self.rotation(node));
        self.set_rotation(node, &turned);
    }

    /// Turns `joint` the shortest way that points its `child` at `target`.
    fn aim(&mut self, joint: usize, child: usize, target: Vector) {
        let at = self.position(joint);
        let turned = product(&swing(sub(self.position(child), at), sub(target, at)), &self.rotation(joint));
        self.set_rotation(joint, &turned);
    }

    /// Bends `root` and `mid` so that `end` comes to `target`, `mid` towards the direction `pole`. A target too far or
    /// too near for the two bones is clamped; the distance by which `end` misses it is returned. The pose must be
    /// [updated](Posed::update).
    pub(super) fn reach(&mut self, [root, mid, end]: [usize; 3], target: Vector, pole: Vector) -> f64 {
        let at = self.position(root);
        let upper = length(sub(self.position(mid), at));
        let lower = length(sub(self.position(end), self.position(mid)));
        let folded = (upper * upper + lower * lower - 2.0 * upper * lower * MIN_LIMB_ANGLE_DEG.to_radians().cos())
            .max(0.0)
            .sqrt();
        // A pose folded further than that keeps its own distance.
        let nearest = folded.min(length(sub(self.position(end), at)));
        let wanted = length(sub(target, at));
        let distance = wanted.min(upper + lower - 1e-3).max(nearest);
        let axis = unit(sub(target, at));
        if length(axis) == 0.0 || upper <= 0.0 {
            return (wanted - distance).abs();
        }
        let along = (upper * upper - lower * lower + distance * distance) / (2.0 * distance);
        let out = (upper * upper - along * along).max(0.0).sqrt();
        let mut side = across(pole, axis);
        if length(side) < 1e-6 {
            side = across([0.0, 0.0, 1.0], axis);
        }
        let bent = add(at, add(scale(axis, along), scale(unit(side), out)));
        self.aim(root, mid, bent);
        self.aim(mid, end, add(at, scale(axis, distance)));
        (wanted - distance).abs()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rotation_is_written_the_way_nearest_to_where_it_was() {
        const CASES: [(&str, Vector, Vector); 4] = [
            ("small", [0.2, -0.3, 0.4], [0.0; 3]),
            ("past half a turn", [3.3, 0.1, 0.0], [3.0, 0.0, 0.0]),
            ("past a quarter turn of ry", [0.0, 2.0, 0.0], [0.0, 1.9, 0.0]),
            ("straight up", [0.4, PI / 2.0, 0.0], [0.0; 3]),
        ];
        for (case, angles_in, near) in CASES {
            let matrix = rotation(angles_in);
            let back = nearest(angles(&matrix), near);
            for (row, (a, b)) in matrix.iter().zip(rotation(back)).enumerate() {
                assert!(length(sub(*a, b)) < 1e-6, "{case}: row {row} of {back:?}");
            }
            if case != "straight up" {
                assert!(length(sub(back, angles_in)) < 1e-6, "{case}: {back:?}");
            }
        }
    }
}
