//! What a mod author reads about the rules, written from the registry: the reference page of the modding guide and the
//! definitions a Luau language server loads. Both come from the same documented types, facts and actor members, so
//! neither can name a field the readers refuse.

use crate::layer::Layer;
use crate::registry::{Field, KINDS, Kind, Shape, keeps_order, namespaced};
use crate::ruleset::Ruleset;
use crate::tables::{ActionDef, ActionKindDef, CallbackName};
use crate::tokens::{BLEND, CONTINUE, FACE, HEADING, IN, INFINITE, LAST, MILLISECONDS, OUT, SELECT, TOWARD};
use std::fmt::Write;

/// One member of `f` or `a`: its name, its Luau type and what it means.
#[derive(Debug, Clone, Copy)]
pub struct Member {
    /// The name the table holds it under.
    pub name: &'static str,
    /// Its Luau type.
    pub luau: &'static str,
    /// What it means.
    pub doc: &'static str,
}

const fn member(name: &'static str, luau: &'static str, doc: &'static str) -> Member {
    Member { name, luau, doc }
}

/// The members that both the facts `f` and the actor `a` have: what they read draws nothing.
pub const SHARED: &[Member] = &[
    member("hour", "number", "The hour of the game day, 0 to 23."),
    member("minute", "number", "The minute of the hour, 0 to 59."),
    member("month", "number", "The month of the session's calendar date, 1 to 12."),
    member("day", "number", "The day of the month, 1 to 31."),
    member("weekday", "number", "The day of the week, 1 for Sunday to 7 for Saturday."),
    member("money", "number", "The money the actor has, which the shop takes from."),
    member("hunger", "number", "The hunger of the actor, 0 to 100, which eating resets."),
    member("sleepiness", "number", "The sleepiness of the actor, 0 to 100."),
    member(
        "restlessness",
        "number",
        "The restlessness of the actor, 0 to 100, which waking up resets and grooming lowers.",
    ),
    member("sleeping", "boolean", "The actor is asleep."),
    member("in_nightwear", "boolean", "The actor wears nightwear."),
    member("context_flag", "boolean", "The context flag of the session, which the original never sets."),
    member("offers_suppressed", "boolean", "A shop offer was shown since the actor last woke up."),
    member(
        "offline",
        "boolean",
        "The rules run while catching up offline: the original makes some draws only for a live session.",
    ),
    member("chiyo_mimi_worn", "boolean", "The accessory `chiyoMimi` is worn."),
    member("active", "(key: string) -> boolean", "Whether the item `key` is owned, for example `kotatsu`."),
    member("worn", "(key: string) -> boolean", "Whether she wears the accessory or the garment `key` now."),
    member("clothing", "() -> string", "The item key of the garment she wears."),
    member("layer", "(name: Layer) -> boolean", "Whether the layer `\"original\"` or `\"openosaka\"` is played."),
    member(
        "repetition",
        "(key: string) -> number",
        "`1` for a script that has not run since the actor last woke up, `0` for the latest one, and `0.1`, `0.05` or `0.02` for one that ran once, twice or more.",
    ),
    member("repeated", "(key: string, factor: number) -> number", "`repetition(key)` times `factor`, truncated."),
    member("latest_is", "(key: string) -> boolean", "Whether the latest script was `key`."),
    member(
        "option",
        "(name: string) -> any",
        "What is chosen for the `option` `name`: a boolean for a toggle, else one of its words.",
    ),
];

/// The members only the facts `f` have, which a condition, a weight or a stage receives: they draw from the random
/// stream, once per pick.
pub const FACTS: &[Member] = &[
    member(
        "shop_offer",
        "() -> string?",
        "The kind of offer the shop would make, `\"regular\"` or `\"ending\"`, or `nil`. It is drawn once per pick.",
    ),
    member("count", "(name: string) -> number", "The value of the `counter` `name`."),
    member(
        "draw",
        "(stream: string) -> number",
        "A draw from 0 to 1, taken once per pick for each stream name and then reused. A pick, or one condition of a decoration, uses at most 16 streams.",
    ),
];

