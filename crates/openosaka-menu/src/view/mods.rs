//! The mod load order and its selected detail.
use egui::{Id, Key, Rect, Sense, Ui, pos2, vec2};

use crate::{
    host::{ExitOp, ModRow, ModStatus, RuleOperation},
    model::{
        Action, ModFilter, Tab, has_shaders, mod_applied, mod_items, mod_problem, mod_summary, overlaps, req_status,
    },
    tokens,
    view::{
        Ctx, events, icons, layout, saves,
        style::Tone,
        widgets::{
            self, ButtonKind, FactKind, accessories,
            cards::{self, DropSide, Pill, PillKind},
            controls,
        },
    },
};

/// Stable animation target for a mod's list row.
pub(crate) fn row_id(mod_id: &str) -> Id {
    Id::unique(("mod-row", mod_id))
}

/// Draws the mod list and the selected mod's detail inside the spread.
pub(crate) fn show(ui: &mut Ui, ctx: &mut Ctx<'_>, spread: Rect) {
    let viewport_width = layout::viewport_width(spread);
    let width = layout::other_detail(viewport_width).min(spread.width());
    let spread = layout::snap(ui, spread.shrink(layout::SPREAD_PAD));
    let split = spread.right() - width;
    let left = Rect::from_min_max(spread.min, pos2(split, spread.bottom()));
    let right = Rect::from_min_max(pos2(split, spread.top()), spread.max);
    layout::paint_right_page(ui.painter(), right, ctx.style.palette);
    ctx.nav.detail_from(right.left() + layout::COLUMN_RULE);
    let mut list = ui.new_child(egui::UiBuilder::new().id_salt("mods-list-page").max_rect(left));
    list.set_clip_rect(left.intersect(ui.clip_rect()));
    list.spacing_mut().item_spacing.y = 0.0;
    let Some(view) = ctx.state.mods.as_ref() else {
        let message = if ctx.state.mods_answered { "This build has no mod support." } else { "Loading mods..." };
        list.label(ctx.style.rich(message, &tokens::BODY, ctx.style.palette.ink3));
        return;
    };
    let rows = &view.mods;
    toolbar(&mut list, ctx, rows);
    let bottom_bar = Rect::from_min_max(pos2(left.left(), left.bottom() - layout::TOOLBAR_H), left.max);
    let bottom = bottom_bar.top();
    let height = (bottom - list.cursor().top()).max(0.0);
    let query = ctx.state.mods_search.trim().to_lowercase();
    let visible: Vec<&ModRow> = rows
        .iter()
        .filter(|row| {
            (query.is_empty()
                || row.id.to_lowercase().contains(&query)
                || row.name.as_deref().unwrap_or("").to_lowercase().contains(&query))
                && (ctx.state.mod_filter == ModFilter::All || mod_problem(rows, row).is_some())
        })
        .collect();
    let enabled: Vec<&ModRow> = visible.iter().copied().filter(|row| row.state != ModStatus::Disabled).collect();
    let disabled: Vec<&ModRow> = visible.iter().copied().filter(|row| row.state == ModStatus::Disabled).collect();
    let can_drag = query.is_empty() && ctx.state.mod_filter == ModFilter::All;
    let drag_key = Id::unique("mods-drag");
    let mut dragging = ui.ctx().data(|d| d.get_temp::<String>(drag_key));
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let mut target: Option<(String, bool)> = None;
    let mut selected_response = None;
    egui::ScrollArea::vertical().id_salt(("mods", ctx.state.mod_filter == ModFilter::LeftOut)).max_height(height).show(
        &mut list,
        |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut headers: Vec<(Rect, String, Option<&str>)> = Vec::new();
            let note = Some("a later mod wins over an earlier one");
            headers.push((section_header(ui, ctx, "Load order", note), "Load order".to_owned(), note));
            if enabled.is_empty() {
                layout::empty_list_section(ui, ctx.style, Some("No mod is on"), "The game plays its own content.");
            }
            for row in &enabled {
                draw_row(ui, ctx, rows, row, can_drag, &mut dragging, pointer, &mut target, &mut selected_response);
            }
            let off = format!("Off · {}", disabled.len());
            headers.push((section_header(ui, ctx, &off, None), off, None));
            if disabled.is_empty() {
                layout::empty_list_section(ui, ctx.style, None, "Every installed mod is on.");
            }
            for row in &disabled {
                draw_row(ui, ctx, rows, row, false, &mut dragging, pointer, &mut target, &mut selected_response);
            }
            super::saves::sticky_section(ui, ctx.style, &headers, None);
        },
    );
    if ui.input(|i| i.pointer.any_released()) {
        if let (Some(source), Some((destination, after))) = (dragging.take(), target) {
            ctx.push(Action::ReorderMod(source, destination, after));
        }
        dragging = None;
    }
    ui.ctx().data_mut(|d| {
        if let Some(id) = dragging {
            d.insert_temp(drag_key, id);
        } else {
            d.remove::<String>(drag_key);
        }
    });
    layout::toolbar_rule(ui.painter(), bottom_bar, false, ctx.style.palette.line);
    let mut footer = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("mods-footer")
            .max_rect(layout::toolbar_controls(bottom_bar, false))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    footer.horizontal_centered(|ui| {
        let add = widgets::button_icon(ui, ctx.style, "Add a mod…", icons::PLUS, ButtonKind::Raised, true, false);
        ctx.on_click(&add, || Action::AddMod);
        ui.add(
            egui::Label::new(ctx.style.rich(
                "Mod changes apply from the next start.",
                &tokens::CAPTION,
                ctx.style.palette.ink2,
            ))
            .wrap(),
        );
    });
    if let Some(row) =
        ctx.state.selected_mod.as_ref().and_then(|id| rows.iter().find(|r| &r.id == id)).or_else(|| rows.first())
    {
        keyboard(ui, ctx, row, selected_response.as_ref());
        show_detail(ui, ctx, right, rows, row);
    } else {
        layout::detail_page(ui, right, 0.0, "no-mods", |ui| {
            widgets::cards::detail_title(ui, ctx.style, "No mods installed", "");
            ui.label(ctx.style.rich(
                "Add a folder or a .zip that has a mod.toml.",
                &tokens::BODY,
                ctx.style.palette.ink2,
            ));
        });
    }
}

