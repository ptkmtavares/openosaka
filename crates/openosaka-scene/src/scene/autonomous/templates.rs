use super::{
    AutonomousCloth, CLOTH_TYPE6, CLOTH_TYPE7, FramePool, GeometryDef, HashMap, IN_FLIGHT, MaterialDef, MeshDef,
    PreparedCloth, PreparedDraw, PreparedLight, ResolvedSceneQueue, SceneAssets, SceneError, ShaderFamily, SubmeshDef,
    captured_texture_uv, contract, primitive, shader_family, strip_instance_suffix,
};

/// Sort key of a draw: context slot, secondary pass, depth bucket, queue position, submesh (the draw order of the source
/// queues).
pub(super) type DrawKey = (u32, bool, u32, u64, usize);

/// Which product of the camera and the draw's world matrix the vertex program of a draw reads.
#[derive(Clone, Copy)]
pub(super) enum MatrixSpace {
    /// World, view and projection (room and static geometry).
    WorldViewProjection,
    /// View and projection (the dynamic cloth is already in world space).
    ViewProjection,
    /// Projection only (skins carry view space in their palettes).
    Projection,
}

/// What one submesh draw of a queue row is, apart from where the pose and the camera put it: everything `prepare` would
/// otherwise look up again in every pass.
pub(super) struct DrawTemplate<'source> {
    pub(super) submesh_index: usize,
    pub(super) submesh: &'source SubmeshDef,
    pub(super) geometry: &'source GeometryDef,
    pub(super) material: &'source MaterialDef,
    pub(super) primitive_type: u32,
    pub(super) primitive_count: u32,
    pub(super) cloth_index: Option<usize>,
    pub(super) shader_family: ShaderFamily,
    pub(super) matrix_space: MatrixSpace,
    pub(super) texture_resource_name: Option<&'source str>,
    pub(super) texture_frame: usize,
    pub(super) texture_frame_id: usize,
    pub(super) uv_rows: [[f32; 4]; 2],
    /// Bones of the skin palette the draw reads; `None` for a family without one.
    pub(super) palette_bones: Option<usize>,
}

/// The draws of one queue row, in submesh order.
pub(super) struct RowTemplate<'source> {
    pub(super) mesh: &'source MeshDef,
    pub(super) draws: Vec<DrawTemplate<'source>>,
    /// The [`PrepareCache`] epoch the template was built in, 0 before it is built; it is stale once the face selector has
    /// changed since.
    epoch: u64,
}

/// What a row template is built from besides the row itself and the immutable assets.
pub(super) struct TemplateInputs<'a, 'source> {
    pub(super) assets: &'source SceneAssets,
    pub(super) cloths: &'a [AutonomousCloth],
    /// Bones the palette scratch of the scene holds: the most a skinned material may bind.
    pub(super) palette_capacity: usize,
    pub(super) appearance_textures: &'a HashMap<&'source str, &'source str>,
}

/// Lights a frame carries: the scene's own, the shop's overlay light, an overlay skin's and the ending indicator's.
const LIGHTS_HINT: usize = 4;

/// The state `prepare` keeps between passes.
///
/// A row template is built the first time its row is drawn and kept while its inputs hold: the queue rows and their
/// submeshes, the assets, the dynamic cloths (all fixed once the scene exists), the texture overrides of
/// [`AutonomousScene::set_appearance`] and the face selector of the held type-14 values. A change of the order of the queue
/// ([`AutonomousScene::set_prop_parent`]) or of the texture overrides calls [`invalidate`](Self::invalidate); a change of the
/// face selector is noticed by [`sync`](Self::sync), and the templates are then built again in the storage they have. What
/// changes every pass (the material owners' colour and flags, which the time of day fades, the worlds, depths, matrices and
/// palettes) is never kept here.
pub(super) struct PrepareCache<'source> {
    /// Bits of the `osaka_face` selector the kept templates were built for; the outer `None` = nothing built.
    face_selector: Option<Option<u32>>,
    /// Changes with the face selector (it starts at 1, the epoch of an unbuilt template being 0): a template of another
    /// epoch is built again.
    epoch: u64,
    /// One slot per queue row, in queue order, with the room for the row's draws.
    rows: Vec<RowTemplate<'source>>,
    /// Scratch of the draw sort: key and place of every draw.
    pub(super) order: Vec<(DrawKey, usize)>,
    /// The vectors of the scenes `prepare` handed out, taken back once no frame holds them.
    pub(super) draws: FramePool<PreparedDraw<'source, 'source>>,
    pub(super) palette_rows: FramePool<[[f32; 4]; 3]>,
    pub(super) lights: FramePool<PreparedLight<'source>>,
    pub(super) cloths: FramePool<PreparedCloth>,
}

