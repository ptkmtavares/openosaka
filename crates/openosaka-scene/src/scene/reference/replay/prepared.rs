//! The prepared scene of a replayed phase: joins the queued draws with their materials, textures, skin palettes and the
//! phase light, in the source's draw order.
use super::{
    CLEAR_FLAGS, CLOTH_TYPE7, DRAWS_PER_QUEUED_HINT, DynamicCloth, PALETTE_ROWS_PER_QUEUED_HINT, PreparedCloth,
    PreparedDraw, PreparedScene, QueuePass, SceneAssets, SceneError, SceneState, ShaderFamily, VertexSource, argb_rgba,
    contract, depth_bucket, math, primitive, same_f32_words, same_vec4_words, shader_family, shader_rows,
    source_name_matches,
};

impl<'source> SceneState<'source> {
    pub(super) fn build_prepared_scene(
        &mut self,
        phase: &'static str,
    ) -> Result<PreparedScene<'source, 'source>, SceneError> {
        if let Some((row, _, _)) = self.pending_cloth.as_ref() {
            return Err(contract(format!(
                "phase {phase}: outer cloth callback {} has incomplete recursive palette inputs",
                self.inputs.calls[*row].sequence
            )));
        }
        if let Some((queue_index, _, _, _)) = self.pending_queue.as_ref() {
            return Err(contract(format!(
                "phase {phase}: queue {} has an incomplete nested world getter",
                self.inputs.queue[*queue_index].sequence
            )));
        }
        if self.phase_queues.is_empty() {
            return Err(contract(format!("phase {phase}: source render queue is empty")));
        }
        let camera = self.phase_queues[0].camera;
        if self.phase_queues.iter().any(|queued| queued.camera != camera) {
            return Err(contract(format!("phase {phase}: queued source draws consume different camera snapshots")));
        }
        let view_projection = math::multiply(&camera.view, &camera.projection);
        let ambient = self
            .current_ambient
            .ok_or_else(|| contract(format!("phase {phase}: source ambient callback is missing")))?;
        let phase_light = *self
            .phase_lights
            .first()
            .ok_or_else(|| contract(format!("phase {phase}: source point-light callback is missing")))?;
        for light in self.phase_lights.iter().skip(1) {
            if light.source_transform_name != phase_light.source_transform_name
                || !same_vec4_words(light.rgba, phase_light.rgba)
                || !same_vec4_words(light.world_position, phase_light.world_position)
                || !same_vec4_words(light.view_position, phase_light.view_position)
            {
                return Err(contract(format!(
                    "phase {phase} light callback sequence {}: varying per-draw light inputs lack an exact draw association",
                    light.sequence
                )));
            }
        }
        let mut draws = Vec::with_capacity(self.phase_queues.len() * DRAWS_PER_QUEUED_HINT);
        let mut palette_rows = Vec::with_capacity(self.phase_queues.len() * PALETTE_ROWS_PER_QUEUED_HINT);
        for queued in self.phase_queues.iter().copied() {
            let queue_input = &self.inputs.queue[queued.queue_index];
            let asset_index = queued.asset_index;
            let mesh_index = queued.mesh_index;
            let asset = &self.assets.assets[asset_index];
            let mesh = &asset.model.meshes[mesh_index];
            let material_rows = self.inputs.queue_materials.get(queued.queue_index).ok_or_else(|| {
                contract(format!(
                    "queue-inputs sequence {}: exact callback-order material span is missing",
                    queue_input.sequence
                ))
            })?;
            let submesh_indices = self.queue_submeshes.get(queued.queue_index).ok_or_else(|| {
                contract(format!("queue-inputs sequence {}: exact HGM submesh join is missing", queue_input.sequence))
            })?;
            if material_rows.len() != submesh_indices.len() {
                return Err(contract(format!(
                    "queue-inputs sequence {} mesh {:?}: {} source material spans have {} exact HGM joins",
                    queue_input.sequence,
                    mesh.name,
                    material_rows.len(),
                    submesh_indices.len()
                )));
            }
            let mut cached_object_light = None;
            for (material_ordinal, &submesh_index) in submesh_indices.iter().enumerate() {
                let submesh = mesh.submeshes.get(submesh_index).ok_or_else(|| {
                    contract(format!(
                        "queue-inputs sequence {}: HGM submesh {} is missing",
                        queue_input.sequence, submesh_index
                    ))
                })?;
                let geometry = &asset.model.geometries[submesh.geometry_index];
                let material = &asset.model.materials[submesh.material_index];
                let material_input_index = material_rows[material_ordinal];
                let material_input = &self.inputs.materials[material_input_index];
                if material_input.phase != phase
                    || !source_name_matches(&material_input.source_material, &material.name)
                    || !source_name_matches(&material_input.source_geometry, &geometry.name)
                {
                    return Err(contract(format!(
                        "queue-inputs sequence {} submesh {}: callback-order material {}/{} does not exactly match HGM {}/{}",
                        queue_input.sequence,
                        submesh_index,
                        material_input.source_material,
                        material_input.source_geometry,
                        material.name,
                        geometry.name
                    )));
                }
                if self.phase_material_used[material_input_index] {
                    return Err(contract(format!(
                        "material-inputs sequence {} is consumed by multiple queued HGM submeshes",
                        material_input.sequence
                    )));
                }
                let pass = if material_input.flags.iter().all(|flag| *flag == 0) {
                    QueuePass::Primary
                } else {
                    QueuePass::Secondary
                };
                let bucket = depth_bucket(queued.signed_depth, queue_input.far, queue_input.bucket_count, pass)
                    .map_err(|error| contract(format!("queue-inputs sequence {}: {error}", queue_input.sequence)))?;
                let shader_family = shader_family(geometry, material).map_err(|error| {
                    contract(format!(
                        "queue-inputs sequence {} submesh {}: {error}",
                        queue_input.sequence, submesh_index
                    ))
                })?;
                let (texture_resource_name, texture_frame, texture_frame_id, uv_rows) = self.prepared_texture(
                    asset_index,
                    submesh.material_index,
                    shader_family,
                    phase,
                    queue_input.sequence,
                )?;
                // Preserve the source float32 call grouping: (W*V)*P, not W*(V*P).
                let matrix = match shader_family {
                    ShaderFamily::Room | ShaderFamily::Static => {
                        let world_view = math::multiply(&queued.world, &queued.camera.view);
                        math::multiply(&world_view, &queued.camera.projection)
                    }
                    ShaderFamily::OverlayStatic | ShaderFamily::OverlayRoom | ShaderFamily::OverlayFlat => {
                        return Err(contract("queued room draws cannot select an overlay shader family".into()));
                    }
                    ShaderFamily::Dynamic => view_projection,
                    ShaderFamily::Skin3 | ShaderFamily::Skin4 | ShaderFamily::Skin2 => queued.camera.projection,
                };
                let palette_start = palette_rows.len();
                if matches!(shader_family, ShaderFamily::Skin3 | ShaderFamily::Skin4 | ShaderFamily::Skin2) {
                    let material_bones = &asset.material_bones[submesh.material_index];
                    if material_bones.len() > self.palette_scratch.len() {
                        return Err(contract(format!(
                            "{}/{}: source skin palette of {} bones exceeds preallocated scratch {}",
                            asset.name,
                            material.name,
                            material_bones.len(),
                            self.palette_scratch.len()
                        )));
                    }
                    let consumer_rows = self.inputs.skin_consumers_by_draw
                        .get(&(queue_input.sequence, material_input.sequence, phase))
                        .ok_or_else(|| contract(format!("queue-inputs sequence {} material {} {}/{}: exact ordered palette consumers are missing",
                        queue_input.sequence, material_input.sequence, asset.name, material.name)))?;
                    if consumer_rows.len() != material_bones.len() {
                        return Err(contract(format!(
                            "queue-inputs sequence {} material {} {}/{}: {} source getters do not cover {} HGM bone slots",
                            queue_input.sequence,
                            material_input.sequence,
                            asset.name,
                            material.name,
                            consumer_rows.len(),
                            material_bones.len()
                        )));
                    }
                    for (bone_index, &consumer_index) in consumer_rows.iter().enumerate() {
                        let consumer = &self.inputs.skin_consumers[consumer_index];
                        if !source_name_matches(&consumer.node, &material.bone_names[bone_index]) {
                            return Err(contract(format!(
                                "skin-consumer-inputs sequence {}: source node {:?} differs from HGM bone slot {} {:?}",
                                consumer.sequence, consumer.node, bone_index, material.bone_names[bone_index]
                            )));
                        }
                        let matrix = self.skin_palette.get(&(consumer.sequence, phase)).ok_or_else(|| contract(format!("queue-inputs sequence {} material {} bone {:?}: exact consumed source matrix at getter {} is missing",
                        queue_input.sequence, material.name, material.bone_names[bone_index],
                        consumer.sequence)))?;
                        self.palette_scratch[bone_index] = *matrix;
                    }
                    for matrix in &self.palette_scratch[..material_bones.len()] {
                        let rows = shader_rows(matrix);
                        palette_rows.push([rows[0], rows[1], rows[2]]);
                    }
                }
                let palette_end = palette_rows.len();
                self.phase_material_used[material_input_index] = true;
                let (primitive_type, primitive_count) =
                    primitive(geometry).map_err(|error| contract(format!("{}/{error}", asset.name)))?;
                let light = phase_light;
                let object_light = match cached_object_light {
                    Some(l) => l,
                    None => {
                        let inverse_world = math::inverse(&queued.world).map_err(|error| {
                            contract(format!("queue-inputs sequence {} world inverse: {error}", queue_input.sequence))
                        })?;
                        let computed = math::transform_point4(
                            [light.world_position[0], light.world_position[1], light.world_position[2]],
                            &inverse_world,
                        );
                        cached_object_light = Some(computed);
                        computed
                    }
                };
                let cloth_index = (material.source_type == CLOTH_TYPE7).then_some(0);
                draws.push(PreparedDraw {
                    queue_sequence: queue_input.sequence,
                    material_sequence: material_input.sequence,
                    context_slot: queue_input.context_slot,
                    pass,
                    bucket,
                    source_mesh_name: &queue_input.source_mesh,
                    source_transform_name: &queue_input.source_transform,
                    asset_index,
                    mesh_index,
                    submesh_index,
                    geometry_index: submesh.geometry_index,
                    material_index: submesh.material_index,
                    mesh,
                    submesh,
                    geometry,
                    material,
                    primitive_type,
                    first_index: 0,
                    index_count: geometry.index_count,
                    vertex_count: geometry.vertex_count,
                    primitive_count,
                    vertex_source: if cloth_index.is_some() { VertexSource::DynamicCloth } else { VertexSource::Model },
                    cloth_index,
                    shader_family,
                    depth_write: pass == QueuePass::Primary,
                    texture_resource_name,
                    texture_frame,
                    texture_frame_id,
                    matrix_register_base: shader_family.matrix_register_base(),
                    matrix_rows: shader_rows(&matrix),
                    perspective_projection: false,
                    world: queued.world,
                    palette_rows: palette_start..palette_end,
                    // SDK 46a951..46a973 overwrites alpha immediately before c78 upload.
                    material_rgba: [
                        material_input.rgb[0],
                        material_input.rgb[1],
                        material_input.rgb[2],
                        1.0 - material_input.transparency,
                    ],
                    material_extra: material_input.extra,
                    source_flags: material_input.flags,
                    ambient,
                    uv_rows,
                    light_index: 0,
                    object_light_position: object_light,
                    generated: false,
                    balloon_tip: None,
                });
            }
        }
        for (index, material) in self.inputs.materials.iter().enumerate() {
            if material.phase == phase && !self.phase_material_used[index] {
                return Err(contract(format!(
                    "phase {phase} material-inputs sequence {} has no exact queued HGM submesh",
                    material.sequence
                )));
            }
        }
        draws.sort_by_key(|draw| {
            (
                draw.context_slot,
                match draw.pass {
                    QueuePass::Primary => 0_u8,
                    QueuePass::Secondary => 1_u8,
                },
                draw.bucket,
                draw.queue_sequence,
                draw.submesh_index,
            )
        });
        let clear = &self.inputs.clear_config;
        if clear.flags != CLEAR_FLAGS || clear.depth.to_bits() != 1.0_f32.to_bits() {
            return Err(contract(format!(
                "clear-inputs sequence {} site {:?}: flags/depth/stencil unsupported (flags=0x{:x}, depth={}, stencil={}, sourceColor=0x{:08x}, sourceDepth=0x{:08x})",
                clear.sequence,
                clear.site,
                clear.flags,
                clear.depth,
                clear.stencil,
                clear.source_color,
                clear.source_depth
            )));
        }
        let revision = self.next_revision;
        self.next_revision =
            self.next_revision.checked_add(1).ok_or(SceneError::Exhausted("prepared scene revision"))?;
        let cloth = if self.cloth_updated { self.cloth.as_ref().map(DynamicCloth::prepared_output) } else { None };
        let cloths: Vec<PreparedCloth> = cloth.iter().cloned().collect();
        Ok(PreparedScene {
            phase,
            producer_id: self.producer_id,
            revision,
            camera,
            projection_rows: shader_rows(&camera.projection),
            pv_rows: shader_rows(&view_projection),
            draws: draws.into(),
            palette_rows: palette_rows.into(),
            clear_rgba: argb_rgba(clear.color_argb),
            clear_depth: clear.depth,
            ambient,
            lights: self.phase_lights.clone().into(),
            overlay: None,
            ui: None,
            cloth,
            cloths: cloths.into(),
        })
    }

