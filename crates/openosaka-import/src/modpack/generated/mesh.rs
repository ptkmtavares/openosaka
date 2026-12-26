//! The triangles of the generated models: boxes, revolved profiles (which the spheres, cylinders and cones are),
//! tubes, ribbons and flat quads, with unit normals that point out of closed shapes and counter-clockwise winding as
//! seen from the side the normal points to.

use std::f32::consts::TAU;

/// A point or direction.
pub(in crate::modpack) type Vec3 = [f32; 3];

/// Largest angle between two neighbouring pieces of a profile that still shade as one smooth surface, as the cosine of
/// 40 degrees: a sharper turn is a hard edge.
const SMOOTH_COSINE: f32 = 0.766;
/// Squared length under which a direction or a triangle's area vector counts as nothing.
const NEGLIGIBLE: f32 = 1e-12;

pub(in crate::modpack) fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(in crate::modpack) fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(in crate::modpack) fn scale(a: Vec3, k: f32) -> Vec3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

pub(in crate::modpack) fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(in crate::modpack) fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// `a` at length 1, or `None` when it has no direction.
pub(in crate::modpack) fn unit(a: Vec3) -> Option<Vec3> {
    let squared = dot(a, a);
    (squared > NEGLIGIBLE).then(|| scale(a, squared.sqrt().recip()))
}

/// Where something sits: a scale, then a rotation (`Rz * Ry * Rx`, as the game composes a node's), then a shift.
#[derive(Debug, Clone, Copy)]
pub(in crate::modpack) struct Placement {
    shift: Vec3,
    /// The rows of the rotation.
    rows: [Vec3; 3],
    scale: Vec3,
}

impl Placement {
    /// From a shift, Euler angles in radians and a scale whose parts are above 0.
    pub(in crate::modpack) fn new(shift: Vec3, [rx, ry, rz]: Vec3, scale: Vec3) -> Self {
        let ((sx, cx), (sy, cy), (sz, cz)) = (rx.sin_cos(), ry.sin_cos(), rz.sin_cos());
        let rows = [
            [cz * cy, cz * sy * sx - sz * cx, cz * sy * cx + sz * sx],
            [sz * cy, sz * sy * sx + cz * cx, sz * sy * cx - cz * sx],
            [-sy, cy * sx, cy * cx],
        ];
        Self { shift, rows, scale }
    }

    fn turn(&self, v: Vec3) -> Vec3 {
        [dot(self.rows[0], v), dot(self.rows[1], v), dot(self.rows[2], v)]
    }

    fn turn_back(&self, v: Vec3) -> Vec3 {
        std::array::from_fn(|axis| self.rows[0][axis] * v[0] + self.rows[1][axis] * v[1] + self.rows[2][axis] * v[2])
    }

    /// The point `p` of this thing, in the space around it.
    pub(in crate::modpack) fn point(&self, p: Vec3) -> Vec3 {
        add(self.turn([p[0] * self.scale[0], p[1] * self.scale[1], p[2] * self.scale[2]]), self.shift)
    }

    /// The point of this thing that lies at `p` in the space around it.
    pub(in crate::modpack) fn local_point(&self, p: Vec3) -> Vec3 {
        let turned = self.turn_back(sub(p, self.shift));
        std::array::from_fn(|axis| turned[axis] / self.scale[axis])
    }

    /// The unit normal, in this thing's space, of a surface whose normal around it is `n`.
    pub(in crate::modpack) fn local_normal(&self, n: Vec3) -> Vec3 {
        let turned = self.turn_back(n);
        unit(std::array::from_fn(|axis| turned[axis] * self.scale[axis])).unwrap_or(n)
    }
}

/// Indexed triangles with a normal and a texture coordinate per vertex.
#[derive(Debug, Default, Clone)]
pub(in crate::modpack) struct Mesh {
    pub(in crate::modpack) positions: Vec<Vec3>,
    pub(in crate::modpack) normals: Vec<Vec3>,
    pub(in crate::modpack) uvs: Vec<[f32; 2]>,
    pub(in crate::modpack) indices: Vec<u32>,
}

impl Mesh {
    fn vertex(&mut self, position: Vec3, normal: Vec3, uv: [f32; 2]) -> u32 {
        self.positions.push(position);
        self.normals.push(normal);
        self.uvs.push(uv);
        (self.positions.len() - 1) as u32
    }

