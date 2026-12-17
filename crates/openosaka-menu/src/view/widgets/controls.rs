//! Segmented control, links, progress bar and the thin scrollbar.
use crate::{
    tokens,
    view::{shapes, style::Style},
};
use egui::{Color32, CornerRadius, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};

/// Horizontal padding of a segment. Source: the menu design.
const SEGMENT_PAD: f32 = 8.0;
/// Height of a segmented control, border included. Source: the menu design.
const SEGMENT_H: f32 = 24.0;
/// Gap between a segment's label and its count. Source: the menu design.
const SEGMENT_COUNT_GAP: f32 = 2.0;
/// Height of a progress bar, border included. Source: the menu design.
const BAR_H: f32 = 8.0;
/// Outline width of a progress bar. Source: the menu design.
const BAR_STROKE: f32 = tokens::STROKE_THIN;

/// A segmented control: a pill holding one button per item, the chosen one filled.
///
/// Each item is a label and an optional count shown after it. Returns the index of the item clicked in this frame.
pub(crate) fn segmented(ui: &mut Ui, style: &Style, items: &[(&str, Option<u32>)], selected: usize) -> Option<usize> {
    let p = style.palette;
    let cells: Vec<_> = items
        .iter()
        .map(|(label, count)| {
            let text = style.galley(ui, label, &tokens::LINK, p.ink2, f32::INFINITY);
            let count = count.map(|n| style.galley(ui, &n.to_string(), &tokens::COUNT, p.ink3, f32::INFINITY));
            let width =
                2.0 * SEGMENT_PAD + text.size().x + count.as_ref().map_or(0.0, |g| SEGMENT_COUNT_GAP + g.size().x);
            (text, count, width)
        })
        .collect();
    let border = tokens::STROKE_CONTROL;
    let width = cells.iter().map(|cell| cell.2).sum::<f32>() + 2.0 * border;
    let (outer, response) = ui.allocate_exact_size(vec2(width, SEGMENT_H), Sense::hover());
    let radius = SEGMENT_H / 2.0;
    let inner_radius = (radius - border) as u8;
    let inner = outer.shrink(border);
    let last = cells.len().saturating_sub(1);
    let mut clicked = None;
    let members: Vec<(egui::Id, bool)> = (0..cells.len()).map(|index| (response.id.with(index), true)).collect();
    if let Some(index) = crate::view::nav::radio_step(ui, &members) {
        clicked = Some(index);
    }
    let mut x = inner.left();
    for (index, (text, count, cell_width)) in cells.into_iter().enumerate() {
        let rect = Rect::from_min_size(pos2(x, inner.top()), vec2(cell_width, inner.height()));
        x += cell_width;
        let cell = ui.interact(rect, response.id.with(index), Sense::click());
        if cell.clicked() {
            clicked = Some(index);
        }
        let chosen = index == selected;
        if chosen {
            let corners = CornerRadius {
                nw: if index == 0 { inner_radius } else { 0 },
                sw: if index == 0 { inner_radius } else { 0 },
                ne: if index == last { inner_radius } else { 0 },
                se: if index == last { inner_radius } else { 0 },
            };
            ui.painter().rect_filled(rect, corners, p.sel);
        }
        let ink = if chosen { p.ink } else { p.ink2 };
        let mut left = rect.left() + SEGMENT_PAD;
        let centre = rect.center().y;
        ui.painter().galley_with_override_text_color(pos2(left, centre - text.size().y / 2.0), text.clone(), ink);
        left += text.size().x + SEGMENT_COUNT_GAP;
        if let Some(count) = count {
            ui.painter().galley(pos2(left, centre - count.size().y / 2.0), count, p.ink3);
        }
        let label = items[index].0;
        cell.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, chosen, label));
    }
    ui.painter().rect_stroke(outer, radius, Stroke::new(border, p.line), StrokeKind::Inside);
    clicked
}

/// An underlined text button. In the design a link takes the colour of the text around it, so the caller names it;
/// only the "See all" link of the sticker row is in the information colour.
pub(crate) fn link(ui: &mut Ui, style: &Style, label: &str, colour: Color32) -> Response {
    let g = style.galley(ui, label, &tokens::LINK, colour, f32::INFINITY);
    let (rect, response) = ui.allocate_exact_size(g.size(), Sense::click());
    paint_link(ui, rect, g, colour);
    response.widget_info(|| WidgetInfo::labeled(Role::Link, true, label));
    response
}

/// How far below the baseline a link's underline runs, as a share of the font's descent (a browser puts the
/// underline close under the baseline, where the tails of g, y and p cross it).
const UNDERLINE_IN_DESCENT: f32 = 0.55;

/// Paints an already laid out link text with its underline.
pub(crate) fn paint_link(ui: &Ui, rect: Rect, galley: std::sync::Arc<egui::Galley>, colour: Color32) {
    let y = galley.rows.first().and_then(|row| row.glyphs.first().map(|glyph| (row, glyph))).map_or(
        rect.bottom() - 0.5,
        |(row, glyph)| {
            rect.top() + row.pos.y + glyph.pos.y + (glyph.font_height - glyph.font_ascent) * UNDERLINE_IN_DESCENT
        },
    );
    ui.painter().galley_with_override_text_color(rect.min, galley, colour);
    ui.painter().line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], Stroke::new(1.0, colour));
}

