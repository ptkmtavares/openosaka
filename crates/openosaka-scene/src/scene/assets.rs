use super::balloon::TextBalloon;
use super::{
    ContentError, ContentStore, GeometryDef, HashMap, ModelAsset, POSITION_BYTES, PRIMITIVE_TRIANGLE_LIST,
    PRIMITIVE_TRIANGLE_STRIP, PrimitiveMode, SceneError, TextureImage, contract, ending, shop,
};
use crate::{Catalog, SpeechFace};
use openosaka_content::{
    Origin,
    anim::ClipGroup,
    model::{NO_TEXTURE, NodeReference},
    mods::{RoomDecoration, validate_rigid_model},
};

pub(crate) struct DecorationAsset {
    pub(crate) declaration: RoomDecoration,
    pub(crate) clips: Vec<ClipGroup>,
}

/// Frames of the numbered face texture (`osaka_face_1` .. `osaka_face_12`) the original loads for the face selector.
const FACE_FRAMES: usize = 12;
/// One texture record of a model (`ModelAsset::textures`) bound to its loaded frames (`SceneAssets::textures`).
pub struct TextureResource {
    /// Texture record name as the HGM spells it.
    pub name: String,
    /// Raw header words of the texture record; meaning unknown, carried through.
    pub fields: [u32; 6],
    /// Indices into `SceneAssets::textures` of the loaded frames; more than one for animated textures.
    pub frames: Vec<usize>,
    face_slots: [u64; 4],
}

impl TextureResource {
    pub(crate) fn face_frame(&self, selector: i32) -> usize {
        let index = selector.saturating_sub(1).max(0) as usize;
        if index < FACE_FRAMES || (index < 255 && self.face_slots[index / 64] & (1 << (index % 64)) != 0) {
            index
        } else {
            FACE_FRAMES - 1
        }
    }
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
    /// The renderer samples it clamped to its edge instead of repeated: a menu image, whose quads cut glyphs and
    /// buttons out of an atlas whose opposite edge is another picture, a speech image, or the gradation of the credits,
    /// whose opposite edges are transparent and dark. The shop scrolls and rotates its textures past 0..1 and needs the
    /// repeat.
    pub edge_clamped: bool,
    /// Only a mod's shader reads it, as a map of a material: nothing draws it when those shaders are off.
    pub map: bool,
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
    /// The clips of each prop of the catalog, in the order of its `clips`; empty for a set of models without them.
    pub(crate) prop_clips: Vec<Vec<ClipGroup>>,
    pub(crate) source_asset_count: usize,
    /// The first of the models of bound accessories, which are appended after the decorations.
    pub(crate) worn_start: usize,
    /// The mods' speeches a balloon can show.
    pub(crate) speeches: Vec<SpeechAsset>,
    /// The balloons of the speeches written out of words. A draw names the n-th by the
    /// [`PreparedDraw::texture_frame_id`](super::PreparedDraw::texture_frame_id) `textures.len() + n`, and the renderer
    /// draws its picture.
    pub balloons: Vec<TextBalloon>,
    /// What the shop or the ending (never both) adds to a frame beyond one of each model, as `(draws, palette rows)`.
    pub(crate) overlay_demand: (usize, usize),
    /// Index of the actor's model in [`assets`](Self::assets), when it is loaded.
    pub(crate) actor_asset: Option<usize>,
    /// The mods' shaders a material of a loaded model or a `screen_effect` rule names, by name.
    pub effects: Vec<ModEffect>,
}

/// What the balloon of one speech draws.
pub(crate) struct SpeechAsset {
    /// The speech's name, `<mod>:<slug>`.
    pub(crate) name: String,
    /// Its picture, as [`PreparedDraw::texture_frame_id`](super::PreparedDraw::texture_frame_id) names it.
    pub(crate) frame: usize,
    /// The picture's width and height in pixels of the interface's canvas.
    pub(crate) size: [f32; 2],
}

