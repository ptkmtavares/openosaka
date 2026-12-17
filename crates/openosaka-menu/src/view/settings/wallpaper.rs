//! "On the wallpaper": a shared setting can give the wallpaper a value of its own. Source: the menu design.

use egui::{Frame, Margin, Stroke, Ui, vec2};
use openosaka_config::keys::Key;

use super::{controls, format};
use crate::{
    catalog::Entry,
    model::Action,
    tokens,
    view::{
        Ctx,
        widgets::{self, CodePart, controls as segments},
    },
};

/// Draws the card: the same/its own choice, and under it, when the wallpaper has a value of its own, the control of
/// that value and the line it makes in the settings file.
pub(super) fn block(ui: &mut Ui, ctx: &mut Ctx<'_>, entry: &Entry, k: &Key) {
    let own = ctx.state.wp.contains_key(entry.key);
    let p = ctx.style.palette;
    Frame::new()
        .stroke(Stroke::new(tokens::STROKE_THIN, p.line))
        .corner_radius(9)
        .inner_margin(Margin::symmetric(9, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(ctx.style.rich("On the wallpaper", &tokens::CAPTION, p.ink));
                let items = [("Same", None), ("Its own", None)];
                if let Some(chosen) = segments::segmented(ui, ctx.style, &items, usize::from(own)) {
                    ctx.push(Action::Override(entry.key, chosen == 1));
                }
            });
            if !own {
                return;
            }
            // The card's rows sit at the design's gaps: 5 under the title, 6 between pills, 8 before the line.
            ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
            ui.add_space(5.0);
            ctx.wallpaper = true;
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            ui.push_id("wallpaper-control", |ui| controls::control(ui, ctx, entry, k));
            ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
            ui.add_space(8.0);
            let mut parts = format::code_parts(k, ctx.value(entry.key), p);
            if let Some((section, short)) = k.name.split_once('.')
                && parts.first().is_some_and(|(text, _)| text == k.name)
            {
                parts[0].0 = short.to_owned();
                parts.insert(0, (format!("[wallpaper.{section}]\n"), p.ink));
            }
            ctx.wallpaper = false;
            let parts: Vec<CodePart<'_>> =
                parts.iter().map(|(text, colour)| CodePart { text, colour: *colour }).collect();
            widgets::code_line(ui, ctx.style, &parts);
        });
}
