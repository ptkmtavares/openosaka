//! Offscreen frame rendering, which needs the window feature's renderer.
use std::time::{Duration, Instant};

use openosaka_config::Settings;
use openosaka_content::ContentStore;
use openosaka_menu::host::{ModsRequest, PresetsRequest, Request, SavesRequest};
use openosaka_menu::{Area, Menu, Page, PointerEvent, TextRun, WidgetInfo};
use openosaka_render::{
    GpuContext, GpuProfile, Presenter, RenderOptions, SceneQuality, UiPaint,
    debug::{AtlasStats, ShadowMap},
};
use openosaka_runtime::Frame;
use openosaka_runtime::saves::Saves;
use openosaka_runtime::session::Session;
use openosaka_scene::scene::SceneAssets;
use openosaka_sim::Tables;

use crate::debug_args::MenuPage;
use crate::menu_data;

use super::{MenuCall, Output, Setup, ShadowMapName};
use crate::debug::params::PointerKind;

/// What a menu tool says when no menu is open.
const NO_MENU: &str = "no menu is open: call menu_open first";

/// Frames a menu is drawn for until it settles: long enough for the slide, the badge and every fade to finish, with
/// the replies drawn in between.
const SETTLE_FRAMES: u32 = 40;

/// Frames after a single pointer event, enough for a hover to fade in.
const POINTER_FRAMES: u32 = 6;

/// Milliseconds of menu time between two frames; the menu's animations run on this clock, not on the wall clock.
const FRAME_MS: u64 = 25;

/// A menu opened headlessly, kept between tool calls.
struct LiveMenu<'s> {
    menu: Menu,
    area: Area,
    /// The tables of the running world: the menu names the items of the mods it applied.
    tables: &'s Tables<'s>,
    start: Instant,
    ticks: u64,
    /// The last frame, which still holds the texture changes no image has taken yet.
    drawn: Option<openosaka_menu::Frame>,
}

impl Drop for LiveMenu<'_> {
    /// The menu tools that never draw an image leave the texture changes of the last frame unapplied, which egui
    /// reports as a panic when they are dropped.
    fn drop(&mut self) {
        if let Some(frame) = &mut self.drawn {
            frame.textures.clear();
        }
    }
}

fn text_json(run: &TextRun) -> serde_json::Value {
    serde_json::json!({
        "text": run.text,
        "left": run.left,
        "top": run.top,
        "height": run.height,
        "baseline": run.baseline,
        "font_height": run.font_height,
    })
}

fn widget_json(widget: &WidgetInfo) -> serde_json::Value {
    serde_json::json!({
        "layer": widget.order,
        "rect": widget.rect,
        "interact_rect": widget.interact_rect,
        "click": widget.click,
        "drag": widget.drag,
    })
}

/// What a shadow tool says when the frame has no room shadows.
const NO_SHADOWS: &str =
    "the frame has no room shadows: set graphics.room_shadows=true (--set) before the world starts";

/// The presenter is declared first so it drops before its context.
struct Gpu {
    presenter: Presenter,
    context: GpuContext,
    size: (u32, u32),
}

/// Replaces the shader constants the renderers built from now on are tuned with (`None` keeps them), and lists
/// every tunable with its default, range and value.
pub(super) fn tune(values: Option<&[(String, f32)]>) -> Result<serde_json::Value, String> {
    use openosaka_render::debug::tune;
    if let Some(values) = values {
        tune::set(values).map_err(|error| error.to_string())?;
    }
    let current = tune::current();
    let tunables: Vec<serde_json::Value> = tune::TUNABLES
        .iter()
        .map(|tunable| {
            let value = current.iter().find(|(name, _)| *name == tunable.name).map(|(_, value)| *value);
            serde_json::json!({
                "name": tunable.name,
                "default": tune::default_of(tunable.name),
                "min": tunable.min,
                "max": tunable.max,
                "value": value.or(tune::default_of(tunable.name)),
                "tuned": value.is_some(),
            })
        })
        .collect();
    Ok(serde_json::json!({ "tunables": tunables, "takes_effect": "at the next frame_capture" }))
}

pub(in crate::debug) struct Capture<'s> {
    gpu: Option<Gpu>,
    settings: Settings,
    menu: Option<LiveMenu<'s>>,
}

/// A frame as the renderer read it back.
pub(in crate::debug) struct Drawn {
    /// 8-bit RGBA pixels, rows top to bottom.
    pub(in crate::debug) rgba: Vec<u8>,
    pub(in crate::debug) size: (u32, u32),
    /// The presentation cut to this frame: nothing blends it with the one before.
    pub(in crate::debug) cut: bool,
}

