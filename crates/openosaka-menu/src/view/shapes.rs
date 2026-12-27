//! Shapes shared by menu surfaces and controls.
use crate::{tokens, view::icons};
use egui::{
    Color32, ColorImage, Context, Mesh, Painter, Pos2, Rect, Stroke, StrokeKind, TextureHandle, TextureOptions,
    TextureWrapMode, Vec2,
    epaint::{PathShape, Shape},
    pos2, vec2,
};
/// Ten vertices of the concave five-point star, rotated in radians from upright.
pub(crate) fn star_points(center: Pos2, radius: f32, rotation: f32) -> [Pos2; 10] {
    std::array::from_fn(|i| {
        let a = rotation - std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
        let r = if i % 2 == 0 { radius } else { radius * tokens::STAR_INNER };
        center + vec2(a.cos(), a.sin()) * r
    })
}
/// Segments of the arc that rounds one star tip.
const TIP_ARC_STEPS: usize = 4;
/// Vertices of one offset outline: an arc of `TIP_ARC_STEPS + 1` around each of the five tips, one at each inner corner.
const OUTLINE_LEN: usize = 5 * (TIP_ARC_STEPS + 1) + 5;

/// The outline of the star `points` moved outward by `distance` (inward when negative): a round arc around each tip, a
/// mitre at each inner corner. Every distance gives the same number of vertices, so two outlines can be joined by a ring
/// of triangles.
fn offset_outline(points: &[Pos2; 10], normals: &[Vec2; 10], distance: f32) -> [Pos2; OUTLINE_LEN] {
    let mut out = [Pos2::ZERO; OUTLINE_LEN];
    let mut at = 0;
    for i in 0..10 {
        let (before, after) = (normals[(i + 9) % 10], normals[i]);
        let mitre = points[i] + (before + after) * (distance / (1.0 + before.dot(after)));
        if i % 2 == 1 || distance <= 0.0 {
            let count = if i % 2 == 1 { 1 } else { TIP_ARC_STEPS + 1 };
            out[at..at + count].fill(mitre);
            at += count;
            continue;
        }
        let start = before.y.atan2(before.x);
        let mut delta = after.y.atan2(after.x) - start;
        while delta > std::f32::consts::PI {
            delta -= std::f32::consts::TAU;
        }
        while delta < -std::f32::consts::PI {
            delta += std::f32::consts::TAU;
        }
        for step in 0..=TIP_ARC_STEPS {
            let angle = start + delta * step as f32 / TIP_ARC_STEPS as f32;
            out[at] = points[i] + vec2(angle.cos(), angle.sin()) * distance;
            at += 1;
        }
    }
    out
}

/// Paints a concave star: the fill, then the outline centred on the edge with round tips. Every edge is feathered over
/// one physical pixel, half of it inside the shape, so the shape is as large as its geometry says; a fill with no
/// outline is exactly the polygon.
pub(crate) fn star(painter: &Painter, center: Pos2, radius: f32, rotation: f32, fill: Color32, outline: Stroke) {
    let points = star_points(center, radius, rotation);
    let normals: [Vec2; 10] = std::array::from_fn(|i| {
        let (a, b) = (points[i], points[(i + 1) % 10]);
        let direction = (b - a).normalized();
        let normal = vec2(direction.y, -direction.x);
        if normal.dot(a.to_vec2() + (b - a) * 0.5 - center.to_vec2()) < 0.0 { -normal } else { normal }
    });
    let feather = 1.0 / painter.ctx().pixels_per_point();
    let half = outline.width.max(0.0) / 2.0;
    // The fan of the fill, and one ring of triangles for a bare fill or three for an outlined one.
    let rings = if half <= 0.0 { 1 } else { 3 };
    let mut mesh = Mesh::default();
    mesh.reserve_vertices(1 + OUTLINE_LEN + rings * 2 * OUTLINE_LEN);
    mesh.reserve_triangles(OUTLINE_LEN + rings * 2 * OUTLINE_LEN);
    let ring = |mesh: &mut Mesh, from: (f32, Color32), to: (f32, Color32)| {
        let base = mesh.vertices.len() as u32;
        for (distance, colour) in [from, to] {
            for p in offset_outline(&points, &normals, distance) {
                mesh.colored_vertex(p, colour);
            }
        }
        let n = OUTLINE_LEN as u32;
        for i in 0..n {
            let next = (i + 1) % n;
            mesh.add_triangle(base + i, base + next, base + n + i);
            mesh.add_triangle(base + next, base + n + next, base + n + i);
        }
    };
    let clear = |colour: Color32| colour.gamma_multiply(0.0);
    if half <= 0.0 {
        let edge = -feather / 2.0;
        fan(&mut mesh, center, &offset_outline(&points, &normals, edge), fill);
        ring(&mut mesh, (edge, fill), (edge + feather, clear(fill)));
    } else {
        // The stroke is at least one physical pixel wide; the fill runs under its inner feather.
        let half = half.max(feather / 2.0);
        let inner = feather / 2.0 - half;
        fan(&mut mesh, center, &offset_outline(&points, &normals, inner), fill);
        ring(&mut mesh, (inner - feather, clear(outline.color)), (inner, outline.color));
        ring(&mut mesh, (inner, outline.color), (half - feather / 2.0, outline.color));
        ring(&mut mesh, (half - feather / 2.0, outline.color), (half + feather / 2.0, clear(outline.color)));
    }
    painter.add(Shape::mesh(mesh));
}

