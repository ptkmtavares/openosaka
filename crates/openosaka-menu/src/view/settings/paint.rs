//! Painters of the settings page that no other page uses: slider step buttons, the doc text, error lines and the
//! icon button of the presets list.

use egui::{
    Align2, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2,
    text::{LayoutJob, TextFormat},
    vec2,
};

use crate::{
    tokens,
    view::{Ctx, icons, shapes},
};

/// Size of a step button of the slider. Source: the menu design.
pub(super) const STEP_BUTTON: f32 = 24.0;

/// A round step button of the slider: `−` or `+`.
pub(super) fn step_button(ui: &mut Ui, ctx: &Ctx<'_>, label: &str, enabled: bool) -> Response {
    let p = ctx.style.palette;
    let (rect, response) =
        ui.allocate_exact_size(vec2(STEP_BUTTON, STEP_BUTTON), if enabled { Sense::click() } else { Sense::hover() });
    let response = crate::view::cursor::unless(response, !enabled);
    let alpha = if enabled { 1.0 } else { 0.45 };
    ui.painter().circle_filled(rect.center(), STEP_BUTTON / 2.0, p.card2.gamma_multiply(alpha));
    let rim = if response.hovered() && enabled { p.rim } else { p.line };
    ui.painter().circle_stroke(rect.center(), STEP_BUTTON / 2.0 - 1.0, Stroke::new(2.0, rim.gamma_multiply(alpha)));
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        ctx.style.font(&tokens::GROUP),
        p.ink.gamma_multiply(alpha),
    );
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
    response
}

/// Running text where `` `code` `` spans use the code face on a grey chip.
pub(super) fn doc(ui: &mut Ui, ctx: &Ctx<'_>, text: &str) -> Response {
    let p = ctx.style.palette;
    let mut job = LayoutJob::default();
    for (i, part) in text.split('`').enumerate() {
        if part.is_empty() {
            continue;
        }
        if i % 2 == 1 {
            let format = TextFormat { background: p.subtle, ..ctx.style.format(&tokens::CODE, p.ink) };
            job.append(part, 0.0, format);
        } else {
            job.append(part, 0.0, ctx.style.format(&tokens::BODY, p.ink));
        }
    }
    job.wrap.max_width = ui.available_width();
    let g = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let (rect, response) = ui.allocate_exact_size(g.size(), Sense::hover());
    ui.painter().galley(rect.min, g, p.ink);
    response
}

/// An error line under a control.
pub(super) fn error_line(ui: &mut Ui, ctx: &Ctx<'_>, text: &str) {
    ui.add_space(4.0);
    let g = ctx.style.galley(ui, text, &tokens::CAPTION, ctx.style.palette.danger, ui.available_width());
    let (rect, _) = ui.allocate_exact_size(g.size(), Sense::hover());
    ui.painter().galley(rect.min, g, ctx.style.palette.danger);
}

/// A raised pill button with a leading icon, cut with an ellipsis when the line is short.
pub(super) fn icon_button(ui: &mut Ui, ctx: &Ctx<'_>, icon: &[icons::Part], label: &str) -> Response {
    let p = ctx.style.palette;
    let icon_w = 12.0;
    let room = (ui.available_width() - 20.0 - icon_w - 5.0).max(0.0);
    let g = ctx.style.ellipsis(ui, label, &tokens::BUTTON, p.ink, room);
    let size = vec2(g.size().x + 20.0 + icon_w + 5.0, tokens::BUTTON_H);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let pressed = response.is_pointer_button_down_on();
    shapes::lip(ui.painter(), rect, tokens::BUTTON_H / 2.0, pressed, p.rim);
    let rect = rect.translate(vec2(0.0, if pressed { 2.0 } else { 0.0 }));
    shapes::fill(ui.painter(), rect, tokens::BUTTON_H / 2.0, if response.hovered() { p.hover } else { p.card2 });
    ui.painter().rect_stroke(
        rect,
        tokens::BUTTON_H / 2.0,
        Stroke::new(tokens::STROKE_CONTROL, p.rim),
        StrokeKind::Inside,
    );
    icons::paint_icon(
        ui.painter(),
        Rect::from_center_size(pos2(rect.left() + 10.0 + icon_w / 2.0, rect.center().y), vec2(icon_w, icon_w)),
        icon,
        p.ink,
        1.0,
    );
    ui.painter().galley(pos2(rect.left() + 10.0 + icon_w + 5.0, rect.center().y - g.size().y / 2.0), g, p.ink);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    response
}
