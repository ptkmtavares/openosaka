//! HGM model records: geometry, materials, meshes, transforms and their scene hierarchy.
//! Byte layouts are confirmed; unclassified scalar meanings remain unknown.
use openosaka_content::model::NO_TEXTURE;
use std::collections::HashMap;

use super::{ErrorKind, FormatError, Reader};

#[derive(Debug)]
/// Parsed HGM scene: records grouped by kind, plus their source order.
pub struct Hgm<'a> {
    /// Geometry records in source order.
    pub geometries: Vec<Geometry<'a>>,
    /// Material records.
    pub materials: Vec<Material<'a>>,
    /// Mesh records, each listing its submeshes.
    pub meshes: Vec<Mesh<'a>>,
    /// Texture records.
    pub textures: Vec<Texture<'a>>,
    /// Transform records.
    pub transforms: Vec<Transform<'a>>,
    /// Scene-graph nodes.
    pub nodes: Vec<SceneNode<'a>>,
    /// Indices of the root nodes.
    pub roots: Vec<usize>,
    /// Every record in source order.
    pub record_order: Vec<RecordIndex>,
    consumed: usize,
}
impl Hgm<'_> {
    /// Number of input bytes consumed by parsing.
    pub fn consumed_bytes(&self) -> usize {
        self.consumed
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Position of one record inside its kind's table.
pub enum RecordIndex {
    /// Index into `Hgm::geometries`.
    Geometry(usize),
    /// Index into `Hgm::materials`.
    Material(usize),
    /// Index into `Hgm::meshes`.
    Mesh(usize),
    /// Index into `Hgm::textures`.
    Texture(usize),
    /// Index into `Hgm::transforms`.
    Transform(usize),
    /// Scene record: its root index plus where it sits in the file.
    Scene {
        /// Root index the scene record belongs to.
        root: usize,
        /// Byte offset of the scene record.
        offset: usize,
        /// Byte size of the scene record.
        total_size: usize,
    },
}

#[derive(Debug)]
/// One geometry record: a vertex stream with its index streams.
pub struct Geometry<'a> {
    /// Byte offset of the record in the source.
    pub offset: usize,
    /// Byte size of the whole record.
    pub total_size: usize,
    /// Geometry name, borrowed from the source.
    pub name: &'a str,
    /// Four floats stored before the vertex data; meaning UNKNOWN.
    pub prefix: [f32; 4],
    /// Header word; meaning UNKNOWN.
    pub unknown: u32,
    /// Header mask word; meaning not classified.
    pub mask: u32,
    /// Skip word; nonzero means the vertex data is absent (see `selected_vertices`).
    pub skip: u32,
    /// Vertex stride in bytes, if the record stores one.
    pub stride: Option<usize>,
    /// Vertex data, or the skipped payload.
    pub data: GeometryData<'a>,
}
#[derive(Debug)]
/// Vertex data of a geometry record, or a skipped payload.
pub enum GeometryData<'a> {
    /// Vertex data with its index streams.
    Vertices {
        /// Number of vertices.
        vertex_count: u32,
        /// Raw vertex bytes.
        vertex_bytes: &'a [u8],
        /// Index streams that reference the vertices.
        streams: Vec<IndexStream<'a>>,
    },
    /// Payload present but not used; the record was skipped.
    Skipped(&'a [u8]),
}
impl<'a> Geometry<'a> {
    /// Nonzero skip is preserved, but cannot be silently consumed as empty geometry.
    pub fn selected_vertices(&self) -> Result<&'a [u8], FormatError> {
        match self.data {
            GeometryData::Vertices { vertex_bytes, .. } => Ok(vertex_bytes),
            GeometryData::Skipped(_) => Err(at(self.offset, 0, ErrorKind::Unsupported, "geometry skip")),
        }
    }
}
#[derive(Debug)]
/// Index stream of a geometry record.
pub struct IndexStream<'a> {
    /// Byte offset of the stream in the source.
    pub offset: usize,
    /// Stream marker word; meaning UNKNOWN.
    pub marker: u32,
    /// Number of indices in the stream.
    pub index_count: u32,
    /// Raw little-endian u16 indices.
    pub index_bytes: &'a [u8],
}
impl IndexStream<'_> {
    /// Iterates the indices as u16 values.
    pub fn indices(&self) -> impl ExactSizeIterator<Item = u16> + '_ {
        self.index_bytes.as_chunks::<2>().0.iter().map(|bytes| u16::from_le_bytes([bytes[0], bytes[1]]))
    }
}