/// The members only the actor `a` has, which the `run` function of a script receives.
pub const ACTOR: &[Member] = &[
    member("kotatsu_active", "boolean", "The kotatsu is active."),
    member(
        "emit",
        "(name: string, ...(string | number)) -> ()",
        "Queues the command `name` with parameters, which are strings or numbers.",
    ),
    member("cue", "(name: string) -> ()", "Queues the command `name` without parameters."),
    member("sound", "(name: string) -> ()", "Queues a manual `audio_event` for playback in command order."),
    member(
        "wear",
        "(accessory: string) -> ()",
        "Queues putting on the accessory, with the pieces of its `set`, in command order; she takes off the others of \
         its bucket. Nothing happens to one she does not own.",
    ),
    member("unwear", "(accessory: string) -> ()", "Queues taking off the accessory and the pieces of its `set`."),
    member("show", "(prop: string) -> ()", "Queues showing the `prop`, in command order."),
    member(
        "hide",
        "(prop: string) -> ()",
        "Queues hiding the `prop`, in command order. One with a `leave` plays it first.",
    ),
    member(
        "play",
        "(prop: string, clip: string) -> ()",
        "Queues having the `prop` play once `clip`, one of its `moves`, in command order. Its own `clip` goes on \
         afterwards. Nothing happens to one that is hidden or leaving.",
    ),
    member(
        "shot",
        "(shot: string, ms: number) -> ()",
        "Queues framing the camera as the `camera_shot` says for `ms` milliseconds of the game, up to 60000, in command \
         order. It replaces the one showing, and the player's own camera wins over it.",
    ),
    member(
        "say",
        "(speech: string, ms: number) -> ()",
        "Queues showing the balloon of the `speech` over her head for `ms` milliseconds of the game, up to 60000, in \
         command order. It replaces the one showing.",
    ),
    member(
        "roomlight",
        "(r: number, g: number, b: number, ms: number) -> ()",
        "Queues multiplying the room's own light by `r`, `g` and `b`, each 0 to 4, for `ms` milliseconds of the game, \
         up to 60000, in command order. It eases in and out over half a second and then ends by itself, and it replaces \
         the one holding. The lights of mods, the TV shop, the speech balloon and the menu keep theirs. \
         `a.emit(\"roomlight\", r, g, b, ms)` queues the same.",
    ),
    member(
        "clock",
        "(hour: number, minute: number?) -> ()",
        "Queues putting the room's clock on `hour`, 0 to 23, and `minute`, 0 to 59 and 0 when left out, in command order. \
         The daylight is that hour's at once and time goes on from there. Hunger, sleepiness, money and the calendar date \
         stay as they are.",
    ),
    member(
        "screen",
        "(effect: string, ms: number) -> ()",
        "Queues running the `screen_effect` over the room picture, below the interface, for `ms` milliseconds of the \
         game, up to 60000, in command order. It eases in and out over half a second and then ends by itself, and it \
         replaces the one running. `a.emit(\"screen\", effect, ms)` queues the same.",
    ),
    member(
        "give",
        "(item: string) -> ()",
        "Queues giving her the item, in command order, as a purchase that costs nothing would. Nothing happens to one \
         she already owns.",
    ),
    member(
        "walk",
        "(x: number, z: number, blend: Blend) -> ()",
        "Queues a walk to the room position `x`, `z`. `blend` is `\"both\"`, `\"before\"`, `\"after\"` or `\"neither\"`.",
    ),
    member("walk_drawn", "(blend: Blend) -> ()", "Queues a walk to a position drawn from the random stream."),
    member(
        "walk_to",
        "(object: string, blend: Blend) -> ()",
        "Queues a walk to the stored origin of the action object `object`.",
    ),
    member(
        "at_origin",
        "(command: string, object: string) -> ()",
        "Queues `command` with the stored origin of the action object `object` as its `x` and `z`.",
    ),
    member(
        "count",
        "(name: string, delta: number?) -> number?",
        "With `delta`, a whole number, queues adding it to the `counter` `name`, in command order; the value stays from \
         0 to its `max`. Without it, answers the value as it is now, before what is queued.",
    ),
    member("draw", "() -> number", "A draw from 0 to 1 from the random stream."),
    member("rand", "() -> number", "A raw 15-bit draw from the random stream."),
    member(
        "another",
        "(counter: string, ways: number) -> number",
        "Draws a whole number from 1 to `ways`, never the one it answered last, which the `counter` remembers from one \
         run to the next. Its `max` is at least `ways`, up to 32767.",
    ),
    member(
        "rolled",
        "(command: string, modulus: number, offset: number) -> ()",
        "Queues `command` with a draw modulo `modulus`, plus `offset`, as its parameter. `modulus` is not zero.",
    ),
];

