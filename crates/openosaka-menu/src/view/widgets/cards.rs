//! Shelf stickers and list cards.
use crate::{
    tokens,
    view::{icons, shapes, style::Style},
};
use egui::{Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};

/// The artwork printed on a class sticker.
#[derive(Clone, Copy)]
pub(crate) enum StickerClass {
    /// Clothing.
    Clothes,
    /// Wearable accessory.
    Accessory,
    /// Room item.
    Room,
    /// Osaka's new television, the prize of a finished game.
    NewTelevision,
}
/// What is printed on a sticker: the picture of the item when a mod provides one, else the artwork of its class.
#[derive(Clone, Copy)]
pub(crate) struct StickerArt {
    /// The class artwork, for an item without a picture.
    pub(crate) class: StickerClass,
    /// The picture of the item.
    pub(crate) picture: Option<egui::TextureId>,
}
impl From<StickerClass> for StickerArt {
    fn from(class: StickerClass) -> Self {
        Self { class, picture: None }
    }
}
const HOVER_CANDIDATE: &str = "sticker-hover-candidate";

/// Takes the individual shelf tile under the pointer in this frame, if any.
pub(crate) fn take_sticker_hover(ctx: &egui::Context) -> Option<egui::Id> {
    ctx.data_mut(|data| data.remove_temp::<Option<egui::Id>>(egui::Id::unique(HOVER_CANDIDATE))).flatten()
}

/// Computes sticker hover progress from a page-owned tween.
/// `changed` is true only when hover or keyboard focus changes.
pub(crate) fn sticker_hover(
    tweens: &mut crate::motion::Tweens,
    id: egui::Id,
    active: bool,
    changed: bool,
    reduced: bool,
    now: std::time::Instant,
) -> f32 {
    if reduced {
        return 0.0;
    }
    if changed {
        tweens.start(id, tokens::STICKER_HOVER, now);
    }
    match tweens.value(id, now) {
        Some(t) => {
            if active {
                t
            } else {
                1.0 - t
            }
        }
        None => {
            if active {
                1.0
            } else {
                0.0
            }
        }
    }
}

/// Opacity of the class icon on a sticker. Source: the menu design.
const ICON_OPACITY: f32 = 0.6;
/// How a sticker is held: its size against its place, its turn in radians and the eased hover its shadow follows.
struct Pose {
    scale: f32,
    angle: f32,
    hover: f32,
}

/// Paints a paper class sticker in `rect`. `hover` is an eased value from zero to one.
pub(crate) fn sticker(
    painter: &egui::Painter,
    style: &Style,
    rect: Rect,
    art: StickerArt,
    hover: f32,
    reverse: bool,
    dormant: bool,
) {
    let pose = Pose {
        scale: 1.0 + (tokens::STICKER_SCALE - 1.0) * hover,
        angle: tokens::STICKER_DEG.to_radians() * hover * if reverse { 1.0 } else { -1.0 },
        hover,
    };
    paint_sticker(painter, style, rect.translate(vec2(0.0, -tokens::STICKER_LIFT * hover)), art, &pose, dormant);
}

/// Paints a sticker stuck in `rect` for good, turned by `degrees` clockwise.
pub(crate) fn stuck_sticker(painter: &egui::Painter, style: &Style, rect: Rect, art: StickerArt, degrees: f32) {
    paint_sticker(painter, style, rect, art, &Pose { scale: 1.0, angle: degrees.to_radians(), hover: 0.0 }, false);
}

