//! Layout in 480-high logical pixels.
use crate::{tokens, view::style::Style};
use egui::{CornerRadius, Id, Painter, Rect, Vec2, emath::GuiRounding as _, pos2, vec2};
/// Padding of the spread inside its rim: the pages start this far from the rim, so a selection
/// bar at a row's left edge is not under it.
pub(crate) const SPREAD_PAD: f32 = 2.0;

/// Width of the rules between the columns. Source: the menu design.
pub(crate) const COLUMN_RULE: f32 = 2.0;
/// Corner radius of the spread's rim, less its padding: the detail page's outer corners follow it.
pub(crate) const SPREAD_CORNER: u8 = 9;
/// Paints a right-hand page: the `card2` fill with the spread's outer corners and a rule on its left.
///
/// The design also draws a 1 px line at 60% beside the rule; it reads as a second bar of another colour, so the page
/// has the one rule.
pub(crate) fn paint_right_page(painter: &Painter, page: Rect, palette: &crate::tokens::Palette) {
    painter.rect_filled(page, CornerRadius { nw: 0, ne: SPREAD_CORNER, sw: 0, se: SPREAD_CORNER }, palette.card2);
    painter.rect_filled(
        Rect::from_min_max(page.left_top(), pos2(page.left() + COLUMN_RULE, page.bottom())),
        0.0,
        palette.line,
    );
}

/// Height of a list toolbar: its 2 px rule, 7 above and 6 below the 24 px controls. Source: the menu design.
pub(crate) const TOOLBAR_H: f32 = 39.0;
/// Height of the controls in a toolbar. Source: the menu design.
pub(crate) const TOOLBAR_CONTROL_H: f32 = 24.0;
/// Padding above the controls of a toolbar.
const TOOLBAR_TOP_PAD: f32 = 7.0;
/// Where the controls of the toolbar occupying `bar` go: 8 px from each side, 7 below the rule's end at the top of a
/// top bar and below the rule of a bottom bar.
pub(crate) fn toolbar_controls(bar: Rect, top: bool) -> Rect {
    let y = if top { bar.top() } else { bar.top() + COLUMN_RULE } + TOOLBAR_TOP_PAD;
    Rect::from_min_max(
        pos2(bar.left() + tokens::TOOLBAR_PAD, y),
        pos2(bar.right() - tokens::TOOLBAR_PAD, y + TOOLBAR_CONTROL_H),
    )
}
/// Paints the 2 px rule of a toolbar: under a top bar, over a bottom bar.
pub(crate) fn toolbar_rule(painter: &Painter, bar: Rect, top: bool, colour: egui::Color32) {
    let rule = if top {
        Rect::from_min_max(pos2(bar.left(), bar.bottom() - COLUMN_RULE), bar.right_bottom())
    } else {
        Rect::from_min_max(bar.left_top(), pos2(bar.right(), bar.top() + COLUMN_RULE))
    };
    painter.rect_filled(rule, 0.0, colour);
}

/// Padding of an empty list section. Source: the Mods list design.
const EMPTY_SECTION_PAD: Vec2 = vec2(16.0, 26.0);
/// Gap between an empty section's title and message. Source: the Mods list design.
const EMPTY_SECTION_GAP: f32 = 4.0;

/// Draws a padded message centred under a list section's heading.
pub(crate) fn empty_list_section(ui: &mut egui::Ui, style: &Style, title: Option<&str>, text: &str) {
    let p = style.palette;
    let width = (ui.available_width() - 2.0 * EMPTY_SECTION_PAD.x).max(0.0);
    let centered = |text, ty, colour| {
        let mut job = egui::text::LayoutJob::default();
        job.append(text, 0.0, style.format(ty, colour));
        job.wrap.max_width = width;
        job.halign = egui::Align::Center;
        ui.fonts_mut(|fonts| fonts.layout_job(job))
    };
    let title = title.map(|text| centered(text, &tokens::EMPTY_TITLE, p.ink2));
    let text = centered(text, &tokens::LABEL, p.ink3);
    let title_h = title.as_ref().map_or(0.0, |g| g.size().y + EMPTY_SECTION_GAP);
    let height = 2.0 * EMPTY_SECTION_PAD.y + title_h + text.size().y;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::hover());
    let top = pos2(rect.center().x, rect.top() + EMPTY_SECTION_PAD.y);
    if let Some(title) = title {
        ui.painter().galley(top, title, p.ink2);
    }
    ui.painter().galley(top + vec2(0.0, title_h), text, p.ink3);
}

