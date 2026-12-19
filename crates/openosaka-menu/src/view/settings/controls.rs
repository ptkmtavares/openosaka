//! The control of the detail page: pills, switch, slider, key cap, fields and the speed list.

use egui::{Id, Key as EKey, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use openosaka_config::keys::{Control, Key};

use crate::host::GpuKind;

use super::{
    format::{self, NumberChoice},
    paint, unavailable, value_text,
};
use crate::{
    catalog::Entry,
    model::Action,
    tokens::{self, Face, TypeStyle},
    view::{
        Ctx, events,
        widgets::{self, ButtonKind},
    },
};

/// The readout beside a slider: 13 px code face, extra bold. Source: the menu design.
const READOUT: TypeStyle = TypeStyle { size: 13.0, face: Face::Code, line: 1.0, tracking: 0.0, upper: false };
/// Narrowest the readout gets. Source: the menu design.
const READOUT_MIN_W: f32 = 48.0;
/// Gap between the parts of a slider row. Source: the menu design.
const RANGE_GAP: f32 = 6.0;
/// Height of a slider row: the thumb's 22 plus its margin.
const RANGE_H: f32 = 28.0;
/// Width of the field that adds a speed. Source: the menu design.
const ADD_FIELD_W: f32 = 84.0;
/// Width of the field of a stepper.
const STEPPER_FIELD_W: f32 = 96.0;
/// Widest the field of a window side gets.
const SIZE_FIELD_W: f32 = 140.0;
/// Height of a speed chip. Source: the menu design.
const CHIP_H: f32 = 22.0;
/// Border of a chip. Source: the menu design.
const CHIP_BORDER: f32 = 2.0;
/// Padding left of the number. Source: the menu design.
const CHIP_PAD_LEFT: f32 = 9.0;
/// Padding right of the cross.
const CHIP_PAD_RIGHT: f32 = 4.0;
/// Gap between the number and the cross button. Source: the menu design.
const CHIP_GAP: f32 = 3.0;
/// Padding of the cross button on each side. Source: the menu design.
const CHIP_BUTTON_PAD: f32 = 2.0;

/// One pill of a choice row.
struct Choice {
    /// The text the registry accepts.
    value: String,
    /// The label on the pill.
    label: String,
    /// The hint after the label (`640×480`).
    hint: Option<String>,
    /// Whether it is the current value.
    chosen: bool,
    /// Whether it asks for a picture instead of setting the value.
    pick: bool,
}

impl Choice {
    fn new(value: &str, label: &str, hint: Option<String>, chosen: bool) -> Self {
        Self { value: value.to_owned(), label: label.to_owned(), hint, chosen, pick: false }
    }
}

/// Draws the control that edits `entry`.
pub(super) fn control(ui: &mut Ui, ctx: &mut Ctx<'_>, entry: &Entry, k: &Key) {
    let enabled = unavailable(ctx, entry).is_none();
    let value = value_text(ctx, entry.key);
    if let Some(choices) = format::number_choices(entry.key) {
        let mut pills: Vec<Choice> = choices
            .iter()
            .map(|(v, label): &NumberChoice| Choice::new(v, label, None, format::same_number(&value, v)))
            .collect();
        if !pills.iter().any(|c| c.chosen) {
            let shown = format::display_value(k, ctx.value(entry.key));
            pills.push(Choice::new(&value, &shown, None, true));
        }
        choice_row(ui, ctx, entry, &pills, enabled, true);
        return;
    }
    match entry.key {
        "window.splash" => return splash_choice(ui, ctx, entry, &value, enabled),
        "graphics.gpu" => return gpu_choice(ui, ctx, entry, &value, enabled),
        "audio.device" => return sound_device_choice(ui, ctx, entry, &value, enabled),
        "wallpaper.output" => return screens_choice(ui, ctx, entry, &value, enabled),
        name if format::is_stepper(name) => return stepper(ui, ctx, entry, k, enabled),
        _ => {}
    }
    match k.control() {
        // The detail page of an on/off setting has the two pills `Off` and `On`; the switch is the
        // list's.
        Control::Bool => {
            let pills: Vec<Choice> = [("false", "Off"), ("true", "On")]
                .into_iter()
                .map(|(word, label)| {
                    let option = entry.options.iter().find(|o| o.value == word);
                    Choice::new(
                        word,
                        option.map_or(label, |o| o.label),
                        option.and_then(|o| o.detail).map(str::to_owned),
                        value == word,
                    )
                })
                .collect();
            choice_row(ui, ctx, entry, &pills, enabled, true);
        }
        Control::Choice(words) => {
            let pills: Vec<Choice> = words
                .iter()
                .map(|word| {
                    let option = entry.options.iter().find(|o| o.value == *word);
                    Choice::new(
                        word,
                        option.map_or(*word, |o| o.label),
                        option.and_then(|o| o.detail).map(str::to_owned),
                        value == *word,
                    )
                })
                .collect();
            choice_row(ui, ctx, entry, &pills, enabled, true);
        }
        Control::UInt { .. } if matches!(entry.key, "window.width" | "window.height") => size_field(ui, ctx, entry),
        Control::Binding => binding(ui, ctx, entry, &value),
        Control::FloatList => speed_list(ui, ctx, entry, enabled),
        _ => match format::slider_range(k) {
            Some(range) => slider_row(ui, ctx, entry, k, range, enabled),
            None => text_field(ui, ctx, entry, k, &value, enabled),
        },
    }
}

/// Pills that wrap at the width of the page.
/// With `radio`, the arrow keys move the choice; without, each pill is its own switch and the keys only move the focus.
fn choice_row(ui: &mut Ui, ctx: &mut Ctx<'_>, entry: &Entry, pills: &[Choice], enabled: bool, radio: bool) {
    let reason = unavailable(ctx, entry);
    let mut members: Vec<(Id, bool)> = Vec::with_capacity(pills.len());
    ui.horizontal_wrapped(|ui| {
        for pill in pills {
            let tween =
                events::tween_id(super::stamp_id(&format!("{}:{}", entry.key, pill.value)), events::Part::Stamp);
            let stamp = ctx.tweens.value(tween, ctx.now);
            let r = widgets::option_pill_hint(
                ui,
                ctx.style,
                &pill.label,
                pill.hint.as_deref(),
                pill.chosen,
                reason.is_some(),
                stamp,
            );
            members.push((r.id, reason.is_none()));
            if pill.chosen {
                ctx.prefer(&r);
            }
            ctx.on_click(&r, || {
                if enabled && pill.pick {
                    Action::ChoosePicture(entry.key)
                } else if enabled {
                    Action::Set(entry.key, pill.value.clone())
                } else {
                    Action::Why(reason.unwrap_or_default().to_owned())
                }
            });
        }
    });
    if enabled
        && radio
        && let Some(chosen) = super::super::nav::radio_step(ui, &members)
        && !pills[chosen].pick
    {
        ctx.push(Action::Set(entry.key, pills[chosen].value.clone()));
    }
}

/// The startup picture: the three keywords and a picture of the player's own.
fn splash_choice(ui: &mut Ui, ctx: &mut Ctx<'_>, entry: &Entry, value: &str, enabled: bool) {
    let keywords = [("openosaka", "OpenOsaka"), ("original", "Original"), ("off", "Off")];
    let own = !keywords.iter().any(|(word, _)| *word == value);
    let mut pills: Vec<Choice> =
        keywords.iter().map(|(word, label)| Choice::new(word, label, None, value == *word)).collect();
    let file = own.then(|| std::path::Path::new(value).file_name()).flatten().map(|n| n.to_string_lossy().into_owned());
    let mut picture = Choice::new(value, "A picture", file, own);
    picture.pick = true;
    pills.push(picture);
    choice_row(ui, ctx, entry, &pills, enabled, true);
}

/// The sound output: the system's own choice, or one of the devices this machine has.
fn sound_device_choice(ui: &mut Ui, ctx: &mut Ctx<'_>, entry: &Entry, value: &str, enabled: bool) {
    ctx.sound_devices |= ctx.state.sound_devices_wanted();
    let mut pills = vec![Choice::new("default", "Default", None, value == "default")];
    let devices = ctx.state.sound_devices.as_deref().unwrap_or_default();
    // A part of a name works in the settings file: the first device that has it is the chosen one.
    let needle = value.to_lowercase();
    let named = value != "default";
    let chosen = named
        .then(|| {
            let exact = devices.iter().position(|device| device.name.eq_ignore_ascii_case(value));
            exact.or_else(|| devices.iter().position(|device| device.name.to_lowercase().contains(&needle)))
        })
        .flatten();
    for (index, device) in devices.iter().enumerate() {
        let detail = device.default.then(|| "System default".to_owned());
        pills.push(Choice::new(&device.name, &device.name, detail, chosen == Some(index)));
    }
    // Before the devices are known, and for one that is not connected, the file's own text stays a pill, marked.
    if named && chosen.is_none() {
        let detail = ctx.state.sound_devices.is_some().then(|| "Not connected".to_owned());
        pills.push(Choice::new(value, value, detail, true));
    }
    choice_row(ui, ctx, entry, &pills, enabled, true);
}

/// The graphics card: let the game choose, or one of the cards this machine has.
fn gpu_choice(ui: &mut Ui, ctx: &mut Ctx<'_>, entry: &Entry, value: &str, enabled: bool) {
    ctx.gpus |= ctx.state.gpus_wanted();
    let keywords = [("auto", "Auto"), ("high-performance", "High performance"), ("low-power", "Low power")];
    let mut pills: Vec<Choice> =
        keywords.iter().map(|(word, label)| Choice::new(word, label, None, value == *word)).collect();
    let cards = ctx.state.gpus.as_deref().unwrap_or_default();
    // A part of a name works in the settings file: the first card that has it is the chosen one.
    let needle = value.to_lowercase();
    let named = !keywords.iter().any(|(word, _)| *word == value);
    let chosen = named.then(|| cards.iter().position(|card| card.name.to_lowercase().contains(&needle))).flatten();
    for (index, card) in cards.iter().enumerate() {
        let kind = match card.kind {
            GpuKind::Discrete => Some("Card"),
            GpuKind::Integrated => Some("In the processor"),
            GpuKind::Software => Some("Software"),
            GpuKind::Other => None,
        };
        pills.push(Choice::new(&card.name, &card.name, kind.map(str::to_owned), chosen == Some(index)));
    }
    if named && chosen.is_none() {
        pills.push(Choice::new(value, value, Some("Not found here".to_owned()), true));
    }
    choice_row(ui, ctx, entry, &pills, enabled, true);
}

/// The screens the wallpaper covers: all of them, or each one the player marks.
fn screens_choice(ui: &mut Ui, ctx: &mut Ctx<'_>, entry: &Entry, value: &str, enabled: bool) {
    ctx.screens |= ctx.state.screens_wanted();
    let known = ctx.state.screens.as_deref().unwrap_or_default();
    let all = value == "all";
    let listed: Vec<String> = if all { Vec::new() } else { openosaka_config::output_names(value) };
    let toggled = |name: &str| crate::model::screen_value(value, name, known);
    let mut pills = vec![Choice::new("all", "All screens", None, all)];
    for screen in known {
        let size = format!("{}×{}", screen.size.0, screen.size.1);
        pills.push(Choice::new(&toggled(&screen.name), &screen.name, Some(size), listed.contains(&screen.name)));
    }
    // A screen the file names that is not connected stays in the list, marked, until it is turned off.
    for name in listed.iter().filter(|name| !known.iter().any(|screen| screen.name == **name)) {
        pills.push(Choice::new(&toggled(name), name, Some("Not connected".to_owned()), true));
    }
    choice_row(ui, ctx, entry, &pills, enabled, false);
}

/// Whose draft of a setting the model holds: `true` for the wallpaper's own copy of the control.
fn draft_owner(key: &str) -> Id {
    Id::unique(("settings-draft-owner", key))
}

/// The text typed into the field of `key` and not committed yet, for the copy of the control being drawn.
///
/// A shared setting that the wallpaper overrides has its control drawn twice, and the model keeps one draft per key.
/// The copy that last edited the draft owns it and the other copy shows its value, so that a half-typed number and its
/// error line stay in the field they were typed in.
fn draft<'a>(ui: &Ui, ctx: &Ctx<'a>, key: &str) -> Option<&'a String> {
    let owner = ui.ctx().data(|data| data.get_temp::<bool>(draft_owner(key)));
    let mine = owner.is_none_or(|wallpaper| wallpaper == ctx.wallpaper);
    mine.then(|| ctx.state.drafts.get(key)).flatten()
}

