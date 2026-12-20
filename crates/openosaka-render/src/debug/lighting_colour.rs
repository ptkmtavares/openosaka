use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

use openosaka_scene::scene::{PreparedScene, SceneAssets};

use super::lighting::FrameCost;
use crate::{GpuContext, Presenter, RenderError, constants::MAX_LIGHTS, shadow::lighting_geometry};

static COLOUR_REVISION: AtomicU64 = AtomicU64::new(0);
/// Redraws of the legacy frame per capture; the first one may still create pipelines or upload textures.
const LEGACY_REPEATS: usize = 7;
const IDLE_DEADLINE: Duration = Duration::from_secs(30);
/// Keep the source's ambient tint apparent even in clusters of nearby occluders.
const AMBIENT_WEIGHT: f32 = 0.55;
/// Limit the local lamp shadow's influence on the source's bright vertex-painted materials.
const DIRECT_WEIGHT: f32 = 0.78;
/// The hybrid's columns: its visibility at full strength on the lamp and ambient light, then as a darkening of the
/// whole colour matched to the small shadows baked into the source's vertex colours.
pub const HYBRID_COLUMNS: [&str; 2] = ["strong", "matched"];
/// The fraction of a colour a point hidden from the whole lamp loses. Source: the base room's baked vertex colours
/// keep 0.62 of their colour with the small shadows lifted, on average, at vertices a ray to the main light finds
/// blocked.
const MATCHED_DIRECT: f32 = 0.38;
/// The fraction of a colour a point with no open hemisphere loses. Source: at vertices the main light reaches, the
/// same baked colours lose 0.17 of their lifted colour per unit of hemisphere occlusion within the contact range.
const MATCHED_AMBIENT: f32 = 0.17;

/// Mask differences against the dense triangle estimate, before presentation grading.
pub struct MaskError {
    /// Mean absolute direct visibility difference on `[0, 1]`.
    pub direct_mae: f64,
    /// Mean absolute ambient visibility difference on `[0, 1]`.
    pub ambient_mae: f64,
    /// Pixels on which the candidates both received world geometry.
    pub pixels: u64,
}

/// The legacy column comes from `context`; the other columns use per-pixel lighting and their visibility masks.
pub(super) fn compose(
    context: &mut GpuContext,
    [kept, lifted]: &mut [GpuContext; 2],
    (width, height): (u32, u32),
    assets: &SceneAssets,
    scene: &PreparedScene<'_, '_>,
    masks: [&Vec<u8>; 4],
) -> Result<(Vec<u8>, [MaskError; 3], FrameCost, FrameCost), RenderError> {
    let mut legacy_presenter = Presenter::offscreen(context, (width, height))?;
    let baseline = read(context, &mut legacy_presenter, assets, scene)?;
    let mut colours = scene.clone();
    // The three colour exposures have the same geometry but distinct uniform data.
    colours.producer_id = u64::MAX;
    let legacy = frame_cost(context, &mut legacy_presenter, assets, &mut colours)?;
    let mut kept_presenter = Presenter::offscreen(kept, (width, height))?;
    let pixel_cost = frame_cost(kept, &mut kept_presenter, assets, &mut colours)?;
    colours.draws.make_mut().retain(|draw| {
        draw.source_transform_name != "maruKage"
            || !assets.assets.get(draw.asset_index).is_some_and(|asset| asset.is_base() && asset.name == "OSAKA")
    });
    let mut presenter = Presenter::offscreen(lifted, (width, height))?;
    let context = lifted;
    let full = read_exposure(context, &mut presenter, assets, &mut colours)?;
    let lit = colours.lights.first().copied().ok_or_else(|| RenderError("missing main light".into()))?;
    let excluded_light = colours.lights.len();
    if excluded_light >= MAX_LIGHTS {
        return Err(RenderError("lighting comparison has no slot for its isolated main light".into()));
    }
    // Keep excluded surfaces unchanged in each exposure. Their native blending then attenuates only the changed
    // receiver underneath, rather than applying its visibility to translucent colour on top.
    colours.lights.make_mut().push(lit);
    colours.lights.make_mut()[0].rgba[..3].fill(0.0);
    for draw in colours.draws.make_mut() {
        if draw.light_index == 0 && !lighting_geometry::eligible(assets, draw)? {
            draw.light_index = excluded_light;
        }
    }
    let indirect = read_exposure(context, &mut presenter, assets, &mut colours)?;
    for draw in colours.draws.make_mut() {
        if draw.light_index == 0 {
            draw.ambient[..3].fill(0.0);
        }
    }
    let extra = read_exposure(context, &mut presenter, assets, &mut colours)?;
    let row = width as usize * 4;
    let image_size = row * height as usize;
    if [baseline.len(), full.len(), indirect.len(), extra.len()].into_iter().any(|length| length != image_size)
        || masks.iter().any(|mask| mask.len() != image_size)
    {
        return Err(RenderError("lighting exposures and visibility masks have different extents".into()));
    }
    let [raster, world, hybrid, dense] = masks;
    let columns = [(raster, false), (world, false), (hybrid, false), (hybrid, true), (dense, false)];
    let mut strip = Vec::with_capacity(image_size * (1 + columns.len()));
    for y in 0..height as usize {
        let span = y * row..(y + 1) * row;
        strip.extend_from_slice(&baseline[span.clone()]);
        for (mask, matched) in columns {
            for (((full, indirect), extra), visibility) in full[span.clone()]
                .as_chunks::<4>()
                .0
                .iter()
                .zip(indirect[span.clone()].as_chunks::<4>().0)
                .zip(extra[span.clone()].as_chunks::<4>().0)
                .zip(mask[span.clone()].as_chunks::<4>().0)
            {
                let shaded = if matched {
                    shade_matched(*full, *visibility)
                } else {
                    shade(*full, *indirect, *extra, *visibility, 1.0)
                };
                strip.extend_from_slice(&shaded);
            }
        }
    }
    let dense = masks[3];
    Ok((strip, [compare(masks[0], dense), compare(masks[1], dense), compare(masks[2], dense)], legacy, pixel_cost))
}

