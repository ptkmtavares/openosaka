//! Models `mod build` makes from text: a tree of named nodes with meshes and a table of materials become the same GLB
//! the model converter writes for a glTF, proven by the same loader. [`shapes`] reads `*.shapes.toml`; the particles
//! build their nodes here too.

pub(in crate::modpack) mod mesh;
pub(in crate::modpack) mod shapes;

use self::mesh::{Mesh, Vec3};
use super::build::{Input, Output, content_error, source_extension};
use super::model_in::ir::{Kind, MatOut, MeshOut, Model, NodeOut, PrimOut, TexOut};
use super::model_in::write_model;
use super::texture_in::convert_texture_bytes;
use super::{lint, reject};
use crate::Result;
use crate::original::tga::TexturePixels;
use crate::texture::encode_texture;
use openosaka_content::Places;
use serde_json::{Map, Value, json};

/// Where the room camera stands on the floor plan (x, z): it only turns and zooms from there, so a flat sprite that
/// faces this point faces the player.
const ROOM_EYE: [f32; 2] = [950.0, 850.0];
/// About the height the camera looks from, for ordering what is drawn blended from far to near.
const ROOM_EYE_HEIGHT: f32 = 600.0;
/// Largest coordinate or length in room units, as for a place or a decoration.
pub(in crate::modpack) const MAX_COORDINATE: f32 = 10_000.0;
/// Side of the built-in soft dot, in pixels.
const DOT_SIDE: u32 = 32;

/// The turn about the upright axis, in radians, that points a sprite's face (+z) at the room camera from `at`.
pub(in crate::modpack) fn facing_camera(at: Vec3) -> f32 {
    (ROOM_EYE[0] - at[0]).atan2(ROOM_EYE[1] - at[2])
}

/// How far `at` is from the room camera, squared: what is farther is drawn first.
pub(in crate::modpack) fn camera_distance(at: Vec3) -> f32 {
    let delta = mesh::sub([ROOM_EYE[0], ROOM_EYE_HEIGHT, ROOM_EYE[1]], at);
    mesh::dot(delta, delta)
}

/// One material of a generated model.
#[derive(Debug, Clone)]
pub(in crate::modpack) struct Material {
    pub(in crate::modpack) name: String,
    pub(in crate::modpack) rgba: [f32; 4],
    /// The logical name under `textures/`.
    pub(in crate::modpack) image: Option<String>,
    /// Colour added to the light of the room: white shows the material's own colour whatever the light.
    pub(in crate::modpack) glow: [f32; 3],
    /// The shader of the mod that draws it.
    pub(in crate::modpack) effect: Option<String>,
}

/// One node of a generated model.
#[derive(Debug, Clone)]
pub(in crate::modpack) struct Node {
    pub(in crate::modpack) name: String,
    /// Index of the parent in the list; `None` for a root.
    pub(in crate::modpack) parent: Option<usize>,
    /// Translation, Euler angles in radians and scale.
    pub(in crate::modpack) rest: [f32; 9],
    /// What the node draws: a mesh per material index. The mesh goes into a node `<name>Shape` below this one, so the
    /// node always keeps a transform a clip can move or hide.
    pub(in crate::modpack) parts: Vec<(usize, Mesh)>,
    /// The `light` block of the node ([`openosaka_content::model::LightDef`]).
    pub(in crate::modpack) light: Option<Value>,
}

impl Node {
    /// A node at rest at its parent's origin, with nothing to draw.
    pub(in crate::modpack) fn new(name: String, parent: Option<usize>) -> Self {
        Self { name, parent, rest: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0], parts: Vec::new(), light: None }
    }

    /// Adds `mesh` to what the node draws with `material`.
    pub(in crate::modpack) fn draw(&mut self, material: usize, mesh: &Mesh) {
        match self.parts.iter_mut().find(|(used, _)| *used == material) {
            Some((_, part)) => part.append(mesh),
            None => self.parts.push((material, mesh.clone())),
        }
    }
}

