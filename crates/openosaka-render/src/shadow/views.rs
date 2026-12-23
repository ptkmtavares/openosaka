//! Views of the light fitted to groups of moving shadow casters.
//!
//! Each group of casters near each other gets a view that frames only its sphere, so Osaka's shadow keeps fine texels
//! even while an item she left across the room moves as well.

use super::casters::Triangles;

/// Texels along the square depth texture the views share.
pub(crate) const VIEW_ATLAS: u32 = 1024;
/// The first views of a frame, which the actor's group and the widest other groups take, get tiles of this many texels
/// along a side, one beside the other along the top of the atlas. A thin limb of Osaka is a few texels wide in a tile
/// that frames her whole body, so her tile is the one that needs the texels.
pub(crate) const LARGE_VIEWS: u32 = 2;
pub(crate) const LARGE_TILE: u32 = VIEW_ATLAS / LARGE_VIEWS;
/// The other views get tiles of this many texels, in rows below the large ones.
pub(crate) const SMALL_TILE: u32 = 256;
pub(crate) const SMALL_COLUMNS: u32 = VIEW_ATLAS / SMALL_TILE;
const SMALL_ROWS: u32 = (VIEW_ATLAS - LARGE_TILE) / SMALL_TILE;
/// The views the moving casters are drawn into. Groups beyond them merge, the closest first: a room full of animated
/// items, each in a corner of its own, still leaves Osaka a view of her own.
pub(crate) const MAX_VIEWS: usize = (LARGE_VIEWS + SMALL_COLUMNS * SMALL_ROWS) as usize;

/// Where view `index` lies in the atlas: the texel of its corner and the texels along its side.
pub(crate) fn view_tile(index: u32) -> (u32, u32, u32) {
    if index < LARGE_VIEWS {
        return (index * LARGE_TILE, 0, LARGE_TILE);
    }
    let slot = index - LARGE_VIEWS;
    (slot % SMALL_COLUMNS * SMALL_TILE, LARGE_TILE + slot / SMALL_COLUMNS * SMALL_TILE, SMALL_TILE)
}

/// The widest half-angle tangent of a view, for a light inside or beside its casters' sphere; a caster outside that
/// cone casts no shadow. Source: tuned, with no original counterpart. A sphere of radius `r` seen from a distance `d`
/// has the tangent `r / sqrt(d * d - r * r)`, which stays under 4 from `d = 1.031 * r` outwards, so only a light
/// almost inside its casters reaches the limit.
const MAX_VIEW_TAN: f32 = 4.0;
/// Casters whose spheres come within this distance of each other, in room units, share a view. Source: tuned by eye on
/// debug captures of the base room, so the parts of one item, or of Osaka, share a view; with no original
/// counterpart. `casters_far_apart_get_views_of_their_own_and_close_ones_share_one` pins the two sides.
const MERGE_GAP: f32 = 24.0;
/// A view frames a sphere whose radius is the next power of this step above its casters' sphere, so a view is at most a
/// quarter wider than its casters need and holds still until they grow by that much. Source: tuned, pinned by
/// `a_settled_view_holds_still_while_its_casters_shift_slightly_and_still_holds_them`.
const RADIUS_STEP: f32 = 1.25;
/// The centre of a view moves on a grid of this many cells per radius, so a caster animating in place keeps its view.
/// Source: tuned; a cell is eight texels of a large tile and four of a small one.
const CENTRE_CELLS: f32 = 32.0;
/// The part of a view's radius its casters may fill, which leaves room for the centre's move to the grid. Source:
/// half a cell of [`CENTRE_CELLS`] is 1.6% of the radius, and the 5% left over is three times that.
const FILL: f32 = 0.95;

/// The rectangle of a view that its casters fill has its edges on a grid of this many cells from the view's centre to
/// its edge, so it holds still while they animate in place. Source: tuned on debug captures of Osaka, whose body fills
/// less than half the side of the square around her sphere; a cell is 32 texels of a large tile before the crop.
const CROP_CELLS: f32 = 8.0;