#[derive(Debug)]
/// One material record.
pub struct Material<'a> {
    /// Byte offset of the record in the source.
    pub offset: usize,
    /// Byte size of the whole record.
    pub total_size: usize,
    /// Material name.
    pub name: &'a str,
    /// Material type code, as stored.
    pub material_type: u32,
    /// Texture resource name referenced by the material.
    pub resource: &'a str,
    /// Offset of the resource reference in the source.
    pub resource_offset: usize,
    /// Material colour, as stored.
    pub rgba: [f32; 4],
    /// Optional trailing four floats; meaning UNKNOWN.
    pub extra: Option<[f32; 4]>,
    /// Bone names this material is weighted to.
    pub bone_names: Vec<&'a str>,
    /// Source offsets of each bone name.
    pub bone_offsets: Vec<usize>,
    /// Missing local bones must be resolved by the importing scene's loader.
    pub bone_indices: Vec<Option<usize>>,
    /// Dynamic descriptor bytes, if present.
    pub dynamic_descriptor: Option<&'a [u8]>,
    /// Offset of the dynamic descriptor, if present.
    pub descriptor_offset: Option<usize>,
    /// `__NOTEX__` is the source's explicit no-texture sentinel.
    pub texture_index: Option<usize>,
}
#[derive(Debug)]
/// One mesh record: a list of submeshes.
pub struct Mesh<'a> {
    /// Byte offset of the record in the source.
    pub offset: usize,
    /// Byte size of the whole record.
    pub total_size: usize,
    /// Mesh name.
    pub name: &'a str,
    /// Submeshes in source order.
    pub submeshes: Vec<Submesh<'a>>,
}
#[derive(Debug)]
/// Binding of one geometry to one material inside a mesh.
pub struct Submesh<'a> {
    /// Byte offset of the submesh in the source.
    pub offset: usize,
    /// Material name.
    pub material: &'a str,
    /// Geometry name.
    pub geometry: &'a str,
    /// Offset of the geometry reference in the source.
    pub geometry_offset: usize,
    /// Index of the material in `Hgm::materials`.
    pub material_index: usize,
    /// Index of the geometry in `Hgm::geometries`.
    pub geometry_index: usize,
}
#[derive(Debug)]
/// One texture record.
pub struct Texture<'a> {
    /// Byte offset of the record in the source.
    pub offset: usize,
    /// Byte size of the whole record.
    pub total_size: usize,
    /// Texture name.
    pub name: &'a str,
    /// Source image file name.
    pub filename: &'a str,
    /// Six header words; meaning UNKNOWN.
    pub fields: [u32; 6],
}
#[derive(Debug)]
/// One transform record.
pub struct Transform<'a> {
    /// Byte offset of the record in the source.
    pub offset: usize,
    /// Byte size of the whole record.
    pub total_size: usize,
    /// Transform name.
    pub name: &'a str,
    /// Attribute word; meaning UNKNOWN.
    pub attribute: u32,
    /// Nine transform scalars, as stored.
    pub scalars: [f32; 9],
    /// Optional twelve bind-pose floats; meaning UNKNOWN.
    pub bind_tail: Option<[f32; 12]>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// What a scene node refers to.
pub enum NodeReference {
    /// Index into `Hgm::transforms`.
    Transform(usize),
    /// Index into `Hgm::meshes`.
    Mesh(usize),
}
#[derive(Debug)]
/// One scene-graph node.
pub struct SceneNode<'a> {
    /// Byte offset of the node in the source.
    pub offset: usize,
    /// Node name.
    pub name: &'a str,
    /// Attribute word; meaning UNKNOWN.
    pub attribute: u32,
    /// Parent node index, if any.
    pub parent: Option<usize>,
    /// Child node indices.
    pub children: Vec<usize>,
    /// Transform or mesh this node refers to.
    pub reference: NodeReference,
}

fn at(offset: usize, tag: u32, kind: ErrorKind, field: &'static str) -> FormatError {
    FormatError { offset, tag: Some(tag), kind, field }
}

/// Parses an HGM file with no imported textures.
pub fn parse_hgm(bytes: &[u8]) -> Result<Hgm<'_>, FormatError> {
    parse_hgm_with_texture_imports(bytes, &[])
}

