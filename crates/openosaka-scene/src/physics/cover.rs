//! What a garment covers: each vertex of the body skin under it, tied to the cloth that lies over it.
//!
//! A cloth point that looks for the nearest skin finds the wrong side of the body once it has crossed it, and holds itself
//! there. The question is asked from the skin instead: in the bind pose the ray along the normal of a body vertex meets the
//! triangle of cloth that covers it, whatever pose she is in when the garment is first worn. In every pose the line through the
//! vertex is followed from that triangle across the cloth to the one it meets now, and that one is held on the outside of the
//! vertex: a hip that swells between two points of the cloth lifts them, however far the cloth slid along it, and a skirt that
//! ended up inside the body is brought out on the side it belongs to.
//!
//! The hold is one-sided: the cloth may stand as far off the skin as it likes. Nothing is carried from one update to the next,
//! so no pose leaves it wrong. No allocation after the skin is found.
use openosaka_core::math::{self, Mat4, Vec3};

use super::body_skin::{BodySkin, SkinVertex, skin};
use super::colliders::Lengths;

/// Share of the room the cloth was modelled with over the skin that it keeps at least, up to the garment's skin offset: the
/// cloth may come closer than it was drawn, and a waist drawn close is not pushed wide. Source: modern tuning.
const KEPT_ROOM: f32 = 0.6;
/// Smallest part of a push the loose corners of a triangle are taken to share: one that hangs almost wholly from pins would
/// otherwise throw its one loose corner to make up for the corners that cannot move. Source: modern tuning.
const LEAST_GIVE: f32 = 0.2;
/// Start of the ray that looks for the cloth over a vertex, as a share of its reach: off the triangles of the vertex itself.
/// Source: modern tuning.
const RAY_START: f32 = 0.0025;
/// Most triangles the cloth slides along the skin from where it was modelled: from the hem to the hips of a skirt.
const MOST_SLID: usize = 12;
/// How far outside a triangle (as a weight) a line still meets it: a line through a shared edge meets one of the two.
const EDGE: f32 = 1e-4;

/// A garment in its bind pose, in the units of the mesh.
#[derive(Clone, Copy)]
pub(crate) struct Sheet<'a> {
    pub(crate) positions: &'a [Vec3],
    pub(crate) triangles: &'a [[u32; 3]],
    /// Per point: whether the physics moves it (a pin takes no push).
    pub(crate) loose: &'a [bool],
}

/// A body vertex and the cloth over it.
struct Patch {
    vertex: SkinVertex,
    /// The triangle that covers it in the bind pose.
    home: usize,
    /// The triangle that covers it now: where the next stage of this update looks first.
    now: usize,
    /// How far off the skin the cloth was modelled (world units).
    room: f32,
    /// The vertex and its normal in the pose of this update.
    at: Vec3,
    normal: Vec3,
    /// The cloth is too far off the vertex to reach it in the rest of this update.
    clear: bool,
}

/// The skin one garment covers.
#[derive(Default)]
pub(crate) struct Coverage {
    /// Found with the first update.
    patches: Option<Vec<Patch>>,
    /// The corners of each triangle of the garment, and the triangle across the edge that faces each corner.
    triangles: Vec<([usize; 3], [Option<usize>; 3])>,
    /// Per point: whether the physics moves it.
    loose: Vec<bool>,
}

/// A push that brings a triangle of the cloth out of the skin.
#[derive(Debug, PartialEq)]
pub(crate) struct Lift {
    pub(crate) corners: [usize; 3],
    pub(crate) normal: Vec3,
    /// How far each corner moves along the normal.
    pub(crate) steps: [f32; 3],
}

impl Coverage {
    /// Brings the skin under the garment `sheet` to the pose of `body`; the first call finds which skin that is.
    pub(super) fn prepare(&mut self, body: &BodySkin, sheet: Sheet<'_>) {
        if self.patches.is_none() {
            self.triangles = joined(sheet);
            self.loose = sheet.loose.to_vec();
        }
        for patch in self.patches.get_or_insert_with(|| find(body, sheet)) {
            (patch.at, patch.normal) = skin(body.palettes(), &patch.vertex);
            (patch.now, patch.clear) = (patch.home, false);
        }
    }

    /// How many vertices the garment is held outside of.
    pub(crate) fn len(&self) -> usize {
        self.patches.as_ref().map_or(0, Vec::len)
    }