/// Diameter of the stamp of a finished game.
pub(crate) const STAMP: f32 = 15.0;
/// Width of the stamp's ring.
const STAMP_RING: f32 = 1.5;
/// Side of the kanji in the stamp, as a share of the diameter: its corners stay inside the ring.
const STAMP_KANJI: f32 = 0.6;
/// How far the stamp leans to the left, in degrees, as one pressed by hand.
const STAMP_LEAN: f32 = 10.0;

/// Paints the stamp of a finished game, 完 in a ring, centred on `center`.
pub(crate) fn stamp(painter: &Painter, center: Pos2, colour: Color32) {
    painter.circle_stroke(center, (STAMP - STAMP_RING) / 2.0, Stroke::new(STAMP_RING, colour));
    let kanji = Rect::from_center_size(center, Vec2::splat(STAMP * STAMP_KANJI));
    icons::paint_icon_rotated(painter, kanji, icons::COMPLETE, colour, 1.0, -STAMP_LEAN.to_radians());
}

/// Outer radius of the star marker of rail items and pills: 11.5 of the 24 units of its box, at 9 pixels.
const MARK_STAR_R: f32 = 4.3125;
/// How far the marker star's centre sits below the middle of its 9-pixel box: 1 of the 24 units of the box, which puts
/// the star's visible extent in the middle.
const MARK_STAR_DROP: f32 = 0.375;

/// Paints the star marker, a flat star in a 9-pixel box centred on `box_center`.
pub(crate) fn mark_star(painter: &Painter, box_center: Pos2, colour: Color32) {
    star(painter, box_center + vec2(0.0, MARK_STAR_DROP), MARK_STAR_R, 0.0, colour, Stroke::NONE);
}