    /// A triangle, unless two of its corners fall together (as at the pole of a sphere).
    fn triangle(&mut self, a: u32, b: u32, c: u32) {
        let at = |i: u32| self.positions[i as usize];
        let area = cross(sub(at(b), at(a)), sub(at(c), at(a)));
        if dot(area, area) > NEGLIGIBLE {
            self.indices.extend([a, b, c]);
        }
    }

    /// The bands between rows of `columns` vertices each, the first row at vertex `first`: along a row goes to the
    /// right and the next row is up, as seen from outside.
    fn bands(&mut self, first: u32, rows: u32, columns: u32) {
        for row in 0..rows.saturating_sub(1) {
            for column in 0..columns.saturating_sub(1) {
                let a = first + row * columns + column;
                let (b, d) = (a + 1, a + columns);
                self.triangle(a, b, d + 1);
                self.triangle(a, d + 1, d);
            }
        }
    }

    /// Adds `other`'s triangles.
    pub(in crate::modpack) fn append(&mut self, other: &Mesh) {
        let base = self.positions.len() as u32;
        self.positions.extend_from_slice(&other.positions);
        self.normals.extend_from_slice(&other.normals);
        self.uvs.extend_from_slice(&other.uvs);
        self.indices.extend(other.indices.iter().map(|index| index + base));
    }

    /// Moves the vertices with `point` and their normals with `normal`.
    pub(in crate::modpack) fn map(&mut self, point: impl Fn(Vec3) -> Vec3, normal: impl Fn(Vec3) -> Vec3) {
        for position in &mut self.positions {
            *position = point(*position);
        }
        for n in &mut self.normals {
            *n = normal(*n);
        }
    }

    /// Repeats the texture `u` times across and `v` times down.
    pub(in crate::modpack) fn repeat(&mut self, [u, v]: [f32; 2]) {
        for uv in &mut self.uvs {
            *uv = [uv[0] * u, uv[1] * v];
        }
    }

    /// Moves the mesh to where `placement` puts it.
    pub(in crate::modpack) fn place(&mut self, placement: &Placement) {
        self.map(|p| placement.point(p), |n| unit(placement.turn(n)).unwrap_or(n));
    }
}

/// A flat rectangle around `center` with the half edges `right` and `up`; its normal is `right x up` and the texture
/// stands upright on it.
pub(in crate::modpack) fn quad(mesh: &mut Mesh, center: Vec3, right: Vec3, up: Vec3) {
    let normal = unit(cross(right, up)).unwrap_or([0.0, 0.0, 1.0]);
    let corner = |x: f32, y: f32| add(center, add(scale(right, x), scale(up, y)));
    let a = mesh.vertex(corner(-1.0, -1.0), normal, [0.0, 1.0]);
    let b = mesh.vertex(corner(1.0, -1.0), normal, [1.0, 1.0]);
    let c = mesh.vertex(corner(1.0, 1.0), normal, [1.0, 0.0]);
    let d = mesh.vertex(corner(-1.0, 1.0), normal, [0.0, 0.0]);
    mesh.triangle(a, b, c);
    mesh.triangle(a, c, d);
}

/// A box of `size` around the origin.
pub(in crate::modpack) fn box_mesh(size: Vec3) -> Mesh {
    let [x, y, z] = scale(size, 0.5);
    let faces: [(Vec3, Vec3, Vec3); 6] = [
        ([x, 0.0, 0.0], [0.0, 0.0, -z], [0.0, y, 0.0]),
        ([-x, 0.0, 0.0], [0.0, 0.0, z], [0.0, y, 0.0]),
        ([0.0, y, 0.0], [x, 0.0, 0.0], [0.0, 0.0, -z]),
        ([0.0, -y, 0.0], [x, 0.0, 0.0], [0.0, 0.0, z]),
        ([0.0, 0.0, z], [x, 0.0, 0.0], [0.0, y, 0.0]),
        ([0.0, 0.0, -z], [-x, 0.0, 0.0], [0.0, y, 0.0]),
    ];
    let mut mesh = Mesh::default();
    for (center, right, up) in faces {
        quad(&mut mesh, center, right, up);
    }
    mesh
}