/// The low and high corners of a box around casters, in the world.
type Bounds = [[f32; 3]; 2];

/// One view of the frame.
#[derive(Clone, Copy, Default)]
pub(crate) struct View {
    /// A sphere around the view's casters.
    pub(crate) bounds: [f32; 4],
    /// Rows from a world position to the view (see [`caster_view`] and [`crop_view`]).
    pub(crate) rows: [[f32; 4]; 3],
    /// How the view stores depth and how large its texels are (see [`fit_view`]).
    pub(crate) fit: [f32; 4],
}

/// A run of moving caster vertices, as the frame uploads them, and the view it is drawn into.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct ViewDraw {
    pub(crate) view: u32,
    pub(crate) first: u32,
    pub(crate) count: u32,
}

#[derive(Clone, Copy)]
struct Group {
    sphere: [f32; 4],
    /// Whether it holds the actor's parts. They only merge with each other, so her large tile is spent on her alone.
    actor: bool,
}

/// The frame's views and the draws into them, with their scratch reused from frame to frame.
pub(crate) struct CasterViews {
    groups: Vec<Group>,
    /// Per span of the frame's triangles, the group it belongs to.
    group_of: Vec<usize>,
    /// Per span of the frame's triangles, the box around it.
    boxes: Vec<Bounds>,
    views: [View; MAX_VIEWS],
    count: usize,
    draws: Vec<ViewDraw>,
}

impl CasterViews {
    /// The views of the frame.
    pub(crate) fn active(&self) -> &[View] {
        &self.views[..self.count]
    }

    /// All the view slots, the ones past [`Self::active`] empty.
    pub(crate) fn slots(&self) -> &[View; MAX_VIEWS] {
        &self.views
    }

    /// The runs of moving caster vertices and the views they are drawn into.
    pub(crate) fn draws(&self) -> &[ViewDraw] {
        &self.draws
    }

    pub(crate) fn new() -> Self {
        Self {
            groups: Vec::new(),
            group_of: Vec::new(),
            boxes: Vec::new(),
            views: [View::default(); MAX_VIEWS],
            count: 0,
            draws: Vec::new(),
        }
    }

    /// Groups the moving casters of `triangles` and fits a view from `light` to each group.
    pub(crate) fn update(&mut self, light: [f32; 3], triangles: &Triangles) {
        self.groups.clear();
        self.group_of.clear();
        self.boxes.clear();
        self.draws.clear();
        for span in &triangles.spans {
            let vertices = if span.moved { &triangles.moved } else { &triangles.moving };
            let bounds = caster_bounds(vertices.get(span.start as usize..span.end as usize).unwrap_or_default());
            self.group_of.push(self.groups.len());
            self.groups.push(Group { sphere: around(&bounds), actor: span.actor });
            self.boxes.push(bounds);
        }
        while let Some((a, b)) = self.touching() {
            self.merge(a, b);
        }
        while self.groups.len() > MAX_VIEWS {
            let (a, b) = self.tightest();
            self.merge(a, b);
        }
        self.count = self.groups.len();
        self.largest_first();
        for (index, (view, group)) in self.views.iter_mut().zip(&self.groups).enumerate() {
            let bounds = settle(group.sphere);
            let texels = view_tile(index as u32).2 as f32;
            let boxes = self.boxes.iter().zip(&self.group_of).filter(|(_, group)| **group == index);
            let rows = crop_view(caster_view(light, bounds, texels), boxes.map(|(bounds, _)| bounds), texels);
            *view = View { bounds, rows, fit: fit_view(&rows, bounds, texels) };
        }
        let moved_base = triangles.moving.len() as u32;
        for (span, &group) in triangles.spans.iter().zip(&self.group_of) {
            let first = span.start + if span.moved { moved_base } else { 0 };
            let count = span.end - span.start;
            let view = group as u32;
            match self.draws.last_mut() {
                Some(last) if last.view == view && last.first + last.count == first => last.count += count,
                _ => self.draws.push(ViewDraw { view, first, count }),
            }
        }
    }

