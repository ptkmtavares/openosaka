//! Header, footer and inline actions.
use crate::{
    tokens,
    view::{
        icons, shapes,
        style::{Style, Tone},
        widgets::{
            self,
            cards::{self},
            controls,
        },
    },
};
use egui::{Align2, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};

/// Header eye button. The caller tracks pointer or keyboard hold state.
pub(crate) fn eye(ui: &mut Ui, style: &Style, label: &str) -> Response {
    let p = style.palette;
    let (rect, response) = ui.allocate_exact_size(vec2(25.0, 25.0), Sense::click());
    shapes::fill(ui.painter(), rect, 12.5, if response.hovered() { p.frame2 } else { p.tab_idle });
    ui.painter().rect_stroke(rect, 12.5, Stroke::new(2.0, p.rim), StrokeKind::Inside);
    icons::paint_icon(ui.painter(), Rect::from_center_size(rect.center(), vec2(14.0, 14.0)), icons::EYE, p.on_tab, 1.0);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    response
}

/// Horizontal space a hint's key cap adds around its text: padding 4 and border 1.5 each side. Source: the menu design.
const KEY_PAD: f32 = 11.0;
/// Gap between a key cap and its label. Source: the menu design.
const KEY_LABEL_GAP: f32 = 3.0;
/// Gap between two hints. Source: the menu design.
const HINT_GAP: f32 = 10.0;
/// Draws the footer key hints centred in the available width. Only the hints that fit on one line are drawn, as the
/// design wraps the rest out of its clipped row.
pub(crate) fn foot_hints(ui: &mut Ui, style: &Style, hints: &[(&str, &str)]) -> Response {
    let ink = style.palette.on_frame;
    let height = 15.0 * style.text;
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let mut laid = Vec::with_capacity(hints.len());
    let mut total = 0.0;
    for (key, label) in hints {
        let key_galley = style.galley(ui, key, &tokens::HINT_KEY, ink, f32::INFINITY);
        let label_galley = style.galley(ui, label, &tokens::HINT, ink, f32::INFINITY);
        let width = key_galley.size().x + KEY_PAD + KEY_LABEL_GAP + label_galley.size().x;
        let next = total + if laid.is_empty() { 0.0 } else { HINT_GAP } + width;
        if next > rect.width() {
            break;
        }
        total = next;
        laid.push((key_galley, label_galley));
    }
    // Only the width is limited: a key cap is taller than the row, and its rim must not be cut.
    let painter = ui.painter().with_clip_rect(rect.expand2(vec2(0.0, KEY_RIM_ROOM)));
    let mut x = rect.center().x - total / 2.0;
    for (key_galley, label_galley) in laid {
        let key_rect = Rect::from_min_size(
            pos2(x, rect.center().y - key_galley.size().y / 2.0 - 0.75),
            vec2(key_galley.size().x + KEY_PAD, key_galley.size().y + 1.5),
        );
        painter.rect_stroke(key_rect, 4.0, Stroke::new(tokens::STROKE_THIN, ink), StrokeKind::Inside);
        painter.galley_with_override_text_color(
            pos2(key_rect.left() + KEY_PAD / 2.0, rect.center().y - key_galley.size().y / 2.0),
            key_galley,
            ink,
        );
        x = key_rect.right() + KEY_LABEL_GAP;
        painter.galley_with_override_text_color(
            pos2(x, rect.center().y - label_galley.size().y / 2.0),
            label_galley.clone(),
            ink,
        );
        x += label_galley.size().x + HINT_GAP;
    }
    response
}

