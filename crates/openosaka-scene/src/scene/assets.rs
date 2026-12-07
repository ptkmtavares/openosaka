use super::{
    ContentError, ContentStore, GeometryDef, HashMap, ModelAsset, POSITION_BYTES, PRIMITIVE_TRIANGLE_LIST,
    PRIMITIVE_TRIANGLE_STRIP, PrimitiveMode, SceneError, TextureImage, contract, ending, menu, shop,
};
use openosaka_content::{Origin, anim::ClipGroup, model::NO_TEXTURE, mods::RoomDecoration};

pub(crate) struct DecorationAsset {
    pub(crate) declaration: RoomDecoration,
    pub(crate) clips: Vec<ClipGroup>,
}

/// Models the reference (fixture replay) scene loads.
pub const SELECTED_MODELS: &[&str] =
    &["ROOM", "OSAKA", "CHAIR", "CONGA", "DOMOHORNWINKLE", "DOOR", "DYNAMICSCLOTHPINK", "KOTATSU", "TV"];

/// HGM garment models installed for autonomous simulation appearance.
pub const AUTONOMOUS_GARMENT_MODELS: &[&str] = &[
    "CLOTH",
    "OSAKANAGASODE",
    "DYNAMICSCLOTHPINK",
    "DYNAMICSCLOTHBLUE",
    "CHUCHU",
    "KATAHIMO",
    "MINISKIRT",
    "NAGASODE",
    "TIGHTSKIRT",
    "ETONADRESS",
];
/// Source models used by the autonomous scene; fixture replay continues using `SELECTED_MODELS`.
/// Includes every `004e550c` item model (`ITEM_MODELS`), all loaded at startup by the original (`0042cd60`).
pub const AUTONOMOUS_MODELS: &[&str] = &[
    "ROOM",
    "OSAKA",
    "CHAIR",
    "CONGA",
    "DOMOHORNWINKLE",
    "DOOR",
    "DYNAMICSCLOTHPINK",
    "KOTATSU",
    "TV",
    "CLOTH",
    "OSAKANAGASODE",
    "DYNAMICSCLOTHBLUE",
    "CHUCHU",
    "KATAHIMO",
    "MINISKIRT",
    "NAGASODE",
    "TIGHTSKIRT",
    "ETONADRESS",
    "BODYBLADE",
    "BODYVAC",
    "BELTVIBRATOR",
    "DIABOLOS",
    "FLYPANB",
    "FURIN",
    "HOUCHOU",
    "ICECREAM",
    "LIGHTSABER",
    "MILK",
    "OTAMA",
    "PAPAMAKURA",
    "PUNCHINGBAG",
    "REIZOUKO",
    "SEGWAY",
    "SENPUKI",
    "TELEPORTER",
];
/// Frames of the numbered face texture (`osaka_face_1` .. `osaka_face_12`) the original loads for the face selector.
const FACE_FRAMES: usize = 12;
/// Item receivers (`004e550c`) as `(receiver key, model, element instance root)`.
/// The element is the instance root; the model's HGM root `<key>Root` attaches under it and carries the
/// model's own `*Init` placement and HGM attribute gates.
pub const ITEM_MODELS: &[(&str, &str, &str)] = &[
    ("door", "DOOR", "door_root"),
    ("chair", "CHAIR", "chair_root"),
    ("tv", "TV", "tv_root"),
    ("kotatsu", "KOTATSU", "kotatsu_root"),
    ("bodyBlade", "BODYBLADE", "bodyBlade_root"),
    ("domohornWinkle", "DOMOHORNWINKLE", "domohornWinkle_root"),
    ("punchingBag", "PUNCHINGBAG", "punchingBag_root"),
    ("bodyVac", "BODYVAC", "bodyVac_root"),
    ("lightSaber", "LIGHTSABER", "lightSaber_root"),
    ("papaMakura", "PAPAMAKURA", "papaMakura_root"),
    ("segway", "SEGWAY", "segway_root"),
    ("bodyVibrator", "BELTVIBRATOR", "bodyVibrator_root"),
    ("teleporter", "TELEPORTER", "teleporter_root"),
    ("conga", "CONGA", "conga_root"),
    ("houchou", "HOUCHOU", "houchou_root"),
    ("otama", "OTAMA", "otama_root"),
    ("flypanB", "FLYPANB", "flypanB_root"),
    ("reizouko", "REIZOUKO", "reizouko_root"),
    ("senpuki", "SENPUKI", "senpuki_root"),
    ("milk", "MILK", "milk_root"),
    ("iceCream", "ICECREAM", "iceCream_root"),
    ("furin", "FURIN", "furin_root"),
    ("diabolos", "DIABOLOS", "diabolos_root"),
];
/// Room element (`0045af90` -> `0042c780(.., "room", "roomRoot", ..)`): created before the actor and the receivers.
pub(crate) const ROOM_INSTANCE: (&str, &str) = ("ROOM", "room_root");