fn toolbar(ui: &mut Ui, ctx: &mut Ctx<'_>, rows: &[ModRow]) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), layout::TOOLBAR_H), Sense::hover());
    layout::toolbar_rule(ui.painter(), rect, true, ctx.style.palette.line);
    let count = rows.iter().filter(|r| mod_problem(rows, r).is_some()).count();
    let mut bar = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("mods-toolbar")
            .max_rect(layout::toolbar_controls(rect, true))
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    let selected = usize::from(ctx.state.mod_filter == ModFilter::LeftOut);
    let left_out = format!("Left out · {count}");
    let items = [("All", None), (left_out.as_str(), None)];
    if let Some(index) = controls::segmented(&mut bar, ctx.style, &items, selected) {
        ctx.push(Action::ModFilter(if index == 0 { ModFilter::All } else { ModFilter::LeftOut }));
    }
    let mut search = ctx.state.mods_search.clone();
    let response = widgets::field(&mut bar, ctx.style, &mut search, "Find a mod", true, false);
    if ctx.focus_search {
        response.request_focus();
    }
    super::nav::search_down(&bar, &response);
    if response.changed() {
        ctx.act(&response, Action::Search(Tab::Mods, search));
    }
}

fn section_header(ui: &mut Ui, ctx: &Ctx<'_>, title: &str, note: Option<&str>) -> Rect {
    super::saves::section(ui, ctx.style, title, note, None)
}

