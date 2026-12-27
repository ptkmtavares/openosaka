//! The speech bubble of dialogs: its body and its tail are one outline.
use crate::{
    tokens,
    view::{
        shapes::{BubblePlacement, BubbleSide},
        style::Style,
    },
};
use egui::{Color32, Mesh, Painter, Pos2, Rect, Vec2, emath::GuiRounding as _, epaint::Shape, pos2, vec2};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// Padding of the bubble's content: 13 above, 14 on the sides, 11 below. Source: the menu design.
const BUBBLE_PAD: [f32; 3] = [13.0, 14.0, 11.0];

/// Paints the bubble body, shadow and tail, and returns the padded content rectangle.
/// `placement` is in the painter's coordinate space; the caller owns the foreground Area and focus.
pub(crate) fn bubble(painter: &Painter, style: &Style, placement: &BubblePlacement, danger: bool) -> Rect {
    let p = style.palette;
    let rect = placement.rect;
    let rim = if danger { p.danger } else { p.rim };
    let pixels = painter.pixels_per_point();
    let frame = Frame::new(rect.round_to_pixels(pixels), placement.tip_x, placement.side);
    let shadow = Vec2::splat(tokens::SHADOW_FLOAT.round_to_pixels(pixels));
    let outer = frame.outline(0.0);
    painter.add(frame.fill(&outer, shadow, p.shadow, 1.0 / pixels));
    painter.add(frame.fill(&outer, Vec2::ZERO, rim, 1.0 / pixels));
    painter.add(frame.fill(&frame.outline(tokens::STROKE_RIM), Vec2::ZERO, p.card2, 1.0 / pixels));
    Rect::from_min_max(rect.min + vec2(BUBBLE_PAD[1], BUBBLE_PAD[0]), rect.max - vec2(BUBBLE_PAD[1], BUBBLE_PAD[2]))
}

/// The tip of the tail, below the outer edge of the rim. The tail is drawn with its tip at `x = 0`, under the body and
/// leaning to the right on the way up; a [`Frame`] turns it over for the other sides.
const TIP: Pos2 = pos2(0.0, tokens::BUBBLE_TAIL);
/// The middle of the rim along the left edge of the tail, from the body to the tip, as a cubic Bezier curve.
const LEFT_EDGE: [Pos2; 4] = [pos2(4.0, 0.0), pos2(4.0, 8.0), pos2(3.0, 14.0), TIP];
/// The same along the right edge.
const RIGHT_EDGE: [Pos2; 4] = [pos2(22.0, 0.0), pos2(16.0, 9.0), pos2(8.0, 15.0), TIP];
/// Length, along the rim of the body and along the tail, of the curve that joins them.
const JOIN: f32 = 7.0;
/// How far from the tip the tail reaches along the body on the side it leans to, its curve included.
const TAIL_REACH: f32 = RIGHT_EDGE[0].x + JOIN + 1.0;
/// Segments of the curve that joins an edge of the tail to the body.
const JOIN_STEPS: usize = 8;
/// Segments of an edge of the tail.
const EDGE_STEPS: usize = 14;
/// Segments of a round corner of the body.
const CORNER_STEPS: usize = 12;
/// Segments of each half of the round tip.
const TIP_STEPS: usize = 4;
/// Free length of both edges before the sharp inner tip: the soft edge of a corner this narrow reaches back over points
/// that are closer.
const POINT_CLEAR: f32 = 3.0;
/// Longest that a corner stretches the soft edge, as a multiple of its width.
const MITER_MAX: f32 = 4.0;

/// Where the bubble is, and how its own coordinates map to the screen: there the outer edge of the rim that the tail
/// leaves is `y = 0`, the body is above it and the tip of the tail is at `x = 0`.
struct Frame {
    origin: Pos2,
    /// `-1.0` turns an axis over.
    flip: Vec2,
    body: Rect,
    tail: bool,
}

/// The edge of the bubble, or of the paper inside its rim, in the coordinates of a [`Frame`].
struct Outline {
    /// The points in order around the edge: down the right edge of the tail to its tip, up the left one, and around the
    /// body from its lower left corner to its lower right one.
    points: Vec<Pos2>,
    /// Which point is the tip.
    tip: usize,
    /// How many points belong to the tail.
    tail: usize,
}