    /// The push that brings the cloth at `points` over vertex `index` to its room outside the skin, at most `offset` off it;
    /// `None` when it stands there already or nothing covers the vertex now.
    pub(crate) fn lift(&mut self, index: usize, points: &[Vec3], offset: f32, lengths: &Lengths) -> Option<Lift> {
        let patch = self.patches.as_mut()?.get_mut(index)?;
        if patch.clear {
            return None;
        }
        let (now, gap, weights) = slide(&self.triangles, patch, points)?;
        patch.now = now;
        let corners = self.triangles[now].0;
        let short = offset.min(KEPT_ROOM * patch.room) - gap;
        if short <= 0.0 {
            patch.clear = -short > lengths.travel;
            return None;
        }
        // Farther inside than the cloth was ever outside: that is the cloth of the other side of the body.
        if short > lengths.cover_reach {
            return None;
        }
        let free: [f32; 3] = core::array::from_fn(|k| if self.loose[corners[k]] { weights[k] } else { 0.0 });
        let give: f32 = free.iter().map(|weight| weight * weight).sum();
        // Half the reach of a push: cloth that is deeper comes out over a few stages instead of being flung out at once.
        let step = (short / give.max(LEAST_GIVE)).min(0.5 * lengths.skin_push);
        (give > 0.0).then(|| Lift { corners, normal: patch.normal, steps: free.map(|weight| step * weight) })
    }

    /// The garment of one `triangle` over a skin vertex that stands still at `at`, for tests of the projection.
    #[cfg(test)]
    pub(crate) fn single(at: Vec3, normal: Vec3, triangle: [usize; 3], room: f32) -> Self {
        let vertex = SkinVertex::fixed(at, normal);
        Self {
            patches: Some(vec![Patch { vertex, home: 0, now: 0, room, at, normal, clear: false }]),
            triangles: vec![(triangle, [None; 3])],
            loose: vec![true; 1 + triangle.into_iter().max().unwrap_or(0)],
        }
    }
}

/// The triangle of the cloth that the line through the vertex of `patch` along its normal meets, looked for from the last
/// one over
/// the edges the line lies beyond: which it is, how far outside the skin it is there, and the weights of its corners. `None`
/// past
/// the border of the cloth.
fn slide(
    triangles: &[([usize; 3], [Option<usize>; 3])],
    patch: &Patch,
    points: &[Vec3],
) -> Option<(usize, f32, [f32; 3])> {
    let mut at = patch.now;
    for _ in 0..=MOST_SLID {
        let (corners, across) = triangles[at];
        let (gap, weights) = meet(patch.at, patch.normal, corners.map(|corner| points[corner]))?;
        let beyond = (1..3).fold(0, |least, k| if weights[k] < weights[least] { k } else { least });
        if weights[beyond] >= -EDGE {
            return Some((at, gap, weights));
        }
        at = across[beyond]?;
    }
    None
}

/// The corners of every triangle of the garment and its neighbours: two triangles are joined where their edges run between
/// the same
/// places, though a seam of the texture gave each its own points.
fn joined(sheet: Sheet<'_>) -> Vec<([usize; 3], [Option<usize>; 3])> {
    let place = |corner: usize| {
        let same =
            |other: &Vec3| math::length(math::sub(*other, sheet.positions[corner])) <= super::links::SEAM_REST_LENGTH;
        sheet.positions.iter().position(same).unwrap_or(corner)
    };
    let triangles: Vec<[usize; 3]> = joinable(sheet).collect();
    let places: Vec<[usize; 3]> = triangles.iter().map(|triangle| triangle.map(place)).collect();
    let edge = |of: usize, facing: usize| {
        let (a, b) = (places[of][(facing + 1) % 3], places[of][(facing + 2) % 3]);
        (a.min(b), a.max(b))
    };
    let across = |of: usize, facing: usize| {
        (0..triangles.len()).find(|&other| other != of && (0..3).any(|k| edge(other, k) == edge(of, facing)))
    };
    triangles
        .iter()
        .enumerate()
        .map(|(of, corners)| (*corners, core::array::from_fn(|facing| across(of, facing))))
        .collect()
}