fn paint_sticker(painter: &egui::Painter, style: &Style, rect: Rect, art: StickerArt, pose: &Pose, dormant: bool) {
    let p = style.palette;
    let &Pose { scale, angle, hover } = pose;
    let center = rect.center();
    if let (Some(texture), false) = (art.picture, dormant) {
        picture(painter, texture, Rect::from_center_size(center, rect.size() * scale), angle, hover, p.rim);
        return;
    }
    let class = art.class;
    let radius = rect.width().min(rect.height()) * 0.3075 * scale;
    let alpha = if dormant { 0.45 } else { 1.0 };
    let paper = if dormant { egui::Color32::from_gray(245) } else { tokens::fixed::PAPER };
    let rim = if dormant { egui::Color32::from_gray(48) } else { p.rim };
    painter.circle_filled(center + vec2(1.5 + 1.5 * hover, 1.5 + 2.5 * hover), radius, rim.gamma_multiply(alpha));
    painter.circle_filled(center, radius, paper.gamma_multiply(alpha));
    painter.circle_stroke(center, radius, Stroke::new(1.6 * 0.82 * scale, rim.gamma_multiply(alpha)));
    let icon = match class {
        StickerClass::Clothes => icons::DRESS,
        StickerClass::Accessory => icons::CAP,
        StickerClass::Room => icons::HOUSE,
        StickerClass::NewTelevision => icons::TELEVISION,
    };
    icons::paint_icon_rotated(
        painter,
        Rect::from_center_size(center, vec2(radius * 1.25, radius * 1.25)),
        icon,
        // The class icon is `onGold` at 60% opacity over the paper disc: one flat colour, so that the strokes of the
        // icon do not darken where they cross.
        paper
            .lerp_to_gamma(if dormant { egui::Color32::from_gray(64) } else { tokens::fixed::ON_GOLD }, ICON_OPACITY)
            .gamma_multiply(alpha),
        1.0,
        angle,
    );
}

/// Offset of the hard shadow of a picture at rest and when lifted. Source: the menu design.
const PICTURE_SHADOW: [egui::Vec2; 2] = [vec2(1.5, 1.5), vec2(3.0, 4.0)];
/// Paints an item's picture filling `rect`, turned by `angle` about its centre, over a hard shadow in the rim colour
/// that follows the picture's outline.
fn picture(painter: &egui::Painter, texture: egui::TextureId, rect: Rect, angle: f32, hover: f32, rim: egui::Color32) {
    let offset = PICTURE_SHADOW[0] + (PICTURE_SHADOW[1] - PICTURE_SHADOW[0]) * hover;
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let turn = egui::emath::Rot2::from_angle(angle);
    let mut mesh = egui::Mesh::with_texture(texture);
    for (at, tint) in [(rect.translate(offset), rim), (rect, egui::Color32::WHITE)] {
        let first = mesh.vertices.len();
        mesh.add_rect_with_uv(at, whole, tint);
        for vertex in &mut mesh.vertices[first..] {
            vertex.pos = rect.center() + turn * (vertex.pos - rect.center());
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Shelf tile display state.
pub(crate) struct ShelfTile<'a> {
    /// Item name.
    pub(crate) name: &'a str,
    /// Formatted price.
    pub(crate) price: &'a str,
    /// What its sticker shows.
    pub(crate) art: StickerArt,
    /// Whether the item is dormant.
    pub(crate) dormant: bool,
    /// Eased hover progress.
    pub(crate) hover: f32,
    /// Tilt in the opposite direction.
    pub(crate) reverse: bool,
}
/// Top of a shelf tile's name: padding 8, sticker 52, its margin 3 and the grid gap 1. Source: the menu design.
const TILE_NAME_TOP: f32 = 64.0;
/// A shelf tile. The caller owns its hover tween and action.
pub(crate) fn shelf_tile(ui: &mut Ui, style: &Style, tile: &ShelfTile<'_>) -> Response {
    let ShelfTile { name, price, art, dormant, hover, reverse } = *tile;
    let line_height = tokens::TILE_NAME.line * tokens::TILE_NAME.size * style.text;
    let price_height = tokens::COUNT.line * tokens::COUNT.size * style.text;
    let height = TILE_NAME_TOP + 2.0 * line_height + 1.0 + price_height + 6.0;
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width().max(0.0), height), Sense::click());
    let p = style.palette;
    if response.hovered() {
        ui.painter().rect_filled(rect, 12.0, p.hover);
        ui.ctx().data_mut(|data| data.insert_temp(egui::Id::unique(HOVER_CANDIDATE), Some(response.id)));
    }
    let artwork = Rect::from_center_size(pos2(rect.center().x, rect.top() + 34.0), vec2(52.0, 52.0));
    sticker(ui.painter(), style, artwork, art, hover, reverse, dormant);
    let text_rect = Rect::from_min_size(
        pos2(rect.left() + 4.0, rect.top() + TILE_NAME_TOP),
        vec2((rect.width() - 8.0).max(0.0), 2.0 * line_height),
    );
    let mut job = egui::text::LayoutJob::default();
    job.append(name, 0.0, style.format(&tokens::TILE_NAME, p.ink));
    job.wrap.max_width = text_rect.width();
    job.wrap.max_rows = 2;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    job.halign = egui::Align::Center;
    let g = ui.fonts_mut(|fonts| fonts.layout_job(job));
    ui.painter().with_clip_rect(text_rect).galley(pos2(rect.center().x, text_rect.top()), g, p.ink);
    let (price_style, price_colour) = if dormant { (&tokens::HINT, p.ink3) } else { (&tokens::COUNT, p.money) };
    let price_galley = style.ellipsis(ui, price, price_style, price_colour, text_rect.width());
    ui.painter().galley(
        pos2(rect.center().x - price_galley.size().x / 2.0, rect.bottom() - 6.0 - price_galley.size().y),
        price_galley,
        price_colour,
    );
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    response
}