impl Frame {
    fn new(rect: Rect, tip_x: Option<f32>, side: BubbleSide) -> Self {
        let tip = tip_x.unwrap_or(0.0);
        // Near the right side the tail leans the other way, so that it always leaves the straight part of the body.
        let mirrored = tip + TAIL_REACH > rect.width() - tokens::RADIUS_BUBBLE;
        let flip = vec2(if mirrored { -1.0 } else { 1.0 }, if side == BubbleSide::Below { -1.0 } else { 1.0 });
        let origin = pos2(rect.left() + tip, if side == BubbleSide::Below { rect.top() } else { rect.bottom() });
        let body = Rect::from_two_pos(origin + (rect.min - origin) * flip, origin + (rect.max - origin) * flip)
            .translate(-origin.to_vec2());
        Self { origin, flip, body, tail: tip_x.is_some() }
    }

    /// The edge of the bubble moved `inset` towards its inside.
    fn outline(&self, inset: f32) -> Outline {
        let mut points = Vec::with_capacity(2 * (JOIN_STEPS + EDGE_STEPS + TIP_STEPS) + 4 * (CORNER_STEPS + 1) + 4);
        let (mut tip, mut tail) = (0, 0);
        if self.tail {
            let offset = tokens::STROKE_RIM / 2.0 - inset;
            let (mut right, mut left) = (tail_edge(RIGHT_EDGE, 1.0, offset), tail_edge(LEFT_EDGE, -1.0, offset));
            if offset > 0.0 {
                round_tip(&mut right, &mut left, offset);
            } else {
                cut_at_crossing(&mut right, &mut left);
            }
            tip = right.len() - 1;
            points.append(&mut right);
            // Both edges end at the tip.
            points.extend(left.into_iter().rev().skip(1));
            tail = points.len();
        }
        let body = self.body.shrink(inset);
        let radius = tokens::RADIUS_BUBBLE - inset;
        let inner = body.shrink(radius);
        for (centre, from) in [
            (inner.left_bottom(), FRAC_PI_2),
            (inner.left_top(), PI),
            (inner.right_top(), PI + FRAC_PI_2),
            (inner.right_bottom(), 0.0),
        ] {
            points.extend(
                (0..=CORNER_STEPS)
                    .map(|step| centre + Vec2::angled(from + FRAC_PI_2 * step as f32 / CORNER_STEPS as f32) * radius),
            );
        }
        Outline { points, tip, tail }
    }

    /// `outline` filled with `colour`, moved by `shift` on the screen. Its edge fades over `feather`, one physical
    /// pixel, half of it on each side.
    fn fill(&self, outline: &Outline, shift: Vec2, colour: Color32, feather: f32) -> Shape {
        let Outline { points, tip, tail } = outline;
        let count = points.len();
        let mut mesh = Mesh::default();
        mesh.reserve_vertices(2 * count);
        for (index, &point) in points.iter().enumerate() {
            let before = (point - points[(index + count - 1) % count]).normalized();
            let after = (points[(index + 1) % count] - point).normalized();
            let middle = (before + after).normalized();
            // Outwards, for a path that runs clockwise on the screen.
            let normal = vec2(middle.y, -middle.x);
            let stretch = (1.0 / before.dot(middle).max(1.0 / MITER_MAX)) * feather / 2.0;
            for (at, colour) in [(point - normal * stretch, colour), (point + normal * stretch, Color32::TRANSPARENT)] {
                mesh.colored_vertex(self.origin + at.to_vec2() * self.flip + shift, colour);
            }
        }
        let index = |point: usize| 2 * (point % count) as u32;
        // The body is convex, closed by the line across the root of the tail.
        let first = tail.saturating_sub(1);
        for point in first + 1..count {
            mesh.add_triangle(index(first), index(point), index(point + 1));
        }
        // The tail, between its two edges from the root to the tip: the edge that is behind moves on.
        let (mut right, mut left) = (0, first);
        while right < *tip || left > *tip {
            if left == *tip || (right < *tip && points[right + 1].y <= points[left - 1].y) {
                mesh.add_triangle(index(right), index(left), index(right + 1));
                right += 1;
            } else {
                mesh.add_triangle(index(right), index(left), index(left - 1));
                left -= 1;
            }
        }
        for point in 0..count {
            let (here, next) = (index(point), index(point + 1));
            mesh.add_triangle(here, here + 1, next);
            mesh.add_triangle(here + 1, next + 1, next);
        }
        Shape::mesh(mesh)
    }
}

