//! `mod targets`: what a mod can name. The resources of the content the game plays (the base and the applied mods), with
//! the size of each image and the length of each clip, one model or clip in detail, and the items.

use super::reject;
use crate::Result;
use openosaka_content::{
    ContentStore, MaterialDef, ModelAsset, NodeReference, TargetKind, TextureRecord, ktx2_summary, model::NO_TEXTURE,
};
use openosaka_core::math::{self, Mat4};
use openosaka_rules::{Ruleset, stage::Operation, texture_logical_name};
use std::fmt::Write as _;
use std::path::Path;

/// Bytes of a vertex position, three little-endian `f32` at the start of each vertex.
const POSITION_BYTES: usize = 12;

/// The lowest and highest corner of a set of points.
type Bounds = Option<([f32; 3], [f32; 3])>;

/// The description `mod targets` prints.
///
/// With `model`, that model's materials and textures and its node tree. With the prefix `items`, every item. With any
/// other prefix (or none), the resources whose name starts with it, ignoring case; a clip whose whole name is the prefix
/// is followed by what it moves.
///
/// # Errors
///
/// The content does not open or the model does not load.
pub fn targets(content_dir: &Path, mods_dir: &Path, prefix: Option<&str>, model: Option<&str>) -> Result<String> {
    let opened = ContentStore::open_with_mods(content_dir, mods_dir)
        .map_err(|e| reject(format!("base content at {}: {e}; run `openosaka import` first", content_dir.display())))?;
    let resolution = openosaka_rules::resolve(&opened).map_err(|e| reject(e.to_string()))?;
    let store = resolution.content(&opened);
    let mut text = String::new();
    for warning in store.warnings() {
        let _ = writeln!(text, "warning: {warning}");
    }
    match model {
        Some(name) => describe_model(&mut text, store, name)?,
        None if prefix.is_some_and(|prefix| prefix.eq_ignore_ascii_case("items")) => {
            list_items(&mut text, resolution.ruleset());
        }
        None => list_resources(&mut text, store, prefix.unwrap_or("")),
    }
    Ok(text)
}

/// Every item of the rules in force: key, class, price and the mod that added it.
fn list_items(text: &mut String, ruleset: &Ruleset) {
    let items = &ruleset.tables().items;
    let width = items.iter().map(|item| item.name.len()).max().unwrap_or(0);
    for item in items {
        let added_by = ruleset
            .touches()
            .iter()
            .find(|touch| touch.operation == Operation::Add && touch.kind == "item" && touch.name == item.name)
            .map_or("base", |touch| touch.owner.as_str());
        let class = match item.class {
            openosaka_rules::tables::ItemClass::Accessory => "accessory",
            openosaka_rules::tables::ItemClass::Clothing => "clothing",
            openosaka_rules::tables::ItemClass::RoomItem => "room",
            openosaka_rules::tables::ItemClass::Ending => "ending",
        };
        let price = if item.offered { item.price.to_string() } else { "gift".to_owned() };
        let label = item.label.as_deref().map(|label| format!("  {label}")).unwrap_or_default();
        let _ = writeln!(text, "{:width$}  {class:<9}  {price:>7}  ({added_by}){label}", item.name);
    }
}

fn list_resources(text: &mut String, store: &ContentStore, prefix: &str) {
    let mut resources = Vec::new();
    for category in ["models/", "anims/", "textures/", "ui/", "sounds/"] {
        resources.extend(store.list_prefix(category));
    }
    resources.sort_unstable();
    let mut found = false;
    for logical in resources {
        if !logical.as_bytes().get(..prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes())) {
            continue;
        }
        let provider = if logical.starts_with("models/") { store.model_origin(logical) } else { store.origin(logical) };
        let Some(provider) = provider else { continue };
        found = true;
        let _ = write!(text, "{logical} ({provider})");
        if let Some(member) = logical.strip_prefix("sounds/") {
            for (alias, cue_member) in openosaka_content::CUES {
                if cue_member == member {
                    let _ = write!(text, " [cue: {alias}]");
                }
            }
            if member == openosaka_content::MUSIC_MEMBER {
                text.push_str(" [ending music]");
            }
        }
        if (logical.starts_with("textures/") || logical.starts_with("ui/"))
            && let Some(size) = image_size(store, logical)
        {
            let _ = write!(text, " {size}");
        }
        let clip = logical.strip_prefix("anims/").and_then(|group| store.load_anim(group).ok());
        if let Some(period) = clip.as_ref().map(|clip| clip.controller_period()) {
            match period {
                Some(period) => {
                    let _ = write!(text, " {period} frames");
                }
                None => text.push_str(" tracks of different lengths"),
            }
        }
        text.push('\n');
        if let Some(clip) = clip.filter(|_| logical.eq_ignore_ascii_case(prefix)) {
            for (kind, label) in
                [(TargetKind::Node, "nodes"), (TargetKind::Texture, "textures"), (TargetKind::Material, "materials")]
            {
                let mut targets: Vec<&str> =
                    clip.tracks.iter().filter(|t| t.target_kind == kind).map(|t| t.target.as_str()).collect();
                targets.sort_unstable();
                targets.dedup();
                if !targets.is_empty() {
                    let _ = writeln!(text, "  {label}: {}", targets.join(", "));
                }
            }
        }
    }
    if !found {
        text.push_str("No matching resources\n");
    }
}