/// The functions of the game's own rules that a mod's script calls too.
pub const HELPERS: &[Member] = &[
    member(
        "go_out",
        "(a: Actor) -> ()",
        "Queues the walk to the front door and out of it: she is out of the room until she comes back.",
    ),
    member("come_back", "(a: Actor) -> ()", "Queues her return through the front door, after `go_out`."),
];

/// The type of a field as the reference prints it.
fn describe(shape: Shape) -> String {
    match shape {
        Shape::Text => "string".to_owned(),
        Shape::Number => "number".to_owned(),
        Shape::Boolean => "boolean".to_owned(),
        Shape::Layer => "`\"original\"` or `\"openosaka\"`".to_owned(),
        Shape::Name(kind) => format!("the name of a `{kind}`"),
        Shape::Weight => "whole number, or `(f: Facts) -> number`".to_owned(),
        Shape::Function(signature) => format!("`{signature}`"),
        Shape::OneOf(values) => values.iter().map(|value| format!("`\"{value}\"`")).collect::<Vec<_>>().join(", "),
        Shape::Whole => "whole number".to_owned(),
        Shape::Numbers(count) => format!("list of {count} numbers"),
        Shape::Pairs => "list of `{ material, texture }` pairs".to_owned(),
        Shape::Node => "name of a scene node".to_owned(),
        Shape::ClipGroup => "name of a clip group".to_owned(),
        Shape::Model => "name of a model".to_owned(),
        Shape::CatalogTexture => "catalog name of an image".to_owned(),
        Shape::CueKey => {
            format!(
                "cue key: {}",
                openosaka_content::CUES.iter().map(|(key, _)| format!("`{key}`")).collect::<Vec<_>>().join(", ")
            )
        }
        Shape::Rows(rows, columns) => format!("list of {rows} lists of {columns} numbers"),
        Shape::Texts(count) => format!("list of {count} strings"),
        Shape::Words => "list of strings".to_owned(),
        Shape::OptionDefault => "boolean or string".to_owned(),
        Shape::Events => {
            "list of `{ frame = number, sound = string }` or `{ frame = number, run = (a: Actor) -> () }`".to_owned()
        }
    }
}

/// The type of a field as Luau writes it, without the `?` of an optional one.
fn luau_type(shape: Shape) -> String {
    match shape {
        Shape::Text | Shape::Name(_) | Shape::Node | Shape::ClipGroup | Shape::Model | Shape::CatalogTexture => {
            "string".to_owned()
        }
        Shape::Number | Shape::Whole => "number".to_owned(),
        Shape::Numbers(_) => "{ number }".to_owned(),
        Shape::Pairs => "{ { string } }".to_owned(),
        Shape::Rows(..) => "{ { number } }".to_owned(),
        Shape::Texts(_) | Shape::Words => "{ string }".to_owned(),
        Shape::OptionDefault => "boolean | string".to_owned(),
        Shape::Events => "{ { frame: number, sound: string?, run: ((a: Actor) -> ())? } }".to_owned(),
        Shape::CueKey => {
            openosaka_content::CUES.iter().map(|(key, _)| format!("\"{key}\"")).collect::<Vec<_>>().join(" | ")
        }
        Shape::Boolean => "boolean".to_owned(),
        Shape::Layer => "Layer".to_owned(),
        Shape::Weight => "number | ((f: Facts) -> number)".to_owned(),
        Shape::Function(signature) => format!("({signature})"),
        Shape::OneOf(values) => values.iter().map(|value| format!("\"{value}\"")).collect::<Vec<_>>().join(" | "),
    }
}

