//! The sheet above the foot that lists what waits for the next start.
use super::{Style, measure};
use crate::{
    model::{Action, Pending},
    tokens::{self, Face, TypeStyle},
    view::{
        icons, shapes,
        widgets::{self, ButtonKind},
    },
};
use egui::{Align, Layout, Order, Rect, Sense, Stroke, UiBuilder, pos2, vec2};

/// The sheet's heading: 14 pixels, Rounded Black. Source: the menu design.
const TITLE: TypeStyle = TypeStyle { size: 14.0, face: Face::Black, line: 1.25, tracking: 0.0, upper: false };
/// The line beside the heading: 10 pixels, Rounded Bold. Source: the menu design.
const HINT: TypeStyle = TypeStyle { size: 10.0, face: Face::Bold, line: 1.35, tracking: 0.0, upper: false };
/// The empty state's heading: 12.5 pixels, Rounded ExtraBold. Source: the menu design.
const EMPTY_TITLE: TypeStyle = TypeStyle { size: 12.5, face: Face::ExtraBold, line: 1.35, tracking: 0.0, upper: false };
/// The empty state's text: 11.5 pixels, Rounded Bold. Source: the menu design.
const EMPTY_TEXT: TypeStyle = TypeStyle { size: 11.5, face: Face::Bold, line: 1.35, tracking: 0.0, upper: false };
/// Distance from the panel's inner edge to the sheet's side. Source: the menu design.
const INSET_X: f32 = 8.0;
/// Distance from the panel's inner bottom to the sheet's bottom. Source: the menu design.
const INSET_BOTTOM: f32 = 46.0;
/// What the panel keeps free of the sheet's height. Source: the menu design.
const HEIGHT_SPARE: f32 = 96.0;
/// Space above the heading. Source: the menu design.
const HEAD_TOP: f32 = 10.0;
/// Space under the heading. Source: the menu design.
const HEAD_BOTTOM: f32 = 6.0;
/// Width of the line under the heading.
const HEAD_RULE: f32 = 2.0;
/// Side padding of the heading, the rows and the foot. Source: the menu design.
const PAD_X: f32 = 12.0;
/// Space above and below the list. Source: the menu design.
const LIST_PAD: f32 = 4.0;
/// Height of one row: 5 pixels of padding, the 24 pixel button and a 1 pixel line. Source: the menu design.
const ROW_H: f32 = 35.0;
/// Space above a place heading. Source: the menu design.
const PLACE_TOP: f32 = 8.0;
/// Space under a place heading. Source: the menu design.
const PLACE_BOTTOM: f32 = 2.0;
/// Height of the empty state: 26 pixels of padding above and below its two lines. Source: the menu design.
const EMPTY_H: f32 = 88.0;
/// Height of the foot: 8 px above and 10 px under the 24 px buttons. Source: the menu design.
const FOOT_H: f32 = 42.0;

/// What the sheet needs from the frame.
pub(super) struct Sheet<'a> {
    /// Theme and text size.
    pub(super) style: &'a Style,
    /// The panel the sheet sits in.
    pub(super) panel: Rect,
    /// What waits, in display order.
    pub(super) pending: &'a [Pending],
    /// Progress of the entrance, 1 at rest.
    pub(super) progress: f32,
    /// Opacity of the whole panel, below 1 while the player peeks at the room.
    pub(super) opacity: f32,
}