impl<'source> PrepareCache<'source> {
    /// A cache for `queue`: a slot for each row with the room for its draws, and pools whose vectors are ready for the most
    /// a frame holds: the room's draws and skin palette rows, and the draws and palette rows of the overlay that adds the
    /// most (`overlay`: draws, palette rows).
    pub(super) fn new(
        assets: &'source SceneAssets,
        queue: &[ResolvedSceneQueue<'source>],
        cloths: usize,
        overlay: (usize, usize),
    ) -> Self {
        let draws = queue.iter().map(|row| row.submeshes.len()).sum::<usize>();
        let palette_rows = queue
            .iter()
            .map(|row| {
                let asset = &assets.assets[row.asset_index];
                let mesh = &asset.model.meshes[row.mesh_index];
                row.submeshes
                    .iter()
                    .map(|&submesh| asset.material_bones[mesh.submeshes[submesh].material_index].len())
                    .sum::<usize>()
            })
            .sum::<usize>()
            + overlay.1;
        Self {
            face_selector: None,
            epoch: 1,
            rows: queue
                .iter()
                .map(|row| RowTemplate {
                    mesh: &assets.assets[row.asset_index].model.meshes[row.mesh_index],
                    draws: Vec::with_capacity(row.submeshes.len()),
                    epoch: 0,
                })
                .collect(),
            order: Vec::with_capacity(draws + overlay.0),
            draws: FramePool::with_capacity(IN_FLIGHT, draws + overlay.0),
            palette_rows: FramePool::with_capacity(IN_FLIGHT, palette_rows),
            lights: FramePool::with_capacity(IN_FLIGHT, LIGHTS_HINT),
            cloths: FramePool::with_capacity(IN_FLIGHT, cloths),
        }
    }

    /// Drops every template: the next pass builds the rows it draws again.
    pub(super) fn invalidate(&mut self) {
        self.face_selector = None;
    }

    /// Starts a pass: keeps the templates only while they were built for this face selector. A new selector makes them
    /// stale, not gone: each is built again in its own storage when its row is drawn.
    pub(super) fn sync(&mut self, face_selector: Option<f32>) {
        let selector = Some(face_selector.map(f32::to_bits));
        if self.face_selector != selector {
            self.epoch += 1;
            self.face_selector = selector;
        }
    }

    /// The template of queue row `index`, built from `owner` when it is not kept. [`sync`](Self::sync) comes first in the pass.
    pub(super) fn row(
        &mut self,
        index: usize,
        owner: &ResolvedSceneQueue<'source>,
        face_selector: Option<f32>,
        inputs: &TemplateInputs<'_, 'source>,
    ) -> Result<&RowTemplate<'source>, SceneError> {
        let epoch = self.epoch;
        let row = self
            .rows
            .get_mut(index)
            .ok_or_else(|| contract(format!("autonomous queue row {} has no draw template", index + 1)))?;
        if row.epoch != epoch {
            build_row(index, owner, face_selector, inputs, row)?;
            row.epoch = epoch;
        }
        Ok(row)
    }
}