/// A mod's WGSL shader and the roles it plays in this scene.
#[derive(Debug, Clone)]
pub struct ModEffect {
    /// `<mod>--<slug>`.
    pub name: String,
    /// The mod that owns it.
    pub mod_id: String,
    /// The author's WGSL.
    pub source: String,
    /// A material of a loaded model names it.
    pub material: bool,
    /// A `screen_effect` rule names it.
    pub screen: bool,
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
        self.list.push(NamedTexture { name: name.to_owned(), image, ui: false, edge_clamped: false, map: false });
        self.index.insert(name.to_owned(), index);
        self.mark_ui(index);
        Ok(Some(index))
    }
    /// Loads the maps of the materials of `assets` that a shader draws. A map the content lacks is left out, and the
    /// shader reads zero. The last to load, so that the textures it adds are those nothing else draws.
    fn load_maps(&mut self, assets: &[Asset]) -> Result<(), SceneError> {
        let first = self.list.len();
        let materials = assets.iter().flat_map(|asset| &asset.model.materials);
        for map in materials.filter(|material| material.effect.is_some()).flat_map(|material| &material.maps) {
            self.load_present(map)?;
        }
        for texture in &mut self.list[first..] {
            texture.map = true;
        }
        Ok(())
    }
    /// Marks the texture at `index` [`NamedTexture::edge_clamped`].
    pub(crate) fn clamp_edges(&mut self, index: usize) {
        self.list[index].edge_clamped = true;
    }
    fn mark_ui(&mut self, index: usize) {
        if self.ui_scope {
            self.list[index].ui = true;
        }
    }
}

/// The shaders of `store` that a material of `assets` or a `screen_effect` of the rules names. A name with no shader (a
/// layer left out) draws with the default shading.
fn effects_of(store: &ContentStore, catalog: &Catalog<'_>, assets: &[Asset]) -> Vec<ModEffect> {
    store
        .mod_shaders()
        .iter()
        .filter_map(|shader| {
            let name = shader.name.as_str();
            let material = assets
                .iter()
                .any(|asset| asset.model.materials.iter().any(|material| material.effect.as_deref() == Some(name)));
            let screen = catalog.screen_shaders().contains(&name);
            (material || screen).then(|| ModEffect {
                name: shader.name.clone(),
                mod_id: shader.mod_id.clone(),
                source: shader.source.clone(),
                material,
                screen,
            })
        })
        .collect()
}

/// Index of the transform of `model` named `name` that carries a bind pose (a skin bone).
fn find_bound_transform(model: &ModelAsset, name: &str) -> Option<usize> {
    model.transforms.iter().position(|transform| transform.name == name && transform.bind_tail.is_some())
}

impl SceneAssets {
    /// Index in [`textures`](Self::textures) of the loaded texture named `name`.
    pub fn texture_index(&self, name: &str) -> Option<usize> {
        self.texture_name_indices.get(name).copied()
    }

    /// Index of the loaded model named `name`.
    pub(crate) fn index_of(&self, name: &str) -> Option<usize> {
        self.assets.iter().position(|asset| asset.name == name)
    }

    /// [`index_of`](Self::index_of), or a contract error saying that `what` requires the model.
    pub(crate) fn require(&self, name: &str, what: &str) -> Result<usize, SceneError> {
        self.index_of(name).ok_or_else(|| contract(format!("{what} requires model {name}")))
    }

    /// Loads `names` (`models/<name>.glb`) and their textures from `store`.
    pub fn resolve(store: &ContentStore, catalog: &Catalog<'_>, names: &[&str]) -> Result<Self, SceneError> {
        Self::resolve_with_texture04_files(store, catalog, names, &[], &[], &[])
    }

    /// [`resolve`](Self::resolve) plus the named wardrobe images (source texture filenames, `texture04`), the room's
    /// decorations and the models of the bound accessories.
    pub fn resolve_with_texture04_files(
        store: &ContentStore,
        catalog: &Catalog<'_>,
        names: &[&str],
        texture_files: &[&str],
        decor: &[RoomDecoration],
        worn: &[&str],
    ) -> Result<Self, SceneError> {
        let load = |name: &str| {
            let model = store.load_model(name).map_err(|source| SceneError::content("model", name, source))?;
            let origin = store
                .model_origin(&format!("models/{name}"))
                .ok_or_else(|| contract(format!("loaded model {name} has no origin")))?;
            let layer = match origin {
                Origin::Base => Origin::Base,
                Origin::Mod(id) => Origin::Mod(id.to_owned()),
            };
            Ok((model, layer))
        };
        let mut models = names.iter().map(|&name| load(name)).collect::<Result<Vec<_>, SceneError>>()?;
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
        let worn_start = models.len();
        for &name in worn {
            let (model, layer) = load(name)?;
            validate_rigid_model(&model).map_err(|source| SceneError::content("model", name, source))?;
            models.push((model, layer));
        }
        let mut fetch = |name: &str| match store.load_texture_image(name) {
            Ok(texture) => Ok(Some(texture)),
            Err(ContentError::Missing(_)) => Ok(None),
            Err(source) => Err(SceneError::content("texture", name, source)),
        };
        let mut result = Self::build(catalog, models, &mut fetch, texture_files, names.len())?;
        result.decorations = decorations;
        result.prop_clips = catalog
            .props()
            .iter()
            .zip(catalog.prop_clips())
            .map(|(&(model, _), clips)| {
                let loaded = if names.contains(&model) { clips.as_slice() } else { &[] };
                let load =
                    |&group: &&str| store.load_anim(group).map_err(|source| SceneError::content("clip", group, source));
                loaded.iter().map(load).collect()
            })
            .collect::<Result<_, SceneError>>()?;
        result.effects = effects_of(store, catalog, &result.assets);
        result.worn_start = worn_start;
        Ok(result)
    }

