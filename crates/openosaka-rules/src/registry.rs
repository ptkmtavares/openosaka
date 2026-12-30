//! The prototype types the rules have, and which reader owns each.
//!
//! A type is declared here once; the readers (`declared` for the rules that carry Luau functions, `tables` for the plain
//! tables) turn its prototypes into values. The data stage refuses a type that is not listed, and the loaders read only
//! the types of their family while the store keeps all of them, so that one file may declare, change and remove
//! prototypes of both families.

use crate::event::EVENT_TRIGGERS;

mod shape;

pub(crate) use shape::{Family, Field, Kind, Shape};
use shape::{closed, field};

/// The condition a stage, a record or a replacement carries.
const CONDITION: Shape = Shape::Function("(f: Facts) -> boolean");

/// The events an `audio_event` can play on, and `manual` for one a script plays.
pub(crate) const TRIGGERS: &[&str] =
    &["manual", "action-start", "shop-offer", "shop-purchase", "item-worn", "item-shown", "decor-cycle", "poke"];

/// The effects picking a script can have on the actor. Source: `0044bf80`.
const EFFECTS: &[&str] =
    &["eat", "wakeup", "sleep", "roll", "relax", "change", "grooming", "teleporter", "doorbell", "other"];

/// Every type, in the order the documentation lists them.
pub(crate) const KINDS: &[Kind] = &[
    Kind {
        name: "gate",
        family: Family::Rules,
        moddable: true,
        summary: "A named probability. A draw is compared with its bound, and a function reads it as `gates.<name>`, \
                  or `gates[\"<mod-id>:<slug>\"]` for a mod's. The game reads the gate `supplier_guard`, which must \
                  exist, and its own functions read the other gates they name, so no gate the game's rules declare can \
                  be removed: change its `chance` instead.",
        fields: &[
            field(
                "chance",
                Shape::Number,
                false,
                "The bound, read as a 32-bit float, from 0 to 1. Give exactly one of `chance` and `chance_f64`.",
            ),
            field(
                "chance_f64",
                Shape::Number,
                false,
                "The bound as a double, from 0 to 1, for the comparisons the original makes in double precision.",
            ),
            field("layer", Shape::Layer, true, "Whose draw it is."),
            field("source", Shape::Text, true, "Where the value comes from, in words."),
        ],
    },
    Kind {
        name: "choice",
        family: Family::Rules,
        moddable: true,
        summary: "A weighted pick made of stages. The game reads the choices `fallback`, `supplier_asleep` and \
                  `supplier_awake`, which must exist. A mod adds its own, `<mod-id>:<slug>`, for a `choice_record` to \
                  pick from; one that no pick reaches is refused.",
        fields: &[field("source", Shape::Text, true, "Where the pick comes from, in words.")],
    },
    Kind {
        name: "choice_stage",
        family: Family::Rules,
        moddable: true,
        summary: "A stage of a choice. The first stage, in declaration order, whose `when` returns true is the one \
                  used. A choice has 1 to 8 stages.",
        fields: &[
            field("choice", Shape::Name("choice"), true, "The choice the stage belongs to."),
            field(
                "when",
                CONDITION,
                false,
                "The stage is used while this returns true. Every stage except the last has one, and the last has none.",
            ),
            field(
                "draw",
                Shape::Boolean,
                false,
                "Whether the pick draws. A stage that does not draw answers its first candidate. The default is true.",
            ),
        ],
    },
    Kind {
        name: "choice_record",
        family: Family::Rules,
        moddable: true,
        summary: "A candidate of a stage, scanned in declaration order. A stage has 1 to 128 records, the fixed \
                  weights add up to at most 32767, and one record of the original layer has no `when` and a fixed \
                  weight.",
        fields: &[
            field("stage", Shape::Name("choice_stage"), true, "The stage the record belongs to."),
            field(
                "key",
                Shape::Name("script"),
                false,
                "The script picked, or an empty string for none. Give it or `choice`.",
            ),
            field(
                "choice",
                Shape::Name("choice"),
                false,
                "A choice to pick from when this record is picked, with another draw. Give it or `key`.",
            ),
            field(
                "weight",
                Shape::Weight,
                true,
                "A whole number from 1 to 32767, or a function of the facts that returns one.",
            ),
            field("when", CONDITION, false, "The record is a candidate only while this returns true."),
            field("layer", Shape::Layer, false, "The layer the record is played in. The default is `original`."),
        ],
    },
    Kind {
        name: "replace",
        family: Family::Rules,
        moddable: true,
        summary: "A script that takes the place of another while a condition holds. The replacement costs one draw.",
        fields: &[
            field(
                "group",
                Shape::OneOf(&["second_supplier"]),
                true,
                "The set the replacement belongs to: the game applies `second_supplier`, to the timed script it chose.",
            ),
            field("from", Shape::Name("script"), true, "The script that is replaced."),
            field("to", Shape::Name("script"), true, "The script that takes its place."),
            field("when", CONDITION, false, "The replacement applies only while this returns true."),
        ],
    },
    Kind {
        name: "script",
        family: Family::Rules,
        moddable: true,
        summary: "The commands one key queues, and what picking the key does to the actor. The name may have capitals.",
        fields: &[
            field("run", Shape::Function("(a: Actor) -> ()"), true, "Queues the commands of the script."),
            field(
                "effect",
                Shape::OneOf(EFFECTS),
                false,
                "What picking the script does to the actor. The default is `other`.",
            ),
        ],
    },
    Kind {
        name: "decor_visibility",
        family: Family::Rules,
        moddable: true,
        summary: "When a room decoration a mod adds is shown. The name is the decoration's id, `<mod-id>:<slug>`; a \
                  decoration without one is always shown. The condition is read after every update and draws nothing \
                  from the game: `f.draw` answers a value that changes with the hour, and `f.shop_offer` is refused.",
        fields: &[field("when", CONDITION, true, "The decoration is shown while this returns true.")],
    },
    Kind {
        name: "ambience",
        family: Family::Rules,
        moddable: true,
        summary: "A sound that plays over and over, such as rain or a ticking clock, while its condition holds. It mixes \
                  with every other sound, holds still with the game and follows the volume. The condition is read as \
                  that of `decor_visibility`.",
        fields: &[
            field("sound", Shape::Text, true, "The sound to loop, a file of the mod's `sounds/` without extension."),
            field("when", CONDITION, false, "It plays while this returns true; always when there is none."),
            field(
                "fade",
                Shape::Number,
                false,
                "Milliseconds it takes to rise from nothing and to sink back, 0 to 60000. The default 0 starts and stops \
                 it at once.",
            ),
        ],
    },
    Kind {
        name: "wind",
        family: Family::Rules,
        moddable: true,
        summary: "Air that moves her hair, as the fan's does, while its condition holds: a draught through the window, a \
                  storm, a fan of the mod's own. It moves nothing else, and only with `modern.secondary_physics` on. The \
                  condition is read as that of `decor_visibility`.",
        fields: &[
            field(
                "yaw",
                Shape::Number,
                true,
                "Where it blows toward, in degrees around the vertical: 0 toward +z, 90 toward +x.",
            ),
            field("strength", Shape::Number, false, "From 0 to 1, 1 by default, which the fan reaches at full speed."),
            field(
                "x",
                Shape::Number,
                false,
                "Room X of the point a stream like the fan's starts from, with `y` and `z`: it opens as a cone and fades \
                 with the distance. Without the three it blows the same everywhere.",
            ),
            field("y", Shape::Number, false, "Height of that point in room units."),
            field("z", Shape::Number, false, "Room Z of that point."),
            field("when", CONDITION, false, "It blows while this returns true; always when there is none."),
        ],
    },
    Kind {
        name: "reaction",
        family: Family::Rules,
        moddable: true,
        summary: "A script she runs after an event, as soon as no command waits behind the action she is doing. An event \
                  whose reaction already waits, or whose script is still queued, is ignored. Reactions waiting together \
                  run one after the other, in the order their events happened.",
        fields: &[
            field("trigger", Shape::OneOf(&EVENT_TRIGGERS), true, "The event it waits for."),
            field("action", Shape::Name("action"), false, "The registered action for an action trigger."),
            field("item", Shape::Name("item"), false, "The item for a shop or item trigger."),
            field("decor", Shape::Text, false, "The qualified decoration name for a decor-cycle trigger."),
            field("clip", Shape::Text, false, "The clip slug for a decor-cycle trigger."),
            field(
                "node",
                Shape::Node,
                false,
                "For a poke: the scene node the player clicks, with what hangs under it. Without it, the actor.",
            ),
            field("script", Shape::Name("script"), true, "The script to run."),
            field("at_once", Shape::Boolean, false, "Run the script beside what she is doing, instead of after it."),
            field("when", CONDITION, false, "Read when the script is about to run: a false answer drops the reaction."),
        ],
    },
    Kind {
        name: "obstacle",
        family: Family::Tables,
        moddable: true,
        summary: "A circle of the floor her walks go around, so that a mod's furniture is not walked through: `walk`, \
                  `walkSleep00` and the walks mods add. She goes past its side, as she goes past the room's own \
                  furniture. A walk that ends or starts inside it goes straight, so a mod's own script can still walk her \
                  up to the furniture.",
        fields: &[
            field("x", Shape::Number, true, "Room X of its middle, within 1000 of the middle of the room."),
            field("z", Shape::Number, true, "Room Z of its middle, within 1000 of the middle of the room."),
            field("radius", Shape::Number, true, "Its radius in room units, from 1 to 200."),
            field(
                "item",
                Shape::Name("item"),
                false,
                "The room item that stands there: the circle is there only while the room shows it. Without it the circle \
                 is always there, as for a decoration.",
            ),
        ],
    },
    Kind {
        name: "counter",
        family: Family::Tables,
        moddable: true,
        summary: "A number the scripts of a mod count, which the save keeps from run to run: `a.count` changes it and \
                  `f.count` reads it. It stays in the save while the mod is off.",
        fields: &[
            field("max", Shape::Whole, true, "The most it holds, from 1 to 16777216; counting past it stops there."),
            field(
                "reset",
                Shape::OneOf(&["never", "wake", "day"]),
                false,
                "When it goes back to 0 by itself: `never`, the default; `wake`, when the actor wakes up; `day`, once \
                 the calendar date is another than that of its last change.",
            ),
        ],
    },
    Kind {
        name: "camera_shot",
        family: Family::Tables,
        moddable: true,
        summary: "A framing of the camera that `a.shot` shows for a while. The camera glides to it and back. It is not \
                  shown while the player's camera is in control, and the ending scene wins over it.",
        fields: &[
            field(
                "x",
                Shape::Number,
                false,
                "Room X of the point it looks at, with `z`. Without the two it follows her.",
            ),
            field("z", Shape::Number, false, "Room Z of the point it looks at."),
            field(
                "y",
                Shape::Number,
                false,
                "Height it looks at in room units, above the floor or, when it follows her, above her feet. 30 by \
                 default.",
            ),
            field(
                "zoom",
                Shape::Number,
                true,
                "How wide it frames, from 100 (part of a face) to 2700 (the whole room). The game's own camera frames 800 and wider.",
            ),
        ],
    },
    Kind {
        name: "option",
        family: Family::Tables,
        moddable: true,
        summary: "A choice a mod offers the player: the Mods page of the menu shows it under the mod, the settings file \
                  keeps it in `[mod_options]`, and `f.option` and `a.option` read it. It takes effect from the next start. \
                  Without `values` it is a toggle, which reads as a boolean; with them it reads as the word chosen.",
        fields: &[
            field("label", Shape::Text, true, "What the menu calls it, 1 to 64 characters."),
            field(
                "values",
                Shape::Words,
                false,
                "The words offered, 2 to 8 different ones of 1 to 32 characters. Absent for a toggle.",
            ),
            field(
                "default",
                Shape::OptionDefault,
                true,
                "What is in effect until the player chooses: `true` or `false` for a toggle, else one of `values`.",
            ),
        ],
    },
    // The names a script queues besides actions, which only the game's own queue understands.
    Kind { name: "command", family: Family::Rules, moddable: false, summary: "", fields: &[] },
    Kind {
        name: "item",
        family: Family::Tables,
        moddable: true,
        summary: "Something the shop sells and the actor can own: an accessory, a piece of clothing, a room object or the \
                  ending. The game keeps items in key order, as the original keeps its registry. The items `chair`, \
                  `door`, `tv`, `kotatsu`, `clothDefault`, `clothPink`, `nenekoCap`, \
                  `chiyoMimi` and `ending` must stay, with their classes. A room item shows a model and a card in the \
                  shop and the room when `item_model` and `shop_card` give it them.",
        fields: &[
            field(
                "class",
                Shape::OneOf(&["accessory", "clothing", "room", "ending"]),
                true,
                "What the item is. An accessory item needs an `accessory` of its name and a piece of clothing a `garment` \
                 of its name. Only the item `ending` is of the class `ending`.",
            ),
            field(
                "price",
                Shape::Whole,
                false,
                "The balance the actor needs before the shop offers the item, which is also what it costs. Needed unless \
                 `offered` is false.",
            ),
            field(
                "offered",
                Shape::Boolean,
                false,
                "`false` keeps the item out of the shop, the completion percent and what the ending waits for: she owns it \
                 only when a script gives it with `a.give`. `true` when absent; the item `ending` cannot be.",
            ),
            field(
                "start",
                Shape::Boolean,
                false,
                "`true` makes the item hers when a game starts. A start item counts in neither the completion percent nor \
                 the menu's shelf. The item `ending` cannot be one. `false` when absent.",
            ),
            field(
                "label",
                Shape::Text,
                false,
                "The name the menus show, up to 64 characters of any script, such as a Japanese one; the menu draws Latin, \
                 kana and the common kanji. When absent the menus spell the key out. The save keeps the key, so a label can \
                 change.",
            ),
        ],
    },
    Kind {
        name: "accessory",
        family: Family::Tables,
        moddable: true,
        summary: "How an accessory item looks on the actor. Every item of the class `accessory` has exactly one, and the \
                  accessories keep their declaration order. It shows either a `node` of the actor's model or a `model` \
                  of its own on a `joint`, which moves with that joint in every clip.",
        fields: &[
            field(
                "node",
                Shape::Node,
                false,
                "The scene node of the actor's model shown while the accessory is worn. Give it, or `model` and `joint`.",
            ),
            field(
                "model",
                Shape::Model,
                false,
                "A rigid model shown while the accessory is worn. No other accessory or item may use it.",
            ),
            field(
                "joint",
                Shape::Text,
                false,
                "The node of the actor's model that carries `model`, such as `koshi`. For the head it is `headAcce`, \
                 which a mod with another head fits to it.",
            ),
            field(
                "position",
                Shape::Numbers(3),
                false,
                "Where the model's origin sits from the joint, along the joint's axes, in rig units. The default is \
                 `{ 0, 0, 0 }`.",
            ),
            field(
                "rotation",
                Shape::Numbers(3),
                false,
                "The model's turn about the joint's axes, in radians, composed `Rz · Ry · Rx` as in a clip. The default \
                 is `{ 0, 0, 0 }`.",
            ),
            field("scale", Shape::Numbers(3), false, "The model's scale, above zero. The default is `{ 1, 1, 1 }`."),
            field(
                "bucket",
                Shape::Whole,
                true,
                "The group the accessory changes within: 0 caps, 1 ears, 2 glasses, 3 tails and belts. 4 is the two \
                 sets the game wears together (`haibane` and `etonaOsage` with their pieces), which no other accessory \
                 can join.",
            ),
            field(
                "set",
                Shape::Text,
                false,
                "A name of your own, `<mod-id>:<slug>`. Accessories of the same set are worn and taken off together by \
                 `a.wear` and `a.unwear`, and a `changeAcce` that draws one of them wears the others she owns.",
            ),
        ],
    },
    Kind {
        name: "garment",
        family: Family::Tables,
        moddable: true,
        summary: "A piece of clothing in the wardrobe. Every item of the class `clothing` has exactly one, the wardrobe \
                  keeps their declaration order and holds at most 32.",
        fields: &[
            field(
                "ordinary_excluded",
                Shape::Boolean,
                true,
                "Whether ordinary play, without hirahira mode, leaves the garment out of the wardrobe.",
            ),
            field("node", Shape::Node, false, "The scene node the garment shows, if it has one."),
            field(
                "alternative",
                Shape::Whole,
                true,
                "The body variant the garment selects: 0 is `osaka2003E` and 1 is `osaka2003ENagasode`. While a `body` \
                 is in force it is always 0.",
            ),
            field(
                "pairs",
                Shape::Pairs,
                false,
                "The textures the garment sets, as `{ material, texture }` pairs. A texture is a file name such as \
                 `osaka_armEtona.tga` whose image the content holds.",
            ),
            field(
                "body",
                Shape::Text,
                false,
                "The name of the `body` the garment was made for; without it, the game's own. The garment fits while that \
                 body is in force. One that does not fit is never drawn, the shop does not offer it, it does not count \
                 for completion or the ending, and its node stays hidden.",
            ),
        ],
    },
    Kind {
        name: "body",
        family: Family::Tables,
        moddable: true,
        summary: "Another body for the actor: a mod whose `OSAKA` model is not the game's body declares one. The last \
                  one declared, in load order, is the body in force, and only the garments made for it fit. The garment \
                  `clothDefault`, which the game falls back to, must be one of them. While a body is in force, the \
                  textures of the body variants (`alternative`) are not set, each garment starts from the textures of \
                  the model, and the nodes of the game's garments stay hidden unless a garment that fits shows them.",
        fields: &[],
    },
    Kind {
        name: "shop",
        family: Family::Tables,
        moddable: true,
        summary: "The TV shop: its clips, its timing and the money dial. There is one, named `shop`; change it with \
                  `data:modify`.",
        fields: &[
            field("normal_clip", Shape::ClipGroup, true, "The clip group of the normal offer pose."),
            field("ending_clip", Shape::ClipGroup, true, "The clip group of the open frame at the start of an offer."),
            field("animate_clip", Shape::ClipGroup, true, "The clip group of the sale board."),
            field(
                "countdown_rate",
                Shape::Number,
                true,
                "Money units per millisecond at which the displayed balance approaches the wallet. Above zero.",
            ),
            field(
                "close_after_ms",
                Shape::Number,
                true,
                "Milliseconds before a completed or expired offer closes. Not negative.",
            ),
            field("spin_step", Shape::Number, true, "What the spin of the offered item gains per shop update."),
            field("dial_initial_rate", Shape::Number, true, "The rate each wheel of the money dial has when it loads."),
            field(
                "dial_ease_rate",
                Shape::Number,
                true,
                "The scale of a wheel's elapsed time into its easing phase. Above zero.",
            ),
            field(
                "dial_ease_limit",
                Shape::Number,
                true,
                "The phase at which a wheel reaches its target without easing.",
            ),
            field("dial_ease_base", Shape::Number, true, "The initial amplitude of a wheel's eased offset."),
            field(
                "dial_ease_curve_rate",
                Shape::Number,
                true,
                "How much the amplitude of the eased offset falls per phase unit.",
            ),
            field("dial_ease_angle", Shape::Number, true, "The angular scale of the easing cosine."),
        ],
    },
    Kind {
        name: "ending",
        family: Family::Tables,
        moddable: true,
        summary: "The ending scene: its clip, timers, counters and smoke. There is one, named `ending`; change it with \
                  `data:modify`. Times are milliseconds.",
        fields: &[
            field("roll_group", Shape::ClipGroup, true, "The clip group of the credits roll."),
            field("roll_speed", Shape::Number, true, "The animation speed of the roll. Above zero."),
            field("camera_distance", Shape::Number, true, "The camera distance the opening sets."),
            field("init_duration_ms", Shape::Number, true, "How long the opening lasts."),
            field("camera_eye", Shape::Numbers(3), true, "The eye position the opening writes."),
            field("fade_out_mask_start_ms", Shape::Number, true, "When the mask of the fade out starts."),
            field(
                "fade_out_mask_end_ms",
                Shape::Number,
                true,
                "When the mask of the fade out ends. After `fade_out_mask_start_ms`.",
            ),
            field("fade_out_end_ms", Shape::Number, true, "When the fade out ends."),
            field("fade_in_mask_start_ms", Shape::Number, true, "When the mask of the fade in starts."),
            field(
                "fade_in_mask_end_ms",
                Shape::Number,
                true,
                "When the mask of the fade in ends, and the fade in with it. After `fade_in_mask_start_ms`.",
            ),
            field("freeze_from_roll_update", Shape::Whole, true, "The roll update from which the scene freezes."),
            field("exit_last_update", Shape::Whole, true, "The exit update that finishes the scene."),
            field("emission_start", Shape::Numbers(3), true, "The start of the segment the smoke is emitted along."),
            field("emission_end", Shape::Numbers(3), true, "The end of that segment."),
            field("hidden_size", Shape::Number, true, "The size of a puff of smoke before its particle starts."),
        ],
    },
    Kind {
        name: "sound_cue",
        family: Family::Tables,
        moddable: true,
        summary: "A scene node that fires a sound cue while its gate is open: `name` is the node. The nodes keep their \
                  declaration order, which is the slot order of the cue handles. A node no model has never fires. Each \
                  cue key belongs to at most one node, and at least one node must remain.",
        fields: &[field("cue", Shape::CueKey, true, "The cue the node fires.")],
    },
    Kind {
        name: "sound_element",
        family: Family::Tables,
        moddable: true,
        summary: "A scene element the sound walker visits, named `<item>_root`. The elements keep their declaration \
                  order, which is the order simultaneous cues play in. A model whose element is not listed is visited \
                  last. The actor's element `osaka_mdl_root` must stay.",
        fields: &[],
    },
    Kind {
        name: "cue",
        family: Family::Tables,
        moddable: true,
        summary: "The sound cue the simulation raises for an event. There is one per event, named `shop_open` (the TV \
                  shop's jingle on its first active update), `shop_pay` (its register on the purchase) and `doorbell` \
                  (the chime). Change them with `data:modify`.",
        fields: &[field("key", Shape::CueKey, true, "The cue to play.")],
    },
    Kind {
        name: "world",
        family: Family::Tables,
        moddable: true,
        summary: "The world clock at the start. There is one, named `world`; change it with `data:modify`.",
        fields: &[
            field(
                "start_seconds",
                Shape::Number,
                true,
                "The second of the day the clock starts at, from 0 up to but not including 86400. 64800 is 18:00.",
            ),
            field("start_ratio", Shape::Number, true, "Game seconds that pass per real second. Not negative."),
        ],
    },
    Kind {
        name: "palette",
        family: Family::Tables,
        moddable: true,
        summary: "The four colour vectors of one lighting palette: the point light, the ambient light and the other two \
                  light owners. The lighting blends five palettes, in the order dawn, noon, evening, night and the night \
                  of a sleeping actor: the order is the meaning and the names are labels. Exactly five must remain.",
        fields: &[field(
            "vectors",
            Shape::Rows(4, 4),
            true,
            "Four vectors of four numbers each, every one from 0 to 1.",
        )],
    },
    Kind {
        name: "time_fade",
        family: Family::Tables,
        moddable: true,
        summary: "A scene node gate and two materials that the hour fades: `name` is the node. The world drives six, in \
                  order, and exactly six must remain. A node or a material no model has does nothing. A material follows \
                  one fade only.",
        fields: &[field("materials", Shape::Texts(2), true, "The names of the two materials the fade colours.")],
    },
    Kind {
        name: "item_model",
        family: Family::Tables,
        moddable: true,
        summary: "The model of a room item and the scene element it hangs under: `name` is the item, which must be of the \
                  class `room`. The model joins the models the scene loads, after the ones the game lists. A model \
                  belongs to one item, and it may not be one the scene already uses for something else, such as the \
                  actor, the room, the shop, the ending or a garment. Removing an item removes its model, card and sprite \
                  as well.",
        fields: &[
            field("model", Shape::Model, true, "The model the item shows in the room."),
            field(
                "element",
                Shape::Text,
                true,
                "The scene element the model's root hangs under, such as `bodyBlade_root`. Each item has its own, and \
                 the room's `room_root` is taken.",
            ),
        ],
    },
    Kind {
        name: "prop",
        family: Family::Tables,
        moddable: true,
        summary: "A thing of a mod's own in the room that nobody owns, hidden until it is shown: `a.show` and `a.hide` \
                  show and hide it from a script, and a clip does with a render-gate track on its `element`. A shown prop \
                  is drawn wherever its nodes are, so a `wrapper` action can put one of them in her hand. It stays shown \
                  until something hides it. The model is rigid or skinned to joints of its own, joins the models the \
                  scene loads and belongs to this prop alone, and no other model may have a node with the name of one of its nodes.",
        fields: &[
            field("model", Shape::Model, true, "The model of the prop."),
            field(
                "element",
                Shape::Text,
                true,
                "The scene element the model's root hangs under, such as `pick_root`: a name no node of a model and no \
                 other element has.",
            ),
        ],
    },
    Kind {
        name: "speech",
        family: Family::Tables,
        moddable: true,
        summary: "What she says or thinks: `a.say` shows it over her head for a time, on top of the room. One shows at a \
                  time, the latest. It has `texture`, an image, or `lines`, which the game writes in a balloon.",
        fields: &[
            field(
                "texture",
                Shape::CatalogTexture,
                false,
                "The catalog name of the image, such as `TAKO_YUM` for `textures/TAKO_YUM.png`. It is drawn at its own \
                 size on a canvas 480 pixels high (800 in a clipped window), its bottom edge above her head.",
            ),
            field(
                "lines",
                Shape::Words,
                false,
                "1 to 3 lines of 1 to 40 characters, without control characters, in the game's font: Latin, kana and the \
                 common kanji. The balloon takes the size of the text.",
            ),
            field(
                "style",
                Shape::OneOf(&["say", "think"]),
                false,
                "The balloon of `lines`: `say`, the default, is a rounded box with a tail, `think` a cloud with small \
                 circles.",
            ),
        ],
    },
    Kind {
        name: "screen_effect",
        family: Family::Tables,
        moddable: true,
        summary: "A WGSL effect of a mod's shader over the room picture, below the interface: `a.screen` runs it for a \
                  time, easing in and out. One runs at a time, the latest. `graphics.mod_shaders = false` draws none.",
        fields: &[field(
            "shader",
            Shape::Text,
            true,
            "The shader, `<mod>--<slug>` of `shaders/<mod>--<slug>.wgsl`, the mod's or an earlier one's.",
        )],
    },
    Kind {
        name: "item_handle",
        family: Family::Tables,
        moddable: true,
        summary: "A clip the shop holds at its first frame while it shows an item: `name` is the model of an item model \
                  and the clip poses it.",
        fields: &[field("group", Shape::ClipGroup, true, "The clip group posed.")],
    },
    Kind {
        name: "shop_card",
        family: Family::Tables,
        moddable: true,
        summary: "The card on the shop's plate: `name` is the item. It has `texture`, an image, or `lines`, which the \
                  game composes with the item's price. An item with no card shows the TV model's own.",
        fields: &[
            field(
                "texture",
                Shape::CatalogTexture,
                false,
                "The catalog name of the image, such as `TV_ITEM57_BLUECLOTH`.",
            ),
            field(
                "lines",
                Shape::Words,
                false,
                "The name in 1 or 2 lines of 1 to 32 characters; the game draws Latin, kana and the common kanji.",
            ),
        ],
    },
    Kind {
        name: "clothing_sprite",
        family: Family::Tables,
        moddable: true,
        summary: "The sprite the shop shows for a piece of clothing: `name` is the item, which must be of the class \
                  `clothing`. A garment with no sprite shows its card.",
        fields: &[field(
            "sprite",
            Shape::CatalogTexture,
            true,
            "The catalog name of the image, such as `CLOTHR_CLOTHBLUE`.",
        )],
    },
    Kind {
        name: "end_texture",
        family: Family::Tables,
        moddable: true,
        summary: "An image the ending loads: `name` is its catalog name, such as `END_STAFF1`. The ending loads them in \
                  declaration order.",
        fields: &[],
    },
    Kind {
        name: "end_material",
        family: Family::Tables,
        moddable: true,
        summary: "Binds a material of the credits to an end image: `name` is the material. A material the credits do not \
                  have does nothing, and a material not listed keeps the image of its model.",
        fields: &[field("texture", Shape::Name("end_texture"), true, "The end image the material shows.")],
    },
    Kind {
        name: "overlay_light",
        family: Family::Tables,
        moddable: true,
        summary: "The light every overlay draw carries and the point the speech balloon's tip is projected from. There \
                  is one, named `overlay`; change it with `data:modify`.",
        fields: &[
            field("ambient", Shape::Numbers(4), true, "The ambient light, four numbers."),
            field("diffuse", Shape::Numbers(4), true, "The diffuse light, four numbers."),
            field("direction", Shape::Numbers(3), true, "The direction the light comes from, in the world."),
            field(
                "balloon_anchor",
                Shape::Numbers(3),
                true,
                "The point, in world units, that the tip of the speech balloon is projected from.",
            ),
        ],
    },
    Kind {
        name: "light_owner",
        family: Family::Tables,
        moddable: true,
        summary: "The scene root that carries the room's point light. There is one, named `renderPntLightTransRoom`; \
                  change it with `data:modify`.",
        fields: &[field(
            "root_scalars",
            Shape::Numbers(9),
            true,
            "The root's translation, rotation and scale, three numbers each, in that order.",
        )],
    },
    Kind {
        name: "action",
        family: Family::Tables,
        moddable: true,
        summary: "An actor action. A mod adds one under its own name or edits the clip group of a registered action. \
                  A `clip` plays its clip group; a `walk` plays it while she moves to the `x`, `z` of the command, around \
                  the furniture as the game's `walk` does; a \
                  `wrapper` plays it and moves a node of a room object under another one, to take the object in her \
                  hand or to put it back.",
        fields: &[
            field("kind", Shape::OneOf(&["clip", "walk", "wrapper"]), true, "The kind of an action added by a mod."),
            field("group", Shape::ClipGroup, true, "The animation clip group."),
            field(
                "zero_root",
                Shape::Boolean,
                false,
                "For a `clip` or a `wrapper`, which need it: use the clip's own root, a position of the room, instead of \
                 starting at the actor's position.",
            ),
            field(
                "rate",
                Shape::Number,
                false,
                "For a `walk`, which needs it: the room units she moves per tick, above 0. The game's walk is 0.936292 \
                 and the sleepy one 0.4355638.",
            ),
            field(
                "parent",
                Shape::Text,
                false,
                "For a `wrapper`, which needs it: the node that takes `child`, a hand such as `osakaHandlingR`, a node \
                 of a room object to put it back, or the actor's element `osaka_mdl_root`.",
            ),
            field(
                "child",
                Shape::Text,
                false,
                "For a `wrapper`, which needs it: the node of a room object that is moved, with its translation and \
                 rotation set to zero.",
            ),
            field(
                "at_set",
                Shape::Boolean,
                false,
                "For a `wrapper`, which needs it: move the node when the action starts, instead of when the next action \
                 takes over.",
            ),
            field("teleports", Shape::Boolean, false, "Cut the presentation at the transition."),
            field(
                "events",
                Shape::Events,
                false,
                "For a `clip` or a `wrapper`: what happens at frames of the clip while this action plays, in each \
                 repetition. `sound` names a manual `audio_event`; `run` queues commands like the `run` of a `script`. \
                 `frame` is above 0 and below the period of the clip. At most 256.",
            ),
            field("layer", Shape::Layer, false, "When the action is available."),
        ],
    },
    Kind {
        name: "face",
        family: Family::Tables,
        moddable: true,
        summary: "An expression texture, which a script shows by name with the `face` command. The twelve built-in slots \
                  stay available.",
        fields: &[
            field(
                "slot",
                Shape::Whole,
                false,
                "The selector value, 13 through 255 for a new expression. Without it the face takes the first free one \
                 from 13 in load order, which can move when the mods change. A clip track selects by number, so a face \
                 a clip selects states its slot.",
            ),
            field("texture", Shape::CatalogTexture, true, "The image in the textures catalog."),
        ],
    },
    Kind {
        name: "animation_marker",
        family: Family::Tables,
        moddable: true,
        summary: "A named point on a character animation clip.",
        fields: &[
            field("clip", Shape::ClipGroup, true, "The exact character clip group."),
            field("frame", Shape::Whole, true, "A positive frame strictly below the clip period."),
        ],
    },
    Kind {
        name: "marker_script",
        family: Family::Tables,
        moddable: true,
        summary: "A script invoked when an animation marker is reached.",
        fields: &[
            field("marker", Shape::Name("animation_marker"), true, "The qualified animation marker."),
            field("script", Shape::Name("script"), true, "The qualified script."),
        ],
    },
    Kind {
        name: "audio_event",
        family: Family::Tables,
        moddable: true,
        summary: "A sound played by a script or by a supported event.",
        fields: &[
            field("sound", Shape::Text, true, "The sound member name without the sounds/ prefix."),
            field("trigger", Shape::OneOf(TRIGGERS), true, "The event that plays it, or `manual` for a script."),
            field("action", Shape::Name("action"), false, "The registered action for an action trigger."),
            field("item", Shape::Name("item"), false, "The item for a shop or item trigger."),
            field("decor", Shape::Text, false, "The qualified decoration name for a decor-cycle trigger."),
            field("clip", Shape::Text, false, "The clip slug for a decor-cycle trigger."),
            field(
                "node",
                Shape::Node,
                false,
                "For a poke: the scene node the player clicks, with what hangs under it. Without it, the actor.",
            ),
        ],
    },
    closed("alternative"),
    closed("model_set"),
    closed("model_role"),
    closed("menu_layout"),
    closed("menu_star"),
    closed("menu_button"),
    closed("menu_dialog"),
];

