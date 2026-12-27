//! Vector icons in a 24-unit coordinate space.
use egui::{
    Color32, Mesh, Painter, Pos2, Rect, Vec2,
    cache::{ComputerMut, FrameCache},
    emath::Rot2,
    pos2, vec2,
};
use std::{
    hash::{Hash, Hasher},
    sync::Arc,
};
/// A path command in the icon's coordinate system.
#[derive(Clone, Copy)]
pub(crate) enum Command {
    /// Start a subpath.
    Move(f32, f32),
    /// Draw a line.
    Line(f32, f32),
    /// Draw a cubic Bézier.
    Cubic(f32, f32, f32, f32, f32, f32),
    /// Close the current subpath.
    Close,
}
/// One icon part, filled or stroked.
pub(crate) enum Part {
    /// A path with its nominal stroke width, or zero for a fill.
    Path(&'static [Command], f32, bool),
    /// A circle with its nominal stroke width, or zero for a fill.
    Circle(f32, f32, f32, f32, bool),
    /// Convex filled polygons (`M`, `L` and `Z` only) with their corners rounded by this radius.
    Round(&'static [Command], f32, bool),
}
use Command::{Close as Z, Cubic as C, Line as L, Move as M};
/// Corner radius of the lock body, in icon units: the body is 13 wide, so this keeps it a soft block.
const BODY_ROUND: f32 = 2.0;
/// Corner radius of the warning triangle, in icon units.
const TRIANGLE_ROUND: f32 = 2.2;
/// Corner radius of the stop octagon, in icon units.
const OCTAGON_ROUND: f32 = 2.2;
/// Corner radius of the bars and dots drawn on the symbols; they are 2 wide, so this is a nearly full round.
const BAR_ROUND: f32 = 0.8;
/// Search magnifier. The handle starts far enough out that its soft end does not show inside the lens.
pub(crate) const SEARCH: &[Part] =
    &[Part::Circle(10.5, 10.5, 8.0, 3.0, false), Part::Path(&[M(17.0, 17.0), L(21.0, 21.0)], 3.0, false)];
/// Check mark.
pub(crate) const CHECK: &[Part] = &[Part::Path(&[M(5.0, 12.5), L(9.5, 17.0), L(19.0, 7.5)], 3.2, false)];
/// Visibility eye.
pub(crate) const EYE: &[Part] = &[
    Part::Path(
        &[
            M(2.0, 12.0),
            C(5.0, 7.0, 8.5, 5.5, 12.0, 5.5),
            C(15.5, 5.5, 19.0, 7.0, 22.0, 12.0),
            C(19.0, 17.0, 15.5, 18.5, 12.0, 18.5),
            C(8.5, 18.5, 5.0, 17.0, 2.0, 12.0),
            Z,
        ],
        2.6,
        false,
    ),
    Part::Circle(12.0, 12.0, 3.0, 0.0, false),
];
/// Plus sign.
pub(crate) const PLUS: &[Part] = &[Part::Path(&[M(12.0, 5.0), L(12.0, 19.0), M(5.0, 12.0), L(19.0, 12.0)], 3.4, false)];
/// House class icon.
pub(crate) const HOUSE: &[Part] = &[Part::Path(
    &[
        M(3.0, 11.5),
        L(12.0, 4.0),
        L(21.0, 11.5),
        M(5.5, 9.5),
        L(5.5, 20.0),
        L(18.5, 20.0),
        L(18.5, 9.5),
        M(10.0, 20.0),
        L(10.0, 14.5),
        L(14.0, 14.5),
        L(14.0, 20.0),
    ],
    2.4,
    false,
)];
/// Clothes class icon.
pub(crate) const DRESS: &[Part] = &[Part::Path(
    &[
        M(8.5, 3.5),
        L(15.5, 3.5),
        L(21.0, 7.5),
        L(18.5, 11.0),
        L(16.5, 9.8),
        L(16.5, 20.5),
        L(7.5, 20.5),
        L(7.5, 9.8),
        L(5.5, 11.0),
        L(3.0, 7.5),
        Z,
    ],
    2.4,
    false,
)];
/// Accessory class icon.
pub(crate) const CAP: &[Part] = &[
    Part::Path(&[M(4.0, 15.0), C(4.0, 9.5, 7.5, 6.0, 12.0, 6.0), C(16.5, 6.0, 20.0, 9.5, 20.0, 15.0), Z], 0.0, false),
    Part::Path(&[M(2.5, 15.0), L(21.5, 15.0), L(21.5, 18.0), L(2.5, 18.0), Z], 0.0, false),
];
/// Circular restart arrow.
pub(crate) const RESTART: &[Part] = &[
    Part::Path(
        &[
            M(20.0, 12.0),
            C(20.0, 16.42, 16.42, 20.0, 12.0, 20.0),
            C(7.58, 20.0, 4.0, 16.42, 4.0, 12.0),
            C(4.0, 7.58, 7.58, 4.0, 12.0, 4.0),
            C(14.2, 4.0, 16.2, 4.9, 17.66, 6.34),
        ],
        3.0,
        false,
    ),
    Part::Path(&[M(20.0, 4.0), L(20.0, 9.0), L(15.0, 9.0)], 3.0, false),
];
/// Lock for a command-line override.
pub(crate) const LOCK: &[Part] = &[
    Part::Path(&[M(8.5, 10.5), L(8.5, 8.0), C(8.5, 3.5, 15.5, 3.5, 15.5, 8.0), L(15.5, 10.5)], 2.5, false),
    Part::Round(&[M(5.5, 10.0), L(18.5, 10.0), L(18.5, 21.0), L(5.5, 21.0), Z], BODY_ROUND, false),
];
/// Information symbol.
pub(crate) const INFO: &[Part] = &[
    Part::Circle(12.0, 12.0, 10.0, 0.0, false),
    Part::Round(
        &[
            M(11.0, 10.0),
            L(13.0, 10.0),
            L(13.0, 18.0),
            L(11.0, 18.0),
            Z,
            M(11.0, 6.0),
            L(13.0, 6.0),
            L(13.0, 8.0),
            L(11.0, 8.0),
            Z,
        ],
        BAR_ROUND,
        true,
    ),
];
/// Warning symbol. It sits 1.2 units above the box's middle: rounding trims its sharp apex and not its flat base, so
/// this is where the painted triangle is centred.
pub(crate) const WARN: &[Part] = &[
    Part::Round(&[M(12.0, 0.8), L(23.0, 20.8), L(1.0, 20.8), Z], TRIANGLE_ROUND, false),
    Part::Round(
        &[
            M(11.0, 7.8),
            L(13.0, 7.8),
            L(13.0, 13.8),
            L(11.0, 13.8),
            Z,
            M(11.0, 15.8),
            L(13.0, 15.8),
            L(13.0, 17.8),
            L(11.0, 17.8),
            Z,
        ],
        BAR_ROUND,
        true,
    ),
];
/// Stop symbol.
pub(crate) const STOP: &[Part] = &[
    Part::Round(
        &[
            M(8.0, 2.0),
            L(16.0, 2.0),
            L(22.0, 8.0),
            L(22.0, 16.0),
            L(16.0, 22.0),
            L(8.0, 22.0),
            L(2.0, 16.0),
            L(2.0, 8.0),
            Z,
        ],
        OCTAGON_ROUND,
        false,
    ),
    Part::Round(
        &[
            M(11.0, 6.0),
            L(13.0, 6.0),
            L(13.0, 14.0),
            L(11.0, 14.0),
            Z,
            M(11.0, 16.0),
            L(13.0, 16.0),
            L(13.0, 18.0),
            L(11.0, 18.0),
            Z,
        ],
        BAR_ROUND,
        true,
    ),
];
/// Box outline.
pub(crate) const BOX: &[Part] = &[Part::Path(
    &[
        M(3.0, 7.0),
        L(12.0, 3.0),
        L(21.0, 7.0),
        L(21.0, 17.0),
        L(12.0, 21.0),
        L(3.0, 17.0),
        Z,
        M(3.0, 7.0),
        L(12.0, 11.0),
        L(21.0, 7.0),
        M(12.0, 11.0),
        L(12.0, 21.0),
    ],
    2.4,
    false,
)];
/// Power symbol.
pub(crate) const POWER: &[Part] = &[
    Part::Path(&[M(12.0, 3.0), L(12.0, 11.0)], 3.0, false),
    Part::Path(
        &[
            M(6.3, 6.8),
            C(3.2, 9.9, 3.2, 14.9, 6.3, 18.0),
            C(9.4, 21.1, 14.6, 21.1, 17.7, 18.0),
            C(20.8, 14.9, 20.8, 9.9, 17.7, 6.8),
        ],
        3.0,
        false,
    ),
];
/// The kanji 完, "complete". Its strokes reach the same distance from the centre on opposite sides, so that it sits in
/// the middle of the ring drawn around it.
pub(crate) const COMPLETE: &[Part] = &[
    Part::Path(&[M(12.0, 2.6), L(12.0, 5.8)], 2.3, false),
    Part::Path(&[M(3.4, 9.4), L(3.4, 5.8), L(20.6, 5.8), L(20.6, 9.4)], 2.3, false),
    Part::Path(&[M(7.6, 10.2), L(16.4, 10.2)], 2.3, false),
    Part::Path(&[M(3.4, 14.4), L(20.6, 14.4)], 2.3, false),
    Part::Path(&[M(9.2, 14.4), C(9.0, 18.2, 7.2, 20.4, 3.4, 21.4)], 2.3, false),
    Part::Path(
        &[M(14.6, 14.4), L(14.6, 19.4), C(14.6, 20.8, 15.2, 21.4, 16.6, 21.4), L(20.6, 21.4), L(20.6, 18.6)],
        2.3,
        false,
    ),
];
/// A flat television on its two feet.
pub(crate) const TELEVISION: &[Part] = &[
    Part::Path(&[M(2.6, 5.0), L(21.4, 5.0), L(21.4, 16.0), L(2.6, 16.0), Z], 2.6, false),
    Part::Path(&[M(8.0, 16.0), L(8.0, 20.0), M(5.6, 20.0), L(10.0, 20.0)], 2.6, false),
    Part::Path(&[M(16.0, 16.0), L(16.0, 20.0), M(14.0, 20.0), L(18.4, 20.0)], 2.6, false),
];
/// Six-dot drag grip in its original 10 by 14 coordinate box.
pub(crate) const GRIP: &[Part] = &[
    Part::Circle(3.0, 3.0, 1.3, 0.0, false),
    Part::Circle(7.0, 3.0, 1.3, 0.0, false),
    Part::Circle(3.0, 7.0, 1.3, 0.0, false),
    Part::Circle(7.0, 7.0, 1.3, 0.0, false),
    Part::Circle(3.0, 11.0, 1.3, 0.0, false),
    Part::Circle(7.0, 11.0, 1.3, 0.0, false),
];
/// Paints an icon fitted to `rect`; `stroke` multiplies nominal stroke widths.
pub(crate) fn paint_icon(painter: &Painter, rect: Rect, icon: &[Part], colour: Color32, stroke: f32) {
    paint_icon_rotated(painter, rect, icon, colour, stroke, 0.0);
}
/// Paints an icon rotated about the centre of its destination rectangle.
pub(crate) fn paint_icon_rotated(
    painter: &Painter,
    rect: Rect,
    icon: &[Part],
    colour: Color32,
    stroke: f32,
    angle: f32,
) {
    paint_box(painter, rect, icon, colour, stroke, angle, vec2(24.0, 24.0));
}
/// Paints the grip in its 10 by 14 view box.
pub(crate) fn paint_grip(painter: &Painter, rect: Rect, colour: Color32) {
    paint_box(painter, rect, GRIP, colour, 1.0, 0.0, vec2(10.0, 14.0));
}
fn paint_box(painter: &Painter, rect: Rect, icon: &[Part], colour: Color32, stroke: f32, angle: f32, size: Vec2) {
    let pixels = painter.pixels_per_point();
    let place = Place {
        centre: rect.center() * pixels,
        turn: Rot2::from_angle(angle),
        scale: (rect.width() / size.x).min(rect.height() / size.y) * pixels,
        size,
    };
    let drawing = Drawing { icon, place, stroke, colour, pixels };
    let mesh = painter.ctx().memory_mut(|memory| Arc::clone(memory.caches.cache::<Drawings>().get(drawing)));
    painter.add(mesh);
}

/// The icons of the last frame. One that has not moved or changed is not drawn again.
type Drawings = FrameCache<Arc<Mesh>, Rasterizer>;

/// Draws the icons that [`Drawings`] does not hold.
#[derive(Default)]
struct Rasterizer;

impl ComputerMut<Drawing<'_>, Arc<Mesh>> for Rasterizer {
    fn compute(&mut self, drawing: Drawing<'_>) -> Arc<Mesh> {
        let Drawing { icon, place, stroke, colour, pixels } = drawing;
        Arc::new(Mask::new(icon, &place, stroke).mesh(colour, pixels))
    }
}

/// Everything the mesh of an icon depends on.
#[derive(Clone, Copy)]
struct Drawing<'a> {
    icon: &'a [Part],
    place: Place,
    stroke: f32,
    colour: Color32,
    /// Physical pixels to a point.
    pixels: f32,
}