/// One texture record of a model (`ModelAsset::textures`) bound to its loaded frames (`SceneAssets::textures`).
pub struct TextureResource {
    /// Texture record name as the HGM spells it.
    pub name: String,
    /// Raw header words of the texture record; meaning unknown, carried through.
    pub fields: [u32; 6],
    /// Indices into `SceneAssets::textures` of the loaded frames; more than one for animated textures.
    pub frames: Vec<usize>,
}
/// A loaded texture under its logical (catalog) name.
pub struct NamedTexture {
    /// Logical texture name (the catalog name, not the file name).
    pub name: String,
    /// The encoded image: the scene keeps its size and its alpha flag (a texel with alpha below 255: the source TGA
    /// is 32 bpp, every 24 bpp TGA decodes opaque; the D3D alpha format of `00468340`) and where its file is; the renderer
    /// reads the file and decodes the pixels it uploads.
    pub image: TextureImage,
    /// Shop, ending, menu and mask image (UI textures and `WHITETEX`): the renderer always samples it at level 0,
    /// whatever the `mipmaps` setting.
    pub ui: bool,
    /// Menu image: the renderer samples it clamped to its edge instead of repeated, as its quads cut glyphs and
    /// buttons out of an atlas whose opposite edge is another picture. The shop scrolls and rotates its textures past
    /// 0..1 and needs the repeat.
    pub edge_clamped: bool,
}
/// The skeleton transform a material's bone slot reads: `transform` of the model of `asset`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoneBinding {
    /// Index into `SceneAssets::assets` of the model that owns the transform (the garment's own, or OSAKA's for external bones).
    pub asset: usize,
    /// Index into that model's transforms.
    pub transform: usize,
}
/// One loaded HGM model with its texture records and skin bindings.
pub struct Asset {
    /// Model name, as listed in the model catalogs above.
    pub name: String,
    /// The base game or the mod whose file this model came from.
    pub layer: Origin<String>,
    /// Parsed HGM model.
    pub model: ModelAsset,
    /// The model's texture records, in `ModelAsset::textures` order.
    pub resources: Vec<TextureResource>,
    /// Per material: the transform bound to each of its bone slots, in slot order (empty for unskinned materials).
    pub material_bones: Vec<Vec<BoneBinding>>,
    /// Per material: its own texture record (`resources` index), `None` for `__NOTEX__` and OSAKA imports.
    pub material_resources: Vec<Option<usize>>,
    /// Per geometry: `[radius, cx, cy, cz]` of the vertex bounds, the HGM geometry prefix (`max` half-extent and
    /// centre of the position AABB in f32).
    pub geometry_bounds: Vec<[f32; 4]>,
}

impl Asset {
    /// Whether the model came from the base game (not from a mod's layer).
    pub fn is_base(&self) -> bool {
        self.layer == Origin::Base
    }
}
/// Every model and texture the scene draws, loaded once and shared by all scenes.
pub struct SceneAssets {
    /// Loaded models; draws refer to them by index.
    pub assets: Vec<Asset>,
    /// Every loaded texture frame; [`TextureResource::frames`] and `PreparedDraw::texture_frame_id` index it.
    pub textures: Vec<NamedTexture>,
    pub(crate) texture_file_indices: HashMap<String, usize>,
    pub(crate) texture_name_indices: HashMap<String, usize>,
    pub(crate) decorations: Vec<DecorationAsset>,
    pub(crate) source_asset_count: usize,
}