/// Whether the name of a prototype of the type `name` is only an identifier of the rules: a mod names those it adds
/// `<mod>:<slug>`. The names of the other types are keys the save or the content looks up.
pub(crate) fn namespaced(name: &str) -> bool {
    matches!(
        name,
        "gate"
            | "choice"
            | "choice_stage"
            | "choice_record"
            | "replace"
            | "script"
            | "decor_visibility"
            | "ambience"
            | "wind"
            | "reaction"
            | "counter"
            | "obstacle"
            | "option"
            | "camera_shot"
            | "prop"
            | "speech"
            | "screen_effect"
            | "command"
            | "face"
            | "action"
            | "audio_event"
            | "animation_marker"
            | "marker_script"
    )
}

/// Whether the game reads the order of the prototypes of the type `name`, which `after` and `before` set.
pub(crate) fn keeps_order(name: &str) -> bool {
    matches!(
        name,
        "choice_stage"
            | "choice_record"
            | "replace"
            | "reaction"
            | "accessory"
            | "garment"
            | "body"
            | "sound_cue"
            | "sound_element"
            | "palette"
            | "time_fade"
            | "end_texture"
    )
}

/// The type `kind`, or `None` for a type the rules do not have.
pub(crate) fn kind(name: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|kind| kind.name == name)
}

