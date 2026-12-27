//! The head: the three tabs, the eye and the save that plays.
use crate::{
    model::{self, Action, Tab},
    view::{
        Ctx,
        saves::yen,
        widgets::{self, accessories, chrome},
    },
};
use egui::{Align, Layout, Rect, Ui, UiBuilder, pos2};

/// Left inset of the first tab: the room the section badge takes. Source: the menu design.
const TABS_INSET: f32 = 66.0;
/// Space between head controls. Source: the menu design.
const GAP: f32 = 6.0;

/// Draws the head in `head` and pushes the actions of its controls.
/// Returns whether the player holds the eye or the P key, which keeps the panel faded.
pub(super) fn show(ui: &mut Ui, ctx: &mut Ctx<'_>, head: Rect) -> bool {
    let style = ctx.style;
    let state = ctx.state;
    let mut tabs = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_max(pos2(head.left() + TABS_INSET, head.top()), head.max))
            .layout(Layout::left_to_right(Align::Center))
            .id_salt("head-tabs"),
    );
    tabs.spacing_mut().item_spacing.x = GAP;
    let problems = state
        .mods
        .as_ref()
        .map_or(0, |mods| mods.mods.iter().filter(|row| model::mod_problem(&mods.mods, row).is_some()).count());
    for (tab, label) in [(Tab::Settings, "Settings"), (Tab::Saves, "Saves"), (Tab::Mods, "Mods")] {
        let count = (tab == Tab::Mods && problems > 0).then(|| u32::try_from(problems).unwrap_or(u32::MAX));
        let response = widgets::tab_counted(&mut tabs, style, label, state.tab == tab, count);
        ctx.on_click(&response, || Action::Tab(tab));
    }
    let rest = Rect::from_min_max(pos2(tabs.min_rect().right() + GAP, head.top()), head.max);
    let mut right = ui
        .new_child(UiBuilder::new().max_rect(rest).layout(Layout::right_to_left(Align::Center)).id_salt("head-right"));
    right.spacing_mut().item_spacing.x = GAP;
    if let Some(snapshot) = &state.snapshot {
        let numbers =
            state.playing.as_ref().map(|p| (yen(p.balance), (!p.cleared).then(|| format!("{:.2}%", p.completion))));
        let response = chrome::save_pill_with(
            &mut right,
            style,
            snapshot.save.as_str(),
            "Save",
            numbers.as_ref().map(|(money, percent)| {
                (money.as_str(), percent.as_deref().map_or(chrome::Reached::Cleared, chrome::Reached::Percent))
            }),
        );
        ctx.on_click(&response, || Action::GotoSave);
    }
    let eye = accessories::eye(&mut right, style, "Peek");
    ctx.anchor(&eye);
    let held = eye.is_pointer_button_down_on();
    let peek = crate::panel_keys::PanelKeys::current(ui.ctx()).peek;
    let key = ui.input(|input| crate::panel_keys::down(input, peek)) && !ui.ctx().text_edit_focused();
    held || key
}
