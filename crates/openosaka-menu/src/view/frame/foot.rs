//! The foot: the ticket of what waits, the key hints, Quit and Back to the room.
use crate::view::events::{self, Part};
use crate::{
    model::{Action, Pending},
    view::{
        Ctx, icons,
        widgets::{self, ButtonKind, accessories, chrome},
    },
};
use egui::{Align, Id, Layout, Rect, Ui, UiBuilder, pos2};
use openosaka_config::{Binding, MouseButton, Trigger};

/// Space between foot controls. Source: the menu design.
const GAP: f32 = 7.0;

/// Draws the foot in `foot` and pushes the actions of its controls.
pub(super) fn show(ui: &mut Ui, ctx: &mut Ctx<'_>, foot: Rect, pending: &[Pending]) {
    let style = ctx.style;
    let mut left =
        ui.new_child(UiBuilder::new().max_rect(foot).layout(Layout::left_to_right(Align::Center)).id_salt("foot-left"));
    let bump = ctx.tweens.value(events::tween_id(Id::unique("ticket"), Part::Bump), style.now);
    let label = if pending.is_empty() { "Everything applied" } else { "At the next start" };
    let ticket = chrome::ticket(&mut left, style, label, pending.len(), bump);
    ctx.anchors.insert(Id::unique("ticket-destination"), ticket.rect);
    ctx.on_click(&ticket, || Action::Sheet);
    let rest = Rect::from_min_max(pos2(ticket.rect.right() + GAP, foot.top()), foot.max);
    let mut right = ui
        .new_child(UiBuilder::new().max_rect(rest).layout(Layout::right_to_left(Align::Center)).id_salt("foot-right"));
    right.spacing_mut().item_spacing.x = GAP;
    let back = widgets::button(&mut right, style, "Back to the room", ButtonKind::Primary, true, true);
    ctx.on_click(&back, || Action::Close);
    let quit = widgets::button_icon(&mut right, style, "Quit", icons::POWER, ButtonKind::Plum, true, true);
    ctx.on_click(&quit, || Action::Quit);
    let shown = ctx.state.values.get("interface.key_hints").and_then(Option::as_ref).and_then(toml::Value::as_bool);
    if shown.unwrap_or(true) {
        let hints = Rect::from_min_max(
            pos2(ticket.rect.right() + GAP, foot.top()),
            pos2(quit.rect.left() - GAP, foot.bottom()),
        );
        let mut row = ui.new_child(
            UiBuilder::new().max_rect(hints).layout(Layout::left_to_right(Align::Center)).id_salt("foot-hints"),
        );
        let binding = |key: &str| {
            ctx.state.values.get(key).and_then(Option::as_ref).and_then(toml::Value::as_str).and_then(binding_label)
        };
        let mut list = Vec::with_capacity(3);
        if let Some(label) = binding("controls.menu_key") {
            list.push((label, "back to the room"));
        }
        if let Some(label) = binding("controls.peek_key") {
            list.push((label, "hold to look"));
        }
        // With the exit key also the back key, the menu takes the press to go back: it quits nothing.
        let text = |key: &str| ctx.state.values.get(key).and_then(Option::as_ref).and_then(toml::Value::as_str);
        let same =
            text("controls.exit_key").zip(text("controls.back_key")).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b));
        if !same && let Some(label) = binding("controls.exit_key") {
            list.push((label, "save and quit"));
        }
        let list: Vec<(&str, &str)> = list.iter().map(|(key, text)| (key.as_str(), *text)).collect();
        accessories::foot_hints(&mut row, style, &list);
    }
}

/// The text on a key cap for a binding of the settings file, or `None` when the binding is off or not a binding. A
/// button reads as a click here ("Right click"), the hint being about what to do.
fn binding_label(binding: &str) -> Option<String> {
    let binding = Binding::parse(binding).ok().flatten()?;
    let mut text = String::new();
    for (held, name) in
        [(binding.modifiers.ctrl, "Ctrl"), (binding.modifiers.alt, "Alt"), (binding.modifiers.shift, "Shift")]
    {
        if held {
            text.push_str(name);
            text.push('+');
        }
    }
    text.push_str(match binding.trigger {
        Trigger::Button(MouseButton::Left) => "Left click",
        Trigger::Button(MouseButton::Right) => "Right click",
        Trigger::Button(MouseButton::Middle) => "Middle click",
        Trigger::Wheel => "Wheel",
        Trigger::Key(key) => key.name(),
    });
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bindings_read_as_key_caps() {
        for (binding, expected) in [
            ("mouse:right", Some("Right click")),
            ("Mouse:Right", Some("Right click")),
            ("Escape", Some("Escape")),
            ("ctrl+shift+mouse:left", Some("Ctrl+Shift+Left click")),
            ("Alt+wheel", Some("Alt+Wheel")),
            ("off", None),
            ("Off", None),
        ] {
            assert_eq!(binding_label(binding).as_deref(), expected, "{binding}");
        }
    }
}