/// Drop indicator position on a mod row.
#[derive(Clone, Copy)]
pub(crate) enum DropSide {
    /// No drop target.
    None,
    /// Insertion before the row.
    Before,
    /// Insertion after the row.
    After,
}
/// Colour treatment for a save or mod status pill.
#[derive(Clone, Copy)]
pub(crate) enum PillKind {
    /// A next-start change.
    Next,
    /// Warning.
    Warn,
    /// Error.
    Danger,
    /// Successful state.
    Ok,
    /// Neutral state.
    Muted,
}
/// A status pill supplied by the page.
pub(crate) struct Pill<'a> {
    /// Visible status.
    pub(crate) text: &'a str,
    /// Colour treatment.
    pub(crate) kind: PillKind,
}
/// Height of a status pill. Source: the menu design.
const PILL_H: f32 = 16.0;
/// Size of a pill's icon. Source: the menu design.
const PILL_ICON: f32 = 9.0;
/// Gap between a pill's icon and its text. Source: the menu design.
const PILL_GAP: f32 = 3.0;
/// Ink and fill of a pill kind.
fn pill_colours(style: &Style, kind: PillKind) -> (egui::Color32, egui::Color32) {
    let p = style.palette;
    match kind {
        PillKind::Next => (p.oak, egui::Color32::TRANSPARENT),
        PillKind::Warn => (p.warn, p.warn_bg),
        PillKind::Danger => (p.danger, p.danger_bg),
        PillKind::Ok => (p.sage, p.ok_bg),
        PillKind::Muted => (p.ink2, p.subtle),
    }
}
/// A pill whose text is cut with an ellipsis so that the pill is at most `max_width` wide, for a line that shrinks its
/// pill and its text together.
pub(crate) fn pill_clipped(ui: &mut Ui, style: &Style, text: &str, kind: PillKind, max_width: f32) -> Response {
    let g = style.ellipsis(ui, text, &tokens::PILL_TEXT, pill_colours(style, kind).0, pill_text_room(max_width, kind));
    let (rect, response) = ui.allocate_exact_size(vec2(pill_width(g.size().x, kind, false), PILL_H), Sense::hover());
    paint_pill(ui.painter(), style, rect, g, kind, None);
    response
}