impl Hash for Drawing<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let Self { icon, place: Place { centre, turn, scale, size }, stroke, colour, pixels } = self;
        // The icons are constants, so an address names one.
        std::ptr::hash(*icon, state);
        let along = *turn * vec2(1.0, 0.0);
        [centre.x, centre.y, along.x, along.y, *scale, size.x, size.y, *stroke, *pixels].map(f32::to_bits).hash(state);
        colour.hash(state);
    }
}

/// Where an icon goes, in physical pixels.
#[derive(Clone, Copy)]
struct Place {
    centre: Pos2,
    turn: Rot2,
    /// Physical pixels per icon unit.
    scale: f32,
    /// The box the icon is drawn in, in icon units.
    size: Vec2,
}

impl Place {
    fn at(&self, x: f32, y: f32) -> Pos2 {
        self.centre + self.turn * ((vec2(x, y) - self.size * 0.5) * self.scale)
    }
}

/// How much of each physical pixel an icon covers. The strokes and shapes of an icon overlap, and a pixel counts the
/// one that covers it most, so a translucent icon has one tone and its joints do not show.
struct Mask {
    /// The pixel of the first cell.
    left: f32,
    top: f32,
    columns: usize,
    /// Row by row, from 0 to 1: the icon's own color, and the paper color over it.
    cells: Vec<[f32; 2]>,
}