    /// Binds loaded models: texture records to frames, bones to transforms (garment bones absent from their own
    /// model resolve against OSAKA) and the shop and ending textures. The models come from
    /// `ContentStore::load_model`, which enforces the model contract and OSAKA's contract.
    pub(super) fn build(
        catalog: &Catalog<'_>,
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
                let mut face_slots = [0u64; 4];
                let frames = if index < source_asset_count && record.filename.eq_ignore_ascii_case("osaka_face.tga") {
                    let faces = catalog.faces();
                    let max_slot = faces.iter().map(|face| face.slot).max().unwrap_or(FACE_FRAMES as u32) as usize;
                    let mut frames = vec![0; max_slot];
                    for face in faces {
                        let index = face.slot as usize - 1;
                        face_slots[index / 64] |= 1 << (index % 64);
                        frames[face.slot as usize - 1] = textures.load(&face.texture)?;
                    }
                    let fallback = frames[FACE_FRAMES - 1];
                    for (slot, frame) in frames.iter_mut().enumerate().skip(FACE_FRAMES) {
                        if face_slots[slot / 64] & (1 << (slot % 64)) == 0 {
                            *frame = fallback;
                        }
                    }
                    frames
                } else {
                    let logical = match &record.logical {
                        Some(logical) => logical.clone(),
                        None => resource_key(&record.filename)?,
                    };
                    vec![textures.load(&logical)?]
                };
                resources.push(TextureResource {
                    name: record.name.clone(),
                    fields: record.fields,
                    frames,
                    face_slots,
                });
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
        if assets.iter().any(|asset| asset.name == catalog.tv_model()) {
            shop::load_shop_textures(catalog, &mut textures)?;
        }
        if assets.iter().any(|asset| asset.name == catalog.roll_model()) {
            ending::load_end_textures(catalog, &mut textures)?;
        }
        // Speeches are loaded for the actor they stand over. An image balloon is drawn like the interface: at level 0,
        // and clamped so its edges do not wrap around.
        let mut speeches = Vec::new();
        let mut balloons = Vec::new();
        if assets.iter().any(|asset| asset.name == catalog.actor_model()) {
            for &(name, face) in catalog.speeches() {
                match face {
                    SpeechFace::Image(texture) => {
                        let frame = textures.load(texture)?;
                        textures.list[frame].edge_clamped = true;
                        let image = &textures.list[frame].image;
                        let size = [image.width as f32, image.height as f32];
                        speeches.push(SpeechAsset { name: name.to_owned(), frame, size });
                    }
                    SpeechFace::Lines { lines, style } => {
                        balloons.push(TextBalloon::new(name, lines, *style));
                    }
                }
            }
        }
        textures.ui_scope = false;
        // The overlay models' own textures and the white mask/`__NOTEX__` image stay level 0 too.
        for asset in &assets {
            let menu = catalog.menu_models().contains(&asset.name.as_str());
            if menu || catalog.shop_models().iter().chain(catalog.ending_models()).any(|&name| name == asset.name) {
                for &frame in asset.resources.iter().flat_map(|resource| &resource.frames) {
                    textures.list[frame].ui = true;
                    textures.list[frame].edge_clamped |= menu;
                }
            }
        }
        if let Some(&white) = textures.index.get("WHITETEX") {
            textures.list[white].ui = true;
        }
        let osaka_asset = assets.iter().position(|asset| asset.name == catalog.actor_model());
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
        textures.load_maps(&assets)?;
        let TextureLoader { list: textures, index: texture_name_indices, .. } = textures;
        // The composed balloons are numbered after the loaded textures.
        speeches.extend(balloons.iter().enumerate().map(|(index, balloon)| SpeechAsset {
            name: balloon.name.clone(),
            frame: textures.len() + index,
            size: balloon.size.map(|side| side as f32),
        }));
        let source_asset_count = source_asset_count.min(assets.len());
        let worn_start = assets.len();
        let mut result = Self {
            worn_start,
            speeches,
            balloons,
            overlay_demand: (0, 0),
            assets,
            textures,
            texture_file_indices,
            texture_name_indices,
            decorations: Vec::new(),
            prop_clips: Vec::new(),
            source_asset_count,
            actor_asset: osaka_asset,
            effects: Vec::new(),
        };
        let shop = shop::extra_demand(catalog, &result);
        let ending = ending::extra_demand(catalog, &result);
        result.overlay_demand = (shop.0.max(ending.0), shop.1.max(ending.1));
        Ok(result)
    }