/// The skin of `body` the garment `sheet` covers in the bind pose the two share. A vertex whose normal meets another part of
/// the
/// body before the cloth (the inside of a thigh) is not covered by that cloth.
fn find(body: &BodySkin, sheet: Sheet<'_>) -> Vec<Patch> {
    let mut patches = Vec::new();
    // Cloth that hangs wholly from pins stays where the body carries it.
    let loose: Vec<bool> = joinable(sheet).map(|triangle| triangle.iter().any(|&corner| sheet.loose[corner])).collect();
    for vertex in body.covered_vertices() {
        let scale = scale_of(&body.palettes()[usize::from(vertex.dominant())]);
        if scale <= 0.0 {
            continue;
        }
        let reach = body.lengths().cover_reach / scale;
        let normal = math::normalize(vertex.normal, f32::EPSILON);
        let from = math::add(vertex.position, math::scale(normal, RAY_START * reach));
        let ahead = |triangle| {
            let (distance, weights) = meet(from, normal, triangle)?;
            (distance > 0.0 && weights.iter().all(|&weight| weight >= 0.0)).then_some(distance)
        };
        let nearest = joinable(sheet)
            .enumerate()
            .filter_map(|(index, triangle)| Some((ahead(triangle.map(|corner| sheet.positions[corner]))?, index)))
            .filter(|(distance, _)| *distance <= reach)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((distance, home)) = nearest.filter(|&(_, home)| loose[home]) else { continue };
        // The body is searched last and only up to the first hit before the cloth: most vertices have no cloth over them,
        // and the body has many more triangles than a garment.
        if body.bind_triangles().filter_map(ahead).any(|hit| hit <= distance) {
            continue;
        }
        let room = distance * scale;
        patches.push(Patch { vertex: *vertex, home, now: home, room, at: [0.0; 3], normal, clear: false });
    }
    patches
}

/// The triangles of the garment whose corners exist, in the order [`joined`] keeps them.
fn joinable(sheet: Sheet<'_>) -> impl Iterator<Item = [usize; 3]> + '_ {
    sheet
        .triangles
        .iter()
        .map(|triangle| triangle.map(|index| index as usize))
        .filter(move |triangle| triangle.iter().all(|&corner| corner < sheet.positions.len()))
}

/// World units per unit of the mesh of a skinning palette.
fn scale_of(palette: &Mat4) -> f32 {
    math::length([palette[0], palette[1], palette[2]])
}

/// Where the line through `from` along `along` meets the plane of a triangle: how far along, and the weights of the corners
/// there,
/// one of them negative outside the triangle. `None` when the line runs in the plane.
fn meet(from: Vec3, along: Vec3, [a, b, c]: [Vec3; 3]) -> Option<(f32, [f32; 3])> {
    let (ab, ac) = (math::sub(b, a), math::sub(c, a));
    let p = math::cross(along, ac);
    let volume = math::dot(ab, p);
    if volume.abs() <= f32::MIN_POSITIVE {
        return None;
    }
    let off = math::sub(from, a);
    let q = math::cross(off, ab);
    let (u, v) = (math::dot(off, p) / volume, math::dot(along, q) / volume);
    Some((math::dot(ac, q) / volume, [1.0 - u - v, u, v]))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A strip of four triangles along X, 10 units each way, whose second square was given its own points at the seam.
    const POSITIONS: [Vec3; 8] = [
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 10.0],
        [10.0, 0.0, 0.0],
        [10.0, 0.0, 10.0],
        [10.0, 0.0, 0.0],
        [10.0, 0.0, 10.0],
        [20.0, 0.0, 0.0],
        [20.0, 0.0, 10.0],
    ];
    const TRIANGLES: [[u32; 3]; 4] = [[0, 1, 2], [2, 1, 3], [4, 5, 6], [6, 5, 7]];

    /// The cloth is followed over its edges and its seams to where it covers the vertex now, and no farther than its border.
    #[test]
    fn a_vertex_keeps_the_cloth_that_slides_over_it() {
        let triangles = joined(Sheet { positions: &POSITIONS, triangles: &TRIANGLES, loose: &[true; 8] });
        for (case, x, expected) in [
            ("home", 2.0, Some([0, 1, 2])),
            ("over an edge", 8.0, Some([2, 1, 3])),
            ("over the seam", 12.0, Some([4, 5, 6])),
            ("at the far end", 18.0, Some([6, 5, 7])),
            ("past the border", 22.0, None),
            ("before it", -2.0, None),
        ] {
            let (at, normal) = ([x, -3.0, 5.0], [0.0, 1.0, 0.0]);
            let patch =
                Patch { vertex: SkinVertex::fixed(at, normal), home: 0, now: 0, room: 3.0, at, normal, clear: false };
            let found = slide(&triangles, &patch, &POSITIONS);
            assert_eq!(found.map(|(at, ..)| triangles[at].0), expected, "{case}");
            if let Some((_, gap, weights)) = found {
                assert!((gap - 3.0).abs() < 1e-5, "{case}: the cloth is {gap} units off, not 3");
                assert!((weights.iter().sum::<f32>() - 1.0).abs() < 1e-5, "{case}: {weights:?}");
            }
        }
    }
}
