//! Scene rendering and composition into the presentation target.
//!
//! With neutral settings at scale 1.0, presentation uses an exact texel copy. Away from 1.0 the present pass resamples
//! the scene: below 1.0 with `graphics.upscale_filter` (linear by default), above 1.0 (supersampling) with an area
//! filter that averages the larger target down. When the view is graded or sharpened (`color.*`, `graphics.sharpen`),
//! anti-aliased after the draw (`graphics.post_aa`; SMAA first runs its three passes over the view at the rectangle's
//! size, and the present pass reads their output), uses another filter, or is drawn at another resolution than it is
//! shown at, the in-game interface is drawn separately at full resolution over the view. The ending fade and credits
//! backdrop are part of the scene target.
//!
//! With `graphics.antialiasing` the scene pass draws into multisampled targets and resolves into the group's colour
//! target, so everything after it reads one sample per pixel. The interface is multisampled with the view when it is
//! drawn in the scene pass, and drawn in a single-sample pass of its own over the stage when it is drawn separately.
//!
//! Readback follows the composed image; hit testing still uses the content rectangle, not the render extent.

use openosaka_config::DEFAULT_BRIGHTNESS_PERCENT;
use openosaka_scene::scene::{PreparedScene, SceneAssets};

use crate::{
    PresentedFrame, RenderError, SceneQuality,
    constants::{SceneExtent, UniformSlots},
    context::GpuContext,
    draws::encode_draws,
    group::{FrameKey, Picture, lock},
    pipelines::{PresentKind, create_fade_pipeline},
    presenter::Presenter,
    resources::SceneResources,
    smaa::SmaaTargets,
    stage::present_pass,
    timing::Mark,
    ui::{UiPaint, UiTarget, target_format},
    uploads::Uploads,
};

/// The constant buffers of a group for `resources`, created on first use and after the resources were rebuilt.
fn uniforms_for<'a>(
    slot: &'a mut Option<UniformSlots>,
    device: &wgpu::Device,
    resources: &SceneResources,
    world: bool,
) -> Result<&'a mut UniformSlots, RenderError> {
    if slot.as_ref().is_none_or(|slots| slots.resources_id != resources.id) {
        *slot = Some(UniformSlots::new(device, resources, world)?);
    }
    slot.as_mut().ok_or_else(|| RenderError("uniform slots missing after creation".into()))
}

/// The overlay's resources, built when `overlay_scene` has another producer than the last overlay, with the geometry of
/// the scene's revision uploaded.
fn overlay_resources<'a>(
    slot: &'a mut Option<(u64, SceneResources)>,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    depth_format: wgpu::TextureFormat,
    samples: u32,
    assets: &SceneAssets,
    overlay_scene: &PreparedScene<'_, '_>,
) -> Result<&'a mut SceneResources, RenderError> {
    if slot.as_ref().is_none_or(|(producer, _)| *producer != overlay_scene.producer_id) {
        let resources =
            SceneResources::new(device, queue, depth_format, samples, assets, overlay_scene, SceneQuality::LEVEL_ZERO)?;
        *slot = Some((overlay_scene.producer_id, resources));
    }
    let (_, resources) = slot.as_mut().ok_or_else(|| RenderError("overlay resources missing after build".into()))?;
    resources.prepare_frame(device, queue, assets, overlay_scene)?;
    Ok(resources)
}

impl GpuContext {
    /// Draws `scene` to `presenter`. The first draw builds the shared scene resources from `assets`/`scene`; the geometry
    /// of draws not seen before (gate changes) and the interface textures they name are uploaded later from `assets`,
    /// which must stay the same assets for the context's lifetime. The scene is always drawn into the presenter's scene
    /// target, which the presenters of the same context and content rectangle share: it replaces the frame the others
    /// last drew.
    ///
    /// A presenter that draws the 3D view alone (a render scale other than 1, a processed view or a graded interface)
    /// draws only the 3D view into the scene target; the 2D interface (the scene's draws from
    /// [`PreparedScene::interface_start`], and the overlay) is drawn at the full size over the presented view, into the
    /// presenter's own stage, when the frame has one.
    pub fn draw(
        &mut self,
        presenter: &mut Presenter,
        assets: &SceneAssets,
        scene: &PreparedScene<'_, '_>,
        overlay: Option<(&SceneAssets, &PreparedScene<'_, '_>)>,
    ) -> Result<PresentedFrame, RenderError> {
        self.draw_frame(presenter, assets, scene, overlay, false, None)
    }

    /// [`GpuContext::draw`] with the in-game menu drawn over the finished frame (see [`UiPaint`]): on the surface when
    /// the presenter shows one, otherwise on the presenter's stage, which a readback then returns. With
    /// [`UiPaint::reuse_scene`] a scene target that already holds this frame is kept and only the interface is drawn
    /// again.
    pub fn draw_with_ui(
        &mut self,
        presenter: &mut Presenter,
        assets: &SceneAssets,
        scene: &PreparedScene<'_, '_>,
        overlay: Option<(&SceneAssets, &PreparedScene<'_, '_>)>,
        ui: &mut UiPaint<'_>,
    ) -> Result<PresentedFrame, RenderError> {
        // Texture changes are not part of the frame: a skipped frame must not lose them.
        let format = target_format(presenter.offscreen, presenter.surface_format());
        let drawn = self
            .apply_ui_textures(format, ui.textures)
            .and_then(|()| self.draw_frame(presenter, assets, scene, overlay, false, Some(&*ui)));
        // Even a skipped frame is over: egui does not use the freed textures again.
        self.free_ui_textures(ui.textures);
        drawn
    }

