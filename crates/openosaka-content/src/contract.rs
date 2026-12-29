//! The model contract the scene relies on, checked wherever a model is assembled: the loader, and the
//! mod build for the layers it converts.

use crate::model::{
    ClothLayout, GeometryDef, MAX_PALETTE_JOINTS, MaterialDef, MeshDef, NodeReference, SOURCE_TYPE_SKINNED, SubmeshDef,
    cloth_layout,
};
use crate::physics::MAX_LOOSE_POINTS;
use crate::vertex::{ROOM, SKIN3, STATIC};
use crate::{ContentError, ModelAsset, Result};
use std::collections::HashSet;

/// The source type of the body material that the body skin of the collider world reads (`openosaka-scene`
/// `body_skin.rs`: `BODY_MATERIAL_TYPE`).
const BODY_TYPE: u32 = SOURCE_TYPE_SKINNED;
/// The vertex stride of the body geometry, four influence lanes (`BodySkin::new` refuses another stride).
const BODY_STRIDE: u32 = 64;

/// The 16 hair guide transforms OSAKA must define; the secondary-motion simulation drives them by name.
pub const HAIR_NAMES: [&str; 16] = [
    "hairMomiL",
    "hairMomiLm",
    "hairMomiLe",
    "hairMomiR",
    "hairMomiRm",
    "hairMomiRe",
    "hairBackLA",
    "hairBackLAe",
    "hairBackRA",
    "hairBackRAe",
    "hairBackLB",
    "hairBackLBe",
    "hairBackRB",
    "hairBackRBe",
    "hairBackC",
    "hairBackCe",
];

/// The suffix of the node of an item model that the TV shop shows and turns.
pub const HANDLING_SUFFIX: &str = "Handling";

/// Width and height of the card on the TV shop's name plate. Source: the `TV_ITEM` images of the original.
pub const CARD_SIZE: [u32; 2] = [256, 64];
/// The texture of a card of written lines. The importer writes it blank and the renderer composes the offered card into
/// it.
pub const CARD_TEXTURE: &str = "TV_CARD";
/// The texture that holds [`PRICE_GLYPHS`] side by side, in order.
pub const PRICE_GLYPHS_TEXTURE: &str = "TV_PRICE_GLYPHS";
/// The card rows a glyph of [`PRICE_GLYPHS_TEXTURE`] covers: its top and the first row below it.
pub const PRICE_ROWS: [u32; 2] = [24, 64];
/// The column of the card where the yen sign starts; the digits stand to its left. Source: the `TV_ITEM` images.
pub const PRICE_YEN_LEFT: u32 = 220;

/// One character of a card's price. Distances across the card are in tenths of a pixel where they are not whole
/// columns of the atlas: the original's digits stand 20.3 pixels apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PriceGlyph {
    /// The character.
    pub ch: char,
    /// Its columns in [`PRICE_GLYPHS_TEXTURE`], in pixels.
    pub width: u32,
    /// Where its ink starts within its cell, in tenths of a pixel.
    pub bearing: u32,
    /// The width of its cell, in tenths of a pixel; `0` for the yen sign, which stands at [`PRICE_YEN_LEFT`].
    pub advance: u32,
}

/// The characters a price is written with, in the order of the atlas. Source: fitted to the 95 `TV_ITEM` images.
pub const PRICE_GLYPHS: [PriceGlyph; 12] = [
    PriceGlyph { ch: '0', width: 19, bearing: 0, advance: 203 },
    PriceGlyph { ch: '1', width: 14, bearing: 35, advance: 203 },
    PriceGlyph { ch: '2', width: 20, bearing: 1, advance: 203 },
    PriceGlyph { ch: '3', width: 19, bearing: 0, advance: 203 },
    PriceGlyph { ch: '4', width: 19, bearing: 10, advance: 203 },
    PriceGlyph { ch: '5', width: 17, bearing: 19, advance: 203 },
    PriceGlyph { ch: '6', width: 19, bearing: 10, advance: 203 },
    PriceGlyph { ch: '7', width: 19, bearing: 10, advance: 203 },
    PriceGlyph { ch: '8', width: 18, bearing: 7, advance: 203 },
    PriceGlyph { ch: '9', width: 18, bearing: 11, advance: 203 },
    PriceGlyph { ch: ',', width: 8, bearing: 5, advance: 95 },
    PriceGlyph { ch: '円', width: 29, bearing: 0, advance: 0 },
];

/// The width of [`PRICE_GLYPHS_TEXTURE`]: the sum of the glyphs' columns.
pub const fn price_atlas_width() -> u32 {
    let mut width = 0;
    let mut at = 0;
    while at < PRICE_GLYPHS.len() {
        width += PRICE_GLYPHS[at].width;
        at += 1;
    }
    width
}