impl Mask {
    fn new(icon: &[Part], place: &Place, stroke: f32) -> Self {
        // No part leaves the box by a whole unit; one more pixel holds the soft edge.
        let half = (place.size * 0.5 + Vec2::splat(1.0)) * place.scale;
        let Vec2 { x: cos, y: sin } = (place.turn * vec2(1.0, 0.0)).abs();
        let half = vec2(half.x * cos + half.y * sin, half.x * sin + half.y * cos) + Vec2::splat(1.0);
        let (min, max) = ((place.centre - half).floor(), (place.centre + half).ceil());
        let [columns, rows] = [max.x - min.x, max.y - min.y].map(|length| length as usize);
        let mut mask = Self { left: min.x, top: min.y, columns, cells: vec![[0.0; 2]; columns * rows] };
        for part in icon {
            mask.part(part, place, stroke);
        }
        mask
    }

    fn part(&mut self, part: &Part, place: &Place, stroke: f32) {
        match *part {
            Part::Circle(x, y, radius, width, paper) => {
                let (centre, radius, half) = (place.at(x, y), radius * place.scale, width * place.scale * stroke * 0.5);
                let bounds = Rect::from_center_size(centre, Vec2::splat(2.0 * (radius + half)));
                self.cover(bounds, paper, |at| {
                    let out = at.distance(centre) - radius;
                    if width == 0.0 { out } else { out.abs() - half }
                });
            }
            Part::Path(commands, width, paper) if width != 0.0 => {
                let half = width * place.scale * stroke * 0.5;
                flatten(commands, place, |points| {
                    for ends in points.windows(2) {
                        let (from, to) = on_pixels(ends[0], ends[1], 2.0 * half);
                        self.cover(Rect::from_two_pos(from, to).expand(half), paper, |at| {
                            distance_to_line(at, from, to) - half
                        });
                    }
                });
            }
            Part::Path(commands, _, paper) => flatten(commands, place, |points| self.polygon(points, 0.0, paper)),
            Part::Round(commands, radius, paper) => flatten(commands, place, |points| {
                // The last point repeats the first.
                let corners = &points[..points.len() - 1];
                let radius = radius * place.scale;
                self.polygon(&pulled_in(corners, radius), radius, paper);
            }),
        }
    }

