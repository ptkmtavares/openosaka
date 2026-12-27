//! Plain-value custom controls for menu pages.
pub(crate) mod accessories;
pub(crate) mod cards;
pub(crate) mod chrome;
pub(crate) mod controls;
use crate::{
    tokens::{self, fixed},
    view::{
        icons, layout, shapes,
        style::{Style, Tone},
    },
};
use egui::{Align2, Color32, Response, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};

/// Outer radius of the star icon of tabs and chosen options: 11.5 of a 24-unit box drawn at 12 pixels.
const STAR_ICON_R: f32 = 5.75;
/// A button's visual treatment.
#[derive(Clone, Copy)]
pub(crate) enum ButtonKind {
    /// Plain card button.
    Default,
    /// Card button with a lip.
    Raised,
    /// Crimson primary action.
    Primary,
    /// Outlined danger action.
    Danger,
    /// Solid danger action with a lip.
    SolidDanger,
    /// Quiet outline.
    Quiet,
    /// Plum action with a lip.
    Plum,
}
/// Draws a labelled button and returns its interaction response.
pub(crate) fn button(ui: &mut Ui, style: &Style, label: &str, kind: ButtonKind, enabled: bool, foot: bool) -> Response {
    button_with(ui, style, label, None, kind, enabled, foot)
}
/// Draws a button with a 12-pixel icon before its label.
pub(crate) fn button_icon(
    ui: &mut Ui,
    style: &Style,
    label: &str,
    icon: &[icons::Part],
    kind: ButtonKind,
    enabled: bool,
    foot: bool,
) -> Response {
    button_with(ui, style, label, Some(ButtonMark { lead: "", icon, ink: None }), kind, enabled, foot)
}
/// Draws a quiet button that reads `lead`, then the warning triangle in its colour, then `warning`.
pub(crate) fn button_warning(ui: &mut Ui, style: &Style, lead: &str, warning: &str) -> Response {
    let mark = ButtonMark { lead, icon: icons::WARN, ink: Some(style.tone(Tone::Warn).0) };
    button_with(ui, style, warning, Some(mark), ButtonKind::Quiet, true, false)
}
/// The icon of a button, the words before it and its colour when it is not the label's.
struct ButtonMark<'a> {
    lead: &'a str,
    icon: &'a [icons::Part],
    ink: Option<Color32>,
}
/// Size of a button's icon. Source: the menu design.
const BUTTON_ICON: f32 = 12.0;
/// Gap between a button's icon and its label. Source: the menu design.
const BUTTON_GAP: f32 = 5.0;
/// Horizontal padding of a button plus its two borders (10 + 2 each side).
const BUTTON_PAD: f32 = 24.0;
/// Width of a button with this label and no icon.
pub(crate) fn button_width(ui: &Ui, style: &Style, label: &str) -> f32 {
    style.galley(ui, label, &tokens::BUTTON, style.palette.ink, f32::INFINITY).size().x + BUTTON_PAD
}
fn button_with(
    ui: &mut Ui,
    style: &Style,
    label: &str,
    mark: Option<ButtonMark<'_>>,
    kind: ButtonKind,
    enabled: bool,
    foot: bool,
) -> Response {
    let p = style.palette;
    let galley = style.galley(ui, label, &tokens::BUTTON, p.ink, f32::INFINITY);
    let height = if foot { tokens::FOOT_BUTTON } else { tokens::BUTTON_H };
    let lead = mark
        .as_ref()
        .filter(|mark| !mark.lead.is_empty())
        .map(|mark| style.galley(ui, mark.lead, &tokens::BUTTON, p.ink, f32::INFINITY));
    let lead_width = lead.as_ref().map_or(0.0, |lead| lead.size().x + BUTTON_GAP);
    let icon_width = if mark.is_some() { BUTTON_ICON + BUTTON_GAP } else { 0.0 };
    let content = lead_width + icon_width + galley.size().x;
    let (rect, response) = ui
        .allocate_exact_size(vec2(content + BUTTON_PAD, height), if enabled { Sense::click() } else { Sense::hover() });
    let response = super::cursor::unless(response, !enabled);
    let pressed = enabled && response.is_pointer_button_down_on();
    let lipped = enabled
        && matches!(kind, ButtonKind::Raised | ButtonKind::Primary | ButtonKind::SolidDanger | ButtonKind::Plum);
    let (mut fill, mut ink, mut rim) = match kind {
        ButtonKind::Primary | ButtonKind::SolidDanger => {
            (if response.hovered() { p.action2 } else { p.action }, fixed::PAPER, p.rim)
        }
        ButtonKind::Danger => (if response.hovered() { p.hover } else { p.danger_bg }, p.danger, p.danger),
        ButtonKind::Plum => (if response.hovered() { p.plum2 } else { p.plum }, fixed::PAPER, p.rim),
        ButtonKind::Quiet => (if response.hovered() { p.hover } else { p.card2 }, p.ink, p.line),
        _ => (if response.hovered() { p.hover } else { p.card2 }, p.ink, p.rim),
    };
    if !enabled {
        fill = fill.gamma_multiply(0.45);
        ink = ink.gamma_multiply(0.45);
        rim = rim.gamma_multiply(0.45);
    }
    if lipped {
        shapes::lip(ui.painter(), rect, height / 2.0, pressed, rim);
    }
    let rect = rect.translate(vec2(0.0, if pressed { if lipped { 2.0 } else { 1.0 } } else { 0.0 }));
    shapes::fill(ui.painter(), rect, height / 2.0, fill);
    ui.painter().rect_stroke(rect, height / 2.0, Stroke::new(tokens::STROKE_CONTROL, rim), StrokeKind::Inside);
    let mut x = rect.center().x - content / 2.0;
    let top = |galley: &egui::Galley| rect.center().y - galley.size().y / 2.0;
    // A mark between words is centred on their ink, which sits above the middle of the line box.
    let mut icon_y = rect.center().y;
    if let Some(lead) = lead {
        icon_y = top(&lead) + lead.mesh_bounds.center().y;
        let pos = pos2(x, top(&lead));
        ui.painter().galley_with_override_text_color(pos, lead, ink);
        x += lead_width;
    }
    if let Some(mark) = &mark {
        let target = egui::Rect::from_center_size(pos2(x + BUTTON_ICON / 2.0, icon_y), vec2(BUTTON_ICON, BUTTON_ICON));
        icons::paint_icon(ui.painter(), target, mark.icon, mark.ink.unwrap_or(ink), 1.0);
        x += icon_width;
    }
    let pos = pos2(x, top(&galley));
    ui.painter().galley_with_override_text_color(pos, galley, ink);
    response.widget_info(|| match &mark {
        Some(mark) if !mark.lead.is_empty() => {
            WidgetInfo::labeled(Role::Button, enabled, format!("{} {label}", mark.lead))
        }
        _ => WidgetInfo::labeled(Role::Button, enabled, label),
    });
    response
}
/// Width of the star of a selected tab, its margin and its gap (12 - 2 + 6).
const TAB_STAR_SPACE: f32 = 16.0;
/// A tab with an optional count badge after its label, such as the Mods tab's
/// number of mods left out.
pub(crate) fn tab_counted(ui: &mut Ui, style: &Style, label: &str, selected: bool, count: Option<u32>) -> Response {
    let p = style.palette;
    let galley = style.galley(ui, label, &tokens::TAB, p.ink, f32::INFINITY);
    let count_galley = count.map(|n| style.galley(ui, &n.to_string(), &tokens::COUNT, p.on_count, f32::INFINITY));
    let badge_width = count_galley.as_ref().map_or(0.0, |g| (g.size().x + 8.0 + 3.0).max(16.0));
    let star = if selected { TAB_STAR_SPACE } else { 0.0 };
    let gap = if count.is_some() { 6.0 } else { 0.0 };
    let (rect, response) = ui.allocate_exact_size(
        vec2(2.0 + 10.0 + star + galley.size().x + gap + badge_width + 12.0 + 2.0, tokens::TAB_H),
        Sense::click(),
    );
    let rect = rect.translate(vec2(0.0, if selected { -1.0 } else { 0.0 }));
    if selected {
        shapes::lip(ui.painter(), rect, tokens::TAB_H / 2.0, false, p.rim);
    }
    shapes::fill(
        ui.painter(),
        rect,
        tokens::TAB_H / 2.0,
        if selected {
            p.card
        } else if response.hovered() {
            p.frame2
        } else {
            p.tab_idle
        },
    );
    ui.painter().rect_stroke(rect, tokens::TAB_H / 2.0, Stroke::new(tokens::STROKE_CONTROL, p.rim), StrokeKind::Inside);
    let mut x = rect.left() + 12.0;
    if selected {
        shapes::star(
            ui.painter(),
            pos2(x + 4.0, rect.center().y + 0.5),
            STAR_ICON_R,
            0.0,
            p.gold,
            Stroke::new(1.0, fixed::STAR_RIM),
        );
        x += TAB_STAR_SPACE;
    }
    let ink = if selected { p.ink } else { p.on_tab };
    ui.painter().galley_with_override_text_color(pos2(x, rect.center().y - galley.size().y / 2.0), galley.clone(), ink);
    if let Some(count_galley) = count_galley {
        let badge =
            egui::Rect::from_min_size(pos2(x + galley.size().x + gap, rect.center().y - 8.0), vec2(badge_width, 16.0));
        shapes::fill(ui.painter(), badge, 8.0, p.warn);
        ui.painter().rect_stroke(badge, 8.0, Stroke::new(tokens::STROKE_THIN, p.rim), StrokeKind::Inside);
        ui.painter().galley(badge.center() - count_galley.size() / 2.0, count_galley, p.on_count);
    }
    response.widget_info(|| WidgetInfo::selected(Role::Tab, true, selected, label));
    response
}
/// A rail selection with its current marker and optional count.
pub(crate) fn rail_item(ui: &mut Ui, style: &Style, label: &str, count: Option<u32>, selected: bool) -> Response {
    let p = style.palette;
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 23.0), Sense::click());
    if selected || response.hovered() {
        shapes::fill(ui.painter(), rect, 7.0, if selected { p.sel } else { p.hover });
    }
    if selected {
        ui.painter().rect_stroke(rect, 7.0, Stroke::new(1.5, p.line), StrokeKind::Inside);
    }
    if selected {
        shapes::mark_star(ui.painter(), pos2(rect.left() + 10.5, rect.center().y), p.gold2);
    } else {
        ui.painter().circle_filled(pos2(rect.left() + 10.0, rect.center().y), 1.4, p.ink3);
    }
    ui.painter().text(
        pos2(rect.left() + 20.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        style.font(&tokens::LABEL),
        if selected { p.ink } else { p.ink2 },
    );
    if let Some(count) = count {
        ui.painter().text(
            pos2(rect.right() - 6.0, rect.center().y),
            Align2::RIGHT_CENTER,
            count,
            style.font(&tokens::COUNT),
            p.ink3,
        );
    }
    response.widget_info(|| WidgetInfo::selected(Role::ListItem, true, selected, label));
    response
}
/// A settings list row's visible state.
#[derive(Default)]
pub(crate) struct RowState {
    /// Selected row.
    pub(crate) selected: bool,
    /// Value differs from its default.
    pub(crate) changed: bool,
    /// Row does not apply.
    pub(crate) off: bool,
    /// A next-start value is pending.
    pub(crate) pending: bool,
    /// Value is overridden by the command line.
    pub(crate) locked: bool,
    /// Room kept at the right edge for a control the row does not draw: the switch of a boolean.
    pub(crate) trailing: f32,
}
/// Farthest the rule under a row reaches past the row's rectangle, its soft edge included.
const RULE_BLEED: f32 = 2.0;
/// A selectable setting, wrapping its summary to a second line when needed.
pub(crate) fn settings_row(ui: &mut Ui, style: &Style, label: &str, value: &str, state: &RowState) -> Response {
    let p = style.palette;
    let width = ui.available_width();
    let lg = style.galley(ui, label, &tokens::LABEL, p.ink, f32::INFINITY);
    let vg = style.galley(ui, value, &tokens::NOTE, p.ink2, f32::INFINITY);
    let pending = state.pending.then(|| style.galley(ui, "next start", &tokens::PENDING, p.oak, f32::INFINITY));
    let adornment =
        (if state.locked { 16.0 } else { 0.0 }) + pending.as_ref().map_or(0.0, |g| g.size().x + 18.0) + state.trailing;
    let two = layout::two_line(lg.size().x + 18.0, vg.size().x + adornment, 8.0, width - 14.0);
    let lines = two.then(|| (lg.size().y, vg.size().y));
    let (rect, response) = ui.allocate_exact_size(layout::row_size(width, style.text, lines), Sense::click());
    let mut cut = false;
    // The list lays out every row for its height; only a row on screen is painted. The margin covers the soft edge of
    // the rule under a row that ends right above the list.
    if ui.is_rect_visible(rect.expand(RULE_BLEED)) {
        // Whatever the row is taller than its two lines needs is shared evenly above and below them.
        let slack = lines.map_or(0.0, |(label, value)| rect.height() - layout::two_line_content(label, value));
        if state.selected || response.hovered() {
            ui.painter().rect_filled(rect, 0.0, if state.selected { p.sel } else { p.hover });
        }
        ui.painter()
            .line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0, p.line.gamma_multiply(0.55)));
        if state.selected {
            ui.painter().rect_filled(
                egui::Rect::from_min_max(rect.min + vec2(0.0, 4.0), pos2(rect.left() + 3.0, rect.bottom() - 4.0)),
                2.0,
                p.crimson,
            );
        }
        let label_y =
            if two { rect.top() + layout::TWO_LINE_PAD + slack / 2.0 + lg.size().y / 2.0 } else { rect.center().y };
        if state.changed {
            ui.painter().circle_filled(pos2(rect.left() + 9.0, label_y), 3.0, p.rose);
        }
        let label_width = if two { width - 24.0 } else { width - 32.0 - vg.size().x - adornment };
        let label_g =
            style.ellipsis(ui, label, &tokens::LABEL, if state.off { p.ink3 } else { p.ink }, label_width.max(0.0));
        cut = label_g.elided;
        ui.painter().galley(
            pos2(rect.left() + 16.0, label_y - label_g.size().y / 2.0),
            label_g,
            if state.off { p.ink3 } else { p.ink },
        );
        let value_y =
            if two { rect.bottom() - layout::TWO_LINE_PAD - slack / 2.0 - vg.size().y / 2.0 } else { rect.center().y };
        let value_g = style.ellipsis(ui, value, &tokens::NOTE, p.ink2, (width - 24.0 - adornment).max(0.0));
        cut |= value_g.elided;
        let mut x = rect.right() - 8.0 - state.trailing - value_g.size().x;
        ui.painter().galley(pos2(x, value_y - value_g.size().y / 2.0), value_g, p.ink2);
        if let Some(g) = pending {
            let pill = egui::Rect::from_center_size(
                pos2(x - 4.0 - (g.size().x + 10.0) / 2.0, value_y),
                vec2(g.size().x + 10.0, g.size().y + 2.0),
            );
            shapes::dashed_rim(ui.painter(), pill, pill.height() / 2.0, Stroke::new(tokens::STROKE_THIN, p.oak));
            ui.painter().galley(pill.center() - g.size() * 0.5, g, p.oak);
            x = pill.left();
        }
        if state.locked {
            icons::paint_icon(
                ui.painter(),
                egui::Rect::from_center_size(pos2(x - 10.0, value_y), vec2(12.0, 12.0)),
                icons::LOCK,
                p.info,
                1.0,
            );
        }
    }
    response.widget_info(|| WidgetInfo::selected(Role::ListItem, true, state.selected, label));
    full_on_hover(response, cut, || format!("{label}\n{value}"))
}
/// Shows the whole text (`full` builds it) while the pointer rests on `response`, when the text drawn there was `cut`
/// to fit.
pub(crate) fn full_on_hover(response: Response, cut: bool, full: impl FnOnce() -> String) -> Response {
    if cut { response.on_hover_text(full()) } else { response }
}
/// Computes a switch knob position from a page-owned tween.
/// `changed` is true only in the frame the switch changes state.
pub(crate) fn switch_knob(
    tweens: &mut crate::motion::Tweens,
    id: egui::Id,
    on: bool,
    changed: bool,
    reduced: bool,
    now: std::time::Instant,
) -> f32 {
    if changed && !reduced {
        tweens.start(id, tokens::SWITCH_KNOB, now);
    }
    let target = if on { 1.0 } else { 0.0 };
    match tweens.value(id, now) {
        Some(t) if !reduced => {
            if on {
                t
            } else {
                1.0 - t
            }
        }
        _ => target,
    }
}
/// A mini switch. `knob` is the caller's eased position in 0..=1.
pub(crate) fn mini_switch(ui: &mut Ui, style: &Style, label: &str, on: bool, enabled: bool, knob: f32) -> Response {
    let p = style.palette;
    let (rect, response) = ui.allocate_exact_size(
        vec2(tokens::SWITCH_W, tokens::SWITCH_H),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    let response = super::cursor::unless(response, !enabled);
    let alpha = if enabled { 1.0 } else { 0.4 };
    let fill = p.subtle.lerp_to_gamma(p.gold, knob.clamp(0.0, 1.0)).gamma_multiply(alpha);
    shapes::fill(ui.painter(), rect, tokens::SWITCH_H / 2.0, fill);
    ui.painter().rect_stroke(
        rect,
        tokens::SWITCH_H / 2.0,
        Stroke::new(tokens::STROKE_CONTROL, p.rim.gamma_multiply(alpha)),
        StrokeKind::Inside,
    );
    ui.painter().circle_filled(
        pos2(rect.left() + 7.5 + 11.0 * knob.clamp(0.0, 1.0), rect.center().y),
        4.5,
        p.ink3.lerp_to_gamma(fixed::ON_GOLD, knob.clamp(0.0, 1.0)).gamma_multiply(alpha),
    );
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, on, label));
    response
}
/// Width of the star of a chosen option and its gap (12 and 5). Source: the menu design.
const OPTION_STAR_SPACE: f32 = 17.0;
/// Horizontal padding of an option plus its two borders (11 + 2 each side).
const OPTION_PAD: f32 = 26.0;
/// An option pill with a value hint after its label, such as the `640x480` of a resolution.
/// A refused option is dashed and shows the not-allowed cursor.
pub(crate) fn option_pill_hint(
    ui: &mut Ui,
    style: &Style,
    label: &str,
    hint: Option<&str>,
    chosen: bool,
    refused: bool,
    stamp: Option<f32>,
) -> Response {
    let p = style.palette;
    let mut g = style.galley(ui, label, &tokens::OPTION, p.ink, f32::INFINITY);
    let hint_g = hint.map(|h| style.galley(ui, h, &tokens::COUNT, p.ink3, f32::INFINITY));
    let star = if chosen { OPTION_STAR_SPACE } else { 0.0 };
    let hint_space = hint_g.as_ref().map_or(0.0, |h| 5.0 + h.size().x);
    // A name longer than its row (a sound device, a graphics card) is cut, and the pill says the whole of it on hover.
    let room = ui.max_rect().width() - OPTION_PAD - star - hint_space;
    let cut = g.size().x > room && room > 0.0;
    if cut {
        g = style.ellipsis(ui, label, &tokens::OPTION, p.ink, room);
    }
    let (rect, response) =
        ui.allocate_exact_size(vec2(OPTION_PAD + star + g.size().x + hint_space, tokens::PILL), Sense::click());
    let response = full_on_hover(response, cut, || label.to_owned());
    let response = super::cursor::unless(response, refused);
    if chosen && !refused {
        shapes::lip(ui.painter(), rect, tokens::PILL / 2.0, false, p.rim);
    }
    let fill = match (chosen, refused) {
        (true, true) => p.subtle,
        (true, false) => p.gold,
        (false, true) => Color32::TRANSPARENT,
        (false, false) => p.card2,
    };
    let ink = match (chosen, refused) {
        (true, true) => p.ink2,
        (false, true) => p.ink3,
        (true, false) => fixed::ON_GOLD,
        (false, false) => p.ink,
    };
    shapes::fill(ui.painter(), rect, tokens::PILL / 2.0, fill);
    if refused {
        let line = if chosen { p.ink3 } else { p.line };
        shapes::dashed_rim(ui.painter(), rect, tokens::PILL / 2.0, Stroke::new(tokens::STROKE_CONTROL, line));
    } else {
        ui.painter().rect_stroke(
            rect,
            tokens::PILL / 2.0,
            Stroke::new(tokens::STROKE_CONTROL, if chosen || response.hovered() { p.rim } else { p.line }),
            StrokeKind::Inside,
        );
    }
    let mut x = rect.left() + 13.0;
    if chosen {
        let progress = if style.reduced_motion { 1.0 } else { stamp.unwrap_or(1.0) };
        shapes::star(
            ui.painter(),
            pos2(x + 6.0, rect.center().y + 0.5),
            STAR_ICON_R * (tokens::STAMP_FROM_SCALE + (1.0 - tokens::STAMP_FROM_SCALE) * progress),
            (tokens::STAMP_FROM_DEG * (1.0 - progress)).to_radians(),
            ink.gamma_multiply(progress.clamp(0.0, 1.0)),
            Stroke::new(1.0, fixed::STAR_RIM.gamma_multiply(progress.clamp(0.0, 1.0))),
        );
        x += OPTION_STAR_SPACE;
    }
    ui.painter().galley_with_override_text_color(pos2(x, rect.center().y - g.size().y / 2.0), g.clone(), ink);
    if let Some(hint_g) = hint_g {
        let colour = if chosen && !refused { fixed::HINT_ON_GOLD } else { p.ink3 };
        ui.painter().galley_with_override_text_color(
            pos2(x + g.size().x + 5.0, rect.center().y - hint_g.size().y / 2.0),
            hint_g,
            colour,
        );
    }
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, !refused, chosen, label));
    response
}
/// How far the text of a field sits above the middle of its frame, so that its ink lands where the browser puts it:
/// measured against the design, whose text centre is 0.49 of the field's height.
const FIELD_TEXT_LIFT: f32 = 1.5;
/// Height of the search field. Source: the menu design.
const SEARCH_H: f32 = 24.0;
/// A field with the design's pill or rounded rectangular frame. The search variant carries the magnifier and the
/// `/` key cap that focuses it.
pub(crate) fn field(
    ui: &mut Ui,
    style: &Style,
    value: &mut String,
    hint: &str,
    search: bool,
    invalid: bool,
) -> Response {
    let p = style.palette;
    let width = ui.available_width();
    let height = if search { SEARCH_H } else { tokens::PILL };
    let radius = if search { height / 2.0 } else { tokens::RADIUS_FIELD };
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    shapes::fill(ui.painter(), rect, radius, p.card2);
    let mut text_left = rect.left() + 11.0;
    let mut text_right = rect.right() - 11.0;
    if search {
        icons::paint_icon(
            ui.painter(),
            egui::Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), vec2(12.0, 12.0)),
            icons::SEARCH,
            p.ink3,
            1.0,
        );
        text_left = rect.left() + 27.0;
        // The cap names the key that focuses the field; with that key off there is none.
        if let Some(binding) = crate::panel_keys::PanelKeys::current(ui.ctx()).search {
            let label = crate::model::binding_label(&binding.to_string());
            let slash = style.galley(ui, &label, &tokens::KBD, p.ink3, f32::INFINITY);
            let cap = egui::Rect::from_center_size(
                pos2(rect.right() - 10.0 - (slash.size().x + 9.0) / 2.0, rect.center().y),
                vec2(slash.size().x + 9.0, slash.size().y + 1.5),
            );
            ui.painter().rect_stroke(cap, 4.0, Stroke::new(tokens::STROKE_THIN, p.line), StrokeKind::Inside);
            ui.painter().galley_with_override_text_color(cap.center() - slash.size() / 2.0, slash, p.ink3);
            text_right = cap.left() - 5.0;
        }
    }
    let text_rect = egui::Rect::from_min_max(
        pos2(text_left, rect.top() + 3.0 - FIELD_TEXT_LIFT),
        pos2(text_right.max(text_left), rect.bottom() - 3.0 - FIELD_TEXT_LIFT),
    );
    let font = if search {
        style.font(&tokens::LABEL)
    } else {
        egui::FontId::new(tokens::FIELD_CODE_SIZE * style.text, tokens::CODE.face.family())
    };
    let response = ui.put(
        text_rect,
        egui::TextEdit::singleline(value)
            .frame(egui::Frame::NONE)
            .align(egui::Align2::LEFT_CENTER)
            .text_color(p.ink)
            .hint_text(egui::RichText::new(hint).font(font.clone()).color(p.ink3))
            .font(font),
    );
    let rim = if invalid {
        p.danger
    } else if response.has_focus() {
        p.rim
    } else {
        p.line
    };
    if response.has_focus() {
        ui.painter().rect_stroke(rect.expand(2.0), radius + 2.0, Stroke::new(2.0, p.focus), StrokeKind::Inside);
    }
    ui.painter().rect_stroke(rect, radius, Stroke::new(tokens::STROKE_CONTROL, rim), StrokeKind::Inside);
    response
}

