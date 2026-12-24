//! Keyboard navigation, shared by the three pages.
//!
//! Focus is egui's own: Tab and Shift+Tab walk the widgets in the order they are drawn. On top of it the pages register
//! their list rows ([`Ctx::nav_row`]) and the controls of their right page ([`Ctx::on_click`] does it for every control
//! that acts), and [`finish`] gives the design's keys their meaning:
//!
//! | Key | On | Does |
//! |---|---|---|
//! | Up, Down | a list row | selects the neighbouring row and moves the focus to it |
//! | Enter, Right | a list row | focuses the right page: the chosen option, else its first control |
//! | Left | the right page | focuses the selected row |
//! | Left, Right | an option of a group | chooses the neighbour (wraps, skips refused options) |
//! | Down | the search field | focuses the selected row |
//!
//! The focus ring ([`ring`]) shows only for a focus that came from the keyboard, as a browser's focus ring does.

use egui::{Context, Event, FocusDirection, Id, Key, Modifiers, Rect, Response, Stroke, StrokeKind, Ui};

use super::{Ctx, widgets};
use crate::model::Action;

/// What the keyboard asked for that a later frame carries out: the widget it moves to is drawn after the key was read.
const REQUEST: &str = "menu-nav-request";
/// Whether the last thing the player pressed was a key: the ring shows only then.
const BY_KEY: &str = "menu-nav-by-key";
/// The rows whose ring is drawn inside them, collected during one frame.
const INSET: &str = "menu-nav-inset";

/// Radius of the focus ring. Source: the menu design.
const RING_RADIUS: f32 = 6.0;
/// Width of the focus ring.
const RING_WIDTH: f32 = 2.5;
/// Gap between a control and its ring.
const RING_OFFSET: f32 = 1.5;
/// How far inside a row its ring sits. Source: the menu design.
const RING_INSET: f32 = 3.0;

#[derive(Clone, Copy, Default, PartialEq)]
enum Request {
    /// Focus this row and scroll it into view.
    Row(Id),
    /// Focus the selected row.
    #[default]
    Selected,
    /// Focus the right page, once the frame that follows the selection has drawn it.
    Detail,
}

struct Row {
    id: Id,
    action: Action,
}

/// What the pages of one frame registered for the keyboard.
pub(crate) struct Nav {
    rows: Vec<Row>,
    targets: Vec<(Id, Rect)>,
    preferred: Option<Id>,
    /// Left edge of the right page: a control at or right of it is the page's.
    detail_left: f32,
}

impl Default for Nav {
    fn default() -> Self {
        Self { rows: Vec::new(), targets: Vec::new(), preferred: None, detail_left: f32::INFINITY }
    }
}

impl Nav {
    /// Says where the right page starts.
    pub(crate) fn detail_from(&mut self, left: f32) {
        self.detail_left = left;
    }
}

impl Ctx<'_> {
    /// Registers a list row: the keys move the selection and the focus through the rows in the order they are drawn.
    /// `select` is what choosing the row asks for.
    pub(crate) fn nav_row(&mut self, ui: &Ui, response: &Response, selected: bool, select: Action) {
        let context = ui.ctx();
        context.data_mut(|data| data.get_temp_mut_or_default::<Vec<Id>>(Id::unique(INSET)).push(response.id));
        let wanted = context.data_mut(|data| {
            let request = data.get_temp::<Request>(Id::unique(REQUEST));
            let wanted = match request {
                Some(Request::Row(id)) => id == response.id,
                Some(Request::Selected) => selected,
                Some(Request::Detail) | None => false,
            };
            if wanted {
                data.remove_temp::<Request>(Id::unique(REQUEST));
            }
            wanted
        });
        if wanted {
            response.request_focus();
            widgets::reveal(ui, response.rect);
        }
        self.nav.rows.push(Row { id: response.id, action: select });
    }

    /// Registers a control of the right page, to be focused by Enter or Right on a row.
    pub(crate) fn target(&mut self, response: &Response) {
        if response.sense.is_focusable() {
            self.nav.targets.push((response.id, response.rect));
        }
    }

    /// Prefers `response` over the first control when the keys enter the right page: the chosen option of a group.
    pub(crate) fn prefer(&mut self, response: &Response) {
        self.nav.preferred.get_or_insert(response.id);
    }
}

/// Starts a frame: notes whether a key or the pointer was used last, and forgets the rows of the last frame.
pub(crate) fn begin(ctx: &Context) {
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Vec<Id>>(Id::unique(INSET)).clear());
    let by_key = ctx.input(|input| {
        input.events.iter().rev().find_map(|event| match event {
            Event::Key { pressed: true, .. } => Some(true),
            Event::PointerButton { pressed: true, .. } => Some(false),
            _ => None,
        })
    });
    // Only Tab moves the focus by itself, as in a browser: the arrows belong to the keys above, not to egui's search for
    // the nearest widget in that direction.
    let arrow = ctx.input(|input| {
        input.events.iter().any(|event| {
            matches!(
                event,
                Event::Key { key: Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight, pressed: true, modifiers, .. }
                    if !modifiers.any()
            )
        })
    });
    if arrow {
        ctx.memory_mut(|memory| memory.move_focus(FocusDirection::None));
    }
    if let Some(by_key) = by_key {
        ctx.data_mut(|data| data.insert_temp(Id::unique(BY_KEY), by_key));
    }
}

