//! The types of a decoded model: its scene graph, materials, geometry, meshes and texture records.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// What a scene node points at: a transform or a mesh.
pub enum NodeReference {
    /// Index into `transforms`.
    Transform(usize),
    /// Index into `meshes`.
    Mesh(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// Node of the scene tree.
pub struct SceneNode {
    /// Node name.
    pub name: String,
    /// Attribute code from the source model.
    pub attribute: u32,
    /// Parent node index, if any.
    pub parent: Option<usize>,
    /// Child node indices.
    pub children: Vec<usize>,
    /// What the node places or draws.
    pub reference: NodeReference,
}

#[derive(Debug, Clone, PartialEq)]
/// A transform node: a name plus its transform scalars.
pub struct TransformNode {
    /// Transform name.
    pub name: String,
    /// Attribute code from the source model.
    pub attribute: u32,
    /// Nine transform scalars, as the source stores them.
    pub scalars: [f32; 9],
    /// Twelve extra bind-pose values, when the source has them.
    pub bind_tail: Option<[f32; 12]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Shader family a material is drawn with.
pub enum ShaderKind {
    /// Room geometry.
    Room,
    /// Static geometry.
    Static,
    /// Skinned geometry.
    Skinned,
    /// Dynamic geometry.
    Dynamic,
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// Cloth simulation data for a material.
pub struct ClothDef {
    /// Cloth kind code from the source.
    pub kind: u32,
    /// Vertex groups, as lists of vertex indices: `groups[g]` lists the link targets of vertex `g`, one group per vertex.
    /// Empty when the model lists none (`extras.openosaka.cloth.groups` absent): the solver then derives the links from the
    /// triangles of the geometry and welds the vertices an exporter split (`DynamicCloth::new`).
    pub groups: Vec<Vec<u32>>,
    /// Bone that drives the cloth dynamics.
    pub dynamics_bone: String,
}

#[derive(Debug, Clone, PartialEq)]
/// A material of the model.
pub struct MaterialDef {
    /// Material name.
    pub name: String,
    /// Shader family the material is drawn with.
    pub shader: ShaderKind,
    /// Source material type code.
    pub source_type: u32,
    /// Resource name the material resolves to.
    pub resource: String,
    /// The source's resource name: a [`TextureRecord::name`] of this model, a record of OSAKA (garments import
    /// OSAKA's textures), or `__NOTEX__`. GLBs without `extras.openosaka.resource` use [`Self::resource`].
    pub source_resource: String,
    /// Base color; `rgba[3]` is the alpha.
    pub rgba: [f32; 4],
    /// Second color, when the source has one.
    pub extra: Option<[f32; 4]>,
    /// Bone names for skinned materials, in palette order.
    pub bone_names: Vec<String>,
    /// Cloth data, when the material is simulated.
    pub cloth: Option<ClothDef>,
    /// Texture record name the material samples, if any.
    pub texture_name: Option<String>,
}

/// One texture record of the source model (`asset.extras.openosaka.textures`): the resource name materials and
/// texture clip channels use, its source file, the logical texture (`textures/<logical>.ktx2`) and the record words.
/// GLBs without the list get one record per glTF texture (`name` = `logical`, file `<logical>.tga`, zero words).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextureRecord {
    /// Resource name materials use to refer to this texture.
    pub name: String,
    /// Source file name.
    pub filename: String,
    /// Logical texture name, if the record has one.
    pub logical: Option<String>,
    /// Record words from the source.
    pub fields: [u32; 6],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Primitive topology of a geometry.
pub enum PrimitiveMode {
    /// Triangle strip.
    TriangleStrip,
    /// Independent triangles.
    Triangles,
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// Vertex and index data for one draw geometry.
pub struct GeometryDef {
    /// Geometry name.
    pub name: String,
    /// Number of vertices.
    pub vertex_count: u32,
    /// Packed vertex data.
    pub vertex_bytes: Vec<u8>,
    /// Packed little-endian u16 index data.
    pub index_bytes: Vec<u8>,
    /// Number of indices.
    pub index_count: u32,
    /// Primitive topology.
    pub mode: PrimitiveMode,
    /// Bytes per vertex.
    pub stride: u32,
    /// Attribute mask the vertex data follows.
    pub mask: u32,
}

impl GeometryDef {
    /// Vertex bytes of the geometry.
    pub fn selected_vertices(&self) -> &[u8] {
        &self.vertex_bytes
    }

    /// Indices decoded from the index bytes.
    pub fn indices(&self) -> impl ExactSizeIterator<Item = u16> + '_ {
        self.index_bytes.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes([b[0], b[1]]))
    }

    /// The triangles of the geometry as vertex indices, strips unrolled with their winding, the degenerate ones (a repeated
    /// index, what a strip uses to bridge two rows) dropped. An index past the vertices is kept: the caller decides.
    pub fn triangles(&self) -> Vec<[u32; 3]> {
        self.triangles_iter().collect()
    }

    /// Iterates the non-degenerate triangles without allocating an index list.
    pub fn triangles_iter(&self) -> impl Iterator<Item = [u32; 3]> + '_ {
        let strip = self.mode == PrimitiveMode::TriangleStrip;
        self.index_bytes
            .as_chunks::<2>()
            .0
            .windows(3)
            .step_by(if strip { 1 } else { 3 })
            .enumerate()
            .map(move |(index, words)| {
                let mut triangle = [
                    u32::from(u16::from_le_bytes(words[0])),
                    u32::from(u16::from_le_bytes(words[1])),
                    u32::from(u16::from_le_bytes(words[2])),
                ];
                if strip && index % 2 != 0 {
                    triangle.swap(0, 1);
                }
                triangle
            })
            .filter(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2])
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// One submesh: a material and a geometry of a mesh.
pub struct SubmeshDef {
    /// Name of the material this submesh uses.
    pub material: String,
    /// Name of the geometry this submesh draws.
    pub geometry: String,
    /// Index into `materials`.
    pub material_index: usize,
    /// Index into `geometries`.
    pub geometry_index: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// A named mesh made of submeshes.
pub struct MeshDef {
    /// Mesh name.
    pub name: String,
    /// Submeshes of the mesh.
    pub submeshes: Vec<SubmeshDef>,
}

#[derive(Debug, Clone, PartialEq)]
/// A decoded model: its scene graph, materials, geometry, meshes, and texture records.
pub struct ModelAsset {
    /// Model name.
    pub name: String,
    /// Scene nodes.
    pub nodes: Vec<SceneNode>,
    /// Transform nodes.
    pub transforms: Vec<TransformNode>,
    /// Materials.
    pub materials: Vec<MaterialDef>,
    /// Geometry buffers.
    pub geometries: Vec<GeometryDef>,
    /// Meshes.
    pub meshes: Vec<MeshDef>,
    /// Root node indices.
    pub roots: Vec<usize>,
    /// Texture records.
    pub textures: Vec<TextureRecord>,
    /// What the modern secondary physics reads about the model: `None` when the file carries no `extras.openosaka.physics` (the
    /// embedded base entry of its name applies, if any), `Some` when it does (even an empty one: it replaces that entry).
    pub physics: Option<crate::physics::PhysicsDef>,
}