/// Edits the draft of `key` from the control being drawn, which becomes its owner.
fn edit_draft(ui: &Ui, ctx: &mut Ctx<'_>, response: &egui::Response, key: &'static str, text: String) {
    ui.ctx().data_mut(|data| data.insert_temp(draft_owner(key), ctx.wallpaper));
    ctx.act(response, Action::Draft(key, text));
}

/// A number edited with a field and two buttons: the frame cap and the speed.
fn stepper(ui: &mut Ui, ctx: &mut Ctx<'_>, entry: &Entry, k: &Key, enabled: bool) {
    let current = ctx.value(entry.key).and_then(format::number).unwrap_or(0.0);
    let shown = format::number_text(current);
    let mut text = draft(ui, ctx, entry.key).cloned().unwrap_or_else(|| shown.clone());
    let problem = (!text.is_empty()).then(|| k.parse_cli(&text).err()).flatten();
    ui.horizontal(|ui| {
        let down = paint::step_button(ui, ctx, "−", enabled && format::can_step(entry.key, current, false));
        let r = ui
            .allocate_ui(vec2(STEPPER_FIELD_W, tokens::PILL), |ui| {
                ui.add_enabled_ui(enabled, |ui| {
                    widgets::field(ui, ctx.style, &mut text, "Number", false, problem.is_some())
                })
                .inner
            })
            .inner;
        let up = paint::step_button(ui, ctx, "+", enabled && format::can_step(entry.key, current, true));
        ui.label(ctx.style.rich(format::unit(entry.key, current), &tokens::NOTE, ctx.style.palette.ink3));
        if r.changed() {
            edit_draft(ui, ctx, &r, entry.key, text.clone());
        }
        if r.lost_focus() && problem.is_none() && !text.is_empty() && text != shown {
            ctx.act(&r, Action::TextCommit(entry.key, text.clone()));
        }
        let step = |up| Action::Set(entry.key, format::number_text(format::stepped(entry.key, current, up)));
        ctx.on_click(&down, || step(false));
        ctx.on_click(&up, || step(true));
    });
    if let Some(error) = problem {
        paint::error_line(ui, ctx, &error.to_string());
    }
}

