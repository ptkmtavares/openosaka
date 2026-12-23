use super::templates::DrawTemplate;
use super::{
    AutonomousScene, CLEAR_ARGB, CLEAR_DEPTH, DrawKey, MatrixSpace, PreparedDraw, PreparedLight, PreparedScene,
    QueuePass, QueuedSceneEntry, RetainedUi, SceneError, TemplateInputs, UiKind, VertexSource, argb_rgba, contract,
    depth_bucket, math, shader_rows, shop,
};
use super::{CameraMatrices, Mat4, PoseState};
use crate::PreparedCard;
use crate::overlay::ending::EndingFrame;
use crate::overlay::shop::OverlayCamera;
use crate::scene::BlendQueueId;

impl<'source> AutonomousScene<'source> {
    /// Builds draw data from the current pass without advancing camera or solver state.
    ///
    /// Repeated calls between [`advance_pass`](Self::advance_pass) calls return
    /// the same pass revision, camera, cloth output, and draw data.
    pub fn prepare(&mut self) -> Result<PreparedScene<'source, 'source>, SceneError> {
        let camera = self
            .current_camera
            .ok_or(SceneError::Order("autonomous scene prepared before an engine pass was advanced"))?;
        let epoch = self.epoch;
        let view_projection = math::multiply(&camera.view, &camera.projection);
        let light = self.prepare_light(&camera, epoch)?;
        self.collect_queue(camera, epoch)?;
        let face_selector = self.held_texture_selector.get("osaka_face").copied();
        self.cache.sync(face_selector);
        let (draw_count, palette_count) = self.queue_capacity(face_selector)?;
        let mut draw_buffer = self.cache.draws.checkout();
        let draws = draw_buffer.make_mut();
        draws.reserve(draw_count + usize::from(!self.catalog.speech_textures().is_empty()));
        let mut palette_buffer = self.cache.palette_rows.checkout();
        let palette_rows = palette_buffer.make_mut();
        palette_rows.reserve(palette_count);
        self.emit_queue(&light, &view_projection, face_selector, draws, palette_rows)?;
        let smoke_camera = self.overlays.smoke_camera.unwrap_or(camera);
        let ending = self.ending_frame(smoke_camera)?;
        let ending_main_len = ending.as_ref().map_or(0, |frame| frame.main_len);
        // The ending's smoke is queued into the main context before the main root (`0041d257` vs `00453930`):
        // the scene rows move behind the smoke ordinals, then everything sorts together.
        for draw in draws.iter_mut() {
            draw.queue_sequence += ending_main_len as u64;
        }
        if ending_main_len > 0
            && let Some(work) = self.overlays.ending.as_mut().map(|ending| &mut ending.work)
        {
            draws.append(&mut work.main);
        }
        sort_draws(draws, &mut self.cache.order);
        let mut room_light = light;
        self.tint_room(&mut room_light, draws);
        let mod_lights = self.mod_lights(epoch)?;
        let mut light_buffer = self.cache.lights.checkout();
        let lights = light_buffer.make_mut();
        lights.push(room_light);
        let ending_shown = ending.is_some();
        let mut card = None;
        let (mut ui, mut overlay) = self.append_overlays(&light, ending, draws, palette_rows, lights, &mut card)?;
        if !ending_shown && let Some(mut speech) = self.speech_draw(&camera)? {
            speech.draw.queue_sequence = draws.len() as u64;
            overlay.get_or_insert(speech.camera);
            ui.get_or_insert(RetainedUi {
                draw_start: draws.len(),
                palette_start: palette_rows.len(),
                viewport: speech.viewport,
                kind: UiKind::Speech,
                speech: None,
            })
            .speech = Some(speech.anchor);
            draws.push(speech.draw);
        }
        let mut cloth_buffer = self.cache.cloths.checkout();
        cloth_buffer.make_mut().extend(self.garments.cloths.iter().map(|cloth| cloth.solver.prepared_output()));
        let cloths = self.cache.cloths.finish(cloth_buffer);
        let cloth = cloths.first().cloned();
        let revision = self.revision;
        Ok(PreparedScene {
            phase: "autonomous",
            producer_id: self.producer_id,
            revision,
            camera,
            projection_rows: shader_rows(&camera.projection),
            pv_rows: shader_rows(&view_projection),
            draws: self.cache.draws.finish(draw_buffer),
            palette_rows: self.cache.palette_rows.finish(palette_buffer),
            clear_rgba: argb_rgba(CLEAR_ARGB),
            clear_depth: CLEAR_DEPTH,
            ambient: self.gates.time_of_day_vectors[1],
            lights: self.cache.lights.finish(light_buffer),
            mod_lights,
            screen: self.screen,
            shader_seconds: self.shader_seconds,
            fade: self.fade,
            card,
            overlay,
            ui,
            cloth,
            cloths,
        })
    }