/// The family that reads `kind`, or `None` for a type the rules do not have.
pub(crate) fn family_of(name: &str) -> Option<Family> {
    kind(name).map(|kind| kind.family)
}

/// Whether the rules have the type `name`.
pub(crate) fn is_kind(name: &str) -> bool {
    kind(name).is_some()
}

/// Whether a mod may declare, change and remove prototypes of the type `name`.
pub(crate) fn is_moddable(name: &str) -> bool {
    kind(name).is_some_and(|kind| kind.moddable)
}

/// The names of the types a mod may use, for an error.
pub(crate) fn moddable_names() -> String {
    KINDS.iter().filter(|kind| kind.moddable).map(|kind| kind.name).collect::<Vec<_>>().join(", ")
}

/// The fields a prototype of the type `name` may have: `type`, `name` and the documented ones. The readers of the types
/// that are open to mods check against this, so the documentation and what is accepted are one list.
pub(crate) fn accepted(name: &str) -> Vec<&'static str> {
    let documented = kind(name).map_or(&[][..], |kind| kind.fields);
    ["type", "name"].into_iter().chain(documented.iter().map(|field| field.name)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::declared::Rules;
    use crate::tables;

    /// The reference lists the triggers, so the reader takes each of them.
    #[test]
    fn the_reader_takes_every_listed_trigger() {
        for trigger in TRIGGERS {
            let source = format!(
                r#"data:extend {{ {{ type = "audio_event", name = "probe", sound = "s", trigger = "{trigger}" }} }}"#
            );
            let error = tables::load(&[("probe.luau", &source)]).err().map(|error| error.to_string());
            assert!(!error.unwrap_or_default().contains("unknown audio event trigger"), "{trigger}");
        }
    }

    /// A type listed here must have a reader of its family, and the data stage must know every type a reader has: the list
    /// and the readers' `match` arms are one set.
    #[test]
    fn every_listed_type_has_a_reader_in_its_family() {
        for &Kind { name: kind, family, .. } in KINDS {
            let source = format!(r#"data:extend {{ {{ type = "{kind}", name = "probe" }} }}"#);
            let files = [("probe.luau", source.as_str())];
            let error = match family {
                Family::Rules => Rules::load(&files).err(),
                Family::Tables => tables::load(&files).err(),
            }
            .map(|error| error.to_string())
            .unwrap_or_default();
            assert!(!error.contains("is not read by"), "{kind}: {error}");
        }
    }

    #[test]
    fn a_type_appears_once() {
        for (at, kind) in KINDS.iter().enumerate() {
            assert!(!KINDS[..at].iter().any(|earlier| earlier.name == kind.name), "{} is listed twice", kind.name);
        }
    }

    /// A type is open to mods only when it documents itself and each of its fields; a closed type documents nothing.
    #[test]
    fn a_type_open_to_mods_is_documented() {
        for kind in KINDS {
            if kind.moddable {
                assert!(!kind.summary.is_empty(), "{} has no summary", kind.name);
                for field in kind.fields {
                    assert!(!field.doc.is_empty(), "{}.{} has no documentation", kind.name, field.name);
                }
            } else {
                assert!(kind.summary.is_empty() && kind.fields.is_empty(), "{} is closed but documented", kind.name);
            }
        }
    }

    /// The fields a prototype of `kind` must carry before its reader looks at the others: an action reads its `kind`
    /// and the fields that kind requires first.
    fn required_to_read(kind: &str, field: &str) -> &'static str {
        match (kind, field) {
            ("action", "rate") => r#"kind = "walk", rate = 1, group = "probe","#,
            ("action", "parent" | "child" | "at_set") => {
                r#"kind = "wrapper", zero_root = true, parent = "p", child = "c", at_set = true, group = "probe","#
            }
            ("action", _) => r#"kind = "clip", zero_root = true, group = "probe","#,
            _ => "",
        }
    }

    /// The readers accept the documented fields and refuse any other: the documentation is what the readers check.
    #[test]
    fn the_readers_of_open_types_accept_exactly_the_documented_fields() {
        for kind in KINDS.iter().filter(|kind| kind.moddable) {
            let probe = |field: &str| {
                let base = required_to_read(kind.name, field);
                let source =
                    format!(r#"data:extend {{ {{ type = "{}", name = "probe", {base} {field} = 1 }} }}"#, kind.name);
                let files = [("probe.luau", source.as_str())];
                match kind.family {
                    Family::Rules => Rules::load(&files).err(),
                    Family::Tables => tables::load(&files).err(),
                }
                .map(|error| error.to_string())
                .unwrap_or_default()
            };
            let refusal = "is not a field here";
            let error = probe("undocumented_field");
            assert!(error.contains(refusal), "{}: {error}", kind.name);
            for field in kind.fields {
                let error = probe(field.name);
                assert!(!error.contains(refusal), "{}.{}: {error}", kind.name, field.name);
            }
        }
    }
}