impl Drawn {
    /// The frame as a PNG, with its size.
    pub(in crate::debug) fn png(&self) -> Result<(Vec<u8>, (u32, u32)), String> {
        let mut png = Vec::new();
        crate::png::encode(&mut png, self.size, &self.rgba).map_err(|error| format!("encoding the PNG: {error}"))?;
        Ok((png, self.size))
    }
}

impl<'s> Capture<'s> {
    pub(in crate::debug) fn new(setup: &Setup) -> Self {
        Self { gpu: None, settings: setup.resolved.clone(), menu: None }
    }

    /// Tunes the shader constants and drops the renderer, so the next frame is drawn with them. An open menu stays open
    /// and is drawn again from scratch, since the textures it uploaded went with that renderer.
    pub(super) fn retune(&mut self, values: Option<&[(String, f32)]>) -> Result<serde_json::Value, String> {
        let answer = tune(values)?;
        if values.is_some() {
            self.gpu = None;
            if let Some(live) = &mut self.menu {
                if let Some(mut frame) = live.drawn.take() {
                    frame.textures.clear();
                }
                live.menu.forget_textures();
                self.pump(SETTLE_FRAMES, None)?;
            }
        }
        Ok(answer)
    }

    /// The layout and sizes of the room shadows of the current frame, which is drawn first.
    pub(super) fn shadow_stats(&mut self, session: &mut Session<'_>) -> Result<serde_json::Value, String> {
        let size = self.draw(session, None)?.size;
        let gpu = self.gpu(size, size)?;
        let stats = gpu.context.shadow_stats().ok_or(NO_SHADOWS)?;
        let atlas = |atlas: &AtlasStats| {
            let views = atlas.views.iter();
            let views = views
                .map(|view| serde_json::json!({ "tile": view.tile, "texels_per_tangent": view.texels_per_tangent }));
            serde_json::json!({
                "vertices": atlas.vertices, "atlas": atlas.size, "bytes": atlas.bytes,
                "views": views.collect::<Vec<_>>(),
            })
        };
        Ok(serde_json::json!({
            "light": stats.light,
            "rigid": atlas(&stats.rigid),
            "rigid_draws": stats.rigid_draws,
            "moving": atlas(&stats.moving),
            "occlusion": { "volume": stats.volume, "bytes": stats.volume_bytes },
            "updates": session.state().updates,
        }))
    }

    /// One room shadow map as a grey PNG, after drawing the current frame.
    pub(super) fn shadow_map(
        &mut self,
        session: &mut Session<'_>,
        map: ShadowMapName,
    ) -> Result<(Vec<u8>, serde_json::Value), String> {
        let size = self.draw(session, None)?.size;
        let gpu = self.gpu(size, size)?;
        let image = gpu
            .context
            .read_shadow_map(match map {
                ShadowMapName::Rigid => ShadowMap::Rigid,
                ShadowMapName::Moving => ShadowMap::Moving,
                ShadowMapName::Occlusion => ShadowMap::Occlusion,
            })
            .map_err(|error| error.to_string())?;
        let rgba: Vec<u8> = image.grey.iter().flat_map(|grey| [*grey, *grey, *grey, u8::MAX]).collect();
        let mut png = Vec::new();
        crate::png::encode(&mut png, (image.width, image.height), &rgba).map_err(|error| error.to_string())?;
        let meaning = match map {
            ShadowMapName::Occlusion => "top-down largest occlusion; white is fully occluded",
            _ => "depth in each view; white is the near side of its casters, black the far side or undrawn",
        };
        Ok((
            png,
            serde_json::json!({
                "width": image.width, "height": image.height, "meaning": meaning,
                "updates": session.state().updates,
            }),
        ))
    }

