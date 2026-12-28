//! Public menu lifecycle and rendering API.
use crate::{
    capture::{self, Capture},
    fonts,
    host::{Reply, Request, Snapshot},
    input::{Clipboard, Input},
    model::{self, Action, State, Tab},
    motion::{self, Tweens},
    panel_keys::{self, PanelKeys},
    tokens,
    view::frame::{Draw, FrameView, Style},
};
use egui::{pos2, vec2};
use openosaka_config::SaveName;
use std::time::{Duration, Instant};
use winit::{event::WindowEvent, window::Window};

/// A page of the menu, optionally with the item it shows selected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
    /// The settings, on the first setting.
    Settings,
    /// The settings, with the setting of this registry key selected.
    Setting(&'static str),
    /// The saves, on the save that plays.
    Saves,
    /// The saves, with this save selected.
    Save(SaveName),
    /// The mods, on the first mod.
    Mods,
    /// The mods, with the mod of this identifier selected.
    Mod(String),
    /// The pending changes sheet, open over one setting that waits for the next start.
    Sheet,
    /// A save deletion confirmation for the supplied save.
    DeleteSaveDialog(SaveName),
    /// The new save dialog.
    NewSaveDialog,
    /// An informational toast.
    Toast,
    /// The items of this save, over the saves page.
    ShelfOf(SaveName),
    /// The items the save that plays owns, over the saves page.
    Shelf,
    /// The busy screen, held until the page is replaced.
    Busy,
    /// The panel faded while the player looks at the room.
    Peek,
    /// The settings, on the presets view.
    Presets,
    /// The settings, on the presets view with the preset of this name selected.
    Preset(String),
}

/// Area available to the menu, in physical window pixels.
#[derive(Clone, Copy, Debug)]
pub struct Area {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
}
/// When the menu wants another frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repaint {
    /// Draw again immediately.
    Now,
    /// Draw after this delay.
    After(Duration),
    /// No redraw is needed until input or a reply arrives.
    Idle,
}
/// Drawing commands and texture updates for one frame.
pub struct Frame {
    /// Tessellated drawing commands.
    pub primitives: Vec<egui::epaint::ClippedPrimitive>,
    /// Texture updates for the renderer. The consumer must apply and clear these updates after use;
    /// egui panics in debug builds if a texture delta is dropped without being consumed.
    pub textures: egui::TexturesDelta,
    /// Scale used to tessellate the primitives.
    pub pixels_per_point: f32,
    /// When to draw again.
    pub repaint: Repaint,
}
impl Frame {
    /// Takes in the texture changes of an `earlier` frame that was never drawn, in front of this frame's, so a renderer
    /// that draws only this frame still receives every upload.
    pub fn absorb_textures(&mut self, earlier: &mut Frame) {
        let mut set = std::mem::take(&mut earlier.textures.set);
        for (id, deltas) in std::mem::take(&mut self.textures.set) {
            set.entry(id).or_default().extend(deltas);
        }
        self.textures.set = set;
        self.textures.free.extend(std::mem::take(&mut earlier.textures.free));
    }
}
/// Egui resources allocated on the first frame, released after closing.
struct Ui {
    context: egui::Context,
    input: Option<Input>,
    view: FrameView,
}
/// Menu state. Construction does not allocate an egui context.
pub struct Menu {
    state: State,
    requests: Vec<Request>,
    tweens: Tweens,
    clipboard: Clipboard,
    ui: Option<Ui>,
    /// Where the player left the menu, for the next time it opens.
    position: Option<model::Position>,
    /// The egui data of a released context (scroll offsets and text cursors), given to the next one.
    kept_data: Option<egui::util::IdTypeMap>,
    visible: bool,
    slide_start: Option<Instant>,
    last_time: Option<Instant>,
    peek_mix: f32,
    capture: Capture,
    /// The first moment of [`Menu::run`], the clock of the input made by hand.
    run_epoch: Option<Instant>,
    /// The control that asked the host for a file, so the bubble that follows the answer points at it.
    picker_source: Option<egui::Id>,
    /// The text of the last frame, kept only while a debug tool asked for it.
    texts: Option<Vec<TextRun>>,
}
impl Default for Menu {
    fn default() -> Self {
        Self::new()
    }
}
impl Menu {
    /// Creates a closed menu without an egui context.
    pub fn new() -> Self {
        Self {
            state: State::new(),
            requests: Vec::new(),
            tweens: Tweens::default(),
            clipboard: Clipboard::new(),
            ui: None,
            position: None,
            kept_data: None,
            visible: false,
            slide_start: None,
            last_time: None,
            peek_mix: 0.0,
            capture: Capture::default(),
            run_epoch: None,
            picker_source: None,
            texts: None,
        }
    }
    /// Opens a new session from a snapshot at the pause boundary.
    pub fn open(&mut self, snapshot: Snapshot) {
        self.state.open(snapshot);
        self.requests.push(Request::Presets(crate::host::PresetsRequest::List));
        if let Some(position) = &self.position {
            self.state.restore(position, &mut self.requests);
        }
        self.visible = true;
        self.slide_start = None;
        self.last_time = None;
        self.tweens = Tweens::default();
    }
    /// Whether a binding waits for the next key, button or turn of the wheel: that input is its answer, whatever it is
    /// bound to.
    pub fn capturing(&self) -> bool {
        self.state.capture.is_some()
    }
    /// Whether a text field has the keyboard: a key then belongs to the field, whatever it is bound to.
    pub fn typing(&self) -> bool {
        self.ui.as_ref().is_some_and(|ui| ui.context.text_edit_focused())
    }
    /// Whether the pointer is over the panel itself and not over the rest of the window, which the menu only dims.
    pub fn pointer_over_panel(&self) -> bool {
        self.ui.as_ref().is_some_and(|ui| ui.context.pointer_latest_pos().is_some_and(|pos| ui.view.over_panel(pos)))
    }
    /// Whether the menu itself answers this key: its back, peek and search keys, and Backspace, which goes back. The
    /// exit key never quits with one of them, so Escape can be both.
    pub fn owns(&self, trigger: openosaka_config::Trigger) -> bool {
        let keys = PanelKeys::of(&self.state);
        trigger == openosaka_config::Trigger::Key(openosaka_config::BoundKey::Backspace)
            || [keys.back, keys.peek, keys.search].into_iter().flatten().any(|binding| binding.trigger == trigger)
    }
    /// Starts closing the menu; the host resumes the game after the slide.
    pub fn close(&mut self) {
        if self.visible {
            self.position = Some(self.state.position());
            self.visible = false;
            self.slide_start = self.last_time;
        }
    }
    /// The menu key was pressed while the menu is open: closes it as Back to the room does, and asks the host to
    /// resume. While a key binding is being captured the press belongs to the capture, so nothing closes. Returns
    /// whether the menu closed.
    pub fn press_menu_key(&mut self) -> bool {
        if self.state.capture.is_some() || !self.visible {
            return false;
        }
        model::reduce(&mut self.state, Action::MenuKey, &mut self.requests);
        self.close();
        true
    }
    /// Shows a page of the open menu, as if the player had chosen it: the debug tools open the menu on the page they
    /// capture.
    pub fn goto(&mut self, page: Page) {
        let requests = &mut self.requests;
        let state = &mut self.state;
        match page {
            Page::Settings => model::reduce(state, Action::Tab(Tab::Settings), requests),
            Page::Setting(key) => {
                model::reduce(state, Action::Tab(Tab::Settings), requests);
                model::reduce(state, Action::GotoSetting(key), requests);
            }
            Page::Saves => model::reduce(state, Action::Tab(Tab::Saves), requests),
            Page::Save(name) => {
                model::reduce(state, Action::Tab(Tab::Saves), requests);
                model::reduce(state, Action::SelectSave(name), requests);
            }
            Page::Sheet => {
                model::reduce(state, Action::Set("graphics.antialiasing", "msaa4".into()), requests);
                model::reduce(state, Action::Sheet, requests);
            }
            Page::DeleteSaveDialog(name) => {
                model::reduce(state, Action::Tab(Tab::Saves), requests);
                model::reduce(state, Action::DeleteSave(name), requests);
            }
            Page::NewSaveDialog => {
                model::reduce(state, Action::Tab(Tab::Saves), requests);
                model::reduce(state, Action::NewSave, requests);
            }
            Page::Toast => model::reduce(
                state,
                Action::Why("The save that plays cannot be deleted. Play another save first.".into()),
                requests,
            ),
            Page::Mods => model::reduce(state, Action::Tab(Tab::Mods), requests),
            Page::Mod(id) => model::reduce(state, Action::GotoMod(id), requests),
            Page::Shelf => {
                model::reduce(state, Action::Tab(Tab::Saves), requests);
                if let Some(save) = state.snapshot.as_ref().map(|snapshot| snapshot.save.clone()) {
                    model::reduce(state, Action::ShelfOpen(save), requests);
                }
            }
            Page::Busy => {
                state.busy = Some(model::Busy { text: "Saving and starting again...".into() });
            }
            Page::Peek => model::reduce(state, Action::Peek(true), requests),
            Page::Presets => {
                model::reduce(state, Action::Tab(Tab::Settings), requests);
                model::reduce(state, Action::View(model::SettingsView::Presets), requests);
            }
            Page::Preset(name) => {
                model::reduce(state, Action::Tab(Tab::Settings), requests);
                model::reduce(state, Action::View(model::SettingsView::Presets), requests);
                model::reduce(state, Action::SelectPreset(name), requests);
            }
            Page::ShelfOf(name) => {
                model::reduce(state, Action::Tab(Tab::Saves), requests);
                model::reduce(state, Action::SelectSave(name.clone()), requests);
                model::reduce(state, Action::ShelfOpen(name), requests);
            }
        }
    }
    /// Whether the menu is open or opening, excluding the closing slide.
    pub fn is_open(&self) -> bool {
        self.visible
    }

