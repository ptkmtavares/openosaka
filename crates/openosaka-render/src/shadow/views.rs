//! Views of the light fitted to groups of shadow casters.
//!
//! Each group of casters near each other gets a view that frames only its casters, so Osaka's shadow keeps fine texels
//! even while an item she left across the room moves as well, and so does the shadow of a chair in a wide room. The
//! casters that move and the ones that stand still have an atlas each and a [`CasterViews`] each. The ones that stand
//! still are drawn whole into each of their views, and into the faces of a cube (`shell`) for the rest of the room, so a
//! receiver reads a single view of them.

use super::shell::{extent, face_views};

/// A view's rectangle in its atlas: the texel of its corner, then its width and height.
pub(crate) type Tile = [u32; 4];

/// Texels along the square atlas of the moving casters.
pub(crate) const MOVING_ATLAS: u32 = 1024;
/// The tiles of the moving casters' views. The first two, which the actor's group and the widest other group take, are
/// the large ones: a thin limb of Osaka is a few texels wide in a tile that frames her whole body. Groups beyond the
/// tiles merge, the closest first: a room full of animated items, each in a corner of its own, still leaves Osaka a
/// view of her own.
pub(crate) const MOVING_TILES: [Tile; 10] = [
    [0, 0, 512, 512],
    [512, 0, 512, 512],
    [0, 512, 256, 256],
    [256, 512, 256, 256],
    [512, 512, 256, 256],
    [768, 512, 256, 256],
    [0, 768, 256, 256],
    [256, 768, 256, 256],
    [512, 768, 256, 256],
    [768, 768, 256, 256],
];

/// How a set of casters is split into views.
pub(crate) struct Split {
    /// The tiles of the groups, the ones for the largest groups first.
    pub(crate) tiles: &'static [Tile],
    /// Casters whose spheres come within this distance of each other, in room units, share a view. `None` keeps them
    /// apart until the tiles run out.
    pub(crate) merge_gap: Option<f32>,
    /// The widest half-angle tangent a group may have, seen from the light. Wider casters get no view.
    pub(crate) widest: f32,
}

/// The moving casters. Source of the merge gap: tuned by eye on debug captures of the base room, so the parts of one
/// item, or of Osaka, share a view; with no original counterpart.
/// `casters_far_apart_get_views_of_their_own_and_close_ones_share_one` pins the two sides.
pub(crate) const MOVING: Split = Split { tiles: &MOVING_TILES, merge_gap: Some(24.0), widest: f32::INFINITY };

/// The widest half-angle tangent of a view, for a light inside or beside its casters' sphere; a caster outside that
/// cone casts no shadow. Source: tuned, with no original counterpart. A sphere of radius `r` seen from a distance `d`
/// has the tangent `r / sqrt(d * d - r * r)`, which stays under 4 from `d = 1.031 * r` outwards, so only a light
/// almost inside its casters reaches the limit.
const MAX_VIEW_TAN: f32 = 4.0;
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
/// How many times the nearest depth a view stores the farthest one is, at most: a caster nearer the light casts no
/// shadow. Source: a sixteen bit step of the stored depth is at most `far * 64 / 65535`, about a thousandth of the
/// depth, which the scene shader's bias per unit of distance is twice.
const DEPTH_RANGE: f32 = 64.0;
/// Texels of margin on each side of what a view frames: the four a comparison can read (`LOOKUP_REACH` in the scene
/// shader), then the two a smooth shadow edge spreads.
const MARGIN_TEXELS: f32 = 6.0;

/// Rows from a world position to `(x, y, depth)` in a view: `x / depth` and `y / depth` reach one at its edges, and
/// `depth` is the distance along its axis.
pub(crate) type Rows = [[f32; 4]; 3];

/// The low and high corners of a box around casters, in the world.
type Bounds = [[f32; 3]; 2];

/// One view of the light.
#[derive(Clone, Copy, Debug)]
pub(crate) struct View {
    pub(crate) rows: Rows,
    /// `[a, b, texel, 0]`: the map stores `a + b / depth`, and `texel` is the size in room units of the view's larger
    /// texels per unit of depth.
    pub(crate) fit: [f32; 4],
    /// The cone from the light around the view: the direction of its axis, then the cosine of its half angle.
    pub(crate) cone: [f32; 4],
    pub(crate) tile: Tile,
}

