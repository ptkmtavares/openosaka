//! The speech bubble that asks or tells: a dialog is data, and the bubble pushes the action of the button pressed.
use super::{Style, text};
use crate::{
    model::{self, Action, Dialog, State},
    tokens::{self, Face, TypeStyle},
    view::{
        icons, overlays,
        shapes::{self, BubbleSide},
        widgets::{self, ButtonKind},
    },
};
use egui::{
    Align, Color32, Id, Layout, Order, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo,
    emath::TSTransform, pos2, vec2,
};
use std::collections::HashMap;

/// The bubble's heading: 14 pixels, Rounded Black, line 1.25. Source: the menu design.
const TITLE: TypeStyle = TypeStyle { size: 14.0, face: Face::Black, line: 1.25, tracking: 0.0, upper: false };
/// The bubble's explanation: 11 pixels, Rounded Bold, line 1.5, in the secondary ink. Source: the menu design.
const BODY: TypeStyle = TypeStyle { size: 11.0, face: Face::Bold, line: 1.5, tracking: 0.0, upper: false };
/// The error line and the checkbox label: 10.5 pixels, Rounded Bold. Source: the menu design.
const NOTE: TypeStyle = TypeStyle { size: 10.5, face: Face::Bold, line: 1.35, tracking: 0.0, upper: false };
/// Space under the heading. Source: the menu design.
const TITLE_GAP: f32 = 4.0;
/// Space under the explanation. Source: the menu design.
const BODY_GAP: f32 = 8.0;
/// Space above the error line. Source: the menu design.
const ERROR_GAP: f32 = 4.0;
/// Space above the checkbox. Source: the menu design.
const CHECK_GAP: f32 = 6.0;
/// Height of the checkbox row.
const CHECK_H: f32 = 16.0;
/// Space above the buttons. Source: the menu design.
const ACTIONS_GAP: f32 = 8.0;
/// Side of the checkbox square.
const CHECK_BOX: f32 = 14.0;
/// Scrim over the panel while a bubble speaks: `rgba(17, 20, 29, .28)`. Source: the menu design.
const SCRIM: Color32 = Color32::from_rgba_premultiplied(5, 6, 8, 71);

/// What the bubble needs from the frame.
pub(super) struct Bubble<'a> {
    /// Theme and text size.
    pub(super) style: &'a Style,
    /// The model, for the dialog and its validation.
    pub(super) state: &'a State,
    /// The panel the bubble stays inside.
    pub(super) panel: Rect,
    /// Where the controls were when they were last pressed, by id, for one that is not drawn any more.
    pub(super) anchors: &'a HashMap<Id, Rect>,
    /// Whether the dialog was already open on the previous frame.
    pub(super) seen: bool,
    /// Progress of the entrance, 1 at rest.
    pub(super) progress: f32,
    /// Opacity of the whole panel, below 1 while the player peeks at the room.
    pub(super) opacity: f32,
}