    /// [`GpuContext::draw`] for presenters that show the same frames, as the outputs of a wallpaper do. Presenters of this
    /// context whose content rectangles have the same extent and clip-space scale share one scene target; a frame already
    /// in it, told by the producer and revision of `scene` (and of the overlay), is not drawn again: this presenter only
    /// presents it. The scene is drawn once per frame for the group, by the first member that presents; a member that
    /// cannot present (occluded, outdated) draws nothing. `scene.revision` must name the scene's content, as it does
    /// for every scene a producer prepares; a caller that changes a scene under one revision uses [`GpuContext::draw`].
    /// [`PresentedFrame::source_draw_count`] is `0` when the target already held the frame. With
    /// [`RenderOptions::share_scene`](crate::RenderOptions::share_scene) the group may be a larger output's.
    pub fn draw_shared(
        &mut self,
        presenter: &mut Presenter,
        assets: &SceneAssets,
        scene: &PreparedScene<'_, '_>,
        overlay: Option<(&SceneAssets, &PreparedScene<'_, '_>)>,
    ) -> Result<PresentedFrame, RenderError> {
        self.draw_frame(presenter, assets, scene, overlay, true, None)
    }

    fn draw_frame(
        &mut self,
        presenter: &mut Presenter,
        assets: &SceneAssets,
        scene: &PreparedScene<'_, '_>,
        overlay: Option<(&SceneAssets, &PreparedScene<'_, '_>)>,
        share: bool,
        ui: Option<&UiPaint<'_>>,
    ) -> Result<PresentedFrame, RenderError> {
        presenter.refresh_groups()?;
        let width = presenter.width;
        let height = presenter.height;
        let Some((rect, clip_scale)) = presenter.layout() else {
            presenter.has_readable_frame = false;
            return Ok(PresentedFrame { skipped_zero_extent: true, ..skipped_frame(width, height, false, false) });
        };
        let (_, _, rect_width, rect_height) = rect;
        let assets_key = std::ptr::from_ref(assets) as usize;
        match &self.primary {
            Some((known, _)) if *known != assets_key => {
                return Err(RenderError("GpuContext drawn with a different SceneAssets".into()));
            }
            Some(_) => {}
            None => {
                let resources = SceneResources::new(
                    &self.device,
                    &self.queue,
                    self.depth_format,
                    self.samples,
                    assets,
                    scene,
                    self.quality,
                )?;
                self.primary = Some((assets_key, resources));
            }
        }
        // When separating the 3D and UI draws, composite the interface after processing the view.
        // Offscreen draws use the stage as their readable image when a presentation pass is needed.
        let Some(targets) = presenter.targets.as_ref().filter(|targets| targets.rect() == rect) else {
            return Err(RenderError("nonzero surface extent has no matching source render target".into()));
        };
        let key = targets.key;
        let source_kind = targets.scene_kind();
        let interface_start = scene.interface_start().filter(|_| key.world_only);
        let has_interface = key.world_only && (interface_start.is_some() || overlay.is_some());
        let world_end = interface_start.unwrap_or(scene.draws.len());
        let group_overlay = overlay.filter(|_| !key.world_only);
        let staged = has_interface || (presenter.offscreen && (targets.needs_stage() || ui.is_some()));
        let surface_pipeline =
            self.present_pipeline(presenter.surface_format(), if staged { PresentKind::Copy } else { source_kind });
        let stage_pipeline = staged.then(|| self.present_pipeline(wgpu::TextureFormat::Rgba8Unorm, source_kind));
        // SMAA first brings a scene target of another size to the rectangle's size, with a present pass of its own.
        let smaa_view_pipeline = targets
            .smaa
            .as_ref()
            .and_then(SmaaTargets::view_kind)
            .map(|kind| self.present_pipeline(wgpu::TextureFormat::Rgba8Unorm, kind));
        if staged {
            presenter.ensure_stage(has_interface)?;
        }
        let draw_capacity = self.primary.as_ref().map_or(0, |(_, resources)| resources.draw_capacity);
        if scene.draws.len() > draw_capacity {
            return Err(RenderError(format!(
                "prepared scene has {} draws, exceeding preallocated capacity {}",
                scene.draws.len(),
                draw_capacity
            )));
        }
        if let Some(error) = self.take_uncaptured_error() {
            return Err(RenderError::context("wgpu reported an uncaptured device error", error));
        }

        let acquired = if presenter.offscreen {
            None
        } else {
            Some(match presenter.surface()?.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(texture) => (texture, false),
                wgpu::CurrentSurfaceTexture::Suboptimal(texture) => (texture, true),
                wgpu::CurrentSurfaceTexture::Occluded => {
                    return Ok(skipped_frame(width, height, true, false));
                }
                wgpu::CurrentSurfaceTexture::Timeout => {
                    return Ok(skipped_frame(width, height, false, true));
                }
                wgpu::CurrentSurfaceTexture::Outdated => {
                    presenter.reconfigure()?;
                    return Ok(PresentedFrame { skipped_outdated: true, ..skipped_frame(width, height, false, false) });
                }
                wgpu::CurrentSurfaceTexture::Lost => {
                    return Err(RenderError("native surface was lost and must be recreated".into()));
                }
                wgpu::CurrentSurfaceTexture::Validation => {
                    let detail = self.take_uncaptured_error().unwrap_or_else(|| "no detail reported".into());
                    return Err(RenderError::context("acquiring native surface texture failed validation", detail));
                }
            })
        };
        let suboptimal = acquired.as_ref().is_some_and(|(_, suboptimal)| *suboptimal);