/// The Luau type of a table with these fields, each optional unless `required` and it is not a change.
fn luau_table(kind: &Kind, extra: &[(&str, &str)], change: bool) -> String {
    let mut fields = vec![format!("type: \"{}\"", kind.name), "name: string".to_owned()];
    for Field { name, shape, required, .. } in kind.fields {
        let optional = if *required && !change { "" } else { "?" };
        let ty = luau_type(*shape);
        // An optional union needs parentheses: `(number | string)?`.
        let ty = if optional.is_empty() || !ty.contains(" | ") { ty } else { format!("({ty})") };
        fields.push(format!("{name}: {ty}{optional}"));
    }
    fields.extend(extra.iter().map(|(name, ty)| format!("{name}: {ty}")));
    format!("{{ {} }}", fields.join(", "))
}

/// `choice_record` as `ChoiceRecord`.
fn pascal(name: &str) -> String {
    name.split('_')
        .map(|word| {
            let mut letters = word.chars();
            letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
        })
        .collect()
}

fn open_kinds() -> impl Iterator<Item = &'static Kind> {
    KINDS.iter().filter(|kind| kind.moddable)
}

/// The types of `open_kinds` that `wanted` holds, as a sentence lists them.
fn listed(wanted: fn(&str) -> bool) -> String {
    let names: Vec<String> =
        open_kinds().filter(|kind| wanted(kind.name)).map(|kind| format!("`{}`", kind.name)).collect();
    names.join(", ")
}

/// What the parameters of a command of an action of `kind` are.
fn parameters(kind: &ActionKindDef) -> String {
    match kind {
        ActionKindDef::Clip { .. } | ActionKindDef::Wrapper { .. } => format!(
            "Optionally how long the clip plays, once without: a number of times, `\"500{MILLISECONDS}\"` for \
             milliseconds, `\"{INFINITE}\"` until something interrupts it, or `\"{LAST}\"` for its last frame alone. Then \
             optionally `\"{CONTINUE}\"`, to go on from where the command last stopped. After the length, `\"{HEADING}\"` and \
             degrees turn her on her spot as the clip starts, 0 looking along `z` and 90 along `x`, or `\"{TOWARD}\"`, an \
             `x` and a `z` turn her to that point; a clip with `zero_root` keeps its own place."
        ),
        ActionKindDef::Walk { .. } => format!(
            "`x` and `z`, the room position she walks to. Then optionally `\"{CONTINUE}\"`, to go on from the walk before \
             without starting its clip again."
        ),
        ActionKindDef::Wait => "How many milliseconds she waits; without it, as long as the wait before.".to_owned(),
        ActionKindDef::Fade => {
            "Seven numbers: the red, green and blue the fade starts from, those it ends on, and the \
                                milliseconds it takes; below 1 the colour it ends on shows at once. With fewer it changes \
                                nothing. The picture of the room is multiplied by \
                                the colour, `1, 1, 1` being as it is and `0, 0, 0` black; the TV shop, the speech balloon and \
                                the menu stay. The last colour stays until another fade, so a script that darkens the room \
                                fades it back."
                .to_owned()
        }
        ActionKindDef::Callback(callback) => match callback {
            CallbackName::ChangeAcce => format!(
                "`\"{SELECT}\"` draws which of her accessories to wear. Without it she takes them off, and one time in ten \
                 puts `chiyoMimi` on if she owns it."
            ),
            CallbackName::ChangeCloth => "Optionally the key of a garment to put on, `\"pajama\"` for `pajamaOrange`. \
                                          Without one, or if she does not own it or the mode leaves it out \
                                          (`clothDefault` with hirahira mode on, an `ordinary_excluded` garment with it \
                                          off), one is drawn from those she owns and the mode lets her wear."
                .to_owned(),
            CallbackName::RoomOut => format!(
                "`\"{IN}\"` shows her, `\"{OUT}\"` hides her, and any other word moves her out of the room. `go_out` and \
                 `come_back` walk through the door and back."
            ),
            CallbackName::Eaten => "The key of the item she ate, such as `milk`, which she no longer has.".to_owned(),
            CallbackName::Japanet => "None. The TV shop opens.".to_owned(),
            CallbackName::Ending => "None. The ending plays.".to_owned(),
        },
    }
}