/// Draws the sheet and pushes the actions of its buttons.
pub(super) fn show(egui: &egui::Context, sheet: &Sheet<'_>, actions: &mut Vec<Action>) {
    let Sheet { style, panel, pending, progress, opacity } = *sheet;
    let p = style.palette;
    let inner = panel.shrink(tokens::STROKE_RIM);
    let width = tokens::SHEET_W.min(inner.width() - 2.0 * INSET_X);
    let title = measure(egui, style, "At the next start", &TITLE, f32::INFINITY).size().y;
    let head = HEAD_TOP + title + HEAD_BOTTOM + HEAD_RULE;
    let places = {
        let mut seen = Vec::new();
        for item in pending {
            if !seen.contains(&item.place) {
                seen.push(item.place);
            }
        }
        seen.len() as f32
    };
    let micro = measure(egui, style, "X", &tokens::MICRO, f32::INFINITY).size().y;
    let list = if pending.is_empty() {
        EMPTY_H
    } else {
        places * (PLACE_TOP + micro + PLACE_BOTTOM) + pending.len() as f32 * ROW_H
    };
    let max = inner.height() - HEIGHT_SPARE;
    let height = (2.0 * tokens::STROKE_RIM + head + LIST_PAD * 2.0 + list + FOOT_H).min(max);
    let rise = tokens::SHEET_IN_FROM_Y * (1.0 - progress);
    let rect = Rect::from_min_size(
        pos2(inner.left() + INSET_X, inner.bottom() - INSET_BOTTOM - height + rise),
        vec2(width, height),
    );
    egui::Area::new(egui::Id::unique("menu-sheet")).order(Order::Foreground).fixed_pos(rect.min).fade_in(false).show(
        egui,
        |ui| {
            ui.multiply_opacity(progress * opacity);
            widgets::controls::thin_scrollbars(ui, style);
            super::super::cursor::backdrop(ui.allocate_exact_size(rect.size(), Sense::click()).1);
            shapes::hard_shadow(
                ui.painter(),
                rect,
                tokens::RADIUS_SHEET,
                vec2(tokens::SHADOW_FLOAT, tokens::SHADOW_FLOAT),
                p.shadow,
            );
            shapes::fill(ui.painter(), rect, tokens::RADIUS_SHEET, p.card2);
            let body = rect.shrink(tokens::STROKE_RIM);
            let title_galley = style.galley(ui, "At the next start", &TITLE, p.ink, f32::INFINITY);
            let title_pos = pos2(body.left() + PAD_X, body.top() + HEAD_TOP);
            ui.painter().galley(title_pos, title_galley.clone(), p.ink);
            if !pending.is_empty() {
                let x = title_pos.x + title_galley.size().x + 8.0;
                let room = body.right() - PAD_X - x;
                let hint = style.ellipsis(ui, "These wait for the game to start again.", &HINT, p.ink3, room);
                let y = title_pos.y + (title_galley.size().y - hint.size().y) * 0.8;
                ui.painter().galley(pos2(x, y), hint, p.ink3);
            }
            let rule_y = body.top() + head - HEAD_RULE / 2.0;
            ui.painter()
                .line_segment([pos2(body.left(), rule_y), pos2(body.right(), rule_y)], Stroke::new(HEAD_RULE, p.line));
            let list_rect = Rect::from_min_max(
                pos2(body.left(), body.top() + head + LIST_PAD),
                pos2(body.right(), body.bottom() - FOOT_H - LIST_PAD),
            );
            let mut list_ui = ui.new_child(UiBuilder::new().max_rect(list_rect).id_salt("sheet-list"));
            list_ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            egui::ScrollArea::vertical().id_salt("pending-sheet").auto_shrink([false, false]).show(
                &mut list_ui,
                |ui| {
                    if pending.is_empty() {
                        empty(ui, style);
                    } else {
                        rows(ui, style, pending, actions);
                    }
                },
            );
            let foot = Rect::from_min_max(
                pos2(body.left() + PAD_X, body.bottom() - FOOT_H + 8.0),
                pos2(body.right() - PAD_X, body.bottom() - 10.0),
            );
            let note = style.galley(ui, "Restarting saves first.", &HINT, p.ink3, f32::INFINITY);
            ui.painter().galley(pos2(foot.left(), foot.center().y - note.size().y / 2.0), note, p.ink3);
            let mut buttons = ui.new_child(
                UiBuilder::new().max_rect(foot).layout(Layout::right_to_left(Align::Center)).id_salt("sheet-foot"),
            );
            buttons.spacing_mut().item_spacing.x = 6.0;
            if !pending.is_empty() {
                let restart = widgets::button(&mut buttons, style, "Restart now", ButtonKind::Primary, true, false);
                if restart.clicked() {
                    actions.push(Action::Restart);
                }
            }
            let later = widgets::button(&mut buttons, style, "Later", ButtonKind::Default, true, false);
            if later.clicked() {
                actions.push(Action::Sheet);
            }
            ui.painter().rect_stroke(
                rect,
                tokens::RADIUS_SHEET,
                Stroke::new(tokens::STROKE_RIM, p.rim),
                egui::StrokeKind::Inside,
            );
        },
    );
}

/// The state with nothing waiting.
fn empty(ui: &mut egui::Ui, style: &Style) {
    let p = style.palette;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), EMPTY_H), Sense::hover());
    let title = style.galley(ui, "Nothing waits", &EMPTY_TITLE, p.ink2, rect.width());
    let text = style.galley(ui, "Every change you made already applies.", &EMPTY_TEXT, p.ink3, rect.width());
    let top = rect.top() + 26.0;
    let x = |width: f32| rect.center().x - width / 2.0;
    ui.painter().galley(pos2(x(title.size().x), top), title.clone(), p.ink2);
    ui.painter().galley(pos2(x(text.size().x), top + title.size().y + 4.0), text, p.ink3);
}

/// The waiting items under the place each one is kept in, each with its Undo.
fn rows(ui: &mut egui::Ui, style: &Style, pending: &[Pending], actions: &mut Vec<Action>) {
    let p = style.palette;
    let mut place = "";
    for (index, item) in pending.iter().enumerate() {
        if item.place != place {
            place = item.place;
            let galley = style.galley(ui, place, &tokens::MICRO, p.ink3, ui.available_width() - 2.0 * PAD_X);
            let (rect, _) = ui.allocate_exact_size(
                vec2(ui.available_width(), PLACE_TOP + galley.size().y + PLACE_BOTTOM),
                Sense::hover(),
            );
            ui.painter().galley(pos2(rect.left() + PAD_X, rect.top() + PLACE_TOP), galley, p.ink3);
        }
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
        let icon = Rect::from_center_size(pos2(rect.left() + PAD_X + 7.0, rect.center().y), vec2(14.0, 14.0));
        icons::paint_icon(ui.painter(), icon, icons::RESTART, p.oak, 1.0);
        let galley =
            style.galley(ui, &item.text, &tokens::BUTTON, p.ink, rect.width() - 2.0 * PAD_X - 14.0 - 8.0 - 60.0);
        ui.painter().galley(pos2(icon.right() + 8.0, rect.center().y - galley.size().y / 2.0), galley, p.ink);
        ui.painter().line_segment(
            [pos2(rect.left(), rect.bottom() - 0.5), pos2(rect.right(), rect.bottom() - 0.5)],
            Stroke::new(tokens::STROKE_HAIR, p.line),
        );
        let mut undo = ui.new_child(
            UiBuilder::new()
                .max_rect(Rect::from_min_max(pos2(rect.left(), rect.top()), pos2(rect.right() - PAD_X, rect.bottom())))
                .layout(Layout::right_to_left(Align::Center))
                .id_salt(("undo", index)),
        );
        if widgets::button(&mut undo, style, "Undo", ButtonKind::Quiet, true, false).clicked() {
            actions.push(Action::UndoPending(index));
        }
    }
}
