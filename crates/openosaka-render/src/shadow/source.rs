//! A geometry's vertices parsed once for the shadow casters, and the transforms that put them in the world.

use openosaka_content::VertexLayout;

/// Bone palette entries as the scene packs them: the three rows of a bone's 3x4 matrix, which turn a model-space point
/// into view space.
pub(crate) type BoneRows = [[f32; 4]; 3];

/// Each bone selector is the number of a register, and a bone matrix takes this many of them.
const REGISTERS_PER_BONE: usize = 3;

/// The vertices of a geometry that never change, in the form the per-frame transform reads. Built the first time the
/// geometry casts, and kept: the bytes behind it are the content's and a geometry's selectors, weights and positions
/// never change.
pub(crate) struct CasterSource {
    /// The model-space positions with `w` = 1.
    positions: Vec<[f32; 4]>,
    /// Per vertex and skin lane, the bone entry its selector names; lanes past the shader's count hold 0.
    bones: Vec<[u32; 4]>,
    /// Per vertex and skin lane, the weight; lanes past the shader's count hold 0.
    weights: Vec<[f32; 4]>,
    /// The skin lanes the shader reads, 0 for a geometry that is not skinned.
    lanes: usize,
    /// The palette entries a draw must have to hold every selector.
    entries: usize,
}

/// One bone's contribution to a skinned vertex: the model-space point `p` (with `w` = 1) times these columns is the
/// bone's view-to-world matrix applied to the bone's own transform of `p`, without the translation of the former.
pub(crate) type BoneColumns = [[f32; 4]; 4];

fn word(bytes: &[u8], offset: usize) -> f32 {
    f32::from_le_bytes([bytes[offset], bytes[offset + 1], bytes[offset + 2], bytes[offset + 3]])
}

impl CasterSource {
    /// Parses `count` vertices of `bytes`. `skin_lanes` is the lane count of the shader that draws a skinned geometry.
    /// The error names what is wrong with the vertices.
    pub(crate) fn build(bytes: &[u8], layout: &VertexLayout, skin_lanes: Option<usize>) -> Result<Self, &'static str> {
        let vertices = bytes.chunks_exact(layout.stride);
        let mut positions = Vec::new();
        positions.try_reserve(vertices.len()).map_err(|_| "vertex allocation failed")?;
        let mut source = Self { positions, bones: Vec::new(), weights: Vec::new(), lanes: 0, entries: 0 };
        if let Some(lanes) = skin_lanes {
            if layout.weights.map(|(_, count)| usize::from(count)) != Some(lanes) {
                return Err("skin layout does not match shader");
            }
            source.bones.try_reserve(vertices.len()).map_err(|_| "vertex allocation failed")?;
            source.weights.try_reserve(vertices.len()).map_err(|_| "vertex allocation failed")?;
            source.lanes = lanes;
        }
        for vertex in vertices {
            let p = [
                word(vertex, layout.position),
                word(vertex, layout.position + 4),
                word(vertex, layout.position + 8),
                1.0,
            ];
            if !p.iter().all(|value| value.is_finite()) {
                return Err("non-finite vertex position");
            }
            source.positions.push(p);
            let Some(lanes) = skin_lanes else { continue };
            let (weights_at, _) = layout.weights.ok_or("missing weights")?;
            let selectors = layout.selectors.ok_or("missing selectors")?;
            let mut bones = [0u32; 4];
            let mut weights = [0.0f32; 4];
            for lane in 0..lanes {
                let address = word(vertex, selectors + lane * 4);
                if !address.is_finite() || address < 0.0 || address.fract() != 0.0 || address > u32::MAX as f32 {
                    return Err("invalid bone selector");
                }
                let address = address as usize;
                if !address.is_multiple_of(REGISTERS_PER_BONE) {
                    return Err("unaligned bone selector");
                }
                let bone = address / REGISTERS_PER_BONE;
                source.entries = source.entries.max(bone + 1);
                bones[lane] = u32::try_from(bone).map_err(|_| "invalid bone selector")?;
                weights[lane] = word(vertex, weights_at + lane * 4);
            }
            source.bones.push(bones);
            source.weights.push(weights);
        }
        Ok(source)
    }

    /// Appends the positions moved by the 4x4 row-vector matrix `world`.
    pub(crate) fn place(&self, world: &[f32; 16], out: &mut Vec<[f32; 4]>) -> Result<(), &'static str> {
        let start = out.len();
        out.extend(self.positions.iter().map(|p| {
            std::array::from_fn(|axis| {
                p[0] * world[axis] + p[1] * world[4 + axis] + p[2] * world[8 + axis] + world[12 + axis]
            })
        }));
        finite(&out[start..])
    }

    /// Appends the positions skinned by `palette`, a view-space blend, and carried to the world by `view_to_world`.
    /// `columns` is scratch for the bones' composed matrices.
    ///
    /// The view-space point of a vertex is the weighted sum of its bones' rows applied to the model-space position, so
    /// the matrix that carries it to the world folds into each bone once, and a vertex then costs one multiply-add
    /// per lane and axis.
    pub(crate) fn skin(
        &self,
        palette: &[BoneRows],
        view_to_world: &[f32; 16],
        columns: &mut Vec<BoneColumns>,
        out: &mut Vec<[f32; 4]>,
    ) -> Result<(), &'static str> {
        if palette.len() < self.entries {
            return Err("bone selector outside palette");
        }
        columns.clear();
        columns.extend(palette.iter().take(self.entries).map(|rows| {
            // Column `j` of the product: its axis `a` is the sum over the view axes `k` of the matrix's
            // `view_to_world[4 * k + a]` times row `k`'s element `j`.
            std::array::from_fn(|j| {
                std::array::from_fn(|axis| {
                    if axis < 3 { (0..3).map(|k| view_to_world[4 * k + axis] * rows[k][j]).sum() } else { 0.0 }
                })
            })
        }));
        let shift = [view_to_world[12], view_to_world[13], view_to_world[14]];
        let start = out.len();
        let vertices = self.positions.iter().zip(&self.bones).zip(&self.weights);
        out.extend(vertices.map(|((p, bones), weights)| {
            let mut sum = [0.0f32; 4];
            for (&bone, &weight) in bones.iter().zip(weights).take(self.lanes) {
                // Every selector is below `entries`, and `columns` has that many.
                let bone = &columns[bone as usize];
                sum = std::array::from_fn(|axis| {
                    sum[axis]
                        + weight * (p[0] * bone[0][axis] + p[1] * bone[1][axis] + p[2] * bone[2][axis] + bone[3][axis])
                });
            }
            [sum[0] + shift[0], sum[1] + shift[1], sum[2] + shift[2], 1.0]
        }));
        finite(&out[start..])
    }
}