    /// Whether the menu is open or its closing slide is still visible.
    pub fn shown(&self) -> bool {
        self.visible || self.slide_start.is_some()
    }
    /// Gives an event to egui, returning whether it consumed the event.
    pub fn on_window_event(&mut self, window: &Window, event: &WindowEvent) -> bool {
        let Some(ui) = &mut self.ui else {
            return false;
        };
        let Some(input) = &mut ui.input else {
            return false;
        };
        input.on_window_event(window, event, &mut self.clipboard, self.state.capture.is_some()).consumed
    }
    /// Draws using input collected from a real window. The menu is laid out in `area`; what dims the room behind it
    /// covers the whole window, also where `area` is only part of it.
    pub fn frame(&mut self, window: &Window, area: Area, now: Instant) -> Frame {
        if !self.shown() {
            return empty_frame();
        }
        let ui = ensure_ui(&mut self.ui, &mut self.kept_data);
        let input = ui.input.get_or_insert_with(|| Input::new(&ui.context, window));
        let (raw, modifiers) = (input.take(window), input.modifiers());
        let surface = window.inner_size();
        let surface = vec2(surface.width as f32, surface.height as f32);
        let (mut frame, output) = self.draw(raw, area, surface, now, window.scale_factor() as f32, modifiers);
        if let Some(ui) = &mut self.ui
            && let Some(input) = &mut ui.input
        {
            input.finish(window, output, &mut self.clipboard);
        }
        // The notice becomes a toast, which the next frame draws: this one chose its repaint before it existed.
        if let Some(notice) = self.clipboard.take_notice() {
            self.reply(Reply::Notice(notice));
            frame.repaint = Repaint::Now;
        }
        frame
    }
    /// Draws with no input and no window: what the debug tools draw, and what an open menu costs when nothing happens.
    pub fn run_idle(&mut self, area: Area, now: Instant) -> Frame {
        self.run(egui::RawInput::default(), area, now)
    }
    /// Draws with caller-supplied input, without a window: the surface then ends where `area` does.
    pub fn run(&mut self, mut input: egui::RawInput, area: Area, now: Instant) -> Frame {
        // Input made by hand has no clock, and egui's animations (a scroll bar fading in) need one to finish.
        let epoch = *self.run_epoch.get_or_insert(now);
        input.time.get_or_insert(now.saturating_duration_since(epoch).as_secs_f64());
        let surface = vec2(area.x + area.width, area.y + area.height);
        self.draw(input, area, surface, now, 1.0, egui::Modifiers::NONE).0
    }
    /// Drains requests for the host in their original order.
    pub fn take_requests(&mut self) -> std::vec::Drain<'_, Request> {
        self.requests.drain(..)
    }
    /// Applies a host reply to the current session.
    pub fn reply(&mut self, reply: Reply) {
        let picked = matches!(reply, Reply::Picked(..));
        let had_dialog = self.state.dialog.is_some();
        self.state.reply(reply, &mut self.requests);
        // The answer of a file picker is not a click, so the control that asked for the file stands in for it.
        if picked {
            let origin = self.picker_source.take();
            if !had_dialog
                && let Some(dialog) = &mut self.state.dialog
                && dialog.anchor.is_none()
            {
                dialog.anchor = origin;
            }
        }
    }
    /// Whether the menu has closed and its slide has finished.
    pub fn dormant(&self) -> bool {
        !self.shown()
    }
    /// For a host whose renderer was replaced: drops the egui context, so the next frame uploads every texture again.
    /// The menu stays open where it is. Discard the texture changes of frames drawn before this call.
    pub fn forget_textures(&mut self) {
        if let Some(ui) = self.ui.take() {
            self.kept_data = Some(ui.context.data(|data| data.clone()));
        }
    }
    /// Drops the egui context and window input; the clipboard remains available to other applications.
    pub fn release(&mut self) {
        self.kept_data = self.ui.take().map(|ui| ui.context.data(|data| data.clone()));
        self.tweens = Tweens::default();
        self.state = State::new();
        self.visible = false;
        self.slide_start = None;
        self.last_time = None;
        self.peek_mix = 0.0;
    }
    /// Draws a frame and returns platform output for the window adapter.
    fn draw(
        &mut self,
        mut input: egui::RawInput,
        area: Area,
        surface: egui::Vec2,
        now: Instant,
        native_scale: f32,
        modifiers: egui::Modifiers,
    ) -> (Frame, egui::PlatformOutput) {
        if !self.shown() {
            return (empty_frame(), egui::PlatformOutput::default());
        }
        let value = |key| self.state.values.get(key).and_then(|v| v.as_ref());
        let reduced = value("interface.menu_motion").and_then(toml::Value::as_str) == Some("reduced");
        let timing = if reduced { tokens::PEEK } else { tokens::PANEL_SLIDE };
        let start = *self.slide_start.get_or_insert(now);
        let elapsed = now.saturating_duration_since(start);
        let sliding = elapsed < Duration::from_millis(u64::from(timing.ms));
        let progress =
            motion::cubic_bezier(timing.ease, (elapsed.as_secs_f32() * 1000.0 / timing.ms as f32).clamp(0.0, 1.0));
        let visibility = if self.visible { progress } else { 1.0 - progress };
        if !self.visible && !sliding {
            self.slide_start = None;
        }
        let peek_target = if self.state.peek { 1.0 } else { 0.0 };
        let peek_step = self.last_time.map_or(0.0, |last| now.saturating_duration_since(last).as_secs_f32() * 1000.0)
            / tokens::PEEK.ms as f32;
        self.peek_mix = if self.peek_mix < peek_target {
            (self.peek_mix + peek_step).min(peek_target)
        } else {
            (self.peek_mix - peek_step).max(peek_target)
        };
        let peek_fade = 1.0 - (1.0 - tokens::PEEK_OPACITY) * motion::cubic_bezier(tokens::PEEK.ease, self.peek_mix);
        self.last_time = Some(now);
        let text = value("interface.text_size").and_then(toml::Value::as_integer).unwrap_or(100) as f32 / 100.0;
        let theme = value("interface.menu_theme").and_then(toml::Value::as_str).unwrap_or("room");
        let dark = theme == "dark"
            || theme == "room"
                && self.state.playing.as_ref().is_some_and(|p| !(21600.0..64800.0).contains(&p.day_seconds));
        let dim =
            value("interface.menu_dim").and_then(toml::Value::as_integer).unwrap_or(35).clamp(0, 60) as f32 / 100.0;
        let style =
            Style { palette: if dark { &tokens::DARK } else { &tokens::LIGHT }, text, reduced_motion: reduced, now };
        let scale = area.scale();
        let logical = egui::Rect::from_min_size(
            pos2(area.x / scale, area.y / scale),
            vec2(area.width / scale, area.height / scale),
        );
        if sliding {
            // Clicks and keys wait for the end of the slide; where the pointer is does not.
            input.events.retain(|event| matches!(event, egui::Event::PointerMoved(_) | egui::Event::PointerGone));
        }
        let ui = ensure_ui(&mut self.ui, &mut self.kept_data);
        let panel_keys = PanelKeys::of(&self.state);
        panel_keys.publish(&ui.context);
        // The search key focuses the field; the character it types is not typed into it.
        if self.state.dialog.is_none()
            && !ui.context.text_edit_focused()
            && panel_keys::pressed_in(&input.events, panel_keys.search)
            && let Some(typed) = panel_keys.search.and_then(panel_keys::typed)
        {
            input.events.retain(
                |event| !matches!(event, egui::Event::Text(text) if text.eq_ignore_ascii_case(&typed.to_string())),
            );
        }
        let keep: Vec<egui::Rect> =
            ui.context.data(|data| data.get_temp(egui::Id::unique(capture::KEEP_ID))).unwrap_or_default();
        let bound = self.capture.take(&mut input.events, modifiers, self.state.capture, &keep);
        ui.context.set_zoom_factor(scale / native_scale);
        let window = egui::Rect::from_min_size(egui::Pos2::ZERO, surface / scale);
        // egui cuts what it draws at this rectangle. The panel slides through the whole window; at rest the menu and what
        // egui places by itself, such as the text of a hover, stay in the area.
        input.screen_rect = Some(if sliding { window } else { logical });
        ui.view.events(&mut self.state, &mut self.tweens, now, reduced);
        let mut actions: Vec<Action> = bound.map(Action::Bind).into_iter().collect();
        let mut src = None;
        let mut close = false;
        let output = ui.context.run_ui(input, |root| {
            let context = root.ctx();
            let keyboard = !context.text_edit_focused();
            context.input(|i| {
                if self.state.busy.is_none()
                    && (panel_keys::pressed(i, panel_keys.back)
                        && (keyboard || panel_keys.back.is_some_and(panel_keys::typing_safe))
                        || keyboard && i.key_pressed(egui::Key::Backspace))
                {
                    if self.state.dialog.is_some() {
                        actions.push(Action::DialogClose);
                    } else if self.state.sheet {
                        actions.push(Action::Sheet);
                    } else if self.state.shelf.is_some() {
                        actions.push(Action::ShelfClose);
                    } else {
                        actions.push(Action::Close);
                    }
                }
                if keyboard && self.state.dialog.is_none() {
                    for (key, tab) in
                        [(egui::Key::Num1, Tab::Settings), (egui::Key::Num2, Tab::Saves), (egui::Key::Num3, Tab::Mods)]
                    {
                        if i.key_pressed(key) {
                            actions.push(Action::Tab(tab));
                        }
                    }
                    if i.modifiers.ctrl && i.key_pressed(egui::Key::Tab) {
                        let index = match self.state.tab {
                            Tab::Settings => 0,
                            Tab::Saves => 1,
                            Tab::Mods => 2,
                        };
                        let next = (index + if i.modifiers.shift { 2 } else { 1 }) % 3;
                        actions.push(Action::Tab([Tab::Settings, Tab::Saves, Tab::Mods][next]));
                    }
                }
            });
            let scrim = dim * visibility * peek_fade;
            let mut painter = context.layer_painter(egui::LayerId::background());
            // The layer is clipped to the area the menu is laid out in until told otherwise.
            painter.set_clip_rect(window);
            painter.rect_filled(window, 0.0, style.palette.scrim.gamma_multiply(scrim));
            let panel_opacity = if reduced { visibility * peek_fade } else { peek_fade };
            let offset = if reduced {
                0.0
            } else {
                // From outside the window, also where the area begins inside it.
                let from =
                    tokens::PANEL_SLIDE_FROM_X * (logical.width() - 2.0 * tokens::PANEL_INSET_X) - logical.left();
                from * (1.0 - visibility)
            };
            ui.view.show(
                context,
                &mut self.state,
                Draw {
                    style: &style,
                    tweens: &mut self.tweens,
                    area: logical,
                    offset,
                    opacity: panel_opacity,
                    interactive: self.visible && !sliding,
                    actions: &mut actions,
                    src: &mut src,
                },
            );
        });
        // What the actions changed is drawn by the next frame, and so is what egui itself still has to settle (the
        // click it just saw, a scroll that eases out, the caret of a field).
        let acted = !actions.is_empty();
        let egui_delay = output.viewport_output.get(&egui::ViewportId::ROOT).map(|viewport| viewport.repaint_delay);
        for action in actions {
            if matches!(action, Action::Close | Action::MenuKey) {
                close = true;
            }
            let had_dialog = self.state.dialog.is_some();
            let asked = self.requests.len();
            model::reduce(&mut self.state, action, &mut self.requests);
            if src.is_some() && self.requests[asked..].iter().any(|request| matches!(request, Request::PickFile(_))) {
                self.picker_source = src;
            }
            if !had_dialog
                && let Some(dialog) = &mut self.state.dialog
                && dialog.anchor.is_none()
            {
                dialog.anchor = src;
            }
            for event in &mut self.state.events {
                if let model::Event::Queued { from } = event
                    && from.is_none()
                {
                    *from = src;
                }
            }
        }
        ui.view.events(&mut self.state, &mut self.tweens, now, reduced);
        let peeking = (if self.state.peek { 1.0 } else { 0.0 } - self.peek_mix).abs() > f32::EPSILON;
        let egui_wait = egui_delay.filter(|delay| *delay < IDLE_DELAY);
        let repaint = if close
            || sliding
            || peeking
            || acted
            || egui_wait.is_some_and(|delay| delay.is_zero())
            || self.tweens.running(now)
            || ui.view.running()
        {
            Repaint::Now
        } else {
            let own = ui.view.deadline().map(|end| end.saturating_duration_since(now));
            match (own, egui_wait) {
                (Some(a), Some(b)) => Repaint::After(a.min(b)),
                (Some(wait), None) | (None, Some(wait)) => Repaint::After(wait),
                (None, None) => Repaint::Idle,
            }
        };
        let pixels_per_point = output.pixels_per_point;
        if let Some(texts) = &mut self.texts {
            texts.clear();
            collect_text(output.shapes.iter().map(|clipped| &clipped.shape), texts);
        }
        let primitives = ui.context.tessellate(output.shapes, pixels_per_point);
        if close {
            self.close();
        }
        (Frame { primitives, textures: output.textures_delta, pixels_per_point, repaint }, output.platform_output)
    }
}

