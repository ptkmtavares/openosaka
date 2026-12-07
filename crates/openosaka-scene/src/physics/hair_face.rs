//! The measured head skin used by modern loose hair, in the head joint's bind-local frame.
//!
//! Only triangles whose three vertices are carried most by the head joint belong to the surface. This excludes the neck
//! and other body parts without assuming which local axis points forward. The imported vertex normals supply the outward
//! direction, including on a face whose front points along a different axis in a mod.
use openosaka_core::math::{self, Mat4, Vec3};

#[derive(Clone, Copy)]
struct Vertex {
    position: Vec3,
    normal: Vec3,
}

struct Triangle {
    vertices: [Vertex; 3],
    bounds: Bounds,
}

impl Triangle {
    fn facing(&self, [a, b, c]: [f32; 3]) -> Vec3 {
        let [u, v, w] = self.vertices;
        math::add(math::add(math::scale(u.normal, a), math::scale(v.normal, b)), math::scale(w.normal, c))
    }

    /// Returns the fraction of head-local travel to an entering crossing and its interpolated local normal.
    fn crossing(&self, start: Vec3, travel: Vec3) -> Option<(f32, Vec3)> {
        let [a, b, c] = self.vertices.map(|vertex| vertex.position);
        let (ab, ac, from) = (math::sub(b, a), math::sub(c, a), math::sub(start, a));
        let cross = math::cross(travel, ac);
        let det = math::dot(ab, cross);
        if det == 0.0 {
            return None;
        }
        let u = math::dot(from, cross) / det;
        let cross = math::cross(from, ab);
        let v = math::dot(travel, cross) / det;
        let t = math::dot(ac, cross) / det;
        if u < 0.0 || v < 0.0 || u + v > 1.0 || !(0.0..=1.0).contains(&t) {
            return None;
        }
        let facing = self.facing([1.0 - u - v, u, v]);
        (math::dot(travel, facing) < 0.0).then_some((t, facing))
    }
}

#[derive(Clone, Copy)]
struct Bounds {
    min: Vec3,
    max: Vec3,
}

impl Bounds {
    fn union(self, other: Self) -> Self {
        Self {
            min: core::array::from_fn(|i| self.min[i].min(other.min[i])),
            max: core::array::from_fn(|i| self.max[i].max(other.max[i])),
        }
    }

    fn distance_squared(self, point: Vec3) -> f32 {
        let delta: Vec3 = core::array::from_fn(|i| (self.min[i] - point[i]).max(0.0).max(point[i] - self.max[i]));
        math::dot(delta, delta)
    }

    fn overlaps(self, other: Self) -> bool {
        (0..3).all(|i| self.min[i] <= other.max[i] && self.max[i] >= other.min[i])
    }
}

enum Node {
    Leaf { bounds: Bounds, start: usize, len: usize },
    Branch { bounds: Bounds, split: usize },
}

impl Node {
    fn bounds(&self) -> Bounds {
        match *self {
            Self::Leaf { bounds, .. } | Self::Branch { bounds, .. } => bounds,
        }
    }
}

/// Small leaves amortize the tree walk over a few triangle tests.
const LEAF_TRIANGLES: usize = 8;

/// A bounded triangle surface fitted once to the descriptor's weighted body mesh.
pub(crate) struct HairFace {
    triangles: Vec<Triangle>,
    nodes: Vec<Node>,
}

impl HairFace {
    /// Builds the head-local surface once from the rigid triangles of the already decoded body skin.
    pub(super) fn new(
        triangles: impl Iterator<Item = [(Vec3, Vec3); 3]>,
        bind: &Mat4,
        inverse_bind: &Mat4,
    ) -> Option<Self> {
        let mut triangles: Vec<_> = triangles
            .filter_map(|triangle| {
                let vertices = triangle.map(|(position, normal)| Vertex {
                    position: math::transform_position(position, bind),
                    normal: math::normalize(transpose_direction(normal, inverse_bind), f32::EPSILON),
                });
                let [a, b, c] = vertices;
                let area = math::cross(math::sub(b.position, a.position), math::sub(c.position, a.position));
                (math::dot(area, area) > 0.0).then(|| Triangle {
                    vertices,
                    bounds: Bounds {
                        min: core::array::from_fn(|i| a.position[i].min(b.position[i]).min(c.position[i])),
                        max: core::array::from_fn(|i| a.position[i].max(b.position[i]).max(c.position[i])),
                    },
                })
            })
            .collect();
        if triangles.is_empty() {
            return None;
        }
        let mut nodes = Vec::new();
        build(&mut nodes, &mut triangles, 0);
        Some(Self { triangles, nodes })
    }

    /// First entering crossing in head-local coordinates, as the displacement from `end` back to the surface and its normal.
    fn sweep(&self, start: Vec3, end: Vec3) -> Option<(Vec3, Vec3)> {
        let region = Bounds {
            min: core::array::from_fn(|i| start[i].min(end[i])),
            max: core::array::from_fn(|i| start[i].max(end[i])),
        };
        let travel = math::sub(end, start);
        let mut hit = None;
        self.first_hit(0, region, start, travel, &mut hit);
        hit.map(|(t, normal)| (math::scale(travel, t - 1.0), normal))
    }