/// A toast with its semantic icon.
pub(crate) fn toast_tone(
    ui: &mut Ui,
    style: &Style,
    text: &str,
    undo: Option<&str>,
    tone: Tone,
) -> (Response, Option<Response>) {
    let p = style.palette;
    let g = style.galley(ui, text, &tokens::BUTTON, p.toast_ink, (ui.available_width() - 100.0).max(1.0));
    let action = undo.map(|label| style.galley(ui, label, &tokens::BUTTON, p.toast_link, f32::INFINITY));
    let extra = action.as_ref().map_or(0.0, |g| g.size().x + 9.0);
    let (rect, response) = ui.allocate_exact_size(g.size() + vec2(49.0 + extra, 12.0), Sense::hover());
    shapes::toast_rings(ui.painter(), rect, rect.height() / 2.0, p.rim, p.card, p.toast);
    icons::paint_icon(
        ui.painter(),
        Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(12.0, 12.0)),
        if matches!(tone, Tone::Info) { icons::INFO } else { icons::CHECK },
        if matches!(tone, Tone::Info) { p.toast_info } else { p.toast_ok },
        1.0,
    );
    ui.painter().galley(rect.min + vec2(35.0, 6.0), g, p.toast_ink);
    let action_response = action.zip(undo).map(|(g, label)| {
        let r = Rect::from_center_size(pos2(rect.right() - 14.0 - g.size().x / 2.0, rect.center().y), g.size());
        let action_response = ui.interact(r, response.id.with("undo"), Sense::click());
        ui.painter().galley_with_override_text_color(r.min, g, p.toast_link);
        ui.painter().line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, p.toast_link));
        action_response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
        action_response
    });
    (response, action_response)
}

/// A note with a semantic icon and an optional action link.
pub(crate) fn note(
    ui: &mut Ui,
    style: &Style,
    text: &str,
    tone: Tone,
    action: Option<&str>,
) -> (Response, Option<Response>) {
    note_with(ui, style, text, tone, action.map(|label| (label, false)))
}

/// A note whose action is a raised button, such as "Turn on ...".
pub(crate) fn note_button(
    ui: &mut Ui,
    style: &Style,
    text: &str,
    tone: Tone,
    action: &str,
) -> (Response, Option<Response>) {
    note_with(ui, style, text, tone, Some((action, true)))
}

/// Padding of a note around its content (7 and 9).
const NOTE_PAD: egui::Vec2 = vec2(9.0, 7.0);
/// Size of a note's icon. Source: the menu design.
const NOTE_ICON: f32 = 14.0;
/// Gap between a note's columns. Source: the menu design.
const NOTE_GAP: f32 = 6.0;
/// Margin below a note, part of the space the note allocates. Source: the menu design.
const NOTE_MARGIN: f32 = 9.0;
/// Vertical room, on both sides of the hint row, in which a key cap may be painted.
const KEY_RIM_ROOM: f32 = 4.0;
/// How far a note's text is moved down, in em: measured against the design, whose ink centre sits that much
/// lower in its line than egui's.
const NOTE_TEXT_DROP: f32 = 0.06;