/// The width a pill of `kind` leaves its text when the pill is `width` wide.
fn pill_text_room(width: f32, kind: PillKind) -> f32 {
    (width - pill_width(0.0, kind, false)).max(0.0)
}

/// The width of the pill [`pill`] draws for `text`.
pub(crate) fn pill_natural_width(ui: &Ui, style: &Style, text: &str, kind: PillKind) -> f32 {
    pill_width(
        style.galley(ui, text, &tokens::PILL_TEXT, pill_colours(style, kind).0, f32::INFINITY).size().x,
        kind,
        false,
    )
}

/// Width of a pill around `text_width`: padding 6 and, for a next-start pill, its 1.5 border.
fn pill_width(text_width: f32, kind: PillKind, icon: bool) -> f32 {
    let border = if matches!(kind, PillKind::Next) { 3.0 } else { 0.0 };
    text_width + 12.0 + border + if icon { PILL_ICON + PILL_GAP } else { 0.0 }
}
/// Paints a pill in `rect`; `galley` was laid out in the kind's ink.
fn paint_pill(
    painter: &egui::Painter,
    style: &Style,
    rect: Rect,
    galley: std::sync::Arc<egui::Galley>,
    kind: PillKind,
    icon: Option<&[icons::Part]>,
) {
    let (ink, fill) = pill_colours(style, kind);
    painter.rect_filled(rect, PILL_H / 2.0, fill);
    if matches!(kind, PillKind::Next) {
        shapes::dashed_rim(painter, rect, PILL_H / 2.0, Stroke::new(tokens::STROKE_THIN, ink));
    }
    let content = galley.size().x + if icon.is_some() { PILL_ICON + PILL_GAP } else { 0.0 };
    let mut x = rect.center().x - content / 2.0;
    if let Some(icon) = icon {
        let target = Rect::from_center_size(pos2(x + PILL_ICON / 2.0, rect.center().y), vec2(PILL_ICON, PILL_ICON));
        icons::paint_icon(painter, target, icon, ink, 1.0);
        x += PILL_ICON + PILL_GAP;
    }
    painter.galley_with_override_text_color(pos2(x, rect.center().y - galley.size().y / 2.0), galley, ink);
}
/// A status pill laid out inline, with an optional icon before its text.
pub(crate) fn pill(ui: &mut Ui, style: &Style, text: &str, kind: PillKind, icon: Option<&[icons::Part]>) -> Response {
    let g = style.galley(ui, text, &tokens::PILL_TEXT, pill_colours(style, kind).0, f32::INFINITY);
    let (rect, response) =
        ui.allocate_exact_size(vec2(pill_width(g.size().x, kind, icon.is_some()), PILL_H), Sense::hover());
    paint_pill(ui.painter(), style, rect, g, kind, icon);
    response
}
fn status_pill(
    ui: &Ui,
    painter: &egui::Painter,
    style: &Style,
    right: egui::Pos2,
    pill: &Pill<'_>,
    icon: Option<&[icons::Part]>,
) -> f32 {
    let g = style.galley(ui, pill.text, &tokens::PILL_TEXT, pill_colours(style, pill.kind).0, f32::INFINITY);
    let width = pill_width(g.size().x, pill.kind, icon.is_some());
    let rect = Rect::from_center_size(right - vec2(width / 2.0, 0.0), vec2(width, PILL_H));
    paint_pill(painter, style, rect, g, pill.kind, icon);
    width
}