/// Draws the scrim and the bubble. Returns the side the bubble took, for the model to keep while the dialog lives.
///
/// `overhang` draws what hangs outside the panel over the scrim, given the scrim's colour, because the scrim stops at
/// the panel's edge.
pub(super) fn show(
    egui: &egui::Context,
    bubble: &Bubble<'_>,
    actions: &mut Vec<Action>,
    overhang: impl FnOnce(&mut Ui, Color32),
) -> Option<model::BubbleSide> {
    let Bubble { style, state, panel, anchors, progress, opacity, .. } = *bubble;
    let dialog = state.dialog.as_ref()?;
    let width = tokens::BUBBLE_W.min(panel.width() - 16.0);
    let inner = width - 28.0;
    let error = dialog
        .input
        .as_ref()
        .filter(|input| input.touched)
        .and_then(|input| model::input_error(state, &input.rule, &input.value));
    let valid =
        dialog.input.as_ref().is_none_or(|input| model::input_error(state, &input.rule, &input.value).is_none());
    let height = height(egui, style, dialog, error.as_deref(), inner);
    let previous = dialog.side.map(|side| match side {
        model::BubbleSide::Above => BubbleSide::Above,
        model::BubbleSide::Below => BubbleSide::Below,
    });
    // The panel is drawn before the bubble, so egui knows where the control is in this frame, also while the window
    // changes its size.
    let anchor = dialog
        .anchor
        .and_then(|id| egui.read_response(id).map(|control| control.rect).or_else(|| anchors.get(&id).copied()));
    let placement = shapes::place_bubble(panel, vec2(width, height), anchor, previous);
    let inside = panel.shrink(tokens::STROKE_RIM);
    let scrim_area =
        egui::Area::new(Id::unique("menu-dialog-scrim")).order(Order::Foreground).fixed_pos(inside.min).fade_in(false);
    // The scrim and the bubble stay interactive, everything under them (the panel, the sheet) neither takes clicks nor
    // joins the Tab order, so focus cycles inside the bubble.
    egui.memory_mut(|memory| memory.set_modal_layer(scrim_area.layer()));
    scrim_area.show(egui, |ui| {
        let (_, scrim) = ui.allocate_exact_size(inside.size(), Sense::CLICK);
        let scrim = super::super::cursor::backdrop(scrim);
        ui.painter().rect_filled(inside, tokens::RADIUS_PANEL - tokens::STROKE_RIM, SCRIM.gamma_multiply(opacity));
        if scrim.clicked() {
            actions.push(Action::DialogClose);
        }
        ui.multiply_opacity(opacity);
        overhang(ui, SCRIM);
    });
    let danger = dialog.tone == model::Tone::Danger;
    let shown = egui::Area::new(Id::unique("menu-dialog"))
        .order(Order::Tooltip)
        .fixed_pos(placement.rect.min)
        .fade_in(false)
        .show(egui, |ui| {
            ui.multiply_opacity(progress * opacity);
            super::super::cursor::backdrop(ui.allocate_exact_size(placement.rect.size(), Sense::CLICK).1);
            let content = overlays::bubble(ui.painter(), style, &placement, danger);
            let mut body = ui.new_child(
                UiBuilder::new().max_rect(content).layout(Layout::top_down(Align::Min)).id_salt("bubble-content"),
            );
            body.spacing_mut().item_spacing = vec2(6.0, 0.0);
            body.set_clip_rect(placement.rect.expand(8.0));
            fill(&mut body, bubble, dialog, error.as_deref(), valid, actions);
        });
    if progress < 1.0 {
        let scale = tokens::BUBBLE_IN_FROM_SCALE + (1.0 - tokens::BUBBLE_IN_FROM_SCALE) * progress;
        // Without a tail the bubble grows from its own centre.
        let tip = match placement.tip_x {
            Some(tip_x) => pos2(
                placement.rect.left() + tip_x,
                match placement.side {
                    BubbleSide::Above => placement.rect.bottom() + tokens::BUBBLE_TAIL,
                    BubbleSide::Below => placement.rect.top() - tokens::BUBBLE_TAIL,
                },
            ),
            None => placement.rect.center(),
        };
        // The entrance: the scale is a layer transform, the turn is made on the shapes, both about the tail tip.
        super::super::rotation::turn_layer(
            egui,
            shown.response.layer_id,
            (tokens::BUBBLE_IN_FROM_DEG * (1.0 - progress)).to_radians(),
            tip,
        );
        egui.transform_layer_shapes_after_rounding(
            shown.response.layer_id,
            TSTransform::new(tip.to_vec2() * (1.0 - scale), scale),
        );
    }
    Some(match placement.side {
        BubbleSide::Above => model::BubbleSide::Above,
        BubbleSide::Below => model::BubbleSide::Below,
    })
}

/// Height of the bubble for this content, with the explanation and the error wrapped to `inner` pixels.
fn height(egui: &egui::Context, style: &Style, dialog: &Dialog, error: Option<&str>, inner: f32) -> f32 {
    let line = |text: &str, ty: &TypeStyle| style.layout(egui, text, ty, Color32::PLACEHOLDER, inner).size().y;
    let mut total = 13.0 + 11.0 + line(&dialog.title, &TITLE) + TITLE_GAP;
    if !dialog.text.is_empty() {
        total += line(&dialog.text, &BODY) + BODY_GAP;
    }
    if dialog.input.is_some() {
        total += tokens::PILL;
        if let Some(error) = error {
            total += ERROR_GAP + line(error, &NOTE);
        }
    }
    if dialog.check.is_some() {
        total += CHECK_GAP + CHECK_H;
    }
    total + ACTIONS_GAP + tokens::BUTTON_H
}