fn key(ui: &Ui, key: Key) -> bool {
    ui.input_mut(|input| input.consume_key(Modifiers::NONE, key))
}

/// Gives the keys of the table above their meaning, once the pages of the frame have drawn.
pub(crate) fn finish(ui: &Ui, ctx: &mut Ctx<'_>) {
    let context = ui.ctx();
    if context.text_edit_focused() {
        return;
    }
    if context.data_mut(|data| data.remove_temp::<Request>(Id::unique(REQUEST))) == Some(Request::Detail) {
        enter_detail(ui, ctx);
    }
    let Some(focused) = context.memory(|memory| memory.focused()) else { return };
    let row = ctx.nav.rows.iter().position(|row| row.id == focused);
    if let Some(index) = row {
        let step = if key(ui, Key::ArrowDown) {
            Some(1)
        } else if key(ui, Key::ArrowUp) {
            Some(-1)
        } else {
            None
        };
        if let Some(step) = step
            && let Some(next) = index.checked_add_signed(step).and_then(|i| ctx.nav.rows.get(i))
        {
            let (id, action) = (next.id, next.action.clone());
            ctx.push(action);
            context.data_mut(|data| data.insert_temp(Id::unique(REQUEST), Request::Row(id)));
            context.request_repaint();
        }
        if key(ui, Key::ArrowRight) || ui.input(|input| input.key_pressed(Key::Enter)) {
            context.data_mut(|data| data.insert_temp(Id::unique(REQUEST), Request::Detail));
            context.request_repaint();
        }
        return;
    }
    let in_detail = context
        .viewport(|viewport| viewport.prev_pass.widgets.get(focused).map(|widget| widget.rect.left()))
        .is_some_and(|left| left >= ctx.nav.detail_left);
    if in_detail && key(ui, Key::ArrowLeft) {
        context.data_mut(|data| data.insert_temp(Id::unique(REQUEST), Request::Selected));
        context.request_repaint();
    }
}

/// Enter on a row, once its click has selected it: focus the right page.
fn enter_detail(ui: &Ui, ctx: &Ctx<'_>) {
    let target = ctx
        .nav
        .preferred
        .or_else(|| ctx.nav.targets.iter().find(|(_, rect)| rect.left() >= ctx.nav.detail_left).map(|(id, _)| *id));
    if let Some(id) = target {
        ui.memory_mut(|memory| memory.request_focus(id));
        ui.ctx().request_repaint();
    }
}

/// The search field: Down goes to the selected row.
pub(crate) fn search_down(ui: &Ui, field: &Response) {
    if field.has_focus() && key(ui, Key::ArrowDown) {
        ui.data_mut(|data| data.insert_temp(Id::unique(REQUEST), Request::Selected));
        ui.ctx().request_repaint();
    }
}

/// Left and Right on a focused member of a group of options choose its neighbour, wrapping and skipping the members
/// that are refused (`members` holds each one's id and whether it can be chosen). Returns the member to choose.
pub(crate) fn radio_step(ui: &Ui, members: &[(Id, bool)]) -> Option<usize> {
    let focused = ui.memory(|memory| memory.focused())?;
    let at = members.iter().position(|(id, _)| *id == focused)?;
    let step: isize = if key(ui, Key::ArrowRight) {
        1
    } else if key(ui, Key::ArrowLeft) {
        -1
    } else {
        return None;
    };
    let count = members.len() as isize;
    (1..count)
        .map(|offset| (at as isize + step * offset).rem_euclid(count) as usize)
        .find(|&next| members[next].1)
        .inspect(|&next| {
            ui.memory_mut(|memory| memory.request_focus(members[next].0));
            ui.ctx().request_repaint();
        })
}

/// Ends a frame: draws the ring around the widget that has the focus when the focus came from the keyboard.
pub(crate) fn ring(ctx: &Context, colour: egui::Color32) {
    let Some(focused) = ctx.memory(|memory| memory.focused()) else { return };
    if ctx.text_edit_focused() {
        return;
    }
    if !ctx.data(|data| data.get_temp::<bool>(Id::unique(BY_KEY))).unwrap_or(false) {
        return;
    }
    let Some(widget) = ctx.viewport(|viewport| viewport.prev_pass.widgets.get(focused).copied()) else { return };
    let inset = ctx.data_mut(|data| data.get_temp_mut_or_default::<Vec<Id>>(Id::unique(INSET)).contains(&focused));
    let (rect, radius) = if inset {
        (widget.rect.shrink(RING_INSET - RING_WIDTH / 2.0), RING_RADIUS - RING_INSET + RING_WIDTH / 2.0)
    } else {
        (widget.rect.expand(RING_OFFSET + RING_WIDTH / 2.0), RING_RADIUS + RING_OFFSET + RING_WIDTH / 2.0)
    };
    ctx.layer_painter(widget.layer_id)
        .with_clip_rect(widget.interact_rect.expand(RING_OFFSET + RING_WIDTH))
        .rect_stroke(rect, radius, Stroke::new(RING_WIDTH, colour), StrokeKind::Middle);
}