    /// The renderer of a surface of `size` that shows `canvas`, fitted as `display.fit` says, built on first use.
    fn gpu(&mut self, size: (u32, u32), canvas: (u32, u32)) -> Result<&mut Gpu, String> {
        let gpu = match &mut self.gpu {
            Some(gpu) => gpu,
            slot => {
                let (context, mut presenter) = GpuContext::headless(
                    size,
                    self.settings.graphics.backend,
                    GpuProfile::Interactive,
                    &self.settings.graphics.gpu,
                    SceneQuality { inspect_shadows: true, ..SceneQuality::from_settings(&self.settings) },
                )
                .map_err(|error| {
                    format!(
                        "creating the offscreen renderer: {error}; choose another `graphics.backend` (`vulkan`, \
                         `opengl` or `dx12`) or check the GPU driver"
                    )
                })?;
                for warning in context.warnings() {
                    openosaka_runtime::warning!("tools", "{warning}");
                }
                presenter.set_fit(self.settings.fit).map_err(|error| format!("fitting the canvas: {error}"))?;
                presenter
                    .set_render_options(RenderOptions::from_settings(&self.settings))
                    .map_err(|error| format!("sizing the offscreen scene target: {error}"))?;
                if let Some(warning) = presenter.take_scale_warning() {
                    openosaka_runtime::warning!("tools", "{warning}");
                }
                slot.insert(Gpu { presenter, context, size })
            }
        };
        if gpu.size != size || gpu.presenter.canvas() != canvas {
            gpu.presenter.resize(size.0, size.1).map_err(|error| format!("resizing the offscreen target: {error}"))?;
            gpu.presenter.set_canvas(canvas).map_err(|error| format!("changing the offscreen canvas: {error}"))?;
            if let Some(warning) = gpu.presenter.take_scale_warning() {
                openosaka_runtime::warning!("tools", "{warning}");
            }
            gpu.size = size;
        }
        Ok(gpu)
    }

    /// The current state as RGBA pixels of a window of `size`, the canvas fitted into it as the window fits it
    /// (`display.fit`); nothing advances.
    pub(in crate::debug) fn film_frame(
        &mut self,
        session: &mut Session<'_>,
        size: (u32, u32),
    ) -> Result<Vec<u8>, String> {
        let canvas = session.canvas_size();
        let frame = session.frame().map_err(|error| error.to_string())?;
        self.render(size, canvas, session.assets(), &frame, None)
    }

    /// The current state as a PNG at the canvas size; nothing advances.
    pub(super) fn png(&mut self, session: &mut Session<'_>) -> Result<(Vec<u8>, (u32, u32)), String> {
        self.draw(session, None)?.png()
    }

    /// The current state as a PNG with the OpenOsaka menu open on `page` over it. The saves, mods and presets come
    /// from the settings' directories, read only.
    pub(super) fn menu_png(
        &mut self,
        session: &mut Session<'s>,
        page: MenuPage,
    ) -> Result<(Vec<u8>, (u32, u32)), String> {
        self.open_menu(session, page)?;
        self.menu_frame(session)
    }

    /// Opens a menu on `page` at the canvas size and draws it until it settles; it stays open for the menu tools.
    fn open_menu(&mut self, session: &mut Session<'s>, page: MenuPage) -> Result<(), String> {
        let tables = session.tables();
        let state = session.state();
        let mut snapshot = menu_data::debug_snapshot(
            &self.settings,
            tables,
            state.money,
            state.completion_percent,
            state.clock.seconds,
            state.items.iter().copied(),
        );
        // `shelf:NAME` shows what NAME holds on disk, also for the save that plays, whose items the menu otherwise takes
        // from the running world.
        if matches!(&page, MenuPage::ShelfOf(name) if name == self.settings.game.save.as_str()) {
            snapshot.playing = None;
        }
        let mut menu = Menu::new();
        menu.record_text(true);
        menu.open(snapshot);
        menu.goto(self.page_of(page)?);
        let size = session.canvas_size();
        let area = Area { x: 0.0, y: 0.0, width: size.0 as f32, height: size.1 as f32 };
        self.menu = Some(LiveMenu { menu, area, tables, start: Instant::now(), ticks: 0, drawn: None });
        self.pump(SETTLE_FRAMES, None)?;
        Ok(())
    }

    fn page_of(&self, page: MenuPage) -> Result<Page, String> {
        Ok(match page {
            MenuPage::Settings => Page::Settings,
            MenuPage::Setting(key) => Page::Setting(
                openosaka_config::keys::keys()
                    .find(|candidate| candidate.name == key)
                    .map(|key| key.name)
                    .ok_or_else(|| format!("no setting `{key}`"))?,
            ),
            MenuPage::Saves => Page::Saves,
            MenuPage::Save(name) => Page::Save(openosaka_config::SaveName::new(&name).map_err(|e| e.to_string())?),
            MenuPage::Mods => Page::Mods,
            MenuPage::Mod(id) => Page::Mod(id),
            MenuPage::Shelf => Page::Shelf,
            MenuPage::ShelfOf(name) => {
                Page::ShelfOf(openosaka_config::SaveName::new(&name).map_err(|e| e.to_string())?)
            }
            MenuPage::Sheet => Page::Sheet,
            MenuPage::Busy => Page::Busy,
            MenuPage::Peek => Page::Peek,
            MenuPage::Presets => Page::Presets,
            MenuPage::Preset(name) => Page::Preset(name),
            MenuPage::DeleteSaveDialog => {
                let name = if self.settings.game.save.as_str() == "example" { "example2" } else { "example" };
                Page::DeleteSaveDialog(openosaka_config::SaveName::new(name).map_err(|e| e.to_string())?)
            }
            MenuPage::NewSaveDialog => Page::NewSaveDialog,
            MenuPage::Toast => Page::Toast,
        })
    }

