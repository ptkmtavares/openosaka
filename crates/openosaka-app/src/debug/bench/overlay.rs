//! `debug bench --overlay`: keeps the TV shop, the ending or the menu open while the bench times frames, so their draws
//! are measured too.
//!
//! The shop and the ending are opened with the session commands a debugger uses (`shop_offer`, `trigger_ending`): the
//! simulation then evolves them by its own rules, so a frame is timed only while the overlay is up and the overlay is
//! opened again when it closes (the ending bench also switches the actor's own choices off, see [`Held::new`]). The menu
//! belongs to the window, not to the session: it is a [`MenuScene`] that the bench prepares next to every frame, for a
//! view that differs at every update (the pointer moving over the targets, the two dialogs opening), which is the work
//! the window repeats while the pointer moves over the open menu.
use std::hint::black_box;

use openosaka_runtime::{
    Frame,
    session::{Canvas, Command, Session, SessionError},
};
use openosaka_scene::Catalog;
use openosaka_scene::overlay::menu::{
    MenuDialog, MenuScene, MenuTarget, MenuView, menu_targets, source_scale as menu_source_scale,
};
use openosaka_scene::scene::{PreparedScene, SceneAssets};

use crate::debug::bench::render::Interface as InterfaceFrame;
use crate::debug_args::Overlay;

/// The overlay a repeat keeps open.
pub(super) struct Held<'a> {
    kind: Kind<'a>,
    /// The overlay is not up (it closed, or it was never opened): the next update opens it.
    closed: bool,
}

enum Kind<'a> {
    /// The TV shop on this receiver.
    Shop(&'a str),
    Ending,
    /// The original settings panel.
    OriginalMenu(Box<Menu<'a>>),
    /// The OpenOsaka menu, drawn over every frame.
    #[cfg(feature = "window")]
    Interface(Box<Interface>),
}

/// The OpenOsaka menu open on its first page, and the frame it drew for the update just run.
#[cfg(feature = "window")]
struct Interface {
    menu: openosaka_menu::Menu,
    area: openosaka_menu::Area,
    frame: Option<openosaka_menu::Frame>,
    /// The time of the next frame: one step of a 60 Hz window per update.
    now: std::time::Instant,
}

#[cfg(feature = "window")]
impl Interface {
    /// Forgets the texture changes of the frame in hand: nothing is left to apply them to.
    fn discard_textures(&mut self) {
        if let Some(frame) = self.frame.as_mut() {
            frame.textures.clear();
        }
    }
}

#[cfg(feature = "window")]
impl Drop for Interface {
    fn drop(&mut self) {
        self.discard_textures();
    }
}

/// The menu panel and the views it cycles through.
struct Menu<'a> {
    assets: &'a SceneAssets,
    scene: MenuScene<'a>,
    base: MenuView,
    /// The view of the frame just prepared.
    view: MenuView,
    /// Every `(dialog, hovered target)` pair of the panel, in cycle order.
    cycle: Vec<(Option<MenuDialog>, MenuTarget)>,
    next: usize,
}

impl<'a> Held<'a> {
    /// Prepares `overlay` for a world that was just started.
    pub(super) fn new(
        overlay: Overlay,
        offer: &'a str,
        settings: &openosaka_config::Settings,
        catalog: &'a Catalog<'a>,
        menu_assets: Option<&'a SceneAssets>,
        canvas: Canvas,
        session: &mut Session<'_>,
    ) -> Result<Self, SessionError> {
        let kind = match overlay {
            Overlay::Shop => Kind::Shop(offer),
            Overlay::Ending => {
                // The ending ends and is started again for as long as the bench runs; the actor's own choices would open
                // the TV shop in between, and the shop and the ending are never presented together.
                session.command(Command::SetAutonomy(false)).map_err(|error| SessionError::new(error.to_string()))?;
                Kind::Ending
            }
            Overlay::Menu => Self::interface(settings, session)?,
            Overlay::OriginalMenu => {
                let assets = menu_assets.ok_or_else(|| SessionError::new("the menu assets were not loaded"))?;
                let state = session.state();
                let viewport = session.canvas_size();
                let base = MenuView {
                    viewport,
                    resolution: match canvas {
                        Canvas::Small => 0,
                        Canvas::Medium => 1,
                        Canvas::Big => 2,
                    },
                    shape: 1,
                    fix: false,
                    topmost: false,
                    camera: true,
                    hirahira: state.options.hirahira,
                    sound: false,
                    balance: state.money,
                    progress: state.completion_percent,
                    hover: None,
                    keyboard_focus: false,
                    dialog: None,
                    scale: menu_source_scale(catalog, viewport),
                    offset_x: 0.0,
                };
                let mut cycle = Vec::new();
                for dialog in [None, Some(MenuDialog::Initialize), Some(MenuDialog::Quit)] {
                    cycle.extend(menu_targets(catalog, dialog).into_iter().map(|target| (dialog, target)));
                }
                let scene = MenuScene::new(catalog, assets).map_err(|error| SessionError::new(error.to_string()))?;
                Kind::OriginalMenu(Box::new(Menu { assets, scene, view: base.clone(), base, cycle, next: 0 }))
            }
        };
        Ok(Self { kind, closed: true })
    }

    /// Opens the shop or the ending when it is not up. Call before each update.
    pub(super) fn keep_open(&mut self, session: &mut Session<'_>) -> Result<(), SessionError> {
        if !self.closed {
            return Ok(());
        }
        let command = match &self.kind {
            Kind::Shop(key) => Command::ForceOffer((*key).to_owned()),
            Kind::Ending => Command::TriggerEnding,
            Kind::OriginalMenu(_) => return Ok(()),
            #[cfg(feature = "window")]
            Kind::Interface(_) => return Ok(()),
        };
        session.command(command).map_err(|error| SessionError::new(error.to_string()))
    }