/// Adds the triangle fan of `outline` around `center`, all of one colour.
fn fan(mesh: &mut Mesh, center: Pos2, outline: &[Pos2; OUTLINE_LEN], colour: Color32) {
    let base = mesh.vertices.len() as u32;
    mesh.colored_vertex(center, colour);
    for p in outline {
        mesh.colored_vertex(*p, colour);
    }
    let n = OUTLINE_LEN as u32;
    for i in 0..n {
        mesh.add_triangle(base, base + 1 + i, base + 1 + (i + 1) % n);
    }
}
/// Inner radius of a twinkle as a fraction of its outer radius: the burst twinkle's inner points sit at 0.35 of `r` on
/// both axes while its tips reach 1.6 of `r`.
const TWINKLE_INNER: f32 = 0.309;
/// Draws a four-point twinkle with an eight-point concave fan, its outline over the fill.
pub(crate) fn twinkle(painter: &Painter, center: Pos2, radius: f32, rotation: f32, fill: Color32, outline: Stroke) {
    let points: Vec<Pos2> = (0..8)
        .map(|i| {
            let a = rotation - std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 4.0;
            let r = if i % 2 == 0 { radius } else { radius * TWINKLE_INNER };
            center + vec2(a.cos(), a.sin()) * r
        })
        .collect();
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, fill);
    for point in &points {
        mesh.colored_vertex(*point, fill);
    }
    for i in 0..8 {
        mesh.add_triangle(0, i + 1, (i + 1) % 8 + 1);
    }
    painter.add(Shape::mesh(mesh));
    if outline.width > 0.0 {
        painter.add(PathShape::closed_line(points, outline));
    }
}
/// Draws the 40-unit title star, facet, spark and twinkle inside a square.
pub(crate) fn title_star(painter: &Painter, rect: Rect, rim: Color32, shadow: Color32) {
    let s = rect.width().min(rect.height()) / 40.0;
    let point = |x: f32, y: f32| rect.min + vec2(x, y) * s;
    let angle = (-8.0_f32).to_radians();
    star(painter, point(20.0, 23.2), 15.0 * s, angle, shadow, Stroke::new(2.6 * s, shadow));
    star(painter, point(18.0, 21.0), 15.0 * s, angle, tokens::fixed::STAR_FILL, Stroke::new(2.6 * s, rim));
    star(painter, point(16.6, 19.4), 6.2 * s, angle, tokens::fixed::STAR_FACET, Stroke::NONE);
    star(painter, point(34.0, 6.5), 4.6 * s, 0.0, tokens::fixed::SPARK, Stroke::new(1.4 * s, tokens::fixed::STAR_RIM));
    twinkle(
        painter,
        point(36.0, 15.5),
        3.2 * s,
        0.0,
        tokens::fixed::SPARK,
        Stroke::new(0.8 * s, tokens::fixed::STAR_RIM),
    );
}
/// Paints a hard offset rounded-rectangle shadow.
pub(crate) fn hard_shadow(painter: &Painter, rect: Rect, radius: f32, offset: Vec2, color: Color32) {
    painter.rect_filled(rect.translate(offset), radius, color);
}
/// The expanded lip rectangle; the input is the unpressed control rectangle.
pub(crate) fn lip_rect(rect: Rect, pressed: bool) -> Rect {
    rect.translate(vec2(0.0, if pressed { 2.0 + tokens::LIP_PRESSED_Y } else { tokens::LIP_Y }))
        .expand(tokens::LIP_SPREAD)
}
/// Paints a control's grown rim lip, including its pressed offset.
pub(crate) fn lip(painter: &Painter, rect: Rect, radius: f32, pressed: bool, color: Color32) {
    painter.rect_filled(lip_rect(rect, pressed), radius + tokens::LIP_SPREAD, color);
}
/// Paints concentric, centred toast rings and the toast fill.
pub(crate) fn toast_rings(painter: &Painter, rect: Rect, radius: f32, rim: Color32, card: Color32, fill: Color32) {
    painter.rect_filled(rect.expand(4.0), radius + 4.0, rim);
    painter.rect_filled(rect.expand(2.0), radius + 2.0, card);
    painter.rect_filled(rect, radius, fill);
}
/// Which side of its anchor a bubble occupies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BubbleSide {
    /// Bubble is above the anchor.
    Above,
    /// Bubble is below the anchor.
    Below,
}
/// Bubble body, tail tip x relative to the body, and the side retained for this dialog.
pub(crate) struct BubblePlacement {
    /// Body rectangle.
    pub(crate) rect: Rect,
    /// Tail tip x relative to the left edge, or none for a centred bubble that points at nothing and has no tail.
    pub(crate) tip_x: Option<f32>,
    /// Side to retain until the dialog closes.
    pub(crate) side: BubbleSide,
}
/// Least distance from a side of a bubble to the tip of its tail: closer, the tail would leave from the round corner.
const TAIL_MARGIN: f32 = 20.0;
/// Places a bubble beside `anchor`, retaining an already chosen side.
pub(crate) fn place_bubble(panel: Rect, size: Vec2, anchor: Option<Rect>, side: Option<BubbleSide>) -> BubblePlacement {
    let margin = 8.0;
    let gap = tokens::BUBBLE_TAIL + 3.0;
    if let Some(anchor) = anchor {
        let x = (anchor.center().x - size.x * 0.3).max(panel.left() + margin).min(panel.right() - size.x - margin);
        let side = side.unwrap_or(if anchor.top() - size.y - gap < panel.top() + margin {
            BubbleSide::Below
        } else {
            BubbleSide::Above
        });
        let y = match side {
            BubbleSide::Below => (anchor.bottom() + gap).min(panel.bottom() - size.y - margin),
            BubbleSide::Above => (anchor.top() - size.y - gap).max(panel.top() + margin),
        };
        BubblePlacement {
            rect: Rect::from_min_size(pos2(x, y), size),
            tip_x: Some((anchor.center().x - x).max(TAIL_MARGIN).min(size.x - TAIL_MARGIN)),
            side,
        }
    } else {
        BubblePlacement {
            rect: Rect::from_center_size(panel.center(), size),
            tip_x: None,
            side: side.unwrap_or(BubbleSide::Above),
        }
    }
}
/// Texels per logical pixel of the halftone tile, so the dot keeps its round, crisp edge at any scale.
const HALFTONE_TEXELS: usize = 8;
/// Radius up to which a halftone dot is solid, in logical pixels .
/// Source: the menu design.
const HALFTONE_INNER: f32 = 0.9;
/// Radius at which a halftone dot has faded out.
const HALFTONE_OUTER: f32 = 1.1;
/// Corner radius of the halftone layer: 13 pixels. Source: the menu design.
const HALFTONE_RADIUS: f32 = 13.0;
/// Once-per-context repeating halftone texture.
pub(crate) struct Halftone {
    texture: TextureHandle,
}
impl Halftone {
    /// Uploads the pattern to the given context.
    pub(crate) fn new(ctx: &Context) -> Self {
        let size = HALFTONE_TEXELS * tokens::HALFTONE_PITCH as usize;
        let mut image = ColorImage::filled([size, size], Color32::TRANSPARENT);
        let centre = size as f32 / 2.0;
        for y in 0..size {
            for x in 0..size {
                let distance = ((x as f32 + 0.5 - centre).hypot(y as f32 + 0.5 - centre)) / HALFTONE_TEXELS as f32;
                let alpha = ((HALFTONE_OUTER - distance) / (HALFTONE_OUTER - HALFTONE_INNER)).clamp(0.0, 1.0);
                image[(x, y)] = Color32::from_white_alpha((alpha * 255.0).round() as u8);
            }
        }
        Self {
            texture: ctx.load_texture(
                "menu-halftone",
                image,
                TextureOptions { wrap_mode: TextureWrapMode::Repeat, ..TextureOptions::LINEAR },
            ),
        }
    }
    /// Paints the repeating pattern clipped to the panel's rounded corners.
    pub(crate) fn paint(&self, painter: &Painter, rect: Rect, colour: Color32) {
        let radius = HALFTONE_RADIUS.min(rect.width() * 0.5).min(rect.height() * 0.5);
        let centers = [
            pos2(rect.right() - radius, rect.top() + radius),
            pos2(rect.right() - radius, rect.bottom() - radius),
            pos2(rect.left() + radius, rect.bottom() - radius),
            pos2(rect.left() + radius, rect.top() + radius),
        ];
        let mut mesh = Mesh::with_texture(self.texture.id());
        let colour = colour.gamma_multiply(tokens::HALFTONE_OPACITY);
        let uv = |point: Pos2| {
            pos2((point.x - rect.left()) / tokens::HALFTONE_PITCH, (point.y - rect.top()) / tokens::HALFTONE_PITCH)
        };
        mesh.vertices.push(egui::epaint::Vertex { pos: rect.center(), uv: uv(rect.center()), color: colour });
        for (corner, center) in centers.into_iter().enumerate() {
            for step in 0..=8 {
                let angle = (-90.0 + corner as f32 * 90.0 + step as f32 * 11.25).to_radians();
                let point = center + vec2(angle.cos(), angle.sin()) * radius;
                mesh.vertices.push(egui::epaint::Vertex { pos: point, uv: uv(point), color: colour });
            }
        }
        for i in 0..36 {
            mesh.add_triangle(0, i + 1, (i + 1) % 36 + 1);
        }
        painter.add(Shape::mesh(mesh));
    }
}
/// Draws the panel's rim after its contents.
pub(crate) fn rim(painter: &Painter, rect: Rect, radius: f32, colour: Color32, width: f32) {
    painter.rect_stroke(rect, radius, Stroke::new(width, colour), StrokeKind::Inside);
}

