//! Scene rendering and composition into the presentation target.
//!
//! At scale 1.0 the scene target matches the content rectangle and presentation uses an exact texel copy.
//! Below 1.0 the target is rounded to the scaled extent and the present pass resamples it with linear filtering.
//! The interface draws after `PreparedScene::interface_start`, and the menu overlay, stay at full resolution
//! in the presenter's stage. A frame without an interface can resample directly to its surface; offscreen
//! rendering uses the stage. The ending fade mask and credits backdrop are part of the scene target.
//! Readback follows the composed image; hit testing still uses the content rectangle, not the render extent.

use openosaka_scene::scene::{PreparedScene, SceneAssets};

use crate::{
    PresentedFrame, RenderError, TextureSampling,
    constants::{SceneExtent, UniformSlots},
    context::GpuContext,
    draws::encode_draws,
    group::{FrameKey, lock},
    pipelines::PresentKind,
    presenter::Presenter,
    resources::SceneResources,
    stage::present_pass,
    uploads::Uploads,
};

/// The constant buffers of a group for `resources`, created on first use and after the resources were rebuilt.
fn uniforms_for<'a>(
    slot: &'a mut Option<UniformSlots>,
    device: &wgpu::Device,
    resources: &SceneResources,
) -> Result<&'a mut UniformSlots, RenderError> {
    if slot.as_ref().is_none_or(|slots| slots.resources_id != resources.id) {
        *slot = Some(UniformSlots::new(device, resources)?);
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
    assets: &SceneAssets,
    overlay_scene: &PreparedScene<'_, '_>,
) -> Result<&'a mut SceneResources, RenderError> {
    if slot.as_ref().is_none_or(|(producer, _)| *producer != overlay_scene.producer_id) {
        let resources =
            SceneResources::new(device, queue, depth_format, assets, overlay_scene, TextureSampling::LEVEL_ZERO)?;
        *slot = Some((overlay_scene.producer_id, resources));
    }
    let (_, resources) = slot.as_mut().ok_or_else(|| RenderError("overlay resources missing after build".into()))?;
    resources.prepare_frame(device, queue, assets, overlay_scene)?;
    Ok(resources)
}

impl GpuContext {
    /// Draws `scene` to `presenter`. The first draw builds the shared scene resources from `assets`/`scene`; geometry of
    /// draws not seen before (gate changes) is uploaded later from `assets`, which must stay the same assets for the
    /// context's lifetime. The scene is always drawn into the presenter's scene target, which the presenters of the
    /// same context and content rectangle share: it replaces the frame the others last drew.
    ///
    /// A presenter below full render scale draws only the 3D view into the scene target; the 2D interface (the
    /// scene's draws from [`PreparedScene::interface_start`], and the overlay) is drawn at the full size over the stretched
    /// view, into the presenter's own stage, when the frame has one.
    pub fn draw(
        &mut self,
        presenter: &mut Presenter,
        assets: &SceneAssets,
        scene: &PreparedScene<'_, '_>,
        overlay: Option<(&SceneAssets, &PreparedScene<'_, '_>)>,
    ) -> Result<PresentedFrame, RenderError> {
        self.draw_frame(presenter, assets, scene, overlay, false)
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
        self.draw_frame(presenter, assets, scene, overlay, true)
    }