/// State supplied when painting a mod row.
pub(crate) struct ModRow<'a> {
    /// Visible display name.
    pub(crate) name: &'a str,
    /// Version string.
    pub(crate) version: &'a str,
    /// Ordering label.
    pub(crate) order: &'a str,
    /// Optional state pill.
    pub(crate) state: Option<Pill<'a>>,
    /// Selected row.
    pub(crate) selected: bool,
    /// Enabled switch state.
    pub(crate) enabled: bool,
    /// Eased switch position.
    pub(crate) knob: f32,
    /// Dragged row opacity.
    pub(crate) dragging: bool,
    /// Whether the drag grip shows: only a mod that is on, while the list is neither searched nor filtered.
    pub(crate) grip: bool,
    /// Drop indicator.
    pub(crate) drop: DropSide,
    /// Flash progress, with zero at the start.
    pub(crate) flash: Option<f32>,
    /// Use an outline instead of flash animation.
    pub(crate) reduced: bool,
}
/// Paints a mod row whose state pill carries an icon before its text, such as the warning of "Needs rebuild" or
/// the stop sign of "Left out".
pub(crate) fn mod_row_icon(
    ui: &mut Ui,
    style: &Style,
    row: &ModRow<'_>,
    state_icon: Option<&[icons::Part]>,
) -> (Response, Response) {
    let p = style.palette;
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), tokens::MOD_ROW), Sense::click());
    let mut painter = ui.painter().clone();
    painter.multiply_opacity(if row.dragging { 0.4 } else { 1.0 });
    let base = if row.selected {
        p.sel
    } else if response.hovered() {
        p.hover
    } else {
        p.card
    };
    let fill = if let Some(t) = row.flash.filter(|_| !row.reduced) {
        let a = egui::Rgba::from(p.gold);
        let b = egui::Rgba::from(base);
        egui::Color32::from(a * (1.0 - t.clamp(0.0, 1.0)) + b * t.clamp(0.0, 1.0))
    } else {
        base
    };
    painter.rect_filled(rect, 0.0, fill);
    if row.selected {
        painter.rect_filled(
            Rect::from_min_max(rect.min + vec2(0.0, 5.0), pos2(rect.left() + 3.0, rect.bottom() - 5.0)),
            2.0,
            p.crimson,
        );
    }
    if row.flash.is_some() && row.reduced {
        painter.rect_stroke(rect.shrink(1.0), 0.0, Stroke::new(2.0, p.gold), StrokeKind::Inside);
    }
    let y = match row.drop {
        DropSide::None => None,
        DropSide::Before => Some(rect.top() + 1.5),
        DropSide::After => Some(rect.bottom() - 1.5),
    };
    if let Some(y) = y {
        painter.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], Stroke::new(3.0, p.crimson));
    }
    let order_galley = style.galley(ui, row.order, &tokens::COUNT, p.ink3, f32::INFINITY);
    painter.galley(
        pos2(rect.left() + 24.0 - order_galley.size().x, rect.center().y - order_galley.size().y / 2.0),
        order_galley,
        p.ink3,
    );
    if row.grip {
        icons::paint_grip(
            &painter,
            Rect::from_center_size(pos2(rect.left() + 36.0, rect.center().y), vec2(10.0, 14.0)),
            p.ink3,
        );
    }
    let switch_rect =
        Rect::from_center_size(pos2(rect.left() + 61.0, rect.center().y), vec2(tokens::SWITCH_W, tokens::SWITCH_H));
    let switch = ui.interact(switch_rect, response.id.with("switch"), Sense::click());
    let knob = row.knob.clamp(0.0, 1.0);
    shapes::fill(&painter, switch_rect, tokens::SWITCH_H / 2.0, p.subtle.lerp_to_gamma(p.gold, knob));
    painter.rect_stroke(switch_rect, tokens::SWITCH_H / 2.0, Stroke::new(2.0, p.rim), StrokeKind::Inside);
    painter.circle_filled(
        pos2(switch_rect.left() + 7.5 + 11.0 * knob, switch_rect.center().y),
        4.5,
        p.ink3.lerp_to_gamma(tokens::fixed::ON_GOLD, knob),
    );
    let status_width = row.state.as_ref().map_or(0.0, |pill| {
        status_pill(ui, &painter, style, pos2(rect.right() - 9.0, rect.center().y), pill, state_icon) + 6.0
    });
    let label_clip = Rect::from_min_max(
        pos2(rect.left() + 81.0, rect.top()),
        pos2((rect.right() - 9.0 - status_width).max(rect.left() + 81.0), rect.bottom()),
    );
    let label =
        style.ellipsis(ui, row.name, &tokens::MOD_NAME, if row.enabled { p.ink } else { p.ink3 }, label_clip.width());
    let x = label_clip.left() + label.size().x + 4.0;
    painter.galley(pos2(label_clip.left(), label_clip.center().y - label.size().y / 2.0), label, p.ink);
    let version = style.galley(ui, row.version, &tokens::COUNT, p.ink3, f32::INFINITY);
    painter.with_clip_rect(label_clip).galley(pos2(x, label_clip.center().y - version.size().y / 2.0), version, p.ink3);
    painter.line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0, p.line.gamma_multiply(0.55)));
    response.widget_info(|| WidgetInfo::selected(Role::ListItem, true, row.selected, row.name));
    switch.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, row.enabled, row.name));
    (response, switch)
}