    /// Draws `frames` frames of the open menu, the first with `pointer` if there is one, answering what the menu asks
    /// of the host as the application does (read only). Returns what the menu asked for, as text, in order.
    fn pump(&mut self, frames: u32, pointer: Option<(PointerEvent, [f32; 2])>) -> Result<Vec<String>, String> {
        let live = self.menu.as_mut().ok_or(NO_MENU)?;
        let saves_dir = self
            .settings
            .saves_dir(None, openosaka_config::host_env, openosaka_config::IS_WINDOWS)
            .map_err(|error| error.to_string())?;
        let (content, mods) = (self.settings.content_path(), self.settings.mods_dir());
        let presets = self.settings.presets_dir();
        let mut asked = Vec::new();
        for step in 0..frames {
            let now = live.start + Duration::from_millis(live.ticks * FRAME_MS);
            live.ticks += 1;
            let mut frame = match pointer.filter(|_| step == 0) {
                Some((event, at)) => live.menu.run_pointer(event, at, live.area, now),
                None => live.menu.run_idle(live.area, now),
            };
            if let Some(mut earlier) = live.drawn.take() {
                frame.absorb_textures(&mut earlier);
            }
            live.drawn = Some(frame);
            let requests: Vec<Request> = live.menu.take_requests().collect();
            for request in requests {
                asked.push(format!("{request:?}"));
                let saves = Saves::at(&saves_dir, live.tables);
                let replies = match request {
                    Request::Saves(SavesRequest::List) => menu_data::saves_replies(&saves),
                    Request::Saves(SavesRequest::Owned(name)) => vec![menu_data::owned_reply(&saves, name)],
                    Request::Mods(ModsRequest::List) => {
                        menu_data::mods_replies(&content, &mods, &self.settings.mod_options)
                    }
                    Request::Presets(PresetsRequest::List) => menu_data::presets_replies(&presets),
                    Request::Stickers { keys, shipped } => {
                        let store = ContentStore::open_with_mods(&content, &mods).map_err(|error| error.to_string())?;
                        vec![menu_data::stickers_reply(&store, &keys, shipped)]
                    }
                    Request::Gpus => vec![menu_data::gpus_reply(self.settings.graphics.backend)],
                    Request::Screens => vec![openosaka_menu::host::Reply::Screens(Vec::new())],
                    Request::SoundDevices => vec![menu_data::sound_devices_reply()],
                    _ => Vec::new(),
                };
                for reply in replies {
                    live.menu.reply(reply);
                }
            }
        }
        Ok(asked)
    }

    /// The open menu over the world, as a PNG.
    fn menu_frame(&mut self, session: &mut Session<'_>) -> Result<(Vec<u8>, (u32, u32)), String> {
        let mut frame = self.menu.as_mut().and_then(|live| live.drawn.take()).ok_or(NO_MENU)?;
        let drawn = self.draw(session, Some(&mut frame));
        if let Some(live) = &mut self.menu {
            live.drawn = Some(frame);
        }
        drawn?.png()
    }

