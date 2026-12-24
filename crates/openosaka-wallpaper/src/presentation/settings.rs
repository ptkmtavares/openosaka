//! A changed settings file and the world's answer to it, applied to a running wallpaper.

use std::time::Instant;

use openosaka_config::reload::{Change, Changes, Group};
use openosaka_input::Mouse;
use openosaka_render::{OutputSettings, RenderOptions};
use openosaka_runtime::Applied;

use super::{Native, Presentation, Screen};

impl<N: Native> Presentation<'_, '_, N> {
    /// Reads the settings file again and applies what changed in it.
    pub(super) fn reload_settings(&mut self) {
        let Some(reload) = &mut self.reload else { return };
        let Some(reloaded) = self.shared.read_settings(reload, openosaka_config::Pacing::Modern) else { return };
        if let Some(milli) = reloaded.speed {
            self.tray.set_speed(milli);
        }
        let mut changes = reloaded.changes;
        if apply_picture(&mut changes, &mut self.output, self.mouse.as_mut(), &mut self.screens) {
            self.screens.iter_mut().for_each(Screen::invalidate);
        }
        if changes.touches(Group::Cadence) {
            self.throttle.set_cap(&changes.settings);
            self.power_due = Instant::now();
            Change::announce(&changes.take(Group::Cadence));
        }
        if changes.touches(Group::Policy) {
            self.throttle.set_policy(&changes.settings);
            self.watch_audio();
            self.power_due = Instant::now();
            Change::announce(&changes.take(Group::Policy));
        }
        apply_input(&mut changes, self.mouse.as_mut());
        if !changes.world.is_empty()
            && let Err(error) = self.shared.send_settings(changes.settings, changes.world)
        {
            openosaka_runtime::warning!("startup", "cannot apply settings: {error}");
        }
    }

    /// Applies a new `display.resolution` the pass thread took over: the canvas of the renderers, the mouse and the
    /// frame on screen, projected to it.
    pub(super) fn apply_canvas(&mut self, applied: &Applied) {
        if !applied.changes.iter().any(|change| change.name == "display.resolution") {
            return;
        }
        if let Some(to) = self.shared.take_reprojection()
            && let Some(frame) = self.frame.as_mut()
        {
            to.apply(frame);
        }
        let config = i32::from(applied.settings.resolution.unwrap_or(openosaka_config::DEFAULT_WINDOW_CONFIG));
        let canvas = match openosaka_runtime::window_size_for(config, false) {
            Ok(canvas) => canvas,
            Err(error) => {
                openosaka_runtime::warning!("startup", "cannot apply canvas: {error}");
                return;
            }
        };
        self.output.canvas = canvas;
        if let Some(mouse) = self.mouse.as_mut() {
            mouse.set_canvas(canvas, self.visual.ui_viewport(canvas));
        }
        for screen in &mut self.screens {
            if let (name, Some(presenter)) = screen.presented_by()
                && let Err(error) = presenter.set_canvas(canvas)
            {
                openosaka_runtime::warning!("startup", "cannot apply canvas on {name}: {error}");
            }
            screen.invalidate();
        }
    }
}

/// Applies bindings only when the surface's pointer ownership can remain unchanged.
fn apply_input(changes: &mut Changes, mouse: Option<&mut Mouse>) {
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

/// Applies the renderer and fit settings `changes` touches to `output`, the mouse and each presenter; a group is
/// announced when every presenter took it. Returns whether it touched any, so that what is on screen is stale.
fn apply_picture<N: Native>(
    changes: &mut Changes,
    output: &mut OutputSettings,
    mouse: Option<&mut Mouse>,
    screens: &mut [Screen<N>],
) -> bool {
    let render = changes.touches(Group::Render).then(|| RenderOptions::for_wallpaper(&changes.settings));
    let fit = changes.touches(Group::Layout).then_some(changes.settings.fit);
    if render.is_none() && fit.is_none() {
        return false;
    }
    let (mut rendered, mut fitted) = (true, true);
    for screen in screens {
        let (name, Some(presenter)) = screen.presented_by() else { continue };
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