/// One point of a revolved profile: its radius and height, the normal in that half plane and the texture's `v`.
struct Ring {
    radius: f32,
    height: f32,
    normal: [f32; 2],
    v: f32,
}

/// The surface swept by turning the `[radius, height]` polyline `profile` about the y axis in `segments` steps. Either
/// end of the profile may come first: the normals point away from the region the profile and the axis enclose.
pub(in crate::modpack) fn lathe(profile: &[[f32; 2]], segments: u32) -> Mesh {
    let mut points = profile.to_vec();
    points.dedup();
    // Twice the signed area between the profile and the axis, counter-clockwise (outward) when positive.
    let closing = [[0.0, points.last().map_or(0.0, |p| p[1])], [0.0, points.first().map_or(0.0, |p| p[1])]];
    let outline = points.iter().chain(&closing);
    let area: f32 = outline.clone().zip(outline.cycle().skip(1)).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum();
    if area < 0.0 {
        points.reverse();
    }
    let mut length = Vec::with_capacity(points.len());
    let mut total = 0.0;
    for (i, point) in points.iter().enumerate() {
        if let Some(before) = i.checked_sub(1).and_then(|i| points.get(i)) {
            total += (point[0] - before[0]).hypot(point[1] - before[1]);
        }
        length.push(total);
    }
    let normals: Vec<[f32; 2]> = points
        .windows(2)
        .map(|pair| {
            let (dr, dy) = (pair[1][0] - pair[0][0], pair[1][1] - pair[0][1]);
            let size = dr.hypot(dy);
            [dy / size, -dr / size]
        })
        .collect();
    let mut mesh = Mesh::default();
    let mut rings: Vec<Ring> = Vec::new();
    for (i, pair) in points.windows(2).enumerate() {
        // The normal at an end of this piece: shared with the next piece over a soft turn, its own over a hard edge.
        let normal = |other: Option<usize>| {
            let own = normals[i];
            let Some(other) = other.and_then(|o| normals.get(o)) else { return own };
            if own[0] * other[0] + own[1] * other[1] < SMOOTH_COSINE {
                return own;
            }
            let sum = [own[0] + other[0], own[1] + other[1]];
            let size = sum[0].hypot(sum[1]);
            [sum[0] / size, sum[1] / size]
        };
        let v = |i: usize| 1.0 - length[i] / total.max(f32::MIN_POSITIVE);
        rings.clear();
        rings.push(Ring { radius: pair[0][0], height: pair[0][1], normal: normal(i.checked_sub(1)), v: v(i) });
        rings.push(Ring { radius: pair[1][0], height: pair[1][1], normal: normal(Some(i + 1)), v: v(i + 1) });
        let first = mesh.positions.len() as u32;
        for ring in &rings {
            for step in 0..=segments {
                let u = step as f32 / segments as f32;
                let (sin, cos) = (if step == segments { 0.0 } else { u * TAU }).sin_cos();
                // A pole turns its normal to the axis, where every side meets.
                let normal = if ring.radius == 0.0 && ring.normal[1].abs() > SMOOTH_COSINE {
                    [0.0, ring.normal[1].signum(), 0.0]
                } else {
                    [ring.normal[0] * sin, ring.normal[1], ring.normal[0] * cos]
                };
                mesh.vertex([ring.radius * sin, ring.height, ring.radius * cos], normal, [u, ring.v]);
            }
        }
        mesh.bands(first, 2, segments + 1);
    }
    mesh
}

