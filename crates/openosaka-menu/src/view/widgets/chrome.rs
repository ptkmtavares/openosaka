//! Header save pill and pending ticket.
use crate::{
    tokens,
    view::{icons, shapes, style::Style, widgets},
};
use egui::{Align2, Pos2, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, emath::Rot2, pos2, vec2};

/// Gap between the parts of the save pill. Source: the menu design.
const PILL_GAP: f32 = 8.0;
/// Left padding of the save pill beside its border. Source: the menu design.
const PILL_PAD_LEFT: f32 = 3.0;
/// Right padding of the save pill beside its border. Source: the menu design.
const PILL_PAD_RIGHT: f32 = 11.0;
/// Horizontal padding of the pill's `Save` tag. Source: the menu design.
const TAG_PAD: f32 = 7.0;

/// How far the game of a save has got.
#[derive(Clone, Copy)]
pub(crate) enum Reached<'a> {
    /// The completion percent.
    Percent(&'a str),
    /// The game was finished: a stamp takes the place of the percent.
    Cleared,
}

/// The header's save-name pill with the numbers left out while the save's values are unknown.
pub(crate) fn save_pill_with(
    ui: &mut Ui,
    style: &Style,
    name: &str,
    tag: &str,
    numbers: Option<(&str, Reached<'_>)>,
) -> Response {
    let p = style.palette;
    let border = tokens::STROKE_CONTROL;
    let tag_g = style.galley(ui, tag, &tokens::FACT, p.ink2, f32::INFINITY);
    let numbers = numbers.map(|(money, reached)| {
        let percent = match reached {
            Reached::Percent(percent) => Some(style.galley(ui, percent, &tokens::CODE, p.ink2, f32::INFINITY)),
            Reached::Cleared => None,
        };
        (style.galley(ui, money, &tokens::CODE, p.money, f32::INFINITY), percent)
    });
    let reached_width = |percent: &Option<std::sync::Arc<egui::Galley>>| {
        percent.as_ref().map_or(shapes::STAMP, |percent| percent.size().x)
    };
    let name_g = style.galley(ui, name, &tokens::BUTTON, p.ink, f32::INFINITY);
    let numbers_width = numbers.as_ref().map_or(0.0, |(m, c)| 2.0 * PILL_GAP + m.size().x + reached_width(c));
    let fixed_width =
        2.0 * border + PILL_PAD_LEFT + PILL_PAD_RIGHT + tag_g.size().x + 2.0 * TAG_PAD + PILL_GAP + numbers_width;
    let width = (fixed_width + name_g.size().x).min(ui.available_width());
    let name_g = style.ellipsis(ui, name, &tokens::BUTTON, p.ink, (width - fixed_width).max(0.0));
    let (rect, response) = ui.allocate_exact_size(vec2(width, tokens::TAB_H), Sense::click());
    let radius = tokens::TAB_H / 2.0;
    shapes::fill(ui.painter(), rect, radius, if response.hovered() { p.hover } else { p.card });
    ui.painter().rect_stroke(rect, radius, Stroke::new(border, p.rim), StrokeKind::Inside);
    let tag_rect = Rect::from_min_size(
        pos2(rect.left() + border + PILL_PAD_LEFT, rect.center().y - tag_g.size().y / 2.0 - 1.0),
        vec2(tag_g.size().x + 2.0 * TAG_PAD, tag_g.size().y + 2.0),
    );
    ui.painter().rect_filled(tag_rect, tag_rect.height() / 2.0, p.subtle);
    ui.painter().galley(tag_rect.min + vec2(TAG_PAD, 1.0), tag_g, p.ink2);
    ui.painter().galley(pos2(tag_rect.right() + PILL_GAP, rect.center().y - name_g.size().y / 2.0), name_g, p.ink);
    let mut cleared = false;
    if let Some((money_g, percent)) = numbers {
        let reached_x = rect.right() - border - PILL_PAD_RIGHT - reached_width(&percent);
        let money_x = reached_x - PILL_GAP - money_g.size().x;
        match percent {
            Some(percent) => {
                ui.painter().galley(pos2(reached_x, rect.center().y - percent.size().y / 2.0), percent, p.ink2);
            }
            None => {
                cleared = true;
                shapes::stamp(ui.painter(), pos2(reached_x + shapes::STAMP / 2.0, rect.center().y), p.rose);
            }
        }
        ui.painter().galley(pos2(money_x, rect.center().y - money_g.size().y / 2.0), money_g, p.money);
    }
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    widgets::full_on_hover(response, cleared, || "Cleared".to_owned())
}

/// Height of the ticket's count chip. Source: the menu design.
const CHIP_H: f32 = 18.0;
/// Size of the ticket's icon. Source: the menu design.
const TICKET_ICON: f32 = 13.0;
/// Gap between the parts of the ticket. Source: the menu design.
const TICKET_GAP: f32 = 6.0;
/// Space before the first part: border 2 plus padding 7. Source: the menu design.
const TICKET_LEAD: f32 = 9.0;
/// Space after the label: padding 10 plus border 2. Source: the menu design.
const TICKET_TRAIL: f32 = 12.0;

/// The ticket's pose while it bumps: scale and angle in radians about its centre.
struct Pose {
    scale: f32,
    angle: f32,
}

/// Points of a rounded rectangle, every corner a quarter circle in eight steps, mapped through `map`.
fn rounded_points(rect: Rect, radius: f32, map: impl Fn(Pos2) -> Pos2) -> Vec<Pos2> {
    let centres = [
        pos2(rect.right() - radius, rect.top() + radius),
        pos2(rect.right() - radius, rect.bottom() - radius),
        pos2(rect.left() + radius, rect.bottom() - radius),
        pos2(rect.left() + radius, rect.top() + radius),
    ];
    let mut points = Vec::with_capacity(36);
    for (corner, centre) in centres.into_iter().enumerate() {
        for step in 0..=8 {
            let a = (-90.0 + corner as f32 * 90.0 + step as f32 * 11.25).to_radians();
            points.push(map(centre + vec2(a.cos(), a.sin()) * radius));
        }
    }
    points
}

/// A pending ticket. `bump` is progress through the ticket's bump or reduced outline. With nothing pending it is the
/// dashed "Everything applied" tag; otherwise a lipped card with the count chip, the restart icon and `label`.
pub(crate) fn ticket(ui: &mut Ui, style: &Style, label: &str, count: usize, bump: Option<f32>) -> Response {
    let p = style.palette;
    let pending = count > 0;
    let text = if pending { label } else { "Everything applied" };
    let ink = if pending { p.ink } else { p.on_frame };
    let g = style.galley(ui, text, &tokens::BUTTON, ink, f32::INFINITY);
    let chip_width = pending
        .then(|| style.galley(ui, &count.to_string(), &tokens::COUNT, p.on_count, f32::INFINITY).size().x)
        .map(|text_width| (text_width + 3.0).max(CHIP_H));
    let chip_space = chip_width.map_or(0.0, |w| w + TICKET_GAP);
    let width = TICKET_LEAD + chip_space + TICKET_ICON + TICKET_GAP + g.size().x + TICKET_TRAIL;
    let (rect, response) = ui.allocate_exact_size(vec2(width, tokens::PILL), Sense::click());
    let pose = match bump {
        Some(t) if pending && !style.reduced_motion => {
            let weight = if t < 0.4 { t / 0.4 } else { (1.0 - t) / 0.6 }.clamp(0.0, 1.0);
            Pose {
                scale: 1.0 + (tokens::BUMP_PEAK_SCALE - 1.0) * weight,
                angle: (tokens::BUMP_PEAK_DEG * weight).to_radians(),
            }
        }
        _ => Pose { scale: 1.0, angle: 0.0 },
    };
    let rotation = Rot2::from_angle(pose.angle);
    let centre = rect.center();
    let map = |q: Pos2| centre + rotation * ((q - centre) * pose.scale);
    let painter = ui.painter();
    if pending {
        if bump.is_some() && style.reduced_motion {
            painter.rect_stroke(
                rect.expand(3.0),
                tokens::RADIUS_FIELD + 3.0,
                Stroke::new(3.0, p.gold),
                StrokeKind::Inside,
            );
        }
        painter.add(egui::Shape::convex_polygon(
            rounded_points(shapes::lip_rect(rect, false), tokens::RADIUS_FIELD + tokens::LIP_SPREAD, map),
            p.rim,
            Stroke::NONE,
        ));
        painter.add(egui::Shape::convex_polygon(
            rounded_points(rect, tokens::RADIUS_FIELD, map),
            p.card,
            Stroke::new(tokens::STROKE_CONTROL * pose.scale, p.rim),
        ));
    } else {
        shapes::dashed_rim(painter, rect, tokens::RADIUS_FIELD, Stroke::new(tokens::STROKE_CONTROL, p.on_frame));
    }
    let mut x = rect.left() + TICKET_LEAD;
    if let Some(chip_width) = chip_width {
        let chip_rect = Rect::from_min_size(pos2(x, centre.y - CHIP_H / 2.0), vec2(chip_width, CHIP_H));
        painter.add(egui::Shape::convex_polygon(
            rounded_points(chip_rect, CHIP_H / 2.0, map),
            p.oak,
            Stroke::new(tokens::STROKE_THIN * pose.scale, p.rim),
        ));
        paint_text(painter, style, &tokens::COUNT, &count.to_string(), p.on_count, map(chip_rect.center()), &pose);
        x += chip_width + TICKET_GAP;
    }
    icons::paint_icon_rotated(
        painter,
        Rect::from_center_size(map(pos2(x + TICKET_ICON / 2.0, centre.y)), vec2(TICKET_ICON, TICKET_ICON) * pose.scale),
        if pending { icons::RESTART } else { icons::CHECK },
        ink,
        1.0,
        pose.angle,
    );
    x += TICKET_ICON + TICKET_GAP;
    paint_text(painter, style, &tokens::BUTTON, text, ink, map(pos2(x + g.size().x / 2.0, centre.y)), &pose);
    response
}

/// Paints `text` centred on `at`, scaled and turned with the ticket.
fn paint_text(
    painter: &egui::Painter,
    style: &Style,
    ty: &tokens::TypeStyle,
    text: &str,
    colour: egui::Color32,
    at: Pos2,
    pose: &Pose,
) {
    let font = style.font(ty);
    let galley =
        painter.layout_no_wrap(text.to_owned(), egui::FontId::new(font.size * pose.scale, font.family), colour);
    let top_left = at - galley.size() * 0.5;
    painter.add(
        egui::epaint::TextShape::new(top_left, galley, colour).with_angle_and_anchor(pose.angle, Align2::CENTER_CENTER),
    );
}