impl View {
    /// The view of `rows` cropped to the rectangle from `low` to `high` in `x / depth` and `y / depth`, which fills
    /// `tile` up to a margin, for casters from `near` to `far` along it. The stored depth is one at the near side and
    /// zero at the far side: the rasterizer interpolates it without a fragment shader, and sixteen bits resolve it
    /// finely over the range of one group.
    pub(crate) fn fit(rows: Rows, low: [f32; 2], high: [f32; 2], [near, far]: [f32; 2], tile: Tile) -> Self {
        let along = rows[2];
        let texels = [tile[2] as f32, tile[3] as f32];
        let centre: [f32; 2] = std::array::from_fn(|axis| 0.5 * (low[axis] + high[axis]));
        let half: [f32; 2] = std::array::from_fn(|axis| {
            (0.5 * (high[axis] - low[axis])).max(1e-3) * texels[axis] / (texels[axis] - 2.0 * MARGIN_TEXELS)
        });
        let crop =
            |axis: usize| std::array::from_fn(|lane| (rows[axis][lane] - centre[axis] * along[lane]) / half[axis]);
        // What one unit across the view is as a tangent, and as a step in the world at a depth of one.
        let tangent: [f32; 2] = std::array::from_fn(|axis| 1.0 / length(rows[axis]));
        let towards = |x: f32, y: f32| {
            let step = [x * tangent[0] * tangent[0], y * tangent[1] * tangent[1]];
            normalize(std::array::from_fn(|lane| along[lane] + rows[0][lane] * step[0] + rows[1][lane] * step[1]))
        };
        let axis = towards(centre[0], centre[1]);
        let cosine = [[-1.0, -1.0], [-1.0, 1.0], [1.0, -1.0], [1.0, 1.0]]
            .map(|[x, y]| towards(centre[0] + x * half[0], centre[1] + y * half[1]))
            .map(|corner| axis[0] * corner[0] + axis[1] * corner[1] + axis[2] * corner[2])
            .into_iter()
            .fold(1.0, f32::min);
        let texel = (0..2).map(|axis| 2.0 * half[axis] * tangent[axis] / texels[axis]).fold(0.0, f32::max);
        let [a, b] = stored_depth(near, far);
        Self {
            rows: [crop(0), crop(1), along],
            fit: [a, b, texel, 0.0],
            cone: [axis[0], axis[1], axis[2], cosine],
            tile,
        }
    }

    /// Stores the depths of everything of `vertices` that falls in the view, instead of those of its own group.
    fn reach(&mut self, vertices: &[[f32; 4]]) {
        if let Some([[_, _, near], [_, _, far]]) = extent(&self.rows, vertices) {
            [self.fit[0], self.fit[1]] = stored_depth(near, far);
        }
    }

    /// Texels across one unit of `x / depth` and of `y / depth`, how finely the view samples the room.
    pub(crate) fn texels_per_tangent(&self) -> [f32; 2] {
        let [x, y, along] = self.rows;
        let across = |row: [f32; 4], texels: u32| {
            let lean = row[0] * along[0] + row[1] * along[1] + row[2] * along[2];
            0.5 * texels as f32 * (row[0] * row[0] + row[1] * row[1] + row[2] * row[2] - lean * lean).sqrt()
        };
        [across(x, self.tile[2]), across(y, self.tile[3])]
    }
}

/// The `a` and `b` that store `a + b / depth` as one at `near` and zero at `far`.
fn stored_depth(near: f32, far: f32) -> [f32; 2] {
    let near = near.max(far / DEPTH_RANGE);
    let slope = far / (far - near);
    [1.0 - slope, near * slope]
}

/// A run of caster vertices, as the map's vertex buffer holds them, and the view it is drawn into.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct ViewDraw {
    pub(crate) view: u32,
    pub(crate) first: u32,
    pub(crate) count: u32,
}