/// Length of a dash and of the gap after it. A rim stretches both a little to hold a whole number of them.
const DASH: [f32; 2] = [4.0, 3.0];
/// Segments of the arc of one rounded corner of a dashed rim.
const DASH_CORNER_STEPS: usize = 8;
/// Points closer than this are one point: a line between them has no direction.
const NEAR: f32 = 1e-3;

/// Draws a dashed rounded rectangle inside its bounds. Each dash is one line that follows the corners, so its width is
/// the same all along, and the four corners mirror each other.
pub(crate) fn dashed_rim(painter: &Painter, rect: Rect, radius: f32, stroke: Stroke) {
    // egui puts a straight line on whole pixels. The curves start from the same place, so no dash steps aside.
    let mut rect = rect.shrink(stroke.width / 2.0);
    for side in [&mut rect.min.x, &mut rect.min.y, &mut rect.max.x, &mut rect.max.y] {
        stroke.round_center_to_pixel(painter.pixels_per_point(), side);
    }
    let radius = (radius - stroke.width / 2.0).min(rect.width() / 2.0).min(rect.height() / 2.0).max(0.0);
    let centres = rect.shrink(radius);
    // Clockwise from the middle of the top side, where a gap is.
    let mut path = Vec::with_capacity(4 * (DASH_CORNER_STEPS + 1) + 2);
    path.push(rect.center_top());
    for (corner, centre) in
        [centres.right_top(), centres.right_bottom(), centres.left_bottom(), centres.left_top()].into_iter().enumerate()
    {
        path.extend((0..=DASH_CORNER_STEPS).map(|step| {
            let quarters = corner as f32 - 1.0 + step as f32 / DASH_CORNER_STEPS as f32;
            centre + Vec2::angled(quarters * std::f32::consts::FRAC_PI_2) * radius
        }));
    }
    path.push(rect.center_top());
    // A rim that is a whole circle has no straight sides between its corners.
    path.dedup_by(|a, b| a.distance(*b) < NEAR);
    let mut length = 0.0;
    let mut walked = Vec::with_capacity(path.len());
    walked.push(0.0);
    walked.extend(path.windows(2).map(|ends| {
        length += ends[0].distance(ends[1]);
        length
    }));
    let at = |distance: f32| {
        let next = walked.partition_point(|&walked| walked < distance).clamp(1, path.len() - 1);
        let (from, to) = (walked[next - 1], walked[next]);
        path[next - 1].lerp(path[next], (distance - from) / (to - from))
    };
    let [dash, gap] = DASH;
    // An even number, so that the bottom has a gap in its middle too.
    let count = 2 * (length / (2.0 * (dash + gap))).round().max(1.0) as usize;
    let step = length / count as f32;
    let half = step * dash / (dash + gap) / 2.0;
    for index in 0..count {
        let middle = (index as f32 + 0.5) * step;
        let (from, to) = (middle - half, middle + half);
        let first = walked.partition_point(|&walked| walked <= from + NEAR);
        let last = walked.partition_point(|&walked| walked < to - NEAR);
        let ends = [at(from), at(to)];
        if first >= last {
            painter.line_segment(ends, stroke);
            continue;
        }
        let mut points = Vec::with_capacity(last - first + 2);
        points.push(ends[0]);
        points.extend_from_slice(&path[first..last]);
        points.push(ends[1]);
        painter.add(Shape::line(points, stroke));
    }
}