/// A tube of `segments` sides along `points`, `radii` giving the radius at each, closed by flat ends when `caps`.
///
/// # Errors
///
/// Two points in a row fall together, or the path turns straight back.
pub(in crate::modpack) fn tube(points: &[Vec3], radii: &[f32], segments: u32, caps: bool) -> Result<Mesh, String> {
    let (tangents, lengths) = path(points)?;
    let total = lengths.last().copied().unwrap_or(1.0);
    let mut mesh = Mesh::default();
    let mut side = perpendicular(tangents[0]);
    let mut ends = Vec::new();
    for (i, (&point, &tangent)) in points.iter().zip(&tangents).enumerate() {
        side = unit(sub(side, scale(tangent, dot(side, tangent)))).unwrap_or_else(|| perpendicular(tangent));
        let other = cross(tangent, side);
        // How fast the radius grows along the path tilts the normals.
        let (from, to) = (i.saturating_sub(1), (i + 1).min(points.len() - 1));
        let taper = (radii[to] - radii[from]) / (lengths[to] - lengths[from]);
        for step in 0..=segments {
            let u = step as f32 / segments as f32;
            let (sin, cos) = (if step == segments { 0.0 } else { u * TAU }).sin_cos();
            let out = add(scale(side, cos), scale(other, sin));
            let normal = unit(sub(out, scale(tangent, taper))).unwrap_or(out);
            mesh.vertex(add(point, scale(out, radii[i])), normal, [u, 1.0 - lengths[i] / total]);
        }
        if i == 0 || i == points.len() - 1 {
            ends.push((i, side, other));
        }
    }
    mesh.bands(0, points.len() as u32, segments + 1);
    if caps {
        for (i, side, other) in ends {
            let outward = if i == 0 { scale(tangents[i], -1.0) } else { tangents[i] };
            let center = mesh.vertex(points[i], outward, [0.5, 0.5]);
            for step in 0..=segments {
                let (sin, cos) = (if step == segments { 0.0 } else { step as f32 / segments as f32 * TAU }).sin_cos();
                let out = add(scale(side, cos), scale(other, sin));
                mesh.vertex(add(points[i], scale(out, radii[i])), outward, [0.5 + 0.5 * cos, 0.5 - 0.5 * sin]);
            }
            for step in 0..segments {
                let (a, b) = (center + 1 + step, center + 2 + step);
                if i == 0 {
                    mesh.triangle(center, b, a);
                } else {
                    mesh.triangle(center, a, b);
                }
            }
        }
    }
    Ok(mesh)
}

/// A flat band of `width` along `points` that faces `facing` as far as the path lets it.
///
/// # Errors
///
/// Two points in a row fall together, the path turns straight back, or it runs along `facing`.
pub(in crate::modpack) fn ribbon(points: &[Vec3], width: f32, facing: Vec3) -> Result<Mesh, String> {
    let (tangents, lengths) = path(points)?;
    let total = lengths.last().copied().unwrap_or(1.0);
    let mut mesh = Mesh::default();
    for (i, (&point, &tangent)) in points.iter().zip(&tangents).enumerate() {
        let normal = unit(sub(facing, scale(tangent, dot(facing, tangent))))
            .ok_or("`facing` runs along the path: give the direction the flat side looks to")?;
        let half = scale(cross(normal, tangent), width * 0.5);
        let u = lengths[i] / total;
        mesh.vertex(sub(point, half), normal, [u, 1.0]);
        mesh.vertex(add(point, half), normal, [u, 0.0]);
    }
    for i in 0..points.len() as u32 - 1 {
        let a = i * 2;
        mesh.triangle(a, a + 2, a + 3);
        mesh.triangle(a, a + 3, a + 1);
    }
    Ok(mesh)
}

/// The unit direction of the path at each point and its length up to there.
fn path(points: &[Vec3]) -> Result<(Vec<Vec3>, Vec<f32>), String> {
    let mut pieces = Vec::with_capacity(points.len());
    let mut lengths = vec![0.0];
    for pair in points.windows(2) {
        let piece = sub(pair[1], pair[0]);
        pieces.push(unit(piece).ok_or("two `points` in a row are at the same place")?);
        lengths.push(lengths.last().copied().unwrap_or(0.0) + dot(piece, piece).sqrt());
    }
    let tangents = (0..points.len())
        .map(|i| {
            let before = i.checked_sub(1).and_then(|i| pieces.get(i));
            let after = pieces.get(i);
            let sum = add(before.copied().unwrap_or_default(), after.copied().unwrap_or_default());
            unit(sum).ok_or_else(|| "the path of `points` turns straight back".to_owned())
        })
        .collect::<Result<_, _>>()?;
    Ok((tangents, lengths))
}