/// Height of the shelf header's title block: the title, then the caption's line.
pub(crate) fn shelf_title_height(style: &Style) -> f32 {
    (tokens::SHELF_TITLE.size * tokens::SHELF_TITLE.line + tokens::SHELF_CAPTION_LINE) * style.text
}

/// The shelf header's star, title and caption.
pub(crate) fn shelf_title(ui: &mut Ui, style: &Style, title: &str, caption: &str) -> Response {
    let width = ui.available_width();
    let text_width = (width - TITLE_STAR - 8.0).max(0.0);
    let title_g = style.galley(ui, title, &tokens::SHELF_TITLE, style.palette.ink, text_width);
    let caption_g = style.galley(ui, caption, &tokens::DETAIL_CAPTION, style.palette.rose, text_width);
    let line = tokens::SHELF_CAPTION_LINE * style.text;
    let text_height = title_g.size().y + line.max(caption_g.size().y);
    let height = text_height.max(TITLE_STAR);
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    shapes::title_star(
        ui.painter(),
        Rect::from_min_size(rect.min + vec2(0.0, (height - TITLE_STAR) / 2.0), vec2(TITLE_STAR, TITLE_STAR)),
        style.palette.rim,
        style.palette.shadow,
    );
    let top = rect.top() + (height - text_height) / 2.0;
    let title_height = title_g.size().y;
    let caption_top = top + title_height + (line.max(caption_g.size().y) - caption_g.size().y) / 2.0;
    ui.painter().galley(pos2(rect.left() + TITLE_STAR + 8.0, top), title_g, style.palette.ink);
    ui.painter().galley(pos2(rect.left() + TITLE_STAR + 8.0, caption_top), caption_g, style.palette.rose);
    response
}