/// Fills a rounded rectangle that gets its rim drawn inside it, stopping a pixel inside `rect`.
///
/// The antialiased edge of a fill that reached the rim's outer edge shows as a hairline of the fill's colour outside the
/// rim (a gold line round a gold button). A pixel in, the edge falls under the rim, which is drawn over the fill
/// as the browser draws a border over its element's background.
pub(crate) fn fill(painter: &Painter, rect: Rect, radius: f32, colour: Color32) {
    let inset = 1.0 / painter.ctx().pixels_per_point();
    painter.rect_filled(rect.shrink(inset), (radius - inset).max(0.0), colour);
}

/// Segments of the arc of one rounded corner of a page.
const PAGE_CORNER_STEPS: usize = 8;

/// Fills the part of `rect` that lies inside `page`, a rectangle whose corners are rounded by `radius`, shrunk by one
/// physical pixel as [`fill`] does. A band that runs the whole width of a page, such as a section heading, stays inside
/// the page's rounded corners and inside its outline instead of showing square outside them.
pub(crate) fn fill_within(painter: &Painter, rect: Rect, page: Rect, radius: f32, colour: Color32) {
    let inset = 1.0 / painter.ctx().pixels_per_point();
    let (page, radius) = (page.shrink(inset), (radius - inset).max(0.0));
    let rect = rect.intersect(page);
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let in_corner = (rect.left() < page.left() + radius || rect.right() > page.right() - radius)
        && (rect.top() < page.top() + radius || rect.bottom() > page.bottom() - radius);
    if !in_corner {
        painter.rect_filled(rect, 0.0, colour);
        return;
    }
    let mut outline = Vec::with_capacity(4 * (PAGE_CORNER_STEPS + 1));
    for (corner, start) in [
        (pos2(page.right() - radius, page.top() + radius), -std::f32::consts::FRAC_PI_2),
        (pos2(page.right() - radius, page.bottom() - radius), 0.0),
        (pos2(page.left() + radius, page.bottom() - radius), std::f32::consts::FRAC_PI_2),
        (pos2(page.left() + radius, page.top() + radius), std::f32::consts::PI),
    ] {
        for step in 0..=PAGE_CORNER_STEPS {
            let angle = start + std::f32::consts::FRAC_PI_2 * step as f32 / PAGE_CORNER_STEPS as f32;
            outline.push(corner + vec2(angle.cos(), angle.sin()) * radius);
        }
    }
    let outline = clip_to_rect(outline, rect);
    if outline.len() >= 3 {
        painter.add(Shape::convex_polygon(outline, colour, Stroke::NONE));
    }
}

