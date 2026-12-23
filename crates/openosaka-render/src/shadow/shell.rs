//! The views of the casters that stand still: one framing each piece of furniture, and the six faces of a cube around the
//! light for the rest of the room.
//!
//! A cube face covers 90 degrees, but the room does not: seen from a light near its ceiling, the four side faces only
//! hold the walls below the horizon, and the face above holds nothing. Each face is cropped to the rectangle its
//! casters occupy, so its texels fall on the room and not on the empty sky.

use super::views::{Rows, Split, Tile, View, rows_along, transform};

/// Width and height of the atlas of the casters that stand still, in texels: 4096 is what every Vulkan device supports
/// along a side, and 1408 rows make 11 MiB at 16 bits.
pub(crate) const RIGID_ATLAS: [u32; 2] = [4096, 1408];

/// The tiles of the furniture's views. Source of their size: debug captures of the base room at 1280 by 1024. Tiles of
/// 1024 by 768 make an edge sharper than a pixel of the picture, which draws it as steps.
const FURNITURE_TILES: [Tile; 8] = [
    [0, 0, 512, 512],
    [512, 0, 512, 512],
    [1024, 0, 512, 512],
    [1536, 0, 512, 512],
    [2048, 0, 512, 512],
    [2560, 0, 512, 512],
    [3072, 0, 512, 512],
    [3584, 0, 512, 512],
];

/// The furniture. Two pieces share a view only when the tiles run out, and a piece too wide for one is left to the faces
/// of the cube. Source of the widest tangent: at 0.4 a tile has 640 texels per unit of `x / depth` before the crop, about
/// what a face of the cube has, so a wider piece gains nothing from a view of its own.
pub(crate) const FURNITURE: Split = Split { tiles: &FURNITURE_TILES, merge_gap: None, widest: 0.4 };

/// The views the casters that stand still can take.
pub(crate) const MAX_RIGID_VIEWS: usize = FURNITURE_TILES.len() + FACES.len();

/// A face of the cube: its tile, then the directions across it and out of it.
struct Face {
    tile: Tile,
    axes: [[f32; 3]; 3],
}

/// The faces +x, -x, +y, -y, +z and -z. The tiles of the four sides are wide, as the room is below the horizon of the
/// light; the face above, which holds nothing in the base room, has the smallest.
const FACES: [Face; 6] = [
    Face { tile: [0, 512, 1536, 448], axes: [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]] },
    Face { tile: [1536, 512, 1536, 448], axes: [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]] },
    Face { tile: [3072, 1152, 1024, 256], axes: [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]] },
    Face { tile: [3072, 512, 1024, 640], axes: [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]] },
    Face { tile: [0, 960, 1536, 448], axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] },
    Face { tile: [1536, 960, 1536, 448], axes: [[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]] },
];

/// The nearest distance along a face at which a caster is projected.
const NEAR: f32 = 0.01;
/// How far past its casters on both sides the depths of a view reach, so the farthest is not stored as the empty map is,
/// and a wall square to the light still has a range of depths.
const DEPTH_SLACK: f32 = 1.01;

/// The views of the faces of the cube around `light` that the triangles of `vertices` reach, an unindexed list of three
/// vertices per triangle.
pub(crate) fn face_views(light: [f32; 3], vertices: &[[f32; 4]]) -> impl Iterator<Item = View> {
    FACES.iter().filter_map(move |face| face_view(rows_along(light, face.axes, 1.0), vertices, face.tile))
}

fn face_view(rows: Rows, vertices: &[[f32; 4]], tile: Tile) -> Option<View> {
    let [[left, bottom, near], [right, top, far]] = extent(&rows, vertices)?;
    Some(View::fit(rows, [left, bottom], [right, top], [near, far], tile))
}

/// The low and high corners, in `(x / depth, y / depth, depth)`, of what of the triangles of `vertices` falls in the
/// view of `rows`, the depths widened by [`DEPTH_SLACK`]; `None` when nothing does.
pub(crate) fn extent(rows: &Rows, vertices: &[[f32; 4]]) -> Option<[[f32; 3]; 2]> {
    let [mut low, mut high] = [[f32::MAX; 3], [f32::MIN; 3]];
    for triangle in vertices.as_chunks::<3>().0 {
        let mut polygon = Polygon::from_triangle(triangle.map(|[x, y, z, _]| transform(rows, [x, y, z])));
        // Most triangles of the room lie outside a view, and most of the others inside all of its planes.
        for plane in PLANES {
            polygon.clip(plane);
            if polygon.count == 0 {
                break;
            }
        }
        for &[x, y, depth] in &polygon.corners[..polygon.count] {
            for (axis, at) in [x / depth, y / depth, depth].into_iter().enumerate() {
                low[axis] = low[axis].min(at);
                high[axis] = high[axis].max(at);
            }
        }
    }
    low[2] /= DEPTH_SLACK;
    high[2] *= DEPTH_SLACK;
    (low[0] <= high[0]).then_some([low, high])
}

/// The half spaces of a face's frustum, as `(x, y, z, offset)` of `x * px + y * py + z * pz + offset >= 0`: in front of
/// the near distance, then inside the four sides, where `x / z` and `y / z` are at most one.
const PLANES: [[f32; 4]; 5] =
    [[0.0, 0.0, 1.0, -NEAR], [-1.0, 0.0, 1.0, 0.0], [1.0, 0.0, 1.0, 0.0], [0.0, -1.0, 1.0, 0.0], [0.0, 1.0, 1.0, 0.0]];