/// A draggable slider with a star thumb and a marked default.
pub(crate) fn slider(
    ui: &mut Ui,
    style: &Style,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    default: f32,
    enabled: bool,
) -> Response {
    let p = style.palette;
    let (rect, mut response) = ui.allocate_exact_size(
        vec2(ui.available_width(), 22.0),
        if enabled { Sense::click_and_drag() } else { Sense::hover() },
    );
    let track = egui::Rect::from_center_size(rect.center(), vec2((rect.width() - 22.0).max(1.0), 12.0));
    let start = *range.start();
    let span = *range.end() - start;
    if enabled
        && (response.dragged() || response.clicked())
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let next = start + ((pointer.x - track.left()) / track.width()).clamp(0.0, 1.0) * span;
        if next != *value {
            *value = next;
            response.mark_changed();
        }
    }
    let t = if span == 0.0 { 0.0 } else { ((*value - start) / span).clamp(0.0, 1.0) };
    let d = if span == 0.0 { 0.0 } else { ((default - start) / span).clamp(0.0, 1.0) };
    shapes::fill(ui.painter(), track, 6.0, p.subtle);
    shapes::fill(
        ui.painter(),
        egui::Rect::from_min_max(track.min, pos2(track.left() + track.width() * t, track.bottom())),
        6.0,
        p.gold,
    );
    ui.painter().rect_stroke(track, 6.0, Stroke::new(tokens::STROKE_CONTROL, p.rim), StrokeKind::Inside);
    let tick = track.left() + track.width() * d;
    ui.painter().line_segment(
        [pos2(tick, track.top() - 5.0), pos2(tick, track.bottom() + 5.0)],
        Stroke::new(2.0, p.ink3.gamma_multiply(0.6)),
    );
    shapes::star(
        ui.painter(),
        pos2(track.left() + track.width() * t, track.center().y),
        11.0,
        0.0,
        p.gold,
        Stroke::new(2.0, p.rim),
    );
    response.widget_info(|| WidgetInfo::labeled(Role::Slider, enabled, format!("{value}")));
    if enabled { super::cursor::grab(response) } else { super::cursor::refused(response) }
}