#[expect(clippy::too_many_arguments, reason = "The row shares drag and focus state with its list.")]
fn draw_row(
    ui: &mut Ui,
    ctx: &mut Ctx<'_>,
    rows: &[ModRow],
    row: &ModRow,
    can_drag: bool,
    dragging: &mut Option<String>,
    pointer: Option<egui::Pos2>,
    target: &mut Option<(String, bool)>,
    selected_response: &mut Option<egui::Response>,
) {
    let selected = ctx
        .state
        .selected_mod
        .as_deref()
        .map_or_else(|| rows.first().is_some_and(|first| first.id == row.id), |id| id == row.id);
    let enabled = row.state != ModStatus::Disabled;
    let queued_remove = ctx.state.ops.iter().any(|op| matches!(op, ExitOp::ModRemove(id) if id == &row.id));
    let queued_build = ctx.state.ops.iter().any(|op| matches!(op, ExitOp::ModBuild(id) if id == &row.id));
    let changed = ctx
        .state
        .mods_running
        .as_ref()
        .and_then(|v| v.mods.iter().find(|m| m.id == row.id))
        .is_some_and(|m| (m.state != ModStatus::Disabled) != enabled);
    let problem = mod_problem(rows, row);
    let pill = if queued_remove {
        Some(Pill { text: "removed · next start", kind: PillKind::Next })
    } else if queued_build {
        Some(Pill { text: "rebuilds", kind: PillKind::Next })
    } else if changed {
        Some(Pill { text: if enabled { "on · next start" } else { "off · next start" }, kind: PillKind::Next })
    } else if problem.is_some() {
        Some(if row.state == ModStatus::Stale {
            Pill { text: "Needs rebuild", kind: PillKind::Warn }
        } else {
            Pill { text: "Left out", kind: PillKind::Danger }
        })
    } else if enabled && !overlaps(rows, row, &ctx.state.ops).is_empty() {
        Some(Pill { text: "overlaps", kind: PillKind::Muted })
    } else {
        None
    };
    let state_icon = match pill.as_ref().map(|pill| pill.kind) {
        Some(PillKind::Warn) => Some(icons::WARN),
        Some(PillKind::Danger) => Some(icons::STOP),
        _ => None,
    };
    let next_rect = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), tokens::MOD_ROW));
    let side = if enabled
        && dragging.as_ref().is_some_and(|id| id != &row.id)
        && pointer.is_some_and(|p| next_rect.contains(p))
    {
        let after = pointer.is_some_and(|p| p.y > next_rect.center().y);
        *target = Some((row.id.clone(), after));
        if after { DropSide::After } else { DropSide::Before }
    } else {
        DropSide::None
    };
    let flash = ctx.tweens.value(events::tween_id(row_id(&row.id), events::Part::RowFlash), ctx.now);
    let order = row.position.map(|v| v.to_string()).unwrap_or_default();
    let knob_id = row_id(&row.id).with("knob");
    let previous = ui.ctx().data_mut(|data| {
        let previous = data.get_temp::<bool>(knob_id);
        data.insert_temp(knob_id, enabled);
        previous
    });
    let knob = widgets::switch_knob(
        ctx.tweens,
        knob_id,
        enabled,
        previous.is_some_and(|old| old != enabled),
        ctx.style.reduced_motion,
        ctx.now,
    );
    let (response, switch) = ui
        .push_id((&row.id, "mod"), |ui| {
            cards::mod_row_icon(
                ui,
                ctx.style,
                &cards::ModRow {
                    name: row.name.as_deref().unwrap_or(&row.id),
                    version: row.version.as_deref().unwrap_or(""),
                    order: &order,
                    state: pill,
                    selected,
                    enabled,
                    grip: can_drag && enabled,
                    knob,
                    dragging: dragging.as_ref() == Some(&row.id),
                    drop: side,
                    flash,
                    reduced: ctx.style.reduced_motion,
                },
                state_icon,
            )
        })
        .inner;
    ctx.nav_row(ui, &response, selected, Action::SelectMod(row.id.clone()));
    ctx.anchor(&response);
    if selected && ctx.reveal {
        widgets::reveal(ui, response.rect);
    }
    if selected {
        *selected_response = Some(response.clone());
    }
    if can_drag && enabled {
        let grip = Rect::from_center_size(
            pos2(response.rect.left() + 36.0, response.rect.center().y),
            vec2(18.0, response.rect.height()),
        );
        let drag = super::cursor::grab(ui.interact(grip, response.id.with("grip"), Sense::drag()));
        if drag.drag_started() {
            *dragging = Some(row.id.clone());
        }
    }
    if switch.clicked() {
        ctx.act(&switch, Action::ToggleMod(row.id.clone()));
    } else if response.clicked() {
        ctx.act(&response, Action::SelectMod(row.id.clone()));
    }
}

