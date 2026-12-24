//! The presets view: the list of presets and what applying the selected one would change.

use egui::{Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use openosaka_config::keys::key;

use super::{format::display_value, paint};
use crate::{
    catalog,
    host::PresetRow,
    model::{self, Action},
    tokens,
    view::{
        Ctx, icons,
        style::Tone,
        widgets::{self, ButtonKind, CodePart, accessories},
    },
};

/// Height of a preset row. Source: the menu design.
const ROW_H: f32 = 40.0;
/// Height of the bottom toolbar: rule, 7 above and 6 below the 24 px button.
const BOTTOM_H: f32 = 39.0;
/// Width of the rules between toolbar, list and bottom bar.
const RULE: f32 = 2.0;
/// Share of the diff table that the setting name takes, then the old value; the rest is the new value.
const DIFF_COLUMNS: [f32; 2] = [0.4, 0.25];

/// The name of a preset as the page shows it: a built-in one starts with a capital letter.
pub(super) fn preset_label(preset: &PresetRow) -> String {
    let mut chars = preset.name.chars();
    match chars.next() {
        Some(first) if preset.built_in => first.to_uppercase().chain(chars).collect(),
        _ => preset.name.clone(),
    }
}

/// What the built-in presets are for, in the words of `openosaka_config::presets`; yours have no description.
fn preset_doc(preset: &PresetRow) -> Option<&'static str> {
    match (preset.built_in, preset.name.as_str()) {
        (true, "original") => Some("The original game's pacing and presentation."),
        (true, "default") => Some("Every setting the original preset changes, back at its shipped default."),
        _ => None,
    }
}

/// The list of presets with its intro and the button that saves the current settings as a new one.
pub(super) fn list(ui: &mut Ui, ctx: &mut Ctx<'_>) {
    let p = ctx.style.palette;
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    ui.add_space(7.0);
    let intro = ctx.style.galley(
        ui,
        "A preset sets several settings at once. Applying one writes them into your settings file.",
        &tokens::CAPTION,
        p.ink2,
        ui.available_width() - 2.0 * tokens::TOOLBAR_PAD,
    );
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), intro.size().y), Sense::hover());
    ui.painter().galley(rect.min + vec2(tokens::TOOLBAR_PAD, 0.0), intro, p.ink2);
    ui.add_space(6.0);
    rule(ui, ctx);
    let height = (ui.available_height() - BOTTOM_H).max(0.0);
    egui::ScrollArea::vertical().id_salt("presets").max_height(height).auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        if let Some(rows) = &ctx.state.presets {
            for preset in rows {
                row(ui, ctx, preset);
            }
        }
    });
    rule(ui, ctx);
    ui.add_space(7.0);
    ui.horizontal(|ui| {
        ui.add_space(tokens::TOOLBAR_PAD);
        let r = paint::icon_button(ui, ctx, icons::PLUS, "Save these settings as a preset…");
        ctx.on_click(&r, || Action::PresetNew);
    });
}

fn rule(ui: &mut Ui, ctx: &Ctx<'_>) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), RULE), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, ctx.style.palette.line);
}