/// The material type the TV shop draws skinned parts of an item with. Source: HGM material type word.
const SHOP_SKIN_SOURCE_TYPE: u32 = 3;

/// The shader the TV shop draws a submesh of an item with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShopShader {
    /// Position, normal and UV.
    Static,
    /// Static with a vertex colour.
    Room,
    /// Skinned with three weights.
    Skin,
}

impl ShopShader {
    /// The shader for `geometry` drawn with `material`; `None` when the shop has none.
    pub fn of(geometry: &GeometryDef, material: &MaterialDef) -> Option<Self> {
        let stride = geometry.stride as usize;
        if stride == STATIC.1 {
            Some(Self::Static)
        } else if stride == ROOM.1 {
            Some(Self::Room)
        } else if (geometry.mask, stride) == SKIN3 && material.source_type == SHOP_SKIN_SOURCE_TYPE {
            Some(Self::Skin)
        } else {
            None
        }
    }
}

/// Checks that the TV shop can draw `model` as the model of an item it offers. The shop draws the meshes under the
/// `*Handling` node, or the whole model without one (`BODYBLADE` draws those under `bodyBlade`): each needs a
/// [`ShopShader`], and a skinned one is placed by its bones, which must be that node or below it.
///
/// # Errors
/// The first mesh or bone the shop could not draw.
pub fn validate_shop_model(model: &ModelAsset) -> Result<()> {
    let named = |name: &str| model.nodes.iter().position(|node| node.name == name);
    let handling = model.nodes.iter().position(|node| node.name.ends_with(HANDLING_SUFFIX));
    let group = if model.name == "BODYBLADE" { named("bodyBlade") } else { handling };
    let under = |mut node: usize, ancestor: usize| loop {
        if node == ancestor {
            break true;
        }
        let Some(parent) = model.nodes[node].parent else { break false };
        node = parent;
    };
    let refuse = |why: String| Err(ContentError::Contract(format!("model {}: {why}", model.name)));
    for (index, node) in model.nodes.iter().enumerate() {
        let NodeReference::Mesh(mesh) = node.reference else { continue };
        if group.is_some_and(|group| !under(index, group)) {
            continue;
        }
        let mesh = &model.meshes[mesh];
        for submesh in &mesh.submeshes {
            let geometry = &model.geometries[submesh.geometry_index];
            let material = &model.materials[submesh.material_index];
            let Some(shader) = ShopShader::of(geometry, material) else {
                return refuse(format!(
                    "the shop cannot draw mesh `{}` (vertex stride {}, material type {}): a skinned part needs three \
                     weights per vertex and `source_type` {SHOP_SKIN_SOURCE_TYPE}",
                    mesh.name, geometry.stride, material.source_type
                ));
            };
            let Some(handling) = handling else { continue };
            if shader != ShopShader::Skin {
                continue;
            }
            let outside = material.bone_names.iter().find(|bone| {
                !model.nodes.iter().enumerate().any(|(at, node)| {
                    matches!(node.reference, NodeReference::Transform(_)) && node.name == **bone && under(at, handling)
                })
            });
            if let Some(bone) = outside {
                return refuse(format!(
                    "the bone `{bone}` of mesh `{}` is not under `{}`, so the shop cannot place it; parent the skeleton \
                     to that node",
                    mesh.name, model.nodes[handling].name
                ));
            }
        }
    }
    Ok(())
}

/// The node of `OSAKA` that garment cloth is simulated around: it stands apart from her body.
pub const DYNAMICS_BONE: &str = "DynamicsBone";

/// `osakaRoot` instance scale: `0x418547ae` pushed three times at `0042e5b7/5bc/5c1`; the HGM rest scale is 1.
pub const OSAKA_ROOT_SCALE: [f32; 3] = [16.66; 3];

/// Names OSAKA must define for the scene contract: the actor root, the cloth anchor and the 16 hair
/// guide nodes.
pub fn validate_osaka_model(model: &ModelAsset) -> Result<()> {
    for required in ["osakaRoot", DYNAMICS_BONE].into_iter().chain(HAIR_NAMES) {
        if !model.nodes.iter().any(|node| node.name == required) {
            return Err(ContentError::Contract(format!(
                "{}: required contract node {required} is missing",
                model.name
            )));
        }
    }
    Ok(())
}

