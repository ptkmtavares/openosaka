//! Menu chrome and foreground surfaces: the panel with its head and foot around the pages, the sheet, the speech
//! bubble, the toast, the flying ticket and the busy screen.
mod dialog;
mod foot;
mod head;
mod sheet;
mod toast;

pub(crate) use super::style::Style;
use super::{
    Ctx,
    badge::Badge,
    events::{self, Part},
    layout,
    shapes::Halftone,
    widgets,
};
use crate::{
    model::{self, Action, Event, State, Tab},
    motion::Tweens,
    tokens::{self, Face, TypeStyle},
};
use egui::{Color32, Id, LayerId, Order, Rect, Sense, Stroke, StrokeKind, Ui, epaint::text::LayoutJob, pos2, vec2};
use std::{collections::HashMap, sync::Arc, time::Instant};

/// The busy screen's text: 16 pixels, Rounded ExtraBold. Source: the menu design.
const BUSY: TypeStyle = TypeStyle { size: 16.0, face: Face::ExtraBold, line: 1.35, tracking: 0.0, upper: false };
/// The busy screen's veil: `rgba(11, 13, 19, .86)`. Source: the menu design.
const BUSY_VEIL: Color32 = Color32::from_rgba_premultiplied(9, 11, 16, 219);
/// The busy screen's text colour.
const BUSY_INK: Color32 = Color32::from_rgb(0xF6, 0xF1, 0xE7);

/// Width of the text caret (`caret-color` is `ink`, and a browser draws it 1 px wide).
const TEXT_CURSOR_W: f32 = 1.0;

/// Persistent drawing state for one open menu.
#[derive(Default)]
pub(crate) struct FrameView {
    badge: Badge,
    sticker_hover: Option<Id>,
    sticker_pointer: Option<egui::Pos2>,
    anchors: HashMap<Id, Rect>,
    toasts: toast::Toasts,
    dialog_seen: bool,
    sheet_seen: bool,
    peek_held: bool,
    halftone: Option<Halftone>,
    stickers: super::stickers::Stickers,
    reveal: bool,
    to_group: Option<crate::catalog::Group>,
    fly_from: Option<Rect>,
    /// The panel of the last frame, in points: the part of the window the menu covers with its own pixels.
    panel: Option<Rect>,
}

impl FrameView {
    /// Whether `pos` (in points) is over the panel of the last frame.
    pub(crate) fn over_panel(&self, pos: egui::Pos2) -> bool {
        self.panel.is_some_and(|panel| panel.contains(pos))
    }
    /// Tracks pointer entry independently of focus and animation frames.
    fn sticker_entered(&mut self, hover: Option<Id>, pointer: Option<egui::Pos2>, clicking: bool) -> bool {
        let moved = pointer.is_some() && pointer != self.sticker_pointer;
        let entered = moved && !clicking && hover.is_some() && hover != self.sticker_hover;
        self.sticker_pointer = pointer;
        self.sticker_hover = hover;
        entered
    }
}

/// Inputs for one frame of the chrome.
pub(crate) struct Draw<'a> {
    /// Theme and timing.
    pub(crate) style: &'a Style,
    /// Animations shared with the pages.
    pub(crate) tweens: &'a mut Tweens,
    /// Logical viewport.
    pub(crate) area: Rect,
    /// Horizontal slide.
    pub(crate) offset: f32,
    /// Panel opacity.
    pub(crate) opacity: f32,
    /// Whether the menu has finished opening and can take input.
    pub(crate) interactive: bool,
    /// Actions produced this frame.
    pub(crate) actions: &'a mut Vec<Action>,
    /// Last control that produced an action.
    pub(crate) src: &'a mut Option<Id>,
}

/// Lays `text` out at `ty` in `width`. The galley has no colour of its own: the painter gives one.
fn measure(egui: &egui::Context, style: &Style, text: &str, ty: &TypeStyle, width: f32) -> Arc<egui::Galley> {
    let mut job = LayoutJob::default();
    let text = if ty.upper { text.to_uppercase() } else { text.to_owned() };
    job.append(&text, 0.0, style.format(ty, Color32::PLACEHOLDER));
    job.wrap.max_width = width;
    egui.fonts_mut(|fonts| fonts.layout_job(job))
}