/// `name`, with the layer when it is not the original's.
fn command_name(action: &ActionDef) -> String {
    match action.layer {
        Layer::Original => format!("`{}`", action.name),
        Layer::OpenOsaka => format!("`{}` (`openosaka` layer)", action.name),
    }
}

/// The commands a script queues: every action of the game, by what its parameters are, and the two the game runs
/// without one.
fn commands(out: &mut String) {
    let actions = &Ruleset::builtin().tables().actions;
    let of = |wanted: fn(&ActionKindDef) -> bool| actions.iter().filter(move |action| wanted(&action.kind));
    let _ = writeln!(
        out,
        "## Commands\n\nThe names `a.emit`, `a.cue`, `a.at_origin` and `a.rolled` take: an action of the game or of a \
         mod, whose parameters are those of its kind, or `{BLEND}` and `{FACE}`. A parameter is a number or a word.\n"
    );
    let clip = parameters(&ActionKindDef::Clip { zero_root: false });
    let _ = writeln!(out, "### Clips\n\n{clip}\n\n| Command | Clip group |\n|---|---|");
    for action in of(|kind| matches!(kind, ActionKindDef::Clip { .. })) {
        let _ = writeln!(out, "| {} | `{}` |", command_name(action), action.group);
    }
    let walk = parameters(&ActionKindDef::Walk { rate: 0.0 });
    let _ = writeln!(out, "\n### Walks\n\n{walk}\n\n| Command | Clip group | `rate` |\n|---|---|---|");
    for action in actions {
        if let ActionKindDef::Walk { rate } = action.kind {
            let _ = writeln!(out, "| {} | `{}` | {rate} |", command_name(action), action.group);
        }
    }
    let _ = writeln!(
        out,
        "\n### Wrappers\n\nThe parameters of a clip. Each also moves `child` under `parent`, when it starts if `at_set`, \
         else when the next action takes over. The game's wrappers all have `zero_root`: they play where their clip was authored.\n\n| Command | Clip group | `parent` | `child` | `at_set` |\n\
         |---|---|---|---|---|"
    );
    for action in actions {
        if let ActionKindDef::Wrapper { parent, child, at_set, .. } = &action.kind {
            let name = command_name(action);
            let _ = writeln!(out, "| {name} | `{}` | `{parent}` | `{child}` | `{at_set}` |", action.group);
        }
    }
    let _ = writeln!(out, "\n### Other commands\n\n| Command | Parameters |\n|---|---|");
    for action in of(|kind| matches!(kind, ActionKindDef::Wait | ActionKindDef::Fade | ActionKindDef::Callback(_))) {
        let _ = writeln!(out, "| {} | {} |", command_name(action), parameters(&action.kind));
    }
    let _ = writeln!(
        out,
        "| `{BLEND}` | A start and a length in ticks of 1/60 s, the length at least 1: she blends from her pose into the \
         commands that follow. |"
    );
    let _ = writeln!(
        out,
        "| `{FACE}` (`openosaka` layer) | A delay in milliseconds, then pairs of a face, by name or number, and how many \
         milliseconds it shows. It starts with the next action. |\n"
    );
}