    /// One call of the menu tools.
    pub(super) fn menu(&mut self, session: &mut Session<'s>, call: MenuCall) -> Result<Output, String> {
        let requests = |asked: Vec<String>| Output::Json(serde_json::json!({ "requests": asked }));
        Ok(match call {
            MenuCall::Open(page) => {
                self.open_menu(session, page)?;
                let live = self.menu.as_ref().ok_or(NO_MENU)?;
                Output::Json(serde_json::json!({
                    "canvas": [live.area.width, live.area.height],
                    "scale": live.area.scale(),
                }))
            }
            MenuCall::Pointer(kind, at) => {
                let event = match kind {
                    PointerKind::Move => PointerEvent::Move,
                    PointerKind::Press => PointerEvent::Press,
                    PointerKind::Release => PointerEvent::Release,
                };
                let mut asked = self.pump(1, Some((event, at)))?;
                asked.extend(self.pump(POINTER_FRAMES, None)?);
                requests(asked)
            }
            MenuCall::Click(at) => {
                let mut asked = self.pump(1, Some((PointerEvent::Press, at)))?;
                asked.extend(self.pump(1, Some((PointerEvent::Release, at)))?);
                asked.extend(self.pump(SETTLE_FRAMES, None)?);
                requests(asked)
            }
            MenuCall::Notice(text) => {
                self.menu.as_mut().ok_or(NO_MENU)?.menu.reply(openosaka_menu::host::Reply::Notice(text));
                requests(self.pump(SETTLE_FRAMES, None)?)
            }
            MenuCall::HitTest(at) => {
                let live = self.menu.as_ref().ok_or(NO_MENU)?;
                let scale = live.area.scale();
                let hit = live.menu.hit_test([at[0] / scale, at[1] / scale]);
                Output::Json(serde_json::json!({
                    "pixel": at,
                    "point": [at[0] / scale, at[1] / scale],
                    "scale": scale,
                    "top_layer": hit.top_layer,
                    "widgets": hit.widgets.iter().map(widget_json).collect::<Vec<_>>(),
                }))
            }
            MenuCall::Widgets => {
                let live = self.menu.as_ref().ok_or(NO_MENU)?;
                let widgets: Vec<_> = live.menu.widgets().iter().map(widget_json).collect();
                Output::Json(serde_json::json!({ "scale": live.area.scale(), "widgets": widgets }))
            }
            MenuCall::Dump => {
                let live = self.menu.as_ref().ok_or(NO_MENU)?;
                let texts: Vec<_> = live.menu.texts().iter().map(text_json).collect();
                let widgets: Vec<_> = live.menu.widgets().iter().map(widget_json).collect();
                Output::Json(serde_json::json!({ "scale": live.area.scale(), "texts": texts, "widgets": widgets }))
            }
            MenuCall::Frame => {
                let (png, size) = self.menu_frame(session)?;
                let info = serde_json::json!({ "width": size.0, "height": size.1, "updates": session.state().updates });
                Output::Image { png, info }
            }
            MenuCall::Close => {
                let was = self.menu.take().is_some();
                Output::Json(serde_json::json!({ "was_open": was }))
            }
        })
    }

    /// The pixels of the current state at the canvas size, with `menu` over them; nothing advances.
    pub(in crate::debug) fn draw(
        &mut self,
        session: &mut Session<'_>,
        menu: Option<&mut openosaka_menu::Frame>,
    ) -> Result<Drawn, String> {
        let size = session.canvas_size();
        let frame = session.frame().map_err(|error| error.to_string())?;
        let rgba = self.render(size, size, session.assets(), &frame, menu)?;
        Ok(Drawn { rgba, size, cut: frame.cut })
    }

    /// The pixels of `frame` on a surface of `size` showing `canvas`, with `menu` over it.
    fn render(
        &mut self,
        size: (u32, u32),
        canvas: (u32, u32),
        assets: &SceneAssets,
        frame: &Frame<'_>,
        menu: Option<&mut openosaka_menu::Frame>,
    ) -> Result<Vec<u8>, String> {
        match self.gpu(size, canvas)?.render(assets, frame, menu) {
            Ok(rgba) => Ok(rgba),
            Err(error) => {
                // A renderer that failed, a lost device above all, is not used again: the next call builds one. The
                // open menu goes with it, since it uploaded its textures to that renderer.
                self.gpu = None;
                self.menu = None;
                Err(format!(
                    "{error}; the renderer was discarded and any open menu closed: call again to draw with a new one, \
                     or choose another `graphics.backend`"
                ))
            }
        }
    }
}

impl Gpu {
    /// The pixels of `frame`, with `menu` painted over it.
    fn render(
        &mut self,
        assets: &SceneAssets,
        frame: &Frame<'_>,
        menu: Option<&mut openosaka_menu::Frame>,
    ) -> Result<Vec<u8>, String> {
        let drawn = match menu {
            Some(menu) => {
                let mut paint = UiPaint {
                    primitives: &menu.primitives,
                    textures: &mut menu.textures,
                    pixels_per_point: menu.pixels_per_point,
                    reuse_scene: false,
                };
                self.context.draw_with_ui(&mut self.presenter, assets, &frame.scene, None, &mut paint)
            }
            None => self.context.draw(&mut self.presenter, assets, &frame.scene, None),
        }
        .map_err(|error| format!("drawing the frame: {error}"))?;
        for warning in self.context.take_effect_warnings() {
            openosaka_runtime::warning!("tools", "{warning}");
        }
        if !drawn.submitted {
            return Err("the renderer drew nothing".into());
        }
        self.context.readback_rgba(&mut self.presenter).map_err(|error| format!("reading back the frame: {error}"))
    }
}
