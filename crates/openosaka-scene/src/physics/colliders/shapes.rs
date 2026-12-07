//! The geometry of the body shapes: a capsule (a sphere when its ends meet) prepared for many points, and the test of which
//! shapes a pinned point sits in.
use openosaka_core::math::{self, Vec3};

use super::{Bounds, Shape};

/// Squared length under which a capsule is a sphere.
const SPHERE_SQUARED: f32 = 1e-12;

/// The body `shapes` (bit `slot` for the shape in slot `slot`) whose volume, the capsule inflated by its radius, holds a pinned
/// point (`!loose`) of `points`.
pub(super) fn held_by_pins(shapes: &[Shape], points: &[Vec3], loose: &[bool]) -> u32 {
    let mut held = 0;
    for (slot, shape) in shapes.iter().enumerate() {
        let inside = |p: &Vec3| {
            let away = math::sub(*p, shape.nearest(*p));
            math::dot(away, away) <= shape.radius * shape.radius
        };
        if points.iter().zip(loose).any(|(p, &loose)| !loose && inside(p)) {
            held |= 1 << slot;
        }
    }
    held
}

impl Shape {
    /// The shape `alpha` of the way from `from` to `to`, with the radius of `to`.
    pub(super) fn at(from: &Self, to: &Self, alpha: f32) -> Self {
        Self { a: math::lerp(from.a, to.a, alpha), b: math::lerp(from.b, to.b, alpha), radius: to.radius }
    }

    /// Nearest point of the axis to `p`.
    pub(super) fn nearest(&self, p: Vec3) -> Vec3 {
        Capsule::of(self).nearest(p)
    }

    /// The box that holds the shape inflated by its radius and `pad`.
    pub(super) fn bounds(&self, pad: f32) -> Bounds {
        let reach = self.radius + pad;
        [
            core::array::from_fn(|axis| self.a[axis].min(self.b[axis]) - reach),
            core::array::from_fn(|axis| self.a[axis].max(self.b[axis]) + reach),
        ]
    }
}

/// A shape prepared for many points: the axis and the reciprocal of its squared length.
#[derive(Clone, Copy)]
pub(super) struct Capsule {
    pub(super) a: Vec3,
    pub(super) ab: Vec3,
    /// `1 / |ab|^2`, zero for a sphere.
    pub(super) inverse: f32,
    pub(super) radius: f32,
}

impl Capsule {
    /// Prepares the axis and its reciprocal squared length for repeated queries.
    pub(super) fn of(shape: &Shape) -> Self {
        let ab = math::sub(shape.b, shape.a);
        let squared = math::dot(ab, ab);
        Self {
            a: shape.a,
            ab,
            inverse: if squared < SPHERE_SQUARED { 0.0 } else { 1.0 / squared },
            radius: shape.radius,
        }
    }

    /// Nearest point of the prepared axis to `p`.
    pub(super) fn nearest(&self, p: Vec3) -> Vec3 {
        let along = (math::dot(math::sub(p, self.a), self.ab) * self.inverse).clamp(0.0, 1.0);
        math::add(self.a, math::scale(self.ab, along))
    }
}