/// What the scene and the renderer assume of any model, whether it came from the base or from patches:
///
/// - every submesh points at an existing material and geometry;
/// - a material's bone palette has at most `MAX_PALETTE_JOINTS` slots (the shader constant block);
/// - when the model carries its own skeleton (a transform with an inverse bind matrix) every palette bone is a
///   joint of it. A model without one is a garment: its bones are `external_bone` placeholders that bind OSAKA's
///   skeleton, so they cannot be checked here;
/// - a cloth material either lists no `groups` (the solver derives its links from the geometry's triangles, so there must be
///   one, and its vertices' indices must exist) or has one group per vertex of each geometry it draws, every target a
///   vertex of it and at least one link; it has at most [`MAX_LOOSE_POINTS`] vertices and its `dynamics_bone` is in its
///   palette (the solver cannot pin or move anything otherwise); a type 6 or 7 material (what the scene simulates as a
///   garment) has the vertex layout the solver reads: 56 bytes (two influences) and 60 bytes (three);
/// - the mesh named as the body skin has the 64-byte, four-influence vertices of the body material the collider world reads;
/// - the model's own physics descriptor, when it has one, refers only to what the model has (see
///   [`PhysicsDef::validate`](crate::physics::PhysicsDef::validate)).
pub fn validate_model(model: &ModelAsset) -> Result<()> {
    let name = &model.name;
    check_unique_names(name, "geometry", model.geometries.iter().map(|geometry| geometry.name.as_str()))?;
    check_unique_names(name, "mesh", model.meshes.iter().map(|mesh| mesh.name.as_str()))?;
    check_palettes(model)?;
    let body = crate::physics::effective(model).body_mesh.as_deref();
    for mesh in &model.meshes {
        for submesh in &mesh.submeshes {
            check_submesh(model, mesh, submesh, body)?;
        }
    }
    if let Some(physics) = &model.physics {
        physics.validate(model)?;
    }
    Ok(())
}

/// Names that patches, volumes and clips resolve must be unambiguous.
fn check_unique_names<'a>(model: &str, kind: &str, names: impl Iterator<Item = &'a str>) -> Result<()> {
    let mut seen = HashSet::new();
    for item in names {
        if !seen.insert(item) {
            return Err(ContentError::Contract(format!("{model}: duplicate {kind} name {item:?}")));
        }
    }
    Ok(())
}

/// Palette size, dynamics bone and skin joints of every material.
fn check_palettes(model: &ModelAsset) -> Result<()> {
    let name = &model.name;
    let joints: HashSet<&str> =
        model.transforms.iter().filter(|t| t.bind_tail.is_some()).map(|t| t.name.as_str()).collect();
    for material in &model.materials {
        if material.bone_names.len() > MAX_PALETTE_JOINTS {
            return Err(ContentError::Contract(format!(
                "{name}/{}: palette of {} joints exceeds the {MAX_PALETTE_JOINTS}-joint limit",
                material.name,
                material.bone_names.len()
            )));
        }
        if let Some(cloth) = &material.cloth
            && !material.bone_names.contains(&cloth.dynamics_bone)
        {
            return Err(ContentError::Contract(format!(
                "{name}/{}: the cloth's dynamics bone {} is not in the material's palette (name a joint of the skin that some vertex weights, or the bone the garment hangs from)",
                material.name, cloth.dynamics_bone
            )));
        }
        if !joints.is_empty()
            && let Some(bone) = material.bone_names.iter().find(|bone| !joints.contains(bone.as_str()))
        {
            return Err(ContentError::Contract(format!(
                "{name}/{}: bone {bone} is not a skin joint of the model",
                material.name
            )));
        }
    }
    Ok(())
}

/// One submesh: its material and geometry exist, cloth and body strides match what the scene reads.
fn check_submesh(model: &ModelAsset, mesh: &MeshDef, submesh: &SubmeshDef, body: Option<&str>) -> Result<()> {
    let here = format!("{}/{}", model.name, mesh.name);
    let material = model.materials.get(submesh.material_index).ok_or_else(|| {
        ContentError::Contract(format!(
            "{here}: material index {} out of range ({} materials)",
            submesh.material_index,
            model.materials.len()
        ))
    })?;
    let geometry = model.geometries.get(submesh.geometry_index).ok_or_else(|| {
        ContentError::Contract(format!(
            "{here}: geometry index {} out of range ({} geometries)",
            submesh.geometry_index,
            model.geometries.len()
        ))
    })?;
    check_cloth(&here, material, geometry)?;
    if body.is_some_and(|body| body == mesh.name) && material.source_type == BODY_TYPE && geometry.stride != BODY_STRIDE
    {
        return Err(ContentError::Contract(format!(
            "{here}: the body skin reads {BODY_STRIDE}-byte vertices (four joint weights per vertex), {} ({}) has {} bytes: weight four joints per vertex, or set `extras.openosaka.influences` to 4 on the primitive",
            geometry.name, material.name, geometry.stride
        )));
    }
    Ok(())
}