/// Parses an HGM whose materials may reference texture resources owned by an importing scene.
/// Imported references keep `texture_index` unset so the scene loader can resolve them.
pub fn parse_hgm_with_texture_imports<'a>(bytes: &'a [u8], imported_textures: &[&str]) -> Result<Hgm<'a>, FormatError> {
    let mut source = Reader::new(bytes, 0, None);
    let mut hgm = Hgm {
        geometries: Vec::new(),
        materials: Vec::new(),
        meshes: Vec::new(),
        textures: Vec::new(),
        transforms: Vec::new(),
        nodes: Vec::new(),
        roots: Vec::new(),
        record_order: Vec::new(),
        consumed: 0,
    };
    while source.remaining() != 0 {
        let offset = source.position();
        source.tag = None;
        let tag = source.u32("chunk tag")?;
        source.tag = Some(tag);
        let total_size = source.u32("chunk total size")? as usize;
        let payload_size = total_size
            .checked_sub(8)
            .ok_or_else(|| at(offset + 4, tag, ErrorKind::InvalidLength, "chunk total size"))?;
        let payload = source.take(payload_size, "chunk payload")?;
        let mut r = Reader::new(payload, offset + 8, Some(tag));
        let record = match tag {
            0 => {
                let index = hgm.geometries.len();
                hgm.geometries.push(parse_geometry(&mut r, offset, total_size)?);
                RecordIndex::Geometry(index)
            }
            1 => {
                let index = hgm.materials.len();
                hgm.materials.push(parse_material(&mut r, offset, total_size)?);
                RecordIndex::Material(index)
            }
            2 => {
                let name = r.string("mesh name")?;
                let count = r.count(8, "submesh count")?;
                let mut submeshes = Vec::new();
                for _ in 0..count {
                    let pair_offset = r.base + r.position();
                    let material = r.string("submesh material name")?;
                    let geometry_offset = r.base + r.position();
                    let geometry = r.string("submesh geometry name")?;
                    submeshes.push(Submesh {
                        offset: pair_offset,
                        material,
                        geometry,
                        geometry_offset,
                        material_index: 0,
                        geometry_index: 0,
                    });
                }
                let index = hgm.meshes.len();
                hgm.meshes.push(Mesh { offset, total_size, name, submeshes });
                RecordIndex::Mesh(index)
            }
            3 => {
                let name = r.string("texture resource name")?;
                let filename = r.string("texture filename")?;
                let mut fields = [0; 6];
                for field in &mut fields {
                    *field = r.u32("texture scalar")?;
                }
                let index = hgm.textures.len();
                hgm.textures.push(Texture { offset, total_size, name, filename, fields });
                RecordIndex::Texture(index)
            }
            4 | 11 => {
                let name = r.string("transform name")?;
                let attribute = r.u32("transform attribute")?;
                let scalars = r.floats("transform nine scalars")?;
                let bind_tail = if tag == 11 { Some(r.floats("bone bind tail")?) } else { None };
                let index = hgm.transforms.len();
                hgm.transforms.push(Transform { offset, total_size, name, attribute, scalars, bind_tail });
                RecordIndex::Transform(index)
            }
            10 => {
                let root = parse_node(&mut r, &mut hgm.nodes, None, 0)?;
                hgm.roots.push(root);
                RecordIndex::Scene { root, offset, total_size }
            }
            _ => return Err(at(offset, tag, ErrorKind::Unsupported, "chunk tag")),
        };
        r.finish()?;
        hgm.record_order.push(record);
    }
    resolve(&mut hgm, imported_textures)?;
    hgm.consumed = source.position();
    Ok(hgm)
}

