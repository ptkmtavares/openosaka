//! The runtime's model in memory: what the reader builds from a glTF and what [`super::emit`] writes as a GLB.

use serde_json::{Map, Value};

/// What the runtime's GLB holds: the converters build it and [`emit`] writes it.
pub(in crate::modpack) struct Model {
    pub nodes: Vec<NodeOut>,
    /// Scene roots, in order (external bones included).
    pub roots: Vec<usize>,
    pub meshes: Vec<MeshOut>,
    pub materials: Vec<MatOut>,
    pub skin: Option<SkinOut>,
    pub textures: Vec<TexOut>,
    /// `asset.extras.openosaka.textures` of the input, kept verbatim.
    pub records: Option<Value>,
}

pub(in crate::modpack) enum Kind {
    Transform {
        rest: [f32; 9],
        attribute: u64,
    },
    Mesh(usize),
    /// A garment's placeholder for a bone of OSAKA's skeleton (`extras.openosaka.external_bone`).
    External,
}

pub(in crate::modpack) struct NodeOut {
    pub name: String,
    pub kind: Kind,
    pub children: Vec<usize>,
    /// `extras.openosaka.physics` of the input node, checked; written back as it came (the runtime decodes it).
    pub physics: Option<Value>,
    /// `extras.openosaka.light` of the input node, checked; written back as it came. A node with a mesh keeps it on its
    /// transform, whose x scale a clip can animate.
    pub light: Option<Value>,
}

pub(in crate::modpack) struct MeshOut {
    pub name: String,
    pub prims: Vec<PrimOut>,
}

/// `JOINTS_0` and `WEIGHTS_0` of a skinned primitive, one entry per vertex.
pub(in crate::modpack) type SkinData = (Vec<[u16; 4]>, Vec<[f32; 4]>);

pub(in crate::modpack) struct PrimOut {
    pub geometry: Option<String>,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub colors: Option<Vec<[f32; 4]>>,
    /// `JOINTS_0` and `WEIGHTS_0`.
    pub skin: Option<SkinData>,
    pub indices: Vec<u16>,
    pub strip: bool,
    pub material: usize,
    /// `extras.openosaka.influences` of the input.
    pub influences: Option<u64>,
    pub palette: Option<Value>,
}

pub(in crate::modpack) struct MatOut {
    pub name: String,
    pub rgba: [f32; 4],
    pub texture: Option<usize>,
    /// `extras.openosaka` (`shader` included).
    pub osaka: Map<String, Value>,
}

pub(in crate::modpack) struct SkinOut {
    /// Output node of each joint, in the input skin's order.
    pub joints: Vec<usize>,
    pub inverse_binds: Vec<[f32; 16]>,
}

pub(in crate::modpack) struct TexOut {
    /// The resource name under `textures/`.
    pub logical: String,
    pub ktx2: Vec<u8>,
}

/// A converted model: the GLB and the textures it needs (`textures/<name>` of the mod).
pub(in crate::modpack) struct Converted {
    pub glb: Vec<u8>,
    pub textures: Vec<(String, Vec<u8>)>,
}