    fn first_hit(&self, node: usize, region: Bounds, start: Vec3, travel: Vec3, hit: &mut Option<(f32, Vec3)>) {
        if !self.nodes[node].bounds().overlaps(region) {
            return;
        }
        match self.nodes[node] {
            Node::Leaf { start: first, len, .. } => {
                for triangle in &self.triangles[first..first + len] {
                    if triangle.bounds.overlaps(region)
                        && let Some(candidate) = triangle.crossing(start, travel)
                        && hit.is_none_or(|current| candidate.0 < current.0)
                    {
                        *hit = Some(candidate);
                    }
                }
            }
            Node::Branch { split, .. } => {
                self.first_hit(node + 1, region, start, travel, hit);
                self.first_hit(split, region, start, travel, hit);
            }
        }
    }

    fn nearest(&self, node: usize, query: &mut Nearest<'_>) {
        if self.nodes[node].bounds().distance_squared(query.local) > query.best * query.local_per_world_squared {
            return;
        }
        match self.nodes[node] {
            Node::Leaf { start, len, .. } => {
                for triangle in &self.triangles[start..start + len] {
                    if triangle.bounds.distance_squared(query.local) > query.best * query.local_per_world_squared {
                        continue;
                    }
                    // Use the world metric even with nonuniform scale or shear on the head.
                    let [a, b, c] = triangle.vertices.map(|vertex| {
                        if query.uniform_scale_squared.is_some() {
                            vertex.position
                        } else {
                            math::transform_normal(math::sub(vertex.position, query.local), query.forward)
                        }
                    });
                    let point = if query.uniform_scale_squared.is_some() { query.local } else { [0.0; 3] };
                    let (closest, weights) = closest_point(point, a, b, c);
                    let closest = math::sub(closest, point);
                    let distance = math::dot(closest, closest) * query.uniform_scale_squared.unwrap_or(1.0);
                    if distance > query.best {
                        continue;
                    }
                    let facing = triangle.facing(weights);
                    if math::dot(facing, facing) > f32::EPSILON {
                        query.best = distance;
                        query.result = Some((closest, facing));
                    }
                }
            }
            Node::Branch { split, .. } => {
                let (left, right) = (node + 1, split);
                let [first, next] = if self.nodes[left].bounds().distance_squared(query.local)
                    <= self.nodes[right].bounds().distance_squared(query.local)
                {
                    [left, right]
                } else {
                    [right, left]
                };
                self.nearest(first, query);
                self.nearest(next, query);
            }
        }
    }
}

struct Nearest<'a> {
    local: Vec3,
    forward: &'a Mat4,
    local_per_world_squared: f32,
    uniform_scale_squared: Option<f32>,
    best: f32,
    result: Option<(Vec3, Vec3)>,
}

/// Substep pose of the measured surface, shared by all probes.
pub(super) struct FaceFrame<'a> {
    forward: &'a Mat4,
    inverse: &'a Mat4,
    local_per_world_squared: f32,
    uniform_scale_squared: Option<f32>,
}

impl<'a> FaceFrame<'a> {
    /// Builds a frame from head-local to world and world to head-local transforms.
    pub(super) fn new(forward: &'a Mat4, inverse: &'a Mat4) -> Self {
        let axes: [Vec3; 3] = core::array::from_fn(|i| [inverse[4 * i], inverse[4 * i + 1], inverse[4 * i + 2]]);
        let [x, y, z] = axes.map(|axis| math::dot(axis, axis));
        let [xy, xz, yz] =
            [math::dot(axes[0], axes[1]), math::dot(axes[0], axes[2]), math::dot(axes[1], axes[2])].map(f32::abs);
        // Absolute row sums of the inverse Gram matrix bound local distance expansion.
        let local_per_world_squared = (x + xy + xz).max(y + xy + yz).max(z + xz + yz);
        let max_axis = x.max(y).max(z);
        let min_axis = x.min(y).min(z);
        // Affine interpolation accumulates f32 roundoff even for a rigid transform. Fit the fast metric only
        // within that roundoff; a scaled or sheared mod head uses exact world-space triangle distances.
        let tolerance = max_axis * f32::EPSILON * 32.0;
        let uniform_scale_squared =
            (min_axis > 0.0 && max_axis - min_axis <= tolerance && xy.max(xz).max(yz) <= tolerance)
                .then(|| max_axis.recip());
        Self { forward, inverse, local_per_world_squared, uniform_scale_squared }
    }