/// `−`, the track, `+` and the readout on one line.
fn slider_row(ui: &mut Ui, ctx: &mut Ctx<'_>, entry: &Entry, k: &Key, range: (f32, f32), enabled: bool) {
    let current = ctx.value(entry.key);
    let mut number = current.and_then(format::number).map_or(range.0, |n| n as f32);
    let default = k.default_value().as_ref().and_then(format::number).map_or(range.0, |n| n as f32);
    let step = format::slider_step(k);
    // A drag shows its value here and reaches the game when the pointer lets go, not at every tick.
    let held_id = egui::Id::unique(("slider-held", entry.key, ctx.wallpaper));
    let held: Option<f32> = ui.data(|data| data.get_temp(held_id));
    if let Some(held) = held {
        number = held;
    }
    let snap = |number: f32| {
        let snapped = f64::from(range.0) + ((f64::from(number) - f64::from(range.0)) / step).round() * step;
        (snapped * 1e4).round() / 1e4
    };
    let shown = |number: f32| {
        let value = match k.control() {
            Control::UInt { .. } => toml::Value::Integer(snap(number) as i64),
            _ => toml::Value::Float(snap(number)),
        };
        format::display_value(k, Some(&value))
    };
    let text = if held.is_some() { shown(number) } else { format::display_value(k, current) };
    let readout = ctx.style.galley(ui, &text, &READOUT, ctx.style.palette.ink, f32::INFINITY);
    let readout_w = readout.size().x.max(READOUT_MIN_W);
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), RANGE_H), Sense::hover());
    let at = |x: f32, w: f32| Rect::from_min_size(pos2(x, row.center().y - RANGE_H / 2.0), vec2(w, RANGE_H));
    let button_at = |x: f32| {
        Rect::from_center_size(
            pos2(x + paint::STEP_BUTTON / 2.0, row.center().y),
            vec2(paint::STEP_BUTTON, paint::STEP_BUTTON),
        )
    };
    let track_x = row.left() + paint::STEP_BUTTON + RANGE_GAP;
    let track_w = (row.width() - 2.0 * paint::STEP_BUTTON - readout_w - 3.0 * RANGE_GAP).max(20.0);
    let up_x = track_x + track_w + RANGE_GAP;
    let down = paint::step_button(
        &mut ui.new_child(UiBuilder::new().max_rect(button_at(row.left())).id_salt("down")),
        ctx,
        "−",
        enabled,
    );
    ctx.on_click(&down, || Action::Step(entry.key, -step));
    let previous = snap(number);
    let slid = widgets::slider(
        &mut ui.new_child(UiBuilder::new().max_rect(at(track_x, track_w)).id_salt("track")),
        ctx.style,
        &mut number,
        range.0..=range.1,
        default,
        enabled,
    );
    let mut text = text;
    if slid.changed() {
        let next = snap(number);
        if (next - previous).abs() > f64::EPSILON {
            ctx.out.push(Action::Slide(next > previous));
        }
    }
    if slid.dragged() || slid.is_pointer_button_down_on() {
        ui.data_mut(|data| data.insert_temp(held_id, number));
        text = shown(number);
    } else if held.is_some() {
        ui.data_mut(|data| data.remove_temp::<f32>(held_id));
        ctx.act(&slid, Action::Drag(entry.key, snap(number).to_string()));
        ctx.act(&slid, Action::DragEnd(entry.key));
    } else if slid.changed() {
        ctx.act(&slid, Action::Drag(entry.key, snap(number).to_string()));
        ctx.act(&slid, Action::DragEnd(entry.key));
    }
    let readout = if text == readout.text() {
        readout
    } else {
        ctx.style.galley(ui, &text, &READOUT, ctx.style.palette.ink, f32::INFINITY)
    };
    let up = paint::step_button(
        &mut ui.new_child(UiBuilder::new().max_rect(button_at(up_x)).id_salt("up")),
        ctx,
        "+",
        enabled,
    );
    ctx.on_click(&up, || Action::Step(entry.key, step));
    let right = row.right();
    ui.painter().galley(
        pos2(right - readout.size().x, row.center().y - readout.size().y / 2.0),
        readout,
        ctx.style.palette.ink,
    );
}

