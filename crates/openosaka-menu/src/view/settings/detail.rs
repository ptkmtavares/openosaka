//! The right page of the Settings tab for one setting: title, notes, control, facts and the line it writes.

use egui::{Id, Ui, vec2};
use openosaka_config::keys::key;

use super::{
    controls::control,
    format::{code_parts, display_value, number, scope_label},
    paint, unavailable,
};
use crate::{
    catalog,
    model::{self, Action},
    view::{
        Ctx, events,
        style::Tone,
        widgets::{self, CodePart, FactKind, accessories},
    },
};

/// Draws the selected setting.
pub(super) fn detail(ui: &mut Ui, ctx: &mut Ctx<'_>) {
    let Some(entry) = catalog::entry(ctx.state.selected_setting) else { return };
    let Some(k) = key(entry.key) else { return };
    {
        widgets::cards::detail_title(
            ui,
            ctx.style,
            catalog::standalone_label(entry),
            &format!("{} · {}", entry.group.label(), entry.group.japanese()),
        );
        paint::doc(ui, ctx, entry.about);
        ui.add_space(10.0);
        if let Some(reason) = unavailable(ctx, entry) {
            accessories::note(ui, ctx.style, reason, Tone::Info, None);
        }
        let current = ctx.state.values.get(entry.key).and_then(Option::as_ref);
        let running = ctx.state.running.get(entry.key).and_then(Option::as_ref);
        if ctx.state.snapshot.as_ref().is_some_and(|s| s.forced.iter().any(|forced| forced == entry.key)) {
            let text = format!(
                "This run uses {}, set with --set. What you choose here is saved for the next start without it.",
                display_value(k, running)
            );
            accessories::note(ui, ctx.style, &text, Tone::Info, None);
        }
        if let Some(need) = model::needs(ctx.state, entry) {
            let target = catalog::entry(need.key).map_or(need.key, |e| e.label);
            let action = if need.fix.is_some() {
                accessories::note_button(ui, ctx.style, need.message, Tone::Warn, &format!("Turn on {target}"))
            } else {
                accessories::note(ui, ctx.style, need.message, Tone::Warn, Some(target))
            };
            if let Some(r) = action.1 {
                ctx.on_click(&r, || {
                    if need.fix.is_some() { Action::Fix(need.key) } else { Action::GotoSetting(need.key) }
                });
            }
        }
        ui.add_space(4.0);
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        control(ui, ctx, entry, k);
        ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
        ui.add_space(10.0);
        if let Some((tone, text)) = control_note(entry.key, current) {
            accessories::note(ui, ctx.style, text, tone, None);
        }
        facts(ui, ctx, entry, running);
        ui.add_space(9.0);
        if ctx.state.snapshot.as_ref().is_some_and(|s| s.build.wallpaper) && model::wallpaper_overridable(entry.key) {
            super::wallpaper::block(ui, ctx, entry, k);
            ui.add_space(10.0);
        }
        let parts = code_parts(k, current, ctx.style.palette);
        let parts: Vec<CodePart<'_>> = parts.iter().map(|(text, colour)| CodePart { text, colour: *colour }).collect();
        widgets::code_line(ui, ctx.style, &parts);
        ui.add_space(10.0);
    }
}

/// The speed above which a processor may not keep up with the game, as a multiple of the original rate. The simulation
/// alone ran about 8,100 updates a second in a headless run of 36,000 updates on a desktop processor, before drawing
/// anything; a slower one reaches its limit at a fraction of that.
const SPEED_WARNING: f64 = 20.0;

/// The note under the control of a setting, when its value or its meaning calls for one. Source: the menu design.
fn control_note(name: &str, value: Option<&toml::Value>) -> Option<(Tone, &'static str)> {
    match name {
        "graphics.render_scale" => match value.and_then(number)? {
            n if n > 1.0 => Some((Tone::Warn, "Above 1.00× uses much more graphics memory.")),
            n if n < 1.0 => Some((Tone::Info, "Below 1.00× is cheaper and softer.")),
            _ => None,
        },
        "display.resolution" => Some((
            Tone::Info,
            "This is the size the game draws at. The picture is then scaled to the window, so what you see is not necessarily this many pixels.",
        )),
        "game.speed" if value.and_then(number)? > SPEED_WARNING => {
            Some((Tone::Warn, "Above 20× a slower processor may not keep up: the game then runs slower than this."))
        }
        _ => None,
    }
}

/// The facts row: when the change applies, who reads it, and the default with a way back to it.
fn facts(ui: &mut Ui, ctx: &mut Ctx<'_>, entry: &'static catalog::Entry, running: Option<&toml::Value>) {
    let Some(k) = key(entry.key) else { return };
    ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
    ui.horizontal_wrapped(|ui| {
        if k.live().is_some() {
            let flash = ctx.tweens.value(events::tween_id(Id::unique(entry.key), events::Part::Applied), ctx.now);
            widgets::fact_flash(ui, ctx.style, "Applies now", FactKind::Live, flash);
        } else if model::pending_setting(ctx.state, entry) {
            let text = format!("Next start · now {}", display_value(k, running));
            widgets::fact(ui, ctx.style, &text, FactKind::Next);
        } else {
            widgets::fact(ui, ctx.style, "Applies at the next start", FactKind::Next);
        }
        widgets::fact(ui, ctx.style, scope_label(k), FactKind::Plain);
        if model::is_changed(ctx.state, entry) {
            let default = display_value(k, model::default_of(k));
            widgets::fact(ui, ctx.style, &format!("Default: {default}"), FactKind::Changed);
            let r = widgets::controls::link(ui, ctx.style, "Reset", ctx.style.palette.ink);
            ctx.on_click(&r, || Action::Reset(entry.key));
        }
    });
    ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
}