/// A key binding button. Capture remains owned by the caller.
pub(crate) fn key_cap(ui: &mut Ui, style: &Style, label: &str, capturing: bool) -> Response {
    let p = style.palette;
    let g = style.galley(ui, label, &tokens::KEYCAP, p.ink, f32::INFINITY);
    let (rect, response) = ui.allocate_exact_size(vec2((g.size().x + 24.0).max(110.0), tokens::PILL), Sense::click());
    shapes::lip(ui.painter(), rect, tokens::RADIUS_FIELD, response.is_pointer_button_down_on(), p.rim);
    shapes::fill(ui.painter(), rect, tokens::RADIUS_FIELD, if capturing { p.sel } else { p.card2 });
    let blinking = capturing && !style.reduced_motion && ui.input(|input| (input.time % 1.0) >= 0.5);
    if capturing && !style.reduced_motion {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
    }
    ui.painter().rect_stroke(
        rect,
        tokens::RADIUS_FIELD,
        Stroke::new(tokens::STROKE_CONTROL, if blinking { p.line } else { p.rim }),
        StrokeKind::Inside,
    );
    ui.painter().galley_with_override_text_color(
        pos2(rect.left() + 12.0, rect.center().y - g.size().y / 2.0),
        g,
        p.ink,
    );
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    response
}