/// The key cap, with its capture links and the error of a refused key.
fn binding(ui: &mut Ui, ctx: &mut Ctx<'_>, entry: &Entry, value: &str) {
    let capture = ctx.state.capture == Some(entry.key) && ctx.state.capture_wp == ctx.wallpaper;
    ui.horizontal(|ui| {
        let label = crate::model::binding_label(value);
        let keyboard_only = matches!(entry.key, "controls.back_key" | "controls.peek_key" | "controls.search_key");
        let waiting = if keyboard_only { "Press a key…" } else { "Press a key or click…" };
        let shown = if capture { waiting } else { label.as_str() };
        let r = widgets::key_cap(ui, ctx.style, shown, capture);
        ctx.on_click(&r, || Action::Capture(entry.key));
        if capture {
            // The pointer rests on the key cap after the click that began the capture: a press there is an answer too.
            let r = widgets::controls::link(ui, ctx.style, "Turn off", ctx.style.palette.ink);
            ctx.on_click(&r, || Action::Bind("off".into()));
            let mut keep = vec![r.rect];
            let r = widgets::controls::link(ui, ctx.style, "Cancel", ctx.style.palette.ink);
            ctx.on_click(&r, || Action::CaptureCancel);
            keep.push(r.rect);
            ui.ctx().data_mut(|data| data.insert_temp(Id::unique(crate::capture::KEEP_ID), keep));
        }
    });
    if let Some(error) = ctx.state.capture_error.as_deref().filter(|_| capture) {
        paint::error_line(ui, ctx, error);
    }
}