/// A progress bar over the available width; `fraction` is clamped to 0..=1.
pub(crate) fn progress_bar(ui: &mut Ui, style: &Style, fraction: f32) -> Response {
    let p = style.palette;
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), BAR_H), Sense::hover());
    let radius = BAR_H / 2.0;
    shapes::fill(ui.painter(), rect, radius, p.subtle);
    let inner = rect.shrink(BAR_STROKE);
    let fraction = fraction.clamp(0.0, 1.0);
    if fraction > 0.0 {
        let fill = Rect::from_min_size(inner.min, vec2(inner.width() * fraction, inner.height()));
        let round = (radius - BAR_STROKE) as u8;
        let end = if fraction >= 1.0 { round } else { 0 };
        ui.painter().rect_filled(fill, CornerRadius { nw: round, sw: round, ne: end, se: end }, p.gold);
    }
    shapes::rim(ui.painter(), rect, radius, p.rim, BAR_STROKE);
    response
}

/// Slim, rounded scrollbar thumbs with no track, as the design draws them: half-strength at rest,
/// darker under the pointer, close to the page rule.
pub(crate) fn thin_scrollbars(ui: &mut Ui, style: &Style) {
    let line = style.palette.line;
    let light = style.palette.card.r() > 128;
    let near = if light {
        Color32::from_rgb(
            (f32::from(line.r()) * THUMB_DARKEN) as u8,
            (f32::from(line.g()) * THUMB_DARKEN) as u8,
            (f32::from(line.b()) * THUMB_DARKEN) as u8,
        )
    } else {
        style.palette.ink3.gamma_multiply(0.6)
    };
    let visuals = ui.visuals_mut();
    visuals.widgets.inactive.fg_stroke.color = line.gamma_multiply(THUMB_REST);
    visuals.extreme_bg_color = Color32::TRANSPARENT;
    visuals.widgets.hovered.fg_stroke.color = near;
    visuals.widgets.active.fg_stroke.color = near;
    let scroll = &mut ui.spacing_mut().scroll;
    *scroll = egui::style::ScrollStyle::thin();
    scroll.floating = true;
    scroll.floating_width = THUMB_WIDTH;
    scroll.floating_allocated_width = 0.0;
    scroll.bar_width = THUMB_WIDTH;
    scroll.bar_inner_margin = 0.0;
    scroll.bar_outer_margin = 1.0;
    scroll.foreground_color = true;
    scroll.dormant_background_opacity = 0.0;
    scroll.active_background_opacity = 0.0;
    scroll.interact_background_opacity = 0.0;
    scroll.dormant_handle_opacity = 1.0;
    scroll.active_handle_opacity = 1.0;
    scroll.interact_handle_opacity = 1.0;
}
/// Width of a scrollbar thumb: 3 to 4 device px at the 2x the design was captured at.
const THUMB_WIDTH: f32 = 2.0;
/// Share of `line` a resting thumb keeps (the design measures 235 over a 255 page against `line` 214).
const THUMB_REST: f32 = 0.5;
/// Factor of `line` a thumb under the pointer takes on a light page (the design measures 174 against 214).
const THUMB_DARKEN: f32 = 0.81;

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, Pos2};

    /// Runs `f` for a warm-up frame and then for one frame that receives `events`.
    fn run(events: Vec<Event>, mut f: impl FnMut(&mut Ui, &Style)) {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::fonts::definitions());
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(640.0, 480.0));
        for frame_events in [vec![], events] {
            let input = egui::RawInput { screen_rect: Some(screen), events: frame_events, ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| {
                let style =
                    Style { palette: &tokens::LIGHT, text: 1.0, reduced_motion: false, now: std::time::Instant::now() };
                f(ui, &style);
            });
            output.textures_delta.clear();
        }
    }

    fn click(pos: Pos2) -> Vec<Event> {
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        vec![Event::PointerMoved(pos), button(true), button(false)]
    }

    #[test]
    fn segmented_reports_the_clicked_segment() {
        let items = [("All", Some(3)), ("Clothes", None), ("Room", Some(1))];
        let mut origin = Pos2::ZERO;
        let mut width = 0.0;
        run(vec![], |ui, style| {
            origin = ui.next_widget_position();
            segmented(ui, style, &items, 0);
            width = ui.min_rect().width();
        });
        for (name, x_fraction, expected) in [("first", 0.05, 0), ("last", 0.95, 2)] {
            let target = origin + vec2(width * x_fraction, SEGMENT_H / 2.0);
            let mut clicked = None;
            run(click(target), |ui, style| {
                clicked = segmented(ui, style, &items, 1).or(clicked);
            });
            assert_eq!(clicked, Some(expected), "{name} segment");
        }
    }

    #[test]
    fn progress_bar_keeps_its_height_at_any_fraction() {
        for fraction in [-1.0, 0.0, 0.37, 1.0, 4.0] {
            run(vec![], |ui, style| {
                assert_eq!(progress_bar(ui, style, fraction).rect.height(), BAR_H, "fraction {fraction}");
            });
        }
    }

    #[test]
    fn link_is_as_wide_as_its_text() {
        run(vec![], |ui, style| {
            let short = link(ui, style, "Undo", style.palette.ink).rect.width();
            let long = link(ui, style, "Reset to default", style.palette.ink).rect.width();
            assert!(long > short);
        });
    }
}