/// Clips the convex polygon `outline` to `rect`, one side of the rectangle at a time (Sutherland-Hodgman).
fn clip_to_rect(mut outline: Vec<Pos2>, rect: Rect) -> Vec<Pos2> {
    // The axis of a side (0 across, 1 down), where it is, and whether the points kept are the ones above it.
    for (axis, limit, keep_above) in
        [(0, rect.left(), true), (0, rect.right(), false), (1, rect.top(), true), (1, rect.bottom(), false)]
    {
        let inside = |p: Pos2| if keep_above { p[axis] >= limit } else { p[axis] <= limit };
        let crossing = |a: Pos2, b: Pos2| a + (b - a) * ((limit - a[axis]) / (b[axis] - a[axis]));
        let mut next = Vec::with_capacity(outline.len() + 2);
        for (i, &a) in outline.iter().enumerate() {
            let b = outline[(i + 1) % outline.len()];
            match (inside(a), inside(b)) {
                (true, true) => next.push(b),
                (true, false) => next.push(crossing(a, b)),
                (false, true) => {
                    next.push(crossing(a, b));
                    next.push(b);
                }
                (false, false) => {}
            }
        }
        outline = next;
    }
    outline
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn placement_keeps_side_and_clamps_tail() {
        let panel = Rect::from_min_size(Pos2::ZERO, vec2(640.0, 480.0));
        let a = Rect::from_min_size(pos2(5.0, 10.0), vec2(10.0, 10.0));
        let b = place_bubble(panel, vec2(330.0, 100.0), Some(a), None);
        assert_eq!(b.side, BubbleSide::Below);
        assert_eq!(b.tip_x, Some(TAIL_MARGIN));
        let c = place_bubble(panel, vec2(330.0, 150.0), Some(a), Some(BubbleSide::Below));
        assert_eq!(c.side, BubbleSide::Below);
    }
    #[test]
    fn a_bubble_with_nothing_to_point_at_is_centred_and_has_no_tail() {
        let panel = Rect::from_min_size(pos2(10.0, 20.0), vec2(640.0, 480.0));
        let placement = place_bubble(panel, vec2(330.0, 100.0), None, None);
        assert_eq!(placement.rect.center(), panel.center());
        assert_eq!(placement.tip_x, None);
    }
    #[test]
    fn lip_overhangs_each_side() {
        let r = Rect::from_min_size(Pos2::ZERO, vec2(30.0, 20.0));
        let lip = lip_rect(r, false);
        assert_eq!(lip.left(), -0.75);
        assert_eq!(lip.right(), 30.75);
    }
    #[test]
    fn tessellated_lip_covers_control_edges() {
        let ctx = Context::default();
        let control = Rect::from_min_size(pos2(100.0, 100.0), vec2(80.0, 24.0));
        let mut output = ctx.run_ui(Default::default(), |ui| {
            lip(ui.painter(), control, 12.0, false, Color32::RED);
            ui.painter().rect_filled(control, 12.0, Color32::WHITE);
        });
        output.textures_delta.clear();
        let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
        let points: Vec<_> = primitives
            .iter()
            .filter_map(|p| match &p.primitive {
                egui::epaint::Primitive::Mesh(mesh) => Some(mesh),
                _ => None,
            })
            .flat_map(|m| &m.vertices)
            .filter(|v| v.color == Color32::RED)
            .map(|v| v.pos)
            .collect();
        assert!(!points.is_empty());
        let bounds = Rect::from_points(&points);
        assert!((bounds.left() - (control.left() - 0.75)).abs() < 1.1);
        assert!((bounds.right() - (control.right() + 0.75)).abs() < 1.1);
        assert!((bounds.bottom() - (control.bottom() + 3.75)).abs() < 1.1);
    }
}