/// The point of a cubic Bezier curve at `t`, and its direction there.
fn cubic([a, b, c, d]: [Pos2; 4], t: f32) -> (Pos2, Vec2) {
    let u = 1.0 - t;
    let at = a.to_vec2() * (u * u * u)
        + b.to_vec2() * (3.0 * u * u * t)
        + c.to_vec2() * (3.0 * u * t * t)
        + d.to_vec2() * (t * t * t);
    let along = (b - a) * (u * u) + (c - b) * (2.0 * u * t) + (d - c) * (t * t);
    (at.to_pos2(), along.normalized())
}

/// One edge of the tail from the rim of the body to the tip, `offset` outwards from the middle of the rim. `edge` leaves
/// the body on the side `away`: `1.0` is the right. A curve joins it to the body without a corner.
fn tail_edge(edge: [Pos2; 4], away: f32, offset: f32) -> Vec<Pos2> {
    let outwards = |(at, along): (Pos2, Vec2)| at + vec2(along.y, -along.x) * (away * offset);
    let rim_y = -tokens::STROKE_RIM / 2.0;
    let (start, along) = cubic(edge, 0.0);
    let corner = start + along * ((rim_y - start.y) / along.y);
    let far = (1..=EDGE_STEPS)
        .map(|step| step as f32 / EDGE_STEPS as f32)
        .find(|&t| corner.distance(cubic(edge, t).0) >= JOIN)
        .unwrap_or(1.0);
    let on_body = corner + vec2(away * JOIN, 0.0);
    let (on_edge, along) = cubic(edge, far);
    // Handles this long keep the curve close to an arc for the two angles the edges make with the body.
    let handle = 0.58 * JOIN;
    let join = [on_body, on_body - vec2(away * handle, 0.0), on_edge - along * handle, on_edge];
    (0..JOIN_STEPS)
        .map(|step| cubic(join, step as f32 / JOIN_STEPS as f32))
        .chain((0..=EDGE_STEPS).map(|step| cubic(edge, far + (1.0 - far) * step as f32 / EDGE_STEPS as f32)))
        .map(outwards)
        .collect()
}

/// Joins the two outer edges with an arc of `radius` around the tip. Both end at its middle.
fn round_tip(right: &mut Vec<Pos2>, left: &mut Vec<Pos2>, radius: f32) {
    let angle = |edge: &[Pos2]| edge.last().map_or(0.0, |&end| (end - TIP).angle());
    let (from, to) = (angle(right), angle(left));
    let half = (to - from).rem_euclid(TAU) / 2.0;
    for step in 1..=TIP_STEPS {
        let turn = half * step as f32 / TIP_STEPS as f32;
        right.push(TIP + Vec2::angled(from + turn) * radius);
        left.push(TIP + Vec2::angled(to - turn) * radius);
    }
}

/// Ends the two inner edges where they meet, short of the tip.
fn cut_at_crossing(right: &mut Vec<Pos2>, left: &mut Vec<Pos2>) {
    let crossing = right.windows(2).enumerate().find_map(|(i, r)| {
        left.windows(2).enumerate().find_map(|(j, l)| Some((i, j, crossing([r[0], r[1]], [l[0], l[1]])?)))
    });
    if let Some((i, j, at)) = crossing {
        right.truncate(i + 1);
        left.truncate(j + 1);
        for edge in [right, left] {
            while edge.last().is_some_and(|point| point.distance(at) < POINT_CLEAR) {
                edge.pop();
            }
            edge.push(at);
        }
    }
}

/// Where the segments `a` and `b` cross.
fn crossing(a: [Pos2; 2], b: [Pos2; 2]) -> Option<Pos2> {
    let cross = |p: Vec2, q: Vec2| p.x * q.y - p.y * q.x;
    let (u, v, w) = (a[1] - a[0], b[1] - b[0], b[0] - a[0]);
    let area = cross(u, v);
    let (s, t) = (cross(w, v) / area, cross(w, u) / area);
    ((0.0..=1.0).contains(&s) && (0.0..=1.0).contains(&t)).then(|| a[0] + u * s)
}