/// The vertex count, stride, links and groups of a garment geometry.
fn check_cloth(here: &str, material: &MaterialDef, geometry: &GeometryDef) -> Result<()> {
    if material.cloth.is_some() && geometry.vertex_count as usize > MAX_LOOSE_POINTS {
        return Err(ContentError::Contract(format!(
            "{here}: cloth {} has {} vertices, at most {MAX_LOOSE_POINTS}",
            material.name, geometry.vertex_count
        )));
    }
    if let Some(ClothLayout { stride, lanes }) = cloth_layout(material.source_type)
        && geometry.stride != stride
    {
        return Err(ContentError::Contract(format!(
            "{here}: type {} cloth {} needs {stride}-byte vertices ({lanes} joint weights per vertex), {} has {} bytes: weight at most {lanes} joints per vertex, or set `extras.openosaka.influences` to {lanes} on the primitive",
            material.source_type, material.name, geometry.name, geometry.stride
        )));
    }
    let Some(cloth) = &material.cloth else { return Ok(()) };
    let linked = if cloth.groups.is_empty() {
        geometry.triangles_iter().any(|triangle| triangle.iter().all(|&index| index < geometry.vertex_count))
    } else {
        cloth.groups.iter().any(|group| !group.is_empty())
    };
    if !linked {
        return Err(ContentError::Contract(format!(
            "{here}: cloth {} has no link between vertices (`groups` lists no target and the geometry has no triangle to derive the links from)",
            material.name
        )));
    }
    if !cloth.groups.is_empty()
        && (cloth.groups.len() != geometry.vertex_count as usize
            || cloth.groups.iter().flatten().any(|&target| target >= geometry.vertex_count))
    {
        return Err(ContentError::Contract(format!(
            "{here}: cloth groups of {} do not match the {} vertices of {}",
            material.name, geometry.vertex_count, geometry.name
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{PrimitiveMode, ShaderKind};
    use crate::{SceneNode, TransformNode};

    /// An item with one mesh under `toyHandling` that binds `bone`, one of `hold` (below that node) and `stray` (beside
    /// it).
    fn item(bone: &str, mask: u32, stride: u32, source_type: u32) -> ModelAsset {
        let node = |name: &str, parent: Option<usize>, reference| SceneNode {
            name: name.into(),
            attribute: 1,
            parent,
            children: Vec::new(),
            reference,
        };
        let names = ["toyHandling", "hold", "stray"];
        ModelAsset {
            name: "TOY".into(),
            nodes: vec![
                node("toyHandling", None, NodeReference::Transform(0)),
                node("hold", Some(0), NodeReference::Transform(1)),
                node("stray", None, NodeReference::Transform(2)),
                node("shape", Some(0), NodeReference::Mesh(0)),
            ],
            transforms: names
                .map(|name| TransformNode { name: name.into(), attribute: 1, scalars: [0.0; 9], bind_tail: None })
                .into(),
            materials: vec![MaterialDef {
                name: "skin".into(),
                shader: ShaderKind::Skinned,
                source_type,
                resource: String::new(),
                source_resource: String::new(),
                rgba: [1.0; 4],
                extra: None,
                bone_names: vec![bone.into()],
                cloth: None,
                texture_name: None,
                effect: None,
                maps: Vec::new(),
            }],
            geometries: vec![GeometryDef {
                name: "shape".into(),
                vertex_count: 0,
                vertex_bytes: Vec::new(),
                index_bytes: Vec::new(),
                index_count: 0,
                mode: PrimitiveMode::Triangles,
                stride,
                mask,
            }],
            meshes: vec![MeshDef {
                name: "shape".into(),
                submeshes: vec![SubmeshDef {
                    material: "skin".into(),
                    geometry: "shape".into(),
                    material_index: 0,
                    geometry_index: 0,
                }],
            }],
            roots: vec![0, 2],
            textures: Vec::new(),
            physics: None,
            lights: Vec::new(),
        }
    }

    #[test]
    fn the_shop_refuses_an_item_it_could_not_draw() {
        let (mask, stride) = (SKIN3.0, SKIN3.1 as u32);
        assert!(validate_shop_model(&item("hold", mask, stride, SHOP_SKIN_SOURCE_TYPE)).is_ok());
        assert!(validate_shop_model(&item("stray", 0, STATIC.1 as u32, 1)).is_ok(), "a rigid mesh needs no bone");
        for (model, needle) in [
            (item("stray", mask, stride, SHOP_SKIN_SOURCE_TYPE), "bone `stray`"),
            (item("hold", mask, stride, SOURCE_TYPE_SKINNED), "material type 4"),
        ] {
            let error = validate_shop_model(&model).expect_err(needle).to_string();
            assert!(error.contains(needle), "{needle}: {error}");
        }
        let mut aside = item("stray", mask, stride, SHOP_SKIN_SOURCE_TYPE);
        aside.nodes[3].parent = Some(2);
        assert!(validate_shop_model(&aside).is_ok(), "the shop draws nothing outside the node");
    }
}