fn build_row<'source>(
    queue_index: usize,
    owner: &ResolvedSceneQueue<'source>,
    face_selector: Option<f32>,
    inputs: &TemplateInputs<'_, 'source>,
    row: &mut RowTemplate<'source>,
) -> Result<(), SceneError> {
    let assets = inputs.assets;
    let asset = &assets.assets[owner.asset_index];
    let mesh = &asset.model.meshes[owner.mesh_index];
    if owner.materials.len() != owner.submeshes.len() {
        return Err(contract(format!(
            "autonomous queue row {} has {} material owners for {} HGM submeshes",
            queue_index + 1,
            owner.materials.len(),
            owner.submeshes.len()
        )));
    }
    row.mesh = mesh;
    let draws = &mut row.draws;
    draws.clear();
    draws.reserve(owner.submeshes.len());
    for &submesh_index in &owner.submeshes {
        let submesh = mesh.submeshes.get(submesh_index).ok_or_else(|| {
            contract(format!("autonomous queue row {}: HGM submesh {} is missing", queue_index + 1, submesh_index))
        })?;
        let geometry = &asset.model.geometries[submesh.geometry_index];
        let material = &asset.model.materials[submesh.material_index];
        let shader_family = shader_family(geometry, material).map_err(|error| {
            SceneError::within(format!("autonomous queue row {} submesh {}", queue_index + 1, submesh_index), error)
        })?;
        let (texture_resource_name, texture_frame, texture_frame_id, uv_rows) = prepared_texture_from_setup(
            assets,
            owner.asset_index,
            submesh.material_index,
            shader_family,
            queue_index,
            face_selector,
            inputs.appearance_textures,
        )
        .map_err(|error| {
            SceneError::within(
                format!(
                    "autonomous queue row {} mesh {}/{} material {}",
                    queue_index + 1,
                    owner.source_mesh,
                    owner.source_transform,
                    material.name
                ),
                error,
            )
        })?;
        let matrix_space = match shader_family {
            ShaderFamily::Room | ShaderFamily::Static => MatrixSpace::WorldViewProjection,
            ShaderFamily::OverlayStatic | ShaderFamily::OverlayRoom | ShaderFamily::OverlayFlat => {
                return Err(contract("queued room draws cannot select an overlay shader family".into()));
            }
            ShaderFamily::Dynamic => MatrixSpace::ViewProjection,
            ShaderFamily::Skin3 | ShaderFamily::Skin4 | ShaderFamily::Skin2 => MatrixSpace::Projection,
        };
        let palette_bones = if matches!(matrix_space, MatrixSpace::Projection) {
            let bones = asset.material_bones[submesh.material_index].len();
            if bones > inputs.palette_capacity {
                return Err(contract(format!(
                    "{}/{}: autonomous skin palette of {} bones exceeds preallocated scratch {}",
                    asset.name, material.name, bones, inputs.palette_capacity
                )));
            }
            Some(bones)
        } else {
            None
        };
        let (primitive_type, primitive_count) =
            primitive(geometry).map_err(|error| SceneError::within(asset.name.clone(), error))?;
        let cloth_index = if matches!(material.source_type, CLOTH_TYPE6 | CLOTH_TYPE7) {
            Some(
                inputs
                    .cloths
                    .iter()
                    .position(|cloth| {
                        cloth.asset_index == owner.asset_index && cloth.geometry_index == submesh.geometry_index
                    })
                    .ok_or_else(|| {
                        contract(format!(
                            "{}/{}: no autonomous dynamic cloth solver matches its source geometry",
                            asset.name, geometry.name
                        ))
                    })?,
            )
        } else {
            None
        };
        draws.push(DrawTemplate {
            submesh_index,
            submesh,
            geometry,
            material,
            primitive_type,
            primitive_count,
            cloth_index,
            shader_family,
            matrix_space,
            texture_resource_name,
            texture_frame,
            texture_frame_id,
            uv_rows,
            palette_bones,
        });
    }
    Ok(())
}