/// The field of one side of the window size, with its unit.
fn size_field(ui: &mut Ui, ctx: &mut Ctx<'_>, entry: &Entry) {
    let name = entry.key;
    let unit = ctx.style.galley(ui, "pixels", &tokens::NOTE, ctx.style.palette.ink3, f32::INFINITY);
    let field_w = (ui.available_width() - unit.size().x - ui.spacing().item_spacing.x).clamp(40.0, SIZE_FIELD_W);
    let current = value_text(ctx, name);
    let mut draft = ctx.state.drafts.get(name).cloned().unwrap_or_else(|| current.clone());
    ui.horizontal(|ui| {
        let r = ui
            .allocate_ui(vec2(field_w, tokens::PILL), |ui| {
                widgets::field(ui, ctx.style, &mut draft, entry.label, false, false)
            })
            .inner;
        ui.label(ctx.style.rich("pixels", &tokens::NOTE, ctx.style.palette.ink3));
        if r.changed() {
            ctx.act(&r, Action::Draft(name, draft.clone()));
        }
        if r.lost_focus()
            && draft != current
            && let Ok(n) = draft.parse()
        {
            ctx.act(&r, Action::SizeSet(name, n));
        }
    });
}

/// The chips of a list of speeds and the field that adds one.
fn speed_list(ui: &mut Ui, ctx: &mut Ctx<'_>, entry: &Entry, enabled: bool) {
    let p = ctx.style.palette;
    let items: Vec<toml::Value> = match ctx.state.values.get(entry.key) {
        Some(Some(toml::Value::Array(items))) => items.clone(),
        _ => Vec::new(),
    };
    ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
    ui.horizontal_wrapped(|ui| {
        for (i, item) in items.iter().enumerate() {
            let label = format::number(item).map_or_else(|| item.to_string(), |n| format!("{n}×"));
            let g = ctx.style.galley(ui, &label, &tokens::CHIP, p.ink, f32::INFINITY);
            let x = ctx.style.galley(ui, "×", &tokens::CHIP_REMOVE, p.ink3, f32::INFINITY);
            // Border, the padding, the number, the gap, the button (its glyph and 2 on each side), the padding, the border.
            let width = CHIP_BORDER
                + CHIP_PAD_LEFT
                + g.size().x
                + CHIP_GAP
                + x.size().x
                + 2.0 * CHIP_BUTTON_PAD
                + CHIP_PAD_RIGHT
                + CHIP_BORDER;
            let (rect, _) = ui.allocate_exact_size(vec2(width, CHIP_H), Sense::hover());
            crate::view::shapes::fill(ui.painter(), rect, CHIP_H / 2.0, p.card2);
            ui.painter().rect_stroke(rect, CHIP_H / 2.0, Stroke::new(2.0, p.line), egui::StrokeKind::Inside);
            ui.painter().galley(
                pos2(rect.left() + CHIP_BORDER + CHIP_PAD_LEFT, rect.center().y - g.size().y / 2.0),
                g,
                p.ink,
            );
            let button_width = x.size().x + 2.0 * CHIP_BUTTON_PAD;
            let cross = Rect::from_min_max(
                pos2(rect.right() - CHIP_BORDER - CHIP_PAD_RIGHT - button_width, rect.top()),
                rect.right_bottom(),
            );
            let can_remove = enabled && items.len() > 1;
            let r = ui.interact(
                cross,
                egui::Id::unique(("remove", entry.key, i)),
                if can_remove { Sense::click() } else { Sense::hover() },
            );
            let r = crate::view::cursor::unless(r, !can_remove);
            let ink = if r.hovered() && can_remove { p.danger } else { p.ink3 };
            ui.painter().galley(pos2(cross.left() + CHIP_BUTTON_PAD, rect.center().y - x.size().y / 2.0), x, ink);
            ctx.on_click(&r, || Action::ListDelete(entry.key, i));
        }
        let mut text = ctx.state.drafts.get(entry.key).cloned().unwrap_or_default();
        let r = ui
            .allocate_ui(vec2(ADD_FIELD_W, tokens::PILL), |ui| {
                widgets::field(ui, ctx.style, &mut text, "add", false, false)
            })
            .inner;
        if r.changed() {
            ctx.act(&r, Action::Draft(entry.key, text.clone()));
        }
        if r.lost_focus()
            && ui.input(|i| i.key_pressed(EKey::Enter))
            && let Ok(n) = text.parse()
        {
            ctx.act(&r, Action::ListAdd(entry.key, n));
            ctx.push(Action::Draft(entry.key, String::new()));
        }
    });
    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
}