/// The smallest scale a menu is laid out at, so an empty area never divides by zero. Source: the same bound the menu
/// draws with.
const MIN_SCALE: f32 = 0.001;

/// The size the menu is designed for, in points: a panel laid out for 640 by 480 grows with the window by one scale.
const DESIGN_SIZE: [f32; 2] = [640.0, 480.0];

impl Area {
    /// Physical pixels per point of the menu's layout: the window's pixels divided by the design size, by the smaller
    /// of the two ratios.
    pub fn scale(&self) -> f32 {
        (self.height / DESIGN_SIZE[1]).min(self.width / DESIGN_SIZE[0]).max(MIN_SCALE)
    }
}

/// One row of text the last frame drew, in menu points.
#[derive(Debug, Clone, PartialEq)]
pub struct TextRun {
    /// The characters of the row.
    pub text: String,
    /// Left edge of the first character.
    pub left: f32,
    /// Top of the row's box.
    pub top: f32,
    /// Height of the row's box.
    pub height: f32,
    /// The line the letters stand on: where a descender hangs below and a capital stops.
    pub baseline: f32,
    /// The font's height, which is what the text size setting scales.
    pub font_height: f32,
}

/// Appends the rows of every text shape in `shapes`, looking inside shape groups.
fn collect_text<'a>(shapes: impl Iterator<Item = &'a egui::Shape>, into: &mut Vec<TextRun>) {
    for shape in shapes {
        match shape {
            egui::Shape::Vec(inner) => collect_text(inner.iter(), into),
            egui::Shape::Text(text) => {
                for placed in &text.galley.rows {
                    let Some(first) = placed.row.glyphs.first() else { continue };
                    into.push(TextRun {
                        text: placed.row.glyphs.iter().map(|glyph| glyph.chr).collect(),
                        left: text.pos.x + placed.pos.x + first.pos.x,
                        top: text.pos.y + placed.pos.y,
                        height: placed.row.size.y,
                        // A glyph's position is its baseline, relative to the row.
                        baseline: text.pos.y + placed.pos.y + first.pos.y,
                        font_height: first.font_height,
                    });
                }
            }
            _ => {}
        }
    }
}