/// The reference page: the types a mod may use, the facts, the actor and the commands.
pub fn markdown() -> String {
    let mut page = String::new();
    let out = &mut page;
    let _ = writeln!(out, "# Rules reference\n");
    let _ = writeln!(
        out,
        "The types of rules a mod may declare, change and remove, and what a rule function sees. `openosaka debug rules \
         reference` prints this page from the game's own tables, and [Rules](Rules.md) explains how the files work.\n"
    );
    let _ = writeln!(out, "## Types\n");
    let _ = writeln!(
        out,
        "Every rule has a `type` and a `name`. A mod names what it adds `<mod-id>:<slug>` for the types {}; the names \
         of the other types are keys the game looks up. `data:modify` takes `unset`, a list of the fields to remove.\n",
        listed(namespaced)
    );
    let _ = writeln!(
        out,
        "`data:extend` takes `after` or `before`, the name of a rule of the same type to place the new one next to, \
         for the types {}, whose order the game reads.\n",
        listed(keeps_order)
    );
    for kind in open_kinds() {
        let _ = writeln!(out, "### `{}`\n\n{}\n", kind.name, kind.summary);
        if kind.fields.is_empty() {
            let _ = writeln!(out, "It has no fields besides `type` and `name`.\n");
            continue;
        }
        let _ = writeln!(out, "| Field | Holds | Required | Meaning |\n|---|---|---|---|");
        for field in kind.fields {
            let required = if field.required { "yes" } else { "no" };
            let _ = writeln!(out, "| `{}` | {} | {required} | {} |", field.name, describe(field.shape), field.doc);
        }
        out.push('\n');
    }
    for (title, intro, members) in [
        (
            "Facts and actor",
            "A condition, a weight and a stage receive the facts `f`, and the `run` function of a script receives the \
             actor `a`. Both have these members, none of which draws from the random stream.",
            SHARED,
        ),
        ("Facts only", "Only `f` has these, which draw.", FACTS),
        ("Actor only", "Only `a` has these, which queue commands and draw.", ACTOR),
        ("Helpers", "Functions of the game's own rules that a script calls with its `a`.", HELPERS),
    ] {
        let _ = writeln!(out, "## {title}\n\n{intro}\n");
        let _ = writeln!(out, "| Member | Type | Meaning |\n|---|---|---|");
        for member in members {
            let _ = writeln!(out, "| `{}` | `{}` | {} |", member.name, member.luau, member.doc);
        }
        out.push('\n');
    }
    commands(out);
    page.truncate(page.trim_end().len());
    page.push('\n');
    page
}