/// A status fact's visual meaning.
#[derive(Clone, Copy)]
pub(crate) enum FactKind {
    /// Live-applied value.
    Live,
    /// Value applies on next start.
    Next,
    /// Value differs from default.
    Changed,
    /// A plain statement such as who reads the setting.
    Plain,
}
/// Size of the icon of a live or next-start fact. Source: the menu design.
const FACT_ICON: f32 = 10.0;
/// Draws a wrapping status fact and returns its response. Live and next-start facts carry their icon.
pub(crate) fn fact(ui: &mut Ui, style: &Style, label: &str, kind: FactKind) -> Response {
    fact_flash(ui, style, label, kind, None)
}
/// A fact with the ring that marks a value just applied: `flash` is the eased progress
/// of the page-owned tween, and the ring grows to [`tokens::APPLIED_RING`] pixels while it fades.
pub(crate) fn fact_flash(ui: &mut Ui, style: &Style, label: &str, kind: FactKind, flash: Option<f32>) -> Response {
    let p = style.palette;
    let (ink, fill) = match kind {
        FactKind::Live => (p.sage, p.ok_bg),
        FactKind::Next => (p.oak, Color32::TRANSPARENT),
        FactKind::Changed => (p.rose, Color32::TRANSPARENT),
        FactKind::Plain => (p.ink2, p.subtle),
    };
    let icon: Option<&[icons::Part]> = match kind {
        FactKind::Live => Some(icons::CHECK),
        FactKind::Next => Some(icons::RESTART),
        _ => None,
    };
    let bordered = matches!(kind, FactKind::Next | FactKind::Changed);
    let border = if bordered { tokens::STROKE_THIN } else { 0.0 };
    let icon_space = if icon.is_some() { FACT_ICON + 4.0 } else { 0.0 };
    let pad = 8.0 + border;
    let g = style.galley(ui, label, &tokens::FACT, ink, (ui.available_width() - 2.0 * pad - icon_space).max(0.0));
    let (rect, response) = ui.allocate_exact_size(
        vec2(
            (g.size().x + 2.0 * pad + icon_space).min(ui.available_width()),
            (g.size().y + 4.0 + 2.0 * border).max(20.0),
        ),
        Sense::hover(),
    );
    if let Some(t) = flash.filter(|_| !style.reduced_motion) {
        let t = t.clamp(0.0, 1.0);
        ui.painter().rect_stroke(
            rect,
            tokens::RADIUS_CHIP,
            Stroke::new(tokens::APPLIED_RING * t, p.sage.gamma_multiply(1.0 - t)),
            StrokeKind::Outside,
        );
    }
    ui.painter().rect_filled(rect, tokens::RADIUS_CHIP, fill);
    match kind {
        FactKind::Live | FactKind::Plain => {}
        FactKind::Next => {
            shapes::dashed_rim(ui.painter(), rect, tokens::RADIUS_CHIP, Stroke::new(tokens::STROKE_THIN, ink))
        }
        FactKind::Changed => {
            ui.painter().rect_stroke(
                rect,
                tokens::RADIUS_CHIP,
                Stroke::new(tokens::STROKE_THIN, ink),
                StrokeKind::Inside,
            );
        }
    }
    let mut x = rect.left() + pad;
    if let Some(icon) = icon {
        let target =
            egui::Rect::from_center_size(pos2(x + FACT_ICON / 2.0, rect.center().y), vec2(FACT_ICON, FACT_ICON));
        icons::paint_icon(ui.painter(), target, icon, ink, 1.0);
        x += icon_space;
    }
    ui.painter().galley(pos2(x, rect.center().y - g.size().y / 2.0), g, ink);
    response
}