/// Triangle-list (`4`) or strip (`5`) D3D primitive type and primitive count of one geometry's index span.
pub(crate) fn primitive(geometry: &GeometryDef) -> Result<(u32, u32), SceneError> {
    match geometry.mode {
        PrimitiveMode::TriangleStrip if geometry.index_count >= 3 => {
            Ok((PRIMITIVE_TRIANGLE_STRIP, geometry.index_count - 2))
        }
        PrimitiveMode::TriangleStrip => Err(contract(format!(
            "{}: triangle-strip index span {} is shorter than three",
            geometry.name, geometry.index_count
        ))),
        PrimitiveMode::Triangles if geometry.index_count >= 3 && geometry.index_count.is_multiple_of(3) => {
            Ok((PRIMITIVE_TRIANGLE_LIST, geometry.index_count / 3))
        }
        PrimitiveMode::Triangles => Err(contract(format!(
            "{}: triangle-list index span {} is not a positive multiple of three",
            geometry.name, geometry.index_count
        ))),
    }
}

/// HGM geometry prefix of a vertex stream: `[max half-extent, centre]` of the position AABB.
fn geometry_bounds(geometry: &GeometryDef) -> Result<[f32; 4], SceneError> {
    let stride = geometry.stride as usize;
    let expected = usize::try_from(geometry.vertex_count).ok().and_then(|count| stride.checked_mul(count));
    if stride < POSITION_BYTES || expected != Some(geometry.vertex_bytes.len()) || geometry.vertex_count == 0 {
        return Err(contract(format!(
            "{}: vertex span does not match {} vertices of {stride} bytes",
            geometry.name, geometry.vertex_count
        )));
    }
    let (mut min, mut max) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for vertex in geometry.vertex_bytes.chunks_exact(stride) {
        for axis in 0..3 {
            let at = axis * 4;
            let value = f32::from_le_bytes([vertex[at], vertex[at + 1], vertex[at + 2], vertex[at + 3]]);
            min[axis] = min[axis].min(value);
            max[axis] = max[axis].max(value);
        }
    }
    let half: [f32; 3] = std::array::from_fn(|axis| (max[axis] - min[axis]) * 0.5);
    let centre: [f32; 3] = std::array::from_fn(|axis| (min[axis] + max[axis]) * 0.5);
    Ok([half[0].max(half[1]).max(half[2]), centre[0], centre[1], centre[2]])
}

fn texture_name_indices(textures: &[NamedTexture]) -> HashMap<String, usize> {
    let mut indices = HashMap::with_capacity(textures.len());
    for (position, texture) in textures.iter().enumerate() {
        indices.entry(texture.name.clone()).or_insert(position);
    }
    indices
}

/// Catalog texture name of a source texture filename (`foo.bar.tga` -> `FOO_BAR`).
pub(super) fn resource_key(filename: &str) -> Result<String, SceneError> {
    let stem = filename
        .len()
        .checked_sub(".tga".len())
        .filter(|&at| filename.is_char_boundary(at) && filename[at..].eq_ignore_ascii_case(".tga"))
        .map(|at| &filename[..at])
        .ok_or_else(|| contract(format!("unsupported source texture filename {filename}")))?;
    Ok(stem.chars().map(|c| if c == '.' { '_' } else { c.to_ascii_uppercase() }).collect())
}

/// Fetches a decoded texture by logical (catalog) name; `None` when the content has no such texture.
pub(super) type TextureFetch<'f> = dyn FnMut(&str) -> Result<Option<TextureImage>, SceneError> + 'f;

/// Loaded textures in load order plus a `name -> index` map so repeated requests are O(1).
pub(crate) struct TextureLoader<'a, 'f> {
    list: Vec<NamedTexture>,
    index: HashMap<String, usize>,
    fetch: &'a mut TextureFetch<'f>,
    /// While set, every texture this loader returns is marked [`NamedTexture::ui`].
    ui_scope: bool,
}
impl<'a, 'f> TextureLoader<'a, 'f> {
    fn new(fetch: &'a mut TextureFetch<'f>) -> Self {
        Self { list: Vec::new(), index: HashMap::new(), fetch, ui_scope: false }
    }
    /// Loads a required texture.
    pub(crate) fn load(&mut self, name: &str) -> Result<usize, SceneError> {
        self.load_present(name)?.ok_or_else(|| contract(format!("texture {name}: absent from the content")))
    }
    /// Loads `name` when the content has it (the shop's clothing sprites skip absent ones).
    pub(crate) fn load_present(&mut self, name: &str) -> Result<Option<usize>, SceneError> {
        if let Some(&index) = self.index.get(name) {
            self.mark_ui(index);
            return Ok(Some(index));
        }
        let Some(image) = (self.fetch)(name)? else { return Ok(None) };
        let index = self.list.len();
        self.list.push(NamedTexture { name: name.to_owned(), image, ui: false, edge_clamped: false });
        self.index.insert(name.to_owned(), index);
        self.mark_ui(index);
        Ok(Some(index))
    }
    fn mark_ui(&mut self, index: usize) {
        if self.ui_scope {
            self.list[index].ui = true;
        }
    }
}