/// The definitions of the rule files for a Luau language server: the globals a file sees and the shape of every rule.
pub fn luau_definitions() -> String {
    let mut text = String::new();
    let out = &mut text;
    let _ = writeln!(
        out,
        "-- Definitions of the globals of an OpenOsaka rule file, for a Luau language server.\n\
         -- Written by `openosaka debug rules types`; the guide page `Rules reference` documents each type.\n"
    );
    let _ = writeln!(out, "type Layer = \"original\" | \"openosaka\"");
    let _ = writeln!(out, "type Blend = \"both\" | \"before\" | \"after\" | \"neither\"\n");
    for (name, own) in [("Facts", FACTS), ("Actor", ACTOR)] {
        let _ = writeln!(out, "type {name} = {{");
        for member in SHARED.iter().chain(own) {
            let _ = writeln!(out, "\t-- {}\n\t{}: {},", member.doc, member.name, member.luau);
        }
        let _ = writeln!(out, "}}\n");
    }
    let mut prototypes = Vec::new();
    let mut changes = Vec::new();
    for kind in open_kinds() {
        let name = pascal(kind.name);
        let _ = writeln!(out, "-- {}", kind.summary);
        let places: &[(&str, &str)] =
            if keeps_order(kind.name) { &[("after", "string?"), ("before", "string?")] } else { &[] };
        let _ = writeln!(out, "type {name} = {}", luau_table(kind, places, false));
        let _ = writeln!(out, "type {name}Change = {}\n", luau_table(kind, &[("unset", "{ string }?")], true));
        prototypes.push(name.clone());
        changes.push(format!("{name}Change"));
    }
    let kinds = open_kinds().map(|kind| format!("\"{}\"", kind.name)).collect::<Vec<_>>().join(" | ");
    let _ = writeln!(out, "type Prototype = {}", prototypes.join(" | "));
    let _ = writeln!(out, "type PrototypeChange = {}", changes.join(" | "));
    let _ = writeln!(out, "type PrototypeRemoval = {{ type: {kinds}, name: string }}\n");
    let _ = writeln!(out, "type DataStage = {{");
    let _ = writeln!(out, "\textend: (self: DataStage, prototypes: {{ Prototype }}) -> (),");
    let _ = writeln!(out, "\tmodify: (self: DataStage, change: PrototypeChange) -> (),");
    let _ = writeln!(out, "\tremove: (self: DataStage, prototype: PrototypeRemoval) -> (),");
    let _ = writeln!(out, "}}\n");
    let _ = writeln!(out, "declare data: DataStage");
    let _ = writeln!(
        out,
        "-- The bound of each gate, as a draw is compared with it. Reading a gate nobody declared is an error."
    );
    let _ = writeln!(out, "declare gates: {{ [string]: number }}");
    let _ = writeln!(out, "-- `x` rounded to a 32-bit float.");
    let _ = writeln!(out, "declare function f32(x: number): number");
    let _ = writeln!(out, "-- The spots of the mod's `places.toml` by name. Reading one it does not name is an error.");
    let _ = writeln!(out, "declare places: {{ [string]: {{ x: number, y: number, z: number, heading: number }} }}");
    let _ = writeln!(out, "-- What the mod gives the mods that require it.");
    let _ = writeln!(out, "declare exports: {{ [any]: any }}");
    let _ = writeln!(out, "-- The `exports` of the mod `id`, which the manifest requires; they cannot be changed.");
    let _ = writeln!(out, "declare function require(id: string): any");
    for member in HELPERS {
        let arguments = member.luau.trim_end_matches(" -> ()");
        let _ = writeln!(out, "-- {}\ndeclare function {}{arguments}: ()", member.doc, member.name);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names of the facts and of the actor are listed once each.
    #[test]
    fn a_member_is_documented_once() {
        let tables = [[SHARED, FACTS].concat(), [SHARED, ACTOR].concat(), HELPERS.to_vec()];
        for members in &tables {
            for (at, member) in members.iter().enumerate() {
                assert!(!members[..at].iter().any(|earlier| earlier.name == member.name), "{} twice", member.name);
                assert!(!member.doc.is_empty(), "{} has no documentation", member.name);
            }
        }
    }

    /// The definitions name every type a mod may use, and the reference documents every field of each.
    #[test]
    fn the_definitions_and_the_reference_cover_every_open_type() {
        let types = luau_definitions();
        let page = markdown();
        for kind in open_kinds() {
            assert!(types.contains(&format!("type {} = ", pascal(kind.name))), "{}", kind.name);
            assert!(page.contains(&format!("### `{}`", kind.name)), "{}", kind.name);
            for field in kind.fields {
                assert!(types.contains(&format!("{}: ", field.name)), "{}.{}", kind.name, field.name);
                assert!(page.contains(&format!("| `{}` |", field.name)), "{}.{}", kind.name, field.name);
            }
        }
        for closed in KINDS.iter().filter(|kind| !kind.moddable) {
            assert!(!page.contains(&format!("### `{}`", closed.name)), "{} is closed", closed.name);
        }
    }

    /// A command the rules declare and the reference misses would be one a mod author cannot find.
    #[test]
    fn every_command_is_listed_with_its_parameters() {
        let mut page = String::new();
        commands(&mut page);
        let rules = Ruleset::builtin().rules().expect("the built-in rules load");
        let actions = &Ruleset::builtin().tables().actions;
        for name in rules.commands().chain(actions.iter().map(|action| &*action.name)) {
            assert!(page.contains(&format!("| `{name}` ")), "{name} is not listed");
        }
    }

    /// The committed reference page is the generated one.
    #[test]
    fn the_reference_page_of_the_guide_is_the_generated_one() {
        let committed = include_str!("../../../docs/modding/Rules-Reference.md");
        assert_eq!(
            committed,
            markdown(),
            "docs/modding/Rules-Reference.md is out of date: write the output of `openosaka debug rules reference` to it"
        );
    }
}
