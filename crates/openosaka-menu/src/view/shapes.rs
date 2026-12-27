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
/// Places a bubble using the previous frame's anchor, retaining an already chosen side.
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
            tip_x: Some((anchor.center().x - x).max(18.0).min(size.x - 30.0)),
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
/// Draws the crescent tail and its clipped shadow. `tip_x` is relative to the body.
pub(crate) fn bubble_tail(
    painter: &Painter,
    body: Rect,
    tip_x: f32,
    side: BubbleSide,
    fill: Color32,
    rim: Color32,
    shadow: Color32,
) {
    // `y = 0` of the tail is the outer edge of the body's rim, and `body` includes the rim.
    let origin = pos2(body.left() + tip_x - 2.0, if side == BubbleSide::Above { body.bottom() } else { body.top() });
    let sign = if side == BubbleSide::Above { 1.0 } else { -1.0 };
    let bez = |a: Pos2, b: Pos2, c: Pos2, d: Pos2, t: f32| {
        let u = 1.0 - t;
        pos2(
            u * u * u * a.x + 3.0 * u * u * t * b.x + 3.0 * u * t * t * c.x + t * t * t * d.x,
            u * u * u * a.y + 3.0 * u * u * t * b.y + 3.0 * u * t * t * c.y + t * t * t * d.y,
        )
    };
    let mut left = Vec::with_capacity(18);
    let mut right = Vec::with_capacity(18);
    // Each edge starts inside the body on the line its first curve leaves along, so the outline has no kink where it
    // crosses the rim.
    left.push(tail_edge_start(pos2(6.0, 0.0), pos2(6.0, 8.0)));
    right.push(tail_edge_start(pos2(24.0, 0.0), pos2(18.0, 9.0)));
    for i in 0..=16 {
        let t = i as f32 / 16.0;
        left.push(bez(pos2(6.0, 0.0), pos2(6.0, 8.0), pos2(5.0, 14.0), pos2(2.0, 19.0), t));
        right.push(bez(pos2(24.0, 0.0), pos2(18.0, 9.0), pos2(10.0, 15.0), pos2(2.0, 19.0), t));
    }
    let transform = |p: Pos2| origin + vec2(p.x, p.y * sign);
    let draw = |painter: &Painter, shift: Vec2, colour: Color32| {
        let mut mesh = Mesh::default();
        for (&a, &b) in left.iter().zip(&right) {
            mesh.colored_vertex(transform(a) + shift, colour);
            mesh.colored_vertex(transform(b) + shift, colour);
        }
        for i in 0..(left.len() - 1) as u32 {
            let k = i * 2;
            mesh.add_triangle(k, k + 1, k + 2);
            mesh.add_triangle(k + 1, k + 3, k + 2);
        }
        painter.add(Shape::mesh(mesh));
    };
    let clip = if sign > 0.0 {
        Rect::from_min_max(pos2(painter.clip_rect().left(), origin.y), painter.clip_rect().max)
    } else {
        Rect::from_min_max(painter.clip_rect().min, pos2(painter.clip_rect().right(), origin.y))
    };
    draw(&painter.with_clip_rect(clip), vec2(tokens::SHADOW_FLOAT, tokens::SHADOW_FLOAT), shadow);
    draw(painter, Vec2::ZERO, fill);
    // The outline stops at the inner edge of the rim, where the body's own outline continues it.
    let inner = tokens::STROKE_RIM;
    let inside_rim = Rect::from_min_max(
        if sign > 0.0 { pos2(clip.left(), origin.y - inner) } else { clip.min },
        if sign > 0.0 { clip.max } else { pos2(clip.right(), origin.y + inner) },
    );
    for edge in [&left, &right] {
        let points = edge.iter().copied().map(transform).collect();
        painter.with_clip_rect(inside_rim).add(PathShape::line(points, Stroke::new(tokens::STROKE_RIM, rim)));
    }
    // `stroke-linejoin: round` where the two edges meet.
    painter.circle_filled(transform(pos2(2.0, 19.0)), tokens::STROKE_RIM / 2.0, rim);
    // Where each tail edge leaves the body's rim the two outlines would meet in a sharp notch on the outside and in a
    // sharp corner on the inside; a fillet on each makes the rim flow into the edge.
    let half = tokens::STROKE_RIM / 2.0;
    for (start, control, away) in [(pos2(24.0, 0.0), pos2(18.0, 9.0), 1.0), (pos2(6.0, 0.0), pos2(6.0, 8.0), -1.0)] {
        // A fillet also covers the soft pixels along the outline's edge, which its straight side would leave half
        // covered: a thin dark seam beside the outline outside, a thin red line inside.
        let extra = FEATHER_PIXELS / painter.pixels_per_point();
        for (offset, rim_y, colour, painter) in
            [(half, 0.0, rim, painter.clone()), (-half, -inner, fill, painter.with_clip_rect(inside_rim))]
        {
            let mut mesh = Mesh::default();
            for point in tail_fillet(start, control, away, offset, rim_y, extra) {
                mesh.colored_vertex(transform(point), colour);
            }
            for i in 1..(mesh.vertices.len() as u32 - 1) {
                mesh.add_triangle(0, i, i + 1);
            }
            painter.add(Shape::mesh(mesh));
        }
    }
}
/// The point of a tail edge that leaves `start` towards `control`, extended backwards to a line inside the body.
fn tail_edge_start(start: Pos2, control: Pos2) -> Pos2 {
    start + (control - start) * (TAIL_EDGE_TOP / (control.y - start.y))
}
/// Height, above the outer edge of the rim, where a tail edge starts: the body's padding is deeper than the rim.
const TAIL_EDGE_TOP: f32 = -4.0;
/// Distance along each outline from the notch to where a tail fillet leaves it.
const TAIL_FILLET_REACH: f32 = 7.0;
/// Points of the fillet between an edge of the body's rim (the line `y = rim_y`) and an edge of the tail outline, as a
/// fan from the corner where they meet: the tail outline leaves `start` towards `control`, and `offset` moves its edge
/// away from the tail's middle (positive) or towards it (negative). The fan covers the corner up to an arc tangent to
/// both edges. `away` is `1.0` for the edge on the right of the tail, `-1.0` for the one on the left. `extra` widens the
/// fan by a strip of that width along the tail edge, towards the middle of the tail.
fn tail_fillet(start: Pos2, control: Pos2, away: f32, offset: f32, rim_y: f32, extra: f32) -> Vec<Pos2> {
    let along_tail = (control - start).normalized();
    let edge = start + vec2(along_tail.y, -along_tail.x) * (away * offset);
    let corner = edge + along_tail * ((rim_y - edge.y) / along_tail.y);
    let along_rim = vec2(away, 0.0);
    let half_angle = along_rim.dot(along_tail).clamp(-1.0, 1.0).acos() / 2.0;
    let radius = TAIL_FILLET_REACH * half_angle.tan();
    let centre = corner + (along_rim + along_tail).normalized() * (radius / half_angle.sin());
    let (from, to) =
        (corner + along_rim * TAIL_FILLET_REACH - centre, corner + along_tail * TAIL_FILLET_REACH - centre);
    let (a0, a1) = (from.y.atan2(from.x), to.y.atan2(to.x));
    let mut sweep = a1 - a0;
    if sweep > std::f32::consts::PI {
        sweep -= std::f32::consts::TAU;
    } else if sweep < -std::f32::consts::PI {
        sweep += std::f32::consts::TAU;
    }
    let mut points = vec![corner];
    for step in 0..=FILLET_STEPS {
        let angle = a0 + sweep * step as f32 / FILLET_STEPS as f32;
        points.push(centre + vec2(angle.cos(), angle.sin()) * radius);
    }
    if extra > 0.0 {
        // A strip of this width along the outline's edge, towards the middle of the tail, from the end of the arc back
        // to the corner.
        let towards_middle = -vec2(along_tail.y, -along_tail.x) * away;
        let end = corner + along_tail * TAIL_FILLET_REACH;
        points.extend([end + towards_middle * extra, corner + towards_middle * extra]);
    }
    points
}
/// Width, in physical pixels, of the soft edge a stroke has beyond its geometry.
const FEATHER_PIXELS: f32 = 1.5;
/// Segments of a tail fillet's arc.
const FILLET_STEPS: usize = 8;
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