/// One preset: name, where it comes from, and how many settings it would change.
fn row(ui: &mut Ui, ctx: &mut Ctx<'_>, preset: &PresetRow) {
    let p = ctx.style.palette;
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    let selected = ctx.state.selected_preset == preset.name;
    if selected || response.hovered() {
        ui.painter().rect_filled(rect, 0.0, if selected { p.sel } else { p.hover });
    }
    if selected {
        let bar = Rect::from_min_max(rect.min + vec2(0.0, 4.0), pos2(rect.left() + 3.0, rect.bottom() - 4.0));
        ui.painter().rect_filled(bar, 2.0, p.crimson);
    }
    ui.painter().line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0, p.line.gamma_multiply(0.55)));
    let changes = model::preset_changes(ctx.state, preset).len();
    let right = rect.right() - 8.0;
    let changes_text = (changes > 0)
        .then(|| ctx.style.galley(ui, &format!("changes {changes}"), &tokens::CAPTION, p.ink2, f32::INFINITY));
    let right_width = changes_text.as_ref().map_or_else(|| in_use_width(ui, ctx), |text| text.size().x);
    let aside = ctx.style.galley(
        ui,
        if preset.built_in { "built in" } else { "yours" },
        &tokens::CAPTION,
        p.ink3,
        f32::INFINITY,
    );
    // The name gives way first: it is cut to the room between the left edge and the right-hand text, less the note
    // that follows it.
    let x = rect.left() + 16.0;
    let room = (right - right_width - NAME_RIGHT_GAP - x - NAME_ASIDE_GAP - aside.size().x).max(0.0);
    let label = preset_label(preset);
    let name = ctx.style.ellipsis(ui, &label, &tokens::LABEL, p.ink, room);
    let cut = name.elided;
    let name_width = name.size().x;
    ui.painter().galley(Pos2::new(x, rect.center().y - name.size().y / 2.0), name, p.ink);
    ui.painter().galley(pos2(x + name_width + NAME_ASIDE_GAP, rect.center().y - aside.size().y / 2.0), aside, p.ink3);
    if let Some(text) = changes_text {
        ui.painter().galley(pos2(right - text.size().x, rect.center().y - text.size().y / 2.0), text, p.ink2);
    } else {
        in_use_pill(ui, ctx, pos2(right, rect.center().y));
    }
    let response = widgets::full_on_hover(response, cut, || label);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, selected, &preset.name));
    if response.clicked() {
        ctx.act(&response, Action::SelectPreset(preset.name.clone()));
    }
    ctx.nav_row(ui, &response, selected, Action::SelectPreset(preset.name.clone()));
    if response.double_clicked() {
        ctx.act(&response, Action::PresetApply(preset.name.clone()));
    }
}

/// Space between the name of a preset and the text at the right of its row.
const NAME_RIGHT_GAP: f32 = 8.0;
/// Space between the name of a preset and the note that says where it comes from.
const NAME_ASIDE_GAP: f32 = 4.0;
/// What the `In use` pill takes besides its word: 6 of padding, the check, 3 of gap and 6 of padding.
const IN_USE_PAD: f32 = 6.0 + 12.0 + 3.0 + 6.0;

/// The word of the `In use` pill.
fn in_use_text(ui: &Ui, ctx: &Ctx<'_>) -> std::sync::Arc<egui::Galley> {
    ctx.style.galley(ui, "In use", &tokens::CAPTION, ctx.style.palette.sage, f32::INFINITY)
}

/// Width of the `In use` pill.
fn in_use_width(ui: &Ui, ctx: &Ctx<'_>) -> f32 {
    in_use_text(ui, ctx).size().x + IN_USE_PAD
}

/// The green `In use` pill with a check, right-aligned at `right`.
fn in_use_pill(ui: &Ui, ctx: &Ctx<'_>, right: Pos2) {
    let p = ctx.style.palette;
    let g = in_use_text(ui, ctx);
    let size = vec2(g.size().x + IN_USE_PAD, 16.0);
    let rect = Rect::from_min_size(pos2(right.x - size.x, right.y - size.y / 2.0), size);
    ui.painter().rect_filled(rect, 8.0, p.ok_bg);
    icons::paint_icon(
        ui.painter(),
        Rect::from_center_size(pos2(rect.left() + 6.0 + 4.0, rect.center().y), vec2(8.0, 8.0)),
        icons::CHECK,
        p.sage,
        1.0,
    );
    ui.painter().galley(pos2(rect.left() + 6.0 + 8.0 + 3.0, rect.center().y - g.size().y / 2.0), g, p.sage);
}