    /// Covers the polygon `points` grown by `radius`, which rounds its corners.
    fn polygon(&mut self, points: &[Pos2], radius: f32, paper: bool) {
        self.cover(Rect::from_points(points).expand(radius), paper, |at| distance_to_polygon(at, points) - radius);
    }

    /// Covers a shape inside `bounds`. `distance` is how far a point is outside its edge, negative inside, and the edge
    /// is one pixel soft.
    fn cover(&mut self, bounds: Rect, paper: bool, distance: impl Fn(Pos2) -> f32) {
        let rows = self.cells.len() / self.columns;
        let range = |from: f32, to: f32, start: f32, count: usize| {
            ((from - 1.0 - start).max(0.0) as usize).min(count)
                ..((to + 1.0 - start).ceil().max(0.0) as usize).min(count)
        };
        for row in range(bounds.top(), bounds.bottom(), self.top, rows) {
            for column in range(bounds.left(), bounds.right(), self.left, self.columns) {
                let middle = pos2(self.left + column as f32 + 0.5, self.top + row as f32 + 0.5);
                let cell = &mut self.cells[row * self.columns + column][usize::from(paper)];
                *cell = cell.max((0.5 - distance(middle)).clamp(0.0, 1.0));
            }
        }
    }

    /// The icon in `colour`, as rectangles of whole pixels that never overlap: one for each run of a row with one tone.
    fn mesh(&self, colour: Color32, pixels: f32) -> Mesh {
        let mut mesh = Mesh::default();
        for (row, cells) in self.cells.chunks(self.columns).enumerate() {
            let mut column = 0;
            for run in cells.chunk_by(|a, b| a == b) {
                let start = column;
                column += run.len();
                let [own, paper] = run[0];
                if own == 0.0 && paper == 0.0 {
                    continue;
                }
                let tone =
                    colour.gamma_multiply(own * (1.0 - paper)) + crate::tokens::fixed::PAPER.gamma_multiply(paper);
                let corner = |column: usize, row: usize| {
                    pos2((self.left + column as f32) / pixels, (self.top + row as f32) / pixels)
                };
                mesh.add_colored_rect(Rect::from_min_max(corner(start, row), corner(column, row + 1)), tone);
            }
        }
        mesh
    }
}