        let extent = SceneExtent {
            width: key.width,
            height: key.height,
            clip_scale,
            brightness_percent: DEFAULT_BRIGHTNESS_PERCENT,
        };
        let targets = presenter
            .targets
            .as_ref()
            .filter(|targets| targets.rect() == rect)
            .ok_or_else(|| RenderError("nonzero surface extent has no matching source render target".into()))?;
        let mut group = lock(&targets.group)?;
        let group = &mut *group;
        // The frame's uploads are copy commands at the start of this encoder. Nothing of the frame's own is labelled: wgpu
        // copies a label into a `String` of its own for the encoder and for each pass, every frame. A validation error
        // names what failed and is caught after the submit.
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let frame: FrameKey =
            ((scene.producer_id, scene.revision), group_overlay.map(|(_, scene)| (scene.producer_id, scene.revision)));
        let reuse = (share || ui.is_some_and(|paint| paint.reuse_scene)) && group.drawn == Some(frame);
        if !reuse {
            // The scene pass below rewrites the target: until it is submitted the frame the target held is no longer
            // what it holds.
            group.drawn = None;
            {
                let (_, primary) =
                    self.primary.as_mut().ok_or_else(|| RenderError("primary resources missing after build".into()))?;
                primary.prepare_frame(&self.device, &self.queue, assets, scene)?;
                if let Some(shadow) = &mut primary.shadow {
                    shadow.prepare(&self.device, &self.queue, assets, scene, share, presenter.offscreen)?;
                }
                let slots = uniforms_for(&mut group.uniforms, &self.device, primary, true)?;
                slots.prepare(&self.device, primary, scene, extent)?;
                if self.retain_draws {
                    slots.retain_draws(&self.device, self.depth_format, scene, primary, 0..world_end)?;
                }
            }
            if let Some((assets, overlay_scene)) = group_overlay {
                let resources = overlay_resources(
                    &mut self.overlay,
                    &self.device,
                    &self.queue,
                    self.depth_format,
                    self.samples,
                    assets,
                    overlay_scene,
                )?;
                uniforms_for(&mut group.overlay_uniforms, &self.device, resources, false)?.prepare(
                    &self.device,
                    resources,
                    overlay_scene,
                    extent,
                )?;
            }
        }
        if has_interface {
            // The interface's constants are those of the stage's size: the half-pixel shift of the raster origin is that
            // of the target the draws land in.
            let stage = presenter
                .stage
                .as_mut()
                .ok_or_else(|| RenderError("the interface needs a stage, which was not made".into()))?;
            let stage_extent = SceneExtent {
                width: rect_width,
                height: rect_height,
                clip_scale,
                brightness_percent: presenter.ui_brightness_percent,
            };
            if interface_start.is_some() {
                let (_, primary) =
                    self.primary.as_mut().ok_or_else(|| RenderError("primary resources missing after build".into()))?;
                uniforms_for(&mut stage.primary_ui, &self.device, primary, false)?.prepare(
                    &self.device,
                    primary,
                    scene,
                    stage_extent,
                )?;
            }
            if let Some((assets, overlay_scene)) = overlay {
                let resources = overlay_resources(
                    &mut self.overlay,
                    &self.device,
                    &self.queue,
                    self.depth_format,
                    self.samples,
                    assets,
                    overlay_scene,
                )?;
                uniforms_for(&mut stage.overlay_ui, &self.device, resources, false)?.prepare(
                    &self.device,
                    resources,
                    overlay_scene,
                    stage_extent,
                )?;
            }
        }
        if scene.fade.is_some() && !reuse {
            self.fade.get_or_insert_with(|| create_fade_pipeline(&self.device, self.depth_format, self.samples));
        }
        if let Some(error) = self.take_uncaptured_error() {
            return Err(RenderError::context("wgpu reported an uncaptured device error", error));
        }
        {
            let stage = presenter.stage.as_ref().filter(|_| has_interface);
            let world_slots = group.uniforms.as_ref().filter(|_| !reuse);
            let overlay_slots = group.overlay_uniforms.as_ref().filter(|_| !reuse && group_overlay.is_some());
            let interface_slots =
                stage.and_then(|stage| stage.primary_ui.as_ref()).filter(|_| interface_start.is_some());
            let interface_overlay_slots =
                stage.and_then(|stage| stage.overlay_ui.as_ref()).filter(|_| overlay.is_some());
            let slots = [world_slots, overlay_slots, interface_slots, interface_overlay_slots];
            let overlay_upload = if has_interface { overlay } else { group_overlay.filter(|_| !reuse) };
            if self.quality.room_shadows {
                let mut bytes = slots.into_iter().flatten().map(UniformSlots::staging_bytes).sum();
                if let Some((_, primary)) = self.primary.as_ref().filter(|_| !reuse) {
                    bytes += primary.cloth_staging_bytes(scene);
                }
                if let Some((_, scene)) = overlay_upload
                    && let Some((_, resources)) = &self.overlay
                {
                    bytes += resources.cloth_staging_bytes(scene);
                }
                self.reserve_shadow_uploads(bytes);
            }
            let mut uploads = Uploads::new(&mut self.belt, &mut encoder);
            if let Some(slots) = world_slots {
                slots.upload(&mut uploads)?;
                if let Some((_, primary)) = &self.primary {
                    primary.upload_cloth(&mut uploads, scene)?;
                }
            }
            for slots in [overlay_slots, interface_slots, interface_overlay_slots].into_iter().flatten() {
                slots.upload(&mut uploads)?;
            }
            if let Some((_, scene)) = overlay_upload
                && let Some((_, resources)) = &self.overlay
            {
                resources.upload_cloth(&mut uploads, scene)?;
            }
        }
        presenter.has_readable_frame = false;
        let surface_view =
            acquired.as_ref().map(|(texture, _)| texture.texture.create_view(&wgpu::TextureViewDescriptor::default()));
        if !reuse {
            let (_, primary) =
                self.primary.as_mut().ok_or_else(|| RenderError("primary resources missing before encoding".into()))?;
            let primary_uniforms =
                group.uniforms.as_ref().ok_or_else(|| RenderError("uniform slots missing before encoding".into()))?;
            if let Some(timer) = &self.pass_timer {
                timer.mark(&mut encoder, Mark::Start);
            }
            if let Some(shadow) = &mut primary.shadow {
                let counts = shadow.moving_vertices().map(|vertices| vertices.len() as u32);
                if let Some(casters) = primary_uniforms.frame_casters(counts) {
                    shadow.encode(&mut encoder, casters);
                }
            }
            if let Some(timer) = &self.pass_timer {
                timer.mark(&mut encoder, Mark::Shadows);
            }
            // A mod's screen effect runs over the room picture, below the interface: the room is drawn, its picture
            // copied, and a second pass draws the effect over it and the rest on top.
            let screen = scene.screen.and_then(|screen| primary.effects.screen(screen.effect));
            let picture = screen.map(|_| {
                let (effects, size) = (&primary.effects, (key.width, key.height));
                Picture::at(&mut group.picture, &self.device, size, &effects.picture_layout, &effects.sampler)
            });
            // Multisampled: the scene is drawn into the multisampled targets, which are stored only for the second pass
            // of a screen effect, and resolved into the single-sample colour target everything after the passes reads.
            // Nothing reads the scene's depth after a pass (the interface has a depth target of its own), so it is never
            // stored.
            let (color_view, resolve_target, store) = match &group.multisampled_color_view {
                Some(view) => (view, Some(&group.color_view), wgpu::StoreOp::Discard),
                None => (&group.color_view, None, wgpu::StoreOp::Store),
            };
            let attachments = SceneAttachments {
                color_view,
                resolve_target,
                depth_view: &group.depth_view,
                clear_depth: scene.clear_depth,
                viewport: (group.capacity != (key.width, key.height)).then_some((key.width, key.height)),
            };
            let overlay_draws = group_overlay.and_then(|(_, scene)| {
                self.overlay
                    .as_ref()
                    .zip(group.overlay_uniforms.as_ref())
                    .map(|((_, resources), uniforms)| (scene, resources, uniforms))
            });
            // With a fade or a screen effect, the room first, then what goes over it, then what of the interface is in
            // the passes.
            let room = if scene.fade.is_some() || screen.is_some() {
                scene.interface_start().unwrap_or(scene.draws.len()).min(world_end)
            } else {
                world_end
            };
            let clear = wgpu::LoadOp::Clear(wgpu::Color {
                r: f64::from(scene.clear_rgba[0]),
                g: f64::from(scene.clear_rgba[1]),
                b: f64::from(scene.clear_rgba[2]),
                a: f64::from(scene.clear_rgba[3]),
            });
            // Kept inside a closure so that the pass has ended before an error returns.
            let encoded: Result<(), RenderError> = (|| {
                // The first of two passes keeps its samples for the second.
                let first_store = if screen.is_some() { wgpu::StoreOp::Store } else { store };
                let mut pass = attachments.begin(&mut encoder, clear, first_store);
                let bundle = primary_uniforms
                    .retained_bundle()
                    .filter(|_| self.retain_draws && scene.fade.is_none() && screen.is_none());
                match bundle {
                    Some(bundle) => pass.execute_bundles([bundle]),
                    None => encode_draws(
                        &mut pass,
                        scene,
                        primary,
                        primary.scene_pass_pipelines(),
                        primary_uniforms.bindings(),
                        0..room,
                    )?,
                }
                if let Some([red, green, blue]) = scene.fade {
                    let fade = self.fade.as_ref().ok_or_else(|| RenderError("no fade pipeline".into()))?;
                    pass.set_pipeline(fade);
                    pass.set_blend_constant(wgpu::Color {
                        r: f64::from(red),
                        g: f64::from(green),
                        b: f64::from(blue),
                        a: 1.0,
                    });
                    pass.draw(0..3, 0..1);
                }
                if let Some((screen, picture)) = screen.zip(picture) {
                    drop(pass);
                    encoder.copy_texture_to_texture(
                        group.color.as_image_copy(),
                        picture.texture.as_image_copy(),
                        wgpu::Extent3d { width: key.width, height: key.height, depth_or_array_layers: 1 },
                    );
                    pass = attachments.begin(&mut encoder, wgpu::LoadOp::Load, store);
                    pass.set_pipeline(screen);
                    pass.set_bind_group(0, &picture.bindings, &[]);
                    // The screen effect reads the frame constants alone: any palette window will do.
                    pass.set_bind_group(1, primary_uniforms.bindings().frame_group, &[0]);
                    pass.draw(0..3, 0..1);
                }
                if room < world_end {
                    encode_draws(
                        &mut pass,
                        scene,
                        primary,
                        primary.scene_pass_pipelines(),
                        primary_uniforms.bindings(),
                        room..world_end,
                    )?;
                }
                if let Some((scene, resources, uniforms)) = overlay_draws {
                    encode_draws(
                        &mut pass,
                        scene,
                        resources,
                        resources.scene_pass_pipelines(),
                        uniforms.bindings(),
                        0..scene.draws.len(),
                    )?;
                }
                Ok(())
            })();
            encoded?;
            if let Some(timer) = &self.pass_timer {
                timer.mark(&mut encoder, Mark::Scene);
            }
        }
        // SMAA reads the scene target as it is after the scene pass, also when another output drew it (`reuse`); an
        // output already made from the frame the target holds is left as it is.
        if let Some(smaa) = &targets.smaa {
            smaa.encode(&mut encoder, smaa_view_pipeline.as_ref(), reuse.then_some(group.generation))?;
        }
        if staged {
            let stage =
                presenter.stage.as_ref().ok_or_else(|| RenderError("the stage was not made before encoding".into()))?;
            let stage_pipeline =
                stage_pipeline.as_ref().ok_or_else(|| RenderError("the stage's present pipeline is missing".into()))?;
            // The view at full size and at the configured brightness, before compositing the interface.
            present_pass(
                &mut encoder,
                &stage.color_view,
                stage_pipeline,
                &stage.source_group,
                (0, 0, rect_width, rect_height),
            );
            if has_interface {
                let depth_view = stage
                    .depth()
                    .ok_or_else(|| RenderError("the interface needs a depth target, which was not made".into()))?;
                let color_attachments = [Some(wgpu::RenderPassColorAttachment {
                    view: &stage.color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })];
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &color_attachments,
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: depth_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(scene.clear_depth),
                            store: wgpu::StoreOp::Discard,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                if let Some(start) = interface_start {
                    let primary = &self
                        .primary
                        .as_ref()
                        .ok_or_else(|| RenderError("primary resources missing before encoding".into()))?
                        .1;
                    let slots = stage.primary_ui.as_ref().ok_or_else(|| {
                        RenderError("the interface's uniform slots are missing before encoding".into())
                    })?;
                    // The interface packs its own raster constants, but shares the world pass's shadow bindings.
                    let mut bindings = slots.bindings();
                    bindings.shadow = group.uniforms.as_ref().and_then(|world| world.bindings().shadow);
                    encode_draws(&mut pass, scene, primary, &primary.pipelines, bindings, start..scene.draws.len())?;
                }
                if let Some((_, overlay_scene)) = overlay {
                    let resources = &self
                        .overlay
                        .as_ref()
                        .ok_or_else(|| RenderError("overlay resources missing before encoding".into()))?
                        .1;
                    let slots = stage
                        .overlay_ui
                        .as_ref()
                        .ok_or_else(|| RenderError("the overlay's uniform slots are missing before encoding".into()))?;
                    encode_draws(
                        &mut pass,
                        overlay_scene,
                        resources,
                        &resources.pipelines,
                        slots.bindings(),
                        0..overlay_scene.draws.len(),
                    )?;
                }
            }
            if let Some(surface_view) = &surface_view {
                present_pass(&mut encoder, surface_view, &surface_pipeline, &stage.copy_group, rect);
            }
        } else if let Some(surface_view) = &surface_view {
            present_pass(&mut encoder, surface_view, &surface_pipeline, &targets.present_group, rect);
        }
        // A frame that reused the scene target has no marks of the scene passes, so it is not timed.
        let timer = self.pass_timer.as_ref().filter(|_| !reuse);
        if let Some(timer) = timer {
            timer.mark(&mut encoder, Mark::Present);
        }
        let mut ui_commands = Vec::new();
        if let Some(paint) = ui {
            let (target, size) = match (&surface_view, presenter.stage.as_ref()) {
                (Some(view), _) => (view, (width, height)),
                (None, Some(stage)) => (&stage.color_view, (rect_width, rect_height)),
                (None, None) => return Err(RenderError("the interface needs a stage, which was not made".into())),
            };
            let pass = self.ui.as_mut().ok_or_else(|| RenderError("the interface renderer was not made".into()))?;
            let target = UiTarget { view: target, size, brightness_percent: presenter.ui_brightness_percent };
            ui_commands = pass.encode(&self.device, &self.queue, &mut encoder, target, paint);
        }
        if let (Some(view), Some(cutout)) = (&surface_view, &presenter.cutout) {
            cutout.encode(&mut encoder, view);
        }
        if let Some(timer) = timer {
            timer.mark(&mut encoder, Mark::Interface);
            timer.resolve(&mut encoder);
        }
        self.belt.finish();
        self.queue.submit(ui_commands.into_iter().chain([encoder.finish()]));
        self.belt.recall();
        if !reuse && let Some(timer) = self.pass_timer.as_mut() {
            // A failed read leaves no times: the frame itself was drawn.
            drop(timer.read(&self.device));
        }
        let submit_error = self.take_uncaptured_error();
        if !reuse {
            group.generation += 1;
            if let Some(shadow) = self.primary.as_mut().and_then(|(_, resources)| resources.shadow.as_mut()) {
                if submit_error.is_some() {
                    shadow.invalidate();
                } else {
                    shadow.commit();
                }
            }
        }
        if let Some(error) = submit_error {
            return Err(RenderError::context("wgpu reported an uncaptured device error", error));
        }
        if let Some((surface_texture, _)) = acquired {
            if let Some(hook) = &presenter.pre_present {
                hook();
            }
            self.queue.present(surface_texture);
        }
        if suboptimal {
            presenter.reconfigure()?;
        }
        if let Some(error) = self.take_uncaptured_error() {
            return Err(RenderError::context("wgpu reported an uncaptured device error", error));
        }
        if let Some(smaa) = &targets.smaa {
            smaa.mark_made(group.generation);
        }
        if has_interface && let Some(stage) = presenter.stage.as_mut() {
            if interface_start.is_some()
                && let Some(slots) = stage.primary_ui.as_mut()
            {
                slots.mark_uploaded();
            }
            if overlay.is_some()
                && let Some(slots) = stage.overlay_ui.as_mut()
            {
                slots.mark_uploaded();
            }
        }
        if !reuse {
            group.drawn = (share || ui.is_some()).then_some(frame);
            if let Some(uniforms) = group.uniforms.as_mut() {
                uniforms.mark_uploaded();
            }
            if let Some((_, primary)) = self.primary.as_mut() {
                primary.mark_cloth_uploaded(scene);
            }
            if let Some((_, overlay_scene)) = group_overlay {
                if let Some(uniforms) = group.overlay_uniforms.as_mut() {
                    uniforms.mark_uploaded();
                }
                if let Some((_, resources)) = self.overlay.as_mut() {
                    resources.mark_cloth_uploaded(overlay_scene);
                }
            }
        }
        presenter.shown_generation = group.generation;
        presenter.has_readable_frame = true;
        presenter.stage_shown = staged;
        let interface_draws = if has_interface {
            scene.draws.len() - world_end + overlay.map_or(0, |(_, scene)| scene.draws.len())
        } else {
            0
        };
        let group_draws = if reuse { 0 } else { world_end + group_overlay.map_or(0, |(_, scene)| scene.draws.len()) };
        Ok(PresentedFrame {
            submitted: true,
            presented: !presenter.offscreen,
            width,
            height,
            skipped_zero_extent: false,
            skipped_occluded: false,
            skipped_timeout: false,
            skipped_outdated: false,
            suboptimal,
            source_draw_count: group_draws + interface_draws,
            presentation_draw_count: u8::from(staged) + u8::from(!presenter.offscreen),
        })
    }
}