fn note_with(
    ui: &mut Ui,
    style: &Style,
    text: &str,
    tone: Tone,
    action: Option<(&str, bool)>,
) -> (Response, Option<Response>) {
    let (ink, bg) = style.tone(tone);
    let p = style.palette;
    let action_galley = action.map(|(label, button)| {
        let (ty, colour) = if button { (&tokens::BUTTON, p.ink) } else { (&tokens::LINK, p.ink) };
        (style.galley(ui, label, ty, colour, f32::INFINITY), button)
    });
    let action_width =
        action_galley.as_ref().map_or(0.0, |(g, button)| NOTE_GAP + g.size().x + if *button { 24.0 } else { 0.0 });
    let width = ui.available_width();
    let text_width = (width - 2.0 * NOTE_PAD.x - NOTE_ICON - NOTE_GAP - action_width).max(1.0);
    let g = style.galley(ui, text, &tokens::NOTE, p.ink, text_width);
    let note_text = g.clone();
    // A link sits in a cell as tall as a line of the note's text, not as tall as its
    // own natural line.
    let line = tokens::NOTE.size * tokens::NOTE.line * style.text;
    let action_height = action_galley.as_ref().map_or(0.0, |(_, button)| if *button { tokens::BUTTON_H } else { line });
    let height = g.size().y.max(NOTE_ICON + 1.0).max(action_height) + 2.0 * NOTE_PAD.y;
    let (outer, response) = ui.allocate_exact_size(vec2(width, height + NOTE_MARGIN), Sense::hover());
    let rect = Rect::from_min_size(outer.min, vec2(width, height));
    ui.painter().rect_filled(rect, 8.0, bg);
    icons::paint_icon(
        ui.painter(),
        Rect::from_min_size(rect.min + vec2(NOTE_PAD.x, NOTE_PAD.y + 1.0), vec2(NOTE_ICON, NOTE_ICON)),
        match tone {
            Tone::Info => icons::INFO,
            Tone::Warn => icons::WARN,
            Tone::Danger => icons::STOP,
            Tone::Ok => icons::CHECK,
        },
        ink,
        1.0,
    );
    // egui counts the font's line gap as part of the glyph box and the browser splits it around the line, which puts
    // the ink a little higher here than in the design.
    let drop = NOTE_TEXT_DROP * tokens::NOTE.size * style.text;
    ui.painter().galley(rect.min + vec2(NOTE_PAD.x + NOTE_ICON + NOTE_GAP, NOTE_PAD.y + drop), g, p.ink);
    let action_response = action_galley.zip(action).map(|((g, button), (label, _))| {
        let size = if button { vec2(g.size().x + 24.0, tokens::BUTTON_H) } else { g.size() };
        let mut r = Rect::from_center_size(pos2(rect.right() - NOTE_PAD.x - size.x / 2.0, rect.center().y), size);
        if !button {
            // On a single line the link shares the text's baseline; on several it is centred beside them.
            let baseline = |galley: &egui::Galley| {
                (galley.rows.len() == 1)
                    .then(|| {
                        galley.rows.first().and_then(|row| row.glyphs.first().map(|glyph| row.pos.y + glyph.pos.y))
                    })
                    .flatten()
            };
            if let (Some(text_base), Some(link_base)) = (baseline(&note_text), baseline(&g)) {
                r = r.translate(vec2(0.0, rect.top() + NOTE_PAD.y + drop + text_base - link_base - r.top()));
            }
        }
        if button {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r));
            widgets::button(&mut child, style, label, widgets::ButtonKind::Raised, true, false)
        } else {
            let result = ui.interact(r, response.id.with("action"), Sense::click());
            controls::paint_link(ui, r, g, p.ink);
            result.widget_info(|| WidgetInfo::labeled(Role::Link, true, label));
            result
        }
    });
    (response, action_response)
}

/// Size of a sticker cell and the gap between two (40 and 4). Source: the menu design.
const STICKER_CELL: f32 = 40.0;
/// Gap between stickers.
const STICKER_GAP: f32 = 4.0;
/// Padding of the sticker row: top 4, sides 6, bottom 3. Source: the menu design.
const STICKERS_PAD: egui::Vec2 = vec2(6.0, 4.0);
/// Bottom padding of the sticker row.
const STICKERS_PAD_BOTTOM: f32 = 3.0;
/// Margin below the sticker row, so that what follows does not touch its hover fill. Source: the menu design.
const STICKERS_MARGIN: f32 = 10.0;

/// How many stickers a row of `width` holds.
fn stickers_per_row(width: f32) -> usize {
    (((width - 2.0 * STICKERS_PAD.x + STICKER_GAP) / (STICKER_CELL + STICKER_GAP)) as usize).max(1)
}

/// How many of `total` stickers a row of `width` shows on its first line: all when they fit, else one cell fewer than
/// the row holds, which the `+n` bubble takes; never fewer than one.
pub(crate) fn visible_stickers(total: usize, width: f32) -> usize {
    let fits = stickers_per_row(width);
    if total <= fits { total } else { fits.saturating_sub(1).max(1) }
}