/// Gap between a detail title and its caption. Source: the menu design.
const TITLE_ROW_GAP: f32 = 2.0;
/// Margin below a detail title. Source: the menu design.
const TITLE_MARGIN: f32 = 7.0;
/// Size of the title star. Source: the menu design.
const TITLE_STAR: f32 = 30.0;
/// Detail page title with its 30-pixel star and optional caption. The star is centred against the two text lines, and
/// the row keeps its 7-pixel margin below.
pub(crate) fn detail_title(ui: &mut Ui, style: &Style, title: &str, caption: &str) -> Response {
    let width = ui.available_width();
    let text_width = (width - TITLE_STAR - 8.0).max(0.0);
    let title_g = style.galley(ui, title, &tokens::TITLE, style.palette.ink, text_width);
    let caption_g = (!caption.is_empty())
        .then(|| style.galley(ui, caption, &tokens::DETAIL_CAPTION, style.palette.rose, text_width));
    let text_height = title_g.size().y + caption_g.as_ref().map_or(0.0, |g| TITLE_ROW_GAP + g.size().y);
    let height = text_height.max(TITLE_STAR);
    let (rect, response) = ui.allocate_exact_size(vec2(width, height + TITLE_MARGIN), Sense::hover());
    shapes::title_star(
        ui.painter(),
        Rect::from_min_size(rect.min + vec2(0.0, (height - TITLE_STAR) / 2.0), vec2(TITLE_STAR, TITLE_STAR)),
        style.palette.rim,
        style.palette.shadow,
    );
    let top = rect.top() + (height - text_height) / 2.0;
    let title_height = title_g.size().y;
    ui.painter().galley(pos2(rect.left() + TITLE_STAR + 8.0, top), title_g, style.palette.ink);
    if let Some(caption_g) = caption_g {
        ui.painter().galley(
            pos2(rect.left() + TITLE_STAR + 8.0, top + title_height + TITLE_ROW_GAP),
            caption_g,
            style.palette.rose,
        );
    }
    response
}
/// A detail section heading, 12 pixels above and 5 below.
pub(crate) fn section_heading(ui: &mut Ui, style: &Style, text: &str) -> Response {
    heading(ui, style, text, 12.0, 5.0, 0.0)
}
/// A section heading inside the settings list, 11 above and 4 below, darker than the other small headings and ruled to
/// the list's edge, so the rows under it read as one family.
pub(crate) fn list_heading(ui: &mut Ui, style: &Style, text: &str) -> Response {
    let p = style.palette;
    let g = style.galley(ui, text, &tokens::MICRO, p.ink2, f32::INFINITY);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 11.0 + g.size().y + 4.0), Sense::hover());
    let at = pos2(rect.left() + 9.0, rect.top() + 11.0);
    let middle = at.y + g.size().y / 2.0;
    let rule = [pos2(at.x + g.size().x + 7.0, middle), pos2(rect.right() - 8.0, middle)];
    ui.painter().galley(at, g, p.ink2);
    ui.painter().line_segment(rule, Stroke::new(tokens::STROKE_THIN, p.line));
    response
}
/// A heading of the settings rail, 8 above (2 for the first), 3 below, 6 in from the left.
pub(crate) fn rail_heading(ui: &mut Ui, style: &Style, text: &str, first: bool) -> Response {
    heading(ui, style, text, if first { 2.0 } else { 8.0 }, 3.0, 6.0)
}
fn heading(ui: &mut Ui, style: &Style, text: &str, above: f32, below: f32, inset: f32) -> Response {
    let g = style.galley(ui, text, &tokens::MICRO, style.palette.ink3, f32::INFINITY);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), above + g.size().y + below), Sense::hover());
    ui.painter().galley(pos2(rect.left() + inset, rect.top() + above), g, style.palette.ink3);
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_individual_tile_offers_hover_feedback_from_the_name_and_the_artwork() {
        let context = egui::Context::default();
        let style = Style { palette: &tokens::LIGHT, text: 1.0, reduced_motion: false, now: std::time::Instant::now() };
        let tile = ShelfTile {
            name: "Lamp",
            price: "¥100",
            art: StickerClass::Room.into(),
            dormant: false,
            hover: 0.0,
            reverse: false,
        };
        let draw = |pointer: egui::Pos2| {
            let mut rect = Rect::NOTHING;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(240.0, 200.0))),
                events: vec![egui::Event::PointerMoved(pointer)],
                ..Default::default()
            };
            let mut output = context.run_ui(input, |ui| {
                rect = shelf_tile(ui, &style, &tile).rect;
            });
            output.textures_delta.clear();
            (rect, take_sticker_hover(&context))
        };
        let outside = pos2(0.0, 180.0);
        let (rect, none) = draw(outside);
        assert!(none.is_none());
        let art = draw(pos2(rect.center().x, rect.top() + 34.0)).1.expect("artwork offers feedback");
        let name = draw(pos2(rect.center().x, rect.top() + TILE_NAME_TOP + 4.0)).1;
        assert_eq!(name, Some(art), "the name belongs to the same hover target as the sticker");
        assert!(draw(outside).1.is_none());
    }
}