/// One draw's casters: its vertices and where they start in the map's vertex buffer.
pub(crate) struct Caster<'a> {
    pub(crate) vertices: &'a [[f32; 4]],
    pub(crate) first: u32,
    /// A draw of Osaka's own model.
    pub(crate) actor: bool,
}

#[derive(Clone, Copy)]
struct Group {
    sphere: [f32; 4],
    /// Whether it holds the actor's parts. They only merge with each other, so her large tile is spent on her alone.
    actor: bool,
}

/// A caster of the set: the group it belongs to, `None` for the ones too wide for a view, the box around it, and its
/// first vertex and their count.
#[derive(Clone, Copy)]
struct Member {
    group: Option<usize>,
    bounds: Bounds,
    first: u32,
    count: u32,
}

/// The views of one set of casters and the draws into them, with their scratch reused from frame to frame.
pub(crate) struct CasterViews {
    split: Split,
    groups: Vec<Group>,
    members: Vec<Member>,
    views: Vec<View>,
    draws: Vec<ViewDraw>,
}

impl CasterViews {
    pub(crate) fn new(split: Split) -> Self {
        Self { split, groups: Vec::new(), members: Vec::new(), views: Vec::new(), draws: Vec::new() }
    }

    /// The views: each group's, then the faces of the cube if [`Self::see_all`] added them.
    pub(crate) fn views(&self) -> &[View] {
        &self.views
    }

    /// The runs of caster vertices and the views they are drawn into.
    pub(crate) fn draws(&self) -> &[ViewDraw] {
        &self.draws
    }

    /// Groups `casters` and fits a view from `light` to each group that is not too wide for one.
    pub(crate) fn update<'a>(&mut self, light: [f32; 3], casters: impl Iterator<Item = Caster<'a>>) {
        self.groups.clear();
        self.members.clear();
        self.views.clear();
        self.draws.clear();
        for Caster { vertices, first, actor } in casters {
            let bounds = caster_bounds(vertices);
            let sphere = around(&bounds);
            let group = (tangent(light, sphere) <= self.split.widest).then_some(self.groups.len());
            if group.is_some() {
                self.groups.push(Group { sphere, actor });
            }
            self.members.push(Member { group, bounds, first, count: vertices.len() as u32 });
        }
        while let Some((a, b)) = self.touching() {
            self.merge(a, b);
        }
        while self.groups.len() > self.split.tiles.len() {
            let (a, b) = self.tightest();
            if tangent(light, enclose(self.groups[a].sphere, self.groups[b].sphere)) <= self.split.widest {
                self.merge(a, b);
            } else {
                self.remove(b, None);
            }
        }
        self.largest_first();
        for (index, (group, &tile)) in self.groups.iter().zip(self.split.tiles).enumerate() {
            let boxes = self.members.iter().filter(|member| member.group == Some(index)).map(|member| &member.bounds);
            self.views.push(group_view(light, settle(group.sphere), boxes, tile));
        }
        for member in &self.members {
            if let Some(group) = member.group {
                push_draw(&mut self.draws, group, member);
            }
        }
    }

    /// Adds a view for each face of the cube around `light` that `vertices`, the whole set, reach, and draws the whole set
    /// into every view. A receiver then finds every caster between it and the light in any one view that holds it, and
    /// the ones of the groups, which come first, have the finer texels.
    pub(crate) fn see_all(&mut self, light: [f32; 3], vertices: &[[f32; 4]]) {
        for view in &mut self.views {
            view.reach(vertices);
        }
        self.views.extend(face_views(light, vertices));
        self.draws.clear();
        let count = vertices.len() as u32;
        self.draws.extend((0..self.views.len() as u32).map(|view| ViewDraw { view, first: 0, count }));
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
                for member in &mut self.members {
                    if member.group == Some(first) {
                        member.group = Some(best);
                    } else if member.group == Some(best) {
                        member.group = Some(first);
                    }
                }
            }
        }
    }

    /// Two groups, both the actor's or neither, whose spheres come within [`Split::merge_gap`], the first index lower.
    fn touching(&self) -> Option<(usize, usize)> {
        let gap = self.split.merge_gap?;
        for (a, first) in self.groups.iter().enumerate() {
            for (b, second) in self.groups.iter().enumerate().skip(a + 1) {
                if first.actor == second.actor
                    && distance(first.sphere, second.sphere) <= first.sphere[3] + second.sphere[3] + gap
                {
                    return Some((a, b));
                }
            }
        }
        None
    }

    /// The two groups that are not the actor's whose merged sphere is smallest: an item merged into her view would widen
    /// it and coarsen the shadows on her. Needs two groups that are not hers, which more groups than tiles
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
        self.remove(b, Some(a));
    }

    /// Removes group `index` and gives its members to `heir`, a lower group, or leaves them without a view.
    fn remove(&mut self, index: usize, heir: Option<usize>) {
        let last = self.groups.len() - 1;
        self.groups.swap_remove(index);
        for member in &mut self.members {
            if member.group == Some(index) {
                member.group = heir;
            } else if member.group == Some(last) {
                member.group = Some(index);
            }
        }
    }
}