/// The GLB of the model `name` made of `nodes` (every parent comes before its children in the hierarchy, in any order
/// in the list, without cycles) and `materials`.
pub(in crate::modpack) fn model_glb(name: &str, nodes: Vec<Node>, materials: &[Material]) -> Result<Vec<u8>> {
    let mut textures: Vec<TexOut> = Vec::new();
    let mut gl_materials = Vec::with_capacity(materials.len());
    for material in materials {
        let texture = material.image.as_ref().map(|logical| {
            textures.iter().position(|texture| &texture.logical == logical).unwrap_or_else(|| {
                // The GLB only names the image; the layer holds it under `textures/`.
                textures.push(TexOut { logical: logical.clone(), ktx2: Vec::new() });
                textures.len() - 1
            })
        });
        let mut osaka = Map::new();
        osaka.insert("shader".into(), json!("static"));
        if material.glow != [0.0; 3] {
            let [r, g, b] = material.glow;
            osaka.insert("extra".into(), json!([r, g, b, 0.0]));
        }
        if let Some(effect) = &material.effect {
            osaka.insert("effect".into(), Value::from(effect.as_str()));
        }
        gl_materials.push(MatOut { name: material.name.clone(), rgba: material.rgba, texture, osaka });
    }

    let mut children = vec![Vec::new(); nodes.len()];
    let mut roots = Vec::new();
    for (i, node) in nodes.iter().enumerate() {
        match node.parent {
            Some(parent) => children[parent].push(i),
            None => roots.push(i),
        }
    }
    let mut nodes: Vec<Option<Node>> = nodes.into_iter().map(Some).collect();
    let mut out: Vec<NodeOut> = Vec::new();
    let mut meshes = Vec::new();
    let mut out_roots = Vec::new();
    // Depth first, so that the draw order within one depth follows the list.
    let mut pending: Vec<(usize, Option<usize>)> = roots.iter().rev().map(|&root| (root, None)).collect();
    while let Some((index, parent)) = pending.pop() {
        let Some(node) = nodes[index].take() else { continue };
        let at = out.len();
        out.push(NodeOut {
            name: node.name.clone(),
            kind: Kind::Transform { rest: node.rest, attribute: 1 },
            children: Vec::new(),
            physics: None,
            light: node.light,
        });
        match parent {
            Some(parent) => {
                let parent: &mut NodeOut = &mut out[parent];
                parent.children.push(at);
            }
            None => out_roots.push(at),
        }
        if !node.parts.is_empty() {
            let shape = format!("{}Shape", node.name);
            let mut prims = Vec::with_capacity(node.parts.len());
            for (material, part) in node.parts {
                prims.push(primitive(name, &node.name, material, part)?);
            }
            let shape_node = out.len();
            out.push(NodeOut {
                name: shape.clone(),
                kind: Kind::Mesh(meshes.len()),
                children: Vec::new(),
                physics: None,
                light: None,
            });
            out[at].children.push(shape_node);
            meshes.push(MeshOut { name: shape, prims });
        }
        pending.extend(children[index].iter().rev().map(|&child| (child, Some(at))));
    }
    let model =
        Model { nodes: out, roots: out_roots, meshes, materials: gl_materials, skin: None, textures, records: None };
    write_model(name, &model)
}

fn primitive(model: &str, node: &str, material: usize, mesh: Mesh) -> Result<PrimOut> {
    let limit = usize::from(u16::MAX);
    if mesh.positions.len() > limit {
        return Err(reject(format!(
            "{model}: node `{node}` draws {} vertices with one material, at most {limit}: use fewer `segments` or \
             split the node",
            mesh.positions.len()
        )));
    }
    Ok(PrimOut {
        geometry: None,
        positions: mesh.positions,
        normals: mesh.normals,
        uvs: mesh.uvs,
        colors: None,
        skin: None,
        indices: mesh.indices.iter().map(|&index| index as u16).collect(),
        strip: false,
        material,
        influences: None,
        palette: None,
    })
}

/// The images the materials of one generated model name, and what the layer has to hold for them.
pub(in crate::modpack) struct Images<'i, 'a> {
    input: &'i Input<'a>,
    /// The model's resource name; a decoration's (`openosaka-mod/...`) owns its textures.
    model: &'i str,
    /// Textures to add to the layer.
    pub(in crate::modpack) outputs: Vec<Output>,
}

impl<'i, 'a> Images<'i, 'a> {
    pub(in crate::modpack) fn new(input: &'i Input<'a>, model: &'i str) -> Self {
        Self { input, model, outputs: Vec::new() }
    }

    fn private(&self) -> bool {
        self.model.starts_with("openosaka-mod/")
    }

