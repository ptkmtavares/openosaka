//! Where the rigid casters fall in each face of the light's cube, and the tiles of the rigid atlas the faces are drawn
//! into.
//!
//! A cube face covers 90 degrees, but the room does not: seen from a light near its ceiling, the four side faces only
//! hold the walls and the floor below the horizon, and the face above holds nothing. Each face is drawn cropped to
//! the rectangle the casters occupy, so its texels fall on the room and not on the empty sky.

/// The faces of the cube, in the order of `cube_projection` (`shadow/depth.wgsl`): +x, -x, +y, -y, +z, -z.
pub(crate) const FACES: usize = 6;

/// Width and height of the rigid atlas, in texels: 4096 is what every Vulkan device supports along a side, and 1408
/// rows make 11 MiB at 16 bits. Source: the sum of the tiles below, which pack the five faces that hold the room into
/// 5.77 million texels, fewer than the 6.29 million of six square faces of 1024.
pub(crate) const ATLAS_SIZE: [u32; 2] = [4096, 1408];

/// Each face's tile in the atlas as `[x, y, width, height]`, in the order of the faces. The side faces are wide, as the
/// room is below the horizon of the light and a side face's crop is about 2.2 times as wide as it is high; the face
/// below is square; the face above, which holds nothing in the base room, takes the rest of the column.
pub(crate) const ATLAS_TILES: [[u32; 4]; FACES] = [
    [0, 0, 1536, 704],
    [1536, 0, 1536, 704],
    [3072, 1024, 1024, 384],
    [3072, 0, 1024, 1024],
    [0, 704, 1536, 704],
    [1536, 704, 1536, 704],
];

/// Texels of margin around the casters in a face's crop, so the smooth comparison (which reaches two texels each side)
/// never reads past them, and the bias's wider footprint stays inside too.
const MARGIN_TEXELS: f32 = 6.0;
/// The nearest distance along a face at which a caster is projected: the clipping distance of the depth pass.
const NEAR: f32 = 0.01;

/// The rectangle of a face, as the scene shaders use it: a point's `(x / z, y / z)` in the face minus `centre`, times
/// `scale`, is its position in the tile from -1 to 1. A `scale` of zero marks a face with no casters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Crop {
    pub(crate) centre: [f32; 2],
    pub(crate) scale: [f32; 2],
}

impl Crop {
    /// A face with no casters.
    pub(crate) const EMPTY: Self = Self { centre: [0.0; 2], scale: [0.0; 2] };

    pub(crate) fn is_empty(&self) -> bool {
        self.scale == [0.0; 2]
    }

    /// The row the shaders read: the centre, then the scale.
    pub(crate) fn row(&self) -> [f32; 4] {
        [self.centre[0], self.centre[1], self.scale[0], self.scale[1]]
    }
}

/// A direction from the light in the space of `face`: `x` and `y` across the face, `z` along its axis. The same
/// mapping as `face_space` in `shadow/atlas.wgsl`.
fn face_space(d: [f32; 3], face: usize) -> [f32; 3] {
    match face {
        0 => [-d[2], d[1], d[0]],
        1 => [d[2], d[1], -d[0]],
        2 => [d[0], -d[2], d[1]],
        3 => [d[0], d[2], -d[1]],
        4 => [d[0], d[1], d[2]],
        _ => [-d[0], d[1], -d[2]],
    }
}