    /// Orders the groups so the actor's comes first and the widest others follow, which are the views with the large
    /// tiles. The width is the settled radius, which holds still while the casters move a little, so the tiles do not
    /// trade places from frame to frame.
    fn largest_first(&mut self) {
        let rank = |group: &Group| (group.actor, settle(group.sphere)[3]);
        for first in 0..self.groups.len() {
            let mut best = first;
            for next in first + 1..self.groups.len() {
                if rank(&self.groups[next]) > rank(&self.groups[best]) {
                    best = next;
                }
            }
            if best != first {
                self.groups.swap(first, best);
                for group in &mut self.group_of {
                    if *group == first {
                        *group = best;
                    } else if *group == best {
                        *group = first;
                    }
                }
            }
        }
    }

    /// Two groups, both the actor's or neither, whose spheres come within [`MERGE_GAP`], the first index lower.
    fn touching(&self) -> Option<(usize, usize)> {
        for (a, first) in self.groups.iter().enumerate() {
            for (b, second) in self.groups.iter().enumerate().skip(a + 1) {
                if first.actor == second.actor
                    && distance(first.sphere, second.sphere) <= first.sphere[3] + second.sphere[3] + MERGE_GAP
                {
                    return Some((a, b));
                }
            }
        }
        None
    }

    /// The two groups that are not the actor's whose merged sphere is smallest: an item merged into her view would widen
    /// it and coarsen the shadows on her. Needs two groups that are not hers, which more groups than [`MAX_VIEWS`]
    /// always leave.
    fn tightest(&self) -> (usize, usize) {
        let mut best = (f32::INFINITY, 0, 1);
        for (a, first) in self.groups.iter().enumerate().filter(|(_, group)| !group.actor) {
            for (b, second) in self.groups.iter().enumerate().skip(a + 1).filter(|(_, group)| !group.actor) {
                let radius = enclose(first.sphere, second.sphere)[3];
                if radius < best.0 {
                    best = (radius, a, b);
                }
            }
        }
        (best.1, best.2)
    }

    /// Merges group `b` into group `a`, with `a < b`.
    fn merge(&mut self, a: usize, b: usize) {
        let (first, second) = (self.groups[a], self.groups[b]);
        self.groups[a] = Group { sphere: enclose(first.sphere, second.sphere), actor: first.actor || second.actor };
        let last = self.groups.len() - 1;
        self.groups.swap_remove(b);
        for group in &mut self.group_of {
            if *group == b {
                *group = a;
            } else if *group == last {
                *group = b;
            }
        }
    }
}

/// The box around `vertices`.
fn caster_bounds(vertices: &[[f32; 4]]) -> Bounds {
    let Some(&[x, y, z, _]) = vertices.first() else { return Bounds::default() };
    let [mut lo, mut hi] = [[x, y, z]; 2];
    for p in vertices {
        for axis in 0..3 {
            lo[axis] = lo[axis].min(p[axis]);
            hi[axis] = hi[axis].max(p[axis]);
        }
    }
    [lo, hi]
}

/// The sphere around a box; the scene can skip a view when the light ray misses it.
fn around([lo, hi]: &Bounds) -> [f32; 4] {
    let half: [f32; 3] = std::array::from_fn(|axis| (hi[axis] - lo[axis]) * 0.5);
    let radius = half.iter().map(|n| n * n).sum::<f32>().sqrt();
    [lo[0] + half[0], lo[1] + half[1], lo[2] + half[2], radius]
}

fn distance(a: [f32; 4], b: [f32; 4]) -> f32 {
    (0..3).map(|axis| (b[axis] - a[axis]).powi(2)).sum::<f32>().sqrt()
}

/// The smallest sphere around spheres `a` and `b`.
fn enclose(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let d = distance(a, b);
    if d + b[3] <= a[3] {
        return a;
    }
    if d + a[3] <= b[3] {
        return b;
    }
    let radius = (d + a[3] + b[3]) * 0.5;
    let t = (radius - a[3]) / d;
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t, radius]
}