/// Calls `subpath` with the points of each subpath, its curves cut into lines. A closed one repeats its first point.
fn flatten(commands: &[Command], place: &Place, mut subpath: impl FnMut(&[Pos2])) {
    let mut points: Vec<Pos2> = Vec::new();
    for command in commands {
        match *command {
            M(x, y) => {
                if points.len() > 1 {
                    subpath(&points);
                }
                points.clear();
                points.push(place.at(x, y));
            }
            L(x, y) => points.push(place.at(x, y)),
            C(x1, y1, x2, y2, x3, y3) => {
                let from = points.last().copied().unwrap_or_default();
                let (b, c, d) = (place.at(x1, y1), place.at(x2, y2), place.at(x3, y3));
                points.extend((1..=CURVE_STEPS).map(|i| cubic_point(from, b, c, d, i as f32 / CURVE_STEPS as f32)));
            }
            Z => points.extend(points.first().copied()),
        }
    }
    if points.len() > 1 {
        subpath(&points);
    }
}

/// Steps of a flattened cubic.
const CURVE_STEPS: usize = 12;

/// The point of the cubic Bézier `a`, `b`, `c`, `d` at `t`.
fn cubic_point(a: Pos2, b: Pos2, c: Pos2, d: Pos2, t: f32) -> Pos2 {
    let u = 1.0 - t;
    pos2(
        u * u * u * a.x + 3.0 * u * u * t * b.x + 3.0 * u * t * t * c.x + t * t * t * d.x,
        u * u * u * a.y + 3.0 * u * u * t * b.y + 3.0 * u * t * t * c.y + t * t * t * d.y,
    )
}