/// Allocates and paints a wrapped block of text at `ty`.
fn text(ui: &mut Ui, style: &Style, text: &str, ty: &TypeStyle, colour: Color32) {
    let galley = style.galley(ui, text, ty, colour, ui.available_width());
    let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
    ui.painter().galley(rect.min, galley, colour);
}

impl FrameView {
    /// Whether the badge toy needs more frames.
    pub(crate) fn running(&self) -> bool {
        self.badge.running()
    }
    /// Next timer deadline, independent of continuous animation.
    pub(crate) fn deadline(&self) -> Option<Instant> {
        self.toasts.deadline()
    }
    /// Translates reducer events to animation and display state.
    pub(crate) fn events(&mut self, state: &mut State, tweens: &mut Tweens, now: Instant, reduced: bool) {
        let mut mapped = Vec::new();
        for event in state.events.drain(..) {
            match event {
                Event::Spin => self.badge.tab_changed(now, reduced),
                Event::Stamp(key) => mapped.push(events::Event::Stamp(super::settings::stamp_id(&key))),
                Event::Applied(key) => mapped.push(events::Event::Applied(Id::unique(key))),
                Event::Queued { from } => {
                    self.fly_from = from.and_then(|id| self.anchors.get(&id).copied());
                    mapped.push(events::Event::Queued(Id::unique("ticket")));
                }
                Event::Toast { text, undo, tone } => {
                    let id = self.toasts.push(text, undo.map(|a| *a), tone, now);
                    mapped.push(events::Event::Toast(id));
                }
                Event::RowFlash(key) => mapped.push(events::Event::RowFlash(super::mods::row_id(&key))),
                Event::Reveal => self.reveal = true,
                Event::ScrollToGroup(group) => self.to_group = Some(group),
            }
        }
        events::start(tweens, &mapped, now, reduced);
        self.toasts.expire(now);
    }
    /// Draws the complete menu, collecting actions without mutating the model.
    pub(crate) fn show(&mut self, egui: &egui::Context, state: &mut State, draw: Draw<'_>) {
        let Draw { style, tweens, area, offset, opacity, interactive, actions, src } = draw;
        let p = style.palette;
        egui.all_styles_mut(|egui_style| {
            egui_style.visuals.override_text_color = Some(p.ink);
            egui_style.visuals.selection.bg_fill = p.gold.gamma_multiply(0.5);
            egui_style.visuals.selection.stroke = Stroke::new(1.0, p.ink);
            egui_style.visuals.window_fill = p.card;
            egui_style.visuals.window_stroke = Stroke::new(tokens::STROKE_CONTROL, p.rim);
            egui_style.visuals.popup_shadow = egui::Shadow::NONE;
            egui_style.interaction.selectable_labels = false;
        });
        super::cursor::begin(egui);
        super::nav::begin(egui);
        egui.all_styles_mut(|egui_style| egui_style.visuals.text_cursor.stroke = Stroke::new(TEXT_CURSOR_W, p.ink));
        let before_chrome = actions.len();
        let modal = state.dialog.is_some() || state.busy.is_some();
        if state.sheet && !self.sheet_seen && !style.reduced_motion {
            tweens.start(Id::unique("sheet-in"), tokens::SHEET_IN, style.now);
        }
        self.sheet_seen = state.sheet;
        if state.dialog.is_some() && !self.dialog_seen && !style.reduced_motion {
            tweens.start(Id::unique("bubble-in"), tokens::BUBBLE_IN, style.now);
        }
        let sheet_progress = tweens.value(Id::unique("sheet-in"), style.now).unwrap_or(1.0);
        let bubble_progress = tweens.value(Id::unique("bubble-in"), style.now).unwrap_or(1.0);
        if self.halftone.is_none() {
            self.halftone = Some(Halftone::new(egui));
        }
        self.stickers.sync(egui, &state.stickers);
        let panel = layout::panel(area.size()).translate(area.min.to_vec2() + vec2(offset, 0.0));
        self.panel = Some(panel);
        let [head, spread, foot] = layout::regions(panel);
        let pending = model::pending_items(state);
        let mut held = false;
        let label = match state.tab {
            Tab::Settings => "環境\n設定",
            Tab::Saves => "セーブ",
            Tab::Mods => "改造",
        };
        egui::Area::new(Id::unique("menu-frame")).fixed_pos(area.min).order(Order::Middle).fade_in(false).show(
            egui,
            |ui| {
                ui.set_min_size(area.size());
                ui.multiply_opacity(opacity);
                widgets::controls::thin_scrollbars(ui, style);
                widgets::panel_background(ui.painter(), style, panel);
                if let Some(pattern) = &self.halftone {
                    pattern.paint(ui.painter(), panel.shrink(tokens::STROKE_RIM), p.card);
                }
                super::shapes::fill(ui.painter(), spread, tokens::RADIUS_CARD, p.card);
                let search_key = crate::panel_keys::PanelKeys::current(ui.ctx()).search;
                let focus_search = state.dialog.is_none()
                    && !ui.ctx().text_edit_focused()
                    && ui.input(|input| crate::panel_keys::pressed(input, search_key));
                let mut ctx = Ctx {
                    state,
                    style,
                    tweens,
                    out: actions,
                    anchors: &mut self.anchors,
                    src,
                    reveal: self.reveal,
                    to_group: self.to_group,
                    focus_search,
                    now: style.now,
                    wallpaper: false,
                    nav: super::nav::Nav::default(),
                    stickers: &self.stickers,
                    wanted: Vec::new(),
                    gpus: false,
                    screens: false,
                    sound_devices: false,
                };
                held = head::show(ui, &mut ctx, head);
                if ctx.state.shelf.is_some() {
                    super::shelf::show(ui, &mut ctx, spread);
                } else {
                    match ctx.state.tab {
                        Tab::Settings => super::settings::show(ui, &mut ctx, spread),
                        Tab::Saves => super::saves::show(ui, &mut ctx, spread),
                        Tab::Mods => super::mods::show(ui, &mut ctx, spread),
                    }
                }
                super::nav::finish(ui, &mut ctx);
                if std::mem::take(&mut ctx.gpus) {
                    ctx.out.push(Action::NeedGpus);
                }
                if std::mem::take(&mut ctx.screens) {
                    ctx.out.push(Action::NeedScreens);
                }
                if std::mem::take(&mut ctx.sound_devices) {
                    ctx.out.push(Action::NeedSoundDevices);
                }
                if !ctx.wanted.is_empty() {
                    let wanted = std::mem::take(&mut ctx.wanted);
                    ctx.out.push(Action::NeedStickers(wanted));
                }
                ui.painter().rect_stroke(
                    spread,
                    tokens::RADIUS_CARD,
                    Stroke::new(tokens::STROKE_CONTROL, p.rim),
                    StrokeKind::Inside,
                );
                widgets::panel_rim(ui.painter(), style, panel);
                foot::show(ui, &mut ctx, foot, &pending);
                if let Some(combo) =
                    self.badge.show(ui, style, panel, Id::unique("badge"), label, interactive && !modal)
                {
                    ctx.out.push(Action::Cue(crate::host::Cue::BadgeSpin(combo)));
                }
            },
        );
        if state.dialog.is_some() || state.busy.is_some() {
            actions.truncate(before_chrome);
        }
        let hover = widgets::cards::take_sticker_hover(egui).filter(|_| interactive && !modal && !state.sheet);
        let (pointer, clicking) =
            egui.input(|input| (input.pointer.hover_pos(), input.pointer.any_down() || input.pointer.any_released()));
        if self.sticker_entered(hover, pointer, clicking) {
            actions.push(Action::Cue(crate::host::Cue::StickerHover));
        }
        if held != self.peek_held {
            self.peek_held = held;
            actions.push(Action::Peek(held));
        }
        self.reveal = false;
        self.to_group = None;
        if state.sheet {
            sheet::show(
                egui,
                &sheet::Sheet { style, panel, pending: &pending, progress: sheet_progress, opacity },
                actions,
            );
        }
        self.fly(egui, style, tweens);
        let side = dialog::show(
            egui,
            &dialog::Bubble {
                style,
                state,
                panel,
                anchors: &self.anchors,
                seen: self.dialog_seen,
                progress: bubble_progress,
                opacity,
            },
            actions,
            |ui, scrim| self.badge.dimmed(ui, style, panel, label, scrim),
        );
        self.dialog_seen = state.dialog.is_some();
        if let Some(dialog) = &mut state.dialog
            && dialog.side.is_none()
        {
            dialog.side = side;
        }
        self.toasts.show(egui, style, panel, tweens, actions);
        if let Some(busy) = &state.busy {
            self.busy(egui, style, area, &busy.text);
        }
        super::cursor::settle(egui);
        super::nav::ring(egui, p.focus);
    }
    /// The chip that flies from the control that queued a change to the ticket.
    fn fly(&self, egui: &egui::Context, style: &Style, tweens: &mut Tweens) {
        let (Some(from), Some(to), Some(t)) = (
            self.fly_from,
            self.anchors.get(&Id::unique("ticket-destination")),
            tweens.value(events::tween_id(Id::unique("ticket"), Part::Fly), style.now),
        ) else {
            return;
        };
        let p = style.palette;
        let fade = 1.0 - 0.8 * t;
        let center =
            from.center().lerp(to.center(), t) - vec2(0.0, (std::f32::consts::PI * t).sin() * tokens::FLY_LIFT);
        let size = vec2(76.0, 22.0) * (1.0 + (tokens::FLY_END_SCALE - 1.0) * t);
        let painter = egui.layer_painter(LayerId::new(Order::Foreground, Id::unique("ticket-flight")));
        let rect = Rect::from_center_size(center, size);
        let turn = egui::emath::Rot2::from_angle((tokens::FLY_MID_DEG * (std::f32::consts::PI * t).sin()).to_radians());
        let radius = size.y / 2.0;
        let mut outline = Vec::with_capacity(18);
        for (centre, from) in [
            (pos2(rect.right() - radius, rect.center().y), -90.0_f32),
            (pos2(rect.left() + radius, rect.center().y), 90.0),
        ] {
            for step in 0..=8 {
                let angle = (from + step as f32 * 22.5).to_radians();
                let point = centre + vec2(angle.cos(), angle.sin()) * radius;
                outline.push(center + turn * (point - center));
            }
        }
        painter.add(egui::Shape::convex_polygon(
            outline,
            p.card.gamma_multiply(fade),
            Stroke::new(tokens::STROKE_CONTROL, p.rim.gamma_multiply(fade)),
        ));
        let galley =
            painter.layout_no_wrap("Next start".to_owned(), style.font(&tokens::CAPTION), p.oak.gamma_multiply(fade));
        painter.add(
            egui::epaint::TextShape::new(center - galley.size() / 2.0, galley, p.oak.gamma_multiply(fade))
                .with_angle_and_anchor(turn.angle(), egui::Align2::CENTER_CENTER),
        );
    }
    /// The screen over everything while the game saves and ends or starts again.
    fn busy(&self, egui: &egui::Context, style: &Style, area: Rect, text: &str) {
        egui::Area::new(Id::unique("menu-busy")).order(Order::Tooltip).fixed_pos(area.min).fade_in(false).show(
            egui,
            |ui| {
                let veil = ui.allocate_exact_size(area.size(), Sense::CLICK | Sense::DRAG).1;
                super::cursor::backdrop(veil).on_hover_cursor(egui::CursorIcon::Progress);
                ui.painter().rect_filled(area, 0.0, BUSY_VEIL);
                let galley = style.galley(ui, text, &BUSY, BUSY_INK, area.width() - 40.0);
                ui.painter().galley(area.center() - galley.size() / 2.0, galley, BUSY_INK);
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pointer_entry_into_a_sticker_plays_feedback() {
        let mut frame = FrameView::default();
        let a = Some(Id::unique("a"));
        let b = Some(Id::unique("b"));
        let left = Some(egui::pos2(20.0, 10.0));
        let right = Some(egui::pos2(40.0, 10.0));
        assert!(frame.sticker_entered(a, left, false));
        assert!(!frame.sticker_entered(a, left, false), "holding the pointer does not repeat the cue");
        assert!(!frame.sticker_entered(b, left, false), "scrolling a different sticker under the pointer stays silent");
        assert!(frame.sticker_entered(a, right, false));
        assert!(!frame.sticker_entered(None, right, false), "an overlay masked the sticker");
        assert!(!frame.sticker_entered(a, right, false), "closing the overlay is not a pointer entry");
        assert!(!frame.sticker_entered(b, left, true), "a drag does not play hover feedback");
        assert!(!frame.sticker_entered(b, left, false));
    }
}
