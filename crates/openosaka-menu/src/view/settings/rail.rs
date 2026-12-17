//! The left page of the Settings tab: the views and the groups with their counts.

use egui::Ui;

use crate::{
    catalog::{self, Group},
    model::{self, Action, SettingsView},
    view::{Ctx, widgets},
};

/// The groups in rail order. Source: the menu design.
const GROUPS: [Group; 10] = [
    Group::Window,
    Group::Picture,
    Group::Interface,
    Group::Graphics,
    Group::Motion,
    Group::Game,
    Group::Sound,
    Group::Controls,
    Group::Wallpaper,
    Group::Advanced,
];
/// Space above the first heading. Source: the menu design.
const TOP_PAD: f32 = 20.0;

/// Draws the rail: three views, then the groups.
pub(super) fn rail_page(ui: &mut Ui, ctx: &mut Ctx<'_>) {
    egui::ScrollArea::vertical()
        .id_salt("settings-rail")
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
            let searching = !ctx.state.settings_search.trim().is_empty();
            ui.add_space(TOP_PAD);
            widgets::cards::rail_heading(ui, ctx.style, "Views", true);
            let counts = [
                catalog::entries().filter(|e| e.basics).count(),
                catalog::entries().filter(|e| model::is_changed(ctx.state, e)).count(),
                ctx.state.presets.as_ref().map_or(0, Vec::len),
            ];
            for (count, (label, view)) in counts.into_iter().zip([
                ("Basics", SettingsView::Basics),
                ("Changed", SettingsView::Changed),
                ("Presets", SettingsView::Presets),
            ]) {
                let r =
                    widgets::rail_item(ui, ctx.style, label, Some(count as u32), ctx.state.view == view && !searching);
                ctx.on_click(&r, || Action::View(view));
            }
            widgets::cards::rail_heading(ui, ctx.style, "Groups", false);
            for group in GROUPS {
                let count = catalog::entries().filter(|e| e.group == group).count();
                let active = !searching
                    && (ctx.state.view == SettingsView::Group(group)
                        || (ctx.state.view == SettingsView::All && ctx.state.group == Some(group)));
                let r = widgets::rail_item(ui, ctx.style, group.label(), Some(count as u32), active);
                ctx.on_click(&r, || Action::View(SettingsView::Group(group)));
            }
        });
}
