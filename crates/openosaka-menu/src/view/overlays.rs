//! The speech bubble of dialogs.
use crate::{
    tokens,
    view::{
        shapes::{self, BubblePlacement},
        style::Style,
    },
};
use egui::{Painter, Rect, Stroke, StrokeKind, vec2};

/// Padding of the bubble's content: 13 above, 14 on the sides, 11 below. Source: the menu design.
const BUBBLE_PAD: [f32; 3] = [13.0, 14.0, 11.0];

/// Paints the bubble body, shadow and tail, and returns the padded content rectangle.
/// `placement` is in the painter's coordinate space; the caller owns the foreground Area and focus.
pub(crate) fn bubble(painter: &Painter, style: &Style, placement: &BubblePlacement, danger: bool) -> Rect {
    let p = style.palette;
    let rect = placement.rect;
    let rim = if danger { p.danger } else { p.rim };
    shapes::hard_shadow(
        painter,
        rect,
        tokens::RADIUS_BUBBLE,
        vec2(tokens::SHADOW_FLOAT, tokens::SHADOW_FLOAT),
        p.shadow,
    );
    shapes::fill(painter, rect, tokens::RADIUS_BUBBLE, p.card2);
    painter.rect_stroke(rect, tokens::RADIUS_BUBBLE, Stroke::new(tokens::STROKE_RIM, rim), StrokeKind::Inside);
    if let Some(tip_x) = placement.tip_x {
        shapes::bubble_tail(painter, rect, tip_x, placement.side, p.card2, rim, p.shadow);
    }
    Rect::from_min_max(rect.min + vec2(BUBBLE_PAD[1], BUBBLE_PAD[0]), rect.max - vec2(BUBBLE_PAD[1], BUBBLE_PAD[2]))
}
