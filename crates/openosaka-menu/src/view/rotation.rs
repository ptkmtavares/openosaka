//! Turning what a layer has painted. An egui layer can move and scale (`TSTransform`) but not rotate, and a rotated
//! clip rectangle cannot be a scissor. Every shape is either a list of points or carries a clockwise `angle`, so a layer
//! that is not clipped is turned shape by shape before it is tessellated, the way the `egui-rotate` crate turns a whole
//! viewport. The bubble's entrance uses it: the clip of its layer is the whole window, so nothing needs a rotated clip.
use std::sync::Arc;

use egui::{
    Context, LayerId, Pos2, Shape,
    emath::Rot2,
    epaint::{Mesh, TextShape},
    layers::ShapeIdx,
};

/// Turns everything painted so far on `layer` by `angle` radians clockwise about `pivot`.
pub(crate) fn turn_layer(egui: &Context, layer: LayerId, angle: f32, pivot: Pos2) {
    if angle == 0.0 {
        return;
    }
    let rot = Rot2::from_angle(angle);
    egui.graphics_mut(|layers| {
        if let Some(list) = layers.get_mut(layer) {
            for index in 0..list.next_idx().0 {
                list.mutate_shape(ShapeIdx(index), |clipped| turn_shape(&mut clipped.shape, rot, pivot));
            }
        }
    });
}

/// Turns one shape about `pivot`. A shape with an `angle` is moved by its own pivot (its centre, or the top-left corner
/// of a text) and given the extra angle, so the tessellator draws it turned with its own edge smoothing. Callbacks,
/// bands and clears stay as they are: the menu draws none of them in a layer it turns.
fn turn_shape(shape: &mut Shape, rot: Rot2, pivot: Pos2) {
    let map = |point: Pos2| pivot + rot * (point - pivot);
    match shape {
        Shape::Vec(shapes) => {
            for shape in shapes {
                turn_shape(shape, rot, pivot);
            }
        }
        Shape::Circle(circle) => circle.center = map(circle.center),
        Shape::Ellipse(ellipse) => {
            ellipse.center = map(ellipse.center);
            ellipse.angle += rot.angle();
        }
        Shape::LineSegment { points, .. } => {
            for point in points {
                *point = map(*point);
            }
        }
        Shape::Path(path) => {
            for point in &mut path.points {
                *point = map(*point);
            }
        }
        Shape::Rect(rect) => {
            let size = rect.rect.size();
            rect.rect = egui::Rect::from_center_size(map(rect.rect.center()), size);
            rect.angle += rot.angle();
        }
        Shape::Text(TextShape { pos, angle, .. }) => {
            *pos = map(*pos);
            *angle += rot.angle();
        }
        Shape::Mesh(mesh) => Arc::<Mesh>::make_mut(mesh).rotate(rot, pivot),
        Shape::QuadraticBezier(curve) => {
            for point in &mut curve.points {
                *point = map(*point);
            }
        }
        Shape::CubicBezier(curve) => {
            for point in &mut curve.points {
                *point = map(*point);
            }
        }
        Shape::Noop | Shape::Band(_) | Shape::Callback(_) | Shape::Clear(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Color32, Rect, Stroke, pos2, vec2};

    /// A quarter turn about a pivot moves a point of the shape the way it moves the point itself.
    #[test]
    fn points_and_boxes_turn_about_the_pivot() {
        let rot = Rot2::from_angle(std::f32::consts::FRAC_PI_2);
        let pivot = pos2(10.0, 10.0);
        let mut path = Shape::line_segment([pos2(20.0, 10.0), pos2(30.0, 10.0)], Stroke::new(1.0, Color32::WHITE));
        turn_shape(&mut path, rot, pivot);
        let Shape::LineSegment { points, .. } = path else { unreachable!("a line stays a line") };
        // Clockwise on a screen whose y points down: right of the pivot goes below it.
        assert!((points[0] - pos2(10.0, 20.0)).length() < 1e-4, "{points:?}");
        assert!((points[1] - pos2(10.0, 30.0)).length() < 1e-4, "{points:?}");

        let mut rect =
            Shape::rect_filled(Rect::from_center_size(pos2(20.0, 10.0), vec2(4.0, 2.0)), 0.0, Color32::WHITE);
        turn_shape(&mut rect, rot, pivot);
        let Shape::Rect(rect) = rect else { unreachable!("a rect stays a rect") };
        assert!((rect.rect.center() - pos2(10.0, 20.0)).length() < 1e-4, "{:?}", rect.rect);
        assert!((rect.angle - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    }
}
