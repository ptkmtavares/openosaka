//! Vector icons in a 24-unit coordinate space.
use egui::{Color32, Painter, Pos2, Rect, Stroke, epaint::PathShape, pos2, vec2};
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
/// Search magnifier.
pub(crate) const SEARCH: &[Part] =
    &[Part::Circle(10.5, 10.5, 6.5, 3.0, false), Part::Path(&[M(15.5, 15.5), L(21.0, 21.0)], 3.0, false)];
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
fn paint_box(painter: &Painter, rect: Rect, icon: &[Part], colour: Color32, stroke: f32, angle: f32, size: egui::Vec2) {
    let scale = (rect.width() / size.x).min(rect.height() / size.y);
    let rotation = egui::emath::Rot2::from_angle(angle);
    let p = |x: f32, y: f32| rect.center() + rotation * ((vec2(x, y) - size * 0.5) * scale);
    for part in icon {
        match part {
            Part::Circle(x, y, r, w, paper) => {
                let color = if *paper { crate::tokens::fixed::PAPER } else { colour };
                if *w == 0.0 {
                    painter.circle_filled(p(*x, *y), r * scale, color);
                } else {
                    painter.circle_stroke(p(*x, *y), r * scale, Stroke::new(w * scale * stroke, color));
                }
            }
            Part::Round(commands, radius, paper) => {
                let color = if *paper { crate::tokens::fixed::PAPER } else { colour };
                let mut polygon: Vec<Pos2> = Vec::new();
                for command in *commands {
                    match *command {
                        M(x, y) | L(x, y) => polygon.push(p(x, y)),
                        C(..) => {}
                        Z => {
                            if let Some(rounded) = rounded_polygon(&polygon, radius * scale) {
                                painter.add(egui::Shape::convex_polygon(rounded, color, Stroke::NONE));
                            }
                            polygon.clear();
                        }
                    }
                }
            }
            Part::Path(commands, w, paper) if *w != 0.0 => {
                let color = if *paper { crate::tokens::fixed::PAPER } else { colour };
                stroke_commands(painter, commands, &p, w * scale * stroke, color);
            }
            Part::Path(commands, _, paper) => {
                // A filled path: the flattened outline of each subpath is a convex polygon.
                let color = if *paper { crate::tokens::fixed::PAPER } else { colour };
                let mut points: Vec<Pos2> = Vec::new();
                let mut current = Pos2::ZERO;
                let fill = |points: &mut Vec<Pos2>| {
                    if points.len() >= 3 {
                        painter.add(egui::Shape::convex_polygon(std::mem::take(points), color, Stroke::NONE));
                    }
                    points.clear();
                };
                for command in *commands {
                    match *command {
                        M(x, y) => {
                            fill(&mut points);
                            current = p(x, y);
                            points.push(current);
                        }
                        L(x, y) => {
                            current = p(x, y);
                            points.push(current);
                        }
                        C(x1, y1, x2, y2, x3, y3) => {
                            let (a, b, c, d) = (current, p(x1, y1), p(x2, y2), p(x3, y3));
                            points.extend(
                                (1..=CURVE_STEPS).map(|i| cubic_point(a, b, c, d, i as f32 / CURVE_STEPS as f32)),
                            );
                            current = d;
                        }
                        Z => fill(&mut points),
                    }
                }
                fill(&mut points);
            }
        }
    }
}

