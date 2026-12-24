//! The pointer's cursor over the menu: a hand over what a click does, the not-allowed sign over what is switched off,
//! an open or closed hand on what is dragged, and the arrow everywhere else.
//!
//! Text fields set the text cursor themselves. The hand is not asked for widget by widget: the frame reads which clickable
//! widget is under the pointer once it is drawn ([`settle`]), so a new control gets it by being clickable. A widget that
//! is not an ordinary button (a backdrop that only swallows clicks, a refused control, a drag handle) says so with one of
//! the functions here.

use egui::{Context, CursorIcon, Id, Response};

/// The widgets that keep the arrow or choose their own cursor, collected during one frame.
const KEEP: &str = "menu-cursor-keep";

/// Starts a frame: nothing is excluded yet.
pub(crate) fn begin(ctx: &Context) {
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Vec<Id>>(Id::unique(KEEP)).clear());
}

fn keep(ctx: &Context, id: Id) {
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Vec<Id>>(Id::unique(KEEP)).push(id));
}

/// A widget that only catches clicks (a backdrop): the pointer over it stays an arrow.
pub(crate) fn backdrop(response: Response) -> Response {
    keep(&response.ctx, response.id);
    response
}

/// A control that is switched off or refused: the not-allowed sign, and no hand.
pub(crate) fn refused(response: Response) -> Response {
    keep(&response.ctx, response.id);
    response.on_hover_cursor(CursorIcon::NotAllowed)
}

/// A control that is switched off when `off`; otherwise it is left as it is.
pub(crate) fn unless(response: Response, off: bool) -> Response {
    if off { refused(response) } else { response }
}

/// Something the player drags: an open hand, closed while it is held.
pub(crate) fn grab(response: Response) -> Response {
    keep(&response.ctx, response.id);
    let icon = if response.dragged() { CursorIcon::Grabbing } else { CursorIcon::Grab };
    response.on_hover_cursor(icon)
}

/// Ends the drawing of a frame: the hand over the clickable widget under the pointer, unless a widget chose its own.
pub(crate) fn settle(ctx: &Context) {
    if ctx.output(|output| output.cursor_icon) != CursorIcon::Default {
        return;
    }
    let hit = ctx.viewport(|viewport| viewport.hits.click);
    let Some(hit) = hit else { return };
    // An area answers clicks so that a click brings it to the front: that is not a control.
    let is_area = hit.id == hit.layer_id.id.with("move");
    let kept =
        is_area || ctx.data_mut(|data| data.get_temp_mut_or_default::<Vec<Id>>(Id::unique(KEEP)).contains(&hit.id));
    if hit.enabled && !kept && hit.sense.senses_click() && !hit.sense.senses_drag() {
        ctx.set_cursor_icon(CursorIcon::PointingHand);
    }
}
