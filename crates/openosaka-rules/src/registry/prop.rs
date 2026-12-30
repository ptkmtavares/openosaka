//! A thing of a mod's own in the room, and the clips it plays by itself.

use super::shape::{Family, Kind, Shape, field};

/// The type `prop`.
pub(super) const PROP: Kind = Kind {
    name: "prop",
    family: Family::Tables,
    moddable: true,
    summary: "A thing of a mod's own in the room that nobody owns, hidden until it is shown: `a.show` and `a.hide` \
              show and hide it from a script, and a clip does with a render-gate track on its `element`. A shown prop \
              is drawn wherever its nodes are, so a `wrapper` action can put one of them in her hand. It stays shown \
              until something hides it. With `clip` it moves by itself, whatever she does. The model is rigid or skinned \
              to joints of its own, joins the models the scene loads and belongs to this prop alone, and no other model \
              may have a node with the name of one of its nodes.",
    fields: &[
        field("model", Shape::Model, true, "The model of the prop."),
        field(
            "element",
            Shape::Text,
            true,
            "The scene element the model's root hangs under, such as `pick_root`: a name no node of a model and no \
             other element has.",
        ),
        field(
            "clip",
            Shape::ClipGroup,
            false,
            "The clip of its own nodes that it plays from the moment it shows, one frame an update.",
        ),
        field(
            "loop_from",
            Shape::Whole,
            false,
            "The frame `clip` goes back to after its last, so the frames before it play once. Without it the last \
             frame holds.",
        ),
        field("leave", Shape::ClipGroup, false, "The clip it plays when `a.hide` hides it. It is gone when that ends."),
        field("moves", Shape::Words, false, "Other clips of its own nodes, which `a.play` has it play once."),
    ],
};