/// The line between `from` and `to`, moved by at most half a pixel when it is upright or level, so that a stroke of
/// `width` has sharp sides.
fn on_pixels(mut from: Pos2, mut to: Pos2, width: f32) -> (Pos2, Pos2) {
    let odd = width.round() as u32 % 2 == 1;
    let middle = |at: f32| if odd { at.floor() + 0.5 } else { at.round() };
    if (from.x - to.x).abs() < 1e-3 {
        from.x = middle(from.x);
        to.x = from.x;
    } else if (from.y - to.y).abs() < 1e-3 {
        from.y = middle(from.y);
        to.y = from.y;
    }
    (from, to)
}

/// How far `at` is from the line between `from` and `to`.
fn distance_to_line(at: Pos2, from: Pos2, to: Pos2) -> f32 {
    let (along, away) = (to - from, at - from);
    let length = along.length_sq();
    let t = if length > 0.0 { (away.dot(along) / length).clamp(0.0, 1.0) } else { 0.0 };
    (away - along * t).length()
}

/// How far `at` is outside the polygon `points`, negative inside.
fn distance_to_polygon(at: Pos2, points: &[Pos2]) -> f32 {
    let (mut distance, mut inside) = (f32::INFINITY, false);
    let mut from = points[points.len() - 1];
    for &to in points {
        distance = distance.min(distance_to_line(at, from, to));
        // A ray to the right crosses the edges of the polygon an odd number of times from the inside.
        if (from.y > at.y) != (to.y > at.y) && at.x < from.x + (at.y - from.y) / (to.y - from.y) * (to.x - from.x) {
            inside = !inside;
        }
        from = to;
    }
    if inside { -distance } else { distance }
}

/// The convex polygon `points` with every edge moved inwards by `radius`.
fn pulled_in(points: &[Pos2], radius: f32) -> Vec<Pos2> {
    let count = points.len();
    let area: f32 =
        (0..count).map(|i| points[i].x * points[(i + 1) % count].y - points[(i + 1) % count].x * points[i].y).sum();
    // The inward normal of the edge from `a` to `b`.
    let inward = |a: Pos2, b: Pos2| (b - a).normalized().rot90() * -area.signum();
    (0..count)
        .map(|i| {
            let (before, corner, after) = (points[(i + count - 1) % count], points[i], points[(i + 1) % count]);
            let (n1, n2) = (inward(before, corner), inward(corner, after));
            corner + (n1 + n2) * (radius / (1.0 + n1.dot(n2)))
        })
        .collect()
}
