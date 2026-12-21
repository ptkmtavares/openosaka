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
/// debug captures of the base room, so the pieces of one action (Osaka and what she holds) share a view; with no
/// original counterpart. `casters_far_apart_get_views_of_their_own_and_close_ones_share_one` pins the two sides.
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

/// One view of the frame.
#[derive(Clone, Copy, Default)]
pub(crate) struct View {
    /// The sphere the view frames.
    pub(crate) bounds: [f32; 4],
    /// Rows from a world position to the view (see [`caster_view`]).
    pub(crate) rows: [[f32; 4]; 3],
    /// Whether it holds skinned or cloth casters, which skinned and cloth receivers do not sample.
    pub(crate) deforming: bool,
    /// Whether it holds parts of the actor's own model, which the actor's parts do not sample.
    pub(crate) actor: bool,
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
    deforming: bool,
    actor: bool,
}

impl Group {
    /// Groups merge when they have this kind: all the actor's groups are one kind, whether they hold skinned or rigid
    /// parts, so she has one view and the large tile is hers alone. The others merge when they deform alike.
    fn kind(&self) -> (bool, bool) {
        (self.deforming && !self.actor, self.actor)
    }
}

/// The frame's views and the draws into them, with their scratch reused from frame to frame.
pub(crate) struct CasterViews {
    groups: Vec<Group>,
    /// Per span of the frame's triangles, the group it belongs to.
    group_of: Vec<usize>,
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
            views: [View::default(); MAX_VIEWS],
            count: 0,
            draws: Vec::new(),
        }
    }

    /// Groups the moving casters of `triangles` and fits a view from `light` to each group.
    pub(crate) fn update(&mut self, light: [f32; 3], triangles: &Triangles) {
        self.groups.clear();
        self.group_of.clear();
        self.draws.clear();
        for span in &triangles.spans {
            let vertices = if span.moved { &triangles.moved } else { &triangles.moving };
            let sphere = caster_bounds(vertices.get(span.start as usize..span.end as usize).unwrap_or_default());
            self.group_of.push(self.groups.len());
            self.groups.push(Group { sphere, deforming: !span.moved, actor: span.actor });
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
            *view = View {
                bounds,
                rows: caster_view(light, bounds, texels),
                deforming: group.deforming,
                actor: group.actor,
            };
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

    /// Two groups of one kind whose spheres come within [`MERGE_GAP`], the first index lower.
    fn touching(&self) -> Option<(usize, usize)> {
        for (a, first) in self.groups.iter().enumerate() {
            for (b, second) in self.groups.iter().enumerate().skip(a + 1) {
                if first.kind() == second.kind()
                    && distance(first.sphere, second.sphere) <= first.sphere[3] + second.sphere[3] + MERGE_GAP
                {
                    return Some((a, b));
                }
            }
        }
        None
    }

    /// The two groups that are not the actor's whose merged sphere is smallest, groups of one kind before groups of
    /// both: an item merged into the actor's view would not shadow her, and she keeps her view of her own. Needs two
    /// groups that are not hers, which more groups than [`MAX_VIEWS`] always leave.
    fn tightest(&self) -> (usize, usize) {
        let mut best = (true, f32::INFINITY, 0, 1);
        for (a, first) in self.groups.iter().enumerate().filter(|(_, group)| !group.actor) {
            for (b, second) in self.groups.iter().enumerate().skip(a + 1).filter(|(_, group)| !group.actor) {
                let mixed = first.kind() != second.kind();
                let radius = enclose(first.sphere, second.sphere)[3];
                if (mixed, radius) < (best.0, best.1) {
                    best = (mixed, radius, a, b);
                }
            }
        }
        (best.2, best.3)
    }

    /// Merges group `b` into group `a`, with `a < b`.
    fn merge(&mut self, a: usize, b: usize) {
        let (first, second) = (self.groups[a], self.groups[b]);
        self.groups[a] = Group {
            sphere: enclose(first.sphere, second.sphere),
            deforming: first.deforming || second.deforming,
            actor: first.actor || second.actor,
        };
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

/// A conservative sphere around all caster vertices; the scene can skip a view when the light ray misses it.
fn caster_bounds(vertices: &[[f32; 4]]) -> [f32; 4] {
    let Some(first) = vertices.first() else { return [0.0; 4] };
    let (mut lo, mut hi) = (*first, *first);
    for p in vertices {
        for axis in 0..3 {
            lo[axis] = lo[axis].min(p[axis]);
            hi[axis] = hi[axis].max(p[axis]);
        }
    }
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
        assert_eq!((views.views[0].actor, views.views[1].actor), (true, false));
        assert_eq!(views.draws.iter().filter(|draw| draw.view == 0).map(|draw| draw.count).sum::<u32>(), 6);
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
        assert!(views.views[0].actor && !views.views[1].actor);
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
        assert!(views.views[0].actor && !views.views[1].actor);
        assert!(views.views[0].deforming, "her view holds skinned casters");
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
        assert_eq!(views.views[..views.count].iter().filter(|view| view.actor).count(), 1);
        let actor_triangles: u32 = views.draws.iter().filter(|draw| draw.view == 0).map(|draw| draw.count).sum();
        assert_eq!(actor_triangles, 3, "only her own span is drawn into her view");
    }

    #[test]
    fn deforming_and_moved_casters_keep_apart_until_the_views_run_out() {
        let touching = views(&[([0.0; 3], false), ([5.0, 0.0, 0.0], true)]);
        assert_eq!(touching.count, 2);
        assert_eq!((touching.views[0].deforming, touching.views[1].deforming), (true, false));
        let crowd: Vec<_> = (0..MAX_VIEWS + 2).map(|i| ([i as f32 * 100.0, 0.0, 0.0], i % 2 == 0)).collect();
        let crowd = views(&crowd);
        assert_eq!(crowd.count, MAX_VIEWS);
        assert!(crowd.draws.iter().all(|draw| (draw.view as usize) < MAX_VIEWS));
        assert_eq!(crowd.draws.iter().map(|draw| draw.count).sum::<u32>(), 3 * (MAX_VIEWS as u32 + 2));
    }
}