/// Strokes a path one command at a time, with a disc at every corner and end. The icons have round joins and round
/// caps; a polyline stroke would put a long miter spike on a sharp
/// corner such as the tip of the eye.
fn stroke_commands(
    painter: &Painter,
    commands: &[Command],
    p: &impl Fn(f32, f32) -> Pos2,
    width: f32,
    colour: Color32,
) {
    let stroke = Stroke::new(width, colour);
    let disc = |at: Pos2| painter.circle_filled(at, width * 0.5, colour);
    let (mut current, mut start) = (Pos2::ZERO, Pos2::ZERO);
    for command in commands {
        match *command {
            M(x, y) => {
                current = p(x, y);
                start = current;
                disc(current);
            }
            L(x, y) => {
                let next = p(x, y);
                painter.line_segment([current, next], stroke);
                disc(next);
                current = next;
            }
            C(x1, y1, x2, y2, x3, y3) => {
                let (a, b, c, d) = (current, p(x1, y1), p(x2, y2), p(x3, y3));
                let mut points = Vec::with_capacity(CURVE_STEPS + 1);
                points.push(a);
                points.extend((1..=CURVE_STEPS).map(|i| cubic_point(a, b, c, d, i as f32 / CURVE_STEPS as f32)));
                painter.add(PathShape::line(points, stroke));
                disc(d);
                current = d;
            }
            Z => {
                painter.line_segment([current, start], stroke);
                current = start;
            }
        }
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

/// The outline of a convex polygon with every corner rounded by `radius`: the polygon is pulled in by the radius and
/// each corner becomes an arc around its pulled-in vertex.
fn rounded_polygon(points: &[Pos2], radius: f32) -> Option<Vec<Pos2>> {
    let count = points.len();
    if count < 3 {
        return None;
    }
    let area: f32 =
        (0..count).map(|i| points[i].x * points[(i + 1) % count].y - points[(i + 1) % count].x * points[i].y).sum();
    let sign = if area > 0.0 { 1.0 } else { -1.0 };
    // The inward normal of the edge from `a` to `b`.
    let inward = |a: Pos2, b: Pos2| {
        let d = (b - a).normalized();
        vec2(-d.y, d.x) * sign
    };
    let mut out = Vec::with_capacity(count * (ARC_STEPS + 1));
    for i in 0..count {
        let (before, vertex, after) = (points[(i + count - 1) % count], points[i], points[(i + 1) % count]);
        let (n1, n2) = (inward(before, vertex), inward(vertex, after));
        let centre = vertex + (n1 + n2) * (radius / (1.0 + n1.dot(n2)));
        let (a1, a2) = ((-n1.y).atan2(-n1.x), (-n2.y).atan2(-n2.x));
        let mut sweep = a2 - a1;
        if sweep > std::f32::consts::PI {
            sweep -= std::f32::consts::TAU;
        } else if sweep < -std::f32::consts::PI {
            sweep += std::f32::consts::TAU;
        }
        for step in 0..=ARC_STEPS {
            let angle = a1 + sweep * step as f32 / ARC_STEPS as f32;
            out.push(centre + vec2(angle.cos(), angle.sin()) * radius);
        }
    }
    Some(out)
}

/// Segments of one rounded corner.
const ARC_STEPS: usize = 6;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_corners_stay_inside_the_polygon_and_cut_its_corners() {
        let square = [pos2(0.0, 0.0), pos2(10.0, 0.0), pos2(10.0, 10.0), pos2(0.0, 10.0)];
        let rounded = rounded_polygon(&square, 2.0).expect("a square rounds");
        assert_eq!(rounded.len(), 4 * (ARC_STEPS + 1));
        assert!(rounded.iter().all(|point| (-1e-3..=10.001).contains(&point.x) && (-1e-3..=10.001).contains(&point.y)));
        let nearest_corner = rounded.iter().map(|point| point.distance(pos2(0.0, 0.0))).fold(f32::MAX, f32::min);
        assert!(
            (nearest_corner - 2.0 * (2.0_f32.sqrt() - 1.0)).abs() < 1e-3,
            "the arc is {nearest_corner} from the corner"
        );
        // The winding of the input does not matter.
        let mut reversed = square;
        reversed.reverse();
        let other = rounded_polygon(&reversed, 2.0).expect("a reversed square rounds");
        assert!(other.iter().all(|point| (-1e-3..=10.001).contains(&point.x) && (-1e-3..=10.001).contains(&point.y)));
    }

    #[test]
    fn a_polygon_with_fewer_than_three_points_has_no_outline() {
        assert!(rounded_polygon(&[pos2(0.0, 0.0), pos2(1.0, 0.0)], 1.0).is_none());
    }
}