/// Index of the transform of `model` named `name` that carries a bind pose (a skin bone).
fn find_bound_transform(model: &ModelAsset, name: &str) -> Option<usize> {
    model.transforms.iter().position(|transform| transform.name == name && transform.bind_tail.is_some())
}

impl SceneAssets {
    /// Index of the loaded model named `name`.
    pub(crate) fn index_of(&self, name: &str) -> Option<usize> {
        self.assets.iter().position(|asset| asset.name == name)
    }

    /// [`index_of`](Self::index_of), or a contract error saying that `what` requires the model.
    pub(crate) fn require(&self, name: &str, what: &str) -> Result<usize, SceneError> {
        self.index_of(name).ok_or_else(|| contract(format!("{what} requires model {name}")))
    }

    /// Loads `names` (`models/<name>.glb`) and their textures from `store`.
    pub fn resolve(store: &ContentStore, names: &[&str]) -> Result<Self, SceneError> {
        Self::resolve_with_texture04_files(store, names, &[], &[])
    }

    /// [`resolve`](Self::resolve) plus the named wardrobe images (source texture filenames, `texture04`).
    pub fn resolve_with_texture04_files(
        store: &ContentStore,
        names: &[&str],
        texture_files: &[&str],
        decor: &[RoomDecoration],
    ) -> Result<Self, SceneError> {
        let mut models = names
            .iter()
            .map(|&name| {
                let model = store.load_model(name).map_err(|source| SceneError::content("model", name, source))?;
                let origin = store
                    .model_origin(&format!("models/{name}"))
                    .ok_or_else(|| contract(format!("loaded model {name} has no origin")))?;
                let layer = match origin {
                    Origin::Base => Origin::Base,
                    Origin::Mod(id) => Origin::Mod(id.to_owned()),
                };
                Ok((model, layer))
            })
            .collect::<Result<Vec<_>, SceneError>>()?;
        let mut decorations = Vec::with_capacity(decor.len());
        for declaration in decor {
            let (mut model, clips) = store
                .load_decoration(declaration)
                .map_err(|source| SceneError::content("decoration", &declaration.id, source))?;
            model.name.clone_from(&declaration.model);
            let origin = store
                .model_origin(&format!("models/{}", declaration.model))
                .ok_or_else(|| contract(format!("loaded model {} has no origin", declaration.model)))?;
            let layer = match origin {
                Origin::Base => Origin::Base,
                Origin::Mod(id) => Origin::Mod(id.to_owned()),
            };
            models.push((model, layer));
            decorations.push(DecorationAsset { declaration: declaration.clone(), clips });
        }
        let mut fetch = |name: &str| match store.load_texture_image(name) {
            Ok(texture) => Ok(Some(texture)),
            Err(ContentError::Missing(_)) => Ok(None),
            Err(source) => Err(SceneError::content("texture", name, source)),
        };
        let mut result = Self::build(models, &mut fetch, texture_files, names.len())?;
        result.decorations = decorations;
        Ok(result)
    }