/// A widget the last frame laid out.
#[derive(Debug, Clone, PartialEq)]
pub struct WidgetInfo {
    /// The layer the widget is in, by its draw order, from the back: `Background`, `Middle`, `Foreground`, `Tooltip`,
    /// `Debug`. A layer above another takes the pointer from it where they overlap.
    pub order: String,
    /// The widget's rectangle in points: left, top, right, bottom.
    pub rect: [f32; 4],
    /// The part of the rectangle that takes the pointer, after clipping.
    pub interact_rect: [f32; 4],
    /// Whether a press on it is a click of its own.
    pub click: bool,
    /// Whether a press on it starts a drag.
    pub drag: bool,
}

/// What lies under a point.
#[derive(Debug, Clone, PartialEq)]
pub struct HitTest {
    /// The order of the layer that is topmost at the point; `None` where the menu has no layer.
    pub top_layer: Option<String>,
    /// The widgets whose interactive rectangle holds the point, topmost layer first. Only those that sense a click or a
    /// drag take a press.
    pub widgets: Vec<WidgetInfo>,
}

/// What the pointer does in [`Menu::run_pointer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerEvent {
    /// The pointer moves to the position.
    Move,
    /// The primary button goes down at the position.
    Press,
    /// The primary button comes up at the position.
    Release,
}

