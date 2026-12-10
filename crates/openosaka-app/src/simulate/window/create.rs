use crate::simulate::identity;

use super::{
    ActiveEventLoop, Catalog, Controls, Error, Fullscreen, Hud, Menu, MenuScene, Options, PhysicalSize, SceneAssets,
    Size, Window, WinitFullscreen, WorldInput,
};

pub(super) fn controls(input: &WorldInput<'_>, options: &Options) -> Controls {
    Controls {
        resolution: input.window_config as u8,
        shape: if options.settings.window.clip {
            0
        } else if options.fullscreen == Fullscreen::Borderless {
            2
        } else {
            1
        },
        fix: false,
        topmost: false,
        camera: input.camera_auto,
        hirahira: input.start.hirahira,
        sound: input.sound,
    }
}

pub(super) fn hud<'s>(
    catalog: &'s Catalog<'s>,
    assets: Option<&'s SceneAssets>,
    controls: Controls,
) -> Result<Option<Hud<'s>>, Box<dyn Error>> {
    let Some(assets) = assets else { return Ok(None) };
    let menu = Menu::new(controls, false);
    Ok(Some(Hud {
        scene: MenuScene::new(catalog, assets)?,
        assets,
        menu,
        pause_request: None,
        pending: None,
        quit_at: None,
        swallow_release: false,
    }))
}

/// Creates the resizable simulation window with inner size `size` (physical pixels), or borderless
/// fullscreen on the current monitor. A windowed window that did not get `size` (scale factor
/// unknown before mapping, as in `create_fixed_window`) is replaced once using its own scale.
pub(in crate::simulate) fn create_window(
    event_loop: &ActiveEventLoop,
    size: PhysicalSize<u32>,
    fullscreen: Fullscreen,
    clip: bool,
) -> Result<Window, String> {
    // The clipped window has no caption or frame.
    let base = identity::attributes().with_decorations(!clip);
    let attributes = |size: Size| {
        base.clone()
            .with_inner_size(size)
            .with_fullscreen((fullscreen == Fullscreen::Borderless).then_some(WinitFullscreen::Borderless(None)))
    };
    let window =
        event_loop.create_window(attributes(size.into())).map_err(|error| format!("creating window: {error}"))?;
    if fullscreen == Fullscreen::Borderless || window.inner_size() == size {
        return Ok(window);
    }
    let logical_size = size.to_logical::<f64>(window.scale_factor());
    drop(window);
    event_loop
        .create_window(attributes(logical_size.into()))
        .map_err(|error| format!("creating measured HiDPI window: {error}"))
}