/// The sphere a view frames for casters in `sphere`: a radius on the steps of [`RADIUS_STEP`] and a centre on the grid
/// of [`CENTRE_CELLS`], both of which hold still while the casters move a little inside it.
fn settle(sphere: [f32; 4]) -> [f32; 4] {
    let needed = sphere[3].max(1.0) / FILL;
    let radius = RADIUS_STEP.powf((needed.ln() / RADIUS_STEP.ln()).ceil());
    let cell = radius / CENTRE_CELLS;
    [(sphere[0] / cell).round() * cell, (sphere[1] / cell).round() * cell, (sphere[2] / cell).round() * cell, radius]
}

/// Rows taking a world position to `(x, y, depth)` in the view of `sphere` from `light`: `x` and `y` reach one at the
/// view's edges and `depth` is the distance along its axis. A margin of four of the view's `texels` keeps the filter's
/// taps on the casters.
pub(crate) fn caster_view(light: [f32; 3], sphere: [f32; 4], texels: f32) -> [[f32; 4]; 3] {
    let d: [f32; 3] = std::array::from_fn(|axis| sphere[axis] - light[axis]);
    let distance = d.iter().map(|value| value * value).sum::<f32>().sqrt();
    let forward = if distance > f32::EPSILON { d.map(|value| value / distance) } else { [0.0, -1.0, 0.0] };
    let radius = sphere[3];
    let tan = if distance > radius {
        (radius / (distance * distance - radius * radius).sqrt()).min(MAX_VIEW_TAN)
    } else {
        MAX_VIEW_TAN
    };
    let scale = 1.0 / (tan * (1.0 + 4.0 / texels));
    let helper = if forward[1].abs() > 0.9 { [0.0, 0.0, 1.0] } else { [0.0, 1.0, 0.0] };
    let right = normalize(cross(helper, forward));
    let up = cross(forward, right);
    let row = |axis: [f32; 3], scale: f32| {
        let v = axis.map(|value| value * scale);
        [v[0], v[1], v[2], -(v[0] * light[0] + v[1] * light[1] + v[2] * light[2])]
    };
    [row(right, scale), row(up, scale), row(forward, 1.0)]
}

/// `rows` of a view cropped to the rectangle that `boxes` fill in it, so a tall or flat caster does not spend the tile's
/// `texels` on the empty rest of its sphere. The edges lie on the grid of [`CROP_CELLS`], with the margin of
/// [`caster_view`]. A box that reaches the light keeps the whole view.
fn crop_view<'a>(rows: [[f32; 4]; 3], boxes: impl Iterator<Item = &'a Bounds>, texels: f32) -> [[f32; 4]; 3] {
    let [mut low, mut high] = [[f32::MAX; 2], [f32::MIN; 2]];
    for bounds in boxes {
        for corner in 0..8 {
            let p: [f32; 3] = std::array::from_fn(|axis| bounds[(corner >> axis) & 1][axis]);
            let [x, y, depth] = rows.map(|row| row[0] * p[0] + row[1] * p[1] + row[2] * p[2] + row[3]);
            if depth <= 1.0 {
                return rows;
            }
            for (axis, at) in [x / depth, y / depth].into_iter().enumerate() {
                low[axis] = low[axis].min(at);
                high[axis] = high[axis].max(at);
            }
        }
    }
    let [x, y, along] = rows;
    let crop = |row: [f32; 4], axis: usize| {
        let from = ((low[axis] * CROP_CELLS).floor() / CROP_CELLS).clamp(-1.0, 1.0);
        let to = ((high[axis] * CROP_CELLS).ceil() / CROP_CELLS).clamp(-1.0, 1.0);
        if from >= to {
            return row;
        }
        let (centre, scale) = (0.5 * (from + to), 2.0 / ((to - from) * (1.0 + 4.0 / texels)));
        std::array::from_fn(|lane| (row[lane] - centre * along[lane]) * scale)
    };
    [crop(x, 0), crop(y, 1), along]
}

/// The nearest depth a view stores when the light is inside its casters' sphere, in room units.
const MIN_NEAR: f32 = 1.0;