/// The selected preset: what it changes now and at the next start, and how to apply or remove it.
pub(super) fn detail(ui: &mut Ui, ctx: &mut Ctx<'_>) {
    let Some(preset) = ctx
        .state
        .presets
        .as_ref()
        .and_then(|rows| rows.iter().find(|r| r.name == ctx.state.selected_preset).or_else(|| rows.first()))
    else {
        return;
    };
    let changes = model::preset_changes(ctx.state, preset);
    {
        widgets::cards::detail_title(
            ui,
            ctx.style,
            &preset_label(preset),
            if preset.built_in { "Preset · built in" } else { "Preset · yours" },
        );
        ui.add_space(7.0);
        if let Some(doc) = preset_doc(preset) {
            paint::doc(ui, ctx, doc);
            ui.add_space(10.0);
        }
        if changes.is_empty() {
            accessories::note(ui, ctx.style, "Your settings already match it.", Tone::Ok, None);
            if !preset.built_in {
                delete_button(ui, ctx, preset);
            }
        } else {
            for live in [true, false] {
                let part: Vec<_> =
                    changes.iter().filter(|(name, _)| key(name).is_some_and(|k| k.live().is_some() == live)).collect();
                if part.is_empty() {
                    continue;
                }
                let heading = if live { "Applies now" } else { "At the next start" };
                widgets::cards::section_heading(ui, ctx.style, &format!("{heading} · {}", part.len()));
                diff_table(ui, ctx, &part);
            }
            if changes.iter().any(|(name, value)| {
                *name == "window.menu" && value.as_ref().and_then(toml::Value::as_str) == Some("original")
            }) && let Some(text) = catalog::entry("window.menu").and_then(|e| e.confirm)
            {
                ui.add_space(9.0);
                accessories::note(ui, ctx.style, text, Tone::Warn, None);
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let apply = widgets::button(
                    ui,
                    ctx.style,
                    &format!("Apply {}", preset_label(preset)),
                    ButtonKind::Primary,
                    true,
                    false,
                );
                ctx.on_click(&apply, || Action::PresetApply(preset.name.clone()));
                if !preset.built_in {
                    delete_button(ui, ctx, preset);
                }
            });
        }
        widgets::cards::section_heading(ui, ctx.style, "For one run");
        let line = format!("openosaka --preset {} play", preset.name);
        widgets::code_line(ui, ctx.style, &[CodePart { text: &line, colour: ctx.style.palette.ink }]);
        ui.add_space(10.0);
    }
}

fn delete_button(ui: &mut Ui, ctx: &mut Ctx<'_>, preset: &PresetRow) {
    let r = widgets::button(ui, ctx.style, "Delete…", ButtonKind::Danger, true, false);
    ctx.on_click(&r, || Action::PresetDelete(preset.name.clone()));
}

/// Three columns per change: the setting, its value now (struck through) and the value the preset sets.
fn diff_table(ui: &mut Ui, ctx: &Ctx<'_>, changes: &[&(&'static str, Option<toml::Value>)]) {
    let p = ctx.style.palette;
    let width = ui.available_width();
    let cols = [width * DIFF_COLUMNS[0], width * DIFF_COLUMNS[1], width * (1.0 - DIFF_COLUMNS[0] - DIFF_COLUMNS[1])];
    for (name, value) in changes.iter().map(|c| (c.0, &c.1)) {
        let (Some(entry), Some(k)) = (catalog::entry(name), key(name)) else { continue };
        let before = display_value(k, ctx.state.values.get(name).and_then(Option::as_ref));
        let after = display_value(k, value.as_ref());
        let cells = [
            ctx.style.galley(ui, catalog::standalone_label(entry), &tokens::CAPTION, p.ink2, cols[0] - 8.0),
            ctx.style.galley(ui, &before, &tokens::CAPTION, p.ink3, cols[1] - 8.0),
            ctx.style.galley(ui, &after, &tokens::LABEL, p.ink, cols[2] - 8.0),
        ];
        let height = cells.iter().map(|g| g.size().y).fold(0.0, f32::max) + 6.0;
        let (rect, _) = ui.allocate_exact_size(vec2(width, height + 1.0), Sense::hover());
        let mut x = rect.left();
        for (i, g) in cells.into_iter().enumerate() {
            let top = rect.top() + 3.0;
            if i == 1 {
                let mid = top + g.size().y / 2.0;
                ui.painter()
                    .line_segment([pos2(x + 4.0, mid), pos2(x + 4.0 + g.size().x, mid)], Stroke::new(1.0, p.ink3));
            }
            let colour = [p.ink2, p.ink3, p.ink][i];
            ui.painter().galley(pos2(x + 4.0, top), g, colour);
            x += cols[i];
        }
        ui.painter().line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0, p.line));
    }
}
