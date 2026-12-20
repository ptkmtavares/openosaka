/// The most spheres a frame's deforming geometry is approximated with; the hybrid shader loops over all of them.
pub(crate) const MAX_SPHERES: usize = 32;

/// Approximates deforming geometry (an unindexed triangle list) with up to [`MAX_SPHERES`] spheres, `[x, y, z, r]`.
///
/// Triangles are split at the median of their centroids along the longest axis until each group is one of
/// [`MAX_SPHERES`]; a group's sphere sits at its box centre with the geometric mean of the half extents as radius, so
/// a limb's sphere follows its thickness rather than its length.
pub(crate) fn spheres(vertices: &[[f32; 4]]) -> Vec<[f32; 4]> {
    let mut scratch = SphereScratch::new();
    scratch.update(vertices);
    scratch.out
}

pub(crate) struct SphereScratch {
    centres: Vec<([f32; 3], usize)>,
    out: Vec<[f32; 4]>,
}

impl SphereScratch {
    pub(crate) fn new() -> Self {
        Self { centres: Vec::new(), out: Vec::with_capacity(MAX_SPHERES) }
    }

    pub(crate) fn update(&mut self, vertices: &[[f32; 4]]) -> &[[f32; 4]] {
        let triangles = vertices.as_chunks::<3>().0;
        self.centres.clear();
        self.centres.extend(
            triangles
                .iter()
                .enumerate()
                .map(|(index, [a, b, c])| (std::array::from_fn(|axis| (a[axis] + b[axis] + c[axis]) / 3.0), index)),
        );
        self.out.clear();
        split(&mut self.centres, triangles, MAX_SPHERES, &mut self.out);
        &self.out
    }
}

fn split(group: &mut [([f32; 3], usize)], triangles: &[[[f32; 4]; 3]], budget: usize, out: &mut Vec<[f32; 4]>) {
    if group.is_empty() {
        return;
    }
    if budget <= 1 || group.len() == 1 {
        let mut low = [f32::INFINITY; 3];
        let mut high = [f32::NEG_INFINITY; 3];
        for &(_, index) in group.iter() {
            for vertex in &triangles[index] {
                for axis in 0..3 {
                    low[axis] = low[axis].min(vertex[axis]);
                    high[axis] = high[axis].max(vertex[axis]);
                }
            }
        }
        let half: [f32; 3] = std::array::from_fn(|axis| 0.5 * (high[axis] - low[axis]));
        let radius = (half[0] * half[1] * half[2]).cbrt();
        out.push([0.5 * (low[0] + high[0]), 0.5 * (low[1] + high[1]), 0.5 * (low[2] + high[2]), radius]);
        return;
    }
    let mut low = [f32::INFINITY; 3];
    let mut high = [f32::NEG_INFINITY; 3];
    for (centre, _) in group.iter() {
        for axis in 0..3 {
            low[axis] = low[axis].min(centre[axis]);
            high[axis] = high[axis].max(centre[axis]);
        }
    }
    let axis = (0..3).max_by(|&a, &b| (high[a] - low[a]).total_cmp(&(high[b] - low[b]))).unwrap_or(0);
    let middle = group.len() / 2;
    group.select_nth_unstable_by(middle, |a, b| a.0[axis].total_cmp(&b.0[axis]));
    let (left, right) = group.split_at_mut(middle);
    split(left, triangles, budget / 2, out);
    split(right, triangles, budget - budget / 2, out);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad(centre: [f32; 3], half: f32) -> Vec<[f32; 4]> {
        let [x, y, z] = centre;
        vec![
            [x - half, y - half, z - half, 1.0],
            [x + half, y - half, z + half, 1.0],
            [x - half, y + half, z + half, 1.0],
            [x + half, y + half, z - half, 1.0],
            [x - half, y - half, z + half, 1.0],
            [x + half, y + half, z + half, 1.0],
        ]
    }

    #[test]
    fn no_sphere_bridges_two_separate_parts() {
        // Four parts far apart along x, each of sixteen small quads on a 4 x 4 grid.
        let mut vertices = Vec::new();
        for part in 0..4 {
            for cell in 0..16 {
                vertices.extend(quad([100.0 * part as f32 + (cell % 4) as f32, (cell / 4) as f32, 0.0], 0.5));
            }
        }
        let spheres = spheres(&vertices);
        assert_eq!(spheres.len(), MAX_SPHERES);
        for sphere in &spheres {
            let part = (sphere[0] / 100.0).round();
            assert!((0.0..4.0).contains(&part), "{sphere:?}");
            let offset = sphere[0] - 100.0 * part;
            assert!((-0.5..=3.5).contains(&offset) && sphere[3] <= 2.5, "{sphere:?}");
        }
    }

    #[test]
    fn no_geometry_has_no_spheres() {
        assert!(spheres(&[]).is_empty());
    }
}