/// Paints a frame's background and shadow before its child content.
pub(crate) fn panel_background(painter: &egui::Painter, style: &Style, rect: egui::Rect) {
    let p = style.palette;
    shapes::hard_shadow(
        painter,
        rect,
        tokens::RADIUS_PANEL,
        vec2(tokens::SHADOW_PANEL, tokens::SHADOW_PANEL),
        p.shadow,
    );
    shapes::fill(painter, rect, tokens::RADIUS_PANEL, p.frame);
}

/// Paints the panel rim after scrolling content.
pub(crate) fn panel_rim(painter: &egui::Painter, style: &Style, rect: egui::Rect) {
    shapes::rim(painter, rect, tokens::RADIUS_PANEL, style.palette.rim, tokens::STROKE_RIM);
}

/// Draws a sticky list heading with its Japanese name and a right-aligned note, such as the group's item count.
pub(crate) fn group_header_with(
    ui: &mut Ui,
    style: &Style,
    label: &str,
    japanese: Option<&str>,
    note: Option<&str>,
) -> Response {
    let p = style.palette;
    let title = style.galley(ui, label, &tokens::GROUP, p.ink, f32::INFINITY);
    let height = 7.0 + title.size().y + 3.0 + tokens::STROKE_THIN;
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, p.card);
    ui.painter().line_segment(
        [rect.left_bottom() - vec2(0.0, 0.75), rect.right_bottom() - vec2(0.0, 0.75)],
        Stroke::new(tokens::STROKE_THIN, p.line),
    );
    // The texts are in different fonts and sizes, so each sits where its own baseline meets the title's.
    let top = rect.bottom() - 3.0 - tokens::STROKE_THIN - title.size().y;
    let baseline = top + baseline(&title);
    let mut x = rect.left() + 10.0;
    ui.painter().galley(pos2(x, top), title.clone(), p.ink);
    x += title.size().x + 6.0;
    if let Some(japanese) = japanese {
        let g = style.galley(ui, japanese, &tokens::GROUP_JP, p.rose, f32::INFINITY);
        ui.painter().galley(pos2(x, baseline - self::baseline(&g)), g.clone(), p.rose);
        x += g.size().x + 6.0;
    }
    if let Some(note) = note {
        let room = (rect.right() - 10.0 - x).max(0.0);
        let g = style.ellipsis(ui, note, &tokens::COUNT, p.ink3, room);
        ui.painter().galley(pos2(rect.right() - 10.0 - g.size().x, baseline - self::baseline(&g)), g, p.ink3);
    }
    response
}

