//! What both wallpaper loops, the winit one (`presentation`) and the Wayland one (`linux`), do to their presenters and
//! their mouse: draw a frame, and apply a change of the settings. Each loop names its outputs and marks them for a
//! redraw itself.

use openosaka_config::{
    VisualOptions,
    reload::{Change, Changes, Group},
};
use openosaka_input::Mouse;
use openosaka_render::{GpuContext, OutputSettings, PresentedFrame, Presenter, RenderError, RenderOptions};
use openosaka_runtime::{Applied, Frame, Shared};
use openosaka_scene::scene::{PreparedScene, SceneAssets};

/// Draws `scene` on `presenter`, once more when its surface turned out to be outdated.
pub(crate) fn draw(
    context: &mut GpuContext,
    presenter: &mut Presenter,
    assets: &SceneAssets,
    scene: &PreparedScene<'_, '_>,
) -> Result<PresentedFrame, RenderError> {
    let drawn = context.draw_shared(presenter, assets, scene, None)?;
    if drawn.skipped_outdated { context.draw_shared(presenter, assets, scene, None) } else { Ok(drawn) }
}

/// Applies bindings only when the surface's pointer ownership can remain unchanged.
pub(crate) fn apply_input(changes: &mut Changes, mouse: Option<&mut Mouse>) {
    if !changes.touches(Group::Input) {
        return;
    }
    let controls = changes.settings.wallpaper_controls();
    let group = changes.take(Group::Input);
    if controls.pointer_bound() != mouse.is_some() {
        let names = group.iter().map(|change| change.name).collect::<Vec<_>>().join(", ");
        openosaka_runtime::warning!(
            "startup",
            "setting {names} not reloaded: needs a restart because the wallpaper would have to take or release the pointer"
        );
    } else if let Some(mouse) = mouse {
        mouse.set_controls(controls);
        Change::announce(&group);
    }
}

/// Applies the renderer and fit settings `changes` touches to `output`, the mouse and each named presenter; a group is
/// announced when every presenter took it. Returns whether it touched any, so that what is on screen is stale.
pub(crate) fn apply_picture<'a>(
    changes: &mut Changes,
    output: &mut OutputSettings,
    mouse: Option<&mut Mouse>,
    presenters: impl Iterator<Item = (&'a str, Option<&'a mut Presenter>)>,
) -> bool {
    let render = changes.touches(Group::Render).then(|| RenderOptions::for_wallpaper(&changes.settings));
    let fit = changes.touches(Group::Layout).then_some(changes.settings.fit);
    if render.is_none() && fit.is_none() {
        return false;
    }
    let (mut rendered, mut fitted) = (true, true);
    for (name, presenter) in presenters {
        let Some(presenter) = presenter else { continue };
        if let Some(options) = render {
            if let Err(error) = presenter.set_render_options(options) {
                openosaka_runtime::warning!("startup", "cannot apply renderer settings on {name}: {error}");
                rendered = false;
            } else if let Some(warning) = presenter.take_scale_warning() {
                openosaka_runtime::warning!("startup", "output {name}: {warning}");
            }
        }
        if let Some(fit) = fit
            && let Err(error) = presenter.set_fit(fit)
        {
            openosaka_runtime::warning!("startup", "cannot apply fit on {name}: {error}");
            fitted = false;
        }
    }
    if let Some(options) = render {
        output.render = options;
        let group = changes.take(Group::Render);
        if rendered {
            Change::announce(&group);
        }
    }
    if let Some(fit) = fit {
        output.fit = fit;
        if let Some(mouse) = mouse {
            mouse.set_fit(fit);
        }
        let group = changes.take(Group::Layout);
        if fitted {
            Change::announce(&group);
        }
    }
    true
}

/// Applies a new `display.resolution` the pass thread took over: the canvas of `output`, the mouse, each named presenter
/// and the frame on screen, projected to it. Returns whether the canvas changed.
pub(crate) fn apply_canvas<'a>(
    applied: &Applied,
    shared: &Shared<'_>,
    frame: Option<&mut Frame<'_>>,
    output: &mut OutputSettings,
    visual: VisualOptions,
    mouse: Option<&mut Mouse>,
    presenters: impl Iterator<Item = (&'a str, Option<&'a mut Presenter>)>,
) -> bool {
    if !applied.changes.iter().any(|change| change.name == "display.resolution") {
        return false;
    }
    if let Some(to) = shared.take_reprojection()
        && let Some(frame) = frame
    {
        to.apply(frame);
    }
    let config = i32::from(applied.settings.resolution.unwrap_or(openosaka_config::DEFAULT_WINDOW_CONFIG));
    let canvas = match openosaka_runtime::window_size_for(config, false) {
        Ok(canvas) => canvas,
        Err(error) => {
            openosaka_runtime::warning!("startup", "cannot apply canvas: {error}");
            return false;
        }
    };
    output.canvas = canvas;
    if let Some(mouse) = mouse {
        mouse.set_canvas(canvas, visual.ui_viewport(canvas));
    }
    for (name, presenter) in presenters {
        if let Some(presenter) = presenter
            && let Err(error) = presenter.set_canvas(canvas)
        {
            openosaka_runtime::warning!("startup", "cannot apply canvas on {name}: {error}");
        }
    }
    true
}
