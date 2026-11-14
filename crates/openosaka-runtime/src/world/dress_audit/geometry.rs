//! The distance and ray geometry the measures run on: segments, triangles, rays and boxes.

use openosaka_core::math::{add, cross, dot, length, scale, sub};

use super::{RAY_EPSILON, V};

pub(super) fn unit(a: V) -> V {
    let n = length(a);
    if n > 0.0 { scale(a, 1.0 / n) } else { a }
}

/// Squared length under which a segment is a point.
const POINT_SQUARED: f32 = 1e-12;

/// The point of the segment `a b` nearest to `p`.
fn closest_on_segment(p: V, a: V, b: V) -> V {
    let ab = sub(b, a);
    let squared = dot(ab, ab);
    if squared <= POINT_SQUARED {
        return a;
    }
    add(a, scale(ab, (dot(sub(p, a), ab) / squared).clamp(0.0, 1.0)))
}

pub(super) fn point_segment_distance(p: V, a: V, b: V) -> f32 {
    length(sub(p, closest_on_segment(p, a, b)))
}

/// The point of the triangle `a b c` nearest to `p` (Ericson, Real-Time Collision Detection 5.1.5); `None` for a degenerate triangle.
fn closest_on_triangle(p: V, a: V, b: V, c: V) -> Option<V> {
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let (d1, d2) = (dot(ab, ap), dot(ac, ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return Some(a);
    }
    let bp = sub(p, b);
    let (d3, d4) = (dot(ab, bp), dot(ac, bp));
    if d3 >= 0.0 && d4 <= d3 {
        return Some(b);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return Some(add(a, scale(ab, d1 / (d1 - d3))));
    }
    let cp = sub(p, c);
    let (d5, d6) = (dot(ab, cp), dot(ac, cp));
    if d6 >= 0.0 && d5 <= d6 {
        return Some(c);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return Some(add(a, scale(ac, d2 / (d2 - d6))));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        return Some(add(b, scale(sub(c, b), (d4 - d3) / ((d4 - d3) + (d5 - d6)))));
    }
    let sum = va + vb + vc;
    if sum == 0.0 || !sum.is_finite() {
        return None;
    }
    let (v, w) = (vb / sum, vc / sum);
    Some(add(a, add(scale(ab, v), scale(ac, w))))
}

/// The distance of `p` to the triangle `a b c`; a degenerate triangle is its three edges.
fn point_triangle_distance(p: V, a: V, b: V, c: V) -> f32 {
    match closest_on_triangle(p, a, b, c) {
        Some(q) => length(sub(p, q)),
        None => {
            [(a, b), (b, c), (c, a)].iter().map(|&(u, v)| point_segment_distance(p, u, v)).fold(f32::INFINITY, f32::min)
        }
    }
}

/// The distance between the segments `p1 q1` and `p2 q2` (Ericson 5.1.9); a segment may be a point.
pub(super) fn segment_segment_distance(p1: V, q1: V, p2: V, q2: V) -> f32 {
    let (d1, d2, r) = (sub(q1, p1), sub(q2, p2), sub(p1, p2));
    let (a, e, f) = (dot(d1, d1), dot(d2, d2), dot(d2, r));
    if a <= POINT_SQUARED && e <= POINT_SQUARED {
        return length(r);
    }
    let (s, t);
    if a <= POINT_SQUARED {
        (s, t) = (0.0, (f / e).clamp(0.0, 1.0));
    } else {
        let c = dot(d1, r);
        if e <= POINT_SQUARED {
            (s, t) = ((-c / a).clamp(0.0, 1.0), 0.0);
        } else {
            let b = dot(d1, d2);
            let denominator = a * e - b * b;
            let mut s_now =
                if denominator > f32::EPSILON * a * e { ((b * f - c * e) / denominator).clamp(0.0, 1.0) } else { 0.0 };
            let t_now = (b * s_now + f) / e;
            if t_now < 0.0 {
                s_now = (-c / a).clamp(0.0, 1.0);
                (s, t) = (s_now, 0.0);
            } else if t_now > 1.0 {
                s_now = ((b - c) / a).clamp(0.0, 1.0);
                (s, t) = (s_now, 1.0);
            } else {
                (s, t) = (s_now, t_now);
            }
        }
    }
    length(sub(add(p1, scale(d1, s)), add(p2, scale(d2, t))))
}

/// Whether the segment `p q` crosses the triangle `a b c` (a segment in its plane does not: its distance is then the distance to the
/// edges or the ends).
fn segment_crosses_triangle(p: V, q: V, a: V, b: V, c: V) -> bool {
    let n = cross(sub(b, a), sub(c, a));
    let d = sub(q, p);
    let denominator = dot(n, d);
    if denominator == 0.0 {
        return false;
    }
    let t = dot(n, sub(a, p)) / denominator;
    if !(0.0..=1.0).contains(&t) {
        return false;
    }
    let x = add(p, scale(d, t));
    let inside = |u: V, v: V| dot(cross(sub(v, u), sub(x, u)), n) >= 0.0;
    inside(a, b) && inside(b, c) && inside(c, a)
}

/// The exact distance between the segment `p q` and the triangle `a b c`: zero when they cross, else the least of the two ends to the
/// triangle and the segment to its three edges.
pub(super) fn segment_triangle_distance(p: V, q: V, a: V, b: V, c: V) -> f32 {
    if segment_crosses_triangle(p, q, a, b, c) {
        return 0.0;
    }
    let ends = point_triangle_distance(p, a, b, c).min(point_triangle_distance(q, a, b, c));
    [(a, b), (b, c), (c, a)].iter().fold(ends, |best, &(u, v)| best.min(segment_segment_distance(p, q, u, v)))
}

/// Where the ray `origin + t dir` meets the triangle `a b c`, from either side (Moeller-Trumbore); `t` beyond [`RAY_EPSILON`].
pub(super) fn ray_triangle(origin: V, dir: V, a: V, b: V, c: V) -> Option<f32> {
    let (e1, e2) = (sub(b, a), sub(c, a));
    let p = cross(dir, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-12 {
        return None;
    }
    let inverse = 1.0 / det;
    let from = sub(origin, a);
    let u = dot(from, p) * inverse;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross(from, e1);
    let v = dot(dir, q) * inverse;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = dot(e2, q) * inverse;
    (t > RAY_EPSILON).then_some(t)
}

pub(super) type Box3 = [V; 2];

pub(super) fn box_of(points: &[V]) -> Box3 {
    points.iter().fold([[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]], |[lo, hi], p| {
        [std::array::from_fn(|k| lo[k].min(p[k])), std::array::from_fn(|k| hi[k].max(p[k]))]
    })
}

pub(super) fn boxes_meet(a: &Box3, b: &Box3) -> bool {
    (0..3).all(|k| a[0][k] <= b[1][k] && a[1][k] >= b[0][k])
}

pub(super) fn triangle_boxes(points: &[V], triangles: &[[u32; 3]]) -> Vec<Box3> {
    triangles.iter().map(|t| box_of(&t.map(|i| points[i as usize]))).collect()
}

/// The distance at which the ray from `origin` along `dir` first meets a triangle, within `max`.
pub(super) fn nearest_hit(
    origin: V,
    dir: V,
    max: f32,
    points: &[V],
    triangles: &[[u32; 3]],
    boxes: &[Box3],
) -> Option<f32> {
    let end = add(origin, scale(dir, max));
    let window = box_of(&[origin, end]);
    triangles
        .iter()
        .zip(boxes)
        .filter(|(_, b)| boxes_meet(&window, b))
        .filter_map(|(t, _)| {
            ray_triangle(origin, dir, points[t[0] as usize], points[t[1] as usize], points[t[2] as usize])
        })
        .filter(|&hit| hit <= max)
        .reduce(f32::min)
}

/// Whether the ray from `origin` along `dir` meets a triangle within `max`.
pub(super) fn hit_ray(origin: V, dir: V, max: f32, points: &[V], triangles: &[[u32; 3]], boxes: &[Box3]) -> bool {
    let end = add(origin, scale(dir, max));
    let window = box_of(&[origin, end]);
    triangles.iter().zip(boxes).any(|(t, b)| {
        boxes_meet(&window, b)
            && ray_triangle(origin, dir, points[t[0] as usize], points[t[1] as usize], points[t[2] as usize])
                .is_some_and(|hit| hit <= max)
    })
}