/// The targets of the scene passes: one, or two around a screen effect.
struct SceneAttachments<'a> {
    color_view: &'a wgpu::TextureView,
    resolve_target: Option<&'a wgpu::TextureView>,
    depth_view: &'a wgpu::TextureView,
    clear_depth: f32,
    /// The extent, when the targets are larger ([`SceneGroup::capacity`]): it is drawn into their corner, with the same
    /// raster as targets of the extent itself.
    viewport: Option<(u32, u32)>,
}

impl SceneAttachments<'_> {
    /// Begins a pass that loads the colour as `load` says and keeps it as `store` says; the depth starts clear and is
    /// never kept.
    fn begin<'e>(
        &self,
        encoder: &'e mut wgpu::CommandEncoder,
        load: wgpu::LoadOp<wgpu::Color>,
        store: wgpu::StoreOp,
    ) -> wgpu::RenderPass<'e> {
        let color_attachments = [Some(wgpu::RenderPassColorAttachment {
            view: self.color_view,
            depth_slice: None,
            resolve_target: self.resolve_target,
            ops: wgpu::Operations { load, store },
        })];
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &color_attachments,
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: self.depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(self.clear_depth),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if let Some((width, height)) = self.viewport {
            pass.set_viewport(0.0, 0.0, width as f32, height as f32, 0.0, 1.0);
            pass.set_scissor_rect(0, 0, width, height);
        }
        pass
    }
}