#[expect(clippy::type_complexity, reason = "one-off tuple shape; an alias would only hide it")]
fn prepared_texture_from_setup<'source>(
    assets: &'source SceneAssets,
    asset_index: usize,
    material_index: usize,
    shader: ShaderFamily,
    queue_index: usize,
    face_selector: Option<f32>,
    appearance_textures: &HashMap<&'source str, &'source str>,
) -> Result<(Option<&'source str>, usize, usize, [[f32; 4]; 2]), SceneError> {
    let material = &assets.assets[asset_index].model.materials[material_index];
    let binding = assets.material_texture_resource(asset_index, material_index)?;
    let appearance_filename = (asset_index < assets.source_asset_count())
        .then(|| {
            appearance_textures
                .get(material.name.as_str())
                .or_else(|| appearance_textures.get(strip_instance_suffix(&material.name)))
                .copied()
        })
        .flatten();
    let bound_texture_name = match (appearance_filename, binding) {
        (Some(filename), _) => filename,
        (None, Some((resource_asset, resource))) => assets.assets[resource_asset]
            .resources
            .get(resource)
            .ok_or_else(|| {
                contract(format!(
                    "autonomous queue row {}: static material {} has no exact HGM texture resource",
                    queue_index + 1,
                    material.name
                ))
            })?
            .name
            .as_str(),
        (None, None) => "dummyTex",
    };
    let unit_uv = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0]];
    let uv_rows = if shader == ShaderFamily::Static && asset_index < assets.source_asset_count() {
        let uv_values = captured_texture_uv(bound_texture_name);
        let [translation_x, translation_y, angle, scale_x, scale_y] = uv_values;
        if translation_x != 0.0 || translation_y != 0.0 || angle != 0.0 || scale_x != 1.0 || scale_y != 1.0 {
            return Err(contract(format!(
                "static UV owner {bound_texture_name:?}: non-neutral source transform is outside the qualified CPU profile"
            )));
        }
        [[scale_x, 0.0, 0.0, translation_x], [0.0, scale_y, 0.0, translation_y]]
    } else {
        unit_uv
    };
    let Some((resource_asset_index, resource_index)) = binding else {
        let white = assets.texture_name_indices.get("WHITETEX").copied().ok_or_else(|| {
            contract(format!(
                "{}/{}: explicit no-texture material has no resolved WHITETEX source",
                assets.assets[asset_index].name, material.name
            ))
        })?;
        return Ok((None, 0, white, uv_rows));
    };
    let resource_asset = &assets.assets[resource_asset_index];
    let resource = resource_asset.resources.get(resource_index).ok_or_else(|| {
        contract(format!(
            "{}/{}: HGM texture resource index {resource_index} is absent",
            resource_asset.name, material.name
        ))
    })?;
    if resource.frames.is_empty() {
        return Err(contract(format!(
            "{}/{}: source texture resource {:?} has no resolved frames",
            resource_asset.name, material.name, resource.name
        )));
    }
    if let Some(filename) = appearance_filename {
        let texture_frame = assets.appearance_texture_index(filename).ok_or_else(|| {
            contract(format!(
                "{}/{}: appearance texture {filename:?} was not preloaded from texture04",
                resource_asset.name, material.name
            ))
        })?;
        return Ok((Some(filename), 0, texture_frame, uv_rows));
    }
    let source_texture = resource_asset.model.textures.get(resource_index).ok_or_else(|| {
        contract(format!(
            "{}/{}: HGM texture metadata index {resource_index} is absent",
            resource_asset.name, material.name
        ))
    })?;
    let texture_frame = if asset_index < assets.source_asset_count()
        && source_texture.filename.eq_ignore_ascii_case("osaka_face.tga")
    {
        let selector = face_selector.ok_or_else(|| {
            contract(format!("autonomous queue row {}: OSAKA_FACE requires a held type-14 selector", queue_index + 1))
        })?;
        if !selector.is_finite() || selector.trunc() < i32::MIN as f32 || selector.trunc() > i32::MAX as f32 {
            return Err(contract(format!(
                "autonomous queue row {}: source face selector is outside signed-int range",
                queue_index + 1
            )));
        }
        let decremented = (selector.trunc() as i32).saturating_sub(1);
        if decremented < 0 { 0 } else { (decremented as usize).min(resource.frames.len() - 1) }
    } else if resource.frames.len() == 1 {
        0
    } else {
        return Err(contract(format!(
            "{}/{}: animated resource {:?} has no qualified source selector",
            resource_asset.name, material.name, resource.name
        )));
    };
    Ok((Some(resource.name.as_str()), texture_frame, resource.frames[texture_frame], uv_rows))
}