    fn prepare_light(&mut self, camera: &CameraMatrices, epoch: u64) -> Result<PreparedLight<'source>, SceneError> {
        let light_world = self.pose.global_at(self.light_node, epoch)?;
        let world_position = [light_world[12], light_world[13], light_world[14], 1.0];
        let view_position =
            math::transform_point4([world_position[0], world_position[1], world_position[2]], &camera.view);
        Ok(PreparedLight {
            sequence: 0,
            source_transform_name: self.catalog.light_owner().transform.as_str(),
            rgba: self.gates.time_of_day_vectors[0],
            world_position,
            view_position,
        })
    }

    fn collect_queue(&mut self, camera: CameraMatrices, epoch: u64) -> Result<(), SceneError> {
        self.queued.clear();
        for (queue_index, queue) in self.queue.iter().enumerate() {
            if !self.pose.render_enabled(queue.transform_node)? {
                continue;
            }
            if let Some(&Some(root)) = self.prop_roots.get(queue.asset_index)
                && self.pose.render_gate(root)? == 0.0
            {
                continue;
            }
            let world = self.pose.global_at(queue.transform_node, epoch)?;
            if queue.collapsed(&world) {
                continue;
            }
            let signed_depth = math::transform_position([world[12], world[13], world[14]], &camera.view)[2];
            if !signed_depth.is_finite() {
                return Err(contract(format!(
                    "autonomous queue row {} generated a non-finite view depth",
                    queue_index + 1
                )));
            }
            self.queued.push(QueuedSceneEntry {
                queue_index,
                asset_index: queue.asset_index,
                mesh_index: queue.mesh_index,
                world,
                camera,
                signed_depth,
            });
        }
        if self.queued.is_empty() {
            return Err(contract("autonomous scene render queue is empty".into()));
        }
        Ok(())
    }

    fn queue_capacity(&mut self, face_selector: Option<f32>) -> Result<(usize, usize), SceneError> {
        let inputs = TemplateInputs {
            assets: self.assets,
            cloths: &self.garments.cloths,
            palette_capacity: self.palette_scratch.len(),
            appearance_textures: &self.appearance_textures,
        };
        let (mut draw_count, mut palette_count) = (0, 0);
        for queued in &self.queued {
            let owner = &self.queue[queued.queue_index];
            let row = self.cache.row(queued.queue_index, owner, face_selector, &inputs)?;
            draw_count += row.draws.len();
            palette_count += row.draws.iter().filter_map(|draw| draw.palette_bones).sum::<usize>();
        }
        Ok((draw_count, palette_count))
    }

    fn emit_queue(
        &mut self,
        light: &PreparedLight<'source>,
        view_projection: &Mat4,
        face_selector: Option<f32>,
        draws: &mut Vec<PreparedDraw<'source, 'source>>,
        palette_rows: &mut Vec<[[f32; 4]; 3]>,
    ) -> Result<(), SceneError> {
        let epoch = self.epoch;
        let inputs = TemplateInputs {
            assets: self.assets,
            cloths: &self.garments.cloths,
            palette_capacity: self.palette_scratch.len(),
            appearance_textures: &self.appearance_textures,
        };
        for (queue_sequence, queued) in self.queued.iter().enumerate() {
            let queue_index = queued.queue_index;
            let owner = &self.queue[queue_index];
            let row = self.cache.row(queue_index, owner, face_selector, &inputs)?;
            let mut cached_object_light = None;
            // World, view and projection of the row: the same product for each of its room and static draws.
            let mut world_view_projection = None;
            for (material_ordinal, (template, material_owner)) in row.draws.iter().zip(&owner.materials).enumerate() {
                // The owner's flags are the time of day's to fade, so the pass is read in every pass.
                let pass = material_owner.pass();
                let bucket = depth_bucket(queued.signed_depth, owner.far, owner.bucket_count, pass)
                    .map_err(|error| SceneError::within(format!("autonomous queue row {}", queue_index + 1), error))?;
                let matrix = match template.matrix_space {
                    MatrixSpace::WorldViewProjection => *world_view_projection.get_or_insert_with(|| {
                        let world_view = math::multiply(&queued.world, &queued.camera.view);
                        math::multiply(&world_view, &queued.camera.projection)
                    }),
                    MatrixSpace::ViewProjection => *view_projection,
                    MatrixSpace::Projection => queued.camera.projection,
                };
                let palette_start = palette_rows.len();
                append_palette(
                    &mut self.pose,
                    self.assets,
                    &mut self.palette_scratch,
                    palette_rows,
                    queued,
                    template,
                    epoch,
                )?;
                let palette_end = palette_rows.len();
                let object_light = match cached_object_light {
                    Some(light) => light,
                    None => {
                        let computed = queue_object_light(queued, light)?;
                        cached_object_light = Some(computed);
                        computed
                    }
                };
                draws.push(PreparedDraw {
                    queue_sequence: queue_sequence as u64,
                    blend_queue_id: Some(BlendQueueId::Scene(owner.home)),
                    material_sequence: material_ordinal as u64,
                    context_slot: owner.context_slot,
                    pass,
                    bucket,
                    source_mesh_name: owner.source_mesh,
                    source_transform_name: owner.source_transform,
                    asset_index: queued.asset_index,
                    mesh_index: queued.mesh_index,
                    submesh_index: template.submesh_index,
                    geometry_index: template.submesh.geometry_index,
                    material_index: template.submesh.material_index,
                    mesh: row.mesh,
                    submesh: template.submesh,
                    geometry: template.geometry,
                    material: template.material,
                    primitive_type: template.primitive_type,
                    first_index: 0,
                    index_count: template.geometry.index_count,
                    vertex_count: template.geometry.vertex_count,
                    primitive_count: template.primitive_count,
                    vertex_source: if template.cloth_index.is_some() {
                        VertexSource::DynamicCloth
                    } else {
                        VertexSource::Model
                    },
                    cloth_index: template.cloth_index,
                    shader_family: template.shader_family,
                    depth_write: pass == QueuePass::Primary,
                    texture_resource_name: template.texture_resource_name,
                    texture_frame: template.texture_frame,
                    texture_frame_id: template.texture_frame_id,
                    matrix_register_base: template.shader_family.matrix_register_base(),
                    matrix_rows: shader_rows(&matrix),
                    perspective_projection: true,
                    world: queued.world,
                    palette_rows: palette_start..palette_end,
                    material_rgba: [
                        material_owner.rgb[0],
                        material_owner.rgb[1],
                        material_owner.rgb[2],
                        1.0 - material_owner.transparency,
                    ],
                    material_extra: material_owner.extra,
                    source_flags: material_owner.flags,
                    ambient: self.gates.time_of_day_vectors[1],
                    uv_rows: template.uv_rows,
                    light_index: 0,
                    object_light_position: object_light,
                    generated: false,
                    balloon_tip: None,
                });
            }
        }
        Ok(())
    }

    fn append_overlays(
        &mut self,
        light: &PreparedLight<'source>,
        ending: Option<EndingFrame>,
        draws: &mut Vec<PreparedDraw<'source, 'source>>,
        palette_rows: &mut Vec<[[f32; 4]; 3]>,
        lights: &mut Vec<PreparedLight<'source>>,
        card: &mut Option<PreparedCard<'source>>,
    ) -> Result<(Option<RetainedUi>, Option<OverlayCamera>), SceneError> {
        let mut ui = None;
        let overlay = match (self.shop_frame(light)?, ending) {
            (Some(_), Some(_)) => {
                return Err(contract("the shop and the ending overlays cannot be presented together".into()));
            }
            (Some(frame), None) => {
                let Some(work) = self.overlays.shop.as_mut().map(|shop| &mut shop.work) else {
                    return Err(contract("a shop frame needs the shop models".into()));
                };
                let palette_start = palette_rows.len();
                for draw in &mut work.draws {
                    if !draw.palette_rows.is_empty() {
                        draw.palette_rows.start += palette_start;
                        draw.palette_rows.end += palette_start;
                    }
                }
                ui = Some(RetainedUi {
                    draw_start: draws.len(),
                    palette_start,
                    viewport: frame.viewport,
                    kind: frame.ui,
                    speech: None,
                });
                palette_rows.append(&mut work.palette_rows);
                draws.append(&mut work.draws);
                *card = frame.card;
                lights.push(frame.light);
                if let Some(light) = frame.skin_light {
                    lights.push(light);
                }
                Some(frame.camera)
            }
            (None, Some(frame)) => {
                let Some(work) = self.overlays.ending.as_mut().map(|ending| &mut ending.work) else {
                    return Err(contract("an ending frame needs the ending models".into()));
                };
                ui = Some(RetainedUi {
                    draw_start: draws.len(),
                    palette_start: palette_rows.len(),
                    viewport: frame.viewport,
                    kind: UiKind::Ending,
                    speech: None,
                });
                draws.append(&mut work.indicator);
                lights.push(shop::overlay_light(self.catalog));
                Some(frame.camera)
            }
            (None, None) => None,
        };
        Ok((ui, overlay))
    }
}