    /// Binds loaded models: texture records to frames, bones to transforms (garment bones absent from their own
    /// model resolve against OSAKA) and the shop and ending textures. The models come from
    /// `ContentStore::load_model`, which enforces the model contract and OSAKA's contract.
    pub(super) fn build(
        models: Vec<(ModelAsset, Origin<String>)>,
        fetch: &mut TextureFetch<'_>,
        texture_files: &[&str],
        source_asset_count: usize,
    ) -> Result<Self, SceneError> {
        let mut assets: Vec<Asset> = Vec::with_capacity(models.len());
        let mut textures = TextureLoader::new(fetch);
        for (index, (model, layer)) in models.into_iter().enumerate() {
            if index < source_asset_count && assets.iter().any(|asset| asset.name == model.name) {
                return Err(contract(format!("duplicate selected model {}", model.name)));
            }
            let mut resources = Vec::with_capacity(model.textures.len());
            for record in &model.textures {
                // CONFIRMED original numbered face loader: 004689d0/004083c0.
                // Preserve the sequence; never fabricate a bare OSAKA_FACE alias.
                let frames = if index < source_asset_count && record.filename.eq_ignore_ascii_case("osaka_face.tga") {
                    let key = resource_key(&record.filename)?;
                    (1..=FACE_FRAMES)
                        .map(|frame| textures.load(&format!("{key}_{frame}")))
                        .collect::<Result<Vec<_>, _>>()?
                } else {
                    let logical = match &record.logical {
                        Some(logical) => logical.clone(),
                        None => resource_key(&record.filename)?,
                    };
                    vec![textures.load(&logical)?]
                };
                resources.push(TextureResource { name: record.name.clone(), fields: record.fields, frames });
            }
            let material_resources = model
                .materials
                .iter()
                .map(|material| model.textures.iter().position(|record| record.name == material.source_resource))
                .collect();
            let geometry_bounds = model
                .geometries
                .iter()
                .map(geometry_bounds)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|error| SceneError::within(model.name.clone(), error))?;
            assets.push(Asset {
                name: model.name.clone(),
                layer,
                model,
                resources,
                material_bones: Vec::new(),
                material_resources,
                geometry_bounds,
            });
        }
        if assets
            .iter()
            .any(|asset| asset.model.materials.iter().any(|material| material.source_resource == NO_TEXTURE))
        {
            // CONFIRMED: the source __NOTEX__ resource is its actual whiteTex.TGA asset.
            textures.load("WHITETEX")?;
        }
        textures.ui_scope = true;
        if assets.iter().any(|asset| asset.name == "TSU_HANTV") {
            shop::load_shop_textures(&mut textures)?;
        }
        if assets.iter().any(|asset| asset.name == "ENDROLL") {
            ending::load_end_textures(&mut textures)?;
        }
        textures.ui_scope = false;
        // The overlay models' own textures and the white mask/`__NOTEX__` image stay level 0 too.
        for asset in &assets {
            let menu = menu::MENU_MODELS.contains(&asset.name.as_str());
            if menu || shop::SHOP_MODELS.iter().chain(ending::ENDING_MODELS).any(|&name| name == asset.name) {
                for &frame in asset.resources.iter().flat_map(|resource| &resource.frames) {
                    textures.list[frame].ui = true;
                    textures.list[frame].edge_clamped |= menu;
                }
            }
        }
        if let Some(&white) = textures.index.get("WHITETEX") {
            textures.list[white].ui = true;
        }
        let osaka_asset = assets.iter().position(|asset| asset.name == "OSAKA");
        for asset in &assets {
            for (material, own) in asset.model.materials.iter().zip(&asset.material_resources) {
                if own.is_none() && material.source_resource != NO_TEXTURE {
                    let osaka = osaka_asset.ok_or_else(|| {
                        contract(format!(
                            "{}/{}: imported material texture {:?} requires OSAKA",
                            asset.name, material.name, material.source_resource
                        ))
                    })?;
                    if !assets[osaka].resources.iter().any(|resource| resource.name == material.source_resource) {
                        return Err(contract(format!(
                            "{}/{}: imported material texture {:?} is absent from OSAKA",
                            asset.name, material.name, material.source_resource
                        )));
                    }
                }
            }
        }
        for asset_index in 0..assets.len() {
            let mut materials = Vec::with_capacity(assets[asset_index].model.materials.len());
            for material in &assets[asset_index].model.materials {
                let mut bindings = Vec::with_capacity(material.bone_names.len());
                for name in &material.bone_names {
                    let local = find_bound_transform(&assets[asset_index].model, name)
                        .map(|transform| BoneBinding { asset: asset_index, transform });
                    // Garment `external_bone`s are absent from the model: they bind OSAKA's transform.
                    let binding = local
                        .or_else(|| {
                            osaka_asset.and_then(|asset| {
                                find_bound_transform(&assets[asset].model, name)
                                    .map(|transform| BoneBinding { asset, transform })
                            })
                        })
                        .ok_or_else(|| {
                            contract(format!(
                                "{}/{}: unresolved required bone {name}",
                                assets[asset_index].name, material.name
                            ))
                        })?;
                    bindings.push(binding);
                }
                materials.push(bindings);
            }
            assets[asset_index].material_bones = materials;
        }
        let mut texture_file_indices = HashMap::with_capacity(texture_files.len());
        for &filename in texture_files {
            let index = textures.load(&resource_key(filename)?)?;
            texture_file_indices.insert(filename.to_owned(), index);
        }
        let textures = textures.list;
        let texture_name_indices = texture_name_indices(&textures);
        let source_asset_count = source_asset_count.min(assets.len());
        Ok(Self {
            assets,
            textures,
            texture_file_indices,
            texture_name_indices,
            decorations: Vec::new(),
            source_asset_count,
        })
    }

    /// Number of stock assets, excluding appended decorations.
    pub fn source_asset_count(&self) -> usize {
        self.source_asset_count
    }

    pub(super) fn appearance_texture_index(&self, filename: &str) -> Option<usize> {
        self.texture_file_indices.get(filename).copied()
    }

    /// What one model asks of a frame at most: its draws (every submesh, since a change of gates can bring any of them into
    /// view) and its skin palette rows (the bones of each submesh's material).
    pub(crate) fn demand(&self, asset: usize) -> (usize, usize) {
        let model = &self.assets[asset].model;
        let submeshes = model.meshes.iter().flat_map(|mesh| &mesh.submeshes);
        submeshes.fold((0, 0), |(draws, rows), submesh| {
            (
                draws + 1,
                rows + model.materials.get(submesh.material_index).map_or(0, |material| material.bone_names.len()),
            )
        })
    }

    /// How many draws one frame of these assets can hold: every submesh of every model. The renderer sizes its constant
    /// buffer for it and a presenter its blend plan.
    pub fn draw_capacity(&self) -> usize {
        (0..self.assets.len()).map(|asset| self.demand(asset).0).sum()
    }

    /// How many skin palette rows one frame of these assets can hold: the bones of every submesh's material, counted once
    /// per submesh.
    pub fn palette_capacity(&self) -> usize {
        (0..self.assets.len()).map(|asset| self.demand(asset).1).sum()
    }

    /// The `(asset, resources index)` texture record a material binds: its own record, OSAKA's record of the same
    /// name for imports, `None` for `__NOTEX__`.
    pub(crate) fn material_texture_resource(
        &self,
        asset_index: usize,
        material_index: usize,
    ) -> Result<Option<(usize, usize)>, SceneError> {
        let asset = &self.assets[asset_index];
        if let Some(&Some(resource)) = asset.material_resources.get(material_index) {
            return Ok(Some((asset_index, resource)));
        }
        let material = asset
            .model
            .materials
            .get(material_index)
            .ok_or_else(|| contract(format!("{}: material {material_index} is absent", asset.name)))?;
        if material.source_resource == NO_TEXTURE {
            return Ok(None);
        }
        let osaka = self.assets.iter().position(|asset| asset.name == "OSAKA").ok_or_else(|| {
            contract(format!(
                "{}/{}: imported material texture {:?} requires OSAKA",
                asset.name, material.name, material.source_resource
            ))
        })?;
        let resource = self.assets[osaka]
            .resources
            .iter()
            .position(|resource| resource.name == material.source_resource)
            .ok_or_else(|| {
                contract(format!(
                    "{}/{}: imported material texture {:?} is absent from OSAKA",
                    asset.name, material.name, material.source_resource
                ))
            })?;
        Ok(Some((osaka, resource)))
    }

    /// `+0x60` of a material: the alpha flag of its bound texture (`00469cb0` copies texture `+0x44`, set once
    /// by `00468340` from the D3D format). D3DX picks an alpha format only for 32 bpp TGAs; `__NOTEX__` binds
    /// the 24 bpp whiteTex. Appearance textures swapped at runtime (texture04 skins/cloth) are all 24 bpp.
    pub(super) fn material_texture_has_alpha(
        &self,
        asset_index: usize,
        material_index: usize,
    ) -> Result<bool, SceneError> {
        Ok(self
            .material_texture_resource(asset_index, material_index)?
            .and_then(|(asset, resource)| self.assets[asset].resources.get(resource)?.frames.first().copied())
            .is_some_and(|frame| self.textures[frame].image.alpha))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_triangle_strip_needs_three_indices() {
        let geometry = |index_count| GeometryDef {
            name: "strip".into(),
            vertex_count: 4,
            vertex_bytes: Vec::new(),
            index_bytes: Vec::new(),
            index_count,
            mode: PrimitiveMode::TriangleStrip,
            stride: 20,
            mask: 0,
        };
        for count in 0..3 {
            assert!(primitive(&geometry(count)).is_err(), "strip with {count} indices");
        }
        assert_eq!(primitive(&geometry(3)).unwrap(), (PRIMITIVE_TRIANGLE_STRIP, 1));
        assert_eq!(primitive(&geometry(4)).unwrap(), (PRIMITIVE_TRIANGLE_STRIP, 2));
    }
}