/// Alt+Up and Alt+Down on the focused row move the mod through the load order (the plain arrows are the shared row
/// navigation of `nav`).
fn keyboard(ui: &Ui, ctx: &mut Ctx<'_>, row: &ModRow, selected: Option<&egui::Response>) {
    let Some(response) = selected.filter(|r| r.has_focus()) else {
        return;
    };
    let delta = ui.input_mut(|i| {
        if i.consume_key(egui::Modifiers::ALT, Key::ArrowUp) {
            -1
        } else if i.consume_key(egui::Modifiers::ALT, Key::ArrowDown) {
            1
        } else {
            0
        }
    });
    if delta == 0 {
        return;
    }
    let neighbour = ctx.state.mods.as_ref().and_then(|view| {
        view.mods
            .iter()
            .position(|m| m.id == row.id)
            .and_then(|i| i.checked_add_signed(delta as isize))
            .and_then(|i| view.mods.get(i))
    });
    if row.state != ModStatus::Disabled && neighbour.is_some_and(|m| m.state != ModStatus::Disabled) {
        ctx.act(response, Action::MoveMod(row.id.clone(), delta));
    } else {
        ctx.act(response, Action::Why("There is no mod to move past in that direction.".into()));
    }
}

fn show_detail(ui: &mut Ui, ctx: &mut Ctx<'_>, page: Rect, rows: &[ModRow], row: &ModRow) {
    let subject = Id::unique("mods-detail-subject");
    let changed = ui.ctx().data_mut(|d| {
        let old = d.get_temp::<String>(subject);
        if old.as_deref() != Some(&row.id) {
            d.insert_temp(subject, row.id.clone());
            true
        } else {
            false
        }
    });
    let fade = Id::unique("mods-detail-fade");
    if changed && !ctx.style.reduced_motion {
        ctx.tweens.start(fade, tokens::FADE_IN, ctx.now);
    }
    let opacity = ctx.tweens.value(fade, ctx.now).unwrap_or(1.0);
    layout::detail_page(ui, page, 0.0, ("mod-detail", &row.id), |ui| {
        ui.multiply_opacity(opacity);
        cards::detail_title(
            ui,
            ctx.style,
            row.name.as_deref().unwrap_or(&row.id),
            &match row.version.as_deref() {
                Some(version) => format!("{} · {version} · 改造", row.id),
                None => format!("{} · 改造", row.id),
            },
        );
        if let Some(description) = &row.description {
            let width = ui.available_width();
            ui.label(ctx.style.galley(ui, description, &tokens::BODY, ctx.style.palette.ink, width));
            ui.add_space(8.0);
        }
        let enabled = row.state != ModStatus::Disabled;
        let removed = ctx.state.ops.iter().any(|op| matches!(op, ExitOp::ModRemove(id) if id == &row.id));
        let rebuilt = ctx.state.ops.iter().any(|op| matches!(op, ExitOp::ModBuild(id) if id == &row.id));
        let running = ctx.state.mods_running.as_ref().is_some_and(|view| {
            view.mods.iter().find(|m| m.id == row.id).is_some_and(|m| mod_applied(&view.mods, m, &[]))
        });
        let (message, tone) = if removed {
            ("Removed at the next start. Its files go to the recovery folder.".to_owned(), Tone::Warn)
        } else if let Some(problem) = mod_problem(rows, row) {
            (problem, if row.state == ModStatus::Stale { Tone::Warn } else { Tone::Danger })
        } else if enabled {
            (if running { "The game uses it." } else { "The game uses it from the next start." }.into(), Tone::Ok)
        } else {
            (
                if running {
                    "Installed and off. The game still uses it until the next start."
                } else {
                    "Installed and off. The game does not use it."
                }
                .into(),
                Tone::Info,
            )
        };
        let (_, rebuild) = if row.state == ModStatus::Stale && !rebuilt {
            widgets::accessories::note_button(ui, ctx.style, &message, tone, "Rebuild")
        } else {
            widgets::accessories::note(ui, ctx.style, &message, tone, None)
        };
        if let Some(rebuild) = rebuild {
            ctx.on_click(&rebuild, || Action::RebuildMod(row.id.clone()));
        }
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Min).with_main_wrap(true), |ui| {
                let toggle = widgets::button(
                    ui,
                    ctx.style,
                    if enabled { "Turn off" } else { "Turn on" },
                    if enabled { ButtonKind::Default } else { ButtonKind::Primary },
                    true,
                    false,
                );
                ctx.on_click(&toggle, || Action::ToggleMod(row.id.clone()));
                let enabled_rows: Vec<_> = rows.iter().filter(|m| m.state != ModStatus::Disabled).collect();
                let position = enabled_rows.iter().position(|m| m.id == row.id);
                if enabled {
                    for (label, delta, available, reason) in [
                        (
                            "Earlier",
                            -1,
                            position.is_some_and(|i| i > 0),
                            "This mod is already first in the load order.",
                        ),
                        (
                            "Later",
                            1,
                            position.is_some_and(|i| i + 1 < enabled_rows.len()),
                            "This mod is already last in the load order.",
                        ),
                    ] {
                        let button = widgets::button(ui, ctx.style, label, ButtonKind::Quiet, true, false);
                        ctx.on_click(&button, || {
                            if available { Action::MoveMod(row.id.clone(), delta) } else { Action::Why(reason.into()) }
                        });
                    }
                }
                let update = widgets::button(ui, ctx.style, "Update…", ButtonKind::Quiet, true, false);
                ctx.on_click(&update, || Action::UpdateMod(row.id.clone()));
                let remove = widgets::button(ui, ctx.style, "Remove…", ButtonKind::Danger, true, false);
                ctx.on_click(&remove, || {
                    if removed {
                        Action::Why("This mod is already queued for removal.".into())
                    } else {
                        Action::RemoveMod(row.id.clone())
                    }
                });
            });
        });
        shader_note(ui, ctx, row);
        overridden_note(ui, ctx, rows, row);
        brings(ui, ctx, row);
        options(ui, ctx, row);
        needs(ui, ctx, rows, row);
        details(ui, ctx, rows, row);
    });
}