/// A convex polygon of at most seven corners: a triangle clipped by the five planes of a frustum gains one corner per
/// plane at most.
struct Polygon {
    corners: [[f32; 3]; 8],
    count: usize,
}

impl Polygon {
    fn from_triangle(corners: [[f32; 3]; 3]) -> Self {
        let mut polygon = Self { corners: [[0.0; 3]; 8], count: 3 };
        polygon.corners[..3].copy_from_slice(&corners);
        polygon
    }

    /// Keeps the part of the polygon on the positive side of `plane`.
    fn clip(&mut self, plane: [f32; 4]) {
        let side = |p: [f32; 3]| plane[0] * p[0] + plane[1] * p[1] + plane[2] * p[2] + plane[3];
        let inside = self.corners[..self.count].iter().filter(|&&corner| side(corner) >= 0.0).count();
        if inside == 0 || inside == self.count {
            self.count = inside;
            return;
        }
        let mut out = [[0.0f32; 3]; 8];
        let mut count = 0;
        for index in 0..self.count {
            let (a, b) = (self.corners[index], self.corners[(index + 1) % self.count]);
            let (da, db) = (side(a), side(b));
            if da >= 0.0 {
                out[count] = a;
                count += 1;
            }
            if (da >= 0.0) != (db >= 0.0) {
                let t = da / (da - db);
                out[count] = [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1]), a[2] + t * (b[2] - a[2])];
                count += 1;
            }
        }
        self.corners = out;
        self.count = count;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIGHT: [f32; 3] = [0.0, 300.0, 0.0];

    /// A square of two triangles in the plane `y = height`, `half` wide around the light's column.
    fn floor(height: f32, half: f32) -> Vec<[f32; 4]> {
        let corner = |x: f32, z: f32| [x, height, z, 1.0];
        let (a, b, c, d) = (corner(-half, -half), corner(half, -half), corner(half, half), corner(-half, half));
        vec![a, b, c, a, c, d]
    }

    /// The faces the triangles reach, told by their tiles, and their views.
    fn faces(light: [f32; 3], triangles: &[[f32; 4]]) -> Vec<(usize, View)> {
        face_views(light, triangles)
            .map(|view| (FACES.iter().position(|face| face.tile == view.tile).unwrap(), view))
            .collect()
    }

    /// Whether `view` holds the world position `p`.
    fn holds(view: &View, p: [f32; 3]) -> bool {
        let [x, y, depth] = transform(&view.rows, p);
        depth > 0.0 && x.abs() <= depth && y.abs() <= depth
    }

    #[test]
    fn the_tiles_lie_in_the_atlas_without_overlapping() {
        let tiles: Vec<Tile> = FURNITURE_TILES.into_iter().chain(FACES.map(|face| face.tile)).collect();
        assert_eq!(tiles.len(), MAX_RIGID_VIEWS);
        for (index, &[x, y, width, height]) in tiles.iter().enumerate() {
            assert!(x + width <= RIGID_ATLAS[0] && y + height <= RIGID_ATLAS[1], "tile {index} leaves the atlas");
            for &[ox, oy, ow, oh] in &tiles[index + 1..] {
                assert!(x + width <= ox || ox + ow <= x || y + height <= oy || oy + oh <= y, "tile {index} overlaps");
            }
        }
    }

    #[test]
    fn a_floor_under_the_light_fills_only_the_face_below_it() {
        let faces = faces(LIGHT, &floor(0.0, 200.0));
        let [(3, below)] = faces.as_slice() else { panic!("{faces:?}") };
        assert!(holds(below, [200.0, 0.0, 200.0]) && holds(below, [-200.0, 0.0, -200.0]));
        assert!(!holds(below, [204.0, 0.0, 0.0]), "the face is cropped to the floor");
    }

    #[test]
    fn a_wider_floor_reaches_the_side_faces_only_below_the_horizon() {
        let faces = faces(LIGHT, &floor(0.0, 900.0));
        assert_eq!(faces.iter().map(|(face, _)| *face).collect::<Vec<_>>(), [0, 1, 3, 4, 5]);
        for (face, view) in faces.iter().filter(|(face, _)| *face != 3) {
            // The floor is below the light, so the crop ends under the horizon.
            let out = FACES[*face].axes[2];
            let at =
                |y: f32| std::array::from_fn(|axis| LIGHT[axis] + 900.0 * out[axis] + if axis == 1 { y } else { 0.0 });
            assert!(holds(view, at(-300.0)) && holds(view, at(-890.0)) && !holds(view, at(-250.0)), "face {face}");
        }
    }

    #[test]
    fn a_triangle_behind_the_light_is_clipped_not_projected_through_it() {
        // One corner ahead of face 4 and two behind: the clipped part must stay finite and inside the face.
        let triangle = [[0.0, -50.0, 100.0, 1.0], [30.0, -50.0, -100.0, 1.0], [-30.0, -50.0, -100.0, 1.0]];
        let faces = faces([0.0; 3], &triangle);
        let (_, view) = faces.iter().find(|(face, _)| *face == 4).unwrap();
        assert!(view.rows.iter().flatten().chain(&view.fit).all(|value| value.is_finite()), "{view:?}");
        assert!(holds(view, [0.0, -50.0, 100.0]));
    }
}