fn parse_geometry<'a>(r: &mut Reader<'a>, offset: usize, total_size: usize) -> Result<Geometry<'a>, FormatError> {
    let name = r.string("geometry name")?;
    let prefix = r.floats("geometry prefix")?;
    let unknown = r.u32("geometry unknown")?;
    let mask = r.u32("geometry mask")?;
    let skip = r.u32("geometry skip")?;
    /// Bytes contributed by each geometry mask bit. Source: HGM geometry record layout.
    const SIZES: [usize; 15] = [12, 12, 12, 12, 16, 16, 4, 4, 4, 4, 16, 8, 8, 8, 8];
    /// Bits covered by the geometry field-size table above. Source: HGM geometry layout.
    const SUPPORTED_GEOMETRY_MASK: u32 = 0x7fff;
    let stride = if mask & !SUPPORTED_GEOMETRY_MASK == 0 {
        Some(SIZES.iter().enumerate().filter(|(bit, _)| mask & (1 << bit) != 0).map(|(_, size)| *size).sum())
    } else {
        None
    };
    let data = if skip != 0 {
        GeometryData::Skipped(r.take(r.remaining(), "skipped geometry payload")?)
    } else {
        let stride = stride.ok_or_else(|| r.error(ErrorKind::Unsupported, "geometry mask"))?;
        let vertex_count = r.u32("vertex count")?;
        let byte_count = (vertex_count as usize)
            .checked_mul(stride)
            .ok_or_else(|| r.error(ErrorKind::InvalidLength, "vertex byte count"))?;
        if stride == 0 && vertex_count != 0 {
            return Err(r.error(ErrorKind::InvalidPayload, "zero vertex stride"));
        }
        if byte_count.checked_add(4).is_none_or(|extent| extent > r.remaining()) {
            return Err(r.error(ErrorKind::InvalidLength, "vertex byte count"));
        }
        let vertex_bytes = r.take(byte_count, "vertex bytes")?;
        let stream_count = r.count(8, "index stream count")?;
        let mut streams = Vec::new();
        for _ in 0..stream_count {
            let stream_offset = r.base + r.position();
            let marker = r.u32("index stream marker")?;
            let index_count = r.count(2, "index count")?;
            let index_offset = r.base + r.position();
            let index_bytes = r.take(index_count * 2, "index bytes")?;
            for (index, bytes) in index_bytes.as_chunks::<2>().0.iter().enumerate() {
                if u32::from(u16::from_le_bytes([bytes[0], bytes[1]])) >= vertex_count {
                    return Err(at(index_offset + index * 2, 0, ErrorKind::InvalidReference, "geometry index"));
                }
            }
            streams.push(IndexStream { offset: stream_offset, marker, index_count: index_count as u32, index_bytes });
        }
        GeometryData::Vertices { vertex_count, vertex_bytes, streams }
    };
    Ok(Geometry { offset, total_size, name, prefix, unknown, mask, skip, stride, data })
}

fn parse_material<'a>(r: &mut Reader<'a>, offset: usize, total_size: usize) -> Result<Material<'a>, FormatError> {
    let name = r.string("material name")?;
    let type_offset = r.base + r.position();
    let material_type = r.u32("material type")?;
    if material_type > 7 {
        return Err(at(type_offset, 1, ErrorKind::Unsupported, "material type"));
    }
    let resource_offset = r.base + r.position();
    let resource = r.string("material resource")?;
    let rgba = r.floats("material RGBA")?;
    // Type 5 is observed in ROOM and six props with this tuple; the record layout carries it for all nonzero types.
    let extra = if material_type == 0 { None } else { Some(r.floats("material extra scalars")?) };
    let mut bone_names = Vec::new();
    let mut bone_offsets = Vec::new();
    if matches!(material_type, 2 | 3 | 4 | 6 | 7) {
        let count = r.count(4, "material bone count")?;
        for _ in 0..count {
            let bone_offset = r.base + r.position();
            let bone = r.string("material bone name")?;
            if bone_names.contains(&bone) {
                return Err(at(bone_offset, 1, ErrorKind::InvalidReference, "duplicate bone name"));
            }
            bone_names.push(bone);
            bone_offsets.push(bone_offset);
        }
    }
    let (dynamic_descriptor, descriptor_offset) = if matches!(material_type, 6 | 7) {
        let count_offset = r.base + r.position();
        let count = r.u32("dynamic descriptor byte count")? as usize;
        if !count.is_multiple_of(4) || count > r.remaining() {
            return Err(at(count_offset, 1, ErrorKind::InvalidLength, "dynamic descriptor byte count"));
        }
        let descriptor_offset = r.base + r.position();
        (Some(r.take(count, "dynamic descriptor")?), Some(descriptor_offset))
    } else {
        (None, None)
    };
    Ok(Material {
        offset,
        total_size,
        name,
        material_type,
        resource,
        resource_offset,
        rgba,
        extra,
        bone_names,
        bone_offsets,
        bone_indices: Vec::new(),
        dynamic_descriptor,
        descriptor_offset,
        texture_index: None,
    })
}

/// Deepest scene-node nesting `parse_node` accepts. Deeper trees are rejected so the recursion cannot exhaust the
/// stack. This is a loader guard, not a value from the original format.
const MAX_SCENE_DEPTH: usize = 256;