/// Says a mod's shaders are off, where that is why it looks as it does, and offers to turn them on.
fn shader_note(ui: &mut Ui, ctx: &mut Ctx<'_>, row: &ModRow) {
    const KEY: &str = "graphics.mod_shaders";
    if !has_shaders(row) || row.state == ModStatus::Disabled {
        return;
    }
    let off = |value: Option<&Option<toml::Value>>| matches!(value, Some(Some(toml::Value::Boolean(false))));
    if off(ctx.state.values.get(KEY)) {
        let (_, on) = accessories::note_button(
            ui,
            ctx.style,
            "Its shader effects are off: Mod shaders, under Graphics.",
            Tone::Warn,
            "Turn on",
        );
        if let Some(on) = on {
            ctx.on_click(&on, || Action::Set(KEY, "true".into()));
        }
    } else if off(ctx.state.running.get(KEY)) {
        accessories::note(ui, ctx.style, "Its shader effects turn on at the next start.", Tone::Info, None);
    }
}

/// Says which of its files a later mod takes over, which a player would otherwise read as the mod not working.
fn overridden_note(ui: &mut Ui, ctx: &mut Ctx<'_>, rows: &[ModRow], row: &ModRow) {
    let lost: Vec<_> = overlaps(rows, row, &ctx.state.ops)
        .into_iter()
        .filter_map(|(_, ids)| ids.last().filter(|winner| **winner != row.id).cloned())
        .collect();
    let Some(winner) = lost.first() else { return };
    let name = rows.iter().find(|m| m.id == *winner).and_then(|m| m.name.as_deref()).unwrap_or(winner);
    let text = match lost.len() {
        1 => format!("One of its files is replaced by {name}, which loads later."),
        count => format!("{count} of its files are replaced by later mods, such as {name}."),
    };
    accessories::note(ui, ctx.style, &text, Tone::Info, None);
}