/// Whether every coordinate of `positions` is finite. Reads them all, so it vectorizes.
fn finite(positions: &[[f32; 4]]) -> Result<(), &'static str> {
    if positions.iter().fold(true, |ok, p| ok & p[0].is_finite() & p[1].is_finite() & p[2].is_finite()) {
        Ok(())
    } else {
        Err("non-finite world position")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout() -> VertexLayout {
        VertexLayout {
            stride: 52,
            position: 0,
            normal: 12,
            color: None,
            weights: Some((24, 2)),
            selectors: Some(32),
            uv: 48,
        }
    }

    fn vertex(position: [f32; 3], weights: [f32; 2], selectors: [f32; 2]) -> Vec<u8> {
        let mut bytes = vec![0u8; 52];
        let mut put = |at: usize, values: &[f32]| {
            for (index, value) in values.iter().enumerate() {
                bytes[at + index * 4..at + index * 4 + 4].copy_from_slice(&value.to_le_bytes());
            }
        };
        put(0, &position);
        put(24, &weights);
        put(32, &selectors);
        bytes
    }

    /// The blend the shader computes, step by step: the weighted view-space position, then the view-to-world matrix.
    fn reference(p: [f32; 3], blends: &[(f32, BoneRows)], view_to_world: &[f32; 16]) -> [f32; 3] {
        let mut view = [0.0f32; 3];
        for (weight, rows) in blends {
            for axis in 0..3 {
                view[axis] +=
                    weight * (rows[axis][0] * p[0] + rows[axis][1] * p[1] + rows[axis][2] * p[2] + rows[axis][3]);
            }
        }
        std::array::from_fn(|axis| {
            view[0] * view_to_world[axis]
                + view[1] * view_to_world[4 + axis]
                + view[2] * view_to_world[8 + axis]
                + view_to_world[12 + axis]
        })
    }

    #[test]
    fn a_skinned_vertex_lands_where_its_weighted_bones_and_the_view_put_it() {
        let palette: [BoneRows; 2] = [
            [[1.0, 0.0, 0.0, 2.0], [0.0, 0.0, -1.0, 0.5], [0.0, 1.0, 0.0, -3.0]],
            [[0.5, 0.5, 0.0, 1.0], [-0.5, 0.5, 0.0, 0.0], [0.0, 0.0, 2.0, 4.0]],
        ];
        // A turned and shifted view-to-world, with a translation the blend must add once, not once per bone.
        let view_to_world = [0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 10.0, 20.0, 30.0, 1.0];
        let p = [1.5, -2.0, 0.25];
        let mut bytes = vertex(p, [0.25, 0.75], [0.0, 3.0]);
        bytes.extend(vertex([0.0; 3], [1.0, 0.0], [3.0, 0.0]));
        let source = CasterSource::build(&bytes, &layout(), Some(2)).expect("valid vertices");
        let (mut columns, mut out) = (Vec::new(), Vec::new());
        source.skin(&palette, &view_to_world, &mut columns, &mut out).expect("finite");
        let expected = reference(p, &[(0.25, palette[0]), (0.75, palette[1])], &view_to_world);
        for axis in 0..3 {
            assert!((out[0][axis] - expected[axis]).abs() < 1e-4, "axis {axis}: {:?} vs {expected:?}", out[0]);
        }
        assert_eq!(out[0][3], 1.0);
        let expected = reference([0.0; 3], &[(1.0, palette[1])], &view_to_world);
        for axis in 0..3 {
            assert!((out[1][axis] - expected[axis]).abs() < 1e-4);
        }
    }

    #[test]
    fn a_selector_past_the_palette_is_refused() {
        let bytes = vertex([0.0; 3], [1.0, 0.0], [6.0, 0.0]);
        let source = CasterSource::build(&bytes, &layout(), Some(2)).expect("valid vertices");
        let palette = [[[0.0; 4]; 3]; 2];
        let identity = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
        let result = source.skin(&palette, &identity, &mut Vec::new(), &mut Vec::new());
        assert_eq!(result, Err("bone selector outside palette"));
    }

    #[test]
    fn selectors_that_name_no_bone_are_refused_when_the_geometry_is_parsed() {
        for selector in [1.0, -3.0, 4.5, f32::NAN] {
            let bytes = vertex([0.0; 3], [1.0, 0.0], [selector, 0.0]);
            assert!(CasterSource::build(&bytes, &layout(), Some(2)).is_err(), "{selector}");
        }
    }
}