/// A text or path field, with `Choose…` for a path and the registry's complaint about a value it refuses.
fn text_field(ui: &mut Ui, ctx: &mut Ctx<'_>, entry: &Entry, k: &Key, value: &str, enabled: bool) {
    let path = matches!(k.control(), Control::Path);
    let mut text = draft(ui, ctx, entry.key).cloned().unwrap_or_else(|| value.to_owned());
    let problem = (!text.is_empty()).then(|| k.parse_cli(&text).err()).flatten();
    // A row of a known height, so that the field and the button beside it share one centre line.
    let row = vec2(ui.available_width(), tokens::PILL.max(tokens::BUTTON_H + 4.0));
    ui.allocate_ui_with_layout(row, egui::Layout::left_to_right(egui::Align::Center), |ui| {
        let choose = if path {
            ctx.style.galley(ui, "Choose…", &tokens::BUTTON, ctx.style.palette.ink, f32::INFINITY).size().x
                + 20.0
                + ui.spacing().item_spacing.x
        } else {
            0.0
        };
        let width = (ui.available_width() - choose).max(40.0);
        let r = ui
            .allocate_ui(vec2(width, tokens::PILL), |ui| {
                ui.add_enabled_ui(enabled, |ui| {
                    widgets::field(ui, ctx.style, &mut text, "Not set", false, problem.is_some())
                })
                .inner
            })
            .inner;
        if r.changed() {
            edit_draft(ui, ctx, &r, entry.key, text.clone());
        }
        if r.lost_focus() && problem.is_none() && (ui.input(|i| i.key_pressed(EKey::Enter)) || text != value) {
            ctx.act(&r, Action::TextCommit(entry.key, text.clone()));
        }
        if path {
            let browse = widgets::button(ui, ctx.style, "Choose…", ButtonKind::Quiet, enabled, false);
            ctx.on_click(&browse, || Action::Browse(entry.key));
        }
    });
    if let Some(error) = problem {
        paint::error_line(ui, ctx, &error.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::State, motion::Tweens, view::style::Style};
    use std::{collections::HashMap, time::Instant};

    #[test]
    fn dragging_the_slider_sounds_each_direction_without_saving_until_release() {
        use crate::host::{Cue, Request};
        use egui::{Event, Modifiers, PointerButton, pos2};

        let egui = egui::Context::default();
        let mut state = State::new();
        let entry = crate::catalog::entry("audio.volume").expect("volume entry");
        let key = openosaka_config::keys::key(entry.key).expect("volume key");
        state.values.insert(entry.key, Some(toml::Value::Integer(50)));
        let now = Instant::now();
        let style = Style { palette: &tokens::LIGHT, text: 1.0, reduced_motion: true, now };
        let (mut tweens, mut anchors, mut source) = (Tweens::default(), HashMap::new(), None);
        let mut frame = |events| {
            let mut actions = Vec::new();
            let input = egui::RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(400.0, 100.0))),
                ..Default::default()
            };
            let mut output = egui.run_ui(input, |ui| {
                let mut ctx = Ctx {
                    state: &state,
                    style: &style,
                    tweens: &mut tweens,
                    out: &mut actions,
                    anchors: &mut anchors,
                    src: &mut source,
                    reveal: false,
                    to_group: None,
                    focus_search: false,
                    now,
                    wallpaper: false,
                    nav: Default::default(),
                    stickers: &Default::default(),
                    wanted: Vec::new(),
                    gpus: false,
                    screens: false,
                    sound_devices: false,
                };
                slider_row(ui, &mut ctx, entry, key, (0.0, 100.0), true);
            });
            output.textures_delta.clear();
            let mut requests = Vec::new();
            for action in actions {
                crate::model::reduce(&mut state, action, &mut requests);
            }
            requests
        };
        let center = pos2(180.0, RANGE_H / 2.0);
        let right = pos2(270.0, center.y);
        let left = pos2(90.0, center.y);
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(Vec::new());
        assert!(frame(vec![Event::PointerMoved(center)]).is_empty(), "hover stays silent");
        frame(vec![button(center, true)]);
        assert_eq!(frame(vec![Event::PointerMoved(right)]), [Request::Cue(Cue::StepUp)]);
        assert!(frame(vec![Event::PointerMoved(right)]).is_empty(), "the displayed value did not change");
        assert_eq!(frame(vec![Event::PointerMoved(left)]), [Request::Cue(Cue::StepDown)]);
        assert!(
            matches!(frame(vec![button(left, false)]).as_slice(), [Request::Write(pairs)] if pairs[0].0 == "audio.volume")
        );
    }

    #[test]
    fn a_draft_stays_in_the_copy_of_the_control_that_typed_it() {
        let egui = egui::Context::default();
        let mut state = State::new();
        state.drafts.insert("frame.max_fps", "12x".into());
        let now = Instant::now();
        let style = Style { palette: &tokens::LIGHT, text: 1.0, reduced_motion: false, now };
        let (mut tweens, mut out, mut anchors, mut source) = (Tweens::default(), Vec::new(), HashMap::new(), None);
        let mut shown = Vec::new();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(200.0, 100.0))),
            ..Default::default()
        };
        let mut output = egui.run_ui(input, |ui| {
            let mut ctx = Ctx {
                state: &state,
                style: &style,
                tweens: &mut tweens,
                out: &mut out,
                anchors: &mut anchors,
                src: &mut source,
                reveal: false,
                to_group: None,
                focus_search: false,
                now,
                wallpaper: true,
                nav: Default::default(),
                stickers: &Default::default(),
                wanted: Vec::new(),
                gpus: false,
                screens: false,
                sound_devices: false,
            };
            let field = ui.allocate_response(vec2(10.0, 10.0), Sense::hover());
            edit_draft(ui, &mut ctx, &field, "frame.max_fps", "12x".into());
            for wallpaper in [true, false] {
                ctx.wallpaper = wallpaper;
                shown.push(draft(ui, &ctx, "frame.max_fps").is_some());
            }
            ctx.wallpaper = false;
            edit_draft(ui, &mut ctx, &field, "frame.max_fps", "13y".into());
            for wallpaper in [true, false] {
                ctx.wallpaper = wallpaper;
                shown.push(draft(ui, &ctx, "frame.max_fps").is_some());
            }
        });
        output.textures_delta.clear();
        assert_eq!(shown, [true, false, false, true], "typed on the wallpaper's copy, then on the shared one");
    }
}