    /// Whether the overlay is up after the update just run; a frame is timed only then.
    pub(super) fn is_open(&mut self, session: &Session<'_>) -> bool {
        self.closed = match &self.kind {
            Kind::Shop(_) => session.state().offer.is_none(),
            Kind::Ending => session.state().ending.is_none(),
            Kind::OriginalMenu(_) => false,
            #[cfg(feature = "window")]
            Kind::Interface(_) => false,
        };
        !self.closed
    }

    /// The frame of the session with the overlay up. The menu is prepared for its next view; the shop and the ending are
    /// part of the frame itself.
    pub(super) fn frame<'s>(&mut self, session: &mut Session<'s>) -> Result<Frame<'s>, SessionError> {
        let frame = session.frame()?;
        #[cfg(feature = "window")]
        if let Kind::Interface(interface) = &mut self.kind {
            interface.now += std::time::Duration::from_micros(16_667);
            // Without `--render` nothing applies the texture changes of the frame before; epaint asserts they are
            // dropped only once handled.
            interface.discard_textures();
            interface.frame = Some(interface.menu.run_idle(interface.area, interface.now));
        }
        if let Kind::OriginalMenu(menu) = &mut self.kind {
            let (dialog, target) = menu.cycle[menu.next % menu.cycle.len()];
            // Alternating the keyboard preview exercises the glow star of the focused row as well.
            menu.view =
                MenuView { hover: Some(target), dialog, keyboard_focus: menu.next % 2 == 0, ..menu.base.clone() };
            menu.next += 1;
            let scene = menu.scene.prepare(&menu.view).map_err(|error| SessionError::new(error.to_string()))?;
            black_box(scene);
        }
        Ok(frame)
    }

    /// What the window draws over the frame: the original menu panel [`frame`](Self::frame) just prepared, with the
    /// assets it draws from, or the interface frame of the OpenOsaka menu; nothing for the shop and the ending, which
    /// are part of the frame itself.
    #[expect(clippy::type_complexity, reason = "the two things the renderer takes over a scene, borrowed together")]
    pub(super) fn over(
        &mut self,
    ) -> Result<(Option<(&'a SceneAssets, &PreparedScene<'a, 'a>)>, Option<&mut InterfaceFrame>), SessionError> {
        match &mut self.kind {
            Kind::OriginalMenu(menu) => {
                // The view is unchanged since `frame`, so this is the scene it prepared.
                let scene = menu.scene.prepare(&menu.view).map_err(|error| SessionError::new(error.to_string()))?;
                Ok((Some((menu.assets, scene)), None))
            }
            #[cfg(feature = "window")]
            Kind::Interface(interface) => Ok((None, interface.frame.as_mut())),
            Kind::Shop(_) | Kind::Ending => Ok((None, None)),
        }
    }

    /// Whether the OpenOsaka menu is the overlay.
    pub(super) fn is_interface(&self) -> bool {
        #[cfg(feature = "window")]
        return matches!(self.kind, Kind::Interface(_));
        #[cfg(not(feature = "window"))]
        false
    }

    /// Lets the OpenOsaka menu go dormant, as the window does after it has slid away: its egui state is dropped.
    pub(super) fn release_interface(&mut self) {
        #[cfg(feature = "window")]
        if let Kind::Interface(interface) = &mut self.kind {
            interface.menu.release();
            interface.discard_textures();
            interface.frame = None;
        }
    }

    /// Opens the OpenOsaka menu again after [`release_interface`](Self::release_interface), as the window does on the
    /// next press of the menu key: from a fresh snapshot of the session's actor.
    pub(super) fn reopen_interface(
        &mut self,
        settings: &openosaka_config::Settings,
        session: &Session<'_>,
    ) -> Result<(), SessionError> {
        #[cfg(feature = "window")]
        if let Kind::Interface(interface) = &mut self.kind {
            interface.menu.open(Self::snapshot(settings, session));
        }
        #[cfg(not(feature = "window"))]
        let _ = (settings, session);
        Ok(())
    }

    /// What the menu opens on: the state of the session's actor.
    #[cfg(feature = "window")]
    fn snapshot(settings: &openosaka_config::Settings, session: &Session<'_>) -> openosaka_menu::host::Snapshot {
        let state = session.state();
        let tables = openosaka_sim::Tables::of(openosaka_rules::Ruleset::builtin());
        crate::menu_data::debug_snapshot(
            settings,
            &tables,
            state.money,
            state.completion_percent,
            state.clock.seconds,
            state.items.iter().copied(),
        )
    }

    /// The OpenOsaka menu, opened on the state of the session's actor.
    #[cfg(feature = "window")]
    fn interface(settings: &openosaka_config::Settings, session: &Session<'_>) -> Result<Kind<'a>, SessionError> {
        let mut menu = openosaka_menu::Menu::new();
        menu.open(Self::snapshot(settings, session));
        let (width, height) = session.canvas_size();
        let area = openosaka_menu::Area { x: 0.0, y: 0.0, width: width as f32, height: height as f32 };
        Ok(Kind::Interface(Box::new(Interface { menu, area, frame: None, now: std::time::Instant::now() })))
    }

    #[cfg(not(feature = "window"))]
    fn interface(_: &openosaka_config::Settings, _: &Session<'_>) -> Result<Kind<'a>, SessionError> {
        Err(SessionError::new("the OpenOsaka menu needs the `window` feature"))
    }
}