    /// Number of stock assets, excluding appended decorations and accessory models.
    pub fn source_asset_count(&self) -> usize {
        self.source_asset_count
    }

    /// Whether the asset at `index` is the model of an accessory the actor wears, which moves with her.
    pub fn is_worn_model(&self, index: usize) -> bool {
        index >= self.worn_start
    }

    pub(super) fn appearance_texture_index(&self, filename: &str) -> Option<usize> {
        self.texture_file_indices.get(filename).copied()
    }

    /// What one model asks of a frame at most: its draws (every submesh of every node that shows its mesh, since a change of
    /// gates can bring any of them into view) and its skin palette rows (the bones of each drawn submesh's material). A
    /// mesh no node shows counts once, for the paths that draw meshes directly.
    pub(crate) fn demand(&self, asset: usize) -> (usize, usize) {
        let model = &self.assets[asset].model;
        model.meshes.iter().enumerate().fold((0, 0), |total, (index, mesh)| {
            let shown = model.nodes.iter().filter(|node| node.reference == NodeReference::Mesh(index)).count().max(1);
            mesh.submeshes.iter().fold(total, |(draws, rows), submesh| {
                let bones = model.materials.get(submesh.material_index).map_or(0, |material| material.bone_names.len());
                (draws + shown, rows + shown * bones)
            })
        })
    }

    /// How many draws one frame of these assets can hold: what every model asks, what the shop or the
    /// ending draws again, and the speech balloon when the rules declare one. The renderer sizes its constant buffer for
    /// it and a presenter its blend plan.
    pub fn draw_capacity(&self) -> usize {
        (0..self.assets.len()).map(|asset| self.demand(asset).0).sum::<usize>()
            + self.overlay_demand.0
            + usize::from(!self.speeches.is_empty())
    }

    /// How many skin palette rows one frame of these assets can hold: the bones of every drawn submesh's material, and
    /// those of the shop's candidate.
    pub fn palette_capacity(&self) -> usize {
        (0..self.assets.len()).map(|asset| self.demand(asset).1).sum::<usize>() + self.overlay_demand.1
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
        let osaka = self.actor_asset.ok_or_else(|| {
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
    pub(crate) fn material_texture_has_alpha(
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
    use openosaka_content::model::{MeshDef, SceneNode, SubmeshDef};

    #[test]
    fn a_frame_holds_a_draw_for_every_node_that_shows_a_mesh() {
        let node = |name: &str, mesh| SceneNode {
            name: name.into(),
            attribute: 2,
            parent: None,
            children: Vec::new(),
            reference: NodeReference::Mesh(mesh),
        };
        let mesh = |name: &str| MeshDef {
            name: name.into(),
            submeshes: vec![SubmeshDef {
                material: "paint".into(),
                geometry: name.into(),
                material_index: 0,
                geometry_index: 0,
            }],
        };
        let model = ModelAsset {
            name: "sparks".into(),
            nodes: vec![node("a", 0), node("b", 0), node("c", 0)],
            transforms: Vec::new(),
            materials: Vec::new(),
            geometries: Vec::new(),
            meshes: vec![mesh("spark"), mesh("unused")],
            roots: vec![0, 1, 2],
            textures: Vec::new(),
            physics: None,
            lights: Vec::new(),
        };
        let assets = SceneAssets {
            assets: vec![Asset {
                name: "sparks".into(),
                layer: Origin::Base,
                model,
                resources: Vec::new(),
                material_bones: Vec::new(),
                material_resources: Vec::new(),
                geometry_bounds: Vec::new(),
            }],
            textures: Vec::new(),
            texture_file_indices: Default::default(),
            texture_name_indices: Default::default(),
            decorations: Vec::new(),
            prop_clips: Vec::new(),
            source_asset_count: 1,
            worn_start: 1,
            speeches: Vec::new(),
            balloons: Vec::new(),
            overlay_demand: (0, 0),
            actor_asset: None,
            effects: Vec::new(),
        };
        assert_eq!(assets.draw_capacity(), 4);
    }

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