/// Space below the last line of a detail page. Source: the menu design.
pub(crate) const DETAIL_BOTTOM_PAD: f32 = 14.0;
/// Space above the first line of a detail page. Source: the menu design.
pub(crate) const DETAIL_TOP_PAD: f32 = 12.0;

/// How far the scrollbar of the detail page stops short of its ends: the thumb sits near the panel's right edge, where
/// the rounded corner is a few pixels inside the square page, and a thumb at the very end would stick out of it.
const SCROLLBAR_END_INSET: f32 = 6.0;
/// Where the scroll bar of a scroll area that fills `area` sits: the area's right edge, short of its ends by
/// [`SCROLLBAR_END_INSET`].
pub(crate) fn scroll_bar_rect(area: Rect) -> Rect {
    area.shrink2(vec2(0.0, SCROLLBAR_END_INSET))
}
/// A right-hand page that scrolls: the scroll area covers the page from its
/// rule to its far edge and from top to bottom, so that content passes under every edge of the page and the scroll
/// bar sits on the page's right edge; the padding of the page is part of what scrolls. `lift` moves the content down
/// while a page fades in.
pub(crate) fn detail_page(
    ui: &mut egui::Ui,
    page: Rect,
    lift: f32,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let area = Rect::from_min_max(pos2(page.left() + COLUMN_RULE, page.top() + lift), page.max);
    let mut body = ui.new_child(egui::UiBuilder::new().id_salt("detail-page").max_rect(area));
    body.set_clip_rect(page.intersect(ui.clip_rect()));
    egui::ScrollArea::vertical()
        .id_salt(id_salt)
        .auto_shrink([false, false])
        .scroll_bar_rect(scroll_bar_rect(area))
        .show(&mut body, |ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
            ui.add_space(DETAIL_TOP_PAD);
            egui::Frame::new().inner_margin(egui::Margin::symmetric(tokens::DETAIL_PAD as i8, 0)).show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
                add_contents(ui);
            });
            ui.add_space(DETAIL_BOTTOM_PAD);
        });
}

/// Whether the detail page remembered under `slot` shows another subject than in the frame before; a page that fades
/// its content in does so then.
pub(crate) fn subject_changed(ui: &egui::Ui, slot: Id, subject: Id) -> bool {
    ui.ctx().data_mut(|data| {
        let changed = data.get_temp::<Id>(slot) != Some(subject);
        if changed {
            data.insert_temp(slot, subject);
        }
        changed
    })
}

fn round(ui: &egui::Ui, point: egui::Pos2) -> egui::Pos2 {
    let ppp = ui.ctx().pixels_per_point();
    pos2((point.x * ppp).round() / ppp, (point.y * ppp).round() / ppp)
}
/// `rect` with its corners on whole physical pixels, so a selection bar at a row's left edge is as crisp as the one
/// that follows a column rule.
pub(crate) fn snap(ui: &egui::Ui, rect: egui::Rect) -> egui::Rect {
    egui::Rect::from_min_max(round(ui, rect.min), round(ui, rect.max))
}

/// Where the content of a scrolled list begins while the list is at its start. egui puts it on a whole physical pixel, so
/// a heading that stays there has to use this top instead of the list's own, or its text moves by a pixel when the list
/// starts to scroll.
pub(crate) fn list_top(ui: &egui::Ui) -> f32 {
    ui.clip_rect().top().round_to_pixels(ui.pixels_per_point()).round_ui()
}