/// The bubble's content: heading, explanation, field, checkbox and buttons, in the order Tab walks them.
fn fill(
    ui: &mut Ui,
    bubble: &Bubble<'_>,
    dialog: &Dialog,
    error: Option<&str>,
    valid: bool,
    actions: &mut Vec<Action>,
) {
    let style = bubble.style;
    let p = style.palette;
    let mut entered = false;
    let focused = ui.ctx().memory(|memory| memory.focused());
    let enter = ui.input(|input| input.key_pressed(egui::Key::Enter));
    text(ui, style, &dialog.title, &TITLE, p.ink);
    ui.add_space(TITLE_GAP);
    if !dialog.text.is_empty() {
        text(ui, style, &dialog.text, &BODY, p.ink2);
        ui.add_space(BODY_GAP);
    }
    if let Some(input) = &dialog.input {
        let mut value = input.value.clone();
        let response = widgets::field(ui, style, &mut value, "", false, error.is_some());
        if !bubble.seen && !dialog.buttons.iter().any(|button| button.focus) {
            response.request_focus();
        }
        // Enter in the field presses the primary button. The input is marked as touched first, so that a refusal shows
        // its reason.
        entered = enter && focused == Some(response.id);
        if response.changed() || entered {
            actions.push(Action::DialogInput(value));
        }
        if let Some(error) = error {
            ui.add_space(ERROR_GAP);
            text(ui, style, error, &NOTE, p.danger);
        }
    }
    if let Some((label, value)) = &dialog.check {
        ui.add_space(CHECK_GAP);
        let mut checked = *value;
        let response = check_box(ui, style, label, &mut checked);
        if response.changed() {
            actions.push(Action::DialogCheck(checked));
        }
    }
    ui.add_space(ACTIONS_GAP);
    // Left to right, flush with the right edge, so that Tab visits the buttons in the order they read.
    let gap = 6.0;
    let widths: Vec<f32> =
        dialog.buttons.iter().map(|button| widgets::button_width(ui, style, &button.label)).collect();
    let total = widths.iter().sum::<f32>() + gap * widths.len().saturating_sub(1) as f32;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), tokens::BUTTON_H), Sense::hover());
    let mut buttons = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_size(pos2(row.right() - total, row.top()), vec2(total, tokens::BUTTON_H)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    buttons.spacing_mut().item_spacing.x = gap;
    for (index, button) in dialog.buttons.iter().enumerate() {
        let kind = match button.kind {
            model::ButtonKind::Normal => ButtonKind::Default,
            model::ButtonKind::Primary => ButtonKind::Primary,
            model::ButtonKind::Danger => ButtonKind::SolidDanger,
            model::ButtonKind::Plum => ButtonKind::Plum,
        };
        let enabled = !button.disabled && (valid || !button.needs_valid);
        let response = widgets::button(&mut buttons, style, &button.label, kind, enabled, false);
        if !bubble.seen && button.focus {
            response.request_focus();
        }
        if response.clicked() {
            actions.push(Action::DialogPress(index));
        }
    }
    if entered
        && let Some(index) = dialog
            .buttons
            .iter()
            .position(|button| matches!(button.kind, model::ButtonKind::Primary) && !button.disabled)
    {
        actions.push(Action::DialogPress(index));
    }
}

/// The dialog's checkbox: a rimmed square that fills gold with a check.
fn check_box(ui: &mut Ui, style: &Style, label: &str, value: &mut bool) -> Response {
    let p = style.palette;
    let galley = style.galley(ui, label, &NOTE, p.ink, f32::INFINITY);
    let (rect, mut response) = ui.allocate_exact_size(vec2(CHECK_BOX + 6.0 + galley.size().x, CHECK_H), Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    let square = Rect::from_min_size(pos2(rect.left(), rect.center().y - CHECK_BOX / 2.0), vec2(CHECK_BOX, CHECK_BOX));
    shapes::fill(ui.painter(), square, 4.0, if *value { p.gold } else { p.card2 });
    ui.painter().rect_stroke(square, 4.0, Stroke::new(tokens::STROKE_CONTROL, p.rim), StrokeKind::Inside);
    if *value {
        icons::paint_icon(ui.painter(), square.shrink(2.0), icons::CHECK, tokens::fixed::ON_GOLD, 1.0);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(square.expand(2.0), 6.0, Stroke::new(2.0, p.focus), StrokeKind::Inside);
    }
    ui.painter().galley(pos2(square.right() + 6.0, rect.center().y - galley.size().y / 2.0), galley, p.ink);
    let checked = *value;
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, checked, label));
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Button, ButtonKind, DialogInput, InputRule, Tone};
    use std::time::Instant;

    fn button(kind: ButtonKind, label: &str, needs_valid: bool) -> Button {
        Button { kind, label: label.into(), action: None, disabled: false, needs_valid, focus: false }
    }

    #[test]
    fn enter_in_a_field_with_a_refused_name_marks_it_touched_before_pressing() {
        let egui = egui::Context::default();
        egui.set_fonts(crate::fonts::definitions());
        let mut state = State::new();
        state.dialog = Some(Dialog {
            title: "Rename".into(),
            text: String::new(),
            tone: Tone::Info,
            anchor: None,
            side: None,
            input: Some(DialogInput { value: "con".into(), touched: false, rule: InputRule::Save { except: None } }),
            check: None,
            buttons: vec![button(ButtonKind::Normal, "Cancel", false), button(ButtonKind::Primary, "Continue", true)],
        });
        let style = Style { palette: &tokens::LIGHT, text: 1.0, reduced_motion: false, now: Instant::now() };
        let anchors = HashMap::new();
        let frame = |seen: bool, enter: bool| {
            let mut actions = Vec::new();
            let events = if enter {
                vec![egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }]
            } else {
                Vec::new()
            };
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(640.0, 480.0))),
                events,
                ..Default::default()
            };
            let bubble = Bubble {
                style: &style,
                state: &state,
                panel: Rect::from_min_size(pos2(14.0, 24.0), vec2(612.0, 444.0)),
                anchors: &anchors,
                seen,
                progress: 1.0,
                opacity: 1.0,
            };
            let mut output = egui.run_ui(input, |ui| {
                show(ui.ctx(), &bubble, &mut actions, |_, _| {});
            });
            output.textures_delta.clear();
            actions
        };
        frame(false, false);
        let actions = frame(true, true);
        assert!(
            matches!(actions.as_slice(), [Action::DialogInput(text), Action::DialogPress(1)] if text == "con"),
            "{actions:?}"
        );
    }
}