fn parse_node<'a>(
    r: &mut Reader<'a>,
    nodes: &mut Vec<SceneNode<'a>>,
    parent: Option<usize>,
    depth: usize,
) -> Result<usize, FormatError> {
    if depth > MAX_SCENE_DEPTH {
        return Err(r.error(ErrorKind::InvalidLength, "scene depth"));
    }
    let offset = r.base + r.position();
    let name = r.string("scene node name")?;
    let attribute_offset = r.base + r.position();
    let attribute = r.u32("scene node attribute")?;
    if !matches!(attribute, 2 | 4 | 11) {
        return Err(at(attribute_offset, 10, ErrorKind::Unsupported, "scene node attribute"));
    }
    let count = r.count(12, "scene child count")?;
    let index = nodes.len();
    nodes.push(SceneNode {
        offset,
        name,
        attribute,
        parent,
        children: Vec::new(),
        reference: NodeReference::Transform(0),
    });
    for _ in 0..count {
        let child = parse_node(r, nodes, Some(index), depth + 1)?;
        nodes[index].children.push(child);
    }
    Ok(index)
}

fn names<'a>(records: impl IntoIterator<Item = (&'a str, usize, u32)>) -> Result<HashMap<&'a str, usize>, FormatError> {
    let mut names = HashMap::new();
    for (index, (name, offset, tag)) in records.into_iter().enumerate() {
        if names.insert(name, index).is_some() {
            return Err(at(offset, tag, ErrorKind::InvalidReference, "duplicate name"));
        }
    }
    Ok(names)
}

fn resolve(hgm: &mut Hgm<'_>, imported_textures: &[&str]) -> Result<(), FormatError> {
    let geometries = names(hgm.geometries.iter().map(|v| (v.name, v.offset, 0)))?;
    let materials = names(hgm.materials.iter().map(|v| (v.name, v.offset, 1)))?;
    let meshes = names(hgm.meshes.iter().map(|v| (v.name, v.offset, 2)))?;
    let textures = names(hgm.textures.iter().map(|v| (v.name, v.offset, 3)))?;
    let transforms =
        names(hgm.transforms.iter().map(|v| (v.name, v.offset, if v.bind_tail.is_some() { 11 } else { 4 })))?;
    // Scene names have their own namespace: sharing a name with its target is required.
    names(hgm.nodes.iter().map(|v| (v.name, v.offset, 10)))?;
    for material in &mut hgm.materials {
        if material.resource != NO_TEXTURE {
            if let Some(&index) = textures.get(material.resource) {
                material.texture_index = Some(index);
            } else if !imported_textures.contains(&material.resource) {
                return Err(at(
                    material.resource_offset,
                    1,
                    ErrorKind::InvalidReference,
                    "material resource reference",
                ));
            }
        }
        // Part HGM palettes import names from the owning actor HGM. Absence here is
        // explicit, not an identity palette; the scene loader must resolve every name.
        for name in &material.bone_names {
            material.bone_indices.push(transforms.get(name).copied());
        }
    }
    for mesh in &mut hgm.meshes {
        for submesh in &mut mesh.submeshes {
            submesh.material_index = *materials
                .get(submesh.material)
                .ok_or_else(|| at(submesh.offset, 2, ErrorKind::InvalidReference, "mesh material reference"))?;
            submesh.geometry_index = *geometries.get(submesh.geometry).ok_or_else(|| {
                at(submesh.geometry_offset, 2, ErrorKind::InvalidReference, "mesh geometry reference")
            })?;
        }
    }
    for index in 0..hgm.nodes.len() {
        let node = &hgm.nodes[index];
        let reference = if node.attribute == 2 {
            NodeReference::Mesh(
                *meshes
                    .get(node.name)
                    .ok_or_else(|| at(node.offset, 10, ErrorKind::InvalidReference, "scene mesh reference"))?,
            )
        } else {
            NodeReference::Transform(
                *transforms
                    .get(node.name)
                    .ok_or_else(|| at(node.offset, 10, ErrorKind::InvalidReference, "scene transform reference"))?,
            )
        };
        if let Some(parent) = node.parent {
            let parent = &hgm.nodes[parent];
            if !transforms.contains_key(parent.name) {
                return Err(at(parent.offset, 10, ErrorKind::InvalidReference, "scene parent transform reference"));
            }
        }
        hgm.nodes[index].reference = reference;
    }
    Ok(())
}