fn frame_cost(
    context: &mut GpuContext,
    presenter: &mut Presenter,
    assets: &SceneAssets,
    scene: &mut PreparedScene<'_, '_>,
) -> Result<FrameCost, RenderError> {
    let idle = |context: &GpuContext, since: Instant| -> Result<f64, RenderError> {
        context
            .device
            .poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(IDLE_DEADLINE) })
            .map_err(|error| RenderError::context("waiting for a timed frame", error))?;
        Ok(since.elapsed().as_secs_f64() * 1000.0)
    };
    let mut cost = FrameCost { frame_ms: Vec::with_capacity(LEGACY_REPEATS), empty_ms: Vec::new() };
    for _ in 0..LEGACY_REPEATS {
        idle(context, Instant::now())?;
        scene.revision = COLOUR_REVISION.fetch_add(1, Ordering::Relaxed);
        if !context.draw(presenter, assets, scene, None)?.submitted {
            return Err(RenderError("the lighting comparison produced no game image".into()));
        }
        cost.frame_ms.push(idle(context, Instant::now())?);
        context.queue.submit([]);
        cost.empty_ms.push(idle(context, Instant::now())?);
    }
    Ok(cost)
}

fn read(
    context: &mut GpuContext,
    presenter: &mut Presenter,
    assets: &SceneAssets,
    scene: &PreparedScene<'_, '_>,
) -> Result<Vec<u8>, RenderError> {
    if !context.draw(presenter, assets, scene, None)?.submitted {
        return Err(RenderError("the lighting comparison produced no game image".into()));
    }
    context.readback_rgba(presenter)
}

fn read_exposure(
    context: &mut GpuContext,
    presenter: &mut Presenter,
    assets: &SceneAssets,
    scene: &mut PreparedScene<'_, '_>,
) -> Result<Vec<u8>, RenderError> {
    scene.revision = COLOUR_REVISION.fetch_add(1, Ordering::Relaxed);
    read(context, presenter, assets, scene)
}

fn shade(full: [u8; 4], indirect: [u8; 4], extra: [u8; 4], mask: [u8; 4], strength: f32) -> [u8; 4] {
    if mask[2] == 0 {
        return full;
    }
    // Work from three native exposures: their differences preserve the legacy clamp at neutral visibility.
    let direct_loss = strength * DIRECT_WEIGHT * f32::from(255 - mask[0]) / 255.0;
    let ambient_loss = strength * AMBIENT_WEIGHT * f32::from(255 - mask[1]) / 255.0;
    let channel = |c: usize| {
        let direct = f32::from(full[c].saturating_sub(indirect[c]));
        let ambient = f32::from(indirect[c].saturating_sub(extra[c]));
        (f32::from(full[c]) - direct * direct_loss - ambient * ambient_loss).round() as u8
    };
    [channel(0), channel(1), channel(2), full[3]]
}

/// Darkens the whole colour as the baked small shadows did, instead of only the light the visibility blocks.
fn shade_matched(full: [u8; 4], mask: [u8; 4]) -> [u8; 4] {
    if mask[2] == 0 {
        return full;
    }
    let direct = 1.0 - MATCHED_DIRECT * f32::from(255 - mask[0]) / 255.0;
    let ambient = 1.0 - MATCHED_AMBIENT * f32::from(255 - mask[1]) / 255.0;
    let channel = |c: usize| (f32::from(full[c]) * direct * ambient).round() as u8;
    [channel(0), channel(1), channel(2), full[3]]
}

fn compare(mask: &[u8], reference: &[u8]) -> MaskError {
    let (mut sum_direct, mut sum_ambient, mut pixels) = (0_u64, 0_u64, 0_u64);
    for (a, b) in mask.as_chunks::<4>().0.iter().zip(reference.as_chunks::<4>().0) {
        if a[2] != 0 && b[2] != 0 {
            sum_direct += u64::from(a[0].abs_diff(b[0]));
            sum_ambient += u64::from(a[1].abs_diff(b[1]));
            pixels += 1;
        }
    }
    let scale = 255.0 * pixels.max(1) as f64;
    MaskError { direct_mae: sum_direct as f64 / scale, ambient_mae: sum_ambient as f64 / scale, pixels }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visibility_changes_only_its_own_lighting_contribution() {
        let full = [185, 125, 65, 255];
        let indirect = [85, 125, 65, 255];
        let extra = [85, 25, 65, 255];
        assert_eq!(shade(full, indirect, extra, [255, 255, 255, 255], 1.0), full);
        assert_eq!(shade(full, indirect, extra, [0, 255, 255, 255], 1.0), [107, 125, 65, 255]);
        assert_eq!(shade(full, indirect, extra, [255, 0, 255, 255], 1.0), [185, 70, 65, 255]);
        assert_eq!(shade(full, indirect, extra, [0, 0, 0, 255], 1.0), full);
        assert_eq!(shade(full, indirect, extra, [0, 255, 255, 255], 0.0), full);
    }
}