/// `WIDTHxHEIGHT FORMAT` of a texture or UI image, `None` when it is missing or does not read.
fn image_size(store: &ContentStore, logical: &str) -> Option<String> {
    let bytes = store.read_bytes(logical, "ktx2").ok()?;
    let (width, height, format) = ktx2_summary(&bytes).ok()?;
    Some(format!("{width}x{height} {format}"))
}

fn describe_model(text: &mut String, store: &ContentStore, name: &str) -> Result<()> {
    let model = store.load_model(name).map_err(|e| reject(e.to_string()))?;
    let _ = writeln!(text, "Model: {}", model.name);
    text.push_str("Materials:\n");
    // A garment draws with a texture record of OSAKA.
    let mut osaka = None;
    for material in &model.materials {
        let [r, g, b, a] = material.rgba;
        let _ = write!(text, "  {}  rgba {r} {g} {b} {a}", material.name);
        match material_texture(store, &model, material, &mut osaka)? {
            None => text.push_str("  no texture"),
            Some(logical) => {
                let _ = write!(text, "  {logical}");
                if let Some(size) = image_size(store, &logical) {
                    let _ = write!(text, " {size}");
                }
            }
        }
        text.push('\n');
    }
    text.push_str(
        "Nodes (joint: a skin joint; hidden: not drawn at rest; at: rest position relative to the parent; bounds of the \
         meshes below, in the model's rest pose):\n",
    );
    let tree = Tree::new(&model);
    for &root in &model.roots {
        tree.write(text, root, 1);
    }
    Ok(())
}

/// The logical name of the texture `material` of `model` draws with.
fn material_texture(
    store: &ContentStore,
    model: &ModelAsset,
    material: &MaterialDef,
    osaka: &mut Option<ModelAsset>,
) -> Result<Option<String>> {
    if material.source_resource == NO_TEXTURE {
        return Ok(None);
    }
    let of = |records: &[TextureRecord]| {
        let record = records.iter().find(|record| record.name == material.source_resource)?;
        let logical = record.logical.clone().or_else(|| texture_logical_name(&record.filename))?;
        Some(format!("textures/{logical}"))
    };
    if let Some(logical) = of(&model.textures) {
        return Ok(Some(logical));
    }
    if osaka.is_none() {
        *osaka = Some(store.load_model("OSAKA").map_err(|e| reject(e.to_string()))?);
    }
    Ok(osaka.as_ref().and_then(|osaka| of(&osaka.textures)))
}

/// The node tree of a model with the bounds of each node's subtree.
struct Tree<'a> {
    model: &'a ModelAsset,
    bounds: Vec<Bounds>,
}

impl<'a> Tree<'a> {
    fn new(model: &'a ModelAsset) -> Self {
        let mut tree = Self { model, bounds: vec![None; model.nodes.len()] };
        for &root in &model.roots {
            tree.measure(root, &math::IDENTITY);
        }
        tree
    }

    fn measure(&mut self, index: usize, parent: &Mat4) -> Bounds {
        let node = &self.model.nodes[index];
        let mut bounds = None;
        let world = match node.reference {
            NodeReference::Transform(transform) => {
                math::multiply(&math::local_matrix(&self.model.transforms[transform].scalars), parent)
            }
            NodeReference::Mesh(mesh) => {
                for submesh in &self.model.meshes[mesh].submeshes {
                    let geometry = &self.model.geometries[submesh.geometry_index];
                    // A skinned mesh is stored in the bind pose of the whole model, not under its node.
                    let skinned = !self.model.materials[submesh.material_index].bone_names.is_empty();
                    let placed = if skinned { &math::IDENTITY } else { parent };
                    for vertex in geometry.vertex_bytes.chunks_exact((geometry.stride as usize).max(POSITION_BYTES)) {
                        let position = std::array::from_fn(|axis| {
                            let at = axis * 4;
                            f32::from_le_bytes([vertex[at], vertex[at + 1], vertex[at + 2], vertex[at + 3]])
                        });
                        grow(&mut bounds, math::transform_position(position, placed));
                    }
                }
                *parent
            }
        };
        for &child in &node.children {
            if let Some((low, high)) = self.measure(child, &world) {
                grow(&mut bounds, low);
                grow(&mut bounds, high);
            }
        }
        self.bounds[index] = bounds;
        bounds
    }

    fn write(&self, text: &mut String, index: usize, depth: usize) {
        let node = &self.model.nodes[index];
        let _ = write!(text, "{:indent$}{}", "", node.name, indent = depth * 2);
        match node.reference {
            NodeReference::Transform(transform) => {
                let transform = &self.model.transforms[transform];
                if transform.bind_tail.is_some() {
                    text.push_str(" [joint]");
                }
                if transform.attribute == 0 {
                    text.push_str(" [hidden]");
                }
                let [x, y, z, ..] = transform.scalars;
                let _ = write!(text, "  at [{x:?}, {y:?}, {z:?}]");
            }
            NodeReference::Mesh(_) => text.push_str(" [mesh]"),
        }
        if let Some((low, high)) = self.bounds[index] {
            let corner = |p: [f32; 3]| format!("{:.1} {:.1} {:.1}", p[0], p[1], p[2]);
            let _ = write!(text, "  ({}) .. ({})", corner(low), corner(high));
        }
        text.push('\n');
        for &child in &node.children {
            self.write(text, child, depth + 1);
        }
    }
}

fn grow(bounds: &mut Bounds, point: [f32; 3]) {
    let (low, high) = bounds.get_or_insert((point, point));
    for axis in 0..3 {
        low[axis] = low[axis].min(point[axis]);
        high[axis] = high[axis].max(point[axis]);
    }
}