/// Paints the row of stickers with its `+n` bubble and, when `all` is given, the right-aligned underlined
/// "See all" link on a line of its own. Stickers wrap to further lines. The whole row is
/// one click target.
pub(crate) fn sticker_row_all(
    ui: &mut Ui,
    style: &Style,
    stickers: &[(cards::StickerArt, f32)],
    more: usize,
    label: &str,
    all: Option<&str>,
) -> Response {
    let p = style.palette;
    let width = ui.available_width();
    let per_row = stickers_per_row(width);
    let cells = stickers.len() + usize::from(more > 0);
    let rows = cells.div_ceil(per_row).max(1);
    let link = all.map(|text| style.galley(ui, text, &tokens::LINK, p.info, f32::INFINITY));
    let grid_height = rows as f32 * STICKER_CELL + (rows - 1) as f32 * STICKER_GAP;
    let link_height = link.as_ref().map_or(0.0, |g| STICKER_GAP + g.size().y);
    let height = (STICKERS_PAD.y + grid_height + link_height + STICKERS_PAD_BOTTOM).max(44.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    ui.add_space(STICKERS_MARGIN);
    if response.hovered() {
        ui.painter().rect_filled(rect, 12.0, p.hover);
    }
    let cell = |index: usize| {
        let (row, column) = (index / per_row, index % per_row);
        Rect::from_min_size(
            rect.min
                + vec2(
                    STICKERS_PAD.x + column as f32 * (STICKER_CELL + STICKER_GAP),
                    STICKERS_PAD.y + row as f32 * (STICKER_CELL + STICKER_GAP),
                ),
            vec2(STICKER_CELL, STICKER_CELL),
        )
    };
    let painter = ui.painter().with_clip_rect(rect);
    for (i, (art, hover)) in stickers.iter().enumerate() {
        cards::sticker(&painter, style, cell(i), *art, *hover, i % 2 == 1, false);
    }
    if more > 0 {
        let r = cell(stickers.len());
        shapes::dashed_rim(&painter, r, STICKER_CELL / 2.0, Stroke::new(2.0, p.line));
        painter.text(
            r.center(),
            Align2::CENTER_CENTER,
            format!("+{more}"),
            egui::FontId::new(tokens::STICKER_MORE_SIZE * style.text, tokens::CODE.face.family()),
            p.ink3,
        );
    }
    if let Some(g) = link {
        let r = Rect::from_min_size(
            pos2(rect.right() - STICKERS_PAD.x - g.size().x, rect.bottom() - STICKERS_PAD_BOTTOM - g.size().y),
            g.size(),
        );
        controls::paint_link(ui, r, g, p.info);
    }
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_preview_is_silent_even_over_its_stickers() {
        let context = egui::Context::default();
        let style = Style { palette: &tokens::LIGHT, text: 1.0, reduced_motion: true, now: std::time::Instant::now() };
        let stickers = [(cards::StickerClass::Room.into(), 0.0); 2];
        let frame = |position: Option<egui::Pos2>| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(360.0, 200.0))),
                events: position.into_iter().map(egui::Event::PointerMoved).collect(),
                ..Default::default()
            };
            let mut hit = None;
            let mut output = context.run_ui(input, |ui| {
                let row = sticker_row_all(ui, &style, &stickers, 1, "Items", Some("See all"));
                hit = Some((row.rect, row.hovered()));
            });
            output.textures_delta.clear();
            let (rect, hovered) = hit.expect("preview row drawn");
            (rect, hovered, cards::take_sticker_hover(&context))
        };
        let (row, _, _) = frame(None);
        let first = row.min + STICKERS_PAD + vec2(STICKER_CELL / 2.0, STICKER_CELL / 2.0);
        let stride = vec2(STICKER_CELL + STICKER_GAP, 0.0);
        for pointer in [first, first + stride, first + stride * 2.0, row.right_bottom() - vec2(20.0, 8.0)] {
            let (_, hovered, candidate) = frame(Some(pointer));
            assert!(hovered, "the preview remains one hover target at {pointer:?}");
            assert!(candidate.is_none(), "a grouped preview does not request hover audio");
        }
    }

    #[test]
    fn the_sticker_row_shows_what_its_width_holds_and_leaves_a_cell_for_the_counter() {
        // A cell is 40 wide with 4 between, and the row pads 6 on each side.
        let check = |total: usize, width: f32, shown: usize| {
            assert_eq!(visible_stickers(total, width), shown, "{total} in {width}")
        };
        check(78, 265.0, 4); // five cells fit: four stickers and the counter
        check(78, 495.0, 10); // eleven cells fit
        check(3, 265.0, 3); // all fit, no counter
        check(5, 265.0, 5); // exactly full: no counter
        check(6, 265.0, 4); // one more than fits: the counter takes the last cell
        check(78, 30.0, 1); // a row too narrow for one still shows one
        check(0, 265.0, 0);
    }
}