/// The crops of the six faces for the rigid `triangles`, an unindexed list of three vertices each, lit from `light`.
pub(crate) fn face_crops(light: [f32; 3], triangles: &[[f32; 4]]) -> [Crop; FACES] {
    std::array::from_fn(|face| {
        let mut low = [f32::MAX; 2];
        let mut high = [f32::MIN; 2];
        for triangle in triangles.as_chunks::<3>().0 {
            let corners = triangle.map(|v| face_space([v[0] - light[0], v[1] - light[1], v[2] - light[2]], face));
            let mut polygon = Polygon::from_triangle(corners);
            for plane in PLANES {
                polygon.clip(plane);
            }
            for corner in &polygon.corners[..polygon.count] {
                for axis in 0..2 {
                    let at = corner[axis] / corner[2];
                    low[axis] = low[axis].min(at);
                    high[axis] = high[axis].max(at);
                }
            }
        }
        if low[0] > high[0] {
            return Crop::EMPTY;
        }
        let [_, _, width, height] = ATLAS_TILES[face];
        let mut crop = Crop { centre: [0.0; 2], scale: [0.0; 2] };
        for (axis, texels) in [(0, width as f32), (1, height as f32)] {
            // A margin of `MARGIN_TEXELS` of the widened rectangle's own texels, and at least that many across.
            let range = (high[axis] - low[axis]).max(2.0 * MARGIN_TEXELS / texels);
            let margin = MARGIN_TEXELS * range / (texels - 2.0 * MARGIN_TEXELS);
            let (from, to) = ((low[axis] - margin).max(-1.0), (high[axis] + margin).min(1.0));
            crop.centre[axis] = 0.5 * (from + to);
            crop.scale[axis] = 2.0 / (to - from);
        }
        crop
    })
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

    /// A square of two triangles in the plane `y = height`, `half` wide around the light's column.
    fn floor(height: f32, half: f32) -> Vec<[f32; 4]> {
        let corner = |x: f32, z: f32| [x, height, z, 1.0];
        let (a, b, c, d) = (corner(-half, -half), corner(half, -half), corner(half, half), corner(-half, half));
        vec![a, b, c, a, c, d]
    }

    fn contains(crop: &Crop, axis: usize, at: f32) -> bool {
        ((at - crop.centre[axis]) * crop.scale[axis]).abs() <= 1.0
    }

    #[test]
    fn the_tiles_fill_the_atlas_without_overlapping() {
        for (index, tile) in ATLAS_TILES.iter().enumerate() {
            let [x, y, width, height] = *tile;
            assert!(x + width <= ATLAS_SIZE[0] && y + height <= ATLAS_SIZE[1], "tile {index} leaves the atlas");
            for other in &ATLAS_TILES[index + 1..] {
                let [ox, oy, ow, oh] = *other;
                assert!(x + width <= ox || ox + ow <= x || y + height <= oy || oy + oh <= y, "tiles overlap");
            }
        }
        let texels: u32 = ATLAS_TILES.iter().map(|tile| tile[2] * tile[3]).sum();
        assert!(texels <= 6 * 1024 * 1024, "the tiles hold {texels} texels, more than six faces of 1024 square");
    }

    #[test]
    fn a_floor_under_the_light_fills_only_the_face_below_it() {
        let light = [0.0, 300.0, 0.0];
        let crops = face_crops(light, &floor(0.0, 200.0));
        assert!(crops[3].scale[0] > 0.0 && crops[3].scale[1] > 0.0);
        // 200 across at 300 down: the face's edge is at 300, so the floor spans two thirds of it.
        assert!(contains(&crops[3], 0, 2.0 / 3.0) && !contains(&crops[3], 0, 0.9));
        for face in [0, 1, 2, 4, 5] {
            assert!(crops[face].is_empty(), "face {face} holds no caster");
        }
    }

    #[test]
    fn a_wider_floor_reaches_the_side_faces_only_below_the_horizon() {
        let light = [0.0, 300.0, 0.0];
        let crops = face_crops(light, &floor(0.0, 900.0));
        for face in [0, 1, 4, 5] {
            let crop = &crops[face];
            assert!(!crop.is_empty());
            // The floor is below the light, so a face's up (y) never rises past the horizon.
            assert!(contains(crop, 1, -0.5) && !contains(crop, 1, 0.1), "face {face}: {crop:?}");
        }
        assert!(crops[2].is_empty());
    }

    #[test]
    fn a_triangle_behind_the_light_is_clipped_not_projected_through_it() {
        // One corner ahead of face 4 and two behind: the clipped part must stay finite and inside the face.
        let triangle = vec![[0.0, -50.0, 100.0, 1.0], [30.0, -50.0, -100.0, 1.0], [-30.0, -50.0, -100.0, 1.0]];
        let crops = face_crops([0.0, 0.0, 0.0], &triangle);
        let crop = &crops[4];
        assert!(!crop.is_empty());
        assert!(crop.scale.iter().all(|scale| scale.is_finite() && *scale >= 1.0));
        assert!(contains(crop, 1, -0.5), "the near corner lies at -0.5");
    }

    #[test]
    fn the_crop_keeps_a_margin_of_texels_around_the_casters() {
        let crops = face_crops([0.0, 300.0, 0.0], &floor(0.0, 200.0));
        let crop = &crops[3];
        let [_, _, width, _] = ATLAS_TILES[3];
        // Casters reach u = 2/3; the margin pushes the edge past it by about six texels of the crop's own.
        let edge = crop.centre[0] + 1.0 / crop.scale[0];
        let margin_texels = (edge - 2.0 / 3.0) * crop.scale[0] * width as f32 / 2.0;
        assert!((margin_texels - MARGIN_TEXELS).abs() < 0.1, "{margin_texels}");
    }
}