/// Draws a dashed rounded rectangle inside its bounds.
pub(crate) fn dashed_rim(painter: &Painter, rect: Rect, radius: f32, stroke: Stroke) {
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let centers = [
        pos2(rect.right() - r, rect.top() + r),
        pos2(rect.right() - r, rect.bottom() - r),
        pos2(rect.left() + r, rect.bottom() - r),
        pos2(rect.left() + r, rect.top() + r),
    ];
    let mut path = Vec::with_capacity(21);
    for (corner, center) in centers.into_iter().enumerate() {
        for step in 0..=4 {
            let angle = (-90.0 + corner as f32 * 90.0 + step as f32 * 22.5).to_radians();
            path.push(center + vec2(angle.cos(), angle.sin()) * (r - stroke.width / 2.0).max(0.0));
        }
    }
    path.push(path[0]);
    painter.extend(Shape::dashed_line(&path, stroke, 4.0, 3.0));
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
        assert_eq!(b.tip_x, Some(18.0));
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
    #[test]
    fn bubble_placements_tessellate_on_both_sides_and_at_right_edge() {
        let panel = Rect::from_min_size(Pos2::ZERO, vec2(640.0, 480.0));
        for (anchor, expected) in [
            (Rect::from_min_size(pos2(200.0, 250.0), vec2(20.0, 20.0)), BubbleSide::Above),
            (Rect::from_min_size(pos2(200.0, 20.0), vec2(20.0, 20.0)), BubbleSide::Below),
            (Rect::from_min_size(pos2(620.0, 250.0), vec2(20.0, 20.0)), BubbleSide::Above),
        ] {
            let placement = place_bubble(panel, vec2(330.0, 100.0), Some(anchor), None);
            assert_eq!(placement.side, expected);
            assert!(placement.rect.right() <= panel.right() - 8.0);
            let ctx = Context::default();
            let mut output = ctx.run_ui(Default::default(), |ui| {
                bubble_tail(
                    ui.painter(),
                    placement.rect,
                    placement.tip_x.expect("anchored bubbles have a tail"),
                    placement.side,
                    Color32::WHITE,
                    Color32::BLACK,
                    Color32::GRAY,
                );
            });
            output.textures_delta.clear();
            let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
            assert!(
                primitives
                    .iter()
                    .any(|p| matches!(&p.primitive, egui::epaint::Primitive::Mesh(m) if !m.indices.is_empty()))
            );
        }
    }
}