fn append_palette<'source>(
    pose: &mut PoseState<'source>,
    assets: &'source super::SceneAssets,
    scratch: &mut [Mat4],
    palette_rows: &mut Vec<[[f32; 4]; 3]>,
    queued: &QueuedSceneEntry,
    template: &DrawTemplate<'source>,
    epoch: u64,
) -> Result<(), SceneError> {
    let queue_index = queued.queue_index;
    if let Some(bones) = template.palette_bones {
        pose.material_palette(
            assets,
            queued.asset_index,
            template.submesh.material_index,
            &queued.camera.view,
            epoch,
            &mut scratch[..bones],
        )
        .map_err(|error| {
            SceneError::within(
                format!("autonomous queue row {} material {} palette", queue_index + 1, template.material.name),
                error,
            )
        })?;
        for matrix in &scratch[..bones] {
            let rows = shader_rows(matrix);
            palette_rows.push([rows[0], rows[1], rows[2]]);
        }
    }
    Ok(())
}

fn queue_object_light(queued: &QueuedSceneEntry, light: &PreparedLight<'_>) -> Result<[f32; 4], SceneError> {
    let queue_index = queued.queue_index;
    let inverse_world = math::inverse(&queued.world).map_err(|error| {
        SceneError::within(format!("autonomous queue row {} world inverse", queue_index + 1), error)
    })?;
    Ok(math::transform_point4(
        [light.world_position[0], light.world_position[1], light.world_position[2]],
        &inverse_world,
    ))
}