/// `[a, b, texel, 0]` for a view of `sphere` with these `rows`. The map stores `a + b / depth`, one at the near side of
/// the sphere and zero at the far side, which the rasterizer interpolates without a fragment shader and which sixteen
/// bits resolve finely over so short a range. `texel` is the size in room units of one of the tile's `texels` per unit
/// of depth, on the axis with the larger ones.
fn fit_view(rows: &[[f32; 4]; 3], sphere: [f32; 4], texels: f32) -> [f32; 4] {
    let [x, y, along] = rows;
    let dot = |a: &[f32; 4], b: &[f32; 4]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let centre = dot(along, &sphere) + along[3];
    let near = (centre - sphere[3]).max(MIN_NEAR);
    let far = centre + sphere[3];
    let slope = far / (far - near);
    // What a row turns by per unit across the view: a cropped row also leans along the view's axis.
    let across = |row: &[f32; 4]| (dot(row, row) - dot(row, along).powi(2)).sqrt();
    [1.0 - slope, near * slope, 2.0 / (texels * across(x).min(across(y))), 0.0]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let length = v.iter().map(|value| value * value).sum::<f32>().sqrt();
    v.map(|value| value / length)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shadow::casters::Span;

    /// Where `rows` put `p`: its view coordinates, which reach one at the view's edges, and its depth.
    fn project(rows: &[[f32; 4]; 3], p: [f32; 3]) -> [f32; 3] {
        let [x, y, depth] = rows.map(|row| row[0] * p[0] + row[1] * p[1] + row[2] * p[2] + row[3]);
        [x / depth, y / depth, depth]
    }

    #[test]
    fn a_caster_view_frames_its_whole_sphere_and_little_more() {
        let check = |light: [f32; 3], sphere: [f32; 4]| {
            let rows = caster_view(light, sphere, SMALL_TILE as f32);
            let center = project(&rows, [sphere[0], sphere[1], sphere[2]]);
            assert!(center[0].abs() < 1e-5 && center[1].abs() < 1e-5, "{light:?} {sphere:?}: centre at {center:?}");
            // The sphere's silhouette from the light, on every side: inside the view, and close to its edge.
            let mut widest = 0.0f32;
            for step in 0..64 {
                let angle = step as f32 * std::f32::consts::TAU / 64.0;
                for along in [-1.0f32, 0.0, 1.0] {
                    let offset = [angle.cos(), angle.sin() * 0.6, angle.sin() * 0.8 * along];
                    let length = offset.iter().map(|v| v * v).sum::<f32>().sqrt();
                    let p: [f32; 3] = std::array::from_fn(|axis| sphere[axis] + offset[axis] / length * sphere[3]);
                    let [x, y, depth] = project(&rows, p);
                    assert!(depth > 0.0 && x.abs() <= 1.0 && y.abs() <= 1.0, "{light:?} {sphere:?}: {p:?} at {x} {y}");
                    widest = widest.max(x.abs()).max(y.abs());
                }
            }
            assert!(widest > 0.9, "{light:?} {sphere:?}: the sphere fills only {widest} of the view");
        };
        check([0.0, 300.0, 0.0], [0.0, 40.0, 0.0, 50.0]);
        check([0.0, 300.0, 0.0], [120.0, 60.0, -80.0, 60.0]);
        check([10.0, 20.0, 30.0], [10.0, 20.0, 130.0, 30.0]);
    }

    #[test]
    fn a_cropped_view_holds_its_casters_with_finer_texels_than_their_sphere() {
        let light = [0.0, 300.0, 0.0];
        let check = |name: &str, boxes: &[Bounds], finer: [f32; 2]| {
            let sphere = boxes.iter().map(around).reduce(enclose).map(settle).unwrap();
            let whole = caster_view(light, sphere, LARGE_TILE as f32);
            let cropped = crop_view(whole, boxes.iter(), LARGE_TILE as f32);
            for bounds in boxes {
                for corner in 0..8 {
                    let p = std::array::from_fn(|axis| bounds[(corner >> axis) & 1][axis]);
                    let [x, y, _] = project(&cropped, p);
                    assert!(x.abs() < 1.0 && y.abs() < 1.0, "{name}: {p:?} at {x} {y}");
                }
            }
            // How much farther apart two points at one depth land than in the whole view.
            for (axis, finer) in finer.into_iter().enumerate() {
                let step = |rows: &[[f32; 4]; 3]| {
                    let centre = [sphere[0], sphere[1], sphere[2]];
                    let across = std::array::from_fn(|lane| centre[lane] + whole[axis][lane]);
                    project(rows, across)[axis] - project(rows, centre)[axis]
                };
                let gain = step(&cropped) / step(&whole);
                assert!(gain >= finer, "{name}: axis {axis} is {gain} times as fine");
            }
        };
        check("standing under the light", &[[[-20.0, 0.0, -10.0], [20.0, 110.0, 10.0]]], [1.5, 2.0]);
        check("lying to one side", &[[[100.0, 0.0, 40.0], [210.0, 20.0, 70.0]]], [1.0, 1.2]);
        check("two parts", &[[[0.0; 3], [10.0, 90.0, 10.0]], [[10.0, 40.0, 0.0], [40.0, 50.0, 10.0]]], [1.0, 1.4]);
    }

    #[test]
    fn a_view_stores_depths_from_one_at_the_near_side_of_its_casters_to_zero_behind_them() {
        let check = |light: [f32; 3], sphere: [f32; 4], near: f32, far: f32| {
            let rows = caster_view(light, sphere, SMALL_TILE as f32);
            let [a, b, texel, _] = fit_view(&rows, sphere, SMALL_TILE as f32);
            let stored = |depth: f32| a + b / depth;
            assert!((stored(near) - 1.0).abs() < 1e-4 && stored(far).abs() < 1e-4, "{light:?} {sphere:?}: {a} {b}");
            // Two points a texel apart land a texel apart.
            let step = texel * sphere[2].hypot(light[1] - sphere[1]);
            let centre = [sphere[0], sphere[1], sphere[2]];
            let right = normalize([rows[0][0], rows[0][1], rows[0][2]]);
            let beside = std::array::from_fn(|axis| centre[axis] + right[axis] * step);
            let moved = project(&rows, beside)[0] - project(&rows, centre)[0];
            assert!((moved * SMALL_TILE as f32 * 0.5 - 1.0).abs() < 1e-2, "{light:?} {sphere:?}: {moved}");
        };
        check([0.0, 300.0, 0.0], [0.0, 50.0, 0.0, 60.0], 190.0, 310.0);
        check([0.0, 300.0, 0.0], [0.0, 0.0, 400.0, 50.0], 450.0, 550.0);
        check([0.0, 300.0, 0.0], [0.0, 290.0, 0.0, 50.0], 1.0, 60.0);
    }

    #[test]
    fn a_box_beside_the_light_keeps_the_whole_view() {
        let bounds = [[-40.0, 250.0, -40.0], [40.0, 320.0, 40.0]];
        let whole = caster_view([0.0, 300.0, 0.0], settle(around(&bounds)), LARGE_TILE as f32);
        assert_eq!(crop_view(whole, [bounds].iter(), LARGE_TILE as f32), whole);
    }

    #[test]
    fn a_light_inside_its_casters_widens_the_view_to_its_limit_instead_of_failing() {
        let rows = caster_view([0.0, 0.0, 0.0], [5.0, 0.0, 0.0, 50.0], SMALL_TILE as f32);
        assert!(rows.iter().flatten().all(|value| value.is_finite()));
        let [x, _, depth] = project(&rows, [100.0, 300.0, 0.0]);
        assert!(depth > 0.0 && x.abs() <= 1.0);
    }

    #[test]
    fn a_settled_view_holds_still_while_its_casters_shift_slightly_and_still_holds_them() {
        let caster = [12.3, 40.7, -8.1, 50.0];
        let settled = settle(caster);
        let shifted = settle([12.5, 40.6, -8.0, 50.4]);
        assert_eq!(settled, shifted);
        assert!(distance(settled, caster) + caster[3] <= settled[3], "{settled:?} misses {caster:?}");
    }

    /// The views of casters drawn as one tetrahedron-sized triangle around each of `centres`, the moved ones after
    /// the deforming ones as the frame uploads them.
    fn views(centres: &[([f32; 3], bool)]) -> CasterViews {
        let mut triangles = Triangles {
            rigid: Vec::new(),
            decals: Vec::new(),
            resting: Vec::new(),
            moving: Vec::new(),
            moved: Vec::new(),
            spans: Vec::new(),
        };
        for &(c, moved) in centres {
            let target = if moved { &mut triangles.moved } else { &mut triangles.moving };
            let start = target.len() as u32;
            target.extend([
                [c[0] - 10.0, c[1], c[2], 1.0],
                [c[0] + 10.0, c[1], c[2], 1.0],
                [c[0], c[1] + 20.0, c[2], 1.0],
            ]);
            triangles.spans.push(Span { moved, actor: false, start, end: start + 3 });
        }
        let mut views = CasterViews::new();
        views.update([0.0, 300.0, 0.0], &triangles);
        views
    }

    #[test]
    fn casters_far_apart_get_views_of_their_own_and_close_ones_share_one() {
        let osaka = ([0.0, 0.0, 0.0], false);
        let clothes = ([15.0, 10.0, 0.0], false);
        let far_item = ([250.0, 0.0, 0.0], false);
        let views = views(&[osaka, far_item, clothes]);
        assert_eq!(views.count, 2);
        assert_eq!(
            views.draws,
            [
                ViewDraw { view: 0, first: 0, count: 3 },
                ViewDraw { view: 1, first: 3, count: 3 },
                ViewDraw { view: 0, first: 6, count: 3 }
            ]
        );
        assert!(views.views[0].bounds[3] < 60.0, "{:?}", views.views[0].bounds);
    }

    #[test]
    fn the_actors_parts_keep_a_view_apart_from_items_beside_them() {
        let mut triangles = Triangles {
            rigid: Vec::new(),
            decals: Vec::new(),
            resting: Vec::new(),
            moving: Vec::new(),
            moved: Vec::new(),
            spans: Vec::new(),
        };
        for (i, actor) in [true, false, true].into_iter().enumerate() {
            let start = triangles.moving.len() as u32;
            let x = i as f32 * 3.0;
            triangles.moving.extend([[x, 0.0, 0.0, 1.0], [x + 10.0, 0.0, 0.0, 1.0], [x, 20.0, 0.0, 1.0]]);
            triangles.spans.push(Span { moved: false, actor, start, end: start + 3 });
        }
        let mut views = CasterViews::new();
        views.update([0.0, 300.0, 0.0], &triangles);
        assert_eq!(views.count, 2);
        assert_eq!(views.group_of, [0, 1, 0], "her two parts, and the item between them apart");
    }

    #[test]
    fn the_tiles_of_the_views_fill_the_atlas_without_overlapping() {
        let tiles: Vec<_> = (0..MAX_VIEWS as u32).map(view_tile).collect();
        for (i, a) in tiles.iter().enumerate() {
            assert!(a.0 + a.2 <= VIEW_ATLAS && a.1 + a.2 <= VIEW_ATLAS, "{a:?} leaves the atlas");
            for b in &tiles[i + 1..] {
                let apart = a.0 + a.2 <= b.0 || b.0 + b.2 <= a.0 || a.1 + a.2 <= b.1 || b.1 + b.2 <= a.1;
                assert!(apart, "{a:?} overlaps {b:?}");
            }
        }
        assert_eq!(tiles.iter().map(|tile| tile.2 * tile.2).sum::<u32>(), VIEW_ATLAS * VIEW_ATLAS);
    }

    #[test]
    fn the_actors_group_takes_the_first_tile_even_when_a_wider_item_moves() {
        let mut triangles = Triangles {
            rigid: Vec::new(),
            decals: Vec::new(),
            resting: Vec::new(),
            moving: Vec::new(),
            moved: Vec::new(),
            spans: Vec::new(),
        };
        // A wide item first, far from the actor, then the actor's narrow group.
        for (x, width, actor) in [(300.0, 80.0, false), (0.0, 10.0, true)] {
            let start = triangles.moving.len() as u32;
            triangles.moving.extend([[x, 0.0, 0.0, 1.0], [x + width, 0.0, 0.0, 1.0], [x, 20.0, 0.0, 1.0]]);
            triangles.spans.push(Span { moved: false, actor, start, end: start + 3 });
        }
        let mut views = CasterViews::new();
        views.update([0.0, 300.0, 0.0], &triangles);
        assert_eq!(views.count, 2);
        assert!(views.views[0].bounds[3] < views.views[1].bounds[3]);
        // The actor's triangles, uploaded second, are drawn into view 0.
        assert_eq!(views.draws, [ViewDraw { view: 1, first: 0, count: 3 }, ViewDraw { view: 0, first: 3, count: 3 }]);
    }

    #[test]
    fn all_of_the_actors_parts_share_one_view_whether_they_deform_or_not() {
        let mut triangles = Triangles {
            rigid: Vec::new(),
            decals: Vec::new(),
            resting: Vec::new(),
            moving: Vec::new(),
            moved: Vec::new(),
            spans: Vec::new(),
        };
        // Her skinned body and a rigid part of hers beside it, then an item well away.
        for (x, moved, actor) in [(0.0, false, true), (6.0, true, true), (300.0, true, false)] {
            let target = if moved { &mut triangles.moved } else { &mut triangles.moving };
            let start = target.len() as u32;
            target.extend([[x, 0.0, 0.0, 1.0], [x + 10.0, 0.0, 0.0, 1.0], [x, 20.0, 0.0, 1.0]]);
            triangles.spans.push(Span { moved, actor, start, end: start + 3 });
        }
        let mut views = CasterViews::new();
        views.update([0.0, 300.0, 0.0], &triangles);
        assert_eq!(views.count, 2);
        assert_eq!(views.group_of, [0, 0, 1]);
    }

    #[test]
    fn running_out_of_views_never_merges_an_item_into_the_actors_view() {
        let mut triangles = Triangles {
            rigid: Vec::new(),
            decals: Vec::new(),
            resting: Vec::new(),
            moving: Vec::new(),
            moved: Vec::new(),
            spans: Vec::new(),
        };
        // The actor's group first, then more far-apart items than the views leave for them.
        for i in 0..MAX_VIEWS + 3 {
            let x = i as f32 * 100.0;
            let start = triangles.moving.len() as u32;
            triangles.moving.extend([[x, 0.0, 0.0, 1.0], [x + 10.0, 0.0, 0.0, 1.0], [x, 20.0, 0.0, 1.0]]);
            triangles.spans.push(Span { moved: false, actor: i == 0, start, end: start + 3 });
        }
        let mut views = CasterViews::new();
        views.update([0.0, 300.0, 0.0], &triangles);
        assert_eq!(views.count, MAX_VIEWS);
        let actor_triangles: u32 = views.draws.iter().filter(|draw| draw.view == 0).map(|draw| draw.count).sum();
        assert_eq!(actor_triangles, 3, "only her own span is drawn into her view");
    }

    #[test]
    fn every_caster_is_drawn_once_when_there_are_more_groups_than_views() {
        let crowd: Vec<_> = (0..MAX_VIEWS + 2).map(|i| ([i as f32 * 100.0, 0.0, 0.0], i % 2 == 0)).collect();
        let crowd = views(&crowd);
        assert_eq!(crowd.count, MAX_VIEWS);
        assert!(crowd.draws.iter().all(|draw| (draw.view as usize) < MAX_VIEWS));
        assert_eq!(crowd.draws.iter().map(|draw| draw.count).sum::<u32>(), 3 * (MAX_VIEWS as u32 + 2));
    }
}
