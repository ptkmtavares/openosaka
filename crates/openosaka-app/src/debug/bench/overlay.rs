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
    Menu(Box<Menu<'a>>),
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
            Overlay::Menu => {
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
                Kind::Menu(Box::new(Menu { assets, scene, view: base.clone(), base, cycle, next: 0 }))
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
            Kind::Menu(_) => return Ok(()),
        };
        session.command(command).map_err(|error| SessionError::new(error.to_string()))
    }

    /// Whether the overlay is up after the update just run; a frame is timed only then.
    pub(super) fn is_open(&mut self, session: &Session<'_>) -> bool {
        self.closed = match &self.kind {
            Kind::Shop(_) => session.state().offer.is_none(),
            Kind::Ending => session.state().ending.is_none(),
            Kind::Menu(_) => false,
        };
        !self.closed
    }

    /// The frame of the session with the overlay up. The menu is prepared for its next view; the shop and the ending are
    /// part of the frame itself.
    pub(super) fn frame<'s>(&mut self, session: &mut Session<'s>) -> Result<Frame<'s>, SessionError> {
        let frame = session.frame()?;
        if let Kind::Menu(menu) = &mut self.kind {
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

    /// What the window draws over the frame: the menu panel [`frame`](Self::frame) just prepared, with the assets it
    /// draws from; nothing for the shop and the ending, which are part of the frame itself.
    pub(super) fn overlay(&mut self) -> Result<Option<(&'a SceneAssets, &PreparedScene<'a, 'a>)>, SessionError> {
        let Kind::Menu(menu) = &mut self.kind else { return Ok(None) };
        // The view is unchanged since `frame`, so this is the scene it prepared.
        let scene = menu.scene.prepare(&menu.view).map_err(|error| SessionError::new(error.to_string()))?;
        Ok(Some((menu.assets, scene)))
    }
}