/// Sorts `draws` into the draw order of the source queues: context slot, pass, depth bucket, queue position, submesh. The keys are
/// sorted with the place each draw comes from (a total order, so the same order as a stable sort of the draws by key), and the
/// draws, which are hundreds of bytes each, are then swapped into place by cycle instead of moved through every step of the sort.
/// `order` is the scratch of the keys, kept between passes.
fn sort_draws(draws: &mut [PreparedDraw<'_, '_>], order: &mut Vec<(DrawKey, usize)>) {
    order.clear();
    order.extend(draws.iter().enumerate().map(|(index, draw)| {
        let pass = draw.pass == QueuePass::Secondary;
        ((draw.context_slot, pass, draw.bucket, draw.queue_sequence, draw.submesh_index), index)
    }));
    order.sort_unstable();
    gather_in_place(draws, order);
}

/// Puts `items` in the order of `order`: slot `at` takes the item that was at `order[at].1`, which must be a permutation of the
/// slots. Each cycle of the permutation is walked once (`order[..].1` is used up as the record of the slots that are in place).
fn gather_in_place<T, K>(items: &mut [T], order: &mut [(K, usize)]) {
    for start in 0..order.len() {
        let mut at = start;
        loop {
            let from = order[at].1;
            order[at].1 = at;
            if from == start {
                break;
            }
            items.swap(at, from);
            at = from;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::CameraInput;
    use crate::physics::BodyEvent;
    use crate::scene::SceneAssets;
    use crate::scene::autonomous::templates::PrepareCache;
    use crate::scene::setup::{AuthoritativePose, CameraProjection, PoseWrite, SceneSetup};

    /// The words of a draw: every value the pass hands to the renderer, so that a template kept too long shows.
    fn describe(draw: &PreparedDraw<'_, '_>) -> String {
        let bits = |values: &[f32]| values.iter().map(|value| value.to_bits()).collect::<Vec<_>>();
        format!(
            "{:?}",
            (
                (
                    draw.queue_sequence,
                    draw.material_sequence,
                    draw.context_slot,
                    draw.pass,
                    draw.bucket,
                    draw.source_mesh_name,
                    draw.source_transform_name,
                ),
                (draw.asset_index, draw.mesh_index, draw.submesh_index, draw.geometry_index, draw.material_index),
                (
                    std::ptr::from_ref(draw.mesh),
                    std::ptr::from_ref(draw.submesh),
                    std::ptr::from_ref(draw.geometry),
                    std::ptr::from_ref(draw.material),
                ),
                (
                    draw.primitive_type,
                    draw.first_index,
                    draw.index_count,
                    draw.vertex_count,
                    draw.primitive_count,
                    draw.vertex_source,
                    draw.cloth_index,
                ),
                (
                    draw.shader_family,
                    draw.depth_write,
                    draw.texture_resource_name,
                    draw.texture_frame,
                    draw.texture_frame_id,
                    draw.matrix_register_base,
                    draw.perspective_projection,
                ),
                (
                    bits(draw.matrix_rows.as_flattened()),
                    bits(&draw.world),
                    bits(&draw.material_rgba),
                    draw.material_extra.map(|extra| bits(&extra)),
                    draw.source_flags,
                    bits(&draw.ambient),
                    bits(draw.uv_rows.as_flattened()),
                    bits(&draw.object_light_position),
                    draw.light_index,
                    draw.palette_rows.clone(),
                ),
            )
        )
    }

    /// Draws and palettes of a pass as words.
    fn pass_words(prepared: &PreparedScene<'_, '_>) -> (Vec<String>, Vec<u32>) {
        let palettes = prepared.palette_rows.iter().flatten().flatten().map(|value| value.to_bits()).collect();
        (prepared.draws.iter().map(describe).collect(), palettes)
    }

    /// A pass prepared with the templates the scene kept, and the same pass prepared with none: they are the same words. The
    /// scene's own cache is put back, so that the next change meets the templates of the pass before it.
    fn prepared_both_ways(scene: &mut AutonomousScene<'_>, state: &str) -> (Vec<String>, Vec<u32>) {
        let kept = pass_words(&scene.prepare().unwrap());
        let fresh_cache = PrepareCache::new(scene.assets, &scene.queue, scene.garments.cloths.len(), (0, 0));
        let cache = std::mem::replace(&mut scene.cache, fresh_cache);
        let fresh = pass_words(&scene.prepare().unwrap());
        scene.cache = cache;
        assert_eq!(kept.0.len(), fresh.0.len(), "{state}: draws");
        for (index, (kept, fresh)) in kept.0.iter().zip(&fresh.0).enumerate() {
            assert_eq!(kept, fresh, "{state}: draw {index} of a pass with kept templates");
        }
        assert_eq!(kept.1, fresh.1, "{state}: palettes");
        kept
    }

    /// Every change that reaches the templates of `prepare` (the face selector, the texture overrides of the wardrobe, the
    /// queue order of a held prop) is seen by the next pass, and what changes every pass (the fade of the time of day, the
    /// gates of the wardrobe) never needed a template to change: a scene that kept its templates draws what a scene without
    /// them draws, state by state.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn kept_templates_draw_what_fresh_templates_draw() {
        let files = ["clothPink.tga", "clothOrange.tga", "osaka_skinBodyLeotard.tga", "osaka_legLeotard.tga"];
        let catalog = crate::scene::test_catalog();
        let assets = SceneAssets::resolve_with_texture04_files(
            &crate::scene::test_store(),
            &catalog,
            catalog.autonomous_models(),
            &files,
            &[],
            &[],
        )
        .unwrap();
        let setup = SceneSetup::source();
        let mut scene = AutonomousScene::new_with_wardrobe(&catalog, &assets, &setup).unwrap();
        let identity = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let projection = CameraProjection {
            fov_factor: crate::scene::FOV_FACTOR,
            aspect: 4.0 / 3.0,
            near: crate::scene::NEAR_PLANE,
            far: crate::scene::FAR_PLANE,
        };
        let osaka = &assets.assets[scene.osaka_asset].model;
        scene
            .initial_frame(
                osaka
                    .transforms
                    .iter()
                    .map(|transform| PoseWrite::written(transform.scalars, transform.attribute as i32 as f32)),
                &[("osaka_face", 1.0)],
                identity,
                projection,
            )
            .unwrap();
        let scalars: Vec<[f32; 9]> = osaka.transforms.iter().map(|transform| transform.scalars).collect();
        let advance = |scene: &mut AutonomousScene<'_>, face: f32| {
            let source = AuthoritativePose {
                transforms: scalars.len(),
                scalars: |index| scalars[index],
                instance: identity,
                body: BodyEvent::Authoritative,
            };
            scene
                .update(
                    scalars.iter().map(|&scalars| PoseWrite::written(scalars, 1.0)),
                    &[("osaka_face", face)],
                    identity,
                    1.0 / 20.0,
                    CameraInput::default(),
                    &source,
                )
                .unwrap();
            scene.advance_pass(50.0, projection).unwrap();
            scene.finish_pass();
        };
        let pink = [("clothPink2_clothPink_m0", "clothPink.tga"), ("clothPink2m0", "clothPink.tga")];
        let orange = [("clothPink2_clothPink_m0", "clothOrange.tga"), ("clothPink2m0", "clothOrange.tga")];
        let leotard = [("osaka2003E_m1", "osaka_skinBodyLeotard.tga"), ("osaka2003E_m4", "osaka_legLeotard.tga")];

        advance(&mut scene, 1.0);
        let first = prepared_both_ways(&mut scene, "first face");

        advance(&mut scene, 4.0);
        let other_face = prepared_both_ways(&mut scene, "other face selector");
        assert_ne!(first.0, other_face.0, "the face selector moves a texture frame");

        scene.set_appearance([("clothPink2", 1.0)], pink).unwrap();
        advance(&mut scene, 4.0);
        let pink_dress = prepared_both_ways(&mut scene, "pink dress");
        assert_ne!(other_face.0, pink_dress.0, "the dress shows");

        scene.set_appearance([("clothPink2", 1.0)], orange).unwrap();
        advance(&mut scene, 4.0);
        let orange_dress = prepared_both_ways(&mut scene, "orange dress");
        assert_ne!(pink_dress.0, orange_dress.0, "the texture override of a material moves its texture frame");

        scene.set_appearance([("clothPink2", 0.0)], leotard).unwrap();
        advance(&mut scene, 4.0);
        let leotard_body = prepared_both_ways(&mut scene, "leotard textures");
        assert_ne!(orange_dress.0, leotard_body.0, "other materials get textures, the dress is gone");

        scene.set_appearance([("clothPink2", 0.0)], []).unwrap();
        advance(&mut scene, 4.0);
        let bare = prepared_both_ways(&mut scene, "no texture overrides");
        assert_ne!(leotard_body.0, bare.0, "dropping the overrides gives the materials their own textures back");

        let queue_order =
            |scene: &AutonomousScene<'_>| scene.queue.iter().map(|row| row.transform_node).collect::<Vec<_>>();
        let before = queue_order(&scene);
        scene.set_prop_parent("lightSaberHandling", "osakaHandlingL").unwrap();
        assert_ne!(queue_order(&scene), before, "the held prop moved behind the hand in the queue");
        advance(&mut scene, 4.0);
        let held = prepared_both_ways(&mut scene, "saber held");
        assert_ne!(bare.0, held.0, "the queue order moves the draws");

        scene.set_prop_parent("lightSaberHandling", "lightSaberInit").unwrap();
        advance(&mut scene, 4.0);
        prepared_both_ways(&mut scene, "saber released");

        for fades in [[0.0, 1.0, 0.5, 1.0, 0.0, 1.0], [1.0; 6], [0.25; 6]] {
            scene.set_time_of_day([[0.5; 4]; 4], fades).unwrap();
            advance(&mut scene, 4.0);
            prepared_both_ways(&mut scene, &format!("fades {fades:?}"));
        }
    }

    /// Every permutation of up to six items (and the identity on none): the result is the items read through the permutation.
    #[test]
    fn gathering_in_place_reads_the_items_through_the_permutation() {
        fn permutations(of: &mut Vec<usize>, from: usize, all: &mut Vec<Vec<usize>>) {
            if from == of.len() {
                all.push(of.clone());
                return;
            }
            for pick in from..of.len() {
                of.swap(from, pick);
                permutations(of, from + 1, all);
                of.swap(from, pick);
            }
        }
        for len in 0..=6 {
            let mut all = Vec::new();
            permutations(&mut (0..len).collect(), 0, &mut all);
            for permutation in all {
                let mut items: Vec<usize> = (10..10 + len).collect();
                let mut order: Vec<((), usize)> = permutation.iter().map(|&from| ((), from)).collect();
                gather_in_place(&mut items, &mut order);
                let expected: Vec<usize> = permutation.iter().map(|&from| 10 + from).collect();
                assert_eq!(items, expected, "permutation {permutation:?}");
            }
        }
    }
}