    fn draw_frame(
        &mut self,
        presenter: &mut Presenter,
        assets: &SceneAssets,
        scene: &PreparedScene<'_, '_>,
        overlay: Option<(&SceneAssets, &PreparedScene<'_, '_>)>,
        share: bool,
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
                let resources =
                    SceneResources::new(&self.device, &self.queue, self.depth_format, assets, scene, self.sampling)?;
                self.primary = Some((assets_key, resources));
            }
        }
        // What the frame is made of. A scene target that holds the 3D view only (`display.render_scale` below 1) leaves
        // the 2D interface to the presenter's stage, drawn at the full size over the stretched view: the tail of the
        // scene's draws and the overlay. A target of another size than the content rectangle is stretched by the present
        // pass; a presenter with no surface has no pass that could, so its stage is its image.
        let Some(targets) = presenter.targets.as_ref().filter(|targets| targets.rect() == rect) else {
            return Err(RenderError("nonzero surface extent has no matching source render target".into()));
        };
        let (key, resampled) = (targets.key, targets.resampled());
        let interface_start = scene.interface_start().filter(|_| key.world_only);
        let has_interface = key.world_only && (interface_start.is_some() || overlay.is_some());
        let world_end = interface_start.unwrap_or(scene.draws.len());
        let group_overlay = overlay.filter(|_| !key.world_only);
        let staged = has_interface || (presenter.offscreen && resampled);
        let source_kind = if resampled { PresentKind::Resample } else { PresentKind::Copy };
        let surface_pipeline =
            self.present_pipeline(presenter.surface_format(), if staged { PresentKind::Copy } else { source_kind });
        let stage_pipeline = staged.then(|| self.present_pipeline(wgpu::TextureFormat::Rgba8Unorm, source_kind));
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

        let extent = SceneExtent { width: key.width, height: key.height, clip_scale };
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
        let mut uploads = Uploads::new(&mut self.belt, &mut encoder);
        let frame: FrameKey =
            ((scene.producer_id, scene.revision), group_overlay.map(|(_, scene)| (scene.producer_id, scene.revision)));
        let reuse = share && group.drawn == Some(frame);
        if !reuse {
            // The scene pass below rewrites the target: until it is submitted the frame the target held is no longer
            // what it holds.
            group.drawn = None;
            {
                let (_, primary) =
                    self.primary.as_mut().ok_or_else(|| RenderError("primary resources missing after build".into()))?;
                primary.prepare_frame(&self.device, &self.queue, assets, scene)?;
                let slots = uniforms_for(&mut group.uniforms, &self.device, primary)?;
                slots.prepare(&self.device, &mut uploads, primary, scene, extent)?;
                if self.retain_draws {
                    slots.retain_draws(&self.device, self.depth_format, scene, primary, 0..world_end)?;
                }
                primary.upload_cloth(&mut uploads, scene)?;
            }
            if let Some((assets, overlay_scene)) = group_overlay {
                let resources = overlay_resources(
                    &mut self.overlay,
                    &self.device,
                    &self.queue,
                    self.depth_format,
                    assets,
                    overlay_scene,
                )?;
                uniforms_for(&mut group.overlay_uniforms, &self.device, resources)?.prepare(
                    &self.device,
                    &mut uploads,
                    resources,
                    overlay_scene,
                    extent,
                )?;
                resources.upload_cloth(&mut uploads, overlay_scene)?;
            }
        }
        if has_interface {
            // The interface's constants are those of the stage's size: the half-pixel shift of the raster origin is that
            // of the target the draws land in.
            let stage = presenter
                .stage
                .as_mut()
                .ok_or_else(|| RenderError("the interface needs a stage, which was not made".into()))?;
            let stage_extent = SceneExtent { width: rect_width, height: rect_height, clip_scale };
            if interface_start.is_some() {
                let (_, primary) =
                    self.primary.as_mut().ok_or_else(|| RenderError("primary resources missing after build".into()))?;
                uniforms_for(&mut stage.primary_ui, &self.device, primary)?.prepare(
                    &self.device,
                    &mut uploads,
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
                    assets,
                    overlay_scene,
                )?;
                uniforms_for(&mut stage.overlay_ui, &self.device, resources)?.prepare(
                    &self.device,
                    &mut uploads,
                    resources,
                    overlay_scene,
                    stage_extent,
                )?;
                resources.upload_cloth(&mut uploads, overlay_scene)?;
            }
        }
        if let Some(error) = self.take_uncaptured_error() {
            return Err(RenderError::context("wgpu reported an uncaptured device error", error));
        }
        presenter.has_readable_frame = false;
        let surface_view =
            acquired.as_ref().map(|(texture, _)| texture.texture.create_view(&wgpu::TextureViewDescriptor::default()));
        if !reuse {
            let primary = &self
                .primary
                .as_ref()
                .ok_or_else(|| RenderError("primary resources missing before encoding".into()))?
                .1;
            let primary_uniforms =
                group.uniforms.as_ref().ok_or_else(|| RenderError("uniform slots missing before encoding".into()))?;
            let encoded: Result<(), RenderError>;
            {
                let color_attachments = [Some(wgpu::RenderPassColorAttachment {
                    view: &group.color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(scene.clear_rgba[0]),
                            g: f64::from(scene.clear_rgba[1]),
                            b: f64::from(scene.clear_rgba[2]),
                            a: f64::from(scene.clear_rgba[3]),
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })];
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &color_attachments,
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &group.depth_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(scene.clear_depth),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                let overlay_draws = group_overlay.and_then(|(_, scene)| {
                    self.overlay
                        .as_ref()
                        .zip(group.overlay_uniforms.as_ref())
                        .map(|((_, resources), uniforms)| (scene, resources, uniforms))
                });
                encoded = (|| {
                    match primary_uniforms.retained_bundle().filter(|_| self.retain_draws) {
                        Some(bundle) => pass.execute_bundles([bundle]),
                        None => encode_draws(&mut pass, scene, primary, primary_uniforms.bindings(), 0..world_end)?,
                    }
                    if let Some((scene, resources, uniforms)) = overlay_draws {
                        encode_draws(&mut pass, scene, resources, uniforms.bindings(), 0..scene.draws.len())?;
                    }
                    Ok(())
                })();
            }
            encoded?;
        }
        if staged {
            let stage =
                presenter.stage.as_ref().ok_or_else(|| RenderError("the stage was not made before encoding".into()))?;
            let stage_pipeline =
                stage_pipeline.as_ref().ok_or_else(|| RenderError("the stage's present pipeline is missing".into()))?;
            // The view, stretched over the whole stage.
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
                    encode_draws(&mut pass, scene, primary, slots.bindings(), start..scene.draws.len())?;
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
                    encode_draws(&mut pass, overlay_scene, resources, slots.bindings(), 0..overlay_scene.draws.len())?;
                }
            }
            if let Some(surface_view) = &surface_view {
                present_pass(&mut encoder, surface_view, &surface_pipeline, &stage.copy_group, rect);
            }
        } else if let Some(surface_view) = &surface_view {
            present_pass(&mut encoder, surface_view, &surface_pipeline, &targets.present_group, rect);
        }
        self.belt.finish();
        self.queue.submit([encoder.finish()]);
        self.belt.recall();
        if !reuse {
            group.generation += 1;
        }
        if has_interface && let Some(stage) = presenter.stage.as_mut() {
            if interface_start.is_some()
                && let Some(slots) = stage.primary_ui.as_mut()
            {
                slots.uploaded_revision = Some((scene.producer_id, scene.revision, rect_width, rect_height));
            }
            if let Some((_, overlay_scene)) = overlay
                && let Some(slots) = stage.overlay_ui.as_mut()
            {
                slots.uploaded_revision =
                    Some((overlay_scene.producer_id, overlay_scene.revision, rect_width, rect_height));
            }
        }
        if let Some(error) = self.take_uncaptured_error() {
            return Err(RenderError::context("submitting source render/presentation passes", error));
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
        if !reuse {
            group.drawn = share.then_some(frame);
            if let Some(uniforms) = group.uniforms.as_mut() {
                uniforms.uploaded_revision = Some((scene.producer_id, scene.revision, extent.width, extent.height));
            }
            if let Some((_, primary)) = self.primary.as_mut() {
                primary.mark_cloth_uploaded(scene);
            }
            if let Some((_, overlay_scene)) = group_overlay {
                if let Some(uniforms) = group.overlay_uniforms.as_mut() {
                    uniforms.uploaded_revision =
                        Some((overlay_scene.producer_id, overlay_scene.revision, extent.width, extent.height));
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
            presented: true,
            width,
            height,
            skipped_zero_extent: false,
            skipped_occluded: false,
            skipped_timeout: false,
            skipped_outdated: false,
            suboptimal,
            source_draw_count: group_draws + interface_draws,
            presentation_draw_count: if staged && !presenter.offscreen { 2 } else { 1 },
        })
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