/// The panel rectangle in logical viewport coordinates.
pub(crate) fn panel(size: Vec2) -> Rect {
    Rect::from_min_max(
        pos2(tokens::PANEL_INSET_X, tokens::PANEL_INSET_TOP),
        pos2(size.x - tokens::PANEL_INSET_X, size.y - tokens::PANEL_INSET_BOTTOM),
    )
}
/// Head, spread, and foot rectangles inside the panel, in that order.
pub(crate) fn regions(panel: Rect) -> [Rect; 3] {
    let left = panel.left() + tokens::STROKE_RIM + tokens::PANEL_PAD_X;
    let right = panel.right() - tokens::STROKE_RIM - tokens::PANEL_PAD_X;
    let top = panel.top() + tokens::STROKE_RIM + tokens::PANEL_PAD_TOP;
    let bottom = panel.bottom() - tokens::STROKE_RIM - tokens::PANEL_PAD_BOTTOM;
    let head = Rect::from_min_max(pos2(left, top), pos2(right, top + tokens::HEAD));
    let foot = Rect::from_min_max(pos2(left, bottom - tokens::FOOT), pos2(right, bottom));
    let spread = Rect::from_min_max(pos2(left, head.bottom() + tokens::GAP), pos2(right, foot.top() - tokens::GAP));
    [head, spread, foot]
}
/// Settings rail width, growing only above 100% text size.
pub(crate) fn rail(text: f32) -> f32 {
    tokens::RAIL * text.max(1.0)
}
/// Width of the logical viewport the menu is laid out in, from the width of its spread: the panel's insets, its rim and
/// its padding are the rest. The detail widths are shares of this width.
pub(crate) fn viewport_width(spread: Rect) -> f32 {
    spread.width() + 2.0 * (tokens::PANEL_INSET_X + tokens::STROKE_RIM + tokens::PANEL_PAD_X)
}
/// Detail width for Settings, based on logical viewport width.
pub(crate) fn settings_detail(width: f32) -> f32 {
    (width * tokens::DETAIL_SHARE).clamp(tokens::DETAIL_MIN, tokens::DETAIL_MAX)
}
/// Detail width for Saves or Mods, based on logical viewport width.
pub(crate) fn other_detail(width: f32) -> f32 {
    (width * tokens::DETAIL2_SHARE).clamp(tokens::DETAIL2_MIN, tokens::DETAIL2_MAX)
}
/// Whether the measured label and value must occupy separate lines.
pub(crate) fn two_line(label: f32, value: f32, gap: f32, width: f32) -> bool {
    label + value + gap > width
}
/// Least height of a settings row that carries its value on a second line.
const TWO_LINE_MIN: f32 = 40.0;
/// Padding above the label and below the value of a two-line settings row.
pub(crate) const TWO_LINE_PAD: f32 = 4.0;
/// Space between the label and the value of a two-line settings row.
const TWO_LINE_GAP: f32 = 1.0;
/// Height of the lines of a two-line row (label, value) with their padding and gap.
pub(crate) fn two_line_content(label: f32, value: f32) -> f32 {
    2.0 * TWO_LINE_PAD + TWO_LINE_GAP + label + value
}
/// Size of a settings row: `tokens::ROW` scaled with the text. A row with its value on a second line holds both
/// lines (the heights of their galleys) and is never lower than 40, so it grows with the text instead of overlapping.
pub(crate) fn row_size(width: f32, text: f32, lines: Option<(f32, f32)>) -> Vec2 {
    let one = tokens::ROW * text;
    vec2(width, lines.map_or(one, |(label, value)| one.max(TWO_LINE_MIN).max(two_line_content(label, value))))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn geometry_matches_design() {
        assert_eq!(panel(vec2(640.0, 480.0)), Rect::from_min_max(pos2(14.0, 24.0), pos2(626.0, 468.0)));
        assert_eq!(rail(0.85), 112.0);
        assert!((rail(1.3) - 145.6).abs() < 0.001);
        assert_eq!(settings_detail(640.0), 256.0);
        let [_, spread, _] = regions(panel(vec2(640.0, 480.0)));
        assert_eq!(viewport_width(spread), 640.0, "the spread's width gives back the viewport's");
        assert!((other_detail(640.0) - 294.4).abs() < 0.001);
        assert!(!two_line(50.0, 42.0, 8.0, 100.0));
        assert!(two_line(50.0, 43.0, 8.0, 100.0));
    }
    #[test]
    fn a_two_line_row_grows_with_its_text() {
        let height = |text: f32, label: f32, value: f32| row_size(100.0, text, Some((label, value))).y;
        assert_eq!(height(1.0, 15.5, 15.2), 40.0, "the least height holds at the design's size");
        for text in [0.55, 0.85, 1.0, 1.15, 1.3] {
            let (label, value) = (15.5 * text, 15.2 * text);
            assert!(
                height(text, label, value) >= label + value + 2.0 * TWO_LINE_PAD + TWO_LINE_GAP,
                "the two lines fit at text size {text}"
            );
        }
        assert_eq!(row_size(100.0, 1.3, None).y, 27.0 * 1.3, "a one-line row follows the text size only");
    }
}