/// What the mod brings, as a player sees it: the stickers of its items, then the rest in a few words.
fn brings(ui: &mut Ui, ctx: &mut Ctx<'_>, row: &ModRow) {
    let items = mod_items(row);
    let summary = mod_summary(row);
    if items.is_empty() && summary.is_empty() {
        return;
    }
    cards::section_heading(ui, ctx.style, "What it brings");
    if !items.is_empty() {
        let row_id = Id::unique(("mod-stickers", row.id.as_str()));
        let hot = ui.ctx().data(|d| d.get_temp::<bool>(row_id)).unwrap_or(false);
        let hover = cards::sticker_hover(ctx.tweens, row_id, hot, false, ctx.style.reduced_motion, ctx.now);
        let shown = accessories::visible_stickers(items.len(), ui.available_width());
        let stickers: Vec<_> =
            items.iter().take(shown).map(|&(key, class)| (ctx.art(key, saves::class(class)), hover)).collect();
        let label = if items.len() == 1 { "See the item".to_owned() } else { format!("See all {} items", items.len()) };
        let more = items.len() - stickers.len();
        let response = accessories::sticker_row_all(ui, ctx.style, &stickers, more, &label, Some(&label));
        ctx.anchor(&response);
        let now_hot = response.hovered() || response.has_focus();
        if now_hot != hot {
            ui.ctx().data_mut(|d| d.insert_temp(row_id, now_hot));
            cards::sticker_hover(ctx.tweens, row_id, now_hot, true, ctx.style.reduced_motion, ctx.now);
        }
        ctx.on_click(&response, || Action::ShelfOpenMod(row.id.clone()));
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for line in &summary {
            widgets::fact(ui, ctx.style, line, FactKind::Plain);
        }
    });
}

/// The choices the mod offers the player.
fn options(ui: &mut Ui, ctx: &mut Ctx<'_>, row: &ModRow) {
    if row.options.is_empty() {
        return;
    }
    cards::section_heading(ui, ctx.style, "Options");
    for option in &row.options {
        ui.label(ctx.style.rich(&option.label, &tokens::BODY, ctx.style.palette.ink));
        let items: Vec<(&str, Option<u32>)> = option.words.iter().map(|word| (word.as_str(), None)).collect();
        if let Some(index) = controls::segmented(ui, ctx.style, &items, option.chosen)
            && index != option.chosen
        {
            ctx.push(Action::SetModOption(option.name.clone(), option.words[index].clone()));
        }
        ui.add_space(6.0);
    }
    widgets::fact(ui, ctx.style, "Applies at the next start", FactKind::Next);
}

/// The mods it needs, and whether each is there.
fn needs(ui: &mut Ui, ctx: &mut Ctx<'_>, rows: &[ModRow], row: &ModRow) {
    if !row.requires.is_empty() {
        cards::section_heading(ui, ctx.style, "Needs");
    }
    for requirement in &row.requires {
        let status = req_status(rows, row, requirement);
        let name =
            rows.iter().find(|m| m.id == requirement.id).and_then(|m| m.name.as_deref()).unwrap_or(&requirement.id);
        let version = requirement.version.as_deref().map_or(String::new(), |v| format!(" {v}"));
        ui.horizontal_top(|ui| {
            if status.ok {
                cards::pill(ui, ctx.style, "ok", PillKind::Ok, Some(icons::CHECK));
            } else {
                cards::pill(ui, ctx.style, "missing", PillKind::Danger, None);
            }
            // The status is the point of the line, so it wraps instead of being cut.
            let text = format!("{name}{version}: {}", status.text);
            ui.label(ctx.style.galley(ui, &text, &tokens::BODY, ctx.style.palette.ink, ui.available_width()));
        });
    }
}

/// The build warnings, files and rule changes, folded away until asked for. A mod whose last build warned says how many
/// times in the warning's colour, and that note opens them.
fn details(ui: &mut Ui, ctx: &mut Ctx<'_>, rows: &[ModRow], row: &ModRow) {
    ui.add_space(8.0);
    let open = ctx.state.mod_details;
    let toggle = if row.warnings.is_empty() {
        let label = if open { "Hide details" } else { "Details" };
        Some(widgets::button(ui, ctx.style, label, ButtonKind::Quiet, true, false))
    } else {
        let count = match row.warnings.len() {
            1 => "1 warning".to_owned(),
            count => format!("{count} warnings"),
        };
        let action = if open { "Hide" } else { "Details" };
        accessories::note(ui, ctx.style, &count, Tone::Warn, Some(action)).1
    };
    if let Some(toggle) = toggle {
        ctx.anchor(&toggle);
        ctx.on_click(&toggle, || Action::ToggleModDetails);
    }
    if !open {
        return;
    }
    for warning in &row.warnings {
        accessories::note(ui, ctx.style, warning, Tone::Warn, None);
    }
    files(ui, ctx, rows, row);
    rules(ui, ctx, row);
}