/// The distance from the top of a laid out text to the line its first row's letters stand on; the height of the text
/// when it has no letters.
pub(crate) fn baseline(galley: &egui::Galley) -> f32 {
    galley
        .rows
        .first()
        .and_then(|row| row.glyphs.first().map(|glyph| row.pos.y + glyph.pos.y))
        .unwrap_or_else(|| galley.size().y)
}

/// Scrolls a previously drawn row into view without forcing a particular alignment.
pub(crate) fn reveal(ui: &Ui, rect: egui::Rect) {
    ui.scroll_to_rect(rect, None);
}

/// One colour-coded section of a code line.
pub(crate) struct CodePart<'a> {
    /// Literal text.
    pub(crate) text: &'a str,
    /// Colour of this token.
    pub(crate) colour: Color32,
}
/// A wrapping code line with a raised rim lip.
pub(crate) fn code_line(ui: &mut Ui, style: &Style, parts: &[CodePart<'_>]) -> Response {
    let p = style.palette;
    let mut job = egui::text::LayoutJob::default();
    for part in parts {
        job.append(part.text, 0.0, style.format(&tokens::CODE, part.colour));
    }
    job.wrap.max_width = (ui.available_width() - 24.0).max(0.0);
    let g = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let (rect, response) = ui.allocate_exact_size(g.size() + vec2(24.0, 14.0), Sense::hover());
    shapes::lip(ui.painter(), rect, 9.0, false, p.rim);
    shapes::fill(ui.painter(), rect, 9.0, p.card);
    ui.painter().rect_stroke(rect, 9.0, Stroke::new(tokens::STROKE_CONTROL, p.rim), StrokeKind::Inside);
    ui.painter().galley(rect.min + vec2(12.0, 7.0), g, p.ink);
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The top of the text shape that reads exactly `label`, plus its baseline.
    fn text_baseline(shape: &egui::epaint::Shape, label: &str) -> Option<f32> {
        match shape {
            egui::epaint::Shape::Text(t) if t.galley.text() == label => Some(t.pos.y + baseline(&t.galley)),
            egui::epaint::Shape::Vec(items) => items.iter().find_map(|s| text_baseline(s, label)),
            _ => None,
        }
    }

    #[test]
    fn a_group_header_stands_its_japanese_name_and_note_on_the_titles_baseline() {
        let context = egui::Context::default();
        context.set_fonts(crate::fonts::definitions());
        let style = Style { palette: &tokens::LIGHT, text: 1.0, reduced_motion: true, now: std::time::Instant::now() };
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(400.0, 100.0))),
            ..Default::default()
        };
        let mut output = context.run_ui(input, |ui| {
            group_header_with(ui, &style, "Interface", Some("表示"), Some("12 settings"));
        });
        output.textures_delta.clear();
        let on = |label: &str| {
            output.shapes.iter().find_map(|clipped| text_baseline(&clipped.shape, label)).expect("the text is painted")
        };
        let title = on("Interface");
        assert!((on("表示") - title).abs() < 0.1, "the Japanese name stands {} off the title", on("表示") - title);
        assert!((on("12 settings") - title).abs() < 0.1, "the note stands off the title");
    }

    #[test]
    fn controls_paint_at_text_scales_and_themes() {
        for palette in [&tokens::LIGHT, &tokens::DARK] {
            for text in [0.55, 0.85, 1.3] {
                for size in [vec2(640.0, 480.0), vec2(1920.0, 1080.0)] {
                    let ctx = egui::Context::default();
                    ctx.set_fonts(crate::fonts::definitions());
                    let input = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        ..Default::default()
                    };
                    let mut output = ctx.run_ui(input, |ui| {
                        let style = Style { palette, text, reduced_motion: false, now: std::time::Instant::now() };
                        assert_eq!(tab_counted(ui, &style, "Settings", true, None).rect.height(), tokens::TAB_H);
                        assert_eq!(
                            button(ui, &style, "Button", ButtonKind::Primary, true, false).rect.height(),
                            tokens::BUTTON_H
                        );
                        assert_eq!(
                            mini_switch(ui, &style, "switch", true, true, 1.0).rect.size(),
                            vec2(tokens::SWITCH_W, tokens::SWITCH_H)
                        );
                        assert_eq!(
                            option_pill_hint(ui, &style, "choice", None, true, false, None).rect.height(),
                            tokens::PILL
                        );
                        let row_height = settings_row(ui, &style, "label", "value", &RowState::default()).rect.height();
                        assert!((row_height - tokens::ROW * text).abs() < 0.1);
                        rail_item(ui, &style, "rail", Some(1), true);
                        let mut value = String::new();
                        field(ui, &style, &mut value, "Search", true, false);
                        let mut number = 0.5;
                        slider(ui, &style, &mut number, 0.0..=1.0, 0.5, true);
                        key_cap(ui, &style, "key", false);
                        fact(ui, &style, "Live", FactKind::Live);
                        accessories::note(ui, &style, "note", crate::view::style::Tone::Info, None);
                        chrome::ticket(ui, &style, "Pending", 1, Some(0.4));
                        accessories::eye(ui, &style, "Peek");
                        accessories::foot_hints(ui, &style, &[("Esc", "Back")]);
                        for tone in [
                            crate::view::style::Tone::Info,
                            crate::view::style::Tone::Warn,
                            crate::view::style::Tone::Danger,
                            crate::view::style::Tone::Ok,
                        ] {
                            accessories::note(ui, &style, "Message", tone, Some("Action"));
                            accessories::toast_tone(ui, &style, "Message", Some("Undo"), tone);
                        }
                        for class in
                            [cards::StickerClass::Clothes, cards::StickerClass::Accessory, cards::StickerClass::Room]
                        {
                            cards::shelf_tile(
                                ui,
                                &style,
                                &cards::ShelfTile {
                                    name: "Item",
                                    price: "100",
                                    art: class.into(),
                                    dormant: false,
                                    hover: 0.5,
                                    reverse: false,
                                },
                            );
                        }
                        accessories::sticker_row_all(
                            ui,
                            &style,
                            &[(cards::StickerClass::Clothes.into(), 0.5)],
                            2,
                            "Items",
                            None,
                        );
                        for drop in [cards::DropSide::None, cards::DropSide::Before, cards::DropSide::After] {
                            cards::mod_row_icon(
                                ui,
                                &style,
                                &cards::ModRow {
                                    name: "Mod",
                                    version: "1",
                                    order: "1",
                                    state: Some(cards::Pill { text: "on", kind: cards::PillKind::Ok }),
                                    selected: true,
                                    enabled: true,
                                    knob: 0.5,
                                    dragging: true,
                                    grip: true,
                                    drop,
                                    flash: Some(0.5),
                                    reduced: false,
                                },
                                None,
                            );
                        }
                        cards::detail_title(ui, &style, "Title", "Caption");
                        cards::section_heading(ui, &style, "Section");
                        for chosen in [false, true] {
                            option_pill_hint(ui, &style, "Option", None, chosen, true, Some(0.5));
                            mini_switch(ui, &style, "Switch", chosen, false, 0.5);
                            key_cap(ui, &style, "Key", chosen);
                        }
                        settings_row(
                            ui,
                            &style,
                            "Long label",
                            "Long value",
                            &RowState {
                                selected: true,
                                changed: true,
                                off: true,
                                pending: true,
                                locked: true,
                                trailing: 0.0,
                            },
                        );
                        chrome::save_pill_with(
                            ui,
                            &style,
                            "A very long save name",
                            "save",
                            Some(("100", chrome::Reached::Percent("30%"))),
                        );
                        chrome::ticket(ui, &style, "Pending", 0, None);
                        let placement = shapes::place_bubble(
                            egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(640.0, 480.0)),
                            vec2(330.0, 100.0),
                            None,
                            None,
                        );
                        crate::view::overlays::bubble(ui.painter(), &style, &placement, true);
                        let mut badge = crate::view::badge::Badge::default();
                        badge.tab_changed(style.now, false);
                        badge.show(ui, &style, placement.rect, egui::Id::unique("badge"), "Settings", true);
                        code_line(ui, &style, &[CodePart { text: "name = true", colour: palette.ink }]);
                    });
                    assert!(!output.shapes.is_empty());
                    output.textures_delta.clear();
                    assert!(!ctx.tessellate(output.shapes, output.pixels_per_point).is_empty());
                }
            }
        }
    }

    /// Runs `f` once per palette and text size in an egui frame.
    fn each_style(mut f: impl FnMut(&mut Ui, &Style)) {
        for palette in [&tokens::LIGHT, &tokens::DARK] {
            for text in [0.85, 1.0, 1.3] {
                let ctx = egui::Context::default();
                ctx.set_fonts(crate::fonts::definitions());
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(640.0, 480.0))),
                    ..Default::default()
                };
                let mut output = ctx.run_ui(input, |ui| {
                    let style = Style { palette, text, reduced_motion: false, now: std::time::Instant::now() };
                    f(ui, &style);
                });
                assert!(!output.shapes.is_empty());
                output.textures_delta.clear();
                assert!(!ctx.tessellate(output.shapes, output.pixels_per_point).is_empty());
            }
        }
    }

    #[test]
    fn a_two_line_row_holds_both_of_its_lines() {
        each_style(|ui, style| {
            let (label, value) = ("A setting with a name", "m".repeat(100));
            let line = |text: &str, ty: &tokens::TypeStyle| {
                style.galley(ui, text, ty, style.palette.ink, f32::INFINITY).size().y
            };
            let lines = (line(label, &tokens::LABEL), line(&value, &tokens::NOTE));
            let height = settings_row(ui, style, label, &value, &RowState::default()).rect.height();
            assert!(height >= 40.0, "the value is on a second line at text size {}", style.text);
            assert!(
                height >= layout::two_line_content(lines.0, lines.1),
                "the label ({}) and the value ({}) fit in {height} at text size {}",
                lines.0,
                lines.1,
                style.text
            );
        });
    }

    /// Whether resting the pointer on a row with this `label` in a page 120 wide shows a tooltip.
    fn row_tooltip(label: &str, value: &str) -> bool {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::fonts::definitions());
        ctx.all_styles_mut(|style| style.interaction.tooltip_delay = 0.0);
        let at = egui::pos2(30.0, 12.0);
        for step in 0..4 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(120.0, 80.0))),
                time: Some(f64::from(step) * 0.2),
                events: vec![egui::Event::PointerMoved(at)],
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let style =
                    Style { palette: &tokens::LIGHT, text: 1.0, reduced_motion: false, now: std::time::Instant::now() };
                settings_row(ui, &style, label, value, &RowState::default());
            });
            output.textures_delta.clear();
        }
        ctx.memory(|memory| memory.areas().visible_layer_ids().iter().any(|layer| layer.order == egui::Order::Tooltip))
    }

    #[test]
    fn a_row_shows_its_whole_text_on_hover_only_when_it_was_cut() {
        assert!(row_tooltip("A label far too long for a page of this width", "7"), "a cut label");
        assert!(row_tooltip("Label", "a value far too long to fit beside it in this page"), "a cut value");
        assert!(!row_tooltip("Label", "7"), "text that fits needs no tooltip");
    }

    #[test]
    fn sizes_follow_the_design_boxes() {
        each_style(|ui, style| {
            let plain = tab_counted(ui, style, "Mods", false, None).rect.width();
            let counted = tab_counted(ui, style, "Mods", false, Some(3)).rect.width();
            assert!(counted >= plain + 6.0 + 16.0, "the count chip is at least 16 wide after a 6 gap");
            let selected = tab_counted(ui, style, "Mods", true, None).rect.width();
            assert_eq!(selected - plain, TAB_STAR_SPACE, "a selected tab carries its star");
            let bare = button(ui, style, "Quit", ButtonKind::Plum, true, true).rect.width();
            let iconed = button_icon(ui, style, "Quit", icons::POWER, ButtonKind::Plum, true, true).rect.width();
            assert_eq!(iconed - bare, BUTTON_ICON + BUTTON_GAP);
            let option = option_pill_hint(ui, style, "Small", None, false, false, None).rect.width();
            let hinted = option_pill_hint(ui, style, "Small", Some("640x480"), false, false, None).rect.width();
            assert!(hinted > option + 5.0);
            let one = chrome::ticket(ui, style, "At the next start", 1, None);
            let many = chrome::ticket(ui, style, "At the next start", 1000, None);
            assert!(many.rect.width() > one.rect.width(), "the count chip grows with its digits");
            assert_eq!(one.rect.height(), tokens::PILL);
        });
    }
}