    /// The mod's file of the texture `logical`, whichever of the two formats it is.
    fn find(&self, logical: &str) -> Option<(&'a str, &'static str)> {
        let stem = format!("textures/{logical}");
        let files = self.input.ctx.files();
        ["png", "ktx2"].into_iter().find_map(|ext| {
            files.iter().find(|path| source_extension(path, &stem, ext)).map(|path| (path.as_str(), ext))
        })
    }

    /// The texture a material names for `image = "name"`: `textures/name` of the mod. A decoration gets a copy of its
    /// own, unless the mod holds one under the decoration's own folder.
    pub(in crate::modpack) fn mods_own(&mut self, field: &str, name: &str) -> Result<String> {
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
            return Err(reject(format!("{field}: `{name}` is no texture name (letters, digits, `_` and `-`)")));
        }
        let own = format!("{}/{name}", self.model);
        if self.private() && self.find(&own).is_some() {
            return Ok(own);
        }
        let Some((path, ext)) = self.find(name) else {
            let candidates = self.input.ctx.files().iter().filter_map(|path| {
                path.strip_prefix("textures/").and_then(|file| file.rsplit_once('.')).map(|(stem, _)| stem)
            });
            return Err(reject(format!(
                "{field}: the mod has no `textures/{name}.png` or `.ktx2`{}",
                lint::suggestion(name, candidates)
            )));
        };
        if !self.private() {
            return Ok(name.to_owned());
        }
        let bytes = convert_texture_bytes(&format!("textures/{own}"), ext, &(self.input.files)(path)?)?;
        self.input.ctx.consume(&format!("textures/{name}"));
        self.push(&own, bytes);
        Ok(own)
    }

    /// The built-in soft round dot.
    pub(in crate::modpack) fn dot(&mut self) -> Result<String> {
        let logical =
            if self.private() { format!("{}/dot", self.model) } else { format!("{}_dot", self.input.ctx.id()) };
        let side = DOT_SIDE as f32;
        let mut rgba = Vec::with_capacity((DOT_SIDE * DOT_SIDE * 4) as usize);
        for y in 0..DOT_SIDE {
            for x in 0..DOT_SIDE {
                let (dx, dy) = ((x as f32 + 0.5) / side * 2.0 - 1.0, (y as f32 + 0.5) / side * 2.0 - 1.0);
                // Solid in the middle, then a smooth edge.
                let t = ((1.0 - dx.hypot(dy)) / 0.6).clamp(0.0, 1.0);
                let alpha = (t * t * (3.0 - 2.0 * t) * 255.0).round() as u8;
                rgba.extend([255, 255, 255, alpha]);
            }
        }
        let bytes = encode_texture(&TexturePixels { width: DOT_SIDE, height: DOT_SIDE, rgba }, true)?;
        openosaka_content::texture::decode_ktx2_rgba(&bytes).map_err(content_error)?;
        self.push(&logical, bytes);
        Ok(logical)
    }

    fn push(&mut self, logical: &str, bytes: Vec<u8>) {
        let logical = format!("textures/{logical}");
        if !self.outputs.iter().any(|output| output.logical == logical) {
            self.outputs.push(Output { logical, ext: "ktx2", bytes, derived: true });
        }
    }
}

/// Three numbers, each within the room's bounds.
pub(in crate::modpack) fn coordinates(field: &str, value: Vec3) -> Result<Vec3> {
    if value.iter().all(|v| v.is_finite() && v.abs() <= MAX_COORDINATE) {
        Ok(value)
    } else {
        Err(reject(format!("{field}: three numbers within ±{MAX_COORDINATE}")))
    }
}

/// A position: `[x, y, z]`, or the name of a place of the mod's `places.toml`.
pub(in crate::modpack) fn position(field: &str, value: &toml::Value, places: &Places) -> Result<Vec3> {
    if let Some(name) = value.as_str() {
        return places.get(name).map(|place| place.position).ok_or_else(|| {
            reject(format!(
                "{field}: places.toml names no place `{name}`{}",
                lint::suggestion(name, places.iter().map(|(name, _)| name))
            ))
        });
    }
    let expected = || reject(format!("{field}: `[x, y, z]` or the name of a place"));
    let list: Vec<f32> = value.clone().try_into().map_err(|_| expected())?;
    coordinates(field, list.try_into().map_err(|_| expected())?)
}
