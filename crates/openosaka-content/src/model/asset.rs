//! The types of a decoded model: its scene graph, materials, geometry, meshes and texture records.

/// Source resource name denoting the game's untextured material.
pub const NO_TEXTURE: &str = "__NOTEX__";

/// Source material type of plain static geometry. Source: HGM material type word.
pub(crate) const SOURCE_TYPE_STATIC: u32 = 1;
/// Source material type of skinned geometry; the body skin reads it with four influences. Source: HGM material type word.
pub(crate) const SOURCE_TYPE_SKINNED: u32 = 4;
/// Source material type of room geometry. Source: HGM material type word.
pub(crate) const SOURCE_TYPE_ROOM: u32 = 5;
/// Source material type of dynamic cloth with two influence lanes per vertex. Source: HGM material type word.
pub(crate) const SOURCE_TYPE_CLOTH_TWO_LANES: u32 = 6;
/// Source material type of dynamic cloth with three influence lanes per vertex. Source: HGM material type word.
pub(crate) const SOURCE_TYPE_CLOTH_THREE_LANES: u32 = 7;

/// The vertex stride and influence lanes the scene's cloth solver reads for a dynamic source type: the two-lane type has
/// 56-byte vertices and the three-lane type 60-byte ones (`DynamicCloth::new` refuses any other layout). `None` for
/// every other source type.
pub(crate) const fn cloth_layout(source_type: u32) -> Option<ClothLayout> {
    match source_type {
        SOURCE_TYPE_CLOTH_TWO_LANES => Some(ClothLayout { stride: 56, lanes: 2 }),
        SOURCE_TYPE_CLOTH_THREE_LANES => Some(ClothLayout { stride: 60, lanes: 3 }),
        _ => None,
    }
}

/// Default transform attribute when a GLB does not provide one: the node is drawn (`0` hides it and what is under it).
/// Source: HGM node attribute.
pub(crate) const DEFAULT_ATTRIBUTE: u32 = 1;
/// Scene-node attribute used for a mesh. Source: HGM node attribute.
pub(crate) const MESH_ATTRIBUTE: u32 = 2;

/// The [`TransformNode::bind_tail`] of an affine inverse bind `matrix` (row-major, points as row vectors): the inverse
/// of `openosaka_core::math::bind_matrix`.
pub(crate) const fn bind_tail(m: &[f32; 16]) -> [f32; 12] {
    [m[0], m[4], m[8], m[12], m[1], m[5], m[9], m[13], m[2], m[6], m[10], m[14]]
}

/// Vertex stride in bytes and influence lanes per vertex of a dynamic source type.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ClothLayout {
    pub(crate) stride: u32,
    pub(crate) lanes: usize,
}

/// What a scene node points at: a transform or a mesh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeReference {
    /// Index into `transforms`.
    Transform(usize),
    /// Index into `meshes`.
    Mesh(usize),
}

/// Node of the scene tree.
#[derive(Debug, Clone, PartialEq, Eq)]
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

/// A transform node: a name plus its transform scalars.
#[derive(Debug, Clone, PartialEq)]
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

/// Shader family a material is drawn with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

/// Cloth simulation data for a material.
#[derive(Debug, Clone, PartialEq, Eq)]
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

/// A material of the model.
#[derive(Debug, Clone, PartialEq)]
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
    /// The mod shader that draws it (`extras.openosaka.effect`, `<mod>--<slug>`); a base model has none.
    pub effect: Option<String>,
    /// The textures its shader reads beside its own (`extras.openosaka.maps`), by logical name without `textures/`: at
    /// most [`MAX_MATERIAL_MAPS`](crate::shader::MAX_MATERIAL_MAPS).
    pub maps: Vec<String>,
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

/// Primitive topology of a geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimitiveMode {
    /// Triangle strip.
    TriangleStrip,
    /// Independent triangles.
    Triangles,
}

/// Vertex and index data for one draw geometry.
#[derive(Debug, Clone, PartialEq, Eq)]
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

/// One submesh: a material and a geometry of a mesh.
#[derive(Debug, Clone, PartialEq, Eq)]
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

/// A named mesh made of submeshes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeshDef {
    /// Mesh name.
    pub name: String,
    /// Submeshes of the mesh.
    pub submeshes: Vec<SubmeshDef>,
}

/// A decoded model: its scene graph, materials, geometry, meshes, and texture records.
#[derive(Debug, Clone, PartialEq)]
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
    /// The point lights of its nodes (`extras.openosaka.light`), in node order; a base model has none.
    pub lights: Vec<super::LightDef>,
}
