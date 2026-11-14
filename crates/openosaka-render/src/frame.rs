use openosaka_scene::scene::{PreparedScene, SceneAssets};

use crate::{
    PresentedFrame, RenderError, TextureSampling,
    constants::{SceneExtent, UniformSlots},
    context::{GpuContext, block_on},
    draws::encode_draws,
    presenter::Presenter,
    resources::SceneResources,
};

/// The constant buffers of `presenter` for `resources`, created on first use and after the resources were rebuilt.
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

impl GpuContext {
    /// Draws `scene` to `presenter`. The first draw builds the shared scene resources from `assets`/`scene`; geometry of
    /// draws not seen before (gate changes) is uploaded later from `assets`, which must stay the same assets for the
    /// context's lifetime.
    pub fn draw(
        &mut self,
        presenter: &mut Presenter,
        assets: &SceneAssets,
        scene: &PreparedScene<'_, '_>,
        overlay: Option<(&SceneAssets, &PreparedScene<'_, '_>)>,
    ) -> Result<PresentedFrame, RenderError> {
        let width = presenter.width;
        let height = presenter.height;
        let Some((rect, x_scale)) = presenter.layout() else {
            presenter.has_readable_frame = false;
            return Ok(PresentedFrame { skipped_zero_extent: true, ..skipped_frame(width, height, false, false) });
        };
        let (_, _, scene_width, scene_height) = rect;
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
        let present_pipeline = self.present_pipeline(presenter.surface_format());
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

        let extent = SceneExtent { width: scene_width, height: scene_height, x_scale };
        {
            let (_, primary) =
                self.primary.as_mut().ok_or_else(|| RenderError("primary resources missing after build".into()))?;
            primary.prepare_frame(&self.device, &self.queue, assets, scene)?;
            let slots = uniforms_for(&mut presenter.uniforms, &self.device, primary)?;
            slots.prepare(&self.device, &self.queue, primary, scene, extent)?;
            if self.retain_draws {
                slots.retain_draws(&self.device, self.depth_format, scene, primary)?;
            }
            primary.upload_cloth(&self.queue, scene)?;
        }
        if let Some((assets, overlay_scene)) = overlay {
            if self.overlay.as_ref().is_none_or(|(producer, _)| *producer != overlay_scene.producer_id) {
                let resources = SceneResources::new(
                    &self.device,
                    &self.queue,
                    self.depth_format,
                    assets,
                    overlay_scene,
                    TextureSampling::LEVEL_ZERO,
                )?;
                self.overlay = Some((overlay_scene.producer_id, resources));
            }
            if let Some((_, resources)) = self.overlay.as_mut() {
                resources.prepare_frame(&self.device, &self.queue, assets, overlay_scene)?;
                uniforms_for(&mut presenter.overlay_uniforms, &self.device, resources)?.prepare(
                    &self.device,
                    &self.queue,
                    resources,
                    overlay_scene,
                    extent,
                )?;
                resources.upload_cloth(&self.queue, overlay_scene)?;
            }
        }
        if let Some(error) = self.take_uncaptured_error() {
            return Err(RenderError::context("wgpu reported an uncaptured device error", error));
        }
        let targets = presenter
            .targets
            .as_ref()
            .filter(|targets| targets.rect() == rect)
            .ok_or_else(|| RenderError("nonzero surface extent has no matching source render target".into()))?;
        presenter.has_readable_frame = false;
        let primary =
            &self.primary.as_ref().ok_or_else(|| RenderError("primary resources missing before encoding".into()))?.1;
        let primary_uniforms =
            presenter.uniforms.as_ref().ok_or_else(|| RenderError("uniform slots missing before encoding".into()))?;
        let validation_scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let surface_view =
            acquired.as_ref().map(|(texture, _)| texture.texture.create_view(&wgpu::TextureViewDescriptor::default()));
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("ordered source scene and presentation passes"),
        });
        let encoded: Result<(), RenderError>;
        {
            let color_attachments = [Some(wgpu::RenderPassColorAttachment {
                view: &targets.color_view,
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
                label: Some("source ordered draw queue"),
                color_attachments: &color_attachments,
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.depth_view,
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
            let overlay_draws = overlay.and_then(|(_, scene)| {
                self.overlay
                    .as_ref()
                    .zip(presenter.overlay_uniforms.as_ref())
                    .map(|((_, resources), uniforms)| (scene, resources, uniforms))
            });
            encoded = (|| {
                match primary_uniforms.retained_bundle().filter(|_| self.retain_draws) {
                    Some(bundle) => pass.execute_bundles([bundle]),
                    None => encode_draws(&mut pass, scene, primary, primary_uniforms.bindings())?,
                }
                if let Some((scene, resources, uniforms)) = overlay_draws {
                    encode_draws(&mut pass, scene, resources, uniforms.bindings())?;
                }
                Ok(())
            })();
        }
        if let Err(error) = encoded {
            drop(block_on(validation_scope.pop()));
            return Err(error);
        }
        if let Some(surface_view) = &surface_view {
            let color_attachments = [Some(wgpu::RenderPassColorAttachment {
                view: surface_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })];
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("single fullscreen source-image presentation"),
                color_attachments: &color_attachments,
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&present_pipeline);
            pass.set_viewport(
                targets.x as f32,
                targets.y as f32,
                targets.width as f32,
                targets.height as f32,
                0.0,
                1.0,
            );
            pass.set_scissor_rect(targets.x, targets.y, targets.width, targets.height);
            pass.set_bind_group(0, &targets.present_group, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit([encoder.finish()]);
        if let Some(error) = block_on(validation_scope.pop()) {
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
        if let Some(uniforms) = presenter.uniforms.as_mut() {
            uniforms.uploaded_revision = Some((scene.producer_id, scene.revision, scene_width, scene_height));
        }
        if let Some((_, primary)) = self.primary.as_mut() {
            primary.mark_cloth_uploaded(scene);
        }
        if let Some((_, overlay_scene)) = overlay {
            if let Some(uniforms) = presenter.overlay_uniforms.as_mut() {
                uniforms.uploaded_revision =
                    Some((overlay_scene.producer_id, overlay_scene.revision, scene_width, scene_height));
            }
            if let Some((_, resources)) = self.overlay.as_mut() {
                resources.mark_cloth_uploaded(overlay_scene);
            }
        }
        presenter.has_readable_frame = true;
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
            source_draw_count: scene.draws.len() + overlay.map_or(0, |(_, scene)| scene.draws.len()),
            presentation_draw_count: 1,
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