fn rect_of(rect: egui::Rect) -> [f32; 4] {
    [rect.min.x, rect.min.y, rect.max.x, rect.max.y]
}

impl Menu {
    /// Starts or stops keeping the text rows of every frame; [`Menu::texts`] holds the last frame's. Off by default,
    /// when a frame costs nothing extra.
    pub fn record_text(&mut self, on: bool) {
        self.texts = on.then(Vec::new);
    }

    /// The rows of text the last frame drew, in menu points; empty unless [`Menu::record_text`] is on.
    pub fn texts(&self) -> &[TextRun] {
        self.texts.as_deref().unwrap_or_default()
    }

    /// Every widget the last frame laid out, the topmost layer first; empty when the menu has not drawn.
    pub fn widgets(&self) -> Vec<WidgetInfo> {
        let Some(ui) = &self.ui else { return Vec::new() };
        let context = &ui.context;
        // The layers of the areas, from the back to the front.
        let stacked: Vec<egui::LayerId> = context.memory(|memory| memory.layer_ids().collect());
        context.viewport(|viewport| {
            let widgets = &viewport.prev_pass.widgets;
            let mut layers = stacked.clone();
            for layer in viewport.prev_pass.layers.keys() {
                if !layers.contains(layer) {
                    layers.push(*layer);
                }
            }
            // By order first, and among the layers of one order as the areas stack; reversed below to put the top first.
            layers.sort_by_key(|layer| (layer.order, stacked.iter().position(|known| known == layer)));
            layers
                .iter()
                .rev()
                .flat_map(|layer| {
                    widgets.get_layer(*layer).map(|widget| WidgetInfo {
                        order: format!("{:?}", widget.layer_id.order),
                        rect: rect_of(widget.rect),
                        interact_rect: rect_of(widget.interact_rect),
                        click: widget.sense.senses_click(),
                        drag: widget.sense.senses_drag(),
                    })
                })
                .collect()
        })
    }

    /// Draws one frame with the pointer at `at`, in the physical pixels of `area` (the pixels of a captured frame), doing
    /// `event`. A press moves the pointer first, as a real pointer does.
    pub fn run_pointer(&mut self, event: PointerEvent, at: [f32; 2], area: Area, now: Instant) -> Frame {
        let scale = area.scale();
        let pos = egui::pos2(at[0] / scale, at[1] / scale);
        let mut events = vec![egui::Event::PointerMoved(pos)];
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        match event {
            PointerEvent::Move => {}
            PointerEvent::Press => events.push(button(true)),
            PointerEvent::Release => events.push(button(false)),
        }
        self.run(egui::RawInput { events, ..Default::default() }, area, now)
    }

    /// What lies under `point` (in points, see [`Area::scale`]) in the last frame.
    pub fn hit_test(&self, point: [f32; 2]) -> HitTest {
        let at = egui::pos2(point[0], point[1]);
        let top_layer =
            self.ui.as_ref().and_then(|ui| ui.context.layer_id_at(at)).map(|layer| format!("{:?}", layer.order));
        let widgets = self
            .widgets()
            .into_iter()
            .filter(|widget| {
                let [left, top, right, bottom] = widget.interact_rect;
                (left..=right).contains(&at.x) && (top..=bottom).contains(&at.y)
            })
            .collect();
        HitTest { top_layer, widgets }
    }
}

/// The egui context of the open menu, made with the menu fonts and the data of the one released last when it is not
/// there yet.
fn ensure_ui<'a>(ui: &'a mut Option<Ui>, kept: &mut Option<egui::util::IdTypeMap>) -> &'a mut Ui {
    ui.get_or_insert_with(|| {
        let context = egui::Context::default();
        context.set_fonts(fonts::definitions());
        if let Some(data) = kept.take() {
            context.data_mut(|slot| *slot = data);
        }
        Ui { context, input: None, view: FrameView::default() }
    })
}

/// A repaint delay of egui that long means it wants none: an idle menu draws nothing.
const IDLE_DELAY: Duration = Duration::from_secs(3600);