/// Height of a line of the files list: 10.5 pixels at 1.6. Source: the menu design.
const RESLIST_LINE: f32 = 16.8;
/// A line of the files list: its parts side by side, 6 apart and centred.
fn reslist_row(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), RESLIST_LINE),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            add(ui);
        },
    );
}

/// The files the mod provides, and which of them another mod's take over.
fn files(ui: &mut Ui, ctx: &mut Ctx<'_>, rows: &[ModRow], row: &ModRow) {
    cards::section_heading(ui, ctx.style, &format!("Files · {}", row.provides.len()));
    let conflicts = overlaps(rows, row, &ctx.state.ops);
    for resource in &row.provides {
        reslist_row(ui, |ui| {
            let kind = if resource.replaces_base { PillKind::Muted } else { PillKind::Ok };
            cards::pill(ui, ctx.style, if resource.replaces_base { "replaces" } else { "adds" }, kind, None);
            let winner = conflicts
                .iter()
                .find(|(path, _)| path == &resource.path)
                .and_then(|(_, ids)| ids.last().map(|winner| (ids, winner)));
            let win_text = winner.map(|(ids, winner)| {
                let name_of = |id: &str| {
                    rows.iter().find(|m| m.id == id).and_then(|m| m.name.as_deref()).unwrap_or(id).to_owned()
                };
                if winner == &row.id {
                    let other = ids.iter().find(|id| *id != &row.id).map_or_else(String::new, |id| name_of(id));
                    format!("wins over {other}")
                } else {
                    format!("{} wins", name_of(winner))
                }
            });
            // The pill gives way first, but the path keeps at least half of the room so it stays readable.
            let gap = ui.spacing().item_spacing.x;
            let room = (ui.available_width() - if win_text.is_some() { gap } else { 0.0 }).max(0.0);
            let kind = winner.map(|(_, winner)| if winner == &row.id { PillKind::Ok } else { PillKind::Warn });
            let path_natural =
                ctx.style.galley(ui, &resource.path, &tokens::CODE, ctx.style.palette.ink, f32::INFINITY).size().x;
            let pill_natural = match (&win_text, kind) {
                (Some(text), Some(kind)) => cards::pill_natural_width(ui, ctx.style, text, kind),
                _ => 0.0,
            };
            let path_room = path_natural.min((room - pill_natural).max(room / 2.0));
            let path = ctx.style.ellipsis(ui, &resource.path, &tokens::CODE, ctx.style.palette.ink, path_room);
            let cut = path.elided;
            widgets::full_on_hover(ui.label(path), cut, || resource.path.clone());
            if let (Some(text), Some(kind)) = (win_text, kind) {
                cards::pill_clipped(ui, ctx.style, &text, kind, (room - path_room).min(pill_natural));
            }
        });
    }
}

