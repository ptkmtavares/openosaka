//! The toasts: a column under the top edge of the panel, newest at the bottom, each with its own lifetime and entrance.
use std::time::{Duration, Instant};

use egui::{Align, Id, Layout, Order, Rect, UiBuilder, pos2, vec2};

use super::super::{
    events::{self, Part},
    style::Style,
    widgets::accessories,
};
use crate::{
    model::{self, Action},
    motion::Tweens,
    tokens,
};

/// Distance from the panel's top to the first toast. The design puts it 52 pixels
/// from the viewport's top and the panel starts at 24. Source: the menu design.
const TOAST_TOP: f32 = 28.0;
/// Width of the column that holds the toasts, and so the room a toast wraps its text in: the design's toast maximum, held
/// to half the viewport. A toast is only as wide as its text.
const TOAST_COLUMN_W: f32 = 560.0;
/// The space between two toasts. Source: the menu design.
const TOAST_GAP: f32 = 8.0;
/// How many toasts stay on screen: the oldest goes when another comes. The design has no limit; a burst of refusals should not
/// cover the panel.
const TOAST_LIMIT: usize = 4;

/// One message on screen.
struct Toast {
    id: Id,
    text: String,
    undo: Option<Action>,
    expires: Instant,
    tone: model::Tone,
}

/// The messages on screen.
#[derive(Default)]
pub(super) struct Toasts {
    items: Vec<Toast>,
    serial: u64,
}

impl Toasts {
    /// Adds a message at the bottom of the column and returns the id of its entrance animation.
    pub(super) fn push(&mut self, text: String, undo: Option<Action>, tone: model::Tone, now: Instant) -> Id {
        self.serial += 1;
        let id = Id::unique(("toast", self.serial));
        let ms = if undo.is_some() { tokens::TOAST_LIFE_UNDO_MS } else { tokens::TOAST_LIFE_MS };
        self.items.push(Toast { id, text, undo, expires: now + Duration::from_millis(u64::from(ms)), tone });
        if self.items.len() > TOAST_LIMIT {
            self.items.remove(0);
        }
        id
    }

    /// Drops the messages whose time is up.
    pub(super) fn expire(&mut self, now: Instant) {
        self.items.retain(|toast| now < toast.expires);
    }

    /// When the next message goes.
    pub(super) fn deadline(&self) -> Option<Instant> {
        self.items.iter().map(|toast| toast.expires).min()
    }

    /// Draws the column, and pushes the action of an Undo that was pressed.
    pub(super) fn show(
        &mut self,
        egui: &egui::Context,
        style: &Style,
        panel: Rect,
        tweens: &mut Tweens,
        actions: &mut Vec<Action>,
    ) {
        if self.items.is_empty() {
            return;
        }
        let mut dismissed = None;
        egui::Area::new(Id::unique("menu-toasts"))
            .order(Order::Tooltip)
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(pos2(panel.center().x, panel.top() + TOAST_TOP))
            .fade_in(false)
            .show(egui, |ui| {
                ui.set_min_width(TOAST_COLUMN_W.min((panel.width() + 2.0 * tokens::PANEL_INSET_X) / 2.0));
                ui.spacing_mut().item_spacing.y = TOAST_GAP;
                for (index, toast) in self.items.iter().enumerate() {
                    let progress = tweens.value(events::tween_id(toast.id, Part::ToastIn), style.now).unwrap_or(1.0);
                    let tone = match toast.tone {
                        model::Tone::Info => super::super::style::Tone::Info,
                        model::Tone::Warn => super::super::style::Tone::Warn,
                        model::Tone::Danger => super::super::style::Tone::Danger,
                    };
                    // The toast comes down into its place: it is drawn higher while it enters, and the column keeps
                    // the room of its final place.
                    let width = ui.available_width();
                    let rise = tokens::TOAST_IN_FROM_Y * (1.0 - progress);
                    let at = Rect::from_min_size(ui.cursor().min - vec2(0.0, rise), vec2(width, 400.0));
                    let mut child = ui.new_child(
                        UiBuilder::new().id_salt(toast.id).max_rect(at).layout(Layout::top_down(Align::Center)),
                    );
                    child.multiply_opacity(progress);
                    let (_, button) = accessories::toast_tone(
                        &mut child,
                        style,
                        &toast.text,
                        toast.undo.as_ref().map(|_| "Undo"),
                        tone,
                    );
                    ui.allocate_space(vec2(width, child.min_rect().height()));
                    if button.is_some_and(|response| response.clicked()) {
                        if let Some(action) = &toast.undo {
                            actions.push(action.clone());
                        }
                        dismissed = Some(index);
                    }
                }
            });
        if let Some(index) = dismissed {
            self.items.remove(index);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_stack_up_to_the_limit_and_leave_by_their_own_time() {
        let now = Instant::now();
        let mut toasts = Toasts::default();
        for n in 0..=TOAST_LIMIT {
            toasts.push(format!("message {n}"), None, model::Tone::Info, now + Duration::from_millis(n as u64));
        }
        // The oldest message made room for the newest one.
        assert_eq!(toasts.items.len(), TOAST_LIMIT);
        assert_eq!(toasts.items[0].text, "message 1");
        let first = toasts.deadline().expect("a message waits");
        // Only the message whose time is up goes.
        toasts.expire(first);
        assert_eq!(toasts.items.len(), TOAST_LIMIT - 1);
        assert_eq!(toasts.items[0].text, "message 2");
    }
}