    #[expect(clippy::type_complexity, reason = "one-off tuple shape; an alias would only hide it")]
    fn prepared_texture(
        &self,
        asset_index: usize,
        material_index: usize,
        shader: ShaderFamily,
        phase: &'static str,
        queue_sequence: u64,
    ) -> Result<(Option<&'source str>, usize, usize, [[f32; 4]; 2]), SceneError> {
        let assets: &'source SceneAssets = self.assets;
        let material = &assets.assets[asset_index].model.materials[material_index];
        // Own texture records only: the selected replay set binds OSAKA-imported resources as no texture.
        let own_resource = assets.assets[asset_index].material_resources[material_index];
        let unit_uv = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0]];
        let uv_rows = if shader == ShaderFamily::Static {
            let expected_resource_name = match own_resource {
                Some(resource) => assets.assets[asset_index].resources.get(resource)
                    .ok_or_else(|| contract(format!("queue-inputs sequence {queue_sequence}: static material {} has no exact HGM texture resource",
                    material.name)))?.name.as_str(),
                // The measured SDK __NOTEX__ resource has its own UV producer.
                None => "dummyTex",
            };
            let mut uv_index: Option<usize> = None;
            for (index, uv) in self.inputs.uv.iter().enumerate() {
                if self.inputs.uv_phases[index] != phase || !source_name_matches(&uv.resource, expected_resource_name) {
                    continue;
                }
                if let Some(previous_index) = uv_index {
                    let previous = &self.inputs.uv[previous_index];
                    if previous.values.iter().zip(uv.values).any(|(left, right)| !same_f32_words(*left, right)) {
                        return Err(contract(format!(
                            "phase {phase} UV resource {:?}: varying source cache inputs have no exact draw association",
                            expected_resource_name
                        )));
                    }
                } else {
                    uv_index = Some(index);
                }
            }
            let index = uv_index.ok_or_else(|| {
                contract(format!(
                    "queue-inputs sequence {queue_sequence}: static shader has no exact source UV cache input for {:?}",
                    expected_resource_name
                ))
            })?;
            let uv = &self.inputs.uv[index];
            let [translation_x, translation_y, angle, scale_x, scale_y] = uv.values;
            if translation_x != 0.0 || translation_y != 0.0 || angle != 0.0 || scale_x != 1.0 || scale_y != 1.0 {
                return Err(contract(format!(
                    "uv-inputs resource {:?} epochs {}/{}: non-neutral source transform is outside the qualified CPU profile",
                    uv.resource, uv.source_epoch, uv.cache_epoch
                )));
            }
            [[scale_x, 0.0, 0.0, translation_x], [0.0, scale_y, 0.0, translation_y]]
        } else {
            unit_uv
        };
        let Some(resource_index) = own_resource else {
            let white = self.assets.texture_name_indices.get("WHITETEX").copied().ok_or_else(|| {
                contract(format!(
                    "{}/{}: explicit no-texture material has no resolved WHITETEX source",
                    self.assets.assets[asset_index].name, material.name
                ))
            })?;
            return Ok((None, 0, white, uv_rows));
        };
        let asset = &assets.assets[asset_index];
        let resource = asset.resources.get(resource_index).ok_or_else(|| {
            contract(format!("{}/{}: HGM texture resource index {resource_index} is absent", asset.name, material.name))
        })?;
        if resource.frames.is_empty() {
            return Err(contract(format!(
                "{}/{}: source texture resource {:?} has no resolved frames",
                asset.name, material.name, resource.name
            )));
        }
        let source_texture = asset.model.textures.get(resource_index).ok_or_else(|| {
            contract(format!(
                "{}/{}: source texture metadata index {resource_index} is absent",
                asset.name, material.name
            ))
        })?;
        let texture_frame = if source_texture.filename.eq_ignore_ascii_case("osaka_face.tga") {
            let selector = self.face_selector.ok_or_else(|| {
                contract(format!(
                    "queue-inputs sequence {queue_sequence}: OSAKA_FACE requires a preceding generated face selector"
                ))
            })?;
            if !selector.is_finite() || selector.trunc() < i32::MIN as f32 || selector.trunc() > i32::MAX as f32 {
                return Err(contract(format!(
                    "queue-inputs sequence {queue_sequence}: source face selector is outside signed-int range"
                )));
            }
            let decremented = (selector.trunc() as i32).saturating_sub(1);
            if decremented < 0 { 0 } else { (decremented as usize).min(resource.frames.len() - 1) }
        } else if resource.frames.len() == 1 {
            0
        } else {
            return Err(contract(format!(
                "{}/{}: animated resource {:?} has no qualified source selector",
                asset.name, material.name, resource.name
            )));
        };
        Ok((Some(resource.name.as_str()), texture_frame, resource.frames[texture_frame], uv_rows))
    }
}