/// What its rule files add, change and remove.
fn rules(ui: &mut Ui, ctx: &mut Ctx<'_>, row: &ModRow) {
    if row.rule_changes.is_empty() {
        return;
    }
    let mut files: Vec<&str> = Vec::new();
    for change in &row.rule_changes {
        if !files.contains(&change.file.as_str()) {
            files.push(&change.file);
        }
    }
    cards::section_heading(ui, ctx.style, &format!("Rules · {}", files.len()));
    for file in files {
        ui.label(ctx.style.rich(file, &tokens::CODE, ctx.style.palette.ink));
        for change in row.rule_changes.iter().filter(|change| change.file == file) {
            reslist_row(ui, |ui| {
                ui.add_space(14.0);
                let (symbol, kind) = match change.operation {
                    RuleOperation::Add => ("adds", PillKind::Ok),
                    RuleOperation::Modify => ("changes", PillKind::Muted),
                    RuleOperation::Remove => ("removes", PillKind::Danger),
                };
                cards::pill(ui, ctx.style, symbol, kind, None);
                let text = format!("{} `{}`", change.kind, change.name);
                let line = ctx.style.ellipsis(ui, &text, &tokens::CODE, ctx.style.palette.ink2, ui.available_width());
                let cut = line.elided;
                widgets::full_on_hover(ui.label(line), cut, || text);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{host::ModsView, motion::Tweens, view::style::Style};
    use std::{collections::HashMap, time::Instant};

    fn check_draw(width: f32, height: f32, text: f32, palette: &'static tokens::Palette) {
        let egui = egui::Context::default();
        egui.set_fonts(crate::fonts::definitions());
        let mut state = crate::model::State::new();
        state.mods_answered = true;
        state.mods = Some(ModsView {
            mods: vec![
                ModRow {
                    id: "first".into(),
                    name: Some("First".into()),
                    version: Some("1".into()),
                    description: None,
                    warnings: Vec::new(),
                    position: Some(1),
                    state: ModStatus::Ok,
                    provides: vec![],
                    rule_changes: vec![],
                    requires: vec![],
                    options: Vec::new(),
                },
                ModRow {
                    id: "second".into(),
                    name: Some("Second".into()),
                    version: None,
                    description: None,
                    warnings: Vec::new(),
                    position: None,
                    state: ModStatus::Disabled,
                    provides: vec![],
                    rule_changes: vec![],
                    requires: vec![],
                    options: Vec::new(),
                },
            ],
            conflicts: vec![],
        });
        state.selected_mod = Some("first".into());
        let now = Instant::now();
        let style = Style { palette, text, reduced_motion: false, now };
        let mut tweens = Tweens::default();
        let mut actions = Vec::new();
        let mut anchors = HashMap::new();
        let mut source = None;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, height))),
            ..Default::default()
        };
        let mut output = egui.run_ui(input, |ui| {
            let spread = ui.max_rect();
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
            show(ui, &mut ctx, spread);
        });
        assert!(!output.shapes.is_empty());
        output.textures_delta.clear();
        assert!(actions.is_empty(), "an untouched page asked for {actions:?}");
    }

    #[test]
    fn draws_without_input_in_both_palettes_and_text_sizes() {
        for (width, height) in [(640.0, 480.0), (1920.0, 1080.0)] {
            for text in [0.55, 0.85, 1.3] {
                for palette in [&tokens::LIGHT, &tokens::DARK] {
                    check_draw(width, height, text, palette);
                }
            }
        }
    }

    #[test]
    fn clicking_add_a_mod_and_the_left_out_filter_asks_for_them() {
        let egui = egui::Context::default();
        egui.set_fonts(crate::fonts::definitions());
        let mut state = crate::model::State::new();
        state.mods_answered = true;
        state.mods = Some(ModsView { mods: vec![], conflicts: vec![] });
        let now = Instant::now();
        let style = Style { palette: &tokens::LIGHT, text: 1.0, reduced_motion: false, now };
        let mut tweens = Tweens::default();
        let mut anchors = HashMap::new();
        let mut source = None;
        let mut frame = |events: Vec<egui::Event>| {
            let mut actions = Vec::new();
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(640.0, 480.0))),
                events,
                ..Default::default()
            };
            let mut output = egui.run_ui(input, |ui| {
                let spread = ui.max_rect();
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
                show(ui, &mut ctx, spread);
            });
            output.textures_delta.clear();
            actions
        };
        let click = |at: egui::Pos2| {
            [
                vec![egui::Event::PointerMoved(at)],
                vec![egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                }],
                vec![egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            ]
        };
        frame(vec![]);
        let add = pos2(50.0, 457.0);
        let mut asked = Vec::new();
        for events in click(add) {
            asked.extend(frame(events));
        }
        assert!(matches!(asked.as_slice(), [Action::AddMod]), "{}", asked.len());
        let viewport = 640.0 + 2.0 * (tokens::PANEL_INSET_X + tokens::STROKE_RIM + tokens::PANEL_PAD_X);
        let split = 640.0 - layout::other_detail(viewport).min(640.0);
        let left_out = pos2(split - 8.0 - 20.0, 19.0);
        let mut asked = Vec::new();
        for events in click(left_out) {
            asked.extend(frame(events));
        }
        assert!(matches!(asked.as_slice(), [Action::ModFilter(ModFilter::LeftOut)]), "{}", asked.len());
    }
}