/// Empty output for a menu that has not been opened.
fn empty_frame() -> Frame {
    Frame {
        primitives: Vec::new(),
        textures: egui::TexturesDelta::default(),
        pixels_per_point: 1.0,
        repaint: Repaint::Idle,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host;
    use egui::{Event, Key, Modifiers, PointerButton, RawInput};

    fn open_menu() -> Menu {
        let mut menu = Menu::new();
        menu.open(snapshot());
        menu
    }

    fn snapshot() -> host::Snapshot {
        host::Snapshot {
            wallpaper: openosaka_config::Settings::default(),
            wallpaper_own: Vec::new(),
            ops: Vec::new(),
            mods_at_start: None,
            running: openosaka_config::Settings::default(),
            settings: openosaka_config::Settings::default(),
            forced: Vec::new(),
            platform: host::Platform::X11,
            build: host::Build { sound: true, mods: true, wallpaper: false },
            save: Default::default(),
            playing: None,
            catalogue: Vec::new(),
        }
    }

    struct Player {
        menu: Menu,
        at: Instant,
    }

    impl Player {
        fn new() -> Self {
            let mut player = Self { menu: open_menu(), at: Instant::now() };
            player.frames(Vec::new());
            player
        }
        /// One frame with `events`, and a second to let what the first asked for settle.
        fn frames(&mut self, events: Vec<Event>) {
            for events in [events, Vec::new()] {
                self.at += Duration::from_millis(1000);
                let area = Area { x: 0.0, y: 0.0, width: 800.0, height: 600.0 };
                let mut frame = self.menu.run(RawInput { events, ..Default::default() }, area, self.at);
                frame.textures.clear();
            }
        }
        fn press(&mut self, key: Key) {
            self.frames(vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]);
        }
        fn focused(&self) -> Option<egui::Id> {
            self.menu.ui.as_ref().and_then(|ui| ui.context.memory(|memory| memory.focused()))
        }
    }

    #[test]
    fn the_pending_sheet_does_not_block_clicks_on_the_badge() {
        let mut player = Player::new();
        player.menu.goto(Page::Sheet);
        player.frames(Vec::new());
        player.menu.take_requests().for_each(drop);
        let pos = egui::pos2(41.5, 49.5);
        let area = Area { x: 0.0, y: 0.0, width: 800.0, height: 600.0 };
        for pressed in [true, false] {
            player.at += Duration::from_millis(16);
            let events = vec![
                Event::PointerMoved(pos),
                Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE },
            ];
            let mut frame = player.menu.run(RawInput { events, ..Default::default() }, area, player.at);
            frame.textures.clear();
        }
        assert!(player.menu.state.sheet, "the click did not close the sheet");
        assert!(player.menu.take_requests().any(|request| request == Request::Cue(host::Cue::BadgeSpin(1))));
    }

    /// Tabs until a press of Right moves the focus: the focus was on a row, and is now on the right page.
    fn tab_to_a_row_and_enter(player: &mut Player) -> Option<egui::Id> {
        for _ in 0..80 {
            player.press(Key::Tab);
            let before = player.focused();
            player.press(Key::ArrowRight);
            if player.focused().is_some() && player.focused() != before {
                return player.focused();
            }
        }
        None
    }

    #[test]
    fn right_enters_the_detail_page_and_left_comes_back_to_the_selected_row() {
        let mut player = Player::new();
        // A setting whose page has plain buttons and no group of options, so that Left is not an option step.
        player.menu.goto(Page::Setting("graphics.render_scale"));
        player.frames(Vec::new());
        let detail = tab_to_a_row_and_enter(&mut player).expect("Right on a row focuses the right page");
        player.press(Key::ArrowDown);
        assert_eq!(player.menu.state.selected_setting, "graphics.render_scale", "Down on a control selects nothing");
        assert_eq!(player.focused(), Some(detail), "and does not move the focus");
        player.press(Key::ArrowLeft);
        assert_ne!(player.focused(), Some(detail), "Left leaves the right page");
        player.press(Key::ArrowDown);
        assert_ne!(player.menu.state.selected_setting, "graphics.render_scale", "the focus is on a row again");
    }

    #[test]
    fn left_and_right_choose_the_neighbouring_option() {
        let mut player = Player::new();
        player.menu.goto(Page::Setting("display.resolution"));
        player.frames(Vec::new());
        tab_to_a_row_and_enter(&mut player).expect("Right on a row focuses the chosen option");
        player.menu.take_requests().for_each(drop);
        player.press(Key::ArrowRight);
        let writes: Vec<_> =
            player.menu.take_requests().filter(|request| matches!(request, Request::Write(_))).collect();
        assert_eq!(writes.len(), 1, "one choice written: {writes:?}");
        let chosen = player.menu.state.values.get("display.resolution").cloned();
        player.press(Key::ArrowLeft);
        assert_ne!(player.menu.state.values.get("display.resolution").cloned(), chosen, "Left steps back");
    }

    #[test]
    fn a_waiting_binding_takes_the_next_key_and_the_next_press() {
        let mut player = Player::new();
        player.menu.goto(Page::Setting("controls.menu_key"));
        model::reduce(&mut player.menu.state, Action::Capture("controls.menu_key"), &mut Vec::new());
        player.frames(Vec::new());
        player.press(Key::F7);
        let written = player
            .menu
            .take_requests()
            .find_map(|request| match request {
                Request::Write(pairs) => Some(pairs),
                _ => None,
            })
            .expect("the key was written");
        assert_eq!(written, vec![("controls.menu_key", Some("F7".to_owned()))]);
        assert!(player.menu.state.capture.is_none());
        model::reduce(&mut player.menu.state, Action::Capture("controls.menu_key"), &mut Vec::new());
        player.frames(Vec::new());
        let pos = egui::pos2(500.0, 400.0);
        player.frames(vec![
            Event::PointerMoved(pos),
            Event::PointerButton { pos, button: PointerButton::Middle, pressed: true, modifiers: Modifiers::NONE },
        ]);
        let written = player.menu.take_requests().any(|request| {
            matches!(&request, Request::Write(pairs) if pairs == &vec![("controls.menu_key", Some("mouse:middle".to_owned()))])
        });
        assert!(written, "a click outside the key cap binds the button");
    }

    #[test]
    fn a_press_on_a_capture_link_is_the_link_and_not_the_answer() {
        let mut player = Player::new();
        player.menu.goto(Page::Setting("controls.menu_key"));
        model::reduce(&mut player.menu.state, Action::Capture("controls.menu_key"), &mut Vec::new());
        player.frames(Vec::new());
        let keep: Vec<egui::Rect> = player
            .menu
            .ui
            .as_ref()
            .and_then(|ui| ui.context.data(|data| data.get_temp(egui::Id::unique(capture::KEEP_ID))))
            .expect("the capture's links are kept");
        // `Cancel` is the last link. The area is zoomed over the window, and the pointer's points are the menu's.
        let cancel = keep.last().expect("a link").center();
        let button = |pressed| Event::PointerButton {
            pos: cancel,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        player.frames(vec![Event::PointerMoved(cancel)]);
        // A click is a press and a release less than a second apart: both in one frame.
        player.frames(vec![button(true), button(false)]);
        assert!(player.menu.state.capture.is_none(), "Cancel ends the capture");
        assert!(player.menu.take_requests().all(|request| !matches!(request, Request::Write(_))), "and binds nothing");
    }

    #[test]
    fn the_key_cap_waiting_for_a_button_takes_a_press_on_itself() {
        let mut player = Player::new();
        player.menu.goto(Page::Setting("controls.menu_key"));
        model::reduce(&mut player.menu.state, Action::Capture("controls.menu_key"), &mut Vec::new());
        player.frames(Vec::new());
        let keep: Vec<egui::Rect> = player
            .menu
            .ui
            .as_ref()
            .and_then(|ui| ui.context.data(|data| data.get_temp(egui::Id::unique(capture::KEEP_ID))))
            .expect("the capture's links are kept");
        // The key cap ends where the first link begins; the pointer rests on it after the click that began the capture.
        let on_cap = egui::pos2(keep[0].left() - 20.0, keep[0].center().y);
        let press = |button| Event::PointerButton { pos: on_cap, button, pressed: true, modifiers: Modifiers::NONE };
        player.frames(vec![Event::PointerMoved(on_cap), press(PointerButton::Middle)]);
        let written = player.menu.take_requests().any(|request| {
            matches!(&request, Request::Write(pairs) if pairs == &vec![("controls.menu_key", Some("mouse:middle".to_owned()))])
        });
        assert!(written, "the press on the key cap is the binding");
    }

    #[test]
    fn a_jump_to_a_group_keeps_the_group_highlighted_while_the_list_settles() {
        use crate::catalog::Group;
        // The last group cannot bring its header to the top of the list: the header on top is an earlier one.
        for group in [Group::Picture, Group::Sound, Group::Advanced] {
            let mut player = Player::new();
            model::reduce(&mut player.menu.state, Action::Tab(Tab::Settings), &mut Vec::new());
            player.frames(Vec::new());
            model::reduce(&mut player.menu.state, Action::View(model::SettingsView::Group(group)), &mut Vec::new());
            for _ in 0..6 {
                player.frames(Vec::new());
            }
            assert_eq!(player.menu.state.group, Some(group), "after a jump to {group:?}");
        }
    }

    /// Closes the menu as the player does, lets the slide finish and releases the egui context as the host does.
    fn close_and_release(player: &mut Player) {
        player.menu.close();
        player.frames(Vec::new());
        assert!(player.menu.dormant(), "the slide is over");
        player.menu.release();
        assert!(player.menu.ui.is_none());
    }

    #[test]
    fn the_menu_opens_where_it_was_closed_with_the_egui_data_it_had() {
        use crate::catalog::Group;
        let mut player = Player::new();
        let reduce = |player: &mut Player, action| model::reduce(&mut player.menu.state, action, &mut Vec::new());
        reduce(&mut player, Action::View(model::SettingsView::Group(Group::Sound)));
        player.menu.state.settings_search = "vol".into();
        player.frames(Vec::new());
        let chosen = player.menu.state.selected_setting;
        reduce(&mut player, Action::Tab(Tab::Mods));
        player.menu.state.mods_search = "tint".into();
        player.frames(Vec::new());
        let marker = egui::Id::NULL.with("marker");
        player.menu.ui.as_ref().expect("the menu is drawn").context.data_mut(|data| data.insert_temp(marker, 7_u32));
        close_and_release(&mut player);

        player.menu.open(snapshot());
        assert_eq!(player.menu.state.tab, Tab::Mods);
        assert_eq!(player.menu.state.group, Some(Group::Sound));
        assert_eq!(player.menu.state.selected_setting, chosen);
        assert_eq!(
            (player.menu.state.settings_search.as_str(), player.menu.state.mods_search.as_str()),
            ("vol", "tint")
        );
        assert!(
            player.menu.take_requests().any(|request| matches!(request, Request::Mods(host::ModsRequest::List))),
            "the Mods tab is shown, so its list is asked for again"
        );
        player.frames(Vec::new());
        let kept = player.menu.ui.as_ref().expect("drawn again").context.data(|data| data.get_temp::<u32>(marker));
        assert_eq!(kept, Some(7), "the scroll offsets and text cursors of the released context come back");
    }

    #[test]
    fn a_menu_told_its_textures_are_gone_uploads_them_all_again_on_the_page_it_was_on() {
        let mut player = Player::new();
        player.menu.goto(Page::Settings);
        player.frames(Vec::new());
        let picture = host::StickerImage { key: "chair".into(), size: [1, 1], rgba: vec![255; 4] };
        player.menu.reply(Reply::Stickers(vec![picture]));
        player.frames(Vec::new());
        let tab = player.menu.state.tab;

        let area = Area { x: 0.0, y: 0.0, width: 800.0, height: 600.0 };
        let mut settled = player.menu.run_idle(area, player.at);
        assert!(settled.textures.set.is_empty(), "a settled menu uploads nothing");
        settled.textures.clear();

        player.menu.forget_textures();
        let mut redrawn = player.menu.run_idle(area, player.at);
        let whole = redrawn.textures.set.values().flatten().filter(|delta| delta.pos.is_none()).count();
        assert!(whole >= 1, "the font atlas is uploaded whole");
        assert_eq!(player.menu.state.tab, tab);
        redrawn.textures.clear();
    }

    /// The pictures asked for since the last call, as `(keys, shipped)`.
    fn sticker_requests(menu: &mut Menu) -> Vec<(Vec<String>, bool)> {
        menu.take_requests()
            .filter_map(|request| match request {
                Request::Stickers { keys, shipped } => Some((keys, shipped)),
                _ => None,
            })
            .collect()
    }

    /// A menu on the shelf of a save that owns the items `keys`.
    fn shelf_of(keys: &[String]) -> Player {
        let mut player = Player::new();
        let mut shown = snapshot();
        shown.catalogue = keys
            .iter()
            .map(|key| host::CatalogueItem {
                label: None,
                key: key.clone(),
                class: host::ItemClass::Accessory,
                price: 100,
            })
            .collect();
        shown.playing = Some(host::Playing {
            balance: 0,
            completion: 0.0,
            cleared: false,
            day_seconds: 0.0,
            owned: host::Owned { items: keys.to_vec(), kept: Vec::new() },
        });
        player.menu.open(shown);
        player.menu.goto(Page::Shelf);
        player.frames(Vec::new());
        player.frames(Vec::new());
        player
    }

    fn picture(key: &str) -> host::StickerImage {
        host::StickerImage { key: key.into(), size: [1, 1], rgba: vec![255; 4] }
    }

    #[test]
    fn a_long_shelf_asks_only_for_the_pictures_in_view() {
        let keys: Vec<String> = (0..90).map(|index| format!("item{index:02}")).collect();
        let mut player = shelf_of(&keys);
        let asked: Vec<String> = sticker_requests(&mut player.menu).into_iter().flat_map(|(asked, _)| asked).collect();
        assert!(asked.contains(&keys[0]) && !asked.contains(&keys[89]), "{asked:?}");
        assert!(asked.len() < keys.len() / 2, "{} of {}", asked.len(), keys.len());
    }

    #[test]
    fn turning_the_shipped_pictures_off_or_on_asks_for_every_picture_again() {
        let keys = ["akazukinCap", "bodyBlade"].map(String::from);
        let mut player = shelf_of(&keys);
        assert_eq!(sticker_requests(&mut player.menu), [(keys.to_vec(), true)]);
        player.menu.reply(Reply::Stickers(vec![picture("akazukinCap"), picture("bodyBlade")]));
        player.frames(Vec::new());
        for shipped in [false, true] {
            player.menu.state.values.insert("interface.item_stickers", Some(shipped.into()));
            player.frames(Vec::new());
            assert_eq!(sticker_requests(&mut player.menu), [(keys.to_vec(), shipped)]);
        }
    }

    #[test]
    fn the_shelf_asks_once_for_the_pictures_it_draws_and_not_again_for_one_that_does_not_exist() {
        let keys = ["akazukinCap", "bodyBlade", "chair"].map(String::from);
        let mut player = shelf_of(&keys);
        assert_eq!(sticker_requests(&mut player.menu), [(keys.to_vec(), true)]);

        // Two of the three have a picture; the third never comes and is not asked for again.
        player.menu.reply(Reply::Stickers(vec![picture("akazukinCap"), picture("bodyBlade")]));
        player.frames(Vec::new());
        player.frames(Vec::new());
        assert!(sticker_requests(&mut player.menu).is_empty(), "every item is known now, with or without a picture");
    }

    #[test]
    fn the_bubble_after_a_file_picker_points_at_the_control_that_asked_for_the_file() {
        let mut player = Player::new();
        player.menu.goto(Page::Mods);
        player.menu.reply(Reply::Mods(Some(host::ModsView { mods: Vec::new(), conflicts: Vec::new() })));
        player.frames(Vec::new());
        player.menu.take_requests().for_each(drop);
        // "Add a mod…", at the foot of the list.
        let area = Area { x: 0.0, y: 0.0, width: 800.0, height: 600.0 };
        let pos = egui::pos2(88.0, 398.0);
        // The pointer arrives a frame before it presses, as a hand's does.
        for events in [
            vec![Event::PointerMoved(pos)],
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
            ],
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                },
            ],
        ] {
            player.at += Duration::from_millis(16);
            let mut frame = player.menu.run(RawInput { events, ..Default::default() }, area, player.at);
            frame.textures.clear();
        }
        assert!(
            player.menu.take_requests().any(|request| request == Request::PickFile(host::FilePurpose::AddMod)),
            "the click did not ask for a file"
        );
        player.menu.reply(Reply::Picked(host::FilePurpose::AddMod, Some("/a/b.zip".into())));
        let dialog = player.menu.state.dialog.as_ref().expect("the file opens a confirmation");
        assert!(dialog.anchor.is_some(), "the bubble has no control to point at");
        assert!(player.menu.picker_source.is_none(), "the answer used the control up");

        // A later bubble that no picker opened has none to borrow.
        player.menu.state.dialog = None;
        player.menu.reply(Reply::Picked(host::FilePurpose::AddMod, Some("/a/c.zip".into())));
        assert!(player.menu.state.dialog.as_ref().is_some_and(|dialog| dialog.anchor.is_none()));
    }

    #[test]
    fn the_bubble_follows_its_control_when_the_window_changes_size() {
        let mut menu = open_menu();
        let mut now = Instant::now();
        // Two frames, then where the control of the open bubble and the bubble are.
        let mut at = |menu: &mut Menu, width: f32, height: f32, events: Vec<Event>| {
            for events in [events, Vec::new()] {
                now += Duration::from_millis(1000);
                let area = Area { x: 0.0, y: 0.0, width, height };
                menu.run(RawInput { events, ..Default::default() }, area, now).textures.clear();
            }
            let control = menu.state.dialog.as_ref()?.anchor?;
            let context = &menu.ui.as_ref()?.context;
            let control = context.read_response(control)?.rect;
            let bubble = context.memory(|memory| memory.area_rect(egui::Id::unique("menu-dialog")))?;
            Some((control, bubble))
        };
        at(&mut menu, 1280.0, 960.0, Vec::new());
        menu.record_text(true);
        at(&mut menu, 1280.0, 960.0, Vec::new());
        let quit = menu.texts().iter().find(|run| run.text == "Quit").expect("the foot has Quit").clone();
        let pos = egui::pos2(quit.left + 4.0, quit.top + quit.height / 2.0);
        let button =
            |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        for events in [vec![Event::PointerMoved(pos)], vec![button(true), button(false)]] {
            at(&mut menu, 1280.0, 960.0, events);
        }
        for (width, height) in [(1280.0, 960.0), (640.0, 960.0), (1600.0, 700.0), (700.0, 1500.0), (1280.0, 960.0)] {
            let (control, bubble) = at(&mut menu, width, height, Vec::new()).expect("Quit opened a bubble");
            let gap = control.top() - bubble.bottom();
            assert!((0.0..=30.0).contains(&gap), "{width} by {height}: {gap} between {bubble} and {control}");
            assert!(
                bubble.x_range().contains(control.center().x),
                "{width} by {height}: {bubble} is not over {control}"
            );
        }
    }

    /// The cursor the pointer at `at` (points of the 800 by 600 test area at 1.25) asks for on the page `page`.
    fn cursor_at(page: Page, at: egui::Pos2) -> egui::CursorIcon {
        let mut menu = open_menu();
        menu.goto(page);
        let area = Area { x: 0.0, y: 0.0, width: 800.0, height: 600.0 };
        let mut now = Instant::now();
        let mut icon = egui::CursorIcon::Default;
        for events in [Vec::new(), vec![Event::PointerMoved(at)], Vec::new(), Vec::new()] {
            now += Duration::from_millis(1000);
            let (mut frame, output) = menu.draw(
                RawInput { events, ..Default::default() },
                area,
                vec2(area.width, area.height),
                now,
                1.0,
                Modifiers::NONE,
            );
            frame.textures.clear();
            icon = output.cursor_icon;
        }
        icon
    }

    #[test]
    fn the_hand_is_for_controls_and_empty_space_keeps_the_arrow() {
        // The Mods tab, by its pill in the head: a control.
        assert_eq!(cursor_at(Page::Settings, egui::pos2(283.0, 47.0)), egui::CursorIcon::PointingHand);
        // Below the rows of the Saves list, which has none yet: nothing to click.
        assert_eq!(cursor_at(Page::Saves, egui::pos2(240.0, 320.0)), egui::CursorIcon::Default);
        // The empty part of a detail page.
        assert_eq!(cursor_at(Page::Setting("display.resolution"), egui::pos2(480.0, 380.0)), egui::CursorIcon::Default);
    }
}