    /// Returns the world-space normal and signed gap at a world-space point, searching within `reach` world units.
    /// If supplied, `entered_local` is the previous point in head-local coordinates for a swept crossing.
    pub(super) fn contact(
        &self,
        face: &HairFace,
        point: Vec3,
        reach: f32,
        entered_local: Option<Vec3>,
    ) -> Option<(Vec3, f32)> {
        let local = math::transform_position(point, self.inverse);
        let (closest, facing) = if let Some((d, n)) = entered_local.and_then(|start| face.sweep(start, local)) {
            (math::transform_normal(d, self.forward), n)
        } else {
            let mut query = Nearest {
                local,
                forward: self.forward,
                local_per_world_squared: self.local_per_world_squared,
                uniform_scale_squared: self.uniform_scale_squared,
                best: reach * reach,
                result: None,
            };
            face.nearest(0, &mut query);
            let (closest, facing) = query.result?;
            let closest = if self.uniform_scale_squared.is_some() {
                math::transform_normal(closest, self.forward)
            } else {
                closest
            };
            (closest, facing)
        };
        let normal = math::normalize(transpose_direction(facing, self.inverse), f32::EPSILON);
        (normal != [0.0; 3]).then(|| (normal, -math::dot(closest, normal)))
    }
}

/// Packs a median-split tree in traversal order: the first child follows its parent, the second starts at `split`.
fn build(nodes: &mut Vec<Node>, triangles: &mut [Triangle], start: usize) {
    let Some(bounds) = triangles.iter().map(|t| t.bounds).reduce(Bounds::union) else { return };
    let node = nodes.len();
    nodes.push(Node::Leaf { bounds, start, len: triangles.len() });
    if triangles.len() > LEAF_TRIANGLES {
        let extent = math::sub(bounds.max, bounds.min);
        let axis = (0..3).fold(0, |axis, i| if extent[i] > extent[axis] { i } else { axis });
        let centre = |triangle: &Triangle| triangle.bounds.min[axis] + triangle.bounds.max[axis];
        let middle = triangles.len() / 2;
        triangles.select_nth_unstable_by(middle, |a, b| centre(a).total_cmp(&centre(b)));
        let (left, right) = triangles.split_at_mut(middle);
        build(nodes, left, start);
        let split = nodes.len();
        build(nodes, right, start + middle);
        nodes[node] = Node::Branch { bounds, split };
    }
}

/// Transforms a direction by the transpose of a matrix's linear part.
pub(super) fn transpose_direction(direction: Vec3, matrix: &Mat4) -> Vec3 {
    core::array::from_fn(|i| {
        let row = i * 4;
        math::dot(direction, [matrix[row], matrix[row + 1], matrix[row + 2]])
    })
}

/// Closest point and barycentric weights, including the edges and vertices of a triangle.
fn closest_point(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (Vec3, [f32; 3]) {
    let (ab, ac, ap) = (math::sub(b, a), math::sub(c, a), math::sub(p, a));
    let (d1, d2) = (math::dot(ab, ap), math::dot(ac, ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let bp = math::sub(p, b);
    let (d3, d4) = (math::dot(ab, bp), math::dot(ac, bp));
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (math::add(a, math::scale(ab, v)), [1.0 - v, v, 0.0]);
    }
    let cp = math::sub(p, c);
    let (d5, d6) = (math::dot(ab, cp), math::dot(ac, cp));
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (math::add(a, math::scale(ac, w)), [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (math::add(b, math::scale(math::sub(c, b), w)), [0.0, 1.0 - w, w]);
    }
    let inverse = 1.0 / (va + vb + vc);
    let (v, w) = (vb * inverse, vc * inverse);
    (math::add(math::add(a, math::scale(ab, v)), math::scale(ac, w)), [1.0 - v - w, v, w])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contact_is_bounded_and_uses_imported_facing_not_an_axis() {
        let face = HairFace::new(
            core::iter::once([[0.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 2.0]].map(|p| (p, [1.0, 0.0, 0.0]))),
            &math::IDENTITY,
            &math::IDENTITY,
        )
        .unwrap();
        let identity = math::IDENTITY;
        let frame = FaceFrame::new(&identity, &identity);
        let (normal, gap) = frame.contact(&face, [-0.2, 0.5, 0.5], 0.5, None).unwrap();
        assert!((normal[0] - 1.0).abs() < 1e-6);
        assert!((gap + 0.2).abs() < 1e-6);
        let (_, edge_gap) = frame.contact(&face, [-0.001, -0.19, 0.5], 0.5, None).unwrap();
        assert!((edge_gap + 0.001).abs() < 1e-6);
        assert!(frame.contact(&face, [-0.2, 3.0, 3.0], 0.5, None).is_none());
        let point = [-1.0, 0.5, 0.5];
        assert!(frame.contact(&face, point, 0.5, None).is_none());
        let (_, crossed) = frame.contact(&face, point, 0.5, Some([1.0, 0.5, 0.5])).unwrap();
        assert!((crossed + 1.0).abs() < 1e-6);

        let scaled = math::local_matrix(&[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 3.0, 0.5, 2.0]);
        let inverse = math::inverse(&scaled).unwrap();
        let frame = FaceFrame::new(&scaled, &inverse);
        let (_, gap) = frame.contact(&face, [-0.1, -0.15, 0.5], 0.2, None).unwrap();
        assert!((gap + 0.1).abs() < 1e-6);
    }
}