fn skipped_frame(width: u32, height: u32, occluded: bool, timeout: bool) -> PresentedFrame {
    PresentedFrame {
        submitted: false,
        presented: false,
        width,
        height,
        skipped_zero_extent: false,
        skipped_occluded: occluded,
        skipped_timeout: timeout,
        skipped_outdated: false,
        suboptimal: false,
        source_draw_count: 0,
        presentation_draw_count: 0,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use openosaka_config::{Antialiasing, Backend, Gpu};
    use openosaka_scene::scene::PreparedScene;

    use super::*;
    use crate::{GpuProfile, tests::with_prepared_scene};

    /// One opaque rectangle over a `size` target, and the white texel its vertices sample.
    fn rect_paint(
        size: (u32, u32),
        colour: epaint::Color32,
    ) -> (Vec<epaint::ClippedPrimitive>, epaint::textures::TexturesDelta) {
        let screen = epaint::Rect::from_min_size(epaint::Pos2::ZERO, epaint::vec2(size.0 as f32, size.1 as f32));
        let mut mesh = epaint::Mesh::default();
        mesh.add_colored_rect(screen, colour);
        let primitives = vec![epaint::ClippedPrimitive { clip_rect: screen, primitive: epaint::Primitive::Mesh(mesh) }];
        let white = epaint::ColorImage::new([1, 1], vec![epaint::Color32::WHITE]);
        let delta = epaint::ImageDelta::full(white, epaint::textures::TextureOptions::NEAREST);
        let mut textures = epaint::textures::TexturesDelta::default();
        textures.set.insert(epaint::TextureId::default(), std::iter::once(delta).collect());
        (primitives, textures)
    }

    fn draw_ui(
        context: &mut GpuContext,
        presenter: &mut Presenter,
        (assets, scene): (&SceneAssets, &PreparedScene<'_, '_>),
        (primitives, textures): (&[epaint::ClippedPrimitive], &mut epaint::textures::TexturesDelta),
        reuse_scene: bool,
    ) -> PresentedFrame {
        let mut paint = UiPaint { primitives, textures, pixels_per_point: 1.0, reuse_scene };
        context.draw_with_ui(presenter, assets, scene, None, &mut paint).unwrap()
    }

    fn centre(context: &mut GpuContext, presenter: &mut Presenter, size: (usize, usize)) -> [u8; 4] {
        let image = context.readback_rgba(presenter).unwrap();
        let at = (size.1 / 2 * size.0 + size.0 / 2) * 4;
        [image[at], image[at + 1], image[at + 2], image[at + 3]]
    }

    fn small_context() -> (GpuContext, Presenter) {
        GpuContext::headless((64, 48), Backend::Vulkan, GpuProfile::Interactive, &Gpu::Auto, SceneQuality::LEVEL_ZERO)
            .unwrap()
    }

    /// The colours of the interface land unchanged on the UNORM target, and releasing the renderer and drawing again
    /// (with the textures sent again) gives the same pixel.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a Vulkan adapter"]
    fn the_interface_keeps_its_colours_and_survives_a_release() {
        with_prepared_scene(false, |assets, scene| {
            let (mut context, mut presenter) = small_context();
            let frame_blue = epaint::Color32::from_rgb(0x5C, 0x82, 0xCF);
            let (primitives, mut textures) = rect_paint((64, 48), frame_blue);
            let source = (assets, &*scene);
            draw_ui(&mut context, &mut presenter, source, (&primitives, &mut textures), false);
            assert!(textures.is_empty(), "the renderer takes the texture changes it applies");
            assert_eq!(centre(&mut context, &mut presenter, (64, 48)), [0x5C, 0x82, 0xCF, 0xFF]);

            context.release_ui();
            assert!(context.ui.is_none(), "release drops the renderer");
            let (primitives, mut textures) = rect_paint((64, 48), frame_blue);
            draw_ui(&mut context, &mut presenter, source, (&primitives, &mut textures), false);
            assert_eq!(centre(&mut context, &mut presenter, (64, 48)), [0x5C, 0x82, 0xCF, 0xFF]);
        });
    }

    /// `color.ui_brightness` scales the menu's colours as it would scale them over any background: half the gain halves
    /// them, twice the gain saturates them, and the alpha stays.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a Vulkan adapter"]
    fn the_menu_follows_the_interface_brightness() {
        with_prepared_scene(false, |assets, scene| {
            let (mut context, mut presenter) = small_context();
            let frame_blue = epaint::Color32::from_rgb(0x5C, 0x82, 0xCF);
            for (percent, expected) in [(50, [0x2E, 0x41, 0x68]), (200, [0xB8, 0xFF, 0xFF]), (100, [0x5C, 0x82, 0xCF])]
            {
                presenter
                    .set_render_options(crate::presenter::RenderOptions {
                        ui_brightness_percent: percent,
                        ..crate::presenter::RenderOptions::default()
                    })
                    .unwrap();
                let (primitives, mut textures) = rect_paint((64, 48), frame_blue);
                draw_ui(&mut context, &mut presenter, (assets, &*scene), (&primitives, &mut textures), false);
                let pixel = centre(&mut context, &mut presenter, (64, 48));
                for channel in 0..3 {
                    assert!(pixel[channel].abs_diff(expected[channel]) <= 1, "{percent}%: {pixel:?} for {expected:?}");
                }
                assert_eq!(pixel[3], 0xFF, "{percent}%: alpha");
            }
        });
    }

    /// A paint that says the scene is unchanged keeps the scene target: no scene draw is counted, and the interface is
    /// still drawn. Without that word the scene is drawn again.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a Vulkan adapter"]
    fn an_unchanged_scene_is_not_drawn_again_under_the_interface() {
        with_prepared_scene(false, |assets, scene| {
            let (mut context, mut presenter) = small_context();
            let (primitives, mut textures) = rect_paint((64, 48), epaint::Color32::from_rgb(0x5C, 0x82, 0xCF));
            let mut count = |reuse_scene| {
                draw_ui(&mut context, &mut presenter, (assets, &*scene), (&primitives, &mut textures), reuse_scene)
                    .source_draw_count
            };
            let first = count(false);
            assert!(first > 0, "the first frame draws the scene");
            assert_eq!(count(true), 0, "the second keeps the scene target");
            assert_eq!(count(false), first, "without the word the scene is drawn again");
        });
    }

    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a Vulkan adapter"]
    fn offscreen_frames_report_submission_and_actual_presentation_passes() {
        with_prepared_scene(false, |assets, scene| {
            let (mut context, mut presenter) = GpuContext::headless(
                (64, 48),
                Backend::Vulkan,
                GpuProfile::Interactive,
                &Gpu::Auto,
                SceneQuality::LEVEL_ZERO,
            )
            .unwrap();
            for (scale, passes) in [(1000, 0), (500, 1)] {
                presenter
                    .set_render_options(crate::RenderOptions { scale_milli: scale, ..Default::default() })
                    .unwrap();
                let frame = context.draw(&mut presenter, assets, scene, None).unwrap();
                assert!(frame.submitted, "scale {scale}");
                assert!(!frame.presented, "offscreen frame at scale {scale}");
                assert_eq!(frame.presentation_draw_count, passes, "scale {scale}");
                assert_eq!(context.readback_rgba(&mut presenter).unwrap().len(), 64 * 48 * 4);
            }
        });
    }

    /// The samples a context asked for `antialiasing` draws with, and the image it reads back after three draws of
    /// `scene`, which record the render bundle that retains the draws when `retain` and check that it was.
    fn drawn(
        assets: &SceneAssets,
        scene: &PreparedScene<'_, '_>,
        antialiasing: Antialiasing,
        retain: bool,
    ) -> (u32, Vec<u8>) {
        let quality = SceneQuality { antialiasing, ..SceneQuality::LEVEL_ZERO };
        let (mut context, mut presenter) =
            GpuContext::headless((640, 480), Backend::Vulkan, GpuProfile::Interactive, &Gpu::Auto, quality).unwrap();
        context.retain_draws = retain;
        for _ in 0..3 {
            context.draw(&mut presenter, assets, scene, None).unwrap();
        }
        assert_eq!(presenter.with_uniforms(|slots| slots.retained_bundle().is_some()), Some(retain));
        (context.samples(), context.readback_rgba(&mut presenter).unwrap())
    }

    /// Four samples give the edges of the 3D view colours between the two surfaces they separate, which the plain frame
    /// has not; the pixels they leave alone are the plain frame's; `off` draws the same frame every time.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a Vulkan adapter that supports 4 samples"]
    fn multisampling_smooths_the_edges_and_off_is_stable() {
        with_prepared_scene(false, |assets, scene| {
            let (plain_samples, plain) = drawn(assets, scene, Antialiasing::Off, true);
            assert_eq!(plain_samples, 1, "off draws one sample per pixel");
            let (_, again) = drawn(assets, scene, Antialiasing::Off, false);
            assert!(plain == again, "off draws the same frame every time, retained or not");

            let (samples, smooth) = drawn(assets, scene, Antialiasing::Msaa4, true);
            assert_eq!(samples, 4, "this adapter must give four samples for the test to mean anything");
            let (_, direct) = drawn(assets, scene, Antialiasing::Msaa4, false);
            assert!(smooth == direct, "the retained multisampled bundle draws the pixels of the direct loop");
            let pixels = |image: &[u8]| -> Vec<[u8; 4]> { image.as_chunks::<4>().0.to_vec() };
            let (plain, smooth) = (pixels(&plain), pixels(&smooth));
            let changed = plain.iter().zip(&smooth).filter(|(off, on)| off != on).count();
            assert!(changed > 0, "the edges are smoothed");
            assert!(
                changed * 4 < plain.len(),
                "only edges change, not the surfaces: {changed} of {} pixels",
                plain.len()
            );
            let colours = |image: &[[u8; 4]]| image.iter().collect::<HashSet<_>>().len();
            assert!(
                colours(&smooth) > colours(&plain),
                "the edges blend: {} colours against {}",
                colours(&smooth),
                colours(&plain)
            );
        });
    }
}