/// Adds the run of `member` to the draws into `view`, in one draw with the last when it follows it.
fn push_draw(draws: &mut Vec<ViewDraw>, view: usize, member: &Member) {
    let view = view as u32;
    match draws.last_mut() {
        Some(last) if last.view == view && last.first + last.count == member.first => last.count += member.count,
        _ => draws.push(ViewDraw { view, first: member.first, count: member.count }),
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

/// The sphere around a box.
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

/// The half-angle tangent of `sphere` seen from `light`, at most [`MAX_VIEW_TAN`].
fn tangent(light: [f32; 3], sphere: [f32; 4]) -> f32 {
    let distance_squared: f32 = (0..3).map(|axis| (sphere[axis] - light[axis]).powi(2)).sum();
    let beyond = distance_squared - sphere[3] * sphere[3];
    if beyond > 0.0 { (sphere[3] / beyond.sqrt()).min(MAX_VIEW_TAN) } else { MAX_VIEW_TAN }
}

/// Rows of the view from `light` along `forward`, with `right` and `up` across it, that reaches a tangent of `tan`.
pub(crate) fn rows_along(light: [f32; 3], [right, up, forward]: [[f32; 3]; 3], tan: f32) -> Rows {
    let row = |axis: [f32; 3], scale: f32| {
        let v = axis.map(|value| value * scale);
        [v[0], v[1], v[2], -(v[0] * light[0] + v[1] * light[1] + v[2] * light[2])]
    };
    [row(right, 1.0 / tan), row(up, 1.0 / tan), row(forward, 1.0)]
}

/// Where `rows` put the world position `p`.
pub(crate) fn transform(rows: &Rows, p: [f32; 3]) -> [f32; 3] {
    rows.map(|row| row[0] * p[0] + row[1] * p[1] + row[2] * p[2] + row[3])
}

/// Rows of the view of `sphere` from `light`.
fn sphere_rows(light: [f32; 3], sphere: [f32; 4]) -> Rows {
    let d: [f32; 3] = std::array::from_fn(|axis| sphere[axis] - light[axis]);
    let forward = if d.iter().any(|value| value.abs() > f32::EPSILON) { normalize(d) } else { [0.0, -1.0, 0.0] };
    let helper = if forward[1].abs() > 0.9 { [0.0, 0.0, 1.0] } else { [0.0, 1.0, 0.0] };
    let right = normalize(cross(helper, forward));
    rows_along(light, [right, cross(forward, right), forward], tangent(light, sphere))
}

/// The view from `light` of the casters in `boxes`, all inside `sphere`: the rectangle the boxes fill in the view of the
/// sphere, so a tall or flat caster does not spend the tile on the empty rest of it. A box that reaches the light keeps
/// the whole view.
fn group_view<'a>(light: [f32; 3], sphere: [f32; 4], boxes: impl Iterator<Item = &'a Bounds>, tile: Tile) -> View {
    let rows = sphere_rows(light, sphere);
    let centre = transform(&rows, [sphere[0], sphere[1], sphere[2]])[2];
    let depths = [centre - sphere[3], centre + sphere[3]];
    let [mut low, mut high] = [[1.0f32; 2], [-1.0f32; 2]];
    for bounds in boxes {
        for corner in 0..8 {
            let [x, y, depth] = transform(&rows, std::array::from_fn(|axis| bounds[(corner >> axis) & 1][axis]));
            if depth <= 1.0 {
                return View::fit(rows, [-1.0; 2], [1.0; 2], depths, tile);
            }
            for (axis, at) in [x / depth, y / depth].into_iter().enumerate() {
                low[axis] = low[axis].min((at * CROP_CELLS).floor() / CROP_CELLS).max(-1.0);
                high[axis] = high[axis].max((at * CROP_CELLS).ceil() / CROP_CELLS).min(1.0);
            }
        }
    }
    View::fit(rows, low, high, depths, tile)
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// The length of the first three lanes of a row.
fn length([x, y, z, _]: [f32; 4]) -> f32 {
    (x * x + y * y + z * z).sqrt()
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let length = v.iter().map(|value| value * value).sum::<f32>().sqrt();
    v.map(|value| value / length)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIGHT: [f32; 3] = [0.0, 300.0, 0.0];
    const TILE: Tile = MOVING_TILES[0];

    /// Where `rows` put `p`: its view coordinates, which reach one at the view's edges, and its depth.
    fn project(rows: &Rows, p: [f32; 3]) -> [f32; 3] {
        let [x, y, depth] = transform(rows, p);
        [x / depth, y / depth, depth]
    }

    fn corners(bounds: &Bounds) -> [[f32; 3]; 8] {
        std::array::from_fn(|corner| std::array::from_fn(|axis| bounds[(corner >> axis) & 1][axis]))
    }

    #[test]
    fn the_view_of_a_sphere_frames_all_of_it_and_little_more() {
        let check = |light: [f32; 3], sphere: [f32; 4]| {
            let rows = sphere_rows(light, sphere);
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
                    let inside = depth > 0.0 && x.abs() <= 1.0001 && y.abs() <= 1.0001;
                    assert!(inside, "{light:?} {sphere:?}: {p:?} at {x} {y}");
                    widest = widest.max(x.abs()).max(y.abs());
                }
            }
            assert!(widest > 0.9, "{light:?} {sphere:?}: the sphere fills only {widest} of the view");
        };
        check(LIGHT, [0.0, 40.0, 0.0, 50.0]);
        check(LIGHT, [120.0, 60.0, -80.0, 60.0]);
        check([10.0, 20.0, 30.0], [10.0, 20.0, 130.0, 30.0]);
    }

    #[test]
    fn a_group_view_holds_its_casters_with_finer_texels_than_their_sphere() {
        let check = |name: &str, boxes: &[Bounds], finer: [f32; 2]| {
            let sphere = boxes.iter().map(around).reduce(enclose).map(settle).unwrap();
            let view = group_view(LIGHT, sphere, boxes.iter(), TILE);
            for p in boxes.iter().flat_map(corners) {
                let [x, y, depth] = project(&view.rows, p);
                assert!(x.abs() < 1.0 && y.abs() < 1.0, "{name}: {p:?} at {x} {y}");
                let stored = view.fit[0] + view.fit[1] / depth;
                assert!(stored > 0.0 && stored < 1.0, "{name}: {p:?} is stored as {stored}");
                // The cone the scene shader rejects receivers with holds every caster.
                let ray = normalize(std::array::from_fn(|axis| p[axis] - LIGHT[axis]));
                let cosine: f32 = (0..3).map(|axis| ray[axis] * view.cone[axis]).sum();
                assert!(cosine >= view.cone[3], "{name}: {p:?} is outside the cone");
            }
            let whole = 0.5 * TILE[2] as f32 / tangent(LIGHT, sphere);
            for (axis, (texels, finer)) in view.texels_per_tangent().into_iter().zip(finer).enumerate() {
                assert!(texels >= finer * whole, "{name}: axis {axis} has {texels} texels, the sphere {whole}");
            }
        };
        check("standing under the light", &[[[-20.0, 0.0, -10.0], [20.0, 110.0, 10.0]]], [1.5, 2.0]);
        check("lying to one side", &[[[100.0, 0.0, 40.0], [210.0, 20.0, 70.0]]], [0.98, 1.2]);
        check("two parts", &[[[0.0; 3], [10.0, 90.0, 10.0]], [[10.0, 40.0, 0.0], [40.0, 50.0, 10.0]]], [0.98, 1.4]);
    }

    #[test]
    fn a_view_stores_depths_from_one_at_the_near_side_to_zero_behind_its_casters() {
        let check = |near: f32, far: f32, nearest: f32| {
            let rows = rows_along(LIGHT, [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]], 1.0);
            let view = View::fit(rows, [-0.5; 2], [0.25; 2], [near, far], TILE);
            let [a, b, texel, _] = view.fit;
            let stored = |depth: f32| a + b / depth;
            assert!((stored(nearest) - 1.0).abs() < 1e-4 && stored(far).abs() < 1e-4, "{near} to {far}: {a} {b}");
            // Two points a texel apart land a texel apart.
            let apart = project(&view.rows, [texel * 100.0, 200.0, 0.0])[0] - project(&view.rows, [0.0, 200.0, 0.0])[0];
            assert!((apart * TILE[2] as f32 * 0.5 - 1.0).abs() < 1e-3, "{near} to {far}: {apart}");
        };
        check(190.0, 310.0, 190.0);
        // A caster beside the light does not spend the sixteen bits on the depths next to it.
        check(-40.0, 640.0, 10.0);
    }

    #[test]
    fn a_box_beside_the_light_keeps_the_whole_finite_view() {
        let bounds = [[-40.0, 250.0, -40.0], [40.0, 320.0, 40.0]];
        let sphere = settle(around(&bounds));
        let view = group_view(LIGHT, sphere, [bounds].iter(), TILE);
        assert!(
            view.rows.iter().flatten().chain(&view.fit).chain(&view.cone).all(|value| value.is_finite()),
            "{view:?}"
        );
        let [x, _, depth] = project(&view.rows, [40.0, 285.0, 0.0]);
        assert!(depth > 0.0 && x.abs() <= 1.0, "{x} at {depth}");
    }

    #[test]
    fn a_settled_view_holds_still_while_its_casters_shift_slightly_and_still_holds_them() {
        let caster = [12.3, 40.7, -8.1, 50.0];
        let settled = settle(caster);
        let shifted = settle([12.5, 40.6, -8.0, 50.4]);
        assert_eq!(settled, shifted);
        assert!(distance(settled, caster) + caster[3] <= settled[3], "{settled:?} misses {caster:?}");
    }

    /// The views of one triangle for each `(x, width, actor)`, 20 high and starting at `x`, and the group of each.
    fn views(split: Split, casters: &[(f32, f32, bool)]) -> (CasterViews, Vec<Option<usize>>) {
        let vertices: Vec<[[f32; 4]; 3]> = casters
            .iter()
            .map(|&(x, width, _)| [[x, 0.0, 0.0, 1.0], [x + width, 0.0, 0.0, 1.0], [x, 20.0, 0.0, 1.0]])
            .collect();
        let mut views = CasterViews::new(split);
        let casters = vertices.iter().zip(casters).enumerate();
        let casters = casters.map(|(i, (vertices, &(_, _, actor)))| Caster { vertices, first: 3 * i as u32, actor });
        views.update(LIGHT, casters);
        let groups = views.members.iter().map(|member| member.group).collect();
        (views, groups)
    }

    #[test]
    fn casters_far_apart_get_views_of_their_own_and_close_ones_share_one() {
        let (views, _) = views(MOVING, &[(0.0, 20.0, false), (250.0, 20.0, false), (15.0, 20.0, false)]);
        assert_eq!(views.views().len(), 2);
        let draw = |view, first| ViewDraw { view, first, count: 3 };
        assert_eq!(views.draws(), [draw(0, 0), draw(1, 3), draw(0, 6)]);
    }

    #[test]
    fn the_actors_parts_keep_a_view_apart_from_items_beside_them() {
        let (_, groups) = views(MOVING, &[(0.0, 10.0, true), (3.0, 10.0, false), (6.0, 10.0, true)]);
        assert_eq!(groups, [Some(0), Some(1), Some(0)]);
    }

    #[test]
    fn the_actors_group_takes_the_first_tile_even_when_a_wider_item_moves() {
        let (views, groups) = views(MOVING, &[(300.0, 80.0, false), (0.0, 10.0, true)]);
        assert_eq!(groups, [Some(1), Some(0)]);
        assert_eq!(views.views()[0].tile, MOVING_TILES[0]);
    }

    #[test]
    fn running_out_of_tiles_merges_items_but_never_one_with_the_actor() {
        let crowd: Vec<_> = (0..MOVING_TILES.len() + 3).map(|i| (i as f32 * 100.0, 10.0, i == 0)).collect();
        let (views, groups) = views(MOVING, &crowd);
        assert_eq!(views.views().len(), MOVING_TILES.len());
        assert_eq!(groups.iter().filter(|group| **group == groups[0]).count(), 1, "only her part is in her view");
        assert_eq!(views.draws().iter().map(|draw| draw.count).sum::<u32>(), 3 * crowd.len() as u32);
    }

    #[test]
    fn a_caster_too_wide_gets_no_view_and_the_others_do() {
        let split = Split { tiles: &MOVING_TILES[..2], merge_gap: None, widest: 0.4 };
        let (views, groups) = views(split, &[(-400.0, 800.0, false), (100.0, 20.0, false), (125.0, 20.0, false)]);
        assert_eq!(groups[0], None);
        assert!(groups[1].is_some() && groups[2].is_some() && groups[1] != groups[2], "{groups:?}");
        assert_eq!(views.views().len(), 2);
    }

    #[test]
    fn a_view_of_the_whole_set_stores_the_depth_of_every_caster_in_it() {
        let small = [[90.0, 100.0, 0.0, 1.0], [110.0, 100.0, 0.0, 1.0], [90.0, 120.0, 0.0, 1.0]];
        let wide = [[-900.0, 0.0, -900.0, 1.0], [900.0, 0.0, -900.0, 1.0], [0.0, 0.0, 900.0, 1.0]];
        let vertices = [small, wide].concat();
        let mut views = CasterViews::new(Split { tiles: &MOVING_TILES[..2], merge_gap: None, widest: 0.4 });
        let casters = [&small, &wide].into_iter().zip([0, 3]);
        views.update(LIGHT, casters.map(|(vertices, first)| Caster { vertices, first, actor: false }));
        views.see_all(LIGHT, &vertices);
        assert!(views.views().len() > 1, "the small caster's view and the faces the wide one reaches");
        let whole = |view| ViewDraw { view, first: 0, count: 6 };
        assert_eq!(views.draws(), (0..views.views().len() as u32).map(whole).collect::<Vec<_>>());
        // The floor on the ray through the small caster lies far behind it, and is still told apart from the empty map.
        let view = views.views()[0];
        let stored = |p: [f32; 3]| view.fit[0] + view.fit[1] / project(&view.rows, p)[2];
        let (near, far) = (stored([95.0, 105.0, 0.0]), stored([146.0, 0.0, 0.0]));
        assert!(near > far && far > 1e-4 && near <= 1.0, "{near} and {far}");
    }

    #[test]
    fn the_tiles_of_the_moving_views_fill_their_atlas_without_overlapping() {
        let mut texels = 0;
        for (i, [x, y, width, height]) in MOVING_TILES.into_iter().enumerate() {
            assert!(x + width <= MOVING_ATLAS && y + height <= MOVING_ATLAS, "tile {i} leaves the atlas");
            for [ox, oy, ow, oh] in MOVING_TILES.into_iter().skip(i + 1) {
                assert!(x + width <= ox || ox + ow <= x || y + height <= oy || oy + oh <= y, "tile {i} overlaps");
            }
            texels += width * height;
        }
        assert_eq!(texels, MOVING_ATLAS * MOVING_ATLAS);
    }
}