/// A unit direction at a right angle to the unit `a`.
fn perpendicular(a: Vec3) -> Vec3 {
    let other = if a[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
    unit(cross(other, a)).unwrap_or([1.0, 0.0, 0.0])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// Every normal is unit, every triangle's winding agrees with its normals, and a closed mesh has each edge once in
    /// each direction and a positive volume (its normals point out).
    fn check(case: &str, mesh: &Mesh, closed: bool) {
        assert!(!mesh.indices.is_empty(), "{case}");
        assert!(mesh.normals.iter().all(|&n| (dot(n, n) - 1.0).abs() < 1e-4), "{case}: a normal is not unit");
        let key = |i: u32| mesh.positions[i as usize].map(|v| (v * 1000.0).round() as i64);
        let mut edges: HashMap<([i64; 3], [i64; 3]), i32> = HashMap::new();
        let mut volume = 0.0;
        for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
            let [pa, pb, pc] = [a, b, c].map(|i| mesh.positions[i as usize]);
            let face = cross(sub(pb, pa), sub(pc, pa));
            for i in [a, b, c] {
                assert!(dot(face, mesh.normals[i as usize]) > 0.0, "{case}: a face winds against its normal");
            }
            volume += dot(pa, cross(pb, pc)) / 6.0;
            for (from, to) in [(a, b), (b, c), (c, a)] {
                *edges.entry((key(from), key(to))).or_default() += 1;
            }
        }
        if closed {
            for (&(from, to), &count) in &edges {
                assert!(count == 1 && edges.get(&(to, from)) == Some(&1), "{case}: open at {from:?} {to:?}");
            }
            assert!(volume > 0.0, "{case}: inside out");
        }
    }

    #[test]
    fn every_shape_is_the_mesh_it_names() {
        let cylinder = [[0.0, -2.0], [3.0, -2.0], [1.0, 2.0], [0.0, 2.0]];
        let sphere: Vec<[f32; 2]> = (0..=8)
            .map(|i| {
                let (sin, cos) = (i as f32 / 8.0 * std::f32::consts::PI).sin_cos();
                [if i % 8 == 0 { 0.0 } else { sin * 2.0 }, -cos * 2.0]
            })
            .collect();
        let downwards: Vec<[f32; 2]> = cylinder.iter().rev().copied().collect();
        let bent = [[0.0, 0.0, 0.0], [0.0, 4.0, 0.0], [3.0, 6.0, 1.0]];
        for (case, mesh, closed) in [
            ("box", box_mesh([2.0, 3.0, 4.0]), true),
            ("cylinder", lathe(&cylinder, 12), true),
            ("cylinder from the top", lathe(&downwards, 12), true),
            ("cone", lathe(&[[0.0, 0.0], [3.0, 0.0], [0.0, 5.0]], 9), true),
            ("sphere", lathe(&sphere, 16), true),
            ("cup", lathe(&[[0.0, 0.0], [2.0, 0.0], [3.0, 4.0]], 8), false),
            ("tube", tube(&bent, &[1.0, 1.0, 0.5], 8, true).unwrap(), true),
            ("open tube", tube(&bent, &[1.0; 3], 8, false).unwrap(), false),
            ("ribbon", ribbon(&bent, 1.0, [0.0, 0.0, 1.0]).unwrap(), false),
        ] {
            check(case, &mesh, closed);
        }
    }

    #[test]
    fn a_path_that_cannot_be_swept_is_refused() {
        let twice = [[0.0; 3], [0.0; 3]];
        let back = [[0.0; 3], [0.0, 1.0, 0.0], [0.0; 3]];
        assert!(tube(&twice, &[1.0; 2], 8, true).unwrap_err().contains("`points`"));
        assert!(tube(&back, &[1.0; 3], 8, true).unwrap_err().contains("`points`"));
        assert!(ribbon(&[[0.0; 3], [0.0, 0.0, 2.0]], 1.0, [0.0, 0.0, 1.0]).unwrap_err().contains("`facing`"));
    }

    #[test]
    fn a_point_goes_out_of_a_placement_and_back() {
        let placement = Placement::new([1.0, 2.0, 3.0], [0.4, -1.1, 2.0], [2.0, 0.5, 3.0]);
        let point = [4.0, -5.0, 6.0];
        let back = placement.local_point(placement.point(point));
        assert!((0..3).all(|axis| (back[axis] - point[axis]).abs() < 1e-4), "{back:?}");
    }
}
