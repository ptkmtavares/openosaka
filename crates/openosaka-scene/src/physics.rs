//! Hair and cloth secondary motion, the source's solvers and the state the modern solvers of `secondary_physics` build on:
//!
//! - `hair`: the sixteen hair points, their nine links and the source's integration stage;
//! - `cloth`: the type-6 and type-7 dress, with the stage loop of the original dress (`cloth/source`), that of the modern
//!   dress (`cloth/modern`) and the links derived for a cloth that lists none (`cloth/derived`);
//! - `helper_colliders`: the six helper colliders the dress collides with, and the shared secondary force the leg helpers write;
//! - `links`: the distance link and the integration and constraint stages the hair and the dress share;
//! - `prepared`: the finished output of a garment, retained by a prepared scene and blended between two updates.
#![expect(
    clippy::needless_range_loop,
    clippy::neg_cmp_op_on_partial_ord,
    reason = "bit-exact source arithmetic: keep the original form"
)]

pub(crate) mod body_skin;
mod cloth;
pub(crate) mod colliders;
mod hair;
mod hair_face;
mod helper_colliders;
mod links;
pub(crate) mod modern_hair;
mod prepared;
mod solver;

pub use body_skin::BodyMesh;
pub use colliders::{BodyWitness, CapsuleView, GarmentCost, Penetration, SecondaryStats};

pub use cloth::{BodyEvent, ClothFrame, ClothUpdate, DynamicCloth};
pub(crate) use cloth::{CLOTH_TYPE6, CLOTH_TYPE7};
pub use hair::Hair;
pub(crate) use hair::{HAIR_ANCHORS, HAIR_BACK_FIRST, HAIR_BENDS, HAIR_SUBSTEPS, HAIR_TOPOLOGY};
pub use helper_colliders::{ColliderParents, DEFAULT_FORCE};
pub(crate) use helper_colliders::{HELPER_COUNT, source_colliders};
pub use prepared::PreparedCloth;

/// The epsilon the source passes to its vector normalization (`math::normalize`).
const NORMAL_EPSILON: f32 = 1.4210855e-14;
/// Offset basis of the 64-bit FNV-1a hash.
pub(crate) const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
/// Prime of the 64-bit FNV-1a hash.
pub(crate) const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
/// One third as the source rounds it: a cloth or body vertex stores each bone selector as the bone index times 3, so a
/// selector times this is the bone index.
pub(crate) const BONE_INDEX_RECIPROCAL: f32 = 0.33333334;

#[cfg(test)]
mod tests {
    //! Source-shaped rows, materials and parents the tests of the secondary motion build their garments from.
    use openosaka_content::{ClothDef, GeometryDef, MaterialDef, PrimitiveMode, ShaderKind};
    use openosaka_core::math::{self, Mat4, Vec3};

    use super::hair::Hair;
    use super::helper_colliders::{ColliderParents, helper_local};

    pub(super) fn hair_fixture() -> Hair {
        let initial = core::array::from_fn(|index| [index as f32, 0.0, 0.0]);
        let rest = [[0.0, 1.0, 0.0]; 16];
        Hair::new(initial, rest).unwrap()
    }

    pub(super) fn vertex(position: Vec3, weights: [f32; 3], bones: [u32; 3]) -> [f32; 15] {
        [
            position[0],
            position[1],
            position[2],
            0.0,
            1.0,
            0.0,
            weights[0],
            weights[1],
            weights[2],
            bones[0] as f32 * 3.0,
            bones[1] as f32 * 3.0,
            bones[2] as f32 * 3.0,
            0.0,
            0.0,
            0.0,
        ]
    }

    pub(super) fn vertex_bytes(rows: &[[f32; 15]]) -> Vec<u8> {
        rows.iter().flat_map(|row| row.iter().flat_map(|value| value.to_le_bytes())).collect()
    }

    /// A cloth material whose groups come from source descriptor words: per vertex, its link targets ended by
    /// `0xffffffff`.
    pub(super) fn material(material_type: u32, descriptor: &[u8]) -> MaterialDef {
        let mut groups = vec![Vec::new()];
        for word in descriptor.as_chunks::<4>().0.iter().map(|&bytes| u32::from_le_bytes(bytes)) {
            if word == u32::MAX {
                groups.push(Vec::new());
            } else {
                groups.last_mut().unwrap().push(word);
            }
        }
        groups.pop();
        MaterialDef {
            name: "cloth".into(),
            shader: ShaderKind::Dynamic,
            source_type: material_type,
            resource: "clothPink".into(),
            source_resource: "clothPink".into(),
            rgba: [1.0; 4],
            extra: Some([0.0; 4]),
            bone_names: vec!["DynamicsBone".into(), "koshi".into()],
            cloth: Some(ClothDef { kind: material_type, groups, dynamics_bone: "DynamicsBone".into() }),
            texture_name: None,
        }
    }

    pub(super) fn geometry(bytes: &[u8], stride: u32) -> GeometryDef {
        GeometryDef {
            name: "clothShape".into(),
            vertex_count: bytes.len() as u32 / stride,
            vertex_bytes: bytes.to_vec(),
            index_bytes: Vec::new(),
            index_count: 0,
            mode: PrimitiveMode::TriangleStrip,
            stride,
            mask: 0,
        }
    }

    pub(super) fn cloth_fixture(bytes: &[u8], descriptor: &[u8]) -> (GeometryDef, MaterialDef) {
        (geometry(bytes, 60), material(7, descriptor))
    }

    pub(super) fn words(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|value| value.to_le_bytes()).collect()
    }

    pub(super) fn identity_with_x(x: f32) -> Mat4 {
        let mut matrix = openosaka_core::math::identity();
        matrix[12] = x;
        matrix
    }

    pub(super) fn far_parents() -> ColliderParents {
        let mut matrix = openosaka_core::math::identity();
        matrix[13] = 1000.0;
        ColliderParents { koshi: matrix, leg_l1: matrix, leg_r1: matrix }
    }

    // Give one source helper a controlled world -Y direction, without changing
    // its serialized local TRS or any of the other five helpers.
    pub(super) fn helper_parent(index: usize, down: Vec3) -> Mat4 {
        let local = helper_local(index);
        let mut world = math::identity();
        world[4] = -down[0];
        world[5] = -down[1];
        world[6] = -down[2];
        world[13] = 1000.0;
        math::multiply(&math::inverse(&local).unwrap(), &world)
    }
}
